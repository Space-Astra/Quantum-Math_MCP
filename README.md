<p align="center">
  <img src="assets/icon.png" alt="QuantumMath-MCP Icon" width="140" />
</p>

# QuantumMath-MCP — Pure-Rust Math Kernel & Plugin-Integrated Fast MCP

一套**纯 Rust 语言内核**驱动的高性能本地数学、形式化验证、Lean 4 定理证明与 AI/跨学科计算引擎，默认以**插件内收编的低资源模式（`--fast-mcp` / 懒启动）**运行，无需再单独挂载占用资源的独立 MCP 服务。

---

## 核心特性 (Highlights)

- **100% Pure-Rust 计算内核 (`qmath-kernel`)**：编译为单个本地可执行文件 `quantummath-mcp.exe`（零 Python / Node / Wolfram Engine 运行时），冷启动 < 10 ms，线程安全，内置深度/指数/复杂度/超时防呆与 panic 隔离保护。
- **插件内置低资源模式（推荐）**：
  - **Antigravity (`quantummath-fast`)**：直接运行 `quantummath-mcp.exe --fast-mcp`（**零 Node.js 代理进程**、无需独立 `quantummath` MCP），4 个极简工具覆盖全部 40 个引擎、8 个 MCP 资源与 7 个 Prompt，单实例常驻仅 ~1–3 MB。
  - **DeepSeek Harness (`dsh-quantummath-fast`)**：按需**懒启动 + 5 分钟空闲自动退出（默认 0 MB 常驻）**，3 个原生极简工具 + 3 个 0-Token 斜杠命令，自动清理重复的独立 MCP 配置。
- **40 个高内聚计算与验证工具**：涵盖 Wolfram Language 解释器、精确 $\mathbb{Q}[x]$ 符号代数、微积分、ODE/PDE、符号矩阵与 $\mathbb{Q}(\sqrt{d})$ 精确特征向量、高精度 `dashu`、数论、图论、统计、优化、逻辑、量子计算、抽象代数/有限域/纠错码、张量微分几何、博弈信息论、信号控制、形式化验证（`QF_LRA`/`QF_LIA`/`QF_BV`/`QF_EUF`/Sturm/SOS/归纳/Hoare/CTL）、专职数学验证 `math_verify`、内置 **Lean 4 内核（37 策略 + `.lean` 前导适配 + Lake/Mathlib 双检桥接）**、4 大 AI/DL/RL/贝叶斯因果/神经网络验证引擎，以及 8 大跨学科引擎。
- **语法互通**：所有领域工具均同时支持标准函数写法（`sin(x)/x`）与 Wolfram 方括号函数调用（`Sin[x]/x`、`Exp[-x^2]`、`Sqrt[x]`）；Wolfram *命令*（如 `Integrate[...]`、`Solve[...]`）由 `qm_eval` / `wolfram_eval` 处理。

---

## 插件内置接入（推荐，低资源）

### 1. Antigravity 插件 (`antigravity-plugin/quantummath-fast`)

```powershell
powershell -ExecutionPolicy Bypass -File antigravity-plugin\quantummath-fast\scripts\install-to-antigravity.ps1
```

- 直接在插件 `mcp_config.json` 中启动 `quantummath-mcp.exe --fast-mcp`（`QMATH_WORKERS=4`），删除旧 Node 代理 `server/` 目录。
- 自动备份并移除 `%USERPROFILE%\.gemini\config\mcp_config.json` 中重复的独立 `"quantummath"` 条目（保留其他 MCP；如需保留请传 `-KeepStandaloneMcp`）。
- 仅暴露紧凑工具：`qm_eval`、`qm_batch`（单轮最多 32 条，支持 `parallel` 与 `pipeline`）、`qm_call`（支持 `include_image: true` 转发 PNG）、`qm_status`（实时基准与缓存统计），以及 **`qm_config` MCP App 可视化配置页**（可从左侧边栏 / 侧边栏 `+` 菜单 **QuantumMath MCP 配置** 打开，配置持久化到 `${PLUGIN_DATA}/fast_config.json`）。

### 2. DeepSeek Harness 插件 (`dsh-plugin/dsh-quantummath-fast`)

```powershell
powershell -ExecutionPolicy Bypass -File dsh-plugin\dsh-quantummath-fast\scripts\install-to-dsh.ps1
```

- 默认 `eagerWarmup: false`、`idleShutdownMs: 300000`（首次调用才拉起进程，无状态会话空闲 5 分钟后自动回收）。
- 自动备份并移除 `~/.dsh/profiles/desktop/cordis.patch.yml` 中重复的 `mcp-server-QuantumMath-MCP` 独立条目（保留其他 MCP 与插件；传 `-KeepStandaloneMcp` 可跳过）。
- 暴露 3 个原生工具（`qm_eval`、`qm_batch`、`qm_call`）、3 个 0-Token 斜杠命令（`/qm`、`/qm-status`、`/qm-bench`）及原生 **DSH 插件设置页**（设置 → 插件 → **QuantumMath Fast**，支持分组配置线程数、超时、懒启动/回收、LRU 缓存与 Lean 4 路径）。

