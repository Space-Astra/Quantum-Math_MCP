# `qm_batch` 高速组合模板

## 1. 并行跨学科一键核验（1 轮 LLM 往返，打满 4-worker Rust 池）

```json
{
  "mode": "parallel",
  "compact": true,
  "calls": [
    { "id": "int", "tool": "wolfram_eval", "args": { "expression": "Integrate[Sin[x]^2, {x, 0, Pi}]", "include_pods": false } },
    { "id": "bv64", "tool": "formal_verify", "operation": "smt_bv", "args": { "bit_width": 64, "theorem": "(x + y) + z == x + (y + z)" } },
    { "id": "bsm", "tool": "financial_actuarial", "operation": "option_pricing", "args": { "spot": 100, "strike": 100, "time": 1, "rate": 0.05, "volatility": 0.2 } },
    { "id": "chem", "tool": "bio_chem_math", "operation": "stoichiometry_balance", "args": { "equation": "KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2" } },
    { "id": "hung", "tool": "operations_research", "operation": "assignment_hungarian", "args": { "cost_matrix": [[9, 2, 7], [6, 4, 3], [5, 8, 1]] } }
  ]
}
```

## 2. 有状态会话流水线（定义 → 化简 → 求解）

```json
{
  "mode": "pipeline",
  "session": "scratch_math",
  "stop_on_error": true,
  "calls": [
    { "id": "def_a", "tool": "session_manage", "operation": "define_var", "args": { "name": "a", "value": "5" } },
    { "id": "eval", "tool": "wolfram_eval", "args": { "expression": "Expand[(x - a)*(x + 2)]", "include_pods": false } },
    { "id": "solve", "tool": "equation_solve", "operation": "solve", "args": { "equation": "x^2 - 3*x - 10 == 0", "variable": "x" } }
  ]
}
```

## 3. 安全试探重型 `smt_bv` 证明（限制冲突预算与超时）

```json
{
  "tool": "formal_verify",
  "operation": "smt_bv",
  "args": {
    "bit_width": 64,
    "theorem": "(x & y) + (x | y) == x + y",
    "timeout_ms": 2000,
    "max_conflicts": 100000
  }
}
```
> 若返回 `status: "UNKNOWN"`，检查 `reason`（`"conflict_limit"` 或 `"timeout"`），切勿将其解释为 `PROVED`。
