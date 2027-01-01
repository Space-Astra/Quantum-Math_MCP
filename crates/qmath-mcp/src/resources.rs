//! Built-in MCP Resources exposing Wolfram syntax guides, CODATA constants, and live session state.

use std::sync::OnceLock;

use qmath_kernel::QuantumMathKernel;
use qmath_kernel::engines::units::CODATA_CONSTANTS;
use serde_json::{Value, json};

pub fn list_resources_json() -> &'static [Value] {
    static RESOURCES: OnceLock<Vec<Value>> = OnceLock::new();
    RESOURCES.get_or_init(|| {
        vec![
            json!({
                "uri": "qmath://guide/wolfram-syntax",
                "name": "QuantumMath Wolfram Language & LaTeX Syntax Guide",
                "description": "Quick reference for supported Wolfram Language commands, LaTeX inputs, and session variables.",
                "mimeType": "text/markdown"
            }),
            json!({
                "uri": "qmath://catalog/codata-constants",
                "name": "CODATA 2022 Physical & Astronomical Constants Catalog",
                "description": "Full table of exact & measured physical constants with uncertainties and SI units.",
                "mimeType": "application/json"
            }),
            json!({
                "uri": "qmath://session/default",
                "name": "Default Notebook Session State",
                "description": "Live snapshot of variables, user functions, assumptions, and history in the default session.",
                "mimeType": "application/json"
            }),
            json!({
                "uri": "qmath://guide/formal-verification",
                "name": "QuantumMath Formal Verification Guide",
                "description": "Reference for Exact SMT (QF_LRA/QF_LIA/QF_BV/QF_EUF), Sturm/SOS Inequality Proving, Induction, Hoare WP, CTL Model Checking, Calc Proof Auditing, and math_verify (36th tool).",
                "mimeType": "text/markdown"
            }),
            json!({
                "uri": "qmath://guide/lean4-prover",
                "name": "QuantumMath Built-in Lean 4 Dependent Type Prover Guide",
                "description": "Reference for Lean 4 syntax, inductive/structure, Curry-Howard proof terms, interactive tactic REPL (37 tactics + aesop auto_prove), axiom auditing, and Lean 4 export.",
                "mimeType": "text/markdown"
            }),
            json!({
                "uri": "qmath://guide/advanced-math-tools",
                "name": "QuantumMath Expanded Math Tools Guide (Abstract Algebra, DiffGeom, Game/Info, Signal/Control, PDE/Chaos)",
                "description": "Quick reference for the 5 expanded engines: abstract_algebra, tensor_diffgeom, game_information, signal_control, and pde_dynamical.",
                "mimeType": "text/markdown"
            }),
            json!({
                "uri": "qmath://guide/cross-domain-math",
                "name": "QuantumMath Cross-Domain Math Tools Guide (Finance, Crypto, Stochastic, ML, OR, CompGeom, Physics, Bio/Chem)",
                "description": "Quick reference for the 8 cross-domain engines: financial_actuarial, crypto_lattice, stochastic_processes, ml_math, operations_research, computational_geometry, physics_engineering, and bio_chem_math.",
                "mimeType": "text/markdown"
            }),
            json!({
                "uri": "qmath://guide/ai-ml-verification",
                "name": "QuantumMath AI, Deep Learning, RL, Causal & NN Verification Guide",
                "description": "Quick reference for the 4 AI engines (deep_learning_math, rl_control_ai, bayesian_causal_ai, nn_verify) plus ml_math and math_verify (40 tools total).",
                "mimeType": "text/markdown"
            }),
        ]
    })
}

pub fn list_resource_templates_json() -> &'static [Value] {
    static TEMPLATES: OnceLock<Vec<Value>> = OnceLock::new();
    TEMPLATES.get_or_init(|| {
        vec![json!({
            "uriTemplate": "qmath://session/{name}",
            "name": "Named Notebook Session State",
            "description": "Live snapshot of variables, user functions, assumptions, and history in any named session.",
            "mimeType": "application/json"
        })]
    })
}

