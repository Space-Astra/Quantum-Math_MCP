# QuantumMath Fast (Antigravity Plugin)

Native Antigravity accelerator bundle for **QuantumMath-MCP** (35 pure-Rust math, CAS, formal verification, Lean 4, and cross-domain tools).

## What's Inside

- **`mcp_config.json` + `server/`**: Zero-dependency Node.js stdio MCP proxy (`quantummath-fast`) exposing **4 compact tools** backed by a single persistent warm `quantummath-mcp.exe` child process:
  - `qm_eval` — fast Wolfram/CAS/LaTeX evaluation (`pods: false`, `compact: true` by default, LRU cached)
  - `qm_batch` — `parallel` (4-worker Rust pool) or stateful `pipeline` (`session`) batching up to 32 calls in one round-trip
  - `qm_call` — direct dispatch to any of the 35 underlying engines (supports `include_image: true` for `math_plot`)
  - `qm_status` — live health, latency p50/avg, cache hit rate, optional `bench: true` and `clear_cache: true`
- **`rules/AGENTS.md`**: Always-on concise routing & exactness rules so Antigravity invokes `quantummath-fast` immediately without probing 35 lazy schemas.
- **`skills/quantummath-fast/`**: Progressive-disclosure skill with complete 35-tool `operation` cheatsheet and batch recipes.

## Install / Update

```powershell
powershell -ExecutionPolicy Bypass -File f:\QuantumMath-MCP\antigravity-plugin\quantummath-fast\scripts\install-to-antigravity.ps1
```

This copies the plugin to `%USERPROFILE%\.gemini\config\plugins\quantummath-fast\`, writes resolved absolute paths into the installed `mcp_config.json`, and runs `scripts/selftest-mcp.mjs` against the live release binary. It does **not** modify `~/.gemini/config/config.json` or `~/.gemini/config/mcp_config.json`.
