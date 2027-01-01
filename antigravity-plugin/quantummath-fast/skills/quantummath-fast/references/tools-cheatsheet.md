# QuantumMath-MCP 40 工具极简入参速查表

> 供 `qm_call(tool, operation, args)` 与 `qm_batch` 按需查阅。`operation` 名字以各引擎实际枚举为准；本表已于 2026-12-27 按实跑结果与 schema 校对，⚠ 标出实测踩过的入参坑。

## A. 旗舰求值、会话与代数微积分
- **`wolfram_eval`**（无需 `operation`）：`{ expression, session?, include_pods?: false, digits?: 30 }`
  - 特色内置：`Integrate`, `Solve`, `D`, `Limit`, `Series`, `Sum`, `Eigenvalues`, `FactorInteger`, `FullSimplify`, `TrigSimplify`, `TrigReduce`, `PowerExpand`, `LogCombine`, `Table`, `Range`, `Map`, `Length`, `First`, `Last`, `Reverse`, `Sort`, `Flatten`, `Take`, `Drop`, `Dot`, `Binomial`, `Factorial`, `PolynomialQuotient`, `PolynomialRemainder`, `PolynomialGCD`, `Coefficient`, `Exponent`, `DSolve`, `BlackScholes`, `BalanceEquation`, `LLLReduce`, `HungarianAssignment`, `LorentzFactor`, `Entropy`, `Convolve`, `RouthHurwitz`, `Softmax`, `GELU`, `SiLU`, `PassAtK`, `ChinchillaLoss`, `Wasserstein1D`
  - 语法糖：支持 `;` 多语句顺序求值、`//` 后缀调用、`@` 前缀调用、`/@` 映射、`.` 点积/矩阵乘。
- **`session_manage`**：`define_var | define_func | set_assumptions | inspect | history | clear | delete_var | list_sessions | export_notebook`（`name`, `value`/`params`+`body`, `session`）
- **`algebra_transform`**：`simplify | full_simplify | step_by_step_simplify | expand | trig_expand | trig_simplify | trig_reduce | log_combine | power_expand | factor | cancel | together | apart | collect | complete_square | substitute | polynomial_div | polynomial_gcd`（核心：`expression`, `variable?`, `substitutions?`, `divisor?`/`other?`）
- **`equation_solve`**：`solve | step_by_step_solve | solve_system | nsolve | inequality | diophantine | modular_solve`（核心：`equation` / `equations`, `variable` / `variables`）
- **`calculus_diff`**：`derivative | implicit_diff | gradient | hessian | laplacian | jacobian | divergence | curl | critical_points`（`expression`, `variable`, `order?`, `evaluate_at?`）
- **`calculus_integrate`**：`indefinite | definite | improper | numeric | multiple_2d | monte_carlo`（`expression`, `variable`, `lower?`, `upper?`）
- **`calculus_limits_series`**：`limit | taylor_series | summation | product`（`expression`, `variable`, `point?`/`order?`, `lower?`, `upper?`）
- **`diff_equations`**：`ode_first_order_linear | ode_second_order_const | ode_separable | ode_euler_cauchy | ode_numeric | laplace_transform | fft | ifft`
  - `ode_second_order_const`：`{ a, b, c, forcing, x_var?, y_var?, x0, y0, dy0 }`；`laplace_transform`：`{ expression, variable, s_var? }`；`fft`/`ifft`：`{ signal, sample_rate? }`

## B. 线性代数、高精度、数论、图论、统计与优化
- **`linear_algebra`**：`det | trace | rank | rref | inverse | pseudoinverse | nullspace | columnspace | solve_linear | eigen | charpoly | svd | qr | lu | cholesky | matrix_exp | matrix_power | multiply | kronecker | gram_schmidt | transpose | properties`（`matrix`, `matrix_b?`, `vector?`, `power?`, `variable?`）
- **`precision_special`**：`evaluate | constant | identify | continued_fraction | special_func | complex_residue`
  - `evaluate`：`{ expression, digits?, session? }`；`constant`：`{ name, digits? }`；`identify`：`{ value, tolerance? }`；`special_func`：`{ name, args, digits? }`；`complex_residue`：`{ expression, variable, z0_re, z0_im?, radius? }`
