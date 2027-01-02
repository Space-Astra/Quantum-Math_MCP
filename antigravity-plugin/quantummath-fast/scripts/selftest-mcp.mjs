/**
 * End-to-end stdio JSON-RPC 2.0 selftest for the native Rust `quantummath-mcp --fast-mcp` plugin server.
 *
 * Tests:
 * 1. Handshake (`initialize`) & `tools/list` (exact 4 tools) & `resources/list` (8 guides)
 * 2. `qm_eval` miss -> LRU cache hit (< 1 ms, exact="pi/2", pods stripped, session_ref stripped)
 * 3. `qm_batch` 6-way parallel burst (incl. 64-bit `x * y == y * x` and symbolic `det`)
 * 4. `qm_batch` 3-step stateful pipeline (`cache_hits === 0`, result "50")
 * 5. `qm_call` 64-bit `x*(y+z)==x*y+x*z` `timeout_ms: 50` -> UNKNOWN / reason="timeout"
 * 6. `qm_call` 32-bit `(x&y)+(x|y)==x+y` `max_conflicts: 1` -> UNKNOWN / reason="conflict_limit"
 * 7. `qm_status` with `bench: true` (mode="native_rust_fast_mcp", respawns === 0, toolCount === 40)
 * 8. Graceful exit on `stdin.end()` within 2s (no orphan child)
 */

import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import readline from 'node:readline'

const BIN_PATH = process.env.QMATH_BIN || 'F:\\QuantumMath-MCP\\target\\release\\quantummath-mcp.exe'