pub fn read_resource(kernel: &QuantumMathKernel, uri: &str) -> Result<Value, String> {
    match uri {
        "qmath://guide/wolfram-syntax" => Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "text/markdown",
                "text": WOLFRAM_GUIDE_MD
            }]
        })),
        "qmath://catalog/codata-constants" => {
            let list: Vec<Value> = CODATA_CONSTANTS
                .iter()
                .map(|c| json!({
                    "key": c.key,
                    "symbol": c.symbol,
                    "name": c.name,
                    "value": c.value,
                    "uncertainty": c.uncertainty,
                    "unit": c.unit
                }))
                .collect();
            let text = serde_json::to_string_pretty(&list).unwrap_or_default();
            Ok(json!({
                "contents": [{
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": text
                }]
            }))
        }
        session_uri if session_uri.starts_with("qmath://session/") => {
            let sname = session_uri.trim_start_matches("qmath://session/").trim();
            if sname.is_empty() {
                return Err("Session name cannot be empty in 'qmath://session/{name}'.".into());
            }
            let snap = kernel.sessions.with_session(Some(sname), |s| s.inspect_json());
            let text = serde_json::to_string_pretty(&snap).unwrap_or_default();
            Ok(json!({
                "contents": [{
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": text
                }]
            }))
        }
        "qmath://guide/formal-verification" => Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "text/markdown",
                "text": FORMAL_VERIFY_GUIDE_MD
            }]
        })),
        "qmath://guide/lean4-prover" => Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "text/markdown",
                "text": LEAN4_GUIDE_MD
            }]
        })),
        "qmath://guide/advanced-math-tools" => Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "text/markdown",
                "text": ADVANCED_MATH_GUIDE_MD
            }]
        })),
        "qmath://guide/cross-domain-math" => Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "text/markdown",
                "text": CROSS_DOMAIN_GUIDE_MD
            }]
        })),
        "qmath://guide/ai-ml-verification" => Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "text/markdown",
                "text": AI_ML_GUIDE_MD
            }]
        })),
        other => Err(format!("Unknown resource URI '{other}'.")),
    }
}

const WOLFRAM_GUIDE_MD: &str = r#"# QuantumMath-MCP (Pure-Rust Kernel) Quick Reference

## Wolfram Language Commands (`wolfram_eval`)
- **Algebra**: `Simplify[...]`, `Expand[...]`, `Factor[...]`, `Cancel[...]`, `Together[...]`, `Apart[expr, x]`, `Collect[expr, x]`, `TrigExpand[...]`
- **Solving**: `Solve[x^2 - 5x + 6 == 0, x]`, `NSolve[...]`, `Reduce[x^2 - 4 < 0, x]`
- **Calculus**: `D[Sin[x]*Exp[x], x]`, `D[x^4, {x, 2}]`, `Integrate[Sin[x]^2, {x, 0, Pi}]`, `NIntegrate[Exp[-x^3], {x, 0, 1}]`, `Limit[Sin[x]/x, x -> 0]`, `Series[Exp[x], {x, 0, 6}]`, `Sum[1/k^2, {k, 1, Infinity}]`, `Product[k, {k, 1, 10}]`, `LaplaceTransform[Sin[3*t], t, s]`
- **Vector Calculus**: `Grad[x^2 + y^2, {x, y}]`, `Div[{x^2, y^2}, {x, y}]`, `Curl[{-y, x, 0}, {x, y, z}]`, `Laplacian[x^2 + y^2, {x, y}]`
- **Precision**: `N[Pi, 100]`, `N[Sqrt[2], 80]`, `ContinuedFraction[Pi, 12]`, `RootApproximant[1.618033988749895]`
- **Linear Algebra**: `Det[{{1,2},{3,4}}]`, `Inverse[{{1,2},{3,4}}]`, `RowReduce[{{1,2,3},{4,5,6}}]`, `Eigenvalues[{{2,1},{1,2}}]`, `CharacteristicPolynomial[{{1,2},{3,4}}, lambda]`, `MatrixExp[{{0,1},{-1,0}}]`
- **Number Theory**: `PrimeQ[997]`, `FactorInteger[2026]`, `Divisors[360]`, `EulerPhi[100]`, `GCD[48, 18]`, `PowerMod[2, 1000, 1000000007]`, `Fibonacci[100]`, `PartitionsP[50]`
- **Expanded Built-ins**: `Entropy[{p1, p2, ...}]`, `Convolve[{...}, {...}]`, `RouthHurwitz[{a_n, ..., a_0}]`, `PermutationOrder[{...}]`, `PermutationCycles[{...}]`, `BlackScholes[s, k, t, r, sigma]`, `BalanceEquation["..."]`, `LLLReduce[{{...}}]`, `HungarianAssignment[{{...}}]`, `LorentzFactor[v]`
- **Session State**: `a = 5`, `f[x_] := x^3 - 1`, `f[a]`, `%` (last output), `%2` (second output), `expr /. x -> 3`
- **LaTeX Input**: `\frac{x^2 - 1}{x - 1}`, `\sqrt{x^2 + 1}`, `\sin^2(x) + \cos^2(x)`
"#;