- **`number_theory`**：`is_prime | factor_int | divisors | totient | mobius | next_prime | prime_range | prime_pi | nth_prime | gcd_lcm | extended_gcd | crt | mod_pow | mod_inv | jacobi | discrete_log | combinatorics`（`n` 支持整数或 `"1.23e28"`）
  - ⚠ `mod_pow`：`{ a, exp, modulus }` —— 底数是 **`a`**、指数是 **`exp`**；传 `b` 或 `base` 会报 `Expected integer value, got null`。
  - `mod_inv`：`{ a, modulus }`；`crt`：`{ moduli, remainders }`；`combinatorics`：`{ kind, n, k? }`（如 `kind: "catalan", n: 10`）。
- **`discrete_graph`**：`analyze | shortest_path | mst | max_flow | min_cut | topological_sort | coloring | centrality | pagerank | spectral`（`edges`, `nodes?`, `source?`, `target?`, `directed?`；边可为 `[u, v, weight]`）
- **`probability_stats`**：`descriptive | distribution | correlation | regression | hypothesis_test | bayesian_update | markov_chain`
  - `descriptive`：`{ data }`；`bayesian_update`：`{ model: "beta_binomial"|"normal_normal"|"gamma_poisson", prior_*, successes, trials, ... }`；`hypothesis_test`：`{ test: "t_1samp"|"t_2samp_welch"|"t_paired"|"anova_1way"|"chi2_gof"|"chi2_contingency"|"mann_whitney", data, popmean? }`
- **`optimization_numeric`**：`linear_program | milp | nonlinear_minimize | maximize | curve_fit | interpolate | root_numeric`
  - `linear_program`：`{ c, a_ub?, b_ub?, a_eq?, b_eq?, maximize? }`；`root_numeric`：`{ expression, variable, lower, upper }`；`interpolate`：`{ method: "cubic_spline"|"lagrange", x, y, query_x }`
- **`geometry_coords`**：`triangle_solve | polygon_metrics | conic_analysis | coord_convert | transform_3d | distance_intersection`（如 `triangle_solve`：`{ a, b, c, degrees? }`，SSS/SAS/ASA/AAS）
- **`units_constants`**：`convert | dimensional_check | constant`（`convert`：`{ value, from_unit, to_unit }`；`constant`：`{ name }`）
- **`formula_convert`**：`convert_all | expr_to_code | parse_tree | verify_steps`（`expr_to_code`：`{ expression, language: "python"|"rust"|"c"|"julia"|"matlab"|"js" }`）
- **`math_plot`**：`plot_2d | parametric_2d | polar | implicit_contour | vector_field | complex_domain | surface_3d | histogram | bloch_sphere`（需内联 PNG 时改走原生 MCP）

## C. 逻辑、形式化验证与 Lean 4
- **`logic_theorem_prover`**：`sat | boolean_analyze | truth_table | prove_entailment | boolean_equivalent | verify_identity | verify_steps`（`expression`, `lhs`/`rhs`, `premises?`, `conclusion?`）
- **`formal_verify`**：
  - `smt_solve` / `smt_prove`：`{ constraints / assumptions, theorem?, int_vars? }`
  - `smt_bv`：`{ bit_width: 1..=64, theorem, prove?: true, timeout_ms?: 5000, max_conflicts?: 250000 }`（支持 `+ - * & | ^ ~ << >> >>> rotl rotr == != < <= > >= s< s<= s> s>= 0x 0b`）
  - `smt_euf`：`{ assumptions / constraints, theorem?, formula?, prove?: true }`（`QF_EUF` 一致闭包，输出合并轨迹与有限模型反例）
  - `prove_inequality`：`{ inequality, lower?, upper? }`
  - `prove_induction`：`{ kind: "summation"|"recurrence"|"divisibility", ... }`
  - `verify_hoare`：`{ precondition, statements, postcondition, int_vars? }`
  - `model_check`：`{ states, initial_states, transitions, labels, property }`
  - `check_proof`：`{ proof_kind: "propositional"|"equational"|"calc"|"inequality", steps / chain, assumptions?, goal? }`
