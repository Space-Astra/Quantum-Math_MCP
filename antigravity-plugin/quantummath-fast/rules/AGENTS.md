# QuantumMath Fast Routing & Exactness Rules

When performing mathematics, CAS simplification, symbolic matrices, ODE/PDE solving, formal verification (`smt_bv`/`smt_lra`/`smt_euf`/Hoare/CTL/induction), mathematical claim verification (`math_verify`), Lean 4 proofs (`auto_prove`/37 tactics/`inductive`/`structure`), AI/DL/LLM/RL/Bayesian-Causal/NN-Verification (`deep_learning_math`, `rl_control_ai`, `bayesian_causal_ai`, `nn_verify`), or cross-domain math (finance, crypto, ML, OR, geometry, physics, chemistry):

- **Prefer `ServerName="quantummath-fast_quantummath-fast"`** (the single native Rust `--fast-mcp` server embedded in this plugin; no standalone `quantummath` MCP is required). Use these 4 compact tools directly via `call_mcp_tool`:
  - `qm_eval`: `{ "expression": "...", "session"?: "...", "pods"?: false, "compact"?: true, "timeout_ms"?: 10000, "nocache"?: false }`
  - `qm_batch`: `{ "calls": [{ "id"?: "k", "tool": "...", "operation"?: "...", "args"?: {...}, "nocache"?: false }], "mode"?: "parallel"|"pipeline", "session"?: "...", "stop_on_error"?: false, "compact"?: true, "timeout_ms"?: 10000 }` (max 32 calls)
  - `qm_call`: `{ "tool": "...", "operation"?: "...", "args"?: {...}, "compact"?: true, "include_image"?: false, "timeout_ms"?: 10000, "nocache"?: false }`
  - `qm_status`: `{ "bench"?: false, "clear_cache"?: false }`
  - `qm_config`: `{}` (opens the interactive **QuantumMath MCP 配置** MCP App page in the side pane/sidebar for live runtime tuning, cache, Lean 4 paths, benchmark & sandbox)
- **Batch first**: Pack 2+ independent calculations or proofs into one `qm_batch` (`mode: "parallel"`) to hit the 4-worker Rust pool in a single turn. Use `mode: "pipeline"` with a named `session` for stateful multi-step derivations.
- **Keep payloads small**: Keep `pods: false` and `compact: true` unless step-by-step pods are requested. For `math_plot`, pass `include_image: true` only when inline PNG output is needed.
- **Syntax & caching**: Domain tools accept both standard math (`sin(x)/x`) and Wolfram bracket function calls (`Sin[x]/x`, `Exp[-x^2]`, `Sqrt[x]`); Wolfram *commands* (`Integrate[...]`, `Solve[...]`) stay in `qm_eval` / `wolfram_eval`. Cache hits automatically strip stale `session_ref`.
- **Lean 4 connection & adaptation (`lean_prove`)**: Includes `lean_status` (toolchain + Lake/Mathlib discovery), `check_lean_file`, `verify_with_lean4` (dual verification), `export_lake_project`, and upgraded `run_external_lean` (`project_dir`/`file_path`/`timeout_ms`/`lake_build_target`/structured diagnostics). Report `external_lean_available: false` honestly when local `lean` is absent.
- **Exactness & honesty guardrails**:
  - Check `is_exact` / `all_exact`. When `exact` is `null` or `is_exact` is `false`, treat `approx` strictly as a numeric approximation, never an exact algebraic solution.
  - For `linear_algebra` `eigen`, inspect `eigenvalues_are_exact`, `eigenvectors_are_exact`, and `is_exact` (exact algebraic eigenvectors are computed for rational, quadratic-radical $\mathbb{Q}(\sqrt{d})$, and complex quadratic $\mathbb{Q}(i\sqrt{d})$ eigenvalues). For degree $\ge 3$ irrational eigenvalues, `eigenvectors_exact` is `null` (or partial with `eigenvectors_exact_partial: true` and `eigenvectors_exact_missing`), never `[]` — use `real_eigenvectors` / `eigenvectors_columns` only as floating-point approximations.
  - For `formal_verify` `smt_bv` (1–64 bit, supports `*`, `0b`, `>>>`, `s<`/`s<=`/`s>`/`s>=`, `rotl`/`rotr`), if `status` is `"UNKNOWN"` (`valid: null`), report the exact `reason` (`"conflict_limit"` vs `"timeout"`) and never claim it is `PROVED`.
  - `number_theory` `factor_int` accepts integer and scientific-notation integer strings (e.g. `"1.23e28"`).
- **Load the `quantummath-fast` skill** whenever you need the full 40-tool `operation`/argument cheatsheet or copy-paste `qm_batch` recipes.
