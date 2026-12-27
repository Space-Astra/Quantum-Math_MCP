# QuantumMath-MCP 36 工具极简入参速查表

> 供 `qm_call(tool, operation, args)` 与 `qm_batch` 按需查阅。

## A. 旗舰求值、会话与代数微积分
- **`wolfram_eval`**（无需 `operation`）：`{ expression, session?, include_pods?: false, digits?: 30 }`
  - 特色内置：`Integrate`, `Solve`, `D`, `Limit`, `Series`, `Sum`, `Eigenvalues`, `FactorInteger`, `FullSimplify`, `TrigSimplify`, `TrigReduce`, `PowerExpand`, `LogCombine`, `Table`, `Range`, `Map`, `Length`, `First`, `Last`, `Reverse`, `Sort`, `Flatten`, `Take`, `Drop`, `Dot`, `Binomial`, `Factorial`, `PolynomialQuotient`, `PolynomialRemainder`, `PolynomialGCD`, `Coefficient`, `Exponent`, `DSolve`, `BlackScholes`, `BalanceEquation`, `LLLReduce`, `HungarianAssignment`, `LorentzFactor`, `Entropy`, `Convolve`, `RouthHurwitz`
  - 语法糖：支持 `;` 多语句顺序求值、`//` 后缀调用、`@` 前缀调用、`/@` 映射、`.` 点积/矩阵乘。
- **`session_manage`**：`define_var | define_func | set_assumptions | inspect | history | clear | delete_var | list_sessions | export_notebook`
- **`algebra_transform`**：`simplify | full_simplify | step_by_step_simplify | expand | trig_expand | trig_simplify | trig_reduce | log_combine | power_expand | factor | cancel | together | apart | collect | complete_square | substitute | polynomial_div | polynomial_gcd`（核心：`expression`, `variable?`）
- **`equation_solve`**：`solve | step_by_step_solve | solve_system | nsolve | inequality | diophantine | modular_solve`（核心：`equation` / `equations`, `variable` / `variables`）
- **`calculus_diff`**：`derivative | implicit_diff | gradient | hessian | laplacian | jacobian | divergence | curl | critical_points`
- **`calculus_integrate`**：`indefinite | definite | improper | numeric | multiple_2d | monte_carlo`
- **`calculus_limits_series`**：`limit | taylor_series | summation | product`
- **`diff_equations`**：`ode_first_order_linear | ode_second_order_const | ode_separable | ode_euler_cauchy | ode_numeric | laplace_transform | fft | ifft`

## B. 线性代数、高精度、数论、图论、统计与优化
- **`linear_algebra`**：`det | trace | rank | rref | inverse | nullspace | charpoly | eigen | svd | qr | lu | cholesky | matrix_exp | matrix_power | pinv | kronecker`（`matrix`, `variable?`）
- **`precision_special`**：`evaluate | constant | identify | continued_fraction | special_fn | residue`（`digits` 最大 2000）
- **`number_theory`**：`is_prime | factor_int | divisors | totient | mobius | next_prime | prime_pi | nth_prime | extended_gcd | crt | mod_pow | mod_inv | jacobi | discrete_log | combinatorics`（`n` 支持整数或 `"1.23e28"`）
- **`discrete_graph`**：`analyze | shortest_path | mst | max_flow | topo_sort | coloring | pagerank | spectrum`
- **`probability_stats`**：`distribution | descriptive | correlation | regression | hypothesis_test | bayes_update | markov_chain`
- **`optimization_numeric`**：`lp | milp | nonlinear | curve_fit | interpolate | root_find`
- **`geometry_coords`**：`triangle | polygon | conic | distance | rotation | convert_coords`
- **`units_constants`**：`convert | dimensional_analysis | constant | list_constants`
- **`formula_convert`**：`convert | to_code | inspect`
- **`math_plot`**：`plot_2d | parametric | polar | implicit | vector_field | complex_domain | surface_3d | histogram | bloch_sphere`（需内联 PNG 时改走原生 MCP）

## C. 逻辑、形式化验证与 Lean 4
- **`logic_theorem_prover`**：`sat | truth_table | prove_entailment | boolean_equivalent | verify_identity | verify_steps`
- **`formal_verify`**：
  - `smt_solve` / `smt_prove`：`{ constraints / assumptions, theorem?, int_vars? }`
  - `smt_bv`：`{ bit_width: 1..=64, theorem, prove?: true, timeout_ms?: 5000, max_conflicts?: 250000 }`（支持 `+ - * & | ^ ~ << >> >>> rotl rotr == != < <= > >= s< s<= s> s>= 0x 0b`）
  - `smt_euf`：`{ assumptions / constraints, theorem?, formula?, prove?: true }`（`QF_EUF` 一致闭包，输出合并轨迹与有限模型反例）
  - `prove_inequality`：`{ inequality, lower?, upper? }`
  - `prove_induction`：`{ kind: "summation"|"recurrence"|"divisibility", ... }`
  - `verify_hoare`：`{ precondition, statements, postcondition, int_vars? }`
  - `model_check`：`{ states, initial_states, transitions, labels, property }`
  - `check_proof`：`{ proof_kind: "propositional"|"equational"|"calc"|"inequality", steps / chain, assumptions?, goal? }`