- **`math_verify`**（专职数学验证）：
  - `verify_equivalence`：`{ lhs, rhs, domain?: "real"|"positive"|"integer", variables? }`（精确符号证明 + 数值反例证伪）
  - `verify_integral`：`{ integrand, antiderivative, variable? }` 或定积分 `{ integrand, variable?, lower, upper, claimed_value }`
  - `verify_ode`：`{ ode, solution, variable?, function?, initial_conditions?: [{x,y,yp?}] }`
  - `verify_eigen`：`{ matrix, eigenvalue, eigenvector }`
  - `verify_calc_chain`：`{ chain / steps, assumptions? }` | `smt_euf` | `lean_auto_prove`
- **`lean_prove`**（37 策略 + 内建 `inductive`/`structure`/`Prod`/`Sum`/`Option`/`List`/`ite`/`%`/`⟨a,b⟩`/`#reduce`/`#print axioms` + 真实 `.lean` 前导适配 `import`/`open`/`set_option`/`variable`/`private`/`true`/`false`/`[]`/多行 `calc`）：
  - `check_script | start_proof | apply_tactic | undo_tactic | proof_state | export_lean4 | check_term | eval_term | auto_prove | search_lemmas | verify_axioms | batch_check | list_theorems | reset_env | run_external_lean | lean_status | check_lean_file | verify_with_lean4 | export_lake_project`
  - 外部 Lean 4 / Lake / Mathlib 连接：`lean_status`（自动探测 `QMATH_LEAN_BIN` / `PATH` / `~/.elan/bin` 与 Lake/Mathlib 工程）、`run_external_lean`（`project_dir`, `file_path`, `timeout_ms`, `lake_build_target`, 结构化诊断）、`check_lean_file`（`file_path`, `engine`）、`verify_with_lean4`（双检 `builtin_valid` + `external_verified`）、`export_lake_project`（生成 `lean-toolchain`/`lakefile.toml`/`<Name>.lean`）。
  - 新增策略：`norm_num`, `field_simp`, `push_neg`, `by_contra`, `obtain`/`rcases`, `congr`, `cc`, `split_ifs`, `specialize`, `revert`, `clear`, `ring_nf`, `calc`, `exact?`/`apply?`, `aesop`/`auto`

## D. 高等数学、量子、物理与工程（扩展 6 工具）
- **`quantum_math`**：`state_info | apply_circuit | entanglement | partial_trace | operator_algebra | fidelity | spin_matrices | clebsch_gordan | hydrogen_level`
  - `apply_circuit`：`{ num_qubits, gates: [{gate, target, control?}], initial_state? }`；`entanglement`：`{ state }`（如 `"|Phi+>"`，也接受振幅数组）
  - `operator_algebra` 的 `sub_op`：`commutator | anticommutator | expectation | uncertainty | time_evolution | properties`
- **`abstract_algebra`**：`permutation_ops | group_analyze | gf_poly | gf_field | gf_matrix | linear_code`（`group_analyze`：`{ standard_group: "Z_n"|"D_n"|"S_3"|"V_4"|"Q_8" }` 或 `cayley_table`）
- **`tensor_diffgeom`**：`metric_geometry | curve_frenet | surface_forms | tensor_ops`
  - `metric_geometry`：`{ metric, coords, compute_riemann? }`；`curve_frenet`：`{ curve, evaluate_at, parameter? }`；`tensor_ops` 的 `sub_op`：`einsum | outer | contract | symmetrize | antisymmetrize`
