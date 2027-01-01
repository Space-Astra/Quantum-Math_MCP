# dsh-quantummath-fast — DeepSeek Harness 低资源内置插件与 Skill

将 **QuantumMath-MCP**（40 个纯 Rust 数学 / 形式化验证 / `math_verify` / Lean 4（37 策略 + Lake/Mathlib 桥接）/ AI·DL·RL·因果·NN验证 / 跨学科工具）**直接收编进插件**，无需再配置独立的 `QuantumMath-MCP` MCP 服务：

- **按需懒启动 + 空闲自动回收（默认 0 MB 常驻）**：`eagerWarmup: false`，首次调用才拉起 `quantummath-mcp.exe`（`QMATH_WORKERS=4`）；无状态会话且空闲满 5 分钟（`idleShutdownMs: 300000`）自动优雅退出，下次调用透明重拉。
- **3 个极简原生工具**（~500 tokens，替代 40 个延迟加载 MCP Schema ≈ 14k tokens）：
  - `qm_eval`：高速求值（默认 `pods: false` 省 ~65% Token + LRU 缓存，缓存命中自动剥离旧 `session_ref`）
  - `qm_batch`：单轮并发/流水线批量调用（最多 32 条，`parallel` 复用 Rust 多核池，`pipeline` 共享会话状态）
  - `qm_call`：直达全部 40 个领域工具（含 `math_plot` 的 `include_image: true`，无需独立 MCP）
- **3 个 0-Token 斜杠命令**：`/qm <expr>`、`/qm-status`、`/qm-bench`。
- **原生插件配置页（DSH 设置 → 插件 → QuantumMath Fast）**：已修复 Windows Junction 下 `@deepseek-ai/schemastery` 解析，支持按分组可视化调整 `binaryPath`、`mcpService`（线程数、超时、懒启动、空闲回收）、`cacheAndTokens`（紧凑输出、LRU 容量/TTL、提示词引导）及 `lean4Bridge`（`lean`/`lake`/`elan` 与默认工程目录）。
- **安装时自动清理重复的独立 MCP**：备份并移除 `cordis.patch.yml` 中的 `mcp-server-QuantumMath-MCP` 独立条目（保留其他 MCP 与插件配置；传 `-KeepStandaloneMcp` 可跳过）。

## 一键安装 / 收编独立 MCP

```powershell
powershell -ExecutionPolicy Bypass -File dsh-plugin\dsh-quantummath-fast\scripts\install-to-dsh.ps1
```

## 独立自检

```powershell
node dsh-plugin\dsh-quantummath-fast\scripts\selftest-plugin.mjs
```