async function main() {
  assert.ok(existsSync(BIN_PATH), `Binary not found: ${BIN_PATH}`)
  const dataDir = mkdtempSync(join(tmpdir(), 'qmath-fast-cfg-'))
  const newDataDir = mkdtempSync(join(tmpdir(), 'qmath-fast-data2-'))
  const plotDir = mkdtempSync(join(tmpdir(), 'qmath-fast-plots-'))
  const pluginRoot = mkdtempSync(join(tmpdir(), 'qmath-fast-plugin-'))
  writeFileSync(
    join(pluginRoot, 'mcp_config.json'),
    JSON.stringify({ mcpServers: { 'quantummath-fast': { command: BIN_PATH, args: ['--fast-mcp'] } } }, null, 2),
    'utf8',
  )

  const child = spawn(BIN_PATH, ['--fast-mcp', `--plugin-root=${pluginRoot}`, `--data-dir=${dataDir}`], {
    stdio: ['pipe', 'pipe', 'pipe'],
    env: { ...process.env, QMATH_WORKERS: '4' },
    windowsHide: true,
  })

  let stderrTail = ''
  child.stderr.setEncoding('utf8')
  child.stderr.on('data', (d) => {
    stderrTail = (stderrTail + d).slice(-1000)
  })

  const pending = new Map()
  let nextId = 1
  const rl = readline.createInterface({ input: child.stdout })
  rl.on('line', (line) => {
    const trimmed = line.trim()
    if (!trimmed) return
    const msg = JSON.parse(trimmed)
    if (msg.id != null && pending.has(msg.id)) {
      const rec = pending.get(msg.id)
      pending.delete(msg.id)
      clearTimeout(rec.timer)
      if (msg.error) rec.reject(new Error(`RPC error: ${JSON.stringify(msg.error)}`))
      else rec.resolve(msg)
    }
  })

  function rpc(method, params = {}, timeoutMs = 15000) {
    const id = nextId++
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id)
        reject(new Error(`RPC timeout (${timeoutMs} ms) on ${method}; stderr=${stderrTail}`))
      }, timeoutMs)
      pending.set(id, { resolve, reject, timer })
      child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n')
    })
  }

  async function callTool(name, args = {}) {
    const msg = await rpc('tools/call', { name, arguments: args })
    const text = msg.result.content.filter((c) => c.type === 'text').map((c) => c.text).join('\n')
    return { raw: msg.result, data: JSON.parse(text) }
  }

  try {
    // 1. Handshake + tools/list
    const init = await rpc('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
      clientInfo: { name: 'selftest-mcp', version: '1.0.0' },
    })
    assert.equal(init.result.serverInfo.name, 'quantummath-fast')
    child.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n')

    const list = await rpc('tools/list')
    const toolMap = Object.fromEntries(list.result.tools.map((t) => [t.name, t]))
    const modelTools = list.result.tools
      .filter((t) => !t._meta?.ui?.visibility || t._meta.ui.visibility.includes('model'))
      .map((t) => t.name)
      .sort()
    const appOnlyTools = list.result.tools
      .filter((t) => Array.isArray(t._meta?.ui?.visibility) && !t._meta.ui.visibility.includes('model'))
      .map((t) => t.name)
      .sort()
    assert.deepEqual(modelTools, ['qm_batch', 'qm_call', 'qm_config', 'qm_eval', 'qm_status'])
    assert.deepEqual(appOnlyTools, ['qm_app_action', 'qm_app_get_config', 'qm_app_save_config'])
    assert.equal(toolMap.qm_config._meta?.ui?.resourceUri, 'ui://quantummath/config.html')
    const entryTypes = (toolMap.qm_config._meta?.['com.google.antigravity/ui']?.entrypoints || []).map((e) => e.type).sort()
    assert.deepEqual(entryTypes, ['aux_pane', 'global'])

    const resList = await rpc('resources/list')
    assert.equal(resList.result.resources.length, 9, 'expected 9 MCP resources incl. config app')
    const appRes = await rpc('resources/read', { uri: 'ui://quantummath/config.html' })
    assert.equal(appRes.result.contents[0].mimeType, 'text/html;profile=mcp-app')
    assert.ok(appRes.result.contents[0].text.includes('<!DOCTYPE html>'))
    console.log(`OK   tools/list (model=${modelTools.join(',')}; appOnly=${appOnlyTools.join(',')}), resources=${resList.result.resources.length}`)

    // 1b. MCP App config open, path editing & mcp_config.json sync, browse_fs, invalid-path guard, probe_lean, test_eval
    const cfgOpen = await rpc('tools/call', { name: 'qm_config', arguments: {} })
    assert.equal(cfgOpen.result.isError, false)
    assert.ok(cfgOpen.result.structuredContent?.config)
    assert.ok(cfgOpen.result.structuredContent?.path_checks?.binary_path?.is_file)

    const badSave = await rpc('tools/call', {
      name: 'qm_app_save_config',
      arguments: { config: { binary_path: 'Z:\\__nonexistent__\\quantummath-mcp.exe' } },
    })
    assert.equal(badSave.result.isError, true, 'non-existent binary_path must be rejected')

    const cfgSave = await rpc('tools/call', {
      name: 'qm_app_save_config',
      arguments: {
        config: {
          binary_path: BIN_PATH,
          data_dir: newDataDir,
          plot_output_dir: plotDir,
          default_timeout_ms: 12345,
          cache_max_entries: 128,
          compact_default: true,
        },
      },
    })
    assert.equal(cfgSave.result.isError, false, JSON.stringify(cfgSave))
    assert.equal(cfgSave.result.structuredContent.persisted, true)
    assert.equal(cfgSave.result.structuredContent.mcp_config_updated, true)
    assert.equal(cfgSave.result.structuredContent.config.default_timeout_ms, 12345)
    const persistedJson = JSON.parse(readFileSync(join(newDataDir, 'fast_config.json'), 'utf8'))
    assert.equal(persistedJson.default_timeout_ms, 12345)
    assert.equal(persistedJson.plot_output_dir, plotDir)
    const syncedMcp = JSON.parse(readFileSync(join(pluginRoot, 'mcp_config.json'), 'utf8'))
    assert.equal(syncedMcp.mcpServers['quantummath-fast'].command, BIN_PATH)
    assert.ok(syncedMcp.mcpServers['quantummath-fast'].args.includes(`--data-dir=${newDataDir}`))
    assert.equal(syncedMcp.mcpServers['quantummath-fast'].env.QMATH_PLOT_DIR, plotDir)

    const actBrowse = await rpc('tools/call', {
      name: 'qm_app_action',
      arguments: { action: 'browse_fs', path: '', kind: 'dir' },
    })
    assert.equal(actBrowse.result.isError, false)
    assert.ok(actBrowse.result.structuredContent.action_result.drives.length >= 1)
    assert.ok(actBrowse.result.structuredContent.action_result.entries.length >= 1)

    const actEval = await rpc('tools/call', {
      name: 'qm_app_action',
      arguments: { action: 'test_eval', expression: '__LIMIT_SINX__' },
    })
    assert.equal(actEval.result.result?.isError ?? actEval.result.isError, false)
    assert.equal(actEval.result.structuredContent.action_result.exact, '1')
    const actProbe = await rpc('tools/call', {
      name: 'qm_app_action',
      arguments: { action: 'probe_lean' },
    })
    assert.equal(actProbe.result.isError, false)
    assert.equal(typeof actProbe.result.structuredContent.lean_status.lean_available, 'boolean')
    console.log('OK   MCP App paths & FS browser (sync mcp_config.json, invalid-path guard, browse_fs, probe_lean, test_eval)')

    // 2. qm_eval miss -> LRU cache hit
    const r1 = (await callTool('qm_eval', { expression: 'Integrate[Sin[x]^2, {x, 0, Pi}]' })).data
    assert.equal(r1.ok, true)
    assert.equal(r1.cached, false)
    assert.equal(r1.exact, 'pi/2')
    assert.equal(r1.pods, undefined, 'pods must be stripped by default')

    const r2 = (await callTool('qm_eval', { expression: 'Integrate[Sin[x]^2, {x, 0, Pi}]' })).data
    assert.equal(r2.ok, true)
    assert.equal(r2.cached, true)
    assert.equal(r2.session_ref, undefined, 'cache hit must strip stale session_ref')
    assert.ok(r2.wall_ms < 1.0, `cache hit too slow: ${r2.wall_ms} ms`)
    console.log(`OK   qm_eval miss=${r1.wall_ms} ms -> hit=${r2.wall_ms} ms (exact=${r1.exact}, session_ref stripped)`)

    // 3. qm_batch 6-way parallel
    const par = (
      await callTool('qm_batch', {
        mode: 'parallel',
        calls: [
          { id: 'gauss', tool: 'wolfram_eval', args: { expression: 'Integrate[Exp[-x^2], {x, -Infinity, Infinity}]', include_pods: false }, nocache: true },
          { id: 'bsm', tool: 'financial_actuarial', operation: 'option_pricing', args: { spot: 100, strike: 100, time: 1, rate: 0.05, volatility: 0.2 }, nocache: true },
          { id: 'chem', tool: 'bio_chem_math', operation: 'stoichiometry_balance', args: { equation: 'KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2' }, nocache: true },
          { id: 'bv64', tool: 'formal_verify', operation: 'smt_bv', args: { bit_width: 64, theorem: 'x * y == y * x' }, nocache: true },
          { id: 'det', tool: 'linear_algebra', operation: 'det', args: { matrix: [['a', 'b'], ['c', 'd']] }, nocache: true },
          { id: 'hung', tool: 'operations_research', operation: 'assignment_hungarian', args: { cost_matrix: [[9, 2, 7], [6, 4, 3], [5, 8, 1]] }, nocache: true },
        ],
      })
    ).data
    assert.equal(par.ok, true, JSON.stringify(par))
    assert.equal(par.succeeded, 6)
    const byId = Object.fromEntries(par.results.map((r) => [r.id, r.data]))
    assert.equal(byId.gauss.exact, 'sqrt(pi)')
    assert.deepEqual(byId.chem.result.coefficients, ['2', '16', '2', '2', '8', '5'])
    assert.equal(byId.bv64.result.status, 'PROVED')
    assert.equal(byId.det.result.mode, 'symbolic')
    assert.equal(byId.hung.result.total_cost, 9)
    console.log(`OK   qm_batch 6-way parallel: total=${par.total_wall_ms} ms (bv64=${byId.bv64.elapsed_ms} ms, det=${byId.det.result.exact})`)

    // 4. qm_batch stateful pipeline
    const pipe = (
      await callTool('qm_batch', {
        mode: 'pipeline',
        session: 'agy_pipe',
        stop_on_error: true,
        calls: [
          { id: 'def', tool: 'session_manage', operation: 'define_var', args: { name: 'k_pipe', value: '7' } },
          { id: 'use', tool: 'wolfram_eval', args: { expression: 'k_pipe^2 + 1', include_pods: false } },
          { id: 'sol', tool: 'equation_solve', operation: 'solve', args: { equation: 'x^2 - 5*x + 6 == 0', variable: 'x' } },
        ],
      })
    ).data
    assert.equal(pipe.ok, true, JSON.stringify(pipe))
    assert.equal(pipe.cache_hits, 0)
    assert.equal(pipe.results[1].data.exact, '50')
    console.log(`OK   qm_batch 3-step pipeline: total=${pipe.total_wall_ms} ms`)

    // 5. qm_call real 64-bit wall-clock timeout
    const to = (
      await callTool('qm_call', {
        tool: 'formal_verify',
        operation: 'smt_bv',
        args: { bit_width: 64, theorem: 'x * (y + z) == x * y + x * z', timeout_ms: 50 },
      })
    ).data
    assert.equal(to.ok, true, JSON.stringify(to))
    assert.equal(to.result.status, 'UNKNOWN')
    assert.equal(to.result.reason, 'timeout')
    assert.equal(to.result.valid, null)
    console.log(`OK   qm_call smt_bv 64-bit timeout_ms=50 -> status=${to.result.status}, reason=${to.result.reason} (${to.elapsed_ms} ms)`)

    // 6. qm_call conflict_limit UNKNOWN semantics
    const cl = (
      await callTool('qm_call', {
        tool: 'formal_verify',
        operation: 'smt_bv',
        args: { bit_width: 32, theorem: '(x & y) + (x | y) == x + y', max_conflicts: 1 },
      })
    ).data
    assert.equal(cl.ok, true, JSON.stringify(cl))
    assert.equal(cl.result.status, 'UNKNOWN')
    assert.equal(cl.result.reason, 'conflict_limit')
    assert.equal(cl.result.valid, null)
    console.log(`OK   qm_call smt_bv max_conflicts=1 -> status=${cl.result.status}, reason=${cl.result.reason}`)

    // 6b. qm_call math_verify (36th tool) & lean_prove.auto_prove
    const mv = (
      await callTool('qm_call', {
        tool: 'math_verify',
        operation: 'verify_ode',
        args: { ode: "y'' + y == 0", solution: 'cos(x)', initial_conditions: [{ x: 0, y: 1, yp: 0 }] },
      })
    ).data
    assert.equal(mv.ok, true, JSON.stringify(mv))
    assert.equal(mv.result.status, 'PROVED')

    const ap = (
      await callTool('qm_call', {
        tool: 'lean_prove',
        operation: 'auto_prove',
        args: { goal: '∀ (P Q : Prop), P ∧ Q → Q ∧ P' },
      })
    ).data
    assert.equal(ap.ok, true, JSON.stringify(ap))
    assert.equal(ap.result.status, 'QED')
    console.log(`OK   qm_call math_verify.verify_ode=${mv.result.status}, lean_prove.auto_prove=${ap.result.status}`)

    // 6b2. Wolfram bracket calls in domain tools + Lean 4 toolchain/dual-verify bridge
    const lim = (
      await callTool('qm_call', {
        tool: 'calculus_limits_series',
        operation: 'limit',
        args: { expression: 'Sin[x]/x', variable: 'x', point: 0 },
      })
    ).data
    assert.equal(lim.ok, true, JSON.stringify(lim))
    assert.equal(lim.exact, '1')

    const ls = (
      await callTool('qm_call', { tool: 'lean_prove', operation: 'lean_status', args: {} })
    ).data
    assert.equal(ls.ok, true, JSON.stringify(ls))
    assert.equal(ls.result.builtin_kernel.ready, true)

    const vw = (
      await callTool('qm_call', {
        tool: 'lean_prove',
        operation: 'verify_with_lean4',
        args: { script: 'theorem t_ok (P : Prop) (h : P) : P := h' },
      })
    ).data
    assert.equal(vw.ok, true, JSON.stringify(vw))
    assert.equal(vw.result.builtin_valid, true)
    console.log(`OK   Sin[x]/x limit=${lim.exact}, lean_status.external=${ls.result.lean_available}, verify_with_lean4=${vw.result.status}`)

    // 6c. qm_call AI tools (37-40): deep_learning_math & nn_verify
    const dl = (
      await callTool('qm_call', {
        tool: 'deep_learning_math',
        operation: 'attention_transformer',
        args: { sub_op: 'rope', x: [1.0, 2.0, 3.0, 4.0], position: 5 },
      })
    ).data
    assert.equal(dl.ok, true, JSON.stringify(dl))
    assert.ok(dl.result.norm_error < 1e-12)

    const nv = (
      await callTool('qm_call', {
        tool: 'nn_verify',
        operation: 'exact_relu_smt',
        args: {
          layers: [
            { weights: [[1.0, 1.0], [-1.0, 1.0]], biases: [0.5, 0.5], activation: 'relu' },
            { weights: [[2.0, 1.0], [-1.0, -1.0]], biases: [1.0, -2.0], activation: 'linear' },
          ],
          center: [0.5, 0.5],
          epsilon: 0.2,
          true_label: 0,
        },
      })
    ).data
    assert.equal(nv.ok, true, JSON.stringify(nv))
    assert.equal(nv.result.status, 'SAFE_PROVED')
    console.log(`OK   qm_call deep_learning_math.rope norm_err=${dl.result.norm_error.toExponential(1)}, nn_verify.exact_relu_smt=${nv.result.status}`)

    // 7. qm_status with live bench
    const st = (await callTool('qm_status', { bench: true })).data
    assert.equal(st.ok, true)
    assert.equal(st.stats.respawns, 0, `unexpected respawns: ${st.stats.respawns}`)
    assert.equal(st.stats.mode, 'native_rust_fast_mcp')
    assert.equal(st.stats.toolCount, 40, `expected 40 tools, got ${st.stats.toolCount}`)
    console.log(
      `OK   qm_status (alive=${st.stats.alive}, respawns=${st.stats.respawns}, tools=${st.stats.toolCount}, p50=${st.stats.p50WallMs} ms, avgEngine=${st.stats.avgEngineMs} ms, cacheHitRate=${st.stats.cacheHitRate}%)`,
    )
    console.log(`     bench: ${JSON.stringify(st.bench)}`)

    // 8. Graceful exit on stdin.end() within 2s
    const exitCode = await new Promise((resolve, reject) => {
      const t = setTimeout(() => reject(new Error('Proxy did not exit cleanly within 2000 ms')), 2000)
      child.once('exit', (code) => {
        clearTimeout(t)
        resolve(code)
      })
      child.stdin.end()
    })
    assert.equal(exitCode, 0, `expected exit code 0, got ${exitCode}`)
    console.log('OK   clean shutdown (exit code 0)')
    console.log('\nALL ANTIGRAVITY QUANTUMMATH-FAST MCP SELFTESTS PASSED!')
  } finally {
    rl.close()
    for (const d of [dataDir, newDataDir, plotDir, pluginRoot]) {
      rmSync(d, { recursive: true, force: true })
    }
    try {
      child.stdin.end()
    } catch {
      /* ignore */
    }
    if (child.exitCode === null) {
      child.kill()
    }
  }
}

main().catch((err) => {
  console.error('FATAL:', err)
  process.exitCode = 1
})