- **`game_information`**：`entropy | divergence | mutual_info | channel_capacity | huffman_code | zero_sum_game | nash_equilibrium | shapley_value`
  - ⚠ `entropy`：`{ probs: [...], base? }` —— 键名是 **`probs`**，传 `p` 会报 `Provide 'probs' array`。
  - `huffman_code`：`{ weights }`；`divergence`/`mutual_info` 用 `p`, `q` / `joint`；`nash_equilibrium`：`{ payoff_a, payoff_b }`
- **`signal_control`**：`convolution | spectral_analysis | digital_filter | control_system | kalman_filter`
  - `convolution`：`{ x, y, mode: "full"|"same"|"valid"|"circular"|"cross_correlate"|"autocorrelate" }`；`control_system` 的 `sub_op`：`routh_hurwitz | transfer_analysis | bode | state_space`（`num`, `den`）；`digital_filter` 的 `sub_op`：`fir_design | butterworth_2nd | apply | freq_response`
- **`pde_dynamical`**：`heat_1d | wave_1d | poisson_2d | dynamical_system | discrete_map`
  - `heat_1d`：`{ alpha, nx, nt, t_final, initial_expr, bc_left?, bc_right? }`；`discrete_map`：`{ expression, x0, steps, transient? }`；`dynamical_system` 的 `sub_op`：`stability | lyapunov`

## E. 跨学科 8 大引擎
- **`financial_actuarial`**：`time_value_money | bond_pricing | option_pricing`（`spot, strike, time, rate, volatility, option_type?: "call"|"put"|"both", style?`）`| portfolio_risk | actuarial_life`
  - `bond_pricing`：`{ face, coupon_rate, maturity_years, ytm?, price?, freq? }`
- **`crypto_lattice`**：`elliptic_curve_fp`（`sub_op: "add"|..., p, a, b, P/Q/G/k`）`| lattice_lll`（`basis, delta?, target?`）`| rsa_math`（`{ p, q, e, message? }`）`| shamir_secret`（`shares`: split 整数 / reconstruct 数组）`| quadratic_residues`
- **`stochastic_processes`**：`sde_simulate`（`model: gbm|ou|cir|custom`）`| queueing_theory`（`model: "mm1"|"mmc"|"mmck"|"mmcc"|"mg1", lambda, mu, servers?, capacity?`）`| ctmc_analyze`（`Q, t?`）`| random_walk_gambler`（`{ start_wealth, target_wealth, win_prob }`）`| hmm_inference`
- **`ml_math`**：`pca_svd | kmeans_cluster | gmm_em | regularized_regression`（`model: "ridge"|"lasso"|"logistic", X, y, lambda, fit_intercept?`）`| kernel_metrics`
- **`operations_research`**：`assignment_hungarian`（`cost_matrix`）`| knapsack_dp`（`kind: "01"|"unbounded"|"fractional", values, weights, capacity`）`| tsp_solve`（`distance_matrix`）`| scheduling_cpm`（任务依赖字段为 `predecessors`）`| transportation_eoq`
- **`computational_geometry`**：`delaunay_voronoi`（`points`）`| closest_farthest_pair`（`points`）`| polygon_ops`（`sub_op: "triangulate"|"clip_convex"|"minkowski_sum"`）`| bezier_bspline`（`control_points, t, degree?, knots?`）`| mesh_topology`（`vertices, faces`）
- **`physics_engineering`**：`special_relativity | orbital_mechanics | em_optics | thermo_fluids | structural_mechanics`
  - `em_optics`：`{ n1, n2, angle_deg }`；`special_relativity`：`{ velocity, rest_mass_kg?, proper_time?, ... }`；`structural_mechanics` 的 `sub_op: "beam_bending"` 用 `length` & `point_load`（`support: "cantilever"|"simply_supported"`）
- **`bio_chem_math`**：`stoichiometry_balance`（`equation`）`| chemical_kinetics_eq`（`sub_op?`）`| epidemiology_sir`（`model?: "sir"|"seir"|"sis", s0, i0, r0, beta, gamma, t_final?, steps?`）`| population_genetics` `| sequence_alignment`