---

## 工具全览 (40 Underlying Engines)

| # | 工具名 | 核心能力 |
|---|---|---|
| 1 | `wolfram_eval` | **旗舰入口**：Wolfram Language（含 `Softmax`/`GELU`/`SiLU`/`PassAtK`/`ChinchillaLoss`/`Wasserstein1D`）/ LaTeX / 标准数学 + 自动 Pods + 会话状态 |
| 2 | `session_manage` | 有状态 Notebook 内核（变量、自定义函数、假设、历史、清除、导出 Markdown） |
| 3 | `algebra_transform` | 精确 $\mathbb{Q}[x]$ 符号代数：化简、三角化简/降幂、对数合并、因式分解、约分/通分、部分分式展开、配方、多项式除法与 GCD |
| 4 | `equation_solve` | 符号方程/方程组求解、分步推导、区间多根扫描（`nsolve`）、不等式、丢番图与同余方程 |
| 5 | `calculus_diff` | 符号求导、隐函数求导、梯度、Jacobian、Hessian、散度、旋度、拉普拉斯、驻点分类 |
| 6 | `calculus_integrate` | 符号不定/精确/广义定积分、Gauss-Kronrod 数值积分、二重积分、蒙特卡洛积分 |
| 7 | `calculus_limits_series` | 符号极限（约分/洛必达）、Taylor/Maclaurin 级数、有限与无穷求和/连乘 |
| 8 | `diff_equations` | 1/2 阶 ODE、可分离、Euler-Cauchy、自适应 RK45、Laplace 变换、FFT/IFFT |
| 9 | `linear_algebra` | 双引擎：精确有理数 + 符号矩阵（≤6×6）+ 二次扩域 $\mathbb{Q}(\sqrt{d})$ 精确特征向量 + SVD/QR/LU/Cholesky/指数 |
| 10 | `precision_special` | `dashu` 高达 2000 位任意精度、常数、闭式反推、连分数、20+ 特殊函数、复分析留数 |
| 11 | `number_theory` | Miller-Rabin、Pollard's rho（支持科学计数大整数字符串）、欧拉/莫比乌斯、CRT、模幂/模逆、BSGS、组合数 |
| 12 | `discrete_graph` | 连通性/SCC/二分/DAG/最短路/MST/最大流/最小割/拓扑/着色/PageRank/拉普拉斯谱 |
| 13 | `probability_stats` | 15 种分布、描述统计、相关与回归、假设检验、贝叶斯共轭更新、马尔可夫链 |
| 14 | `optimization_numeric` | 单纯形 LP、分支定界 MILP、Nelder-Mead、曲线拟合、样条/拉格朗日插值、Brent 求根 |
| 15 | `logic_theorem_prover` | 命题逻辑、真值表、Quine-McCluskey、SAT、蕴涵证明、恒等式与推导校验 |
| 16 | `quantum_math` | ≤14 qubits 线路模拟、布洛赫矢量、偏迹、纠缠熵、Concurrence、对易子、演化、自旋/CG/氢能级 |
| 17 | `geometry_coords` | 三角形、多边形/凸包、圆锥曲线、3D 四元数变换、多坐标系互转 |
| 18 | `units_constants` | 7 维 SI 量纲检查、100+ 复合单位换算、CODATA 2022 常数 |
| 19 | `math_plot` | 纯 Rust SVG + PNG 绘图（返回文件路径 + 可选 `include_image: true` 内联 Base64） |
| 20 | `formula_convert` | Standard / LaTeX / Wolfram / 代码（Rust/Python/C/Julia/MATLAB/JS）互转 |
| 21 | `formal_verify` | 精确 `QF_LRA`/`QF_LIA` SMT、1–64 位 `QF_BV`（支持 `*`/`0b`/`>>>`/`s<`/`rotl` + 超时与冲突上限）、`QF_EUF`、Sturm/SOS、归纳、Hoare WP、CTL、LCF/calc 检查器 |
| 22 | `lean_prove` | 纯 Rust Lean 4 内核（**37 策略**、`inductive`/`structure`/`Prod`/`Sum`/`Option`/`List`/`#reduce`/`#print axioms`）、`.lean` 前导适配（`import`/`open`/`set_option`/`variable`/`private`/`true`/`false`/`[]`/多行 `calc`）与外部 **Lake/Mathlib 桥接**（`lean_status`/`check_lean_file`/`verify_with_lean4`/`export_lake_project`/`run_external_lean`） |
| 23 | `abstract_algebra` | $S_n$ 置换、有限群 Cayley 表、$\mathbb{F}_p[x]$、$\mathbb{F}_{p^n}$、$\mathbb{F}_p$ 矩阵、$[n,k,d]_p$ 线性码 |
| 24 | `tensor_diffgeom` | 符号度量/Christoffel/Riemann/Ricci/Einstein、Frenet 标架、曲面基本形式、ND 张量 `einsum` |
| 25 | `game_information` | 熵/散度/互信息/Blahut-Arimoto/Huffman、零和博弈 LP、双矩阵 Nash、Shapley 值 |
| 26 | `signal_control` | 卷积/ACF/PACF、FFT/Welch PSD、FIR/Butterworth、Routh-Hurwitz、Bode/能控能观、卡尔曼滤波 |
| 27 | `pde_dynamical` | 1D 热/波方程、2D Poisson SOR、雅可比稳定性与 Lyapunov 指数、离散映射分岔 |
| 28 | `financial_actuarial` | TVM/NPV/IRR、债券定价/久期/凸性、BSM/CRR 期权、Markowitz/VaR/CVaR、生命表精算 |
| 29 | `crypto_lattice` | $\mathbb{F}_p$ 椭圆曲线/ECDH、LLL/Babai CVP、RSA/CRT/Wiener、Shamir 门限、Tonelli-Shanks |
| 30 | `stochastic_processes` | SDE 模拟（GBM/OU/CIR）、排队论（M/M/1/c/K/G/1）、CTMC、赌徒破产、HMM 前后向/Viterbi |
| 31 | `ml_math` | PCA/SVD、K-Means++/Silhouette、GMM EM、Ridge/LASSO/Logistic IRLS、核矩阵/MDS |
| 32 | `operations_research` | 匈牙利指派、0/1·完全·分数背包、TSP（Held-Karp/2-Opt）、CPM/PERT、运输/EOQ/报童 |
| 33 | `computational_geometry` | Delaunay/Voronoi、最近/最远点对、最小包围圆、多边形耳切/裁剪/Minkowski、Bézier/B 样条、3D 网格拓扑 |
| 34 | `physics_engineering` | 狭义相对论、轨道力学、电磁光学/RLC/VSWR、热力学流体/正激波、主应力/梁弯曲 |
| 35 | `bio_chem_math` | 精确化学配平、动力学/pH/Nernst、SIR/SEIR/SIS、Hardy-Weinberg/Leslie、NW/SW 序列比对 |
| 36 | `math_verify` | 专职数学验证：`verify_equivalence`、`verify_integral`、`verify_ode`、`verify_eigen`、`verify_calc_chain`、`smt_euf`、`lean_auto_prove` |
| 37 | `deep_learning_math` | Scaled Dot-Product/Multi-Head Attention、RoPE、激活/Norm/Loss、LLM/GQA/SwiGLU/MoE 参数·FLOPs·VRAM·Chinchilla·LoRA、自动微分梯度检查与优化器轨迹、量化 SQNR |
| 38 | `rl_control_ai` | MDP 策略/值迭代、Bandit（UCB1/KL-UCB/Thompson/EXP3）、GAE/PPO/GRPO、MCTS UCT/PUCT、Pass@k/校准/McNemar/Bradley-Terry Elo |
| 39 | `bayesian_causal_ai` | Cholesky 高斯过程 + BO 采集函数、因果 DAG（d-separation/Pearl Backdoor/Linear SEM）、共轭后验与 MH-MCMC、1D Wasserstein & Sinkhorn OT |
| 40 | `nn_verify` | IBP + 反向 CROWN 界与 PGD 反例、SVD 谱范数 Lipschitz 认证半径、完整精确 ReLU MLP `QF_LRA` SMT 验证、Gaussian/RDP 差分隐私会计与公平性审计 |

