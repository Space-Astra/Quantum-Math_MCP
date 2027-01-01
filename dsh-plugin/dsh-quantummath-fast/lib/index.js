/**
 * dsh-quantummath-fast — DeepSeek Harness Accelerator Plugin for QuantumMath-MCP.
 *
 * Exposes 3 compact native DSH tools (~500 tokens total instead of 40 deferred MCP schemas ≈ 14k),
 * a persistent warm stdio client multiplexing into QuantumMath-MCP's adaptive multi-core Rust pool,
 * in-process LRU caching, token-saving compact payloads, 3 zero-token slash commands,
 * and a KV-cache-safe routing guide.
 */

import { QuantumMathFastClient } from './client.js'

const VERSION = '1.1.0'

// Optional peer dependency: soft-import so bare Node selftests work outside DSH profile.
let z = null
try {
  const mod = await import('@deepseek-ai/schemastery')
  z = mod.default ?? mod
} catch {
  /* bare Node environment */
}

export const name = 'dsh-quantummath-fast'
export const version = VERSION
export const inject = ['tools', 'systemPrompt', 'commands']

export const Config = z
  ? z.object({
      binaryPath: z.string().default('F:\\QuantumMath-MCP\\target\\release\\quantummath-mcp.exe'),
      defaultTimeoutMs: z.number().min(100).max(120000).default(10000),
      cacheMaxEntries: z.number().min(0).max(2048).default(256),
      cacheTtlMs: z.number().min(0).max(3600000).default(300000),
      idleShutdownMs: z.number().min(0).max(3600000).default(300000),
      compactDefault: z.boolean().default(true),
      injectPromptGuide: z.boolean().default(true),
      eagerWarmup: z.boolean().default(false),
    })
  : undefined

const PROMPT_GUIDE = `## QuantumMath Fast Path (\`dsh-quantummath-fast\`)
When computing math, symbolic algebra/calculus, linear algebra, statistics, formal verification, Lean 4 proofs & Lake/Mathlib bridge, AI/DL/RL/Causal/NN-Verify (\`deep_learning_math\`, \`rl_control_ai\`, \`bayesian_causal_ai\`, \`nn_verify\`), quantum math, finance, crypto, ML, OR, geometry, physics, or bio/chem:
- Prefer the 3 compact warm tools over deferred \`QuantumMath-MCP\` MCP search:
  - \`qm_eval\`: single Wolfram / LaTeX / math expression (\`pods: false\` default cuts ~65% tokens).
  - \`qm_batch\`: run 2-32 calls in **1 LLM turn** (\`mode: "parallel"\` uses the adaptive multi-core Rust pool; \`mode: "pipeline"\` shares a stateful \`session\`).
  - \`qm_call\`: call any of the 40 domain tools directly (\`tool\`, \`operation\`, \`args\`). Domain expressions accept both standard \`sin(x)/x\` and Wolfram bracket calls \`Sin[x]/x\`.
- Keep \`compact: true\` (default) and inspect \`is_exact\` / \`exact: null\` vs \`approx\`, and \`status: "UNKNOWN"\` with \`reason: "conflict_limit"|"timeout"\` on \`smt_bv\`.
- No standalone \`QuantumMath-MCP\` MCP entry is needed: \`qm_call\` covers all 40 tools including \`math_plot\` (saves PNG/SVG files and accepts \`include_image: true\`).
- Load skill \`quantummath-fast\` when you need the 40-tool parameter cheatsheet or batch recipes.`

function makeTool(def) {
  return {
    output: {
      schema: { type: 'string' },
      render: (_args, value) => [{ type: 'text', text: String(value) }],
    },
    isConcurrencySafe: () => true,
    ...def,
  }
}

function formatEvalLine(res) {
  const p = res.payload || {}
  if (!res.ok) return `ERR (${res.wallMs.toFixed(2)} ms): ${res.error || p.error || 'unknown error'}`
  const tag = res.cached ? 'CACHE' : `${res.wallMs.toFixed(2)} ms${res.engineMs != null ? ` / engine ${res.engineMs} ms` : ''}`
  const lines = []
  if (p.exact !== undefined && p.exact !== null) lines.push(`exact: ${p.exact}`)
  if (p.approx !== undefined && p.approx !== null && p.approx !== p.exact) lines.push(`approx: ${p.approx}`)
  if (p.latex && p.latex !== p.exact) lines.push(`latex: ${p.latex}`)
  if (!lines.length && p.result !== undefined) lines.push(`result: ${JSON.stringify(p.result)}`)
  if (Array.isArray(p.warnings) && p.warnings.length) lines.push(`warnings: ${p.warnings.join('; ')}`)
  lines.push(`[${tag}]`)
  return lines.join('\n')
}

