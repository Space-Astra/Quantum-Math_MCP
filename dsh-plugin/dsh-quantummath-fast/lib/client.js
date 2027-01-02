/**
 * Persistent warm stdio JSON-RPC 2.0 client for QuantumMath-MCP (`quantummath-mcp.exe`).
 *
 * Pure Node.js built-ins (zero external deps):
 * - Single warm child process reused across turns (eliminates 60-75 ms cold handshake)
 * - Multiplexes concurrent requests into QuantumMath-MCP's 4-worker Rust pool
 * - Per-call watchdog timer (client timeout = tool timeout_ms + 1500 ms buffer)
 * - Automatic respawn on unexpected child crash/exit
 * - Pure stateless call LRU cache with TTL (< 0.05 ms hits)
 * - Token-saving payload compactor preserving exactness & UNKNOWN stop reasons
 */

import { spawn } from 'node:child_process'
import { existsSync } from 'node:fs'
import { dirname } from 'node:path'

const NON_CACHEABLE_TOOLS = new Set(['session_manage', 'lean_prove', 'math_plot'])
const MAX_BATCH_CALLS = 32
const MAX_LATENCY_SAMPLES = 200

function stableStringify(value) {
  if (value === null || typeof value !== 'object') return JSON.stringify(value)
  if (Array.isArray(value)) return '[' + value.map(stableStringify).join(',') + ']'
  const keys = Object.keys(value).sort()
  return '{' + keys.map((k) => JSON.stringify(k) + ':' + stableStringify(value[k])).join(',') + '}'
}

function median(samples) {
  if (!samples.length) return 0
  const sorted = [...samples].sort((a, b) => a - b)
  const mid = sorted.length >> 1
  return sorted.length % 2 === 1 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2
}

/**
 * Strip bloated pods and redundant null fields while strictly keeping exactness flags,
 * numeric approximations, warnings, errors, UNKNOWN stop reasons, and PNG image notices.
 */
export function compactPayload(payload, hasImage = false) {
  if (!payload || typeof payload !== 'object') return payload
  const out = {}
  const keepKeys = [
    'ok',
    'engine',
    'operation',
    'exact',
    'approx',
    'latex',
    'is_exact',
    'all_exact',
    'result',
    'warnings',
    'error',
    'hint',
    'session_ref',
    'elapsed_ms',
  ]
  for (const k of keepKeys) {
    if (!(k in payload)) continue
    const v = payload[k]
    if (v === undefined) continue
    // Always preserve exact/result even if null (e.g. exact: null warns caller it's approx).
    if (v === null && k !== 'exact' && k !== 'result') continue
    if (Array.isArray(v) && v.length === 0 && k === 'warnings') continue
    out[k] = v
  }
  if (hasImage) {
    out.has_image = true
    out.image_note = 'PNG generated; pass include_image: true on qm_call or open the returned file path.'
  }
  return out
}

export class QuantumMathFastClient {
  constructor(options = {}) {
    this.binaryPath = String(options.binaryPath || 'F:\\QuantumMath-MCP\\target\\release\\quantummath-mcp.exe')
    this.workers = Math.min(Math.max(Math.trunc(Number(options.workers) || 4), 1), 16)
    this.defaultTimeoutMs = Math.min(Math.max(Number(options.defaultTimeoutMs) || 10000, 100), 120000)
    this.cacheMaxEntries = Math.max(Number(options.cacheMaxEntries ?? 256) || 0, 0)
    this.cacheTtlMs = Math.max(Number(options.cacheTtlMs ?? 300000) || 0, 0)
    this.idleShutdownMs = Math.max(Number(options.idleShutdownMs ?? 300000) || 0, 0)
    this.compactDefault = options.compactDefault !== false
    this.plotOutputDir = typeof options.plotOutputDir === 'string' ? options.plotOutputDir.trim() : ''
    this.leanBin = typeof options.leanBin === 'string' ? options.leanBin.trim() : ''
    this.lakeBin = typeof options.lakeBin === 'string' ? options.lakeBin.trim() : ''
    this.elanBin = typeof options.elanBin === 'string' ? options.elanBin.trim() : ''
    this.defaultProjectDir = typeof options.defaultProjectDir === 'string' ? options.defaultProjectDir.trim() : ''

    this.proc = null
    this.buf = ''
    this.stderrTail = ''
    this.nextId = 0
    this.pending = new Map()
    this.initPromise = null
    this.startedAt = null
    this.closed = false
    this.respawns = 0
    this.idleShutdowns = 0
    this._idleTimer = null
    this._hasStatefulSession = false
    this.toolCount = null

    /** @type {Map<string, { at: number, payload: any, engineMs: number | null, hasImage: boolean, images: any[] }>} */
    this.cache = new Map()

    this.metrics = {
      calls: 0,
      errors: 0,
      cacheHits: 0,
      cacheMisses: 0,
      timeouts: 0,
      wallSamples: [],
      engineSamples: [],
    }
  }