const FORMAL_VERIFY_GUIDE_MD: &str = r#"# QuantumMath Formal Verification Guide (`formal_verify` & `math_verify`)

1. **Exact Linear SMT (`smt_solve`, `smt_prove`)**: Uses Exact `BigRational` Dutertre-de Moura Simplex + Branch & Bound (`int_vars`) with infinitesimal strict bounds and Farkas conflict witnesses.
2. **Bit-Vector SMT (`smt_bv`)**: Hash-consed DAG bit-blasting (`bit_width: 1..=64`, supports `*`, `0b`, `>>>`, `s<`/`s<=`/`s>`/`s>=`, `rotl`/`rotr`) into a Pure-Rust CDCL SAT solver (2-watched literals, 1-UIP, VSIDS, Luby restarts) with cooperative timeout (`timeout_ms`) and conflict budget (`max_conflicts`, returning `UNKNOWN` with distinct `"timeout"` vs `"conflict_limit"` reason).
3. **Congruence Closure SMT (`smt_euf`)**: Pure-Rust `QF_EUF` Union-Find + signature table proving ground equational entailment with auditable merge trace and finite-model counterexamples.
4. **Real Algebraic / Polynomial Inequalities (`prove_inequality`)**: Exact Sturm's Theorem on univariate polynomials over $\mathbb{Q}[x]$ and Exact Rational LDLᵀ Sum-of-Squares certificates on multivariate quadratics.
5. **Mathematical Induction (`prove_induction`)**: Proves `summation` closed forms, `recurrence` solutions, and `divisibility` theorems over $\mathbb{N}$.
6. **Hoare Logic & Weakest Precondition Program Verifier (`verify_hoare`)**: Verifies `{P} C {Q}` with loop invariants & termination variants by discharging all VCs through the Exact SMT solver.
7. **CTL Finite-State Model Checker (`model_check`)**: Evaluates `AG`, `AF`, `EG`, `EF`, `AX`, `EX`, `E[p U q]`, `A[p U q]` over Kripke structures with shortest BFS counterexample traces.
8. **LCF Proof Certificate Checker (`check_proof`)**: Independently audits propositional natural deduction (CDCL SAT), equational proofs, and mixed `calc`/`inequality` chains (`=`, `<=`, `<`, `>=`, `>`).
9. **Dedicated Math Verification Tool (`math_verify`)**: `verify_equivalence` (exact + counterexample), `verify_integral` (indefinite derivative & definite Gauss-Kronrod), `verify_ode` (symbolic substitution + ICs), `verify_eigen` (exact `A*v = λ*v`), `verify_calc_chain`, `smt_euf`, and `lean_auto_prove`.
"#;

const LEAN4_GUIDE_MD: &str = r#"# QuantumMath Built-in Lean 4 Prover (`lean_prove`)

## Trusted Dependent Type Theory Kernel
- Universes: `Prop` (`Sort 0`, impredicative with proof irrelevance), `Type` (`Sort 1`), `Type u`
- Reductions: β, δ (`def`/`abbrev` unfolding), ζ (`let`), ι (`Nat.add`/`mul`/`pow`/`div`/`mod`/`gcd`/`rec`, `Prod.fst`/`snd`, `Sum.elim`, `List.length`/`append`, `Bool.*`, `ite`, user `structure` projections), η
- Built-in Types: `Nat`, `Int`, `Real`, `Bool`, `Prod`, `Sum`, `Option`, `List`, `ite`, `%`, `⟨a, b⟩`
- Syntax: `def`, `abbrev`, `axiom`, `inductive`, `structure`, `theorem`, `lemma`, `example`, `#check`, `#eval`, `#reduce`, `#print axioms`

