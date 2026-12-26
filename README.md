<p align="center">
  <img src="assets/icon.png" alt="QuantumMath-MCP Icon" width="140" />
</p>

# QuantumMath-MCP — Pure-Rust Wolfram-Inspired Local Math Kernel & MCP Server

一套**纯 Rust 语言内核**驱动的高性能本地数学计算 MCP（Model Context Protocol）服务器，深度模仿 **Wolfram|Alpha / Mathematica / Wolfram Language** 的交互体验，专为 AI Agent 设计，提供零依赖、毫秒级启动、精确符号计算、任意精度算术、数值算法、形式逻辑验证、量子力学/量子计算及原生可视化绘图能力。

---

## 核心特性 (Highlights)

- **100% Pure-Rust 计算内核 (`qmath-kernel`)**：编译为单个本地可执行文件 `quantummath-mcp.exe`，无需 Python / Node / Wolfram Engine 运行时，冷启动 < 10ms，线程安全，内置深度/指数/复杂度防呆与 panic 隔离保护。
- **原生 Wolfram Language 解释器 + Wolfram|Alpha 风格 Auto-Pods (`wolfram_eval`)**：
  - 同时兼容 **Wolfram 语法**（`Integrate[Sin[x]^2, {x, 0, Pi}]`, `Solve[x^2 - 5x + 6 == 0, x]`, `N[Pi, 100]`, `Eigenvalues[{{1,2},{3,4}}]`, `FactorInteger[2026]`）、**LaTeX**（`\frac{x^2-1}{x-1}`）与**标准数学表达式**（支持隐式乘法 `2x^2 + 3sin(x)` 与 Unicode 符号）。
  - 自动生成 Wolfram|Alpha 风格的 **Pods**（精确结果、高精度小数近似、LaTeX、Wolfram 语法、因式分解、展开式、根、导数、不定积分、整数素因数/二进制/十六进制/欧拉函数、矩阵特征属性等）。
- **Mathematica 风格有状态内核会话 (`session_manage`)**：支持多命名 Notebook 会话、`In[k]`/`Out[k]`/`%`/`%k` 引用、自定义符号变量（`a = 7`）、自定义函数（`f[x_] := x^2 + 1`）、符号假设与 Markdown Notebook 导出。
- **35 个高内聚专业数学、跨学科建模、形式化验证与 Lean 4 交互式证明工具** + **7 个 MCP Resources** + **7 个 MCP Prompts**，覆盖从基础代数、量子信息、抽象代数/有限域/纠错码、张量微分几何、博弈信息论、信号控制、PDE 混沌动力系统、金融精算、密码格论、随机过程、机器学习数学、运筹优化、计算几何、应用物理工程、生物化学/生物信息、SMT/Hoare/模型检测到 Lean 4 依赖类型核与交互策略证明的完整谱系。

---

## 工具全览 (35 MCP Tools)