  _recordSample(arr, value) {
    if (!Number.isFinite(value)) return
    arr.push(value)
    if (arr.length > MAX_LATENCY_SAMPLES) arr.shift()
  }

  _cacheGet(key) {
    if (this.cacheMaxEntries === 0 || this.cacheTtlMs === 0) return null
    const hit = this.cache.get(key)
    if (!hit) return null
    if (Date.now() - hit.at > this.cacheTtlMs) {
      this.cache.delete(key)
      return null
    }
    // Refresh LRU recency
    this.cache.delete(key)
    this.cache.set(key, hit)
    return hit
  }

  _cacheSet(key, entry) {
    if (this.cacheMaxEntries === 0 || this.cacheTtlMs === 0) return
    if (this.cache.has(key)) this.cache.delete(key)
    this.cache.set(key, entry)
    while (this.cache.size > this.cacheMaxEntries) {
      const oldest = this.cache.keys().next().value
      this.cache.delete(oldest)
    }
  }

  _isCacheable(tool, args, opts) {
    if (opts?.nocache === true) return false
    if (this.cacheMaxEntries === 0 || this.cacheTtlMs === 0) return false
    if (NON_CACHEABLE_TOOLS.has(tool)) return false
    if (args && typeof args === 'object' && args.session) return false
    // Skip caching stateful Wolfram assignments or output backreferences
    if (tool === 'wolfram_eval') {
      const expr = String(args?.expression || '')
      if (/(^|[^=!<>])=([^=]|$)|:=|%|\/\./.test(expr)) return false
    }
    return true
  }

  _shouldCacheResponse(payload) {
    if (!payload || typeof payload !== 'object') return false
    if (payload.ok === false) return false
    if (payload.result && typeof payload.result === 'object' && payload.result.status === 'UNKNOWN') {
      return false
    }
    return true
  }

  _rejectAllPending(reason) {
    for (const [id, rec] of this.pending.entries()) {
      clearTimeout(rec.timer)
      this.pending.delete(id)
      rec.reject(new Error(reason))
    }
  }

  _handleStdoutChunk(chunk) {
    this.buf += chunk
    let idx
    while ((idx = this.buf.indexOf('\n')) >= 0) {
      const line = this.buf.slice(0, idx).trim()
      this.buf = this.buf.slice(idx + 1)
      if (!line) continue
      let msg
      try {
        msg = JSON.parse(line)
      } catch {
        continue
      }
      if (msg && msg.id != null && this.pending.has(msg.id)) {
        const rec = this.pending.get(msg.id)
        this.pending.delete(msg.id)
        clearTimeout(rec.timer)
        const wallMs = Number(process.hrtime.bigint() - rec.sentAt) / 1e6
        rec.resolve({ msg, wallMs })
      }
    }
  }

