/**
 * Zero-dependency stdio MCP proxy server (`quantummath-fast`) for Antigravity.
 *
 * Exposes 4 ultra-compact tools backed by a single persistent warm QuantumMath-MCP
 * child process (`quantummath-mcp.exe`) with 4-worker parallel batching, stateful
 * session pipelines, LRU caching, and optional inline PNG forwarding.
 *
 * IMPORTANT: Never write logs to stdout; stdout carries JSON-RPC 2.0 frames only.
 */

import { QuantumMathFastClient } from './client.mjs'

const SERVER_NAME = 'quantummath-fast'
const SERVER_VERSION = '1.0.0'

const TOOLS = [
  {
    name: 'qm_eval',
    description:
      'Fast Wolfram/CAS/LaTeX evaluation via warm QuantumMath-MCP (LRU cached, pods stripped by default).',
    inputSchema: {
      type: 'object',
      properties: {
        expression: { type: 'string', description: 'Math/Wolfram/LaTeX expression to evaluate.' },
        session: { type: 'string', description: 'Optional named session (disables cache).' },
        pods: { type: 'boolean', description: 'Include Wolfram pods (default false).' },
        compact: { type: 'boolean', description: 'Strip redundant fields (default true).' },
        timeout_ms: { type: 'number', description: 'Per-call deadline in ms (default 10000).' },
        nocache: { type: 'boolean', description: 'Bypass LRU cache (default false).' },
      },
      required: ['expression'],
    },
  },
  {
    name: 'qm_batch',
    description:
      'Run up to 32 QuantumMath-MCP calls in one round-trip: parallel (4-worker Rust pool) or stateful session pipeline.',
    inputSchema: {
      type: 'object',
      properties: {
        calls: {
          type: 'array',
          description: 'List of calls: { id?, tool, operation?, args?, nocache? }.',
          items: {
            type: 'object',
            properties: {
              id: { type: 'string' },
              tool: { type: 'string' },
              operation: { type: 'string' },
              args: { type: 'object' },
              nocache: { type: 'boolean' },
            },
            required: ['tool'],
          },
        },
        mode: {
          type: 'string',
          enum: ['parallel', 'pipeline'],
          description: 'parallel (default) or sequential pipeline.',
        },
        session: { type: 'string', description: 'Shared session name for pipeline mode.' },
        stop_on_error: { type: 'boolean', description: 'Stop pipeline on first error (default false).' },
        compact: { type: 'boolean', description: 'Compact each result payload (default true).' },
        timeout_ms: { type: 'number', description: 'Per-call deadline in ms.' },
      },
      required: ['calls'],
    },
  },
  {
    name: 'qm_call',
    description:
      'Direct call to any of the 35 QuantumMath-MCP tools with warm reuse, LRU cache, and optional PNG forwarding.',
    inputSchema: {
      type: 'object',
      properties: {
        tool: { type: 'string', description: 'Underlying QuantumMath-MCP tool name (e.g. formal_verify, linear_algebra).' },
        operation: { type: 'string', description: 'Operation name merged into args.operation if unset.' },
        args: { type: 'object', description: 'Arguments passed to the underlying tool.' },
        compact: { type: 'boolean', description: 'Strip redundant fields (default true).' },
        include_image: { type: 'boolean', description: 'Forward inline PNG ImageContent (e.g. for math_plot, default false).' },
        timeout_ms: { type: 'number', description: 'Per-call deadline in ms.' },
        nocache: { type: 'boolean', description: 'Bypass LRU cache (default false).' },
      },
      required: ['tool'],
    },
  },
  {
    name: 'qm_status',
    description:
      'Inspect warm QuantumMath-MCP health, latency metrics, and cache stats. Optionally run live bench or clear cache.',
    inputSchema: {
      type: 'object',
      properties: {
        bench: { type: 'boolean', description: 'Run live fast-path benchmark (default false).' },
        clear_cache: { type: 'boolean', description: 'Clear LRU cache entries (default false).' },
      },
    },
  },
]

const client = new QuantumMathFastClient({
  binaryPath: process.env.QMATH_BIN || 'F:\\QuantumMath-MCP\\target\\release\\quantummath-mcp.exe',
  defaultTimeoutMs: Number(process.env.QMATH_TIMEOUT_MS) || 10000,
  cacheMaxEntries: process.env.QMATH_CACHE_MAX !== undefined ? Number(process.env.QMATH_CACHE_MAX) : 256,
  cacheTtlMs: process.env.QMATH_CACHE_TTL_MS !== undefined ? Number(process.env.QMATH_CACHE_TTL_MS) : 300000,
})

// Eager non-blocking warm-up so the first tool call skips the 60-75 ms cold handshake.
client.ensureReady().catch((err) => {
  process.stderr.write(`[quantummath-fast] warm-up deferred: ${err.message}\n`)
})

function send(obj) {
  process.stdout.write(JSON.stringify(obj) + '\n')
}

function sendResult(id, result) {
  send({ jsonrpc: '2.0', id, result })
}

function sendError(id, code, message) {
  send({ jsonrpc: '2.0', id, error: { code, message } })
}

function textResult(data, isError = false, extraContent = []) {
  return {
    content: [{ type: 'text', text: JSON.stringify(data) }, ...extraContent],
    ...(isError ? { isError: true } : {}),
  }
}

