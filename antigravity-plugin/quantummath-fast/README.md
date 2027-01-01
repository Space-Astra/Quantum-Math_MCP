# QuantumMath Fast (Antigravity Plugin)

Self-contained, low-resource Antigravity plugin bundle for **QuantumMath-MCP** (40 pure-Rust math, CAS, formal verification, `math_verify`, Lean 4 + Lake/Mathlib bridge, AI/DL/RL/Causal/NN-Verify, and cross-domain tools).

## What's Inside

- **`mcp_config.json` (Direct Native Rust `--fast-mcp` + Persistent `${PLUGIN_DATA}`)**: Launches `quantummath-mcp.exe --fast-mcp --data-dir=${PLUGIN_DATA}` directly inside the plugin — **zero Node.js proxy wrapper** and **no duplicate standalone `quantummath` MCP instance**:
  - `qm_eval` — fast Wolfram/CAS/LaTeX evaluation (`pods: false`, LRU cached, stale `session_ref` stripped on cache hits)
  - `qm_batch` — `parallel` (bounded multi-worker Rust pool) or stateful `pipeline` (`session`) batching up to 32 calls in one round-trip
  - `qm_call` — direct dispatch to all 40 underlying engines (supports `include_image: true` for `math_plot`)
  - `qm_status` — live health, latency p50/avg, worker count, cache hit rate, optional `bench: true` and `clear_cache: true`
  - `qm_config` (**MCP App 配置页**) — interactive configuration & telemetry page (`ui://quantummath/config.html`) accessible from Antigravity's **left sidebar**, **side pane `+` menu** (**QuantumMath MCP 配置**), or by calling `qm_config`. Persists `fast_config.json` inside `${PLUGIN_DATA}` (live workers, timeout, LRU cache size/TTL, `compact_default`, Lean 4 / Lake / Elan paths, default Lake project, live benchmark, and quick sandbox).
  - Also serves all 8 math/verification MCP Resource guides and 7 MCP Prompts directly inside the same single process.
- **`rules/AGENTS.md`**: Always-on concise routing & exactness rules.
- **`skills/quantummath-fast/`**: Progressive-disclosure skill with complete 40-tool `operation` cheatsheet and batch recipes.

## Install / Update

```powershell
powershell -ExecutionPolicy Bypass -File f:\QuantumMath-MCP\antigravity-plugin\quantummath-fast\scripts\install-to-antigravity.ps1
```
