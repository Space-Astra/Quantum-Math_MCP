//! Complete MCP Tool Definitions (35 high-cohesion Wolfram-inspired tools) with JSON Schemas.

use std::sync::OnceLock;

use serde_json::{Value, json};

fn merge_props(chunks: &[Value]) -> Value {
    let mut map = serde_json::Map::new();
    for chunk in chunks {
        if let Value::Object(m) = chunk {
            map.extend(m.clone());
        }
    }
    Value::Object(map)
}

pub fn list_tools_json() -> &'static [Value] {
    static TOOLS: OnceLock<Vec<Value>> = OnceLock::new();
    TOOLS.get_or_init(|| {
        vec![
        json!({
            "name": "wolfram_eval",
            "description": "Flagship Wolfram Language & Wolfram|Alpha-style universal math evaluator powered by the Rust kernel. Accepts Wolfram Language syntax (e.g. `Integrate[Sin[x]^2, {x, 0, Pi}]`, `Solve[x^2 - 5x + 6 == 0, x]`, `D[Exp[x]*Sin[x], x]`, `N[Pi, 100]`, `Eigenvalues[{{1,2},{3,4}}]`, `FactorInteger[2026]`, `PrimeQ[997]`, `Series[Exp[x], {x, 0, 6}]`, `Limit[Sin[x]/x, x -> 0]`, `Sum[1/k^2, {k, 1, Infinity}]`), LaTeX (`\\frac{x^2-1}{x-1}`), or standard math (`2x^2 + 3x - 5`). Supports stateful session assignments (`a = 5`, `f[x_] := x^2 + 1`), output references (`%`, `%1`), and returns Wolfram|Alpha-style structured Pods (Exact, Decimal, LaTeX, Wolfram, Roots, Derivative, Integral, Factorizations).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "expression": { "type": "string", "description": "Wolfram Language, LaTeX, or standard math expression/command." },
                    "session": { "type": "string", "description": "Optional notebook session name (default: 'default')." },
                    "include_pods": { "type": "boolean", "description": "Attach Wolfram|Alpha-style contextual analysis Pods (default: true)." },
                    "digits": { "type": "integer", "description": "Decimal digits for numeric approximations (default: 30, max: 2000)." }
                },
                "required": ["expression"]
            }
        }),
        json!({
            "name": "session_manage",
            "description": "Manage Mathematica-style stateful Notebook/Kernel sessions (define persistent symbolic variables, custom functions f(x), symbol assumptions, inspect state, view In[k]/Out[k] history, clear session, list sessions, or export Markdown notebook).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["define_var", "define_func", "set_assumptions", "inspect", "history", "clear", "delete_var", "list_sessions", "export_notebook"]
                    },
                    "session": { "type": "string", "description": "Session name (default: 'default')." },
                    "name": { "type": "string", "description": "Variable or function name." },
                    "value": { "type": "string", "description": "Expression value for define_var." },
                    "params": { "type": "array", "items": { "type": "string" }, "description": "Parameter names for define_func." },
                    "body": { "type": "string", "description": "Function body expression for define_func." },
                    "symbol": { "type": "string", "description": "Symbol name for set_assumptions." },
                    "assumptions": { "type": "object", "description": "Boolean assumption flags e.g. {\"real\": true, \"positive\": true}." },
                    "limit": { "type": "integer", "description": "Max history entries to return (default: 20)." }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "algebra_transform",
            "description": "Symbolic algebra manipulation in exact Q[x]/CAS arithmetic: simplify, step-by-step simplify, expand, trig_expand, factor over Q, cancel rational factors, together, partial fractions (apart), collect, complete_square, substitute, polynomial division, and polynomial GCD.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["simplify", "full_simplify", "step_by_step_simplify", "expand", "trig_expand", "trig_simplify", "trig_reduce", "log_combine", "power_expand", "factor", "cancel", "together", "apart", "collect", "complete_square", "substitute", "polynomial_div", "polynomial_gcd"]
                    },
                    "expression": { "type": "string", "description": "Mathematical expression (standard or LaTeX)." },
                    "variable": { "type": "string", "description": "Target variable (auto-detected for univariate)." },
                    "divisor": { "type": "string", "description": "Divisor polynomial for polynomial_div." },
                    "other": { "type": "string", "description": "Second polynomial for polynomial_gcd." },
                    "substitutions": { "type": "object", "description": "Map of variable -> replacement expression for substitute." },
                    "session": { "type": "string" }
                },
                "required": ["operation", "expression"]
            }
        }),
        json!({
            "name": "equation_solve",
            "description": "Solve algebraic/transcendental equations (exact closed-form linear, quadratic, and Cardano/Viète cubic roots over Q; honest is_exact=false & exact=null for degree >= 4 Durand-Kerner approximations), linear & nonlinear systems, numerical multi-root interval scanning (nsolve), univariate rational/polynomial inequalities (interval notation), linear Diophantine equations (ax + by = c over Z), and modular congruences (ax ≡ b mod m).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["solve", "step_by_step_solve", "solve_system", "nsolve", "inequality", "diophantine", "modular_solve"]
                    },
                    "equation": { "type": "string", "description": "Equation (e.g. 'x^2 - 5x + 6 = 0') or inequality ('x^2 - 4 < 0')." },
                    "equations": { "type": "array", "items": { "type": "string" }, "description": "Equations list for solve_system." },
                    "variable": { "type": "string", "description": "Unknown variable." },
                    "variables": { "type": "array", "items": { "type": "string" }, "description": "Unknown variables for solve_system." },
                    "initial_guess": { "type": "array", "items": { "type": "number" }, "description": "Optional starting point for nonlinear solve_system." },
                    "lower": { "type": "number", "description": "Lower scan bound for nsolve (default: -100)." },
                    "upper": { "type": "number", "description": "Upper scan bound for nsolve (default: 100)." },
                    "a": { "type": ["integer", "string"] },
                    "b": { "type": ["integer", "string"] },
                    "c": { "type": ["integer", "string"] },
                    "modulus": { "type": ["integer", "string"] },
                    "session": { "type": "string" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "calculus_diff",
            "description": "Symbolic differentiation & vector calculus: 1st/n-th derivatives (with step-by-step differentiation rules!), implicit differentiation, gradient, Jacobian, Hessian, divergence, 3D curl, Laplacian, and critical point extrema classification.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["derivative", "implicit_diff", "gradient", "jacobian", "hessian", "divergence", "curl", "laplacian", "critical_points"]
                    },
                    "expression": { "type": "string", "description": "Scalar expression or implicit equation." },
                    "expressions": { "type": "array", "items": { "type": "string" }, "description": "Vector field or function list for jacobian/divergence/curl." },
                    "variable": { "type": "string" },
                    "variables": { "type": "array", "items": { "type": "string" } },
                    "x_var": { "type": "string" },
                    "y_var": { "type": "string" },
                    "order": { "type": "integer", "description": "Derivative order (default: 1, max: 20)." },
                    "evaluate_at": { "type": "number", "description": "Optional numeric point to evaluate the derivative." },
                    "show_steps": { "type": "boolean", "description": "Include differentiation rule breakdown (default: true)." },
                    "session": { "type": "string" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "calculus_integrate",
            "description": "Symbolic & high-precision numerical integration: indefinite antiderivatives, exact definite & improper integrals (including Gaussian, Gamma, Dirichlet), adaptive 15-point Gauss-Kronrod 1D quadrature, 2D iterated quadrature, and multi-dimensional Monte Carlo integration.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["indefinite", "definite", "improper", "numeric", "multiple_2d", "monte_carlo"]
                    },
                    "expression": { "type": "string" },
                    "variable": { "type": "string" },
                    "lower": { "type": ["string", "number"], "description": "Lower limit (supports '-oo', '0', '-pi/2')." },
                    "upper": { "type": ["string", "number"], "description": "Upper limit (supports 'oo', 'pi', '1')." },
                    "tolerance": { "type": "number" },
                    "x_var": { "type": "string" },
                    "y_var": { "type": "string" },
                    "x_lower": { "type": "number" },
                    "x_upper": { "type": "number" },
                    "y_lower": { "type": "number" },
                    "y_upper": { "type": "number" },
                    "bounds": { "type": "array", "description": "List of [var, lo, hi] for monte_carlo." },
                    "samples": { "type": "integer" },
                    "seed": { "type": "integer" },
                    "session": { "type": "string" }
                },
                "required": ["operation", "expression"]
            }
        }),
        json!({
            "name": "calculus_limits_series",
            "description": "Symbolic limits (two-sided, one-sided +/-, at +/-oo with L'Hopital & asymptotics), exact Taylor/Maclaurin series expansions, finite/infinite symbolic summations (Faulhaber, geometric, p-series, exp), and exact products.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["limit", "taylor_series", "summation", "product"]
                    },
                    "expression": { "type": "string" },
                    "variable": { "type": "string" },
                    "point": { "type": ["string", "number"], "description": "Limit point or series expansion center (supports 'oo', '-oo', '0')." },
                    "direction": { "type": "string", "enum": ["both", "+", "-"], "description": "Limit approach direction." },
                    "order": { "type": "integer", "description": "Taylor series order (default: 6, max: 40)." },
                    "lower": { "type": ["string", "number"] },
                    "upper": { "type": ["string", "number"] },
                    "session": { "type": "string" }
                },
                "required": ["operation", "expression"]
            }
        }),
        json!({
            "name": "diff_equations",
            "description": "Ordinary differential equations (symbolic 1st-order linear with integrating factor, symbolic 2nd-order constant-coefficient with initial conditions, adaptive Dormand-Prince RK45 numerical IVP solver for coupled systems), symbolic/numeric Laplace transforms, and Fast Fourier Transform (FFT/IFFT).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["ode_first_order_linear", "ode_second_order_const", "ode_separable", "ode_euler_cauchy", "ode_numeric", "laplace_transform", "fft", "ifft"]
                    },
                    "f_expr": { "type": "string", "description": "f(x) in dy/dx = f(x)*g(y) for ode_separable." },
                    "g_expr": { "type": "string", "description": "g(y) in dy/dx = f(x)*g(y) for ode_separable." },
                    "x_var": { "type": "string" },
                    "y_var": { "type": "string" },
                    "p_expr": { "type": "string", "description": "P(x) in y' + P(x)y = Q(x)." },
                    "q_expr": { "type": "string", "description": "Q(x) in y' + P(x)y = Q(x)." },
                    "a": { "type": ["string", "number"], "description": "Coefficient a in a*y'' + b*y' + c*y = forcing." },
                    "b": { "type": ["string", "number"] },
                    "c": { "type": ["string", "number"] },
                    "forcing": { "type": "string" },
                    "x0": { "type": ["string", "number"] },
                    "y0": { "type": ["string", "number", "array"], "description": "Initial value y(x0) or initial state vector for ode_numeric." },
                    "dy0": { "type": ["string", "number"], "description": "Initial derivative y'(x0) for 2nd-order ODE." },
                    "rhs": { "type": "array", "items": { "type": "string" }, "description": "System RHS expressions [dy0/dt, dy1/dt, ...] for ode_numeric." },
                    "state_vars": { "type": "array", "items": { "type": "string" } },
                    "t_var": { "type": "string" },
                    "s_var": { "type": "string" },
                    "t0": { "type": "number" },
                    "tf": { "type": "number" },
                    "tolerance": { "type": "number" },
                    "max_points": { "type": "integer" },
                    "expression": { "type": "string" },
                    "s_numeric": { "type": "number", "description": "If set, evaluates Laplace transform numerically at real s." },
                    "signal": { "type": "array", "items": { "type": "number" }, "description": "Real time-domain signal samples for FFT/IFFT." },
                    "sample_rate": { "type": "number" },
                    "variable": { "type": "string" },
                    "session": { "type": "string" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "linear_algebra",
            "description": "Dual Exact-BigRational and High-Speed nalgebra Linear Algebra engine: exact determinant, trace, rank, RREF (with step-by-step row operations!), inverse, pseudoinverse, nullspace, columnspace, Ax=b & least squares, dual exact-algebraic + numeric eigen (`eigenvalues_exact`, `eigenvectors_exact`, `eigenvalues_approx`, `is_exact`), exact Faddeev-LeVerrier characteristic polynomial, SVD, QR, LU, Cholesky, Padé matrix exponential, matrix power, multiplication, Kronecker product, Gram-Schmidt, transpose, norms & properties.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["det", "trace", "rank", "rref", "inverse", "pseudoinverse", "nullspace", "columnspace", "solve_linear", "eigen", "charpoly", "svd", "qr", "lu", "cholesky", "matrix_exp", "matrix_power", "multiply", "kronecker", "gram_schmidt", "transpose", "properties"]
                    },
                    "matrix": { "type": "array", "description": "2D array of numbers or exact fraction strings (e.g. [[1, \"1/2\"], [3, 4]])." },
                    "matrix_b": { "type": "array", "description": "Second matrix for multiply or kronecker." },
                    "vector": { "type": "array", "description": "RHS vector b for solve_linear." },
                    "power": { "type": "integer", "description": "Integer exponent for matrix_power." },
                    "variable": { "type": "string", "description": "Symbol for charpoly (default: 'lambda')." }
                },
                "required": ["operation", "matrix"]
            }
        }),
        json!({
            "name": "precision_special",
            "description": "Arbitrary-precision decimal arithmetic (up to 2,000 digits via Pure-Rust dashu, including Chudnovsky Pi), mathematical constants, closed-form constant identification from decimals (identify), continued fractions & convergents, special functions (Gamma, Beta, Zeta, Zeta zeros, PolyLog, Erf, Bessel J/I, Legendre/Hermite/Laguerre/Chebyshev, Elliptic K/E, Airy Ai, LambertW, Hypergeometric 2F1), and complex Cauchy residue computation.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["evaluate", "constant", "identify", "continued_fraction", "special_func", "complex_residue"]
                    },
                    "expression": { "type": "string" },
                    "digits": { "type": "integer", "description": "Decimal precision digits (default: 50, max: 2000)." },
                    "name": { "type": "string", "description": "Constant or special function name." },
                    "value": { "type": "number", "description": "Decimal value for identify or continued_fraction." },
                    "tolerance": { "type": "number" },
                    "max_terms": { "type": "integer" },
                    "args": { "type": "array", "items": { "type": "number" }, "description": "Numeric arguments for special_func." },
                    "variable": { "type": "string" },
                    "z0_re": { "type": "number" },
                    "z0_im": { "type": "number" },
                    "radius": { "type": "number" },
                    "session": { "type": "string" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "number_theory",
            "description": "Arbitrary-precision BigInt Number Theory & Combinatorics: strong Miller-Rabin primality, Pollard's rho integer factorization, divisors, Euler totient phi(n), Mobius mu(n), prime sieve/pi(n)/nth_prime/next_prime, Extended GCD/LCM, Chinese Remainder Theorem, mod_pow, mod_inv, Jacobi symbol, Baby-Step Giant-Step discrete log, and exact combinatorics (factorial, binomial, permutations, derangements, Fibonacci, Lucas, Catalan, Bell, Stirling S2, integer partitions p(n)).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["is_prime", "factor_int", "divisors", "totient", "mobius", "next_prime", "prime_range", "prime_pi", "nth_prime", "gcd_lcm", "extended_gcd", "crt", "mod_pow", "mod_inv", "jacobi", "discrete_log", "combinatorics"]
                    },
                    "n": { "type": ["integer", "string"], "description": "Exact integer or integer string (supports scientific integer notation like \"1.23e28\")." },
                    "k": { "type": "integer" },
                    "a": { "type": ["integer", "string"] },
                    "b": { "type": ["integer", "string"] },
                    "exp": { "type": ["integer", "string"] },
                    "modulus": { "type": ["integer", "string"] },
                    "base": { "type": "integer" },
                    "target": { "type": "integer" },
                    "start": { "type": "integer" },
                    "end": { "type": "integer" },
                    "remainders": { "type": "array" },
                    "moduli": { "type": "array" },
                    "kind": { "type": "string", "description": "For combinatorics: factorial, binomial, permutations, derangements, fibonacci, lucas, catalan, bell, stirling2, partitions." }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "discrete_graph",
            "description": "Graph Theory & Network Analysis (directed/undirected weighted graphs via petgraph): structural analysis (components, SCC, bipartite, DAG, Eulerian, density), Bellman-Ford/Dijkstra shortest paths, Kruskal MST, Edmonds-Karp Max-Flow & Min-Cut, topological sort, Welsh-Powell coloring, PageRank & degree centrality, and Adjacency/Laplacian spectral eigenvalues (Fiedler algebraic connectivity).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["analyze", "shortest_path", "mst", "max_flow", "min_cut", "topological_sort", "coloring", "centrality", "pagerank", "spectral"]
                    },
                    "directed": { "type": "boolean", "description": "Whether edges are directed (default: false)." },
                    "nodes": { "type": "array", "description": "Optional explicit list of node labels." },
                    "edges": { "type": "array", "description": "List of [u, v] or [u, v, weight] or {from, to, weight}." },
                    "source": { "type": ["string", "integer"] },
                    "target": { "type": ["string", "integer"] }
                },
                "required": ["operation", "edges"]
            }
        }),
        json!({
            "name": "probability_stats",
            "description": "Statistics, Probability Distributions, Regression, Hypothesis Testing, Bayesian Conjugate Updates & Markov Chains: descriptive stats, 15 continuous/discrete distributions (PDF/PMF/CDF/SF/Quantile/Moments/Entropy), Pearson/Spearman/Kendall correlation, polynomial OLS regression, hypothesis tests (1-sample/Welch/paired t-test, 1-way ANOVA, Chi2 goodness/contingency, Mann-Whitney U), Bayesian updates (Beta-Binomial, Normal-Normal, Gamma-Poisson), and Markov chain stationary distribution.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["descriptive", "distribution", "correlation", "regression", "hypothesis_test", "bayesian_update", "markov_chain"]
                    },
                    "data": { "type": "array", "items": { "type": "number" } },
                    "data_b": { "type": "array", "items": { "type": "number" } },
                    "x": { "type": ["array", "number"] },
                    "y": { "type": "array", "items": { "type": "number" } },
                    "q": { "type": "number", "description": "Probability level for quantile/inverse CDF." },
                    "distribution": { "type": "string" },
                    "dist_params": { "type": "object" },
                    "degree": { "type": "integer", "description": "Polynomial regression degree (default: 1)." },
                    "test": { "type": "string", "description": "t_1samp, t_2samp_welch, t_paired, anova_1way, chi2_gof, chi2_contingency, mann_whitney." },
                    "popmean": { "type": "number" },
                    "groups": { "type": "array" },
                    "observed": { "type": "array", "items": { "type": "number" } },
                    "expected": { "type": "array", "items": { "type": "number" } },
                    "table": { "type": "array" },
                    "model": { "type": "string", "description": "beta_binomial, normal_normal, gamma_poisson." },
                    "prior_alpha": { "type": "number" },
                    "prior_beta": { "type": "number" },
                    "prior_mean": { "type": "number" },
                    "prior_var": { "type": "number" },
                    "obs_var": { "type": "number" },
                    "successes": { "type": "number" },
                    "trials": { "type": "number" },
                    "transition_matrix": { "type": "array" },
                    "steps": { "type": "integer" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "optimization_numeric",
            "description": "Operations Research & Numerical Optimization: Two-Phase Simplex Linear Programming (LP), Branch-and-Bound Mixed-Integer Linear Programming (MILP), Nelder-Mead nonlinear minimization/maximization (with optional inequality constraints), parametric nonlinear curve fitting, Natural Cubic Spline & Lagrange interpolation, and Brent/multi-root finding.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["linear_program", "milp", "nonlinear_minimize", "maximize", "curve_fit", "interpolate", "root_numeric"]
                    },
                    "c": { "type": "array", "items": { "type": "number" }, "description": "Objective vector for LP/MILP." },
                    "a_ub": { "type": "array", "description": "Inequality matrix A_ub x <= b_ub." },
                    "b_ub": { "type": "array", "items": { "type": "number" } },
                    "a_eq": { "type": "array", "description": "Equality matrix A_eq x = b_eq." },
                    "b_eq": { "type": "array", "items": { "type": "number" } },
                    "integer_vars": { "type": "array", "items": { "type": "integer" }, "description": "0-based indices of integer variables for MILP." },
                    "maximize": { "type": "boolean" },
                    "expression": { "type": "string" },
                    "variables": { "type": "array", "items": { "type": "string" } },
                    "variable": { "type": "string" },
                    "initial_guess": { "type": "array", "items": { "type": "number" } },
                    "constraints_le": { "type": "array", "items": { "type": "string" }, "description": "Inequality expressions g(x) <= 0." },
                    "model": { "type": "string" },
                    "parameters": { "type": "array", "items": { "type": "string" } },
                    "x": { "type": "array", "items": { "type": "number" } },
                    "y": { "type": "array", "items": { "type": "number" } },
                    "query_x": { "type": "array", "items": { "type": "number" } },
                    "method": { "type": "string", "enum": ["cubic_spline", "lagrange"] },
                    "lower": { "type": "number" },
                    "upper": { "type": "number" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "logic_theorem_prover",
            "description": "Formal Propositional Logic, DPLL SAT Solver, Truth Tables, Quine-McCluskey Boolean Minimization, Logical Entailment Prover, AND Multi-Layered Mathematical Identity & Step-by-Step Algebraic Derivation Verifier (ideal for AI self-verification of derivations!).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["sat", "boolean_analyze", "truth_table", "prove_entailment", "boolean_equivalent", "verify_identity", "verify_steps"]
                    },
                    "expression": { "type": "string", "description": "Boolean formula e.g. '(A -> B) & (B -> C) -> (A -> C)'." },
                    "premises": { "type": "array", "items": { "type": "string" } },
                    "conclusion": { "type": "string" },
                    "lhs": { "type": "string" },
                    "rhs": { "type": "string" },
                    "steps": { "type": "array", "items": { "type": "string" }, "description": "Ordered algebraic derivation steps to validate transition-by-transition." }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "quantum_math",
            "description": "Quantum Mechanics & Quantum Computing Engine: multi-qubit statevector & circuit simulator (I,X,Y,Z,H,S,T,Rx,Ry,Rz,U3,CNOT,CZ,CY,SWAP,Toffoli), Dirac ket & Bloch vector, density matrix, partial trace, von Neumann entanglement entropy, 2-qubit Wootters concurrence, Schmidt decomposition, commutator/anticommutator, expectation & Heisenberg-Robertson uncertainty verification, unitary evolution e^(-iHt)|psi>, fidelity & trace distance, Spin-s matrices, exact Clebsch-Gordan coefficients, and Hydrogen atom energy levels.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["state_info", "apply_circuit", "entanglement", "partial_trace", "operator_algebra", "fidelity", "spin_matrices", "clebsch_gordan", "hydrogen_level"]
                    },
                    "state": { "description": "Named ket ('|0>', '|+>', '|Phi+>', '|GHZ>', '|01>') or complex amplitude array." },
                    "state_b": { "description": "Second quantum state for fidelity." },
                    "initial_state": { "description": "Initial state for apply_circuit (default: |00...0>)." },
                    "num_qubits": { "type": "integer", "description": "Number of qubits (1..14) for apply_circuit." },
                    "gates": { "type": "array", "description": "Gate sequence e.g. [{\"gate\":\"H\",\"target\":0}, {\"gate\":\"CNOT\",\"control\":0,\"target\":1}]." },
                    "keep_qubits": { "type": "array", "items": { "type": "integer" }, "description": "Subsystem qubits to retain in partial trace." },
                    "sub_op": { "type": "string", "enum": ["commutator", "anticommutator", "expectation", "uncertainty", "time_evolution", "properties"] },
                    "operator_a": { "type": "array", "description": "2D complex matrix (supports strings like 'i', '-i')." },
                    "operator_b": { "type": "array" },
                    "time": { "type": "number" },
                    "hbar": { "type": "number" },
                    "spin": { "type": "number", "description": "Half-integer spin s (e.g. 0.5, 1, 1.5)." },
                    "j1": { "type": "number" }, "m1": { "type": "number" },
                    "j2": { "type": "number" }, "m2": { "type": "number" },
                    "J": { "type": "number" }, "M": { "type": "number" },
                    "n": { "type": "integer" }, "Z": { "type": "number" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "geometry_coords",
            "description": "2D/3D Analytic & Computational Geometry: complete triangle solver (SSS/SAS/ASA/AAS), polygon metrics (Shoelace area, perimeter, centroid, convexity, Graham-scan convex hull, point-in-polygon), conic section classifier, 2D/3D distances & line intersections, 3D axis-angle & quaternion rotations, and Cartesian/Polar/Cylindrical/Spherical coordinate conversions.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["triangle_solve", "polygon_metrics", "conic_analysis", "coord_convert", "transform_3d", "distance_intersection"]
                    },
                    "a": { "type": "number" }, "b": { "type": "number" }, "c": { "type": "number" },
                    "A": { "type": "number" }, "B": { "type": "number" }, "C": { "type": "number" },
                    "D": { "type": "number" }, "E": { "type": "number" }, "F": { "type": "number" },
                    "degrees": { "type": "boolean" },
                    "points": { "type": "array" },
                    "test_point": { "type": "array" },
                    "from": { "type": "string", "enum": ["cartesian", "polar", "cylindrical", "spherical"] },
                    "to": { "type": "string", "enum": ["cartesian", "polar", "cylindrical", "spherical"] },
                    "coords": { "type": "array", "items": { "type": "number" } },
                    "point": { "type": "array", "items": { "type": "number" } },
                    "axis": { "type": "array", "items": { "type": "number" } },
                    "angle_deg": { "type": "number" }, "angle_rad": { "type": "number" },
                    "p1": { "type": "array" }, "p2": { "type": "array" },
                    "q1": { "type": "array" }, "q2": { "type": "array" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "units_constants",
            "description": "Physical Unit Conversion (100+ compound SI/imperial/astronomical/atomic units with prefixes like km/h, kg*m^2/s^2, eV, atm, degC, AU, ly, MiB), 7-dimension SI dimensional compatibility checker, and CODATA 2022 Physical & Astronomical Constants catalog.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["convert", "dimensional_check", "constant"]
                    },
                    "value": { "type": "number" },
                    "from_unit": { "type": "string" },
                    "to_unit": { "type": "string" },
                    "unit_a": { "type": "string" },
                    "unit_b": { "type": "string" },
                    "name": { "type": "string", "description": "Constant symbol/keyword (e.g. 'c', 'hbar', 'G', 'planck', or 'all')." }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "math_plot",
            "description": "Pure-Rust Publication-Quality Math Plotter returning both saved PNG/SVG file paths AND inline MCP PNG ImageContent: 2D multi-function plots, parametric 2D curves, polar plots, implicit zero-level contours, 2D vector fields, Complex Domain Coloring (Wolfram ComplexPlot!), 3D isometric surfaces, data histograms, and 3D Quantum Bloch Sphere visualization.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["plot_2d", "parametric_2d", "polar", "implicit_contour", "vector_field", "complex_domain", "surface_3d", "histogram", "bloch_sphere"]
                    },
                    "title": { "type": "string" },
                    "expression": { "type": "string" },
                    "expressions": { "type": "array", "items": { "type": "string" } },
                    "x_expr": { "type": "string" }, "y_expr": { "type": "string" },
                    "fx": { "type": "string" }, "fy": { "type": "string" },
                    "variable": { "type": "string" },
                    "x_min": { "type": "number" }, "x_max": { "type": "number" },
                    "y_min": { "type": "number" }, "y_max": { "type": "number" },
                    "t_min": { "type": "number" }, "t_max": { "type": "number" },
                    "theta_max": { "type": "number" },
                    "data": { "type": "array", "items": { "type": "number" } },
                    "bins": { "type": "integer" },
                    "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" },
                    "width": { "type": "integer" }, "height": { "type": "integer" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "formula_convert",
            "description": "Convert mathematical expressions between Standard Math, LaTeX, Wolfram Language, and executable code (Rust, Python/NumPy, C, Julia, MATLAB, JavaScript), inspect symbolic AST structure, or verify multi-step algebraic derivations.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["convert_all", "expr_to_code", "parse_tree", "verify_steps"]
                    },
                    "expression": { "type": "string" },
                    "language": { "type": "string", "enum": ["rust", "python", "c", "julia", "matlab", "js"] },
                    "steps": { "type": "array", "items": { "type": "string" } },
                    "session": { "type": "string" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "formal_verify",
            "description": "Pure-Rust Formal Verification Suite with machine-checkable proof certificates and exact counterexamples: (1) `smt_solve` & `smt_prove`: Exact BigRational Dutertre-de Moura Simplex (QF_LRA) + Branch-and-Bound (QF_LIA) with Farkas conflict witness; (2) `smt_bv`: Fixed-width Bit-Vector bit-blasted SAT prover (QF_BV bitwise identities & overflow detection); (3) `prove_inequality`: Exact Sturm's Theorem univariate polynomial prover + Exact Rational LDL^T Sum-of-Squares (SOS) multivariate quadratic prover; (4) `prove_induction`: Formal mathematical induction for summation formulas, recurrences, and modular divisibility; (5) `verify_hoare`: Hoare Logic & Dijkstra Weakest Precondition (wp) program verifier with loop invariants & termination variants; (6) `model_check`: Finite-state Kripke CTL temporal logic model checker (AG/AF/EG/EF/AX/EX/AU/EU + shortest counterexample trace); (7) `check_proof`: Independent LCF-style Natural Deduction & Equational Proof Certificate Checker.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": {
                            "type": "string",
                            "enum": ["smt_solve", "smt_prove", "smt_bv", "smt_euf", "prove_inequality", "prove_induction", "verify_hoare", "model_check", "check_proof"]
                        },
                        "constraints": { "type": "array", "items": { "type": "string" }, "description": "Linear arithmetic formulas for smt_solve." },
                        "assumptions": { "type": "array", "items": { "type": "string" }, "description": "Premises for smt_prove." },
                        "theorem": { "type": "string", "description": "Theorem/goal formula for smt_prove or smt_bv." },
                        "formula": { "type": "string" },
                        "int_vars": { "type": "array", "items": { "type": "string" }, "description": "Variables constrained to exact integers (QF_LIA / Hoare)." },
                        "bit_width": { "type": "integer", "description": "Bit-vector width (1..=64, default 8) for smt_bv." },
                        "timeout_ms": { "type": "integer", "description": "Optional per-call timeout in ms (default 5000 for smt_bv, 15000 global)." },
                        "max_conflicts": { "type": "integer", "description": "Optional CDCL conflict budget for smt_bv (default 250000)." },
                        "prove": { "type": "boolean", "description": "For smt_bv: true to prove universally (default), false to check SAT." },
                        "inequality": { "type": "string", "description": "Polynomial or quadratic inequality e.g. 'x^2 - 4*x + 5 > 0' or 'x^2 + y^2 - 2*x*y >= 0'." },
                        "lower": { "type": ["number", "string"], "description": "Optional lower domain bound for univariate prove_inequality." },
                        "upper": { "type": ["number", "string"], "description": "Optional upper domain bound for univariate prove_inequality." }
                    }),
                    json!({
                        "kind": { "type": "string", "enum": ["summation", "recurrence", "divisibility"], "description": "Kind for prove_induction." },
                        "variable": { "type": "string" },
                        "index_var": { "type": "string" },
                        "base_n": { "type": "integer" },
                        "term": { "type": "string" },
                        "closed_form": { "type": "string" },
                        "base_value": { "type": ["string", "number"] },
                        "recurrence_rhs": { "type": "string" },
                        "fn_symbol": { "type": "string" },
                        "expression": { "type": "string" },
                        "divisor": { "type": "integer" },
                        "precondition": { "type": "string", "description": "Hoare triple precondition P." },
                        "postcondition": { "type": "string", "description": "Hoare triple postcondition Q." },
                        "statements": { "type": "array", "description": "Program AST for verify_hoare: [{type:'assign',var:'x',expr:'...'}, {type:'if',condition:'...',then:[...],else:[...]}, {type:'while',condition:'...',invariant:'...',variant:'...',body:[...]}, {type:'assert',condition:'...'}]." },
                        "states": { "type": "array", "items": { "type": "string" }, "description": "Finite state names for model_check." },
                        "initial_states": { "type": "array", "items": { "type": "string" } },
                        "transitions": { "type": "array", "description": "Directed state transitions [[from, to], ...]." },
                        "labels": { "type": "object", "description": "Map state_name -> [atomic_propositions]." },
                        "property": { "type": "string", "description": "CTL temporal property e.g. 'AG ~(crit1 & crit2)' or 'AG (req -> AF ack)'." },
                        "proof_kind": { "type": "string", "enum": ["propositional", "equational", "calc", "inequality"], "description": "Mode for check_proof." },
                        "steps": { "type": "array", "description": "Ordered proof steps for check_proof." },
                        "goal": { "type": "string", "description": "Target goal formula for propositional check_proof." }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "lean_prove",
            "description": "Built-in Pure-Rust Lean 4 Dependent Type Theory Kernel, Interactive Tactic Proof Assistant & External Lake/Mathlib Bridge. Supports: (1) `check_script`: verify Lean 4 scripts including real `.lean` preambles (`import`, `open`, `set_option`, `variable`, `private`/`noncomputable`, `true`/`false`, `[]`, multi-line `calc`, `inductive`, `structure`, `#check`, `#eval`, `#reduce`, `#print axioms`); (2) Interactive Proof REPL (`start_proof`, `apply_tactic`, `undo_tactic`, `proof_state`) with 37 tactics; (3) `auto_prove`, `search_lemmas`, `verify_axioms`, `batch_check`, `export_lean4`, `check_term`, `eval_term`, `list_theorems`, `reset_env`; (4) External Lean 4 / Lake / Mathlib bridge: `lean_status`, `run_external_lean` (`project_dir`/`file_path`/`timeout_ms`/`lake_build_target`/structured diagnostics), `check_lean_file`, `verify_with_lean4` (dual-check), and `export_lake_project`.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": {
                            "type": "string",
                            "enum": ["check_script", "start_proof", "apply_tactic", "undo_tactic", "proof_state", "export_lean4", "check_term", "eval_term", "auto_prove", "search_lemmas", "verify_axioms", "batch_check", "list_theorems", "reset_env", "run_external_lean", "lean_status", "check_lean_file", "verify_with_lean4", "export_lake_project"]
                        },
                        "script": { "type": "string", "description": "Lean 4 script for check_script/verify_with_lean4/export_lake_project." },
                        "code": { "type": "string", "description": "Lean 4 source code for run_external_lean/verify_with_lean4/export_lake_project." },
                        "persist": { "type": "boolean", "description": "Persist verified defs/theorems into global Lean env (default: false)." },
                        "proof_session": { "type": "string", "description": "Named interactive proof session (default: 'default')." },
                        "name": { "type": "string", "description": "Theorem/declaration name for start_proof or verify_axioms." },
                        "goal": { "type": "string", "description": "Lean 4 target proposition for start_proof/auto_prove/search_lemmas." },
                        "query": { "type": "string", "description": "Search query for search_lemmas." },
                        "limit": { "type": "integer", "description": "Max lemma hits for search_lemmas." },
                        "max_depth": { "type": "integer", "description": "Max recursion depth (1..=6) for auto_prove." },
                        "items": { "type": "array", "description": "List of { id?, script? | goal? } items for batch_check." },
                        "hypotheses": { "type": "array", "description": "Optional initial hypotheses [{\"name\":\"h\",\"type\":\"x + y <= 10\"}]." },
                        "tactic": { "type": "string", "description": "Single tactic or ';'-separated tactics for apply_tactic." },
                        "tactics": { "type": "array", "items": { "type": "string" }, "description": "Ordered tactics list for apply_tactic." },
                        "term": { "type": "string", "description": "Lean 4 expression/proof term for check_term or eval_term." }
                    }),
                    json!({
                        "file_path": { "type": "string", "description": "Path to a .lean file for check_lean_file or run_external_lean." },
                        "project_dir": { "type": "string", "description": "Optional Lake/Mathlib project root for lean_status/run_external_lean/check_lean_file/verify_with_lean4." },
                        "timeout_ms": { "type": "integer", "description": "Wall-clock timeout in ms (500..=120000, default 15000) for external Lean/Lake calls." },
                        "lake_build_target": { "type": "string", "description": "Optional Lake build target name for run_external_lean." },
                        "engine": { "type": "string", "enum": ["auto", "builtin", "external", "both"], "description": "Verification engine mode for check_lean_file." },
                        "require_external": { "type": "boolean", "description": "For verify_with_lean4: flag EXTERNAL_LEAN_UNAVAILABLE if external lean is absent." },
                        "project_name": { "type": "string", "description": "Lake project identifier for export_lake_project (default: 'QuantumProofs')." },
                        "lean_version": { "type": "string", "description": "Lean 4 toolchain version for export_lake_project (e.g. '4.14.0' or 'leanprover/lean4:v4.14.0')." },
                        "use_mathlib": { "type": "boolean", "description": "Force Mathlib dependency on/off in export_lake_project (auto-detected if omitted)." },
                        "output_dir": { "type": "string", "description": "Optional directory to write scaffolded Lake project files (in-memory only if omitted)." }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "abstract_algebra",
            "description": "Abstract Algebra, Finite Fields & Coding Theory: (1) `permutation_ops`: S_n cycles, parity/sign, order, power, compose, subgroup generation; (2) `group_analyze`: finite group Cayley table axioms, abelian/cyclic/generators, element orders, center Z(G) (Z_n, D_n, S_3, V_4, Q_8 or custom); (3) `gf_poly`: GF(p)[x] arithmetic, GCD/ExtGCD, pow_mod, Rabin irreducibility test, roots; (4) `gf_field`: GF(p^n) extension field arithmetic, inverse, power, multiplicative order, primitivity; (5) `gf_matrix`: exact GF(p) RREF, det, rank, inverse, solve, nullspace; (6) `linear_code`: [n,k,d] linear codes over GF(p), parity-check H, exact min distance, syndrome/nearest-codeword decoding.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["permutation_ops", "group_analyze", "gf_poly", "gf_field", "gf_matrix", "linear_code"]
                    },
                    "sub_op": { "type": "string", "description": "Sub-operation (e.g. analyze/compose/inverse/power/subgroup; add/sub/mul/div_rem/gcd/extended_gcd/pow_mod/is_irreducible/roots; inv/pow/order/is_primitive; rref/det/rank/inverse/solve/nullspace)." },
                    "perm": { "type": "array", "items": { "type": "integer" }, "description": "1-based permutation array e.g. [2, 3, 1]." },
                    "perm_b": { "type": "array" },
                    "cycles": { "type": "array", "description": "Disjoint cycles e.g. [[1,2,3]]." },
                    "generators": { "type": "array", "description": "Generator permutations for subgroup." },
                    "degree": { "type": "integer" },
                    "power": { "type": "integer" },
                    "standard_group": { "type": "string", "description": "Z_n, D_n, S_3, V_4, or Q_8." },
                    "n": { "type": "integer" },
                    "cayley_table": { "type": "array" },
                    "labels": { "type": "array", "items": { "type": "string" } },
                    "p": { "type": ["integer", "string"], "description": "Prime modulus p (default: 2 for codes/GF)." },
                    "a": { "type": "array", "items": { "type": "integer" }, "description": "Ascending-degree polynomial/field element over GF(p)." },
                    "b": { "type": "array", "items": { "type": "integer" } },
                    "poly_mod": { "type": "array", "items": { "type": "integer" } },
                    "modulus_poly": { "type": "array", "items": { "type": "integer" } },
                    "exp": { "type": "integer" },
                    "matrix": { "type": "array" },
                    "vector": { "type": "array", "items": { "type": "integer" } },
                    "generator_matrix": { "type": "array" },
                    "received": { "type": "array", "items": { "type": "integer" } }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "tensor_diffgeom",
            "description": "Tensor Calculus, Riemannian / Differential Geometry & ND-Tensor Operations: (1) `metric_geometry`: symbolic inverse metric g^{μν}, det(g), Christoffel symbols Γ^λ_{μν}, Riemann R^ρ_{σμν}, Ricci tensor/scalar, Einstein tensor G_{μν}, and numeric Kretschmann scalar K; (2) `curve_frenet`: symbolic & numeric Frenet-Serret frame (T, N, B), curvature κ, torsion τ, and arc length; (3) `surface_forms`: First (E,F,G) & Second (L,M,N) fundamental forms, Gaussian K, Mean H, principal curvatures; (4) `tensor_ops`: ND-tensor einsum contraction, outer product, axis trace, symmetrization & antisymmetrization.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["metric_geometry", "curve_frenet", "surface_forms", "tensor_ops"]
                    },
                    "coords": { "type": "array", "items": { "type": "string" }, "description": "Coordinate names (1..=4) e.g. [\"r\",\"theta\"]." },
                    "metric": { "type": "array", "description": "Square array of symbolic metric expressions g_{μν}." },
                    "compute_riemann": { "type": "boolean", "description": "Compute Riemann, Ricci, Einstein tensors (default: true)." },
                    "evaluate_at": { "description": "Object {coord: number} for metric/surface or scalar t for curve_frenet." },
                    "curve": { "type": "array", "items": { "type": "string" }, "description": "2D or 3D parametric curve [x(t), y(t), z(t)]." },
                    "parameter": { "type": "string" },
                    "arc_length_range": { "type": "array", "items": { "type": "number" } },
                    "surface": { "type": "array", "items": { "type": "string" }, "description": "3D parametric surface [x(u,v), y(u,v), z(u,v)]." },
                    "u_var": { "type": "string" },
                    "v_var": { "type": "string" },
                    "sub_op": { "type": "string", "enum": ["einsum", "outer", "contract", "symmetrize", "antisymmetrize"] },
                    "equation": { "type": "string", "description": "Einsum equation e.g. 'ij,jk->ik'." },
                    "tensors": { "type": "array" },
                    "tensor": { "type": "array" },
                    "axes": { "type": "array", "items": { "type": "integer" } }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "game_information",
            "description": "Information Theory & Game Theory: (1) `entropy`: Shannon, max, normalized, perplexity, min/collision & Rényi entropy; (2) `divergence`: KL, Jensen-Shannon divergence/distance, cross-entropy, TV, Hellinger, Bhattacharyya; (3) `mutual_info`: joint P(X,Y) marginals, conditional entropies, I(X;Y), NMI, VI; (4) `channel_capacity`: Blahut-Arimoto DMC capacity & optimal input distribution; (5) `huffman_code`: deterministic optimal prefix-free Huffman coding; (6) `zero_sum_game`: saddle points & LP minimax mixed equilibrium; (7) `nash_equilibrium`: bimatrix pure Nash, IESDS elimination, exact BigRational mixed support enumeration; (8) `shapley_value`: cooperative TU-game Shapley values & Core check.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["entropy", "divergence", "mutual_info", "channel_capacity", "huffman_code", "zero_sum_game", "nash_equilibrium", "shapley_value"]
                    },
                    "probs": { "type": "array", "items": { "type": "number" } },
                    "p": { "type": "array", "items": { "type": "number" } },
                    "q": { "type": "array", "items": { "type": "number" } },
                    "base": { "type": "number", "description": "Logarithm base (default: 2.0)." },
                    "alpha": { "type": "number", "description": "Rényi entropy order alpha." },
                    "joint": { "type": "array" },
                    "transition_matrix": { "type": "array" },
                    "tolerance": { "type": "number" },
                    "max_iters": { "type": "integer" },
                    "weights": { "description": "Object {sym: weight} or array of weights for Huffman coding." },
                    "encode_symbols": { "type": "array" },
                    "payoff_matrix": { "type": "array" },
                    "payoff_a": { "type": "array" },
                    "payoff_b": { "type": "array" },
                    "players": { "type": "array", "items": { "type": "string" } },
                    "characteristic_fn": { "type": "object", "description": "Map comma-separated coalitions e.g. {'A,B': 1} to values." }
                },
                "required": ["operation"]
            }
        }),
        {
            let mut props = serde_json::Map::new();
            let p1 = json!({
                "operation": {
                    "type": "string",
                    "enum": ["convolution", "spectral_analysis", "digital_filter", "control_system", "kalman_filter"]
                },
                "sub_op": { "type": "string", "description": "For digital_filter: fir_design/butterworth_2nd/apply/freq_response. For control_system: routh_hurwitz/transfer_analysis/bode/state_space." },
                "x": { "type": "array", "items": { "type": "number" } },
                "y": { "type": "array", "items": { "type": "number" } },
                "mode": { "type": "string", "enum": ["full", "same", "valid", "circular", "cross_correlate", "autocorrelate"] },
                "max_lag": { "type": "integer" },
                "signal": { "type": "array", "items": { "type": "number" } },
                "sample_rate": { "type": "number" },
                "window": { "type": "string", "enum": ["hann", "hamming", "blackman", "rect"] },
                "segment_len": { "type": "integer" },
                "top_k": { "type": "integer" },
                "filter_type": { "type": "string", "enum": ["lowpass", "highpass", "bandpass"] },
                "num_taps": { "type": "integer" },
                "cutoff": { "type": "number" },
                "high_cutoff": { "type": "number" },
                "b": { "type": "array", "items": { "type": "number" } },
                "a": { "type": "array", "items": { "type": "number" } },
                "zero_phase": { "type": "boolean" },
                "n_freqs": { "type": "integer" }
            });
            let p2 = json!({
                "num": { "type": "array", "description": "Numerator coeffs (descending powers of s)." },
                "den": { "type": "array", "description": "Denominator coeffs (descending powers of s)." },
                "t_final": { "type": "number" },
                "steps": { "type": "integer" },
                "w_min": { "type": "number" },
                "w_max": { "type": "number" },
                "n_points": { "type": "integer" },
                "A": { "type": "array" }, "B": { "type": "array" }, "C": { "type": "array" }, "D": { "type": "array" },
                "F": { "type": "array" }, "H": { "type": "array" }, "Q": { "type": "array" }, "R": { "type": "array" },
                "x0": { "type": "array", "items": { "type": "number" } },
                "P0": { "type": "array" },
                "measurements": { "type": "array" },
                "controls": { "type": "array" }
            });
            if let Value::Object(m) = p1 { props.extend(m); }
            if let Value::Object(m) = p2 { props.extend(m); }
            json!({
                "name": "signal_control",
                "description": "Signal Processing, Digital Filters, Control Theory & Kalman Filtering: (1) `convolution`: full/same/valid/circular convolution, cross-correlation, ACF & Levinson-Durbin PACF; (2) `spectral_analysis`: windowed FFT / Welch PSD, peaks, centroid, bandwidth; (3) `digital_filter`: windowed-sinc FIR, 2nd-order Butterworth IIR biquad, lfilter/filtfilt, frequency response; (4) `control_system`: exact BigRational Routh-Hurwitz, transfer function poles/zeros/step response, Bode plot & margins, state-space controllability/observability; (5) `kalman_filter`: discrete-time linear Kalman filter with log-likelihood.",
                "inputSchema": {
                    "type": "object",
                    "properties": Value::Object(props),
                    "required": ["operation"]
                }
            })
        },
        {
            let mut props = serde_json::Map::new();
            let p1 = json!({
                "operation": {
                    "type": "string",
                    "enum": ["heat_1d", "wave_1d", "poisson_2d", "dynamical_system", "discrete_map"]
                },
                "sub_op": { "type": "string", "enum": ["stability", "lyapunov"] },
                "alpha": { "type": "number" },
                "c": { "type": "number" },
                "x_min": { "type": "number" }, "x_max": { "type": "number" },
                "y_min": { "type": "number" }, "y_max": { "type": "number" },
                "t_final": { "type": "number" },
                "nx": { "type": "integer" }, "ny": { "type": "integer" }, "nt": { "type": "integer" },
                "bc_left": { "type": "number" }, "bc_right": { "type": "number" },
                "bc_bottom": { "type": "number" }, "bc_top": { "type": "number" },
                "bc_expr": { "type": "string" }
            });
            let p2 = json!({
                "initial_expr": { "type": "string" },
                "initial_u": { "type": "string" }, "initial_v": { "type": "string" },
                "rhs_expr": { "type": "string" },
                "tolerance": { "type": "number" }, "max_iters": { "type": "integer" },
                "rhs": { "type": "array", "items": { "type": "string" } },
                "state_vars": { "type": "array", "items": { "type": "string" } },
                "fixed_point": { "type": "array", "items": { "type": "number" } },
                "initial_state": { "type": "array", "items": { "type": "number" } },
                "dt": { "type": "number" }, "t_total": { "type": "number" }, "transient": { "type": "number" },
                "expression": { "type": "string" },
                "variable": { "type": "string" },
                "x0": { "type": "number" },
                "steps": { "type": "integer" },
                "bifurcation": { "type": "object", "description": "{param, start, end, samples}" }
            });
            if let Value::Object(m) = p1 { props.extend(m); }
            if let Value::Object(m) = p2 { props.extend(m); }
            json!({
                "name": "pde_dynamical",
                "description": "Partial Differential Equations & Nonlinear Dynamical Systems / Chaos: (1) `heat_1d`: Crank-Nicolson 1D heat equation u_t = α u_xx via Thomas tridiagonal solver; (2) `wave_1d`: 1D wave equation u_tt = c² u_xx (leapfrog with CFL enforcement); (3) `poisson_2d`: 2D Poisson/Laplace equation u_xx + u_yy = f(x,y) via optimal-ω SOR; (4) `dynamical_system`: fixed-point symbolic Jacobian stability, 2D phase portrait classification & RK4 maximal Lyapunov exponent; (5) `discrete_map`: 1D map orbit, exact Lyapunov exponent (symbolic f'), period detection & bifurcation sweep.",
                "inputSchema": {
                    "type": "object",
                    "properties": Value::Object(props),
                    "required": ["operation"]
                }
            })
        },
        json!({
            "name": "financial_actuarial",
            "description": "Quantitative Finance, Derivatives Pricing, Portfolio Risk & Actuarial Science: (1) `time_value_money`: NPV, IRR, MIRR, profitability index, loan/annuity payments, EAR & amortization; (2) `bond_pricing`: bond price <-> YTM solver, Macaulay/Modified duration, convexity & DV01; (3) `option_pricing`: Black-Scholes-Merton prices, full Greeks, implied volatility & CRR binomial (European/American); (4) `portfolio_risk`: Markowitz GMV & tangency portfolios, Gaussian & historical VaR/CVaR, Sortino & max drawdown; (5) `actuarial_life`: mortality/Gompertz-Makeham life tables, e_x, A_x, a_due_x & net level annual premium.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": { "type": "string", "enum": ["time_value_money", "bond_pricing", "option_pricing", "portfolio_risk", "actuarial_life"] },
                        "cash_flows": { "type": "array", "items": { "type": "number" } },
                        "rate": { "type": "number" },
                        "finance_rate": { "type": "number" },
                        "reinvest_rate": { "type": "number" },
                        "principal": { "type": "number" },
                        "periods": { "type": "integer" },
                        "payments_per_year": { "type": "integer" },
                        "face": { "type": "number" },
                        "coupon_rate": { "type": "number" },
                        "maturity_years": { "type": "number" },
                        "freq": { "type": "integer" },
                        "ytm": { "type": "number" },
                        "price": { "type": "number" }
                    }),
                    json!({
                        "spot": { "type": "number" },
                        "strike": { "type": "number" },
                        "time": { "type": "number" },
                        "dividend": { "type": "number" },
                        "volatility": { "type": "number" },
                        "market_price": { "type": "number" },
                        "option_type": { "type": "string", "enum": ["call", "put", "both"] },
                        "style": { "type": "string", "enum": ["european", "american"] },
                        "steps": { "type": "integer" },
                        "expected_returns": { "type": "array", "items": { "type": "number" } },
                        "covariance": { "type": "array" },
                        "weights": { "type": "array", "items": { "type": "number" } },
                        "returns_series": { "type": "array", "items": { "type": "number" } },
                        "risk_free_rate": { "type": "number" },
                        "confidence": { "type": "number" },
                        "age": { "type": "integer" },
                        "max_age": { "type": "integer" },
                        "term": { "type": "integer" },
                        "interest_rate": { "type": "number" },
                        "mortality_rates": { "type": "array", "items": { "type": "number" } },
                        "a": { "type": "number" }, "b": { "type": "number" }, "c": { "type": "number" }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "crypto_lattice",
            "description": "Cryptography, Elliptic Curves & Lattice Mathematics: (1) `elliptic_curve_fp`: exact BigInt E(F_p): y^2 = x^3 + ax + b point check, add/double, scalar multiplication, group order (Hasse check) & ECDH key exchange; (2) `lattice_lll`: LLL lattice basis reduction (Gram-Schmidt + Lovász) & Babai Nearest Plane CVP; (3) `rsa_math`: RSA key parameters (n, φ, λ, d, CRT), Wiener attack check & encrypt/decrypt roundtrip; (4) `shamir_secret`: Shamir (t, n) secret sharing split & Lagrange reconstruction over F_p; (5) `quadratic_residues`: Legendre symbol, Tonelli-Shanks modular square root & primitive root.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": { "type": "string", "enum": ["elliptic_curve_fp", "lattice_lll", "rsa_math", "shamir_secret", "quadratic_residues"] },
                        "sub_op": { "type": "string" },
                        "p": { "type": ["integer", "string"] },
                        "q": { "type": ["integer", "string"] },
                        "a": { "type": ["integer", "string"] },
                        "b": { "type": ["integer", "string"] },
                        "P": { "description": "EC point [x, y] or \"O\"." },
                        "Q": { "description": "EC point [x, y] or \"O\"." },
                        "G": { "description": "EC generator point [x, y]." },
                        "k": { "type": ["integer", "string"] },
                        "priv_a": { "type": ["integer", "string"] },
                        "priv_b": { "type": ["integer", "string"] }
                    }),
                    json!({
                        "basis": { "type": "array" },
                        "delta": { "type": "number" },
                        "target": { "type": "array", "items": { "type": "number" } },
                        "e": { "type": ["integer", "string"] },
                        "message": { "type": ["integer", "string"] },
                        "secret": { "type": ["integer", "string"] },
                        "threshold": { "type": "integer" },
                        "shares": { "type": ["integer", "array"], "description": "Number of shares (integer for split) or array of [x, y] pairs (for reconstruct)." },
                        "coeffs": { "type": "array" },
                        "seed": { "type": "integer" },
                        "find_primitive_root": { "type": "boolean" }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "stochastic_processes",
            "description": "Stochastic Processes, Queueing Theory, CTMC, Gambler's Ruin & HMMs: (1) `sde_simulate`: Euler-Maruyama / Milstein Monte Carlo for GBM, OU, CIR & custom SDEs; (2) `queueing_theory`: exact M/M/1, M/M/c (Erlang-C), M/M/c/K, M/M/c/c (Erlang-B) & M/G/1 (Pollaczek-Khinchine); (3) `ctmc_analyze`: continuous-time Markov chain stationary πQ=0, transient exp(Qt) & absorption times; (4) `random_walk_gambler`: exact Gambler's Ruin probabilities/expected duration & Poisson process metrics; (5) `hmm_inference`: scaled Forward-Backward log-likelihood/posteriors & log-space Viterbi decoding.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": { "type": "string", "enum": ["sde_simulate", "queueing_theory", "ctmc_analyze", "random_walk_gambler", "hmm_inference"] },
                        "model": { "type": "string", "description": "SDE: gbm/ou/cir/custom. Queueing: mm1/mmc/mmck/mmcc/mg1." },
                        "sub_op": { "type": "string" },
                        "x0": { "type": "number" },
                        "t_final": { "type": "number" },
                        "steps": { "type": "integer" },
                        "paths": { "type": "integer" },
                        "seed": { "type": "integer" },
                        "scheme": { "type": "string", "enum": ["euler", "milstein"] },
                        "mu": { "type": "number" },
                        "sigma": { "type": "number" },
                        "theta": { "type": "number" },
                        "drift_expr": { "type": "string" },
                        "diffusion_expr": { "type": "string" }
                    }),
                    json!({
                        "lambda": { "type": "number" },
                        "servers": { "type": "integer" },
                        "capacity": { "type": "integer" },
                        "service_var": { "type": "number" },
                        "Q": { "type": "array" },
                        "t": { "type": "number" },
                        "time": { "type": "number" },
                        "rate": { "type": "number" },
                        "k": { "type": "integer" },
                        "initial_dist": { "type": "array", "items": { "type": "number" } },
                        "start_wealth": { "type": "integer" },
                        "target_wealth": { "type": "integer" },
                        "win_prob": { "type": "number" },
                        "transition": { "type": "array" },
                        "emission": { "type": "array" },
                        "initial": { "type": "array", "items": { "type": "number" } },
                        "observations": { "type": "array", "items": { "type": "integer" } }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "ml_math",
            "description": "Machine Learning & Multivariate Data Mathematics: (1) `pca_svd`: centered/standardized SVD PCA, explained variance ratios, loadings, scores & reconstruction MSE; (2) `kmeans_cluster`: deterministic K-Means++ initialization + Lloyd iterations + exact mean Silhouette score; (3) `gmm_em`: diagonal-covariance multivariate GMM EM with log-sum-exp, AIC/BIC; (4) `regularized_regression`: closed-form Ridge, coordinate-descent LASSO & L2 Logistic Regression (IRLS + ROC-AUC); (5) `kernel_metrics`: pairwise Euclidean/Manhattan/Cosine/RBF/Polynomial matrices & Classical MDS embedding.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": { "type": "string", "enum": ["pca_svd", "kmeans_cluster", "gmm_em", "regularized_regression", "kernel_metrics"] },
                    "data": { "type": "array", "description": "2D data matrix (n x d)." },
                    "standardize": { "type": "boolean" },
                    "n_components": { "type": "integer" },
                    "k": { "type": "integer" },
                    "seed": { "type": "integer" },
                    "max_iters": { "type": "integer" },
                    "reg_covar": { "type": "number" },
                    "model": { "type": "string", "enum": ["ridge", "lasso", "logistic"] },
                    "X": { "type": "array", "description": "Feature matrix (n x d)." },
                    "y": { "type": "array", "items": { "type": "number" } },
                    "lambda": { "type": "number" },
                    "fit_intercept": { "type": "boolean" },
                    "metric": { "type": "string", "enum": ["euclidean", "manhattan", "cosine", "rbf", "polynomial", "mds"] },
                    "gamma": { "type": "number" },
                    "degree": { "type": "integer" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "operations_research",
            "description": "Operations Research, Combinatorial Optimization & Supply Chain: (1) `assignment_hungarian`: exact O(n^3) Kuhn-Munkres Hungarian algorithm (min/max, rectangular OK); (2) `knapsack_dp`: exact 0/1 & unbounded integer DP with backtracking + fractional greedy knapsack; (3) `tsp_solve`: exact Held-Karp bitmask DP (n <= 16) and Nearest-Neighbor + 2-Opt (n <= 120); (4) `scheduling_cpm`: Critical Path Method (ES/EF/LS/LF/slack) + PERT variance & deadline probability; (5) `transportation_eoq`: transportation LP, Economic Order Quantity (EOQ) & Newsvendor model.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": { "type": "string", "enum": ["assignment_hungarian", "knapsack_dp", "tsp_solve", "scheduling_cpm", "transportation_eoq"] },
                        "sub_op": { "type": "string" },
                        "cost_matrix": { "type": "array" },
                        "matrix": { "type": "array" },
                        "maximize": { "type": "boolean" },
                        "kind": { "type": "string", "enum": ["01", "unbounded", "fractional"] },
                        "weights": { "type": "array", "items": { "type": "number" } },
                        "values": { "type": "array", "items": { "type": "number" } },
                        "capacity": { "type": "number" },
                        "distance_matrix": { "type": "array" },
                        "tasks": { "type": "array", "description": "Array of {id, duration, predecessors, optimistic?, most_likely?, pessimistic?}." },
                        "deadline": { "type": "number" }
                    }),
                    json!({
                        "costs": { "type": "array" },
                        "supply": { "type": "array", "items": { "type": "number" } },
                        "demand": { "type": "array", "items": { "type": "number" } },
                        "annual_demand": { "type": "number" },
                        "order_cost": { "type": "number" },
                        "holding_cost": { "type": "number" },
                        "lead_time_days": { "type": "number" },
                        "daily_std": { "type": "number" },
                        "service_level": { "type": "number" },
                        "demand_mean": { "type": "number" },
                        "demand_std": { "type": "number" },
                        "underage_cost": { "type": "number" },
                        "overage_cost": { "type": "number" }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "computational_geometry",
            "description": "Computational Geometry, CAD Curves & 3D Mesh Topology: (1) `delaunay_voronoi`: Bowyer-Watson Delaunay triangulation & dual Voronoi diagram edges; (2) `closest_farthest_pair`: closest pair, farthest pair (diameter), bounding box & exact 2D minimum enclosing circle; (3) `polygon_ops`: ear-clipping triangulation (concave OK), Sutherland-Hodgman polygon clipping & convex Minkowski sum; (4) `bezier_bspline`: De Casteljau Bézier curves (eval/derivative/arc length) & Cox-de Boor B-splines; (5) `mesh_topology`: 3D triangle mesh V/E/F, Euler characteristic χ, genus, closed manifold check, surface area & signed volume.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": { "type": "string", "enum": ["delaunay_voronoi", "closest_farthest_pair", "polygon_ops", "bezier_bspline", "mesh_topology"] },
                    "sub_op": { "type": "string" },
                    "points": { "type": "array" },
                    "polygon": { "type": "array" },
                    "subject": { "type": "array" },
                    "clip": { "type": "array" },
                    "polygon_a": { "type": "array" },
                    "polygon_b": { "type": "array" },
                    "control_points": { "type": "array" },
                    "degree": { "type": "integer" },
                    "knots": { "type": "array", "items": { "type": "number" } },
                    "t": { "type": "number" },
                    "n_samples": { "type": "integer" },
                    "vertices": { "type": "array" },
                    "faces": { "type": "array" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "physics_engineering",
            "description": "Applied Physics & Mechanical/Electrical/Aerospace Engineering: (1) `special_relativity`: Lorentz γ, rapidity, time dilation, length contraction, 4-vector boost, Doppler & relativistic energy/momentum; (2) `orbital_mechanics`: Kepler equation (elliptic/hyperbolic), Hohmann transfer Δv & state-vector -> orbital elements; (3) `em_optics`: Snell/Brewster/Fresnel reflection, ABCD ray optics, RLC resonance & transmission line VSWR; (4) `thermo_fluids`: Van der Waals cubic EOS, Planck/Wien/Stefan-Boltzmann blackbody, Colebrook-White pipe flow & compressible normal shock; (5) `structural_mechanics`: 2D/3D stress tensor principal stresses/von Mises/Tresca & Euler-Bernoulli beam bending.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": { "type": "string", "enum": ["special_relativity", "orbital_mechanics", "em_optics", "thermo_fluids", "structural_mechanics"] },
                        "sub_op": { "type": "string" },
                        "beta": { "type": "number" },
                        "beta_2": { "type": "number" },
                        "velocity_mps": { "type": "number" },
                        "proper_time": { "type": "number" },
                        "proper_length": { "type": "number" },
                        "rest_mass_kg": { "type": "number" },
                        "freq_source": { "type": "number" },
                        "four_vector": { "type": "array", "items": { "type": "number" } },
                        "mean_anomaly": { "type": "number" },
                        "eccentricity": { "type": "number" },
                        "r1": { "type": "number" },
                        "r2": { "type": "number" },
                        "mu": { "type": "number" },
                        "elements": { "type": "array" },
                        "ray": { "type": "array", "items": { "type": "number" } }
                    }),
                    json!({
                        "n1": { "type": "number" }, "n2": { "type": "number" },
                        "angle_deg": { "type": "number" },
                        "R": { "type": "number" }, "L": { "type": "number" }, "C": { "type": "number" },
                        "freq_hz": { "type": "number" },
                        "z0": { "type": "number" }, "zl_re": { "type": "number" }, "zl_im": { "type": "number" },
                        "electrical_length_rad": { "type": "number" },
                        "T": { "type": "number" }, "a": { "type": "number" }, "b": { "type": "number" },
                        "v": { "type": "number" }, "wavelength_m": { "type": "number" },
                        "velocity": { "type": "number" }, "diameter": { "type": "number" },
                        "length": { "type": "number" }, "density": { "type": "number" },
                        "viscosity": { "type": "number" }, "roughness": { "type": "number" },
                        "M": { "type": "number" }, "gamma": { "type": "number" },
                        "stress": { "type": "array" }, "support": { "type": "string", "enum": ["cantilever", "simply_supported"] },
                        "P": { "type": "number" }, "point_load": { "type": "number" },
                        "udl": { "type": "number" }, "E": { "type": "number" }, "I": { "type": "number" },
                        "load_pos": { "type": "number" }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "bio_chem_math",
            "description": "Biology, Chemistry & Bioinformatics Mathematics: (1) `stoichiometry_balance`: exact BigRational nullspace chemical equation balancing & IUPAC molar masses; (2) `chemical_kinetics_eq`: Arrhenius, Michaelis-Menten (+ Nelder-Mead fit), exact acid-base pH/Henderson-Hasselbalch buffer & Nernst equation; (3) `epidemiology_sir`: RK4 SIR/SEIR/SIS compartmental ODE simulator, R_0 & herd immunity threshold; (4) `population_genetics`: Hardy-Weinberg χ² test & Leslie age-structured population matrix; (5) `sequence_alignment`: Needleman-Wunsch global / Smith-Waterman local DP alignment, GC content & entropy.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": { "type": "string", "enum": ["stoichiometry_balance", "chemical_kinetics_eq", "epidemiology_sir", "population_genetics", "sequence_alignment"] },
                        "sub_op": { "type": "string" },
                        "equation": { "type": "string", "description": "e.g. \"KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2\"" },
                        "A": { "type": "number" }, "Ea": { "type": "number" },
                        "T": { "type": "number" }, "T1": { "type": "number" }, "T2": { "type": "number" },
                        "k1": { "type": "number" }, "k2": { "type": "number" },
                        "Vmax": { "type": "number" }, "Km": { "type": "number" },
                        "S": { "type": "number" }, "substrate": { "type": "array", "items": { "type": "number" } },
                        "v": { "type": "array", "items": { "type": "number" } },
                        "Ka": { "type": "number" }, "pka": { "type": "number" }, "conc": { "type": "number" },
                        "acid_conc": { "type": "number" }, "base_conc": { "type": "number" },
                        "E0": { "type": "number" }, "n_electrons": { "type": "number" }, "Q": { "type": "number" }
                    }),
                    json!({
                        "model": { "type": "string", "enum": ["sir", "seir", "sis"] },
                        "s0": { "type": "number" }, "i0": { "type": "number" }, "r0": { "type": "number" },
                        "beta": { "type": "number" }, "gamma": { "type": "number" }, "sigma": { "type": "number" },
                        "t_final": { "type": "number" }, "steps": { "type": "integer" },
                        "counts": { "type": "array", "items": { "type": "number" } },
                        "leslie": { "type": "array" }, "n0": { "type": "array", "items": { "type": "number" } },
                        "seq_a": { "type": "string" }, "seq_b": { "type": "string" },
                        "mode": { "type": "string", "enum": ["global", "local"] },
                        "match_score": { "type": "integer" }, "mismatch_penalty": { "type": "integer" }, "gap_penalty": { "type": "integer" }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "math_verify",
            "description": "Dedicated Mathematical Claim & Derivation Verification Engine (36th tool): (1) `verify_equivalence`: exact CAS/trig/log/power proof + deterministic domain counterexample falsification; (2) `verify_integral`: indefinite derivative verification & definite symbolic+Gauss-Kronrod quadrature cross-check; (3) `verify_ode`: symbolic substitution of y, y', y'' into ODE + initial conditions check; (4) `verify_eigen`: exact symbolic/rational check of A*v = λ*v (v ≠ 0); (5) `verify_calc_chain`: mixed equality/inequality chain auditor (`=`, `<=`, `<`, `>=`, `>`); (6) `smt_euf`: Congruence Closure prover for uninterpreted functions; (7) `lean_auto_prove`: bounded recursive Lean 4 automated theorem prover.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": {
                        "type": "string",
                        "enum": ["verify_equivalence", "verify_integral", "verify_ode", "verify_eigen", "verify_calc_chain", "smt_euf", "lean_auto_prove"]
                    },
                    "lhs": { "type": "string" },
                    "rhs": { "type": "string" },
                    "domain": { "type": "string", "enum": ["real", "positive", "integer"] },
                    "variables": { "type": "array", "items": { "type": "string" } },
                    "integrand": { "type": "string" },
                    "antiderivative": { "type": "string" },
                    "variable": { "type": "string" },
                    "lower": { "type": ["number", "string"] },
                    "upper": { "type": ["number", "string"] },
                    "claimed_value": { "type": ["number", "string"] },
                    "ode": { "type": "string" },
                    "solution": { "type": "string" },
                    "function": { "type": "string" },
                    "initial_conditions": { "type": "array", "description": "[{\"x\":0,\"y\":1,\"yp\":0}]" },
                    "matrix": { "type": "array" },
                    "eigenvalue": { "type": ["number", "string"] },
                    "eigenvector": { "type": "array" },
                    "steps": { "type": "array" },
                    "chain": { "type": "array" },
                    "assumptions": { "type": "array", "items": { "type": "string" } },
                    "theorem": { "type": "string" },
                    "formula": { "type": "string" },
                    "prove": { "type": "boolean" },
                    "goal": { "type": "string" },
                    "hypotheses": { "type": "array" },
                    "name": { "type": "string" },
                    "max_depth": { "type": "integer" }
                },
                "required": ["operation"]
            }
        }),
        json!({
            "name": "deep_learning_math",
            "description": "Deep Learning, Transformer & LLM Mathematics Engine (Tool 37): (1) `attention_transformer`: Scaled Dot-Product / Multi-Head Attention with causal mask, temperature, entropy, analytical backward (dQ, dK, dV) & exact RoPE embedding; (2) `activations_norms_losses`: relu/leaky_relu/gelu/silu/swiglu/sigmoid/tanh/softplus/softmax/log_softmax (+ derivatives/Jacobian), layernorm/rmsnorm/batchnorm (+ dx), cross_entropy/kl_loss/mse/huber/focal/infonce/dpo_loss; (3) `llm_scaling_memory`: Transformer/GQA/SwiGLU/MoE param count, FLOPs, GPU-hours, VRAM/ZeRO & KV-cache, Chinchilla scaling law & compute-optimal N*/D*, LoRA/QLoRA sizing; (4) `autograd_verify`: symbolic gradient/Hessian gradcheck, curvature, condition number & SGD/Momentum/Adam/AdamW/Lion trajectory; (5) `quantization_numerics`: int8_sym/int8_asym/int4_group/bf16/fp16/fp8_e4m3/fp8_e5m2 SQNR & error analysis.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": { "type": "string", "enum": ["attention_transformer", "activations_norms_losses", "llm_scaling_memory", "autograd_verify", "quantization_numerics"] },
                        "sub_op": { "type": "string" },
                        "q": { "type": "array" }, "k": { "type": "array" }, "v": { "type": "array" }, "d_out": { "type": "array" },
                        "causal_mask": { "type": "boolean" }, "temperature": { "type": "number" }, "num_heads": { "type": "integer" },
                        "x": { "type": "array" }, "values": { "type": "array" }, "gate": { "type": "array" },
                        "position": { "type": "number" }, "base": { "type": "number" }, "scale": { "type": "number" }
                    }),
                    json!({
                        "activation": { "type": "string" }, "norm": { "type": "string" }, "loss": { "type": "string" },
                        "alpha": { "type": "number" }, "eps": { "type": "number" }, "gamma": { "type": "array" }, "beta": { "description": "beta vector for norm or scalar for DPO/loss." }, "dy": { "type": "array" },
                        "logits": { "type": "array" }, "target": { "type": "integer" }, "targets": { "type": "array" },
                        "predictions": { "type": "array" }, "probs": { "type": "array" }, "p": { "type": "array" }, "q_dist": { "type": "array" },
                        "sim_matrix": { "type": "array" }, "delta": { "type": "number" },
                        "pi_chosen": { "type": "number" }, "pi_rejected": { "type": "number" }, "ref_chosen": { "type": "number" }, "ref_rejected": { "type": "number" }
                    }),
                    json!({
                        "vocab_size": { "type": "integer" }, "d_model": { "type": "integer" }, "d_out": { "type": "integer" },
                        "n_layers": { "type": "integer" }, "n_heads": { "type": "integer" }, "n_kv_heads": { "type": "integer" },
                        "d_ff": { "type": "integer" }, "swiglu": { "type": "boolean" }, "n_experts": { "type": "integer" }, "top_k": { "type": "integer" },
                        "tie_embeddings": { "type": "boolean" }, "precision_bytes": { "type": "number" }, "zero_stage": { "type": "integer" },
                        "batch_size": { "type": "number" }, "seq_len": { "type": "number" }, "activation_checkpointing": { "type": "boolean" },
                        "num_gpus": { "type": "number" }, "gpu_tflops": { "type": "number" }, "mfu": { "type": "number" }
                    }),
                    json!({
                        "params": { "type": "number" }, "tokens": { "type": "number" }, "flop_budget": { "type": "number" },
                        "rank": { "type": "integer" }, "target_modules_per_layer": { "type": "integer" }, "base_params": { "type": "number" },
                        "expression": { "type": "string" }, "variables": { "type": "array", "items": { "type": "string" } }, "point": { "type": "array", "items": { "type": "number" } },
                        "optimizer": { "type": "string", "enum": ["sgd", "momentum", "adam", "adamw", "lion"] },
                        "lr": { "type": "number" }, "steps": { "type": "integer" }, "weight_decay": { "type": "number" }, "warmup_steps": { "type": "integer" }, "cosine_decay": { "type": "boolean" },
                        "format": { "type": "string", "enum": ["int8_sym", "int8_asym", "int4_group", "bf16", "fp16", "fp8_e4m3", "fp8_e5m2"] }, "group_size": { "type": "integer" }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "rl_control_ai",
            "description": "Reinforcement Learning, RLHF & AI Evaluation Mathematics Engine (Tool 38): (1) `mdp_solve`: exact tabular Policy Iteration & Value Iteration; (2) `bandit_allocate`: UCB1, KL-UCB, Thompson Sampling & EXP3; (3) `policy_gradient_rlhf`: exact GAE(λ), PPO clipped surrogate & GRPO (group-normalized + Schulman unbiased KL); (4) `mcts_ucb`: UCT & AlphaZero PUCT scores + visit policy entropy; (5) `calibration_eval_ai`: exact unbiased Pass@k, ECE/MCE/Brier/NLL + Temperature Scaling T*, McNemar's exact binomial test + Wilson 95% CI, and Bradley-Terry / Chatbot Arena Elo MLE.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": { "type": "string", "enum": ["mdp_solve", "bandit_allocate", "policy_gradient_rlhf", "mcts_ucb", "calibration_eval_ai"] },
                        "sub_op": { "type": "string" },
                        "n_states": { "type": "integer" }, "n_actions": { "type": "integer" },
                        "transitions": { "type": "array" }, "rewards": { "type": "array" },
                        "gamma": { "type": "number" }, "method": { "type": "string", "enum": ["policy_iteration", "value_iteration"] },
                        "counts": { "type": "array", "items": { "type": "number" } }, "successes": { "type": "array", "items": { "type": "number" } },
                        "algorithm": { "type": "string", "enum": ["ucb1", "kl_ucb", "thompson", "exp3"] }, "c": { "type": "number" }, "c_puct": { "type": "number" }, "eta": { "type": "number" }
                    }),
                    json!({
                        "values": { "type": "array", "items": { "type": "number" } }, "dones": { "type": "array" }, "next_value": { "type": "number" }, "lambda": { "type": "number" },
                        "log_probs": { "type": "array", "items": { "type": "number" } }, "old_log_probs": { "type": "array", "items": { "type": "number" } }, "ref_log_probs": { "type": "array", "items": { "type": "number" } },
                        "advantages": { "type": "array", "items": { "type": "number" } }, "clip_eps": { "type": "number" }, "kl_beta": { "type": "number" },
                        "q_values": { "type": "array", "items": { "type": "number" } }, "visits": { "type": "array", "items": { "type": "number" } }, "priors": { "type": "array", "items": { "type": "number" } }, "parent_visits": { "type": "number" }, "temperature": { "type": "number" }
                    }),
                    json!({
                        "n": { "type": "integer" }, "k": { "type": "integer" }, "problems": { "type": "array" }, "k_values": { "type": "array", "items": { "type": "integer" } },
                        "logits": { "type": "array" }, "probs": { "type": "array", "items": { "type": "number" } }, "labels": { "type": "array", "items": { "type": "integer" } }, "n_bins": { "type": "integer" },
                        "a": { "type": "integer" }, "b": { "type": "integer" }, "d": { "type": "integer" },
                        "win_matrix": { "type": "array" }, "models": { "type": "array", "items": { "type": "string" } }, "base_elo": { "type": "number" }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "bayesian_causal_ai",
            "description": "Bayesian Inference, Gaussian Processes, Causal DAGs & Optimal Transport Engine (Tool 39): (1) `gaussian_process`: exact Cholesky GP regression (rbf/matern32/matern52/linear), log marginal likelihood & BO acquisitions (EI/PI/UCB); (2) `causal_dag`: topological sort/cycle check, Bayes-Ball d-separation, minimal Pearl Backdoor adjustment sets & Linear SEM exact total effects; (3) `conjugate_vi_mcmc`: beta_binomial/normal_normal/gamma_poisson/dirichlet_multinomial exact posteriors + deterministic Metropolis-Hastings MCMC with ESS; (4) `optimal_transport`: exact 1D Wasserstein W1/W2 & log-domain Sinkhorn-Knopp Entropic OT + Sinkhorn divergence.",
            "inputSchema": {
                "type": "object",
                "properties": merge_props(&[
                    json!({
                        "operation": { "type": "string", "enum": ["gaussian_process", "causal_dag", "conjugate_vi_mcmc", "optimal_transport"] },
                        "sub_op": { "type": "string" },
                        "x_train": { "type": "array" }, "y_train": { "type": "array", "items": { "type": "number" } }, "x_test": { "type": "array" },
                        "kernel": { "type": "string", "enum": ["rbf", "matern32", "matern52", "linear"] },
                        "length_scale": { "type": "number" }, "signal_var": { "type": "number" }, "noise_var": { "type": "number" }, "kappa": { "type": "number" },
                        "nodes": { "type": "array", "items": { "type": "string" } }, "edges": { "type": "array" },
                        "x": {}, "y": {}, "z": {}, "treatment": { "type": "string" }, "outcome": { "type": "string" }, "weight_matrix": { "type": "array" }
                    }),
                    json!({
                        "alpha": { "description": "Scalar prior alpha or array for Dirichlet." }, "beta": { "type": "number" }, "successes": { "type": "number" }, "trials": { "type": "number" },
                        "mu0": { "type": "number" }, "prior_var": { "type": "number" }, "likelihood_var": { "type": "number" }, "data": { "type": "array", "items": { "type": "number" } }, "counts": { "type": "array", "items": { "type": "number" } },
                        "log_density": { "type": "string" }, "variable": { "type": "string" }, "initial": { "type": "number" }, "step_size": { "type": "number" }, "n_samples": { "type": "integer" }, "burn_in": { "type": "integer" }, "seed": { "type": "integer" },
                        "u": { "type": "array", "items": { "type": "number" } }, "v": { "type": "array", "items": { "type": "number" } }, "u_weights": { "type": "array", "items": { "type": "number" } }, "v_weights": { "type": "array", "items": { "type": "number" } },
                        "a": { "type": "array", "items": { "type": "number" } }, "b": { "type": "array", "items": { "type": "number" } }, "cost_matrix": { "type": "array" }, "reg": { "type": "number" }, "max_iters": { "type": "integer" }, "tol": { "type": "number" }
                    })
                ]),
                "required": ["operation"]
            }
        }),
        json!({
            "name": "nn_verify",
            "description": "Neural Network Formal Verification, Robustness, Differential Privacy & Fairness Engine (Tool 40): (1) `ibp_crown_bounds`: sound IBP & tighter backward CROWN/LiRPA linear relaxation bounds, specification margin certification & deterministic PGD falsifier; (2) `lipschitz_spectral`: exact SVD spectral norms, global Lipschitz upper bound & certified L2 radius; (3) `exact_relu_smt`: complete exact ReLU MLP verification over rational boxes via IBP + branch-and-bound exact QF_LRA SMT (SAFE_PROVED / UNSAFE_COUNTEREXAMPLE / honest UNKNOWN); (4) `fairness_privacy_dp`: Balle-Wang Gaussian DP, Laplace DP, DP-SGD Rényi DP (RDP) accountant & group fairness audit.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": { "type": "string", "enum": ["ibp_crown_bounds", "lipschitz_spectral", "exact_relu_smt", "fairness_privacy_dp"] },
                    "sub_op": { "type": "string" },
                    "layers": { "type": "array", "description": "[{ weights: [[...]], biases: [...], activation?: 'relu'|'tanh'|'linear' }]" },
                    "lower": { "type": "array", "items": { "type": "number" } }, "upper": { "type": "array", "items": { "type": "number" } },
                    "center": { "type": "array", "items": { "type": "number" } }, "epsilon": { "type": "number" },
                    "true_label": { "type": "integer" }, "x0": { "type": "array", "items": { "type": "number" } }, "pgd_steps": { "type": "integer" },
                    "output_index": { "type": "integer" }, "min_value": { "type": "number" }, "max_value": { "type": "number" }, "max_branches": { "type": "integer" },
                    "delta": { "type": "number" }, "sensitivity": { "type": "number" }, "steps": { "type": "integer" }, "sampling_rate": { "type": "number" }, "noise_multiplier": { "type": "number" },
                    "groups": { "type": "array", "description": "[{ name, tp, fp, tn, fn }]" }
                },
                "required": ["operation"]
            }
        }),
        ]
    })
}