| # | 工具名 | 核心能力 |
|---|---|---|
| 1 | `wolfram_eval` | **旗舰入口**：Wolfram Language（60+ 内置函数）/ LaTeX / 标准数学求值 + Wolfram\|Alpha 自动 Pods + 会话状态 |
| 2 | `session_manage` | 有状态 Notebook 内核（变量、自定义函数、假设、历史、清除、导出 Markdown） |
| 3 | `algebra_transform` | 精确 $\mathbb{Q}[x]$ 符号代数：化简、分步化简、展开、三角展开、有理域因式分解、约分、通分、部分分式展开（`apart`）、合并、配方、替换、多项式带余除法与 GCD |
| 4 | `equation_solve` | 方程符号求解（线性/二次/高次因式分解/Durand-Kerner 全复根/初等函数反解 + 分步推导）、线性/非线性方程组、区间多根扫描（`nsolve`）、不等式区间解、线性丢番图方程、线性同余方程 |
| 5 | `calculus_diff` | 1 阶与高阶符号求导（带求导法则步骤）、隐函数求导、梯度、Jacobian、Hessian、散度、三维旋度、拉普拉斯算子、极值/驻点分类 |
| 6 | `calculus_integrate` | 符号不定积分（线性、有理函数部分分式、分部积分、自动换元、三角/指对表）、精确与广义定积分（高斯/Gamma/Dirichlet）、15 点自适应 Gauss-Kronrod 数值积分、二重积分、蒙特卡洛高维积分 |
| 7 | `calculus_limits_series` | 符号极限（双侧/左右/无穷远、自动约分、迭代洛必达法则、渐近分析）、精确 Taylor/Maclaurin 级数、有限与无穷级数求和（Faulhaber/几何/p-级数/指数）、精确连乘 |
| 8 | `diff_equations` | 1 阶线性 ODE（积分因子）、2 阶常系数 ODE（含初值条件）、自适应 Dormand-Prince RK45 耦合 ODE 数值求解器、符号与数值 Laplace 变换、FFT/IFFT 频谱分析 |
| 9 | `linear_algebra` | 双引擎（精确 `BigRational` + 高速 `nalgebra`）：精确行列式/迹/秩/逆/RREF（附带初等行变换步骤）/零空间/列空间/Faddeev-LeVerrier 特征多项式；SVD/QR/LU/Cholesky/特征值与特征向量/Padé 矩阵指数/矩阵幂/伪逆/Kronecker 积/Gram-Schmidt/矩阵范数与性质 |
| 10 | `precision_special` | 纯 Rust `dashu` 任意精度（高达 2000 位，内置 Chudnovsky $\pi$ 算法）、数学常数、**小数闭式反推识别 (`identify`)**、连分数与渐近分数、20+ 特殊函数（$\Gamma, \text{Beta}, \zeta$, 黎曼零点, $\text{Li}_s, \text{erf}, J_\nu, I_\nu$, 正交多项式, 椭圆积分 $K/E$, Airy Ai, Lambert $W$, ${}_2F_1$）、复分析留数 |
| 11 | `number_theory` | 任意精度 `BigInt` 数论与组合：Miller-Rabin 素性测试、Pollard's rho 质因数分解、全部因数、欧拉函数 $\phi(n)$、莫比乌斯 $\mu(n)$、素数筛/$\pi(n)$/第 $n$ 个素数、扩展欧几里得、中国剩余定理 CRT、模幂/模逆、Jacobi 符号、BSGS 离散对数、组合数/错排/斐波那契/卡特兰/贝尔/斯特林/整数分拆 $p(n)$ |
| 12 | `discrete_graph` | 图论与网络分析（`petgraph`）：结构分析（连通分量、强连通分量、二分图、DAG、欧拉路径、密度）、Bellman-Ford/Dijkstra 最短路、Kruskal 最小生成树、Edmonds-Karp 最大流与最小割、拓扑排序、图着色、PageRank 与中心性、邻接矩阵与拉普拉斯谱（Fiedler 代数连通度） |
| 13 | `probability_stats` | 15 种连续/离散概率分布（PDF/PMF/CDF/SF/分位数/矩/熵）、描述统计、Pearson/Spearman/Kendall 相关、多项式 OLS 回归、假设检验（单样本/Welch/配对 t 检验、单因素 ANOVA、卡方拟合优度与独立性、Mann-Whitney U）、贝叶斯共轭更新、马尔可夫链平稳分布 |
| 14 | `optimization_numeric` | 两阶段单纯形法线性规划（LP）、分支定界混合整数规划（MILP）、Nelder-Mead 约束/无约束非线性优化、参数曲线拟合、自然三次样条与拉格朗日插值、Brent/区间多根求解 |
| 15 | `logic_theorem_prover` | 命题逻辑解析、真值表、Quine-McCluskey 逻辑化简、Tseitin + DPLL SAT 求解器、逻辑蕴涵证明、**多层次数学恒等式验证 (`verify_identity`)** 与 **AI 推导步骤逐行校验 (`verify_steps`)** |
| 16 | `quantum_math` | 多比特量子态与量子线路模拟器（最多 14 qubits，全套标准单/双/三比特门）、Dirac 记号、布洛赫球矢量、密度矩阵、偏迹（Partial Trace）、冯诺依曼纠缠熵、2-qubit Wootters 并发度（Concurrence）、施密特分解、对易子/反对易子、期望值与海森堡不确定度校验、幺正时间演化 $e^{-iHt}|\psi\rangle$、保真度、自旋-$s$ 矩阵、精确 Clebsch-Gordan 系数、氢原子能级 |
| 17 | `geometry_coords` | 2D/3D 解析与计算几何：三角形求解（SSS/SAS/ASA/AAS）、多边形面积/质心/凸性/Graham 凸包/点在多边形内判断、圆锥曲线分类、2D/3D 距离与交点、3D 轴角与四元数旋转、笛卡尔/极/柱/球坐标互转 |
| 18 | `units_constants` | 7 维 SI 量纲分析引擎、100+ 复合单位与 SI 前缀换算（如 `km/h`, `kg*m^2/s^2`, `degC`, `eV`, `AU`, `ly`, `MiB`）、CODATA 2022 物理与天文常数库 |
| 19 | `math_plot` | 纯 Rust 零外部字体依赖 SVG + 抗锯齿 PNG 绘图器（直接返回 MCP `ImageContent` + 本地文件）：2D 多函数曲线、参数曲线、极坐标、隐函数等值线、二维向量场、**复变函数域着色 (`complex_domain`)**、3D 曲面投影、直方图、**3D 量子布洛赫球 (`bloch_sphere`)** |
| 20 | `formula_convert` | Standard Math / LaTeX / Wolfram Language / 可执行代码（Rust, Python/NumPy, C, Julia, MATLAB, JS）互转、AST 结构检查与推导验证 |
| 21 | `formal_verify` | **纯 Rust 形式化验证引擎（含证明证书与精确反例）**：精确 `BigRational` SMT（`QF_LRA`/`QF_LIA` + Farkas 冲突见证）、**1–64 位定宽位向量 `QF_BV`（DAG 哈希位爆破 + CDCL SAT 求解器 + 协作式超时 `timeout_ms` 与冲突上限）**、Sturm 定理与精确有理 LDLᵀ 平方和（SOS）不等式证明、数学归纳法证明（求和/递推/整除）、Hoare 逻辑与最弱前置条件（WP）程序验证（循环不变式 + 终止变体）、有限状态机 CTL 时序逻辑模型检测（`AG`/`AF`/`EG`/`EF`/`AX`/`EX`/`AU`/`EU` + 最短反例轨迹）、独立 LCF 风格自然演绎与等式证明检查器 |
| 22 | `lean_prove` | **纯 Rust 内置 Lean 4 依赖类型理论内核 & 交互式策略证明助手**：微内核 CIC 类型检查（`Prop`/`Type`、`imax`、WHNF βδιζη 归约、证明无关性、Curry-Howard 证明项核验）、Lean 4 语法解析（`def`/`axiom`/`theorem`/`lemma`/`example`/`#check`/`#eval`/`#print`）、状态化交互证明 REPL（`start_proof`/`apply_tactic`/`undo_tactic`/`proof_state` Infoview，支持 **22 个 Lean 4 / Mathlib 策略**：`intro`/`exact`/`apply`/`assumption`/`rfl`/`constructor`/`left`/`right`/`cases`/`induction`/`have`/`use`/`rw`/`simp`/`ring`/`linarith`/`omega`/`nlinarith`/`positivity`/`tauto`/`decide`/`bv_decide`/`contradiction`/`exfalso`/`symm`/`trans`/`sorry`）、标准 `.lean` 代码导出与可选本地 `lean --stdin` 桥接 |
| 23 | `abstract_algebra` | **抽象代数、有限域与编码理论**：对称群 $S_n$ 置换（轮换分解、奇偶/符号、阶、幂、合成、子群生成）、有限群 Cayley 表结构验证（$Z_n, D_n, S_3, V_4, Q_8$ 与自定义群的阶、阿贝尔/循环/生成元/中心 $Z(G)$）、$\mathbb{F}_p[x]$ 多项式与 Rabin 不可约性判定、扩域 $\mathbb{F}_{p^n}$ 算术与本原元、$\mathbb{F}_p$ 精确矩阵代数、$[n,k,d]_p$ 线性纠错码（校验矩阵 $H$、精确最小距离、伴随式与最近码字译码） |
| 24 | `tensor_diffgeom` | **张量微积分与微分几何**：符号度量几何（逆度量 $g^{\mu\nu}$、$\det g$、Christoffel 符号、Riemann/Ricci 张量与标量、Einstein 张量、数值 Kretschmann 标量 $K$）、曲线 Frenet-Serret 标架（$\mathbf{T},\mathbf{N},\mathbf{B}$、曲率 $\kappa$、挠率 $\tau$、弧长）、曲面第一/第二基本形式（$E,F,G,L,M,N$、高斯曲率 $K$、平均曲率 $H$、主曲率）、ND 张量 `einsum` / 外积 / 缩并 / 对称与反对称化 |
| 25 | `game_information` | **信息论与博弈论**：香农/最大/归一化/最小/碰撞/Rényi 熵与困惑度、KL/JS 散度与交叉熵/TV/Hellinger/Bhattacharyya、联合分布互信息与 NMI/VI、Blahut-Arimoto 离散无记忆信道容量、最优前缀 Huffman 编码、零和博弈鞍点与 Simplex LP 极大极小混合策略、双矩阵博弈纯 Nash/IESDS/精确有理数混合策略支持枚举、合作博弈 Shapley 值与核（Core）检查 |
| 26 | `signal_control` | **信号处理、数字滤波、控制理论与卡尔曼滤波**：线性/循环卷积与互相关、ACF 与 Levinson-Durbin PACF、加窗 FFT / Welch PSD 谱分析（峰值/质心/带宽）、窗函数 FIR 与二阶 Butterworth IIR 设计、`lfilter`/`filtfilt` 零相位滤波与频率响应、精确有理数 Routh-Hurwitz 判据、传递函数零极点/单位阶跃响应/Bode 图与稳定裕度、状态空间能控/能观秩、离散线性卡尔曼滤波 |
| 27 | `pde_dynamical` | **偏微分方程与非线性动力系统/混沌**：1D 热传导方程（Crank-Nicolson + Thomas 追赶法）、1D 波动方程（蛙跳法 + CFL 稳定性检查）、2D Poisson/Laplace 方程（最优松弛因子 SOR）、自治动力系统不动点符号雅可比稳定性/相图分类与 RK4 最大李雅普诺夫指数、1D 离散映射轨道/精确李雅普诺夫指数/周期检测与分岔扫描 |
| 28 | `financial_actuarial` | **量化金融与精算科学**：货币时间价值（NPV/IRR/MIRR/PI/贷款摊销）、债券定价（价格↔YTM、久期、凸性、DV01）、期权定价（Black-Scholes-Merton 全希腊字母、隐含波动率、欧/美式 CRR 二叉树）、投资组合与风险（Markowitz 最小方差/切点组合、高斯与历史 VaR/CVaR、Sortino、最大回撤）、精算生命表（Gompertz-Makeham、$e_x, A_x, \ddot{a}_x$ 与均衡净保费） |
| 29 | `crypto_lattice` | **密码学、椭圆曲线与格密码数学**：$\mathbb{F}_p$ 上精确 `BigInt` 椭圆曲线（点检/加倍/标量乘/阶与 Hasse 界/ECDH）、LLL 格基约化（Gram-Schmidt + Lovász）与 Babai 最近平面 CVP、RSA 参数与 CRT/Wiener 攻击检测、Shamir $(t,n)$ 门限秘密共享、Legendre 符号与 Tonelli-Shanks 模平方根/原根 |
| 30 | `stochastic_processes` | **随机过程、排队论与隐马尔可夫模型**：Euler-Maruyama / Milstein 随机微分方程模拟（GBM/OU/CIR/自定义）、精确排队论（M/M/1, M/M/c Erlang-C, M/M/c/K, M/M/c/c Erlang-B, M/G/1）、连续时间马尔可夫链 CTMC（$\pi Q=0$, $e^{Qt}$, 吸收时间）、精确赌徒破产问题与泊松过程、HMM 缩放前向-后向算法与对数 Viterbi 解码 |
| 31 | `ml_math` | **机器学习与多元数据数学**：中心化/标准化 SVD PCA（方差贡献率、载荷、重构 MSE）、确定性 K-Means++ 聚类与精确 Silhouette 轮廓系数、对角协方差 GMM EM（log-sum-exp, AIC/BIC）、正则化回归（闭式 Ridge、坐标下降 LASSO、IRLS L2 Logistic 与 ROC-AUC）、成对距离/核矩阵（RBF/多项式/余弦）与经典 MDS 降维 |
| 32 | `operations_research` | **运筹学、组合优化与供应链**：精确 $O(n^3)$ 匈牙利指派算法（极小/极大、支持矩形）、0/1 与完全背包 DP 回溯 + 分数背包贪心、TSP 求解（精确 Held-Karp $n\le 16$ 与最近邻+2-Opt）、CPM 关键路径与 PERT 工期概率、运输问题 LP / EOQ 经济订货批量 / 报童模型 |
| 33 | `computational_geometry` | **计算几何、CAD 曲线与三维网格拓扑**：Bowyer-Watson Delaunay 三角剖分与对偶 Voronoi 图、最近/最远点对（直径）与最小包围圆、多边形耳切三角化（支持凹多边形）/ Sutherland-Hodgman 裁剪 / 凸多边形闵可夫斯基和、De Casteljau Bézier 曲线与 Cox-de Boor B 样条、三维三角网格 V/E/F、欧拉示性数 $\chi$、亏格、流形检查、表面积与有向体积 |
| 34 | `physics_engineering` | **应用物理与工程力学/电磁/航空航天**：狭义相对论（洛伦兹 $\gamma$、快度、四矢量变换、多普勒与质能）、轨道力学（开普勒方程、Hohmann 转移 $\Delta v$、状态矢量→轨道根数）、电磁与光学（Snell/Brewster/Fresnel、ABCD 矩阵光学、RLC 谐振、传输线 VSWR）、热力学与流体（范德华 EOS、普朗克/维恩/斯特藩-玻尔兹曼黑体、Colebrook-White 管流、正激波）、结构力学（2D/3D 主应力/von Mises/Tresca 与 Euler-Bernoulli 梁弯曲） |
| 35 | `bio_chem_math` | **生物、化学与生物信息数学**：精确有理数零空间化学方程式配平与 IUPAC 摩尔质量、化学动力学与平衡（Arrhenius、Michaelis-Menten 拟合、精确酸碱 pH/缓冲液、Nernst 方程）、流行病学仓室模型（RK4 SIR/SEIR/SIS、$R_0$ 与群体免疫阈值）、群体遗传学（Hardy-Weinberg $\chi^2$ 检验与 Leslie 人口矩阵）、生物序列比对（Needleman-Wunsch 全局 / Smith-Waterman 局部 DP、GC 含量与香农熵） |