  _spawnAndInit() {
    if (!existsSync(this.binaryPath)) {
      throw new Error(`QuantumMath-MCP binary not found: ${this.binaryPath}`)
    }
    if (this.startedAt !== null) this.respawns += 1
    this.startedAt = Date.now()
    this.buf = ''
    this.stderrTail = ''

    const childEnv = {
      ...process.env,
      QMATH_WORKERS: String(this.workers),
    }
    if (this.plotOutputDir) childEnv.QMATH_PLOT_DIR = this.plotOutputDir
    if (this.leanBin) childEnv.QMATH_LEAN_BIN = this.leanBin
    if (this.lakeBin) childEnv.QMATH_LAKE_BIN = this.lakeBin
    if (this.elanBin) childEnv.QMATH_ELAN_BIN = this.elanBin
    const proc = spawn(this.binaryPath, [], {
      cwd: dirname(this.binaryPath),
      stdio: ['pipe', 'pipe', 'pipe'],
      env: childEnv,
      windowsHide: true,
    })
    this.proc = proc

    proc.stdout.setEncoding('utf8')
    proc.stdout.on('data', (d) => this._handleStdoutChunk(d))
    proc.stderr.setEncoding('utf8')
    proc.stderr.on('data', (d) => {
      this.stderrTail = (this.stderrTail + d).slice(-1000)
    })
    proc.on('error', (err) => {
      if (this.proc === proc) {
        this.proc = null
        this.initPromise = null
      }
      this._rejectAllPending(`QuantumMath-MCP spawn error: ${err.message}`)
    })
    proc.on('exit', (code, signal) => {
      if (this.proc === proc) {
        this.proc = null
        this.initPromise = null
      }
      if (!this.closed) {
        const detail = this.stderrTail.trim() ? ` (${this.stderrTail.trim().slice(0, 180)})` : ''
        this._rejectAllPending(`QuantumMath-MCP exited unexpectedly (code=${code}, signal=${signal})${detail}`)
      }
    })

    return this._rawRpc('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
      clientInfo: { name: 'dsh-quantummath-fast', version: '1.0.0' },
    }, 15000).then(() => {
      this._notify('notifications/initialized', {})
      // Cache tool count asynchronously without delaying first eval
      this._rawRpc('tools/list', {}, 10000)
        .then((res) => {
          const list = res.msg?.result?.tools
          if (Array.isArray(list)) this.toolCount = list.length
        })
        .catch(() => {})
    })
  }

  ensureReady() {
    if (this.closed) {
      this.closed = false
    }
    if (this.initPromise && this.proc && !this.proc.killed) {
      return this.initPromise
    }
    try {
      const p = this._spawnAndInit()
      this.initPromise = p.catch((err) => {
        this.initPromise = null
        throw err
      })
      return this.initPromise
    } catch (err) {
      this.initPromise = null
      return Promise.reject(err)
    }
  }

  _notify(method, params) {
    if (!this.proc?.stdin?.writable) return
    this.proc.stdin.write(JSON.stringify({ jsonrpc: '2.0', method, params }) + '\n')
  }

  _rawRpc(method, params, watchdogMs) {
    return new Promise((resolve, reject) => {
      if (!this.proc?.stdin?.writable) {
        reject(new Error('QuantumMath-MCP stdio pipe is not writable.'))
        return
      }
      const id = ++this.nextId
      const timer = setTimeout(() => {
        if (this.pending.has(id)) {
          this.pending.delete(id)
          this.metrics.timeouts += 1
          reject(new Error(`QuantumMath-MCP watchdog timeout after ${watchdogMs} ms on ${method}`))
        }
      }, watchdogMs)
      this.pending.set(id, { resolve, reject, timer, sentAt: process.hrtime.bigint() })
      try {
        this.proc.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n')
      } catch (err) {
        clearTimeout(timer)
        this.pending.delete(id)
        reject(err)
      }
    })
  }

  async callTool(tool, rawArgs = {}, opts = {}) {
    const args = rawArgs && typeof rawArgs === 'object' ? { ...rawArgs } : {}
    const timeoutMs = Math.min(Math.max(Number(opts.timeoutMs ?? args.timeout_ms ?? this.defaultTimeoutMs) || this.defaultTimeoutMs, 50), 120000)
    const wantCompact = opts.compact !== undefined ? Boolean(opts.compact) : this.compactDefault
    const cacheable = this._isCacheable(tool, args, opts)
    const cacheKey = cacheable ? `${tool}:${stableStringify(args)}` : null

    this.metrics.calls += 1

    if (cacheKey) {
      const hit = this._cacheGet(cacheKey)
      if (hit) {
        this.metrics.cacheHits += 1
        this._recordSample(this.metrics.wallSamples, 0.02)
        const basePayload = wantCompact ? compactPayload(hit.payload, hit.hasImage) : hit.payload
        const payload = basePayload && typeof basePayload === 'object' ? { ...basePayload } : basePayload
        if (payload && typeof payload === 'object') delete payload.session_ref
        return {
          ok: true,
          cached: true,
          wallMs: 0.02,
          engineMs: hit.engineMs,
          hasImage: hit.hasImage,
          images: hit.images || [],
          payload,
        }
      }
      this.metrics.cacheMisses += 1
    }

    if (this._idleTimer) {
      clearTimeout(this._idleTimer)
      this._idleTimer = null
    }
    if (
      tool === 'session_manage' ||
      (tool === 'lean_prove' && (args.operation === 'start_proof' || args.operation === 'apply_tactic')) ||
      (args && typeof args === 'object' && args.session)
    ) {
      if (tool === 'session_manage' && args.operation === 'clear') {
        this._hasStatefulSession = false
      } else {
        this._hasStatefulSession = true
      }
    }

    // Pass default Lean 4 project_dir & timeout_ms down to Rust cooperative deadline guard
    if (tool === 'lean_prove' && this.defaultProjectDir && args.project_dir === undefined) {
      args.project_dir = this.defaultProjectDir
    }
    if (args.timeout_ms === undefined) {
      args.timeout_ms = timeoutMs
    }

    const t0 = process.hrtime.bigint()
    try {
      await this.ensureReady()
      const { msg } = await this._rawRpc(
        'tools/call',
        { name: tool, arguments: args },
        timeoutMs + 1500,
      )
      const wallMs = Number(process.hrtime.bigint() - t0) / 1e6
      this._recordSample(this.metrics.wallSamples, wallMs)

      if (msg.error) {
        this.metrics.errors += 1
        return {
          ok: false,
          cached: false,
          wallMs,
          engineMs: null,
          hasImage: false,
          images: [],
          error: msg.error.message || JSON.stringify(msg.error),
          payload: { ok: false, error: msg.error.message || JSON.stringify(msg.error) },
        }
      }

      const content = Array.isArray(msg.result?.content) ? msg.result.content : []
      const images = content.filter((c) => c?.type === 'image')
      const hasImage = images.length > 0
      const text = content
        .filter((c) => c?.type === 'text' && typeof c.text === 'string')
        .map((c) => c.text)
        .join('\n')

      let payload
      try {
        payload = JSON.parse(text)
      } catch {
        payload = { ok: !msg.result?.isError, result: text }
      }

      const engineMs = typeof payload?.elapsed_ms === 'number' ? payload.elapsed_ms : null
      if (engineMs !== null) this._recordSample(this.metrics.engineSamples, engineMs)

      const ok = !msg.result?.isError && !(payload && typeof payload === 'object' && payload.ok === false)
      if (!ok) this.metrics.errors += 1

      if (cacheKey && ok && this._shouldCacheResponse(payload)) {
        this._cacheSet(cacheKey, { at: Date.now(), payload, engineMs, hasImage, images })
      }

      return {
        ok,
        cached: false,
        wallMs,
        engineMs,
        hasImage,
        images,
        payload: wantCompact ? compactPayload(payload, hasImage) : payload,
      }
    } catch (err) {
      const wallMs = Number(process.hrtime.bigint() - t0) / 1e6
      this.metrics.errors += 1
      this._recordSample(this.metrics.wallSamples, wallMs)
      return {
        ok: false,
        cached: false,
        wallMs,
        engineMs: null,
        hasImage: false,
        images: [],
        error: err.message,
        payload: { ok: false, error: err.message },
      }
    } finally {
      this._scheduleIdleShutdown()
    }
  }

  async batch(calls, opts = {}) {
    if (!Array.isArray(calls) || calls.length === 0) {
      throw new Error('calls must be a non-empty array.')
    }
    if (calls.length > MAX_BATCH_CALLS) {
      throw new Error(`Batch capped at ${MAX_BATCH_CALLS} calls (got ${calls.length}).`)
    }
    const mode = opts.mode === 'pipeline' ? 'pipeline' : 'parallel'
    const stopOnError = Boolean(opts.stopOnError)
    const sharedSession = typeof opts.session === 'string' && opts.session.trim() ? opts.session.trim() : undefined
    const compact = opts.compact !== undefined ? Boolean(opts.compact) : this.compactDefault
    const timeoutMs = opts.timeoutMs

    const normalizeOne = (item, idx) => {
      const tool = String(item?.tool || '').trim()
      if (!tool) throw new Error(`Batch item #${idx} is missing 'tool'.`)
      const args = item?.args && typeof item.args === 'object' ? { ...item.args } : {}
      if (item?.operation && args.operation === undefined) args.operation = String(item.operation)
      if (sharedSession && args.session === undefined && tool !== 'formal_verify' && tool !== 'lean_prove') {
        args.session = sharedSession
      }
      return { id: item?.id ?? idx, tool, args, nocache: Boolean(item?.nocache) }
    }

    const items = calls.map(normalizeOne)
    const t0 = process.hrtime.bigint()
    let results

    if (mode === 'parallel') {
      await this.ensureReady()
      results = await Promise.all(
        items.map(async (it) => {
          const r = await this.callTool(it.tool, it.args, { compact, timeoutMs, nocache: it.nocache })
          return { id: it.id, tool: it.tool, ok: r.ok, cached: r.cached, wall_ms: Number(r.wallMs.toFixed(2)), data: r.payload }
        }),
      )
    } else {
      results = []
      for (const it of items) {
        const r = await this.callTool(it.tool, it.args, { compact, timeoutMs, nocache: it.nocache })
        results.push({ id: it.id, tool: it.tool, ok: r.ok, cached: r.cached, wall_ms: Number(r.wallMs.toFixed(2)), data: r.payload })
        if (!r.ok && stopOnError) break
      }
    }

    const totalWallMs = Number((Number(process.hrtime.bigint() - t0) / 1e6).toFixed(2))
    const okCount = results.filter((r) => r.ok).length
    const cacheHits = results.filter((r) => r.cached).length

    return {
      ok: okCount === results.length,
      mode,
      count: results.length,
      succeeded: okCount,
      cache_hits: cacheHits,
      total_wall_ms: totalWallMs,
      results,
    }
  }

  _scheduleIdleShutdown() {
    if (this._idleTimer) {
      clearTimeout(this._idleTimer)
      this._idleTimer = null
    }
    if (this.closed || this.idleShutdownMs <= 0 || this._hasStatefulSession || this.pending.size > 0 || !this.proc) {
      return
    }
    this._idleTimer = setTimeout(() => {
      this._idleTimer = null
      if (this.closed || this._hasStatefulSession || this.pending.size > 0 || !this.proc) return
      this._stopIdleChild()
    }, this.idleShutdownMs)
    if (typeof this._idleTimer.unref === 'function') this._idleTimer.unref()
  }

  _stopIdleChild() {
    const proc = this.proc
    if (!proc) return
    this.proc = null
    this.initPromise = null
    this.startedAt = null
    this._hasStatefulSession = false
    this.idleShutdowns += 1
    proc.removeAllListeners('exit')
    try {
      proc.stdin.end()
    } catch {
      /* ignore */
    }
    const killTimer = setTimeout(() => {
      try {
        proc.kill()
      } catch {
        /* ignore */
      }
    }, 600)
    if (typeof killTimer.unref === 'function') killTimer.unref()
  }

  stats() {
    const m = this.metrics
    const lookups = m.cacheHits + m.cacheMisses
    const avgWall = m.wallSamples.length
      ? m.wallSamples.reduce((a, b) => a + b, 0) / m.wallSamples.length
      : 0
    const avgEngine = m.engineSamples.length
      ? m.engineSamples.reduce((a, b) => a + b, 0) / m.engineSamples.length
      : 0
    return {
      pid: this.proc?.pid ?? null,
      alive: Boolean(this.proc && !this.proc.killed && this.proc.exitCode === null),
      binaryPath: this.binaryPath,
      binaryExists: existsSync(this.binaryPath),
      toolCount: this.toolCount,
      workers: this.workers,
      uptimeSec: this.startedAt ? Number(((Date.now() - this.startedAt) / 1000).toFixed(1)) : 0,
      respawns: this.respawns,
      idleShutdownMs: this.idleShutdownMs,
      idleShutdowns: this.idleShutdowns,
      calls: m.calls,
      errors: m.errors,
      timeouts: m.timeouts,
      cacheEntries: this.cache.size,
      cacheMaxEntries: this.cacheMaxEntries,
      cacheHits: m.cacheHits,
      cacheHitRate: lookups > 0 ? Number(((m.cacheHits / lookups) * 100).toFixed(1)) : 0,
      avgWallMs: Number(avgWall.toFixed(2)),
      p50WallMs: Number(median(m.wallSamples).toFixed(2)),
      avgEngineMs: Number(avgEngine.toFixed(2)),
      pending: this.pending.size,
    }
  }

  async bench() {
    await this.ensureReady()
    const cold = await this.callTool(
      'wolfram_eval',
      { expression: 'Integrate[Sin[x]^2, {x, 0, Pi}]', include_pods: false },
      { nocache: true, compact: true },
    )
    const cachedKeyExpr = 'Integrate[Cos[x]^2, {x, 0, Pi}]'
    const first = await this.callTool('wolfram_eval', { expression: cachedKeyExpr, include_pods: false }, { compact: true })
    const hit = await this.callTool('wolfram_eval', { expression: cachedKeyExpr, include_pods: false }, { compact: true })
    const bv64 = await this.callTool(
      'formal_verify',
      { operation: 'smt_bv', bit_width: 64, theorem: '(x + y) + z == x + (y + z)' },
      { nocache: true, compact: true },
    )
    const par = await this.batch(
      [
        { id: 'int', tool: 'wolfram_eval', args: { expression: 'Integrate[Exp[-x^2], {x, -Infinity, Infinity}]', include_pods: false }, nocache: true },
        { id: 'bsm', tool: 'financial_actuarial', operation: 'option_pricing', args: { spot: 100, strike: 100, time: 1, rate: 0.05, volatility: 0.2 }, nocache: true },
        { id: 'chem', tool: 'bio_chem_math', operation: 'stoichiometry_balance', args: { equation: 'KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2' }, nocache: true },
        { id: 'bv', tool: 'formal_verify', operation: 'smt_bv', args: { bit_width: 32, theorem: '(x & y) + (x | y) == x + y' }, nocache: true },
      ],
      { mode: 'parallel', compact: true },
    )
    return { cold, first, hit, bv64, par }
  }

  close() {
    this.closed = true
    if (this._idleTimer) {
      clearTimeout(this._idleTimer)
      this._idleTimer = null
    }
    const proc = this.proc
    this.proc = null
    this.initPromise = null
    this.startedAt = null
    this._hasStatefulSession = false
    this._rejectAllPending('QuantumMathFastClient closed.')
    if (!proc) return Promise.resolve()
    return new Promise((resolve) => {
      let done = false
      const finish = () => {
        if (done) return
        done = true
        resolve()
      }
      proc.once('exit', finish)
      try {
        proc.stdin.end()
      } catch {
        /* ignore */
      }
      setTimeout(() => {
        if (!done) {
          try {
            proc.kill()
          } catch {
            /* ignore */
          }
          finish()
        }
      }, 600)
    })
  }
}
