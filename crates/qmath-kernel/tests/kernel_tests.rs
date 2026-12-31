//! Comprehensive integration tests verifying all 20 QuantumMath Rust Kernel tools & engines.

use qmath_kernel::QuantumMathKernel;
use serde_json::json;

#[test]
fn test_wolfram_language_and_pods() {
    let k = QuantumMathKernel::new();

    // Definite integral of Sin[x]^2 from 0 to Pi = pi/2
    let r = k.dispatch("wolfram_eval", &json!({ "expression": "Integrate[Sin[x]^2, {x, 0, Pi}]" }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.exact.as_ref().unwrap().as_str().unwrap(), "pi/2");

    // Gaussian improper integral: Integrate[Exp[-x^2], {x, -Infinity, Infinity}] = sqrt(pi)
    let r = k.dispatch("wolfram_eval", &json!({ "expression": "Integrate[Exp[-x^2], {x, -Infinity, Infinity}]" }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.exact.as_ref().unwrap().as_str().unwrap(), "sqrt(pi)");

    // Solve quadratic
    let r = k.dispatch("wolfram_eval", &json!({ "expression": "Solve[x^2 - 5*x + 6 == 0, x]" }));
    assert!(r.ok, "err: {:?}", r.error);
    let txt = serde_json::to_string(&r).unwrap();
    assert!(txt.contains("\"2\"") && txt.contains("\"3\""));

    // Limit Sin[x]/x as x -> 0 = 1
    let r = k.dispatch("wolfram_eval", &json!({ "expression": "Limit[Sin[x]/x, x -> 0]" }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.exact.as_ref().unwrap().as_str().unwrap(), "1");

    // Infinite Basel sum Sum[1/k^2, {k, 1, Infinity}] = pi^2/6
    let r = k.dispatch("wolfram_eval", &json!({ "expression": "Sum[1/k^2, {k, 1, Infinity}]" }));
    assert!(r.ok, "err: {:?}", r.error);
    assert!(r.exact.as_ref().unwrap().as_str().unwrap().contains("pi^2/6"));

    // LaTeX input directly into wolfram_eval
    let r = k.dispatch("wolfram_eval", &json!({ "expression": r"\frac{1}{3} + \frac{1}{6}" }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.exact.as_ref().unwrap().as_str().unwrap(), "1/2");

    // Arbitrary precision Pi to 60 digits via Wolfram N[Pi, 60]
    let r = k.dispatch("wolfram_eval", &json!({ "expression": "N[Pi, 60]" }));
    assert!(r.ok, "err: {:?}", r.error);
    let val = r.result.as_ref().unwrap()["value"].as_str().unwrap();
    assert!(val.starts_with("3.14159265358979323846264338327950288419716939937510"), "got: {val}");

    // Integer Auto-Pods
    let r = k.dispatch("wolfram_eval", &json!({ "expression": "2026", "include_pods": true }));
    assert!(r.ok);
    assert!(r.pods.iter().any(|p| p.title == "Number Theory Properties"));
}

#[test]
fn test_stateful_notebook_session() {
    let k = QuantumMathKernel::new();

    let r1 = k.dispatch("wolfram_eval", &json!({ "expression": "a = 7", "session": "nb1" }));
    assert!(r1.ok);
    let r2 = k.dispatch("wolfram_eval", &json!({ "expression": "f[x_] := x^2 + 2*x + 1", "session": "nb1" }));
    assert!(r2.ok);
    let r3 = k.dispatch("wolfram_eval", &json!({ "expression": "f[a]", "session": "nb1" }));
    assert!(r3.ok);
    assert_eq!(r3.exact.as_ref().unwrap().as_str().unwrap(), "64");

    // Reference previous output via %
    let r4 = k.dispatch("wolfram_eval", &json!({ "expression": "% + 36", "session": "nb1" }));
    assert!(r4.ok);
    assert_eq!(r4.exact.as_ref().unwrap().as_str().unwrap(), "100");

    let exp = k.dispatch("session_manage", &json!({ "operation": "export_notebook", "session": "nb1" }));
    assert!(exp.ok);
    assert!(exp.result.unwrap()["markdown"].as_str().unwrap().contains("Out[4]"));
}

#[test]
fn test_algebra_and_equations() {
    let k = QuantumMathKernel::new();

    // Factor cubic over Q
    let r = k.dispatch("algebra_transform", &json!({ "operation": "factor", "expression": "x^3 - 6*x^2 + 11*x - 6" }));
    assert!(r.ok, "err: {:?}", r.error);
    let s = r.exact.unwrap();
    let s_str = s.as_str().unwrap();
    assert!(s_str.contains("x - 1") && s_str.contains("x - 2") && s_str.contains("x - 3"), "got {s_str}");

    // Partial fractions: 1 / (x^2 - 1)
    let r = k.dispatch("algebra_transform", &json!({ "operation": "apart", "expression": "1/(x^2 - 1)", "variable": "x" }));
    assert!(r.ok, "err: {:?}", r.error);
    let verify = k.dispatch("logic_theorem_prover", &json!({
        "operation": "verify_identity",
        "lhs": "1/(x^2 - 1)",
        "rhs": r.exact.unwrap().as_str().unwrap()
    }));
    assert!(verify.ok && verify.result.unwrap()["equivalent"].as_bool().unwrap());

    // Exact linear system
    let sys = k.dispatch("equation_solve", &json!({
        "operation": "solve_system",
        "equations": ["2*x + 3*y = 7", "x - y = 1"],
        "variables": ["x", "y"]
    }));
    assert!(sys.ok, "err: {:?}", sys.error);
    let sol = &sys.result.unwrap()["solution"];
    assert_eq!(sol["x"]["is_exact"], true);
    assert_eq!(sol["x"]["exact"].as_str().unwrap(), "2");
    assert_eq!(sol["y"]["exact"].as_str().unwrap(), "1");

    // Inequality: x^2 - 4 < 0 -> (-2, 2)
    let ineq = k.dispatch("equation_solve", &json!({
        "operation": "inequality",
        "equation": "x^2 - 4 < 0",
        "variable": "x"
    }));
    assert!(ineq.ok);
    assert_eq!(ineq.result.unwrap()["solution_set"].as_str().unwrap(), "(-2, 2)");

    // Diophantine 6x + 9y = 15
    let dio = k.dispatch("equation_solve", &json!({ "operation": "diophantine", "a": 6, "b": 9, "c": 15 }));
    assert!(dio.ok && dio.result.unwrap()["solvable"].as_bool().unwrap());
}

#[test]
fn test_calculus_and_odes() {
    let k = QuantumMathKernel::new();

    // Symbolic derivative with steps
    let d = k.dispatch("calculus_diff", &json!({ "operation": "derivative", "expression": "x^3 * sin(x)", "variable": "x" }));
    assert!(d.ok);
    assert!(!d.steps.is_empty());

    // Vector curl of [-y, x, 0] = [0, 0, 2]
    let curl = k.dispatch("calculus_diff", &json!({
        "operation": "curl",
        "expressions": ["-y", "x", "0"],
        "variables": ["x", "y", "z"]
    }));
    assert!(curl.ok);
    assert_eq!(curl.result.unwrap().as_str().unwrap(), "[0, 0, 2]");

    // Numerical Gauss-Kronrod integration of exp(-x^2) on [0, 1] (~0.746824132812427)
    let ni = k.dispatch("calculus_integrate", &json!({
        "operation": "numeric",
        "expression": "exp(-x^2)",
        "variable": "x",
        "lower": 0,
        "upper": 1
    }));
    assert!(ni.ok);
    let v = ni.result.unwrap()["value"].as_f64().unwrap();
    assert!((v - 0.746824132812427).abs() < 1e-10, "got {v}");

    // Taylor series of exp(x) up to order 4
    let ts = k.dispatch("calculus_limits_series", &json!({
        "operation": "taylor_series",
        "expression": "exp(x)",
        "variable": "x",
        "point": 0,
        "order": 4
    }));
    assert!(ts.ok);
    assert!(ts.exact.unwrap().as_str().unwrap().contains("x^4/24"));

    // Symbolic 2nd-order harmonic oscillator ODE: y'' + y = 0, y(0)=1, y'(0)=0 -> cos(x)
    let ode = k.dispatch("diff_equations", &json!({
        "operation": "ode_second_order_const",
        "a": 1, "b": 0, "c": 1, "x0": 0, "y0": 1, "dy0": 0
    }));
    assert!(ode.ok, "err: {:?}", ode.error);
    assert_eq!(ode.result.unwrap().as_str().unwrap(), "cos(x)");

    // Adaptive RK45 numerical ODE: dy/dt = y, y(0) = 1 -> y(1) = e
    let rk = k.dispatch("diff_equations", &json!({
        "operation": "ode_numeric",
        "rhs": ["y"],
        "state_vars": ["y"],
        "t0": 0.0,
        "tf": 1.0,
        "y0": [1.0]
    }));
    assert!(rk.ok, "err: {:?}", rk.error);
    let y1 = rk.result.unwrap()["final_state"]["y"].as_f64().unwrap();
    assert!((y1 - std::f64::consts::E).abs() < 1e-6, "got {y1}");

    // Symbolic Laplace transform of sin(3*t) -> 3/(s^2 + 9)
    let lap = k.dispatch("diff_equations", &json!({
        "operation": "laplace_transform",
        "expression": "sin(3*t)",
        "t_var": "t",
        "s_var": "s"
    }));
    assert!(lap.ok, "err: {:?}", lap.error);
    assert!(lap.result.unwrap()["transform"].as_str().unwrap().contains("3/(s^2 + 9)"));
}

#[test]
fn test_linalg_precision_number_theory_graphs() {
    let k = QuantumMathKernel::new();

    // Exact inverse of [[1, 2], [3, 4]] -> [[-2, 1], [3/2, -1/2]]
    let inv = k.dispatch("linear_algebra", &json!({ "operation": "inverse", "matrix": [[1, 2], [3, 4]] }));
    assert!(inv.ok);
    assert_eq!(inv.result.unwrap()["exact"][1][0], "3/2");

    // Exact Faddeev-LeVerrier characteristic polynomial of [[2, 1], [1, 2]] -> lambda^2 - 4*lambda + 3
    let cp = k.dispatch("linear_algebra", &json!({ "operation": "charpoly", "matrix": [[2, 1], [1, 2]] }));
    assert!(cp.ok);
    assert!(cp.result.unwrap()["polynomial"].as_str().unwrap().contains("lambda^2 - 4*lambda + 3"));

    // Identify constant 1.618033988749895 -> GoldenRatio or (1 + sqrt(5))/2
    let id = k.dispatch("precision_special", &json!({ "operation": "identify", "value": std::f64::consts::GOLDEN_RATIO }));
    assert!(id.ok);
    let best = id.result.unwrap()["best_match"].as_str().unwrap().to_string();
    assert!(best == "GoldenRatio" || best == "(1 + sqrt(5))/2", "got {best}");

    // Special function zeta(2) = pi^2/6
    let z2 = k.dispatch("precision_special", &json!({ "operation": "special_func", "name": "zeta", "args": [2.0] }));
    assert!(z2.ok);
    let zv = z2.result.unwrap()["value"].as_f64().unwrap();
    assert!((zv - std::f64::consts::PI.powi(2) / 6.0).abs() < 1e-12, "got {zv}");

    // Number theory: CRT x ≡ 2 (mod 3), x ≡ 3 (mod 5), x ≡ 2 (mod 7) -> 23 (mod 105)
    let crt = k.dispatch("number_theory", &json!({
        "operation": "crt",
        "remainders": [2, 3, 2],
        "moduli": [3, 5, 7]
    }));
    assert!(crt.ok);
    assert_eq!(crt.result.unwrap()["solution"].as_str().unwrap(), "23");

    // Pollard's rho factorization of 1000000007 * 1000000009
    let fac = k.dispatch("number_theory", &json!({ "operation": "factor_int", "n": "1000000016000000063" }));
    assert!(fac.ok);
    assert_eq!(fac.result.unwrap()["pretty"].as_str().unwrap(), "1000000007 * 1000000009");

    // Graph Max-Flow
    let mf = k.dispatch("discrete_graph", &json!({
        "operation": "max_flow",
        "directed": true,
        "edges": [["S","A",10], ["S","B",5], ["A","B",15], ["A","T",5], ["B","T",10]],
        "source": "S",
        "target": "T"
    }));
    assert!(mf.ok);
    assert_eq!(mf.result.unwrap()["max_flow"].as_f64().unwrap(), 15.0);
}

#[test]
fn test_stats_optimization_logic_quantum() {
    let k = QuantumMathKernel::new();

    // Normal distribution CDF(1.959964) ≈ 0.975
    let dist = k.dispatch("probability_stats", &json!({
        "operation": "distribution",
        "distribution": "normal",
        "dist_params": { "mean": 0.0, "std": 1.0 },
        "x": 1.959963984540054
    }));
    assert!(dist.ok);
    assert!((dist.result.unwrap()["cdf"].as_f64().unwrap() - 0.975).abs() < 1e-6);

    // LP: maximize 3x + 2y s.t. x + y <= 4, x <= 2, y <= 3 -> x=2, y=2, val=10
    let lp = k.dispatch("optimization_numeric", &json!({
        "operation": "linear_program",
        "c": [3.0, 2.0],
        "a_ub": [[1.0, 1.0], [1.0, 0.0], [0.0, 1.0]],
        "b_ub": [4.0, 2.0, 3.0],
        "maximize": true
    }));
    assert!(lp.ok, "err: {:?}", lp.error);
    assert!((lp.result.unwrap()["optimal_value"].as_f64().unwrap() - 10.0).abs() < 1e-7);

    // DPLL Propositional Logic Entailment: Modus Ponens (A -> B, A |= B)
    let ent = k.dispatch("logic_theorem_prover", &json!({
        "operation": "prove_entailment",
        "premises": ["A -> B", "A"],
        "conclusion": "B"
    }));
    assert!(ent.ok && ent.result.unwrap()["valid_entailment"].as_bool().unwrap());

    // Step-by-step algebra verification catches an intentional sign error!
    let vs = k.dispatch("logic_theorem_prover", &json!({
        "operation": "verify_steps",
        "steps": ["(x + 1)^2 - 1", "x^2 + 2*x + 1 - 1", "x^2 - 2*x"]
    }));
    assert!(vs.ok);
    let vr = vs.result.unwrap();
    assert!(!vr["all_steps_valid"].as_bool().unwrap());
    assert_eq!(vr["first_invalid_step"].as_u64().unwrap(), 2);

    // Quantum Bell state circuit H(0) + CNOT(0,1) -> |Phi+> with entanglement entropy = 1 ebit & concurrence = 1!
    let qc = k.dispatch("quantum_math", &json!({
        "operation": "apply_circuit",
        "num_qubits": 2,
        "gates": [
            { "gate": "H", "target": 0 },
            { "gate": "CNOT", "control": 0, "target": 1 }
        ]
    }));
    assert!(qc.ok, "err: {:?}", qc.error);
    assert_eq!(qc.result.unwrap()["measurement_probabilities"].as_array().unwrap().len(), 2);

    let entq = k.dispatch("quantum_math", &json!({ "operation": "entanglement", "state": "|Phi+>" }));
    assert!(entq.ok);
    let er = entq.result.unwrap();
    assert!((er["entanglement_entropy_ebits"].as_f64().unwrap() - 1.0).abs() < 1e-9);
    assert!((er["concurrence_2qubit"].as_f64().unwrap() - 1.0).abs() < 1e-9);

    // Clebsch-Gordan <1/2, 1/2; 1/2, -1/2 | 1, 0> = 1/sqrt(2)
    let cg = k.dispatch("quantum_math", &json!({
        "operation": "clebsch_gordan",
        "j1": 0.5, "m1": 0.5, "j2": 0.5, "m2": -0.5, "J": 1.0, "M": 0.0
    }));
    assert!(cg.ok);
    assert!((cg.result.unwrap()["value"].as_f64().unwrap() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-9);
}

#[test]
fn test_geometry_units_plotting_converter() {
    let k = QuantumMathKernel::new();

    // 3-4-5 right triangle -> area 6, C = 90 deg
    let tri = k.dispatch("geometry_coords", &json!({ "operation": "triangle_solve", "a": 3.0, "b": 4.0, "c": 5.0 }));
    assert!(tri.ok);
    assert!((tri.result.as_ref().unwrap()["area"].as_f64().unwrap() - 6.0).abs() < 1e-9);
    assert!((tri.result.unwrap()["angles_deg"]["C"].as_f64().unwrap() - 90.0).abs() < 1e-9);

    // Units: 100 km/h -> m/s
    let u = k.dispatch("units_constants", &json!({ "operation": "convert", "value": 100.0, "from_unit": "km/h", "to_unit": "m/s" }));
    assert!(u.ok);
    assert!((u.result.unwrap()["converted_value"].as_f64().unwrap() - (100.0 / 3.6)).abs() < 1e-9);

    // Units: 100 degC -> 212 degF
    let tc = k.dispatch("units_constants", &json!({ "operation": "convert", "value": 100.0, "from_unit": "degC", "to_unit": "degF" }));
    assert!(tc.ok);
    assert!((tc.result.unwrap()["converted_value"].as_f64().unwrap() - 212.0).abs() < 1e-9);

    // Pure-Rust PNG + SVG Plotter: 2D & Complex Domain Coloring & Bloch Sphere
    let p1 = k.dispatch("math_plot", &json!({ "operation": "plot_2d", "expressions": ["sin(x)", "cos(x)"], "x_min": -std::f64::consts::TAU, "x_max": std::f64::consts::TAU }));
    assert!(p1.ok, "err: {:?}", p1.error);
    assert!(p1.image_png_base64.as_ref().unwrap().len() > 500);

    let p2 = k.dispatch("math_plot", &json!({ "operation": "complex_domain", "expression": "(z^2 - 1)/(z + 1)", "width": 320, "height": 240 }));
    assert!(p2.ok);
    assert!(p2.image_png_base64.is_some());

    let p3 = k.dispatch("math_plot", &json!({ "operation": "bloch_sphere", "x": 1.0, "y": 0.0, "z": 0.0, "width": 360, "height": 360 }));
    assert!(p3.ok);
    assert!(p3.image_png_base64.is_some());

    // Formula codegen
    let cv = k.dispatch("formula_convert", &json!({ "operation": "expr_to_code", "expression": "sin(x)^2 + exp(-x)", "language": "rust" }));
    assert!(cv.ok);
    assert!(cv.result.unwrap()["code"].as_str().unwrap().contains(".sin()"));
}

#[test]
fn test_safety_guards_caching_quantum_trace_and_zeta() {
    use num_complex::Complex64;
    use qmath_kernel::cas::expr::riemann_zeta_f64;
    use qmath_kernel::cas::parser::parse_expr;
    use qmath_kernel::engines::precision::compute_pi;
    use qmath_kernel::engines::quantum::partial_trace_state;
    use qmath_kernel::wolfram::parser::parse_wolfram;

    // 1. Deep unary recursion guard (standard & Wolfram parsers)
    let deep_unary = format!("{}1", "-".repeat(300));
    assert!(parse_expr(&deep_unary).is_err());
    assert!(parse_wolfram(&deep_unary).is_err());

    // 2. Session self-referential / exponential expansion guard
    let k = QuantumMathKernel::new();
    let r_def = k.dispatch("wolfram_eval", &json!({ "expression": "g[x_] := g[x] + g[x]", "session": "blowup" }));
    assert!(r_def.ok);
    let r_eval = k.dispatch("wolfram_eval", &json!({ "expression": "g[1]", "session": "blowup" }));
    assert!(r_eval.ok);

    // 3. monte_carlo malformed short bound returns structured error instead of panicking
    let mc_err = k.dispatch("calculus_integrate", &json!({
        "operation": "monte_carlo",
        "expression": "x^2",
        "bounds": [["x", 0.0]]
    }));
    assert!(!mc_err.ok);

    // 4. partial_trace_state bounds/duplicate validation & exact Bell state reduced density matrix
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let bell = vec![
        Complex64::new(s, 0.0),
        Complex64::new(0.0, 0.0),
        Complex64::new(0.0, 0.0),
        Complex64::new(s, 0.0),
    ];
    assert!(partial_trace_state(&bell, 2, &[2]).is_err());
    assert!(partial_trace_state(&bell, 2, &[0, 0]).is_err());
    let rho_a = partial_trace_state(&bell, 2, &[0]).unwrap();
    assert!((rho_a[(0, 0)].re - 0.5).abs() < 1e-12);
    assert!((rho_a[(1, 1)].re - 0.5).abs() < 1e-12);
    assert!(rho_a[(0, 1)].norm() < 1e-12);
    assert!(rho_a[(1, 0)].norm() < 1e-12);

    // 5. compute_pi caching consistency across 100 -> 30 -> 150 digits
    for (d, expected_prefix) in [
        (100, "3.14159265358979323846264338327950288"),
        (30, "3.14159265358979323846264338328"), // half-even rounded from ...2795...
        (150, "3.14159265358979323846264338327950288"),
    ] {
        let p = compute_pi(d).unwrap().to_string();
        assert!(p.starts_with(expected_prefix), "pi({d}) = {p}");
    }

    // 6. riemann_zeta_f64 accuracy (using cached Borwein table)
    let z2_expected = std::f64::consts::PI.powi(2) / 6.0;
    let z4_expected = std::f64::consts::PI.powi(4) / 90.0;
    assert!((riemann_zeta_f64(2.0) - z2_expected).abs() < 1e-12);
    assert!((riemann_zeta_f64(4.0) - z4_expected).abs() < 1e-12);
}

#[test]
fn test_scientific_bigint_exact_cubic_honest_approx_and_exact_eigen() {
    use num_complex::Complex64;
    use qmath_kernel::cas::parser::parse_expr;
    use std::collections::HashMap;

    let k = QuantumMathKernel::new();

    // 1. factor_int accepts exact integer scientific-notation strings, rejects non-integers & huge JSON floats
    let f_sci = k.dispatch("number_theory", &json!({ "operation": "factor_int", "n": "1.23e28" }));
    assert!(f_sci.ok, "1.23e28 err: {:?}", f_sci.error);
    let f_sci_r = f_sci.result.unwrap();
    assert_eq!(f_sci_r["n"].as_str().unwrap(), "12300000000000000000000000000");

    let f_1e6 = k.dispatch("number_theory", &json!({ "operation": "factor_int", "n": "1e6" }));
    assert!(f_1e6.ok, "1e6 err: {:?}", f_1e6.error);
    assert_eq!(f_1e6.result.unwrap()["pretty"], "2^6 * 5^6");

    let f_neg = k.dispatch("number_theory", &json!({ "operation": "factor_int", "n": "-2.5e2" }));
    assert!(f_neg.ok, "-2.5e2 err: {:?}", f_neg.error);

    let f_nonint = k.dispatch("number_theory", &json!({ "operation": "factor_int", "n": "1.23e1" }));
    assert!(!f_nonint.ok);

    let f_json_float = k.dispatch("number_theory", &json!({ "operation": "factor_int", "n": 1.23e28 }));
    assert!(!f_json_float.ok);

    // 2. Exact cubic: x^3 - 2 = 0 (pure cube)
    let c1 = k.dispatch("equation_solve", &json!({ "operation": "solve", "equation": "x^3 - 2 = 0", "variable": "x" }));
    assert!(c1.ok, "c1 err: {:?}", c1.error);
    let c1r = c1.result.unwrap();
    assert_eq!(c1r["all_exact"], true);
    let c1_sols = c1r["solutions"].as_array().unwrap();
    assert_eq!(c1_sols.len(), 3);
    assert!(c1_sols.iter().all(|s| s["is_exact"] == true && s["exact"].is_string()));
    let mut found_cbrt2 = false;
    for s in c1_sols {
        let e = parse_expr(s["exact"].as_str().unwrap()).unwrap();
        let z = e.eval_complex(&HashMap::new()).unwrap();
        let res = z * z * z - Complex64::new(2.0, 0.0);
        assert!(res.norm() < 1e-10, "root {} failed x^3-2=0: {res}", s["exact"]);
        if (z.re - 2.0_f64.cbrt()).abs() < 1e-10 && z.im.abs() < 1e-10 {
            found_cbrt2 = true;
        }
    }
    assert!(found_cbrt2);

    // 3. Exact Cardano cubic: x^3 + x - 1 = 0
    let c2 = k.dispatch("equation_solve", &json!({ "operation": "solve", "equation": "x^3 + x - 1 = 0", "variable": "x" }));
    assert!(c2.ok, "c2 err: {:?}", c2.error);
    let c2r = c2.result.unwrap();
    assert_eq!(c2r["all_exact"], true);
    for s in c2r["solutions"].as_array().unwrap() {
        assert_eq!(s["is_exact"], true);
        let e = parse_expr(s["exact"].as_str().unwrap()).unwrap();
        let z = e.eval_complex(&HashMap::new()).unwrap();
        let res = z * z * z + z - Complex64::new(1.0, 0.0);
        assert!(res.norm() < 1e-10, "root {} failed x^3+x-1=0: {res}", s["exact"]);
    }

    // 4. Exact Viète casus irreducibilis cubic: x^3 - 3*x + 1 = 0 (3 real roots)
    let c3 = k.dispatch("equation_solve", &json!({ "operation": "solve", "equation": "x^3 - 3*x + 1 = 0", "variable": "x" }));
    assert!(c3.ok, "c3 err: {:?}", c3.error);
    let c3r = c3.result.unwrap();
    assert_eq!(c3r["all_exact"], true);
    let c3_sols = c3r["solutions"].as_array().unwrap();
    assert_eq!(c3_sols.len(), 3);
    for s in c3_sols {
        assert_eq!(s["is_exact"], true);
        let e = parse_expr(s["exact"].as_str().unwrap()).unwrap();
        let z = e.eval_complex(&HashMap::new()).unwrap();
        assert!(z.im.abs() < 1e-10, "expected real root, got {z}");
        let res = z.re.powi(3) - 3.0 * z.re + 1.0;
        assert!(res.abs() < 1e-10, "root {} failed x^3-3x+1=0: {res}", s["exact"]);
    }

    // 5. Irreducible quintic: x^5 - x - 1 = 0 -> honest numerical marking (exact = null, is_exact = false)
    let q5 = k.dispatch("equation_solve", &json!({ "operation": "solve", "equation": "x^5 - x - 1 = 0", "variable": "x" }));
    assert!(q5.ok, "q5 err: {:?}", q5.error);
    assert!(!q5.warnings.is_empty());
    let q5r = q5.result.unwrap();
    assert_eq!(q5r["all_exact"], false);
    for s in q5r["solutions"].as_array().unwrap() {
        assert_eq!(s["is_exact"], false);
        assert!(s["exact"].is_null());
        assert!(s["approx"].is_string());
    }

    // 6. Exact algebraic eigen on [[2,1,2],[1,2,2],[2,2,1]] -> exact eigenvalues -1, 1, 5 (NOT 4.999999999999999)
    let e1 = k.dispatch("linear_algebra", &json!({
        "operation": "eigen",
        "matrix": [[2, 1, 2], [1, 2, 2], [2, 2, 1]],
    }));
    assert!(e1.ok, "e1 err: {:?}", e1.error);
    let e1r = e1.result.unwrap();
    assert_eq!(e1r["is_exact"], true);
    assert_eq!(e1r["method"], "exact_algebraic");
    let evs = e1r["eigenvalues"].as_array().unwrap();
    assert!(evs.iter().any(|v| v == "5"), "expected exact '5', got {evs:?}");
    assert!(evs.iter().any(|v| v == "1"), "expected exact '1', got {evs:?}");
    assert!(evs.iter().any(|v| v == "-1"), "expected exact '-1', got {evs:?}");
    assert!(e1r["eigenvalues_exact"].is_array());
    assert_eq!(e1r["eigenvectors_exact"].as_array().unwrap().len(), 3);
    assert!(e1r["eigenvalues_approx"].is_array());

    // 7. Exact quadratic irrational eigenvalues on [[1,1],[1,2]] -> (3 ± sqrt(5))/2
    let e2 = k.dispatch("linear_algebra", &json!({
        "operation": "eigen",
        "matrix": [[1, 1], [1, 2]],
    }));
    assert!(e2.ok, "e2 err: {:?}", e2.error);
    let e2r = e2.result.unwrap();
    assert_eq!(e2r["is_exact"], true);
    let ev2_s = serde_json::to_string(&e2r["eigenvalues"]).unwrap();
    assert!(ev2_s.contains("sqrt(5)"), "expected radical eigenvalues, got {ev2_s}");
}

#[test]
fn test_exact_quadratic_and_honest_uncomputed_eigenvectors() {
    let k = QuantumMathKernel::new();

    // 1. User repro: [[1, 2], [3, 4]] -> exact radical eigenvalues & eigenvectors in Q(sqrt(33))
    let r1 = k.dispatch("linear_algebra", &json!({
        "operation": "eigen",
        "matrix": [[1, 2], [3, 4]],
    }));
    assert!(r1.ok, "r1 err: {:?}", r1.error);
    let v1 = r1.result.unwrap();
    assert_eq!(v1["is_exact"], true, "v1: {v1}");
    assert_eq!(v1["eigenvalues_are_exact"], true, "v1: {v1}");
    assert_eq!(v1["eigenvectors_are_exact"], true, "v1: {v1}");
    assert_eq!(v1["method"], "exact_algebraic", "v1: {v1}");
    let evecs1 = v1["eigenvectors_exact"].as_array().expect("eigenvectors_exact array");
    assert_eq!(evecs1.len(), 2, "v1: {v1}");
    for entry in evecs1 {
        let lam = entry["eigenvalue"].as_str().unwrap();
        let basis = entry["basis"].as_array().unwrap();
        assert!(!basis.is_empty(), "empty basis for {lam}");
        assert!(lam.contains("sqrt(33)"), "expected sqrt(33) in {lam}");
        let chk = k.dispatch("math_verify", &json!({
            "operation": "verify_eigen",
            "matrix": [[1, 2], [3, 4]],
            "eigenvalue": lam,
            "eigenvector": basis[0],
        }));
        assert!(chk.ok, "verify_eigen err: {:?}", chk.error);
        let cv = chk.result.unwrap();
        assert_eq!(cv["status"], "PROVED", "failed verifying ({lam}, {:?}): {cv}", basis[0]);
        assert_eq!(cv["valid"], true);
    }

    // 2. [[1, 1], [1, 2]] -> exact radical eigenvectors verified via math_verify
    let r2 = k.dispatch("linear_algebra", &json!({
        "operation": "eigen",
        "matrix": [[1, 1], [1, 2]],
    }));
    let v2 = r2.result.unwrap();
    assert_eq!(v2["is_exact"], true, "v2: {v2}");
    let evecs2 = v2["eigenvectors_exact"].as_array().expect("eigenvectors_exact array");
    assert_eq!(evecs2.len(), 2, "v2: {v2}");
    for entry in evecs2 {
        let chk = k.dispatch("math_verify", &json!({
            "operation": "verify_eigen",
            "matrix": [[1, 1], [1, 2]],
            "eigenvalue": entry["eigenvalue"],
            "eigenvector": entry["basis"][0],
        }));
        assert_eq!(chk.result.unwrap()["status"], "PROVED", "v2 entry: {entry}");
    }

    // 3. Complex conjugate eigenvalues [[0, -1], [1, 0]] -> ±I with exact eigenvectors
    let r3 = k.dispatch("linear_algebra", &json!({
        "operation": "eigen",
        "matrix": [[0, -1], [1, 0]],
    }));
    let v3 = r3.result.unwrap();
    assert_eq!(v3["is_exact"], true, "v3: {v3}");
    let evecs3 = v3["eigenvectors_exact"].as_array().expect("eigenvectors_exact array");
    assert_eq!(evecs3.len(), 2, "v3: {v3}");
    let e3_str = serde_json::to_string(&evecs3).unwrap();
    assert!(e3_str.contains('I'), "expected complex unit I in {e3_str}");
    for entry in evecs3 {
        let chk = k.dispatch("math_verify", &json!({
            "operation": "verify_eigen",
            "matrix": [[0, -1], [1, 0]],
            "eigenvalue": entry["eigenvalue"],
            "eigenvector": entry["basis"][0],
        }));
        let cv = chk.result.unwrap();
        assert_eq!(cv["status"], "PROVED", "failed verifying complex eigenpair {entry}: {cv}");
    }

    // 4. Defective Jordan block [[2, 1], [0, 2]] -> algebraic mult 2, geometric mult 1
    let r4 = k.dispatch("linear_algebra", &json!({
        "operation": "eigen",
        "matrix": [[2, 1], [0, 2]],
    }));
    let v4 = r4.result.unwrap();
    assert_eq!(v4["is_exact"], true, "v4: {v4}");
    assert_eq!(v4["eigenvectors_are_exact"], true, "v4: {v4}");
    let evecs4 = v4["eigenvectors_exact"].as_array().unwrap();
    assert_eq!(evecs4.len(), 1, "v4: {v4}");
    assert_eq!(evecs4[0]["basis"].as_array().unwrap().len(), 1);
    assert_eq!(evecs4[0]["geometric_multiplicity"], 1);
    assert_eq!(evecs4[0]["algebraic_multiplicity"], 2);

    // 5. Irreducible cubic [[0, 0, 1], [1, 0, 0], [0, 1, 1]] -> exact Cardano eigenvalues, honest null eigenvectors (NEVER []!)
    let r5 = k.dispatch("linear_algebra", &json!({
        "operation": "eigen",
        "matrix": [[0, 0, 1], [1, 0, 0], [0, 1, 1]],
    }));
    let v5 = r5.result.unwrap();
    assert_eq!(v5["is_exact"], false, "v5: {v5}");
    assert_eq!(v5["eigenvalues_are_exact"], true, "v5: {v5}");
    assert_eq!(v5["eigenvectors_are_exact"], false, "v5: {v5}");
    assert_eq!(v5["method"], "exact_eigenvalues_numeric_eigenvectors", "v5: {v5}");
    assert!(v5["eigenvectors_exact"].is_null(), "expected null, got {}", v5["eigenvectors_exact"]);
    assert!(v5["eigenvectors_exact_note"].is_string(), "v5: {v5}");

    // 6. Mixed 4x4 (rational eigenvalue 2 + irreducible cubic) -> partial exact eigenvectors
    let r6 = k.dispatch("linear_algebra", &json!({
        "operation": "eigen",
        "matrix": [
            [2, 0, 0, 0],
            [0, 0, 0, 1],
            [0, 1, 0, 0],
            [0, 0, 1, 1]
        ],
    }));
    let v6 = r6.result.unwrap();
    assert_eq!(v6["is_exact"], false, "v6: {v6}");
    assert_eq!(v6["eigenvectors_are_exact"], false, "v6: {v6}");
    assert_eq!(v6["eigenvectors_exact_partial"], true, "v6: {v6}");
    assert_eq!(v6["eigenvectors_exact"].as_array().unwrap().len(), 1, "v6: {v6}");
    assert!(!v6["eigenvectors_exact_missing"].as_array().unwrap().is_empty(), "v6: {v6}");
}
