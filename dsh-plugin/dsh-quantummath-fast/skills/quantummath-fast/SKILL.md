---
name: quantummath-fast
description: >-
  当在 DeepSeek Harness 中需要高速、低 Token 调用 QuantumMath-MCP（40 个纯 Rust 数学/形式化验证/Lean 4/AI·DL·RL·因果·NN验证/跨学科工具）时使用本技能，配合 `dsh-quantummath-fast` 插件的 `qm_eval`、`qm_batch`、`qm_call` 与 LRU 缓存。
---

# QuantumMath Fast 调用技能（`dsh-quantummath-fast`）

本技能配合 `dsh-quantummath-fast` 插件（**无需独立 `QuantumMath-MCP` MCP**），将 **40 个数学/验证/AI 工具**收编进插件内，采用**按需懒启动 + 5 分钟空闲自动退出（默认 0 MB 常驻）+ LRU 缓存 + `compact` 输出裁剪**，日常延迟 **0.5–2 ms（缓存命中 < 0.05 ms）**。

## 1. 极速路由决策表

| 场景 | 首选工具 | 原因 |
| :--- | :--- | :--- |
| 单条 Wolfram / LaTeX / 标准数学求值 | `qm_eval` | 默认 `pods: false` 省 ~65% Token，自动走 LRU 缓存 |
| 2 个以上**互相独立**的计算/证明 | `qm_batch(mode="parallel")` | **1 轮 LLM 往返**并发打进 4-worker Rust 池，省去多轮思考等待 |
| 多步**有状态推导**（定义变量 → 复用 → 求解） | `qm_batch(mode="pipeline", session="...")` | 共享命名会话，顺序执行且跳过缓存避免脏读 |
| 调用任意 40 个领域工具（含 AI 工具 37–40） | `qm_call(tool, operation, args)` | 直达目标引擎，免去 `tool_search` |
| 需要**绘图/内联 PNG 数据** | `qm_call(tool="math_plot", ..., include_image=true)` | 已收编进插件，无需独立 MCP（同时返回本地 PNG/SVG 路径） |
| 用户只想直接算一眼/看服务健康度 | 斜杠命令 `/qm`、`/qm-status`、`/qm-bench` | **0 LLM Token** |

## 2. 省 Token 与高吞吐铁律

1. **先合并，再调用**：遇到多问数学题、跨学科交叉验证或批量数值扫描，一律打包进一次 `qm_batch`（上限 32 条）。
2. **默认 `pods: false` + `compact: true`**：只有用户明确要求展示分步 Pods / 多种衍生形态时才设 `pods: true`。
3. **善用 `timeout_ms` 与 `max_conflicts`**：复杂 `smt_bv` 或高维数值求解可显式传较小 `timeout_ms`（如 `3000`）避免拖慢批量任务。
4. **跳过缓存的场景**：含会话状态、`=` 赋值、`%` 引用、或需要强制重算时传 `nocache: true`（插件已自动跳过 `session_manage`、`lean_prove`、`math_plot` 及带 `session` 的调用）。缓存命中时会自动剥离旧快照的 `session_ref`。
5. **表达式语法**：领域工具同时支持标准函数语法（`sin(x)/x`）和 Wolfram 方括号函数调用（`Sin[x]/x`、`Exp[-x^2]`、`Sqrt[x]`）；Wolfram *命令*（如 `Integrate[...]`、`Solve[...]`）请走 `qm_eval` / `wolfram_eval`。
6. **Lean 4 适配与连接**：`check_script` 兼容真实 `.lean` 前导语法（`import`/`open`/`set_option`/`variable`/`private`/`true`/`false`/`[]`/多行 `calc`）；新增 `lean_status`、`check_lean_file`、`verify_with_lean4`、`export_lake_project`，以及增强版 `run_external_lean`（`project_dir`/`file_path`/`timeout_ms`/`lake_build_target`/结构化诊断）。若 `external_lean_available: false`，严禁声称 `dual_verified: true`。

## 3. 精确性与诚实性护栏（必查字段）

- **`equation_solve` / `wolfram_eval`**：先看 `is_exact` / `all_exact`。不可约高次数值根会给出 `is_exact: false`、`exact: null`、`approx: "..."`，**严禁把数值近似当精确代数解**。
- **`linear_algebra` (`eigen`)**：核查 `eigenvalues_are_exact`、`eigenvectors_are_exact` 与 `is_exact`。已支持有理及二次根式/复数扩域 $\mathbb{Q}(\sqrt{d})$ 精确特征向量；对 3 次及以上无理特征值，`eigenvectors_exact` 返回 `null`（或附带 `eigenvectors_exact_partial: true` 与 `eigenvectors_exact_missing`），不再返回误导性空数组 `[]`，切勿与浮点 `eigenvalues_approx` / `real_eigenvectors` 混淆。
- **`formal_verify` (`smt_bv`)**：支持 `bit_width: 1..=64`（CDCL+DAG+字级 AC 规范化，64 位结合律 < 0.2 ms）。若返回 `status: "UNKNOWN"`（`valid: null`），务必区分 `reason: "conflict_limit"`（冲突预算耗尽）与 `"timeout"`（时间到期），**绝不误判为 `PROVED`**。
- **`number_theory` (`factor_int`)**：支持整数与科学计数整数字符串（如 `"1.23e28"`）。

## 4. 按需加载参考手册（Progressive Disclosure）

> **省 Token 铁律**：切勿一次性全量读取，仅在不确定参数或需要批量模板时按需打开！

| 何时读取 | 手册 | 内容 |
| :--- | :--- | :--- |
| 忘记 40 个工具的 `operation` 或关键入参名 | [references/tools-cheatsheet.md](references/tools-cheatsheet.md) | 全部 40 个工具按领域分组的极简入参速查（含 AI 工具 37–40） |
| 编写 `qm_batch` 并行/流水线组合调用 | [references/fast-recipes.md](references/fast-recipes.md) | 常用符号推导、形式化验证、金融/化学/物理批量 JSON 模板 |
