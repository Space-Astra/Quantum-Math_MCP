# dsh-quantummath-fast — DeepSeek Harness 极速调用插件与 Skill

将 **QuantumMath-MCP**（35 个纯 Rust 数学/形式化验证/Lean 4/跨学科工具）以**最低延迟、最低 Token** 接入 DeepSeek Harness：

- **3 个极简原生工具**（~500 tokens，替代 35 个延迟加载 MCP Schema ≈ 12k tokens）：
  - `qm_eval`：热常驻求值（默认 `pods: false` 省 ~65% Token + LRU 缓存）
  - `qm_batch`：单轮并发/流水线批量调用（最多 32 条，`parallel` 复用 Rust 4-worker 并发池，`pipeline` 共享会话状态）
  - `qm_call`：直达全部 35 个领域工具（跳过 `tool_search`）
- **热常驻 stdio 客户端**：消除 60–75 ms 冷握手、自动崩溃重启、客户端 watchdog + 透传 Rust 协作式 `timeout_ms`。
- **纯调用 LRU 缓存**：无状态确定性调用命中耗时 **< 0.05 ms**（自动跳过 `session` / `session_manage` / `lean_prove` / `math_plot` / `UNKNOWN` 结果 / 含 `=` 或 `%` 表达式）。
- **3 个 0-Token 斜杠命令**：`/qm <expr>`、`/qm-status`、`/qm-bench`。
- **渐进式披露 Skill (`quantummath-fast`)**：精简常驻路由规程 + 按需加载 `references/tools-cheatsheet.md` 与 `references/fast-recipes.md`。

## 一键安装到本机 DeepSeek Harness

```powershell
powershell -ExecutionPolicy Bypass -File dsh-plugin\dsh-quantummath-fast\scripts\install-to-dsh.ps1
```

## 独立自检（含 DSH Schema 校验 + 实时延迟基准）

```powershell
node dsh-plugin\dsh-quantummath-fast\scripts\selftest-plugin.mjs
```
