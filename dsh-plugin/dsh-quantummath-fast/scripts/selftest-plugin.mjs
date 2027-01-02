/**
 * End-to-end selftest for `dsh-quantummath-fast`:
 * 1. Validates all registered sections, tools (against DSH's own assertSupportedJsonSchema), and commands.
 * 2. Benchmarks cold/warm eval, LRU cache hit, 6-way parallel batch, stateful pipeline,
 *    64-bit smt_bv, conflict_limit UNKNOWN semantics, and slash commands.
 * 3. Verifies clean dispose (no orphan quantummath-mcp.exe process).
 */

import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url))
const PLUGIN_DIR = resolve(SCRIPT_DIR, '..')
const DEFAULT_BIN = 'F:\\QuantumMath-MCP\\target\\release\\quantummath-mcp.exe'
const DSH_SCHEMA_JS = 'C:/AI/.DSH/resources/app.asar/dsh/node_modules/@deepseek-ai/dsh-tools/lib/types/json-schema.js'

async function loadDshValidator() {
  try {
    const mod = await import('file:///' + DSH_SCHEMA_JS)
    return mod.assertSupportedJsonSchema
  } catch (err) {
    console.warn(`[WARN] DSH schema validator unavailable (${err.message}); skipping ASAR check.`)
    return null
  }
}

