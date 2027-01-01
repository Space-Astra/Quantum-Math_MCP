---
name: quantummath-fast
description: >-
  Use this skill when calling QuantumMath-MCP (40 pure-Rust math, CAS, symbolic matrix, ODE/PDE,
  formal verification, `math_verify`, Lean 4, AI/DL/RL/Causal/NN-Verify, and cross-domain engines) through the `quantummath-fast`
  Antigravity MCP proxy plugin (`qm_eval`, `qm_batch`, `qm_call`, `qm_status`).
---

# QuantumMath Fast Skill (Antigravity)

This skill pairs with the self-contained `quantummath-fast` plugin, which embeds **QuantumMath-MCP's native Rust `--fast-mcp` server** directly inside the plugin (zero Node.js wrapper, no separate standalone `quantummath` MCP) and exposes **4 ultra-compact tools** backed by all **40 pure-Rust engines**, LRU caching, payload compaction, and all 8 MCP resource guides.

## 1. Routing Table (`call_mcp_tool` with `ServerName="quantummath-fast_quantummath-fast"`)

| Use Case | Tool | Why |
| :--- | :--- | :--- |
| Single Wolfram / CAS / LaTeX expression | `qm_eval` | `pods: false` + `compact: true` + LRU cache (< 0.05 ms hit) |
| 2+ independent calculations or proofs | `qm_batch(mode="parallel")` | 1 round-trip multiplexed into the 4-worker Rust pool |
| Multi-step stateful derivation | `qm_batch(mode="pipeline", session="...")` | Named session, ordered execution, cache automatically skipped |
| Any of the 40 specialized domain engines (incl. `math_verify`, `deep_learning_math`, `rl_control_ai`, `bayesian_causal_ai`, `nn_verify`) | `qm_call(tool, operation, args)` | Direct dispatch without reading lazy schemas |
| Plot requiring inline PNG output | `qm_call(tool="math_plot", ..., include_image=true)` | Forwards raw MCP `image` content block only when requested |
| Health check, latency metrics, live bench, cache reset | `qm_status` | `{ "bench"?: true, "clear_cache"?: true }` |
| Open interactive MCP Service Configuration Page | `qm_config` | Side pane / sidebar **QuantumMath MCP 配置** (`ui://quantummath/config.html`, persisted in `${PLUGIN_DATA}`) |

## 2. Token-Saving & Throughput Rules

1. **Batch first**: Combine independent sub-questions, cross-domain checks, or parameter sweeps into one `qm_batch` (up to 32 items).
2. **Stay compact**: Leave `pods: false` and `compact: true` unless step-by-step pods are explicitly requested.
3. **Bound hard proofs**: Pass explicit `timeout_ms` (e.g. `500`–`3000`) and/or `max_conflicts` for hard `smt_bv` or high-dimensional numerical queries.
4. **Bypass cache when needed**: Set `nocache: true` to force recomputation. The proxy automatically skips caching `session_manage`, `lean_prove`, `math_plot`, calls with `session`, stateful Wolfram assignments (`=`, `:=`, `%`, `/.`), errors, and `UNKNOWN` results. Cache hits automatically strip stale `session_ref`.
5. **Expression syntax**: Domain tools accept both standard syntax (`sin(x)/x`) and Wolfram bracket function calls (`Sin[x]/x`, `Exp[-x^2]`, `Sqrt[x]`). Wolfram *commands* (`Integrate[...]`, `Solve[...]`) belong in `qm_eval` / `wolfram_eval`.
6. **Lean 4 connection (`lean_prove`)**: `check_script` accepts `.lean` preambles (`import`, `open`, `set_option`, `variable`, `private`/`noncomputable`, `true`/`false`, `[]`, multi-line `calc`). External bridge ops: `lean_status`, `run_external_lean` (`project_dir`/`file_path`/`timeout_ms`/`lake_build_target`/structured diagnostics), `check_lean_file`, `verify_with_lean4`, `export_lake_project`. Never report `dual_verified: true` when `external_lean_available` is `false`.

## 3. Exactness & Honesty Guardrails

- **`equation_solve` / `wolfram_eval`**: Inspect `is_exact` / `all_exact`. When `exact: null` or `is_exact: false`, treat `approx` strictly as a numeric approximation, never an exact algebraic solution.
- **`linear_algebra` (`eigen`)**: Inspect `eigenvalues_are_exact`, `eigenvectors_are_exact`, and `is_exact`. Exact eigenvectors are computed over $\mathbb{Q}$ and quadratic extensions $\mathbb{Q}(\sqrt{d})$ (including complex $\pm i$). For degree $\ge 3$ irrational eigenvalues, `eigenvectors_exact` is `null` (or marked `eigenvectors_exact_partial: true` with `eigenvectors_exact_missing`) — never treat uncomputed exact eigenvectors as "no eigenvector exists", and distinguish them from float `eigenvalues_approx` / `real_eigenvectors`. Symbolic matrices up to 6×6 work natively on `det`, `trace`, `transpose`, `inverse`, `multiply`, `charpoly`, `solve_linear`, and 2×2 `eigen`.
- **`formal_verify` (`smt_bv`)**: Supports `bit_width: 1..=64` with `*`, `0b`, `>>>`, `s<`/`s<=`/`s>`/`s>=`, `rotl`/`rotr`. When `status: "UNKNOWN"` (`valid: null`), report the exact `reason` (`"conflict_limit"` vs `"timeout"`) and **never** report it as `PROVED`.
- **`number_theory` (`factor_int`)**: Accepts both plain integer and scientific-notation integer strings (e.g. `"1.23e28"`).

## 4. Progressive-Disclosure References

Load only what you need:

- [references/tools-cheatsheet.md](references/tools-cheatsheet.md) — Compact `operation` & argument reference for all 40 engines (including `math_verify`, `smt_euf`, `calc` chains, 37 Lean 4 tactics + `auto_prove`, and AI tools 37–40).
- [references/fast-recipes.md](references/fast-recipes.md) — Ready-to-use `call_mcp_tool` payloads for `qm_batch`, bounded `smt_bv`, `math_plot` PNG forwarding, and `qm_status`.