async function handleToolCall(name, rawArgs) {
  const args = rawArgs && typeof rawArgs === 'object' ? rawArgs : {}

  if (name === 'qm_eval') {
    const expression = String(args.expression ?? '').trim()
    if (!expression) return textResult({ ok: false, error: 'expression is required.' }, true)
    const callArgs = {
      expression,
      include_pods: Boolean(args.pods),
    }
    if (args.session) callArgs.session = String(args.session)
    if (args.timeout_ms !== undefined) callArgs.timeout_ms = Number(args.timeout_ms)
    const res = await client.callTool('wolfram_eval', callArgs, {
      compact: args.compact !== undefined ? Boolean(args.compact) : true,
      timeoutMs: args.timeout_ms,
      nocache: Boolean(args.nocache),
    })
    return textResult(
      {
        ...res.payload,
        ok: res.ok,
        cached: res.cached,
        wall_ms: Number(res.wallMs.toFixed(2)),
      },
      !res.ok,
    )
  }

  if (name === 'qm_batch') {
    const batchRes = await client.batch(args.calls, {
      mode: args.mode,
      session: args.session,
      stopOnError: args.stop_on_error,
      compact: args.compact !== undefined ? Boolean(args.compact) : true,
      timeoutMs: args.timeout_ms,
    })
    return textResult(batchRes, !batchRes.ok)
  }

  if (name === 'qm_call') {
    const tool = String(args.tool ?? '').trim()
    if (!tool) return textResult({ ok: false, error: 'tool is required.' }, true)
    const toolArgs = args.args && typeof args.args === 'object' ? { ...args.args } : {}
    if (args.operation && toolArgs.operation === undefined) {
      toolArgs.operation = String(args.operation)
    }
    if (args.timeout_ms !== undefined && toolArgs.timeout_ms === undefined) {
      toolArgs.timeout_ms = Number(args.timeout_ms)
    }
    const res = await client.callTool(tool, toolArgs, {
      compact: args.compact !== undefined ? Boolean(args.compact) : true,
      timeoutMs: args.timeout_ms,
      nocache: Boolean(args.nocache),
    })
    const includeImage = Boolean(args.include_image)
    const extraContent =
      includeImage && Array.isArray(res.images) && res.images.length
        ? res.images.map((img) => ({
            type: 'image',
            data: img.data,
            mimeType: img.mimeType || 'image/png',
          }))
        : []
    return textResult(
      {
        ...res.payload,
        ok: res.ok,
        cached: res.cached,
        wall_ms: Number(res.wallMs.toFixed(2)),
      },
      !res.ok,
      extraContent,
    )
  }

  if (name === 'qm_status') {
    const out = { ok: true }
    if (args.clear_cache) {
      out.cache_cleared = client.clearCache().cleared
    }
    if (args.bench) {
      out.bench = await client.bench()
    }
    out.stats = client.stats()
    return textResult(out, false)
  }

  throw new Error(`Unknown tool: ${name}`)
}

async function handleMessage(msg) {
  if (!msg || typeof msg !== 'object') return
  const hasId = msg.id !== undefined && msg.id !== null
  const method = msg.method

  if (method === 'notifications/initialized' || method === 'notifications/cancelled') {
    return
  }

  if (method === 'initialize') {
    const proto = msg.params?.protocolVersion || '2025-06-18'
    if (hasId) {
      sendResult(msg.id, {
        protocolVersion: proto,
        capabilities: { tools: {} },
        serverInfo: { name: SERVER_NAME, version: SERVER_VERSION },
      })
    }
    return
  }

  if (method === 'ping') {
    if (hasId) sendResult(msg.id, {})
    return
  }

  if (method === 'resources/list') {
    if (hasId) sendResult(msg.id, { resources: [] })
    return
  }

  if (method === 'prompts/list') {
    if (hasId) sendResult(msg.id, { prompts: [] })
    return
  }

  if (method === 'tools/list') {
    if (hasId) sendResult(msg.id, { tools: TOOLS })
    return
  }

  if (method === 'tools/call') {
    const name = msg.params?.name
    const args = msg.params?.arguments
    try {
      const result = await handleToolCall(name, args)
      if (hasId) sendResult(msg.id, result)
    } catch (err) {
      if (hasId) sendResult(msg.id, textResult({ ok: false, error: err.message }, true))
    }
    return
  }

  if (hasId) {
    sendError(msg.id, -32601, `Method not found: ${method}`)
  }
}

let inBuf = ''
let shuttingDown = false
const activeTasks = new Set()

async function shutdown() {
  if (shuttingDown) return
  shuttingDown = true
  // Give brief grace for in-flight RPCs, then close warm child cleanly.
  if (activeTasks.size > 0) {
    await Promise.race([
      Promise.allSettled([...activeTasks]),
      new Promise((r) => setTimeout(r, 800)),
    ])
  }
  await client.close()
  process.exit(0)
}

process.stdin.setEncoding('utf8')
process.stdin.on('data', (chunk) => {
  inBuf += chunk
  let idx
  while ((idx = inBuf.indexOf('\n')) >= 0) {
    const line = inBuf.slice(0, idx).trim()
    inBuf = inBuf.slice(idx + 1)
    if (!line) continue
    let msg
    try {
      msg = JSON.parse(line)
    } catch (err) {
      sendError(null, -32700, `Parse error: ${err.message}`)
      continue
    }
    const p = handleMessage(msg).finally(() => activeTasks.delete(p))
    activeTasks.add(p)
  }
})

process.stdin.on('end', shutdown)
process.stdin.on('close', shutdown)
process.on('SIGINT', shutdown)
process.on('SIGTERM', shutdown)