export function apply(ctx, rawConfig) {
  const config = {
    binaryPath: 'F:\\QuantumMath-MCP\\target\\release\\quantummath-mcp.exe',
    defaultTimeoutMs: 10000,
    cacheMaxEntries: 256,
    cacheTtlMs: 300000,
    idleShutdownMs: 300000,
    compactDefault: true,
    injectPromptGuide: true,
    eagerWarmup: false,
    ...(rawConfig || {}),
  }

  const client = new QuantumMathFastClient(config)

  // Lazy startup by default (0 MB idle until first math call); optional eagerWarmup if configured.
  if (config.eagerWarmup === true) {
    client.ensureReady().catch(() => {})
  }

  // Register clean teardown on plugin dispose
  if (typeof ctx.on === 'function') {
    ctx.on('dispose', () => client.close())
  }

  // 1. Static KV-cache-safe routing hint (~170 tokens)
  if (config.injectPromptGuide !== false && ctx.systemPrompt?.section) {
    ctx.systemPrompt.section({
      name: 'dsh-quantummath-fast:guide',
      order: 45,
      interpolate: false,
      text: PROMPT_GUIDE,
    })
  }

  // 2. Three ultra-compact native DSH tools
  ctx.tools.register(
    makeTool({
      name: 'qm_eval',
      description:
        'Fast warm evaluation on QuantumMath-MCP (Wolfram Language, LaTeX, or standard math). Uses persistent stdio + LRU cache; defaults to pods=false to save ~65% tokens.',
      parameters: {
        type: 'object',
        properties: {
          expression: {
            type: 'string',
            description: 'Wolfram Language, LaTeX, or standard math expression (e.g. "Integrate[Sin[x]^2, {x, 0, Pi}]").',
          },
          session: { type: 'string', description: 'Optional stateful notebook session name (bypasses cache).' },
          digits: { type: 'integer', description: 'Decimal precision digits (default 30, max 2000).' },
          pods: { type: 'boolean', description: 'Include Wolfram|Alpha Pods (default false to save tokens).' },
          timeout_ms: { type: 'integer', description: 'Optional per-call timeout in ms.' },
          nocache: { type: 'boolean', description: 'Bypass LRU cache for this call.' },
        },
        required: ['expression'],
      },
      async execute(args) {
        const payload = {
          expression: String(args.expression || ''),
          include_pods: Boolean(args.pods),
        }
        if (args.session) payload.session = String(args.session)
        if (Number.isFinite(args.digits)) payload.digits = Math.trunc(args.digits)
        if (Number.isFinite(args.timeout_ms)) payload.timeout_ms = Math.trunc(args.timeout_ms)
        const res = await client.callTool('wolfram_eval', payload, {
          compact: !args.pods,
          timeoutMs: args.timeout_ms,
          nocache: Boolean(args.nocache),
        })
        return JSON.stringify({ cached: res.cached, wall_ms: Number(res.wallMs.toFixed(2)), ...res.payload })
      },
    }),
  )

  ctx.tools.register(
    makeTool({
      name: 'qm_batch',
      description:
        'Run 1-32 QuantumMath-MCP tool calls in ONE turn. mode="parallel" multiplexes into the 4-worker Rust pool; mode="pipeline" runs sequentially sharing an optional session.',
      parameters: {
        type: 'object',
        properties: {
          calls: {
            type: 'array',
            description: 'List of tool calls (max 32).',
            items: {
              type: 'object',
              properties: {
                id: { type: 'string', description: 'Optional label for this call result.' },
                tool: { type: 'string', description: 'QuantumMath-MCP tool name (e.g. wolfram_eval, formal_verify, financial_actuarial).' },
                operation: { type: 'string', description: 'Optional operation shortcut merged into args.' },
                args: { type: 'object', description: 'Tool arguments object.' },
                nocache: { type: 'boolean' },
              },
              required: ['tool'],
            },
          },
          mode: { type: 'string', enum: ['parallel', 'pipeline'], description: 'Execution mode (default "parallel").' },
          session: { type: 'string', description: 'Optional shared session name applied to stateful calls.' },
          compact: { type: 'boolean', description: 'Strip pods/null fields (default true).' },
          stop_on_error: { type: 'boolean', description: 'Stop early on error when mode="pipeline".' },
          timeout_ms: { type: 'integer', description: 'Per-call timeout in ms.' },
        },
        required: ['calls'],
      },
      async execute(args) {
        const res = await client.batch(args.calls, {
          mode: args.mode,
          session: args.session,
          compact: args.compact,
          stopOnError: Boolean(args.stop_on_error),
          timeoutMs: args.timeout_ms,
        })
        return JSON.stringify(res)
      },
    }),
  )

  ctx.tools.register(
    makeTool({
      name: 'qm_call',
      description:
        'Call any of the 40 QuantumMath-MCP domain tools directly via the plugin-integrated lazy client + LRU cache (no standalone MCP needed). Load skill `quantummath-fast` for the 40-tool parameter cheatsheet.',
      parameters: {
        type: 'object',
        properties: {
          tool: { type: 'string', description: 'Domain tool name (e.g. linear_algebra, formal_verify, lean_prove, math_plot, deep_learning_math).' },
          operation: { type: 'string', description: 'Optional operation name merged into args.operation.' },
          args: { type: 'object', description: 'Arguments object for the target tool.' },
          compact: { type: 'boolean', description: 'Strip pods/null fields (default true).' },
          include_image: { type: 'boolean', description: 'Include PNG base64 metadata when available (e.g. math_plot, default false).' },
          timeout_ms: { type: 'integer', description: 'Optional per-call timeout in ms.' },
          nocache: { type: 'boolean', description: 'Bypass LRU cache.' },
        },
        required: ['tool'],
      },
      async execute(args) {
        const merged = args.args && typeof args.args === 'object' ? { ...args.args } : {}
        if (args.operation && merged.operation === undefined) merged.operation = String(args.operation)
        const res = await client.callTool(String(args.tool), merged, {
          compact: args.compact,
          timeoutMs: args.timeout_ms,
          nocache: Boolean(args.nocache),
        })
        const out = { cached: res.cached, wall_ms: Number(res.wallMs.toFixed(2)), ...res.payload }
        if (args.include_image && Array.isArray(res.images) && res.images.length) {
          out.images = res.images
        }
        return JSON.stringify(out)
      },
    }),
  )

  // 3. Three zero-token slash commands
  ctx.commands.register({
    name: 'qm',
    description: 'Zero-token instant QuantumMath evaluation via warm stdio client',
    input: { hint: '<Wolfram / LaTeX / math expression>', attachments: false },
    async handler({ rawInput }) {
      const expr = String(rawInput || '').trim()
      if (!expr) return { kind: 'error', text: 'Usage: /qm <expression>  e.g. /qm Integrate[Sin[x]^2, {x, 0, Pi}]' }
      const res = await client.callTool('wolfram_eval', { expression: expr, include_pods: false }, { compact: true })
      return { kind: res.ok ? 'success' : 'error', text: formatEvalLine(res) }
    },
  })

  ctx.commands.register({
    name: 'qm-status',
    description: 'Show QuantumMath-MCP warm client status, PID, cache hit rate, and latency',
    handler() {
      const s = client.stats()
      const lines = [
        `QuantumMath-MCP Fast Client v${VERSION}`,
        `- alive: ${s.alive} (pid=${s.pid ?? 'lazy/idle'}, respawns=${s.respawns}, idleShutdowns=${s.idleShutdowns}, uptime=${s.uptimeSec}s)`,
        `- binary: ${s.binaryPath} (${s.binaryExists ? 'ok' : 'MISSING'})`,
        `- tools: ${s.toolCount ?? 'lazy'}`,
        `- calls: ${s.calls} (errors=${s.errors}, timeouts=${s.timeouts}, pending=${s.pending})`,
        `- cache: ${s.cacheEntries}/${s.cacheMaxEntries} entries, hits=${s.cacheHits}, hitRate=${s.cacheHitRate}%`,
        `- latency: p50=${s.p50WallMs} ms, avgWall=${s.avgWallMs} ms, avgEngine=${s.avgEngineMs} ms`,
      ]
      return { kind: 'success', text: lines.join('\n') }
    },
  })

  ctx.commands.register({
    name: 'qm-bench',
    description: 'Run live latency benchmark on warm eval, LRU cache, 64-bit smt_bv, and 4-way parallel batch',
    async handler() {
      try {
        const b = await client.bench()
        const lines = [
          'QuantumMath-MCP Live Fast-Path Benchmark',
          `- warm eval (nocache): ${b.cold.wallMs.toFixed(2)} ms (engine ${b.cold.engineMs ?? '-'} ms) -> ${b.cold.payload?.exact}`,
          `- cache miss -> hit: ${b.first.wallMs.toFixed(2)} ms -> ${b.hit.wallMs.toFixed(2)} ms (cached=${b.hit.cached})`,
          `- 64-bit smt_bv assoc: ${b.bv64.wallMs.toFixed(2)} ms (engine ${b.bv64.engineMs ?? '-'} ms) -> ${b.bv64.payload?.result?.status}`,
          `- 4-way parallel batch: ${b.par.total_wall_ms} ms total (${b.par.succeeded}/${b.par.count} ok)`,
        ]
        return { kind: 'success', text: lines.join('\n') }
      } catch (err) {
        return { kind: 'error', text: `Benchmark failed: ${err.message}` }
      }
    },
  })

  return { client }
}