## 37 Supported Lean 4 / Mathlib Tactics
- **Core Logic & Dependent Types**: `intro`/`intros`, `exact`, `apply`, `assumption`, `rfl`, `constructor`, `left`, `right`, `cases`, `induction`, `have`, `use`, `obtain`/`rcases`, `specialize`, `revert`, `clear`, `congr`, `split_ifs`, `contradiction`, `exfalso`, `symm`, `trans`
- **Rewriting & Simplification**: `rw [h, ← h2]`, `simp`, `simp [h]`, `push_neg`, `by_contra`, `ring_nf`, `calc`
- **Mathlib Automation (Exact Rust Engines)**: `norm_num`, `field_simp`, `ring`, `linarith` (`QF_LRA`), `omega` (`QF_LIA`), `nlinarith`/`positivity` (Sturm/SOS), `tauto`/`decide` (CDCL SAT + WHNF), `bv_decide` (`QF_BV`), `cc` (`QF_EUF` congruence closure), `exact?`/`apply?`, `aesop`/`auto`
- **Operations**: `check_script`, `start_proof`, `apply_tactic`, `undo_tactic`, `proof_state`, `auto_prove`, `search_lemmas`, `verify_axioms`, `batch_check`, `export_lean4`, `check_term`, `eval_term`, `list_theorems`, `reset_env`, `run_external_lean`, `lean_status`, `check_lean_file`, `verify_with_lean4`, `export_lake_project`
- **Real Lean 4 / Lake / Mathlib Connection**: Auto-discovers `lean`/`lake`/`elan` via `QMATH_LEAN_BIN`/`QMATH_LAKE_BIN`/`QMATH_ELAN_BIN`, `PATH`, and `~/.elan/bin`; runs `lake env lean` inside Lake projects or `lake build <target>` with bounded `timeout_ms` and structured `{ file, line, col, severity, message }` diagnostics; `check_script` accepts `.lean` preambles (`import`, `open`, `set_option`, `variable`, `private`/`noncomputable`, `true`/`false`, `[]`, multi-line `calc`); `export_lake_project` scaffolds `lean-toolchain`, `lakefile.toml`, and `<Name>.lean`.
"#;

const ADVANCED_MATH_GUIDE_MD: &str = r#"# QuantumMath Expanded Math Tools Guide

1. **`abstract_algebra`**:
   - `permutation_ops`: S_n cycles, parity/sign, order, powers, composition, subgroup generation (`generators`).
   - `group_analyze`: Finite group Cayley table verifier (`Z_n`, `D_n`, `S_3`, `V_4`, `Q_8` or custom).
   - `gf_poly` / `gf_field` / `gf_matrix`: GF(p)[x] arithmetic, Rabin irreducibility test, GF(p^n) extension arithmetic & primitivity, exact GF(p) matrix algebra.
   - `linear_code`: [n,k,d] linear codes over GF(p), parity-check H, exact min distance & syndrome/nearest-codeword decoding.
2. **`tensor_diffgeom`**:
   - `metric_geometry`: Symbolic inverse metric, Christoffel symbols, Riemann/Ricci/Einstein tensors, numeric Kretschmann scalar.
   - `curve_frenet`: Frenet-Serret frame (T, N, B), curvature κ, torsion τ, arc length.
   - `surface_forms`: First (E,F,G) & Second (L,M,N) fundamental forms, Gaussian K, Mean H, principal curvatures.
   - `tensor_ops`: ND-tensor `einsum`, `outer`, `contract`, `symmetrize`, `antisymmetrize`.
3. **`game_information`**:
   - Information theory: `entropy`, `divergence`, `mutual_info`, `channel_capacity` (Blahut-Arimoto), `huffman_code`.
   - Game theory: `zero_sum_game` (Simplex LP minimax), `nash_equilibrium` (pure + IESDS + exact rational mixed support enumeration), `shapley_value` (+ Core check).
4. **`signal_control`**:
   - DSP: `convolution` (linear/circular/xcorr/ACF/PACF), `spectral_analysis` (windowed FFT / Welch PSD), `digital_filter` (FIR, 2nd-order Butterworth, lfilter/filtfilt, freq_response).
   - Control & Estimation: `control_system` (exact Routh-Hurwitz, transfer poles/zeros/step response, Bode & margins, state-space controllability/observability), `kalman_filter`.
5. **`pde_dynamical`**:
   - PDEs: `heat_1d` (Crank-Nicolson), `wave_1d` (leapfrog + CFL check), `poisson_2d` (optimal-ω SOR).
   - Chaos & Nonlinear Dynamics: `dynamical_system` (Jacobian stability & RK4 maximal Lyapunov exponent), `discrete_map` (orbit, exact Lyapunov, period detection & bifurcation sweep).
"#;

const CROSS_DOMAIN_GUIDE_MD: &str = r#"# QuantumMath Cross-Domain Math Tools Guide

