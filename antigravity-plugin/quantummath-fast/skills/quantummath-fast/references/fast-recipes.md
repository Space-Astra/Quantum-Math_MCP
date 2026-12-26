# `quantummath-fast` Antigravity Call Recipes

All examples invoke `call_mcp_tool` with `ServerName: "quantummath-fast_quantummath-fast"`.

## 1. Parallel Cross-Domain Burst (`qm_batch`, 1 turn)

ToolName: `qm_batch`
```json
{
  "mode": "parallel",
  "compact": true,
  "calls": [
    { "id": "int", "tool": "wolfram_eval", "args": { "expression": "Integrate[Exp[-x^2], {x, -Infinity, Infinity}]", "include_pods": false } },
    { "id": "simp", "tool": "wolfram_eval", "args": { "expression": "FullSimplify[tan(x)*cos(x)]", "include_pods": false } },
    { "id": "det", "tool": "linear_algebra", "operation": "det", "args": { "matrix": [["a", "b"], ["c", "d"]] } },
    { "id": "bv64", "tool": "formal_verify", "operation": "smt_bv", "args": { "bit_width": 64, "theorem": "x * y == y * x" } },
    { "id": "bsm", "tool": "financial_actuarial", "operation": "option_pricing", "args": { "spot": 100, "strike": 100, "time": 1, "rate": 0.05, "volatility": 0.2 } },
    { "id": "chem", "tool": "bio_chem_math", "operation": "stoichiometry_balance", "args": { "equation": "KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2" } }
  ]
}
```

## 2. Stateful Session Pipeline (`qm_batch`, sequential)

ToolName: `qm_batch`
```json
{
  "mode": "pipeline",
  "session": "agy_math_scratch",
  "stop_on_error": true,
  "calls": [
    { "id": "def", "tool": "session_manage", "operation": "define_var", "args": { "name": "k", "value": "7" } },
    { "id": "use", "tool": "wolfram_eval", "args": { "expression": "k^2 + 1", "include_pods": false } },
    { "id": "sol", "tool": "equation_solve", "operation": "solve", "args": { "equation": "x^2 - 5*x + 6 == 0", "variable": "x" } }
  ]
}
```

## 3. Bounded Hard `smt_bv` Proof (`qm_call`)

ToolName: `qm_call`
```json
{
  "tool": "formal_verify",
  "operation": "smt_bv",
  "args": {
    "bit_width": 64,
    "theorem": "x * (y + z) == x * y + x * z",
    "timeout_ms": 2000,
    "max_conflicts": 100000
  }
}
```
> If `result.status === "UNKNOWN"`, report `result.reason` (`"timeout"` or `"conflict_limit"`) explicitly and never treat it as `PROVED`.

## 4. Inline PNG Plot (`qm_call` with `include_image: true`)

ToolName: `qm_call`
```json
{
  "tool": "math_plot",
  "operation": "plot_2d",
  "include_image": true,
  "args": {
    "expression": "sin(x)/x",
    "x_min": -12,
    "x_max": 12
  }
}
```

## 5. Health Check, Live Benchmark & Cache Reset (`qm_status`)

ToolName: `qm_status`
```json
{
  "bench": true,
  "clear_cache": false
}
```