---

## 架构目录 (Architecture)

```text
QuantumMath-MCP/
├── Cargo.toml
├── crates/
│   ├── qmath-kernel/                  # 纯 Rust 数学与验证计算内核（40 个引擎）
│   │   ├── src/                       # cas/, wolfram/, formal/, lean/, engines/, session.rs, safety.rs
│   │   └── tests/                     # 9 套集成测试
│   └── qmath-mcp/                     # 原生 Rust 单二进制服务 (quantummath-mcp.exe)
│       ├── src/
│       │   ├── main.rs                # --fast-mcp（推荐）/ full stdio / --http / --eval / --list-tools
│       │   ├── fast_mcp.rs            # 内置 4 工具低资源 fast-mcp 层（LRU 缓存 + 并发批处理 + 压缩）
│       │   ├── tools.rs               # 40 工具 JSON Schema
│       │   ├── resources.rs           # 8 个 MCP 领域指南资源
│       │   └── prompts.rs             # 7 个 MCP Prompts
│       └── tests/mcp_stdio_tests.rs
├── antigravity-plugin/quantummath-fast/  # Antigravity 插件（直连 --fast-mcp，零 Node 包装）
├── dsh-plugin/dsh-quantummath-fast/      # DeepSeek Harness 插件（懒启动 + 空闲自动退出）
└── examples/mcp_client_configs.json      # 通用客户端配置示例
```

---

## 编译、测试与命令行使用

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --workspace

# 命令行单次求值
.\target\release\quantummath-mcp.exe --eval "Integrate[Sin[x]^2, {x, 0, Pi}]"

# 无插件系统的通用 MCP 客户端（Claude Desktop / Cursor / Cline）
.\target\release\quantummath-mcp.exe --fast-mcp   # 推荐：4 工具低资源模式
.\target\release\quantummath-mcp.exe              # 可选：完整 40 工具独立模式
.\target\release\quantummath-mcp.exe --http 127.0.0.1:8765
```