---

## 架构目录 (Architecture)

```text
QuantumMath-MCP/
├── Cargo.toml                         # Rust Workspace (Edition 2024)
├── crates/
│   ├── qmath-kernel/                  # 纯 Rust 数学计算内核库
│   │   ├── src/
│   │   │   ├── lib.rs                 # QuantumMathKernel 统一调度入口
│   │   │   ├── response.rs            # Wolfram|Alpha Pods & 统一响应结构
│   │   │   ├── safety.rs              # 复杂度/深度/指数安全护栏
│   │   │   ├── session.rs             # Mathematica 风格 Notebook 会话
│   │   │   ├── cas/                   # 符号计算机代数系统 (expr, parser, format, simplify, calculus, solve)
│   │   │   ├── wolfram/               # Wolfram Language 递归下降解析器与求值器
│   │   │   ├── formal/                # 7 大纯 Rust 形式化验证引擎 (SMT LRA/LIA/BV, Sturm/SOS, 归纳法, Hoare WP, CTL, Proof Checker)
│   │   │   ├── lean/                  # 纯 Rust Lean 4 依赖类型微内核、22 策略交互 REPL 与 .lean 导出器
│   │   │   └── engines/               # 25 大纯 Rust 领域计算引擎
│   │   └── tests/                     # 集成测试 (kernel, formal_verify, lean_prover, expanded_tools, cross_domain)
│   └── qmath-mcp/                     # 原生 Rust MCP Server 二进制 (quantummath-mcp)
│       └── src/
│           ├── main.rs                # stdio (4-worker 并发) / --http / --eval / --list-tools
│           ├── tools.rs               # 35 工具 JSON Schema 定义 (OnceLock 缓存)
│           ├── resources.rs           # 7 个内置 MCP Resources (+ 动态会话模板)
│           └── prompts.rs             # 7 个内置 MCP Prompts (OnceLock 缓存)
└── examples/
    └── mcp_client_configs.json        # 客户端接入配置示例
```