- **`math_verify`**（第 36 工具，专职数学验证）：
  - `verify_equivalence`：`{ lhs, rhs, domain?: "real"|"positive"|"integer", variables? }`（精确符号证明 + 数值反例证伪）
  - `verify_integral`：`{ integrand, antiderivative, variable? }` 或定积分 `{ integrand, variable?, lower, upper, claimed_value }`
  - `verify_ode`：`{ ode, solution, variable?, function?, initial_conditions?: [{x,y,yp?}] }`
  - `verify_eigen`：`{ matrix, eigenvalue, eigenvector }`
  - `verify_calc_chain`：`{ chain / steps, assumptions? }` | `smt_euf` | `lean_auto_prove`
- **`lean_prove`**（37 策略 + 内建 `inductive`/`structure`/`Prod`/`Sum`/`Option`/`List`/`ite`/`%`/`⟨a,b⟩`/`#reduce`/`#print axioms`）：
  - `check_script | start_proof | apply_tactic | undo_tactic | proof_state | export_lean4 | check_term | eval_term | auto_prove | search_lemmas | verify_axioms | batch_check | list_theorems | reset_env | run_external_lean`
  - 新增策略：`norm_num`, `field_simp`, `push_neg`, `by_contra`, `obtain`/`rcases`, `congr`, `cc`, `split_ifs`, `specialize`, `revert`, `clear`, `ring_nf`, `calc`, `exact?`/`apply?`, `aesop`/`auto`

## D. 高等数学、量子、物理与工程（原扩展 5 工具）
- **`quantum_math`**：`apply_circuit | state_info | entanglement | density_matrix | partial_trace | commutator | expectation | evolve | fidelity | spin | clebsch_gordan | hydrogen`
- **`abstract_algebra`**：`permutation_ops | group_analyze | gf_poly | gf_field | gf_matrix | linear_code`
- **`tensor_diffgeom`**：`metric_geometry | curve_frenet | surface_forms | tensor_ops`
- **`game_information`**：`entropy | divergence | mutual_info | channel_capacity | huffman_code | zero_sum_game | nash_equilibrium | shapley_value`
- **`signal_control`**：`convolution | spectral_analysis | digital_filter | control_system | kalman_filter`
- **`pde_dynamical`**：`heat_1d | wave_1d | poisson_2d | dynamical_system | discrete_map`

## E. 跨学科 8 大引擎（Tools 28–35）
- **`financial_actuarial`**：`time_value_money | bond_pricing | option_pricing`（`spot, strike, time, rate, volatility`）`| portfolio_risk | actuarial_life`
- **`crypto_lattice`**：`elliptic_curve_fp`（`sub_op, p, a, b, P/Q/G/k`）`| lattice_lll`（`basis, delta, target?`）`| rsa_math | shamir_secret`（`shares`: split 整数 / reconstruct 数组）`| quadratic_residues`
- **`stochastic_processes`**：`sde_simulate`（`model: gbm|ou|cir|custom`）`| queueing_theory`（`mm1|mmc|mmck|mmcc|mg1`）`| ctmc_analyze`（`Q, t?`）`| random_walk_gambler | hmm_inference`
- **`ml_math`**：`pca_svd | kmeans_cluster | gmm_em | regularized_regression`（`ridge|lasso|logistic`）`| kernel_metrics`
- **`operations_research`**：`assignment_hungarian | knapsack_dp`（`01|unbounded|fractional`）`| tsp_solve | scheduling_cpm`（任务依赖字段为 `predecessors`）`| transportation_eoq`
- **`computational_geometry`**：`delaunay_voronoi | closest_farthest_pair | polygon_ops`（`triangulate|clip_convex|minkowski_sum`）`| bezier_bspline | mesh_topology`
- **`physics_engineering`**：`special_relativity | orbital_mechanics`（`kepler_solve|hohmann_transfer|orbit_elements`）`| em_optics | thermo_fluids | structural_mechanics`（`beam_bending` 用 `length` & `point_load`）
- **`bio_chem_math`**：`stoichiometry_balance`（`equation`）`| chemical_kinetics_eq | epidemiology_sir | population_genetics | sequence_alignment`
