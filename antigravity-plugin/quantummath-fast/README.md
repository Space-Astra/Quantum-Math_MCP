# QuantumMath Fast (Antigravity Plugin)

Self-contained, low-resource Antigravity plugin bundle for **QuantumMath-MCP** (40 pure-Rust math, CAS, formal verification, `math_verify`, Lean 4 + Lake/Mathlib bridge, AI/DL/RL/Causal/NN-Verify, and cross-domain tools).

## What's Inside

- **`mcp_config.json` (Direct Native Rust `--fast-mcp`)**: Launches `quantummath-mcp.exe --fast-mcp` directly inside the plugin — **zero Node.js proxy wrapper** and **no duplicate standalone `quantummath` MCP instance**:
  - `qm_eval` — fast Wolfram/CAS/LaTeX evaluation (`pods: false`, `compact: true` by default, LRU cached, stale `session_ref` stripped on cache hits)
  - `qm_batch` — `parallel` (bounded multi-worker Rust pool) or stateful `pipeline` (`session`) batching up to 32 calls in one round-trip
  - `qm_call` — direct dispatch to all 40 underlying engines (supports `include_image: true` for `math_plot`)
  - `qm_status` — live health, latency p50/avg, worker count, cache hit rate, optional `bench: true` and `clear_cache: true`
  - Also serves all 8 MCP Resources and 7 MCP Prompts directly inside the same single process.
- **`rules/AGENTS.md`**: Always-on concise routing & exactness rules.
- **`skills/quantummath-fast/`**: Progressive-disclosure skill with complete 40-tool `operation` cheatsheet and batch recipes.

## Install / Consolidate Standalone MCP

```powershell
powershell -ExecutionPolicy Bypass -File f:\QuantumMath-MCP\antigravity-plugin\quantummath-fast\scripts\install-to-antigravity.ps1
```

By default, the installer:
1. Copies the bundle to `%USERPROFILE%\.gemini\config\plugins\quantummath-fast\` (removing any obsolete `server/` Node proxy directory).
2. Writes `mcp_config.json` pointing directly to `quantummath-mcp.exe --fast-mcp` (`QMATH_WORKERS=4`).
3. Backs up `%USERPROFILE%\.gemini\config\mcp_config.json` and removes the redundant standalone `"quantummath"` entry (preserving all other MCP entries; pass `-KeepStandaloneMcp` to keep it). It never touches `config.json`.
4. Runs `scripts/selftest-mcp.mjs` directly against the native Rust `--fast-mcp` binary.