1. **`financial_actuarial`**: `time_value_money` (NPV/IRR/MIRR/loan), `bond_pricing` (price↔YTM/duration/convexity/DV01), `option_pricing` (BSM/Greeks/IV/CRR American), `portfolio_risk` (Markowitz/VaR/CVaR/Sortino/MDD), `actuarial_life` (mortality/Gompertz-Makeham/A_x/ä_x).
2. **`crypto_lattice`**: `elliptic_curve_fp` (add/mul/order/ECDH), `lattice_lll` (LLL + Babai CVP), `rsa_math` (keys/CRT/Wiener), `shamir_secret` ((t,n) split/reconstruct), `quadratic_residues` (Legendre/Tonelli-Shanks/primitive root).
3. **`stochastic_processes`**: `sde_simulate` (GBM/OU/CIR/custom), `queueing_theory` (M/M/1, M/M/c, M/M/c/K, Erlang-B, M/G/1), `ctmc_analyze` (πQ=0, exp(Qt), absorption), `random_walk_gambler`, `hmm_inference` (Forward-Backward & Viterbi).
4. **`ml_math`**: `pca_svd`, `kmeans_cluster` (K-Means++ & Silhouette), `gmm_em` (AIC/BIC), `regularized_regression` (Ridge/LASSO/Logistic IRLS + AUC), `kernel_metrics` (distances/RBF/poly/MDS).
5. **`operations_research`**: `assignment_hungarian`, `knapsack_dp` (0/1, unbounded, fractional), `tsp_solve` (Held-Karp / 2-Opt), `scheduling_cpm` (CPM/PERT), `transportation_eoq` (LP/EOQ/Newsvendor).
6. **`computational_geometry`**: `delaunay_voronoi`, `closest_farthest_pair` (+ min enclosing circle), `polygon_ops` (ear-clip/Sutherland-Hodgman/Minkowski), `bezier_bspline`, `mesh_topology` (Euler χ/genus/area/volume).
7. **`physics_engineering`**: `special_relativity`, `orbital_mechanics` (Kepler/Hohmann/elements), `em_optics` (Snell/Fresnel/ABCD/RLC/VSWR), `thermo_fluids` (VdW/Planck/Colebrook/shock), `structural_mechanics` (stress tensor/Euler-Bernoulli beam).
8. **`bio_chem_math`**: `stoichiometry_balance` (exact BigRational nullspace + molar masses), `chemical_kinetics_eq` (Arrhenius/Michaelis-Menten/pH/Nernst), `epidemiology_sir` (SIR/SEIR/SIS), `population_genetics` (Hardy-Weinberg/Leslie), `sequence_alignment` (NW/SW).
"#;

const AI_ML_GUIDE_MD: &str = r#"# QuantumMath AI, Deep Learning, RL, Causal & NN Verification Guide (Tools 37–40)

1. **`deep_learning_math`**:
   - `attention_transformer`: Scaled Dot-Product / Multi-Head Attention (+ causal mask, temperature, entropy, exact `dQ/dK/dV`) & `rope`.
   - `activations_norms_losses`: `relu`, `leaky_relu`, `gelu`, `silu`, `swiglu`, `sigmoid`, `tanh`, `softplus`, `softmax` (+ Jacobian), `log_softmax`; `layernorm`/`rmsnorm`/`batchnorm` (+ `dx`); `cross_entropy`, `kl_loss`, `mse`, `huber`, `focal`, `infonce`, `dpo_loss`.
   - `llm_scaling_memory`: Transformer/GQA/SwiGLU/MoE params, FLOPs, GPU-hours, VRAM/ZeRO & KV-cache, Chinchilla scaling law (`N*, D*`), LoRA/QLoRA sizing.
   - `autograd_verify`: Symbolic gradient & Hessian gradcheck, curvature, condition number, SGD/Momentum/Adam/AdamW/Lion trajectory simulation.
   - `quantization_numerics`: `int8_sym`, `int8_asym`, `int4_group`, `bf16`, `fp16`, `fp8_e4m3`, `fp8_e5m2` SQNR (dB) & clipping analysis.
2. **`rl_control_ai`**: `mdp_solve` (Policy/Value Iteration), `bandit_allocate` (UCB1/KL-UCB/Thompson/EXP3), `policy_gradient_rlhf` (GAE/PPO/GRPO), `mcts_ucb` (UCT/PUCT), `calibration_eval_ai` (Pass@k, ECE/Brier/Temp Scaling, McNemar+Wilson, Bradley-Terry Elo).
3. **`bayesian_causal_ai`**: `gaussian_process` (Cholesky GP + EI/PI/UCB), `causal_dag` (d-separation, minimal Pearl Backdoor, Linear SEM), `conjugate_vi_mcmc` (exact conjugate posteriors + MH-MCMC), `optimal_transport` (1D Wasserstein W1/W2 & Sinkhorn OT).
4. **`nn_verify`**: `ibp_crown_bounds` (IBP + tighter backward CROWN + PGD falsifier), `lipschitz_spectral` (SVD spectral norm & L2 radius), `exact_relu_smt` (complete exact ReLU MLP QF_LRA SMT verifier), `fairness_privacy_dp` (Balle-Wang Gaussian DP, DP-SGD RDP accountant & group fairness audit).
"#;