async function main() {
  const binaryPath = process.env.QMATH_BIN || DEFAULT_BIN
  assert.ok(existsSync(binaryPath), `Binary not found: ${binaryPath}`)

  const assertSupportedJsonSchema = await loadDshValidator()
  const plugin = await import('file:///' + resolve(PLUGIN_DIR, 'lib/index.js').replace(/\\/g, '/'))
  assert.ok(plugin.Config, 'plugin.Config Schemastery schema must be defined for DSH Settings UI')
  const norm = plugin.normalizeConfig({
    mcpService: { workers: 6, defaultTimeoutMs: 15000, eagerWarmup: false, idleShutdownMs: 120000, plotOutputDir: 'F:\\plots' },
    cacheAndTokens: { cacheMaxEntries: 512, compactDefault: false },
    lean4Bridge: { leanBin: 'C:\\lean\\lean.exe', defaultProjectDir: 'F:\\lean-proj' },
  })
  assert.equal(norm.workers, 6)
  assert.equal(norm.defaultTimeoutMs, 15000)
  assert.equal(norm.plotOutputDir, 'F:\\plots')
  assert.equal(norm.cacheMaxEntries, 512)
  assert.equal(norm.compactDefault, false)
  assert.equal(norm.leanBin, 'C:\\lean\\lean.exe')
  assert.equal(norm.defaultProjectDir, 'F:\\lean-proj')
  console.log('OK   DSH Settings UI Config schema loaded & normalizeConfig verified')

  const sections = []
  const tools = new Map()
  const commands = new Map()
  const disposers = []
  const seen = { section: new Set(), tool: new Set(), command: new Set() }

  const ctx = {
    on(event, fn) {
      if (event === 'dispose' && typeof fn === 'function') disposers.push(fn)
    },
    systemPrompt: {
      section(s) {
        assert.ok(s && typeof s.name === 'string' && s.name, 'section name invalid')
        assert.ok(!seen.section.has(s.name), `duplicate section: ${s.name}`)
        assert.ok(Number.isFinite(s.order), `section order invalid: ${s.name}`)
        assert.ok(typeof s.text === 'string' || typeof s.text === 'function', `section text invalid: ${s.name}`)
        seen.section.add(s.name)
        sections.push(s)
      },
      context() {},
      variable() {},
    },
    tools: {
      register(d) {
        assert.match(d.name, /^[a-z][a-z0-9_]*$/, `bad tool name: ${d.name}`)
        assert.ok(!seen.tool.has(d.name), `duplicate tool: ${d.name}`)
        assert.ok(d.description && d.description.trim(), `missing description: ${d.name}`)
        assert.equal(typeof d.execute, 'function', `missing execute: ${d.name}`)
        assert.equal(typeof d.output?.render, 'function', `missing output.render: ${d.name}`)
        if (assertSupportedJsonSchema) {
          assertSupportedJsonSchema(d.parameters)
          assertSupportedJsonSchema(d.output.schema)
        }
        seen.tool.add(d.name)
        tools.set(d.name, d)
      },
    },
    commands: {
      register(c) {
        assert.match(c.name, /^[a-z][a-z0-9_-]*$/, `bad command name: ${c.name}`)
        assert.ok(!seen.command.has(c.name), `duplicate command: ${c.name}`)
        assert.ok(typeof c.description === 'string' && c.description.trim(), `missing command description: ${c.name}`)
        if (c.input !== undefined) {
          assert.equal(typeof c.input.hint, 'string', `command hint must be string: ${c.name}`)
          assert.ok(c.input.hint.trim(), `command hint empty: ${c.name}`)
        }
        assert.equal(typeof c.handler, 'function', `missing command handler: ${c.name}`)
        seen.command.add(c.name)
        commands.set(c.name, c)
      },
    },
  }

  const handle = plugin.apply(ctx, { binaryPath, eagerWarmup: false, idleShutdownMs: 250 })
  assert.equal(handle.client.stats().alive, false, 'plugin must start lazily with 0 resident processes')
  console.log(
    `OK   contracts (${sections.length} section, ${tools.size} tools, ${commands.size} commands, lazy=true${assertSupportedJsonSchema ? ', DSH assertSupportedJsonSchema PASS' : ''})`,
  )

  try {
    // 1. qm_eval triggers lazy spawn -> LRU hit (session_ref stripped)
    const r1 = JSON.parse(await tools.get('qm_eval').execute({ expression: 'Integrate[Sin[x]^2, {x, 0, Pi}]' }))
    assert.equal(r1.ok, true)
    assert.equal(r1.cached, false)
    assert.equal(r1.exact, 'pi/2')
    assert.equal(r1.pods, undefined, 'compact mode must strip pods')

    const r2 = JSON.parse(await tools.get('qm_eval').execute({ expression: 'Integrate[Sin[x]^2, {x, 0, Pi}]' }))
    assert.equal(r2.ok, true)
    assert.equal(r2.cached, true)
    assert.equal(r2.session_ref, undefined, 'cache hit must strip stale session_ref')
    assert.ok(r2.wall_ms < 1.0, `cache hit too slow: ${r2.wall_ms} ms`)
    console.log(`OK   qm_eval miss=${r1.wall_ms} ms -> hit=${r2.wall_ms} ms (exact=${r1.exact}, session_ref stripped)`)

    // 2. qm_batch 6-call parallel burst across 6 domains
    const par = JSON.parse(
      await tools.get('qm_batch').execute({
        mode: 'parallel',
        calls: [
          { id: 'gauss', tool: 'wolfram_eval', args: { expression: 'Integrate[Exp[-x^2], {x, -Infinity, Infinity}]', include_pods: false }, nocache: true },
          { id: 'bsm', tool: 'financial_actuarial', operation: 'option_pricing', args: { spot: 100, strike: 100, time: 1, rate: 0.05, volatility: 0.2 }, nocache: true },
          { id: 'chem', tool: 'bio_chem_math', operation: 'stoichiometry_balance', args: { equation: 'KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2' }, nocache: true },
          { id: 'bv64', tool: 'formal_verify', operation: 'smt_bv', args: { bit_width: 64, theorem: '(x + y) + z == x + (y + z)' }, nocache: true },
          { id: 'sr', tool: 'physics_engineering', operation: 'special_relativity', args: { beta: 0.6 }, nocache: true },
          { id: 'hung', tool: 'operations_research', operation: 'assignment_hungarian', args: { cost_matrix: [[9, 2, 7], [6, 4, 3], [5, 8, 1]] }, nocache: true },
        ],
      }),
    )
    assert.equal(par.ok, true, JSON.stringify(par))
    assert.equal(par.succeeded, 6)
    const byId = Object.fromEntries(par.results.map((r) => [r.id, r.data]))
    assert.equal(byId.gauss.exact, 'sqrt(pi)')
    assert.deepEqual(byId.chem.result.coefficients, ['2', '16', '2', '2', '8', '5'])
    assert.equal(byId.bv64.result.status, 'PROVED')
    assert.equal(byId.sr.result.gamma, 1.25)
    assert.equal(byId.hung.result.total_cost, 9)
    console.log(`OK   qm_batch 6-way parallel: total=${par.total_wall_ms} ms (bv64=${byId.bv64.elapsed_ms} ms)`)

    // 3. qm_batch stateful session pipeline
    const pipe = JSON.parse(
      await tools.get('qm_batch').execute({
        mode: 'pipeline',
        session: 'selftest_pipe',
        stop_on_error: true,
        calls: [
          { id: 'def', tool: 'session_manage', operation: 'define_var', args: { name: 'k_pipe', value: '7' } },
          { id: 'use', tool: 'wolfram_eval', args: { expression: 'k_pipe^2 + 1', include_pods: false } },
          { id: 'sol', tool: 'equation_solve', operation: 'solve', args: { equation: 'x^2 - 5*x + 6 == 0', variable: 'x' } },
        ],
      }),
    )
    assert.equal(pipe.ok, true, JSON.stringify(pipe))
    assert.equal(pipe.cache_hits, 0, 'pipeline with session must not hit cache')
    assert.equal(pipe.results[1].data.exact, '50')
    console.log(`OK   qm_batch 3-step pipeline: total=${pipe.total_wall_ms} ms`)

    // 4. qm_call conflict_limit UNKNOWN semantics (not cached!)
    const unk = JSON.parse(
      await tools.get('qm_call').execute({
        tool: 'formal_verify',
        operation: 'smt_bv',
        args: { bit_width: 32, theorem: '(x & y) + (x | y) == x + y', max_conflicts: 1 },
      }),
    )
    assert.equal(unk.ok, true)
    assert.equal(unk.result.status, 'UNKNOWN')
    assert.equal(unk.result.reason, 'conflict_limit')
    assert.equal(unk.result.valid, null)
    console.log(`OK   qm_call smt_bv max_conflicts=1 -> status=${unk.result.status}, reason=${unk.result.reason}`)

    // 4b. Wolfram bracket calls in domain tools + Lean 4 toolchain/dual-verify bridge
    const lim = JSON.parse(
      await tools.get('qm_call').execute({
        tool: 'calculus_limits_series',
        operation: 'limit',
        args: { expression: 'Sin[x]/x', variable: 'x', point: 0 },
      }),
    )
    assert.equal(lim.ok, true, JSON.stringify(lim))
    assert.equal(lim.exact, '1')

    const ls = JSON.parse(
      await tools.get('qm_call').execute({ tool: 'lean_prove', operation: 'lean_status', args: {} }),
    )
    assert.equal(ls.ok, true, JSON.stringify(ls))
    assert.equal(ls.result.builtin_kernel.ready, true)

    const vw = JSON.parse(
      await tools.get('qm_call').execute({
        tool: 'lean_prove',
        operation: 'verify_with_lean4',
        args: { script: 'theorem t_ok (P : Prop) (h : P) : P := h' },
      }),
    )
    assert.equal(vw.ok, true, JSON.stringify(vw))
    assert.equal(vw.result.builtin_valid, true)
    console.log(`OK   Sin[x]/x limit=${lim.exact}, lean_status.external=${ls.result.lean_available}, verify_with_lean4=${vw.result.status}`)

    // 5. Slash commands
    const qmCmd = await commands.get('qm').handler({ rawInput: 'Factor[x^2 - 9]' })
    assert.equal(qmCmd.kind, 'success')
    assert.ok(qmCmd.text.includes('3'), qmCmd.text)

    const statusCmd = commands.get('qm-status').handler({ rawInput: '' })
    assert.equal(statusCmd.kind, 'success')
    console.log('--- /qm-status ---\n' + statusCmd.text)

    const benchCmd = await commands.get('qm-bench').handler({ rawInput: '' })
    assert.equal(benchCmd.kind, 'success')
    console.log('--- /qm-bench ---\n' + benchCmd.text)

    // 6. Verify idle auto-shutdown releases child process & next call transparently respawns
    await tools.get('qm_call').execute({ tool: 'session_manage', operation: 'clear', args: { session: 'selftest_pipe' } })
    await new Promise((r) => setTimeout(r, 450))
    const idleStats = handle.client.stats()
    assert.equal(idleStats.alive, false, `expected idle shutdown after 450ms, got alive=${idleStats.alive}`)
    assert.ok(idleStats.idleShutdowns >= 1, `expected idleShutdowns >= 1, got ${idleStats.idleShutdowns}`)
    const rAfter = JSON.parse(await tools.get('qm_eval').execute({ expression: '2 + 3', nocache: true }))
    assert.equal(rAfter.exact, '5')
    console.log(`OK   idle auto-shutdown (count=${idleStats.idleShutdowns}) -> transparent respawn (2+3=${rAfter.exact})`)
  } finally {
    for (const d of disposers) await d()
  }

  console.log('\nALL DSH-QUANTUMMATH-FAST SELFTESTS PASSED!')
}

main().catch((err) => {
  console.error('FATAL:', err)
  process.exitCode = 1
})