---

## 编译与运行 (Build & Run)

```powershell
# 1. 编译 Release 高性能本地二进制
cargo build --release --workspace

# 2. 运行全部内核与数学单元测试
cargo test --workspace

# 3. 命令行直接体验 Wolfram 风格求值
.\target\release\quantummath-mcp.exe --eval "Integrate[Sin[x]^2, {x, 0, Pi}]"
.\target\release\quantummath-mcp.exe --eval "N[Pi, 100]"
.\target\release\quantummath-mcp.exe --eval "FactorInteger[2026]"

# 4. 启动标准 MCP stdio 服务（供 Claude Desktop / Cursor / Antigravity / Cline 等直接拉起）
.\target\release\quantummath-mcp.exe

# 5. 或启动本地 HTTP JSON-RPC 服务
.\target\release\quantummath-mcp.exe --http 127.0.0.1:8765
```

---

## MCP 客户端接入配置 (Client Configuration)

将以下配置添加到 **Claude Desktop**、**Cursor**、**Antigravity**、**VS Code** 或 **Cherry Studio** 的 MCP 配置文件中（完整示例见 [examples/mcp_client_configs.json](examples/mcp_client_configs.json)）：

```json
{
  "mcpServers": {
    "quantummath": {
      "command": "<path-to-QuantumMath-MCP>/target/release/quantummath-mcp.exe",
      "args": []
    }
  }
}
```