## F. AI / 深度学习 / RL / 贝叶斯因果 / 神经网络验证（Tools 37–40）
- **`deep_learning_math`**：
  - `attention_transformer`：`{ q, k, v, causal_mask?, temperature?, num_heads?, d_out? }` 或 `{ sub_op: "rope", x, position, base?, scale? }`
  - `activations_norms_losses`：`sub_op: "activation" | "norm" | "loss"`（`relu/leaky_relu/gelu/silu/swiglu/sigmoid/tanh/softplus/softmax/log_softmax`；`layernorm/rmsnorm/batchnorm`；`cross_entropy/kl_loss/mse/huber/focal/infonce/dpo_loss`）
  - `llm_scaling_memory`：`sub_op?: "architecture" | "chinchilla" | "lora"`（GQA/SwiGLU/MoE 参数量、FLOPs、GPU 小时、ZeRO VRAM、KV-cache、Chinchilla 最优 $N^*/D^*$、LoRA 压缩比）
  - `autograd_verify`：`{ expression, variables, point, optimizer?: "sgd"|"momentum"|"adam"|"adamw"|"lion", lr?, steps?, cosine_decay? }`
  - `quantization_numerics`：`{ format: "int8_sym"|"int8_asym"|"int4_group"|"bf16"|"fp16"|"fp8_e4m3"|"fp8_e5m2", values, group_size? }`
- **`rl_control_ai`**：
  - `mdp_solve`：`{ n_states, n_actions, transitions, rewards, gamma?, method?: "policy_iteration"|"value_iteration" }`
  - `bandit_allocate`：`{ algorithm: "ucb1"|"kl_ucb"|"thompson"|"exp3", counts, successes/rewards }`
  - `policy_gradient_rlhf`：`sub_op: "gae" | "ppo" | "grpo"`（含 Schulman 无偏 KL 惩罚）
  - `mcts_ucb`：`{ q_values, visits, priors?, c_puct?, temperature? }`
  - `calibration_eval_ai`：`sub_op: "pass_at_k" | "calibration" | "significance" | "elo_bt"`（无偏 Pass@k、ECE/Brier/温度缩放 $T^*$、McNemar 精确检验、Bradley-Terry Elo）
- **`bayesian_causal_ai`**：
  - `gaussian_process`：`{ x_train, y_train, x_test, kernel?: "rbf"|"matern32"|"matern52"|"linear", length_scale?, signal_var?, noise_var?, kappa? }`
  - `causal_dag`：`{ nodes, edges, sub_op?: "d_separation"|"backdoor"|"linear_sem", x?, y?, z?, treatment?, outcome?, weight_matrix? }`
  - `conjugate_vi_mcmc`：`sub_op: "beta_binomial"|"normal_normal"|"gamma_poisson"|"dirichlet_multinomial"|"mh_mcmc"`
  - `optimal_transport`：`sub_op: "wasserstein_1d" | "sinkhorn"`（`u, v` / `a, b, cost_matrix, reg?`）
- **`nn_verify`**：
  - `ibp_crown_bounds`：`{ layers: [{ weights, biases, activation? }], lower/upper | center+epsilon, true_label?, pgd_steps? }`（IBP + 更紧反向 CROWN + PGD 反例）
  - `lipschitz_spectral`：`{ layers, x0?, true_label? }`（SVD 谱范数、全局 Lipschitz 与 $L_2$ 认证半径）
  - `exact_relu_smt`：`{ layers, lower/upper | center+epsilon, true_label | (output_index + min_value/max_value), max_branches? }`（完整精确 `QF_LRA` SMT：`SAFE_PROVED` / `UNSAFE_COUNTEREXAMPLE` / `UNKNOWN`）
  - `fairness_privacy_dp`：`sub_op: "dp_accountant"`（Balle-Wang 高斯 / Laplace / DP-SGD RDP 会计）或 `"fairness"`（`groups: [{ name, tp, fp, tn, fn }]`）