---

## DeepSeek Harness 极速调用插件与 Skill (`dsh-quantummath-fast`)

仓库内置专为 **DeepSeek Harness (DSH)** 设计的零外部依赖加速插件与渐进式 Skill（位于 [dsh-plugin/dsh-quantummath-fast](dsh-plugin/dsh-quantummath-fast)）：

- **3 个极简原生工具**（~500 tokens 替代 35 个延迟 MCP Schema ≈ 12k tokens）：`qm_eval`、`qm_batch`（单轮最多 32 条，支持 `parallel` 复用 4-worker 并发池与 `pipeline` 共享会话）、`qm_call`（直达全部 35 个领域工具）。
- **热常驻 stdio 客户端 + LRU 缓存 + watchdog**：消除冷握手（60–75 ms），日常调用 ~0.5 ms，缓存命中 **0.02 ms**，6 路并发批处理 **0.95 ms**。
- **3 个 0-Token 斜杠命令**：`/qm <expr>`、`/qm-status`、`/qm-bench`。
- **渐进式 Skill (`quantummath-fast`)**：精简路由规程 + 按需加载 `references/tools-cheatsheet.md` 与 `references/fast-recipes.md`。

```powershell
# 一键安装到本地 DeepSeek Harness 并执行自检
powershell -ExecutionPolicy Bypass -File dsh-plugin\dsh-quantummath-fast\scripts\install-to-dsh.ps1
```
