//! Integration tests for the 5-pillar CAS / Wolfram / Symbolic Matrix / smt_bv / Lean 4 upgrade.

use qmath_kernel::QuantumMathKernel;
use serde_json::{Value, json};

fn call(k: &QuantumMathKernel, tool: &str, args: Value) -> Value {
    let r = k.dispatch(tool, &args);
    assert!(r.ok, "Tool '{tool}' failed for {args}: {:?}", r.error);
    r.result.expect("missing result")
}

#[test]
fn test_cas_deep_simplification_and_radicals() {
    let k = QuantumMathKernel::new();

    // Radical simplification & surd denominator rationalization
    let r1 = k.dispatch("algebra_transform", &json!({ "operation": "simplify", "expression": "sqrt(72)" }));
    assert!(r1.ok);
    assert_eq!(r1.exact.as_ref().and_then(Value::as_str), Some("6*sqrt(2)"));

    let r2 = k.dispatch("algebra_transform", &json!({ "operation": "simplify", "expression": "1/(1 + sqrt(2))" }));
    assert!(r2.ok);
    let r2s = r2.exact.as_ref().and_then(Value::as_str).unwrap();
    assert!(r2s.contains("sqrt(2)") && !r2s.contains('/'), "expected rationalized denom, got {r2s}");

    // TrigSimplify: 1 - sin(x)^2 -> cos(x)^2, 2*sin(x)*cos(x) -> sin(2*x), sec(x)^2 - tan(x)^2 -> 1
    let t1 = k.dispatch("algebra_transform", &json!({ "operation": "trig_simplify", "expression": "1 - sin(x)^2" }));
    assert!(t1.ok, "{:?}", t1.error);
    assert_eq!(t1.exact.as_ref().and_then(Value::as_str), Some("cos(x)^2"));

    let t2 = k.dispatch("algebra_transform", &json!({ "operation": "trig_simplify", "expression": "2*sin(x)*cos(x)" }));
    assert!(t2.ok);
    assert_eq!(t2.exact.as_ref().and_then(Value::as_str), Some("sin(2*x)"));

    let t3 = k.dispatch("algebra_transform", &json!({ "operation": "full_simplify", "expression": "tan(x)*cos(x)" }));
    assert!(t3.ok);
    assert_eq!(t3.exact.as_ref().and_then(Value::as_str), Some("sin(x)"));

    // TrigReduce: sin(x)^2 -> (1 - cos(2*x))/2
    let tr = k.dispatch("algebra_transform", &json!({ "operation": "trig_reduce", "expression": "sin(x)^2" }));
    assert!(tr.ok);
    assert!(tr.exact.as_ref().and_then(Value::as_str).unwrap().contains("cos(2*x)"));

    // LogCombine & PowerExpand
    let lc = k.dispatch("algebra_transform", &json!({ "operation": "log_combine", "expression": "ln(x) + ln(y)" }));
    assert!(lc.ok);
    assert_eq!(lc.exact.as_ref().and_then(Value::as_str), Some("ln(x*y)"));

    let pe = k.dispatch("algebra_transform", &json!({ "operation": "power_expand", "expression": "ln(x^3)" }));
    assert!(pe.ok);
    assert_eq!(pe.exact.as_ref().and_then(Value::as_str), Some("3*ln(x)"));
}

#[test]
fn test_symbolic_matrix_engine() {
    let k = QuantumMathKernel::new();

    // 2x2 symbolic determinant: a*d - b*c
    let det = call(&k, "linear_algebra", json!({
        "operation": "det",
        "matrix": [["a", "b"], ["c", "d"]]
    }));
    assert_eq!(det["mode"], "symbolic");
    assert_eq!(det["is_exact"], true);
    let ds = det["exact"].as_str().unwrap();
    assert!(ds.contains("a*d") && ds.contains("b*c"), "got {ds}");

    // Symbolic trace & charpoly
    let tr = call(&k, "linear_algebra", json!({
        "operation": "trace",
        "matrix": [["a", "b"], ["c", "d"]]
    }));
    assert_eq!(tr["exact"], "a + d");

    let cp = call(&k, "linear_algebra", json!({
        "operation": "charpoly",
        "matrix": [["a", "0"], ["0", "b"]],
        "variable": "t"
    }));
    assert_eq!(cp["is_exact"], true);
    assert!(cp["polynomial"].as_str().unwrap().contains("t^2"));

    // Symbolic 2x2 inverse
    let inv = call(&k, "linear_algebra", json!({
        "operation": "inverse",
        "matrix": [["a", "0"], ["0", "b"]]
    }));
    assert_eq!(inv["mode"], "symbolic");
    assert_eq!(inv["exact"], json!([["a^-1", "0"], ["0", "b^-1"]]));

    // Symbolic eigenvalues of diagonal [[a,0],[0,b]] -> [a, b]
    let eig = call(&k, "linear_algebra", json!({
        "operation": "eigen",
        "matrix": [["a", "0"], ["0", "b"]]
    }));
    assert_eq!(eig["mode"], "symbolic_2x2");
    assert_eq!(eig["is_exact"], true);
}

#[test]
fn test_wolfram_expanded_syntax_builtins_and_odes() {
    let k = QuantumMathKernel::new();

    // Compound `;` statements
    let cmp = call(&k, "wolfram_eval", json!({
        "expression": "p = 5; q = p^2; q + 1",
        "session": "upgrade_wolfram"
    }));
    assert_eq!(cmp, json!("26"));

    // Postfix `//`, prefix `@`, map `/@`
    let pf = call(&k, "wolfram_eval", json!({ "expression": "x^2 - 9 // Factor" }));
    assert!(pf.as_str().unwrap().contains("x - 3"));

    let mp = call(&k, "wolfram_eval", json!({ "expression": "Factorial /@ {1, 2, 3, 4}" }));
    assert_eq!(mp.as_str().unwrap(), "[1, 2, 6, 24]");

    // Table, Range, Dot
    let tb = call(&k, "wolfram_eval", json!({ "expression": "Table[k^2, {k, 1, 4}]" }));
    assert_eq!(tb.as_str().unwrap(), "[1, 4, 9, 16]");

    let rg = call(&k, "wolfram_eval", json!({ "expression": "Range[2, 8, 2]" }));
    assert_eq!(rg.as_str().unwrap(), "[2, 4, 6, 8]");

    let dt = call(&k, "wolfram_eval", json!({ "expression": "{1, 2, 3} . {4, 5, 6}" }));
    assert_eq!(dt.as_str().unwrap(), "32");

    // Polynomial ops
    let pq = call(&k, "wolfram_eval", json!({ "expression": "PolynomialQuotient[x^2 - 1, x - 1, x]" }));
    assert_eq!(pq.as_str().unwrap(), "x + 1");

    // Separable ODE: dy/dx = x * y
    let sep = call(&k, "diff_equations", json!({
        "operation": "ode_separable",
        "f_expr": "x", "g_expr": "y"
    }));
    assert!(sep.as_str().unwrap().contains("ln") && sep.as_str().unwrap().contains("x^2"));

    // Euler-Cauchy ODE: x^2 y'' - 2 x y' + 2 y = 0 -> C1*x + C2*x^2
    let ec = call(&k, "diff_equations", json!({
        "operation": "ode_euler_cauchy",
        "a": "1", "b": "-2", "c": "2"
    }));
    let ecs = ec.as_str().unwrap();
    assert!(ecs.contains("C1") && ecs.contains("C2"), "got {ecs}");

    // Forced 2nd-order ODE with exp(3*x): y'' - y = exp(3*x)
    let forced = call(&k, "diff_equations", json!({
        "operation": "ode_second_order_const",
        "a": "1", "b": "0", "c": "-1", "forcing": "exp(3*x)"
    }));
    let fs = forced.as_str().unwrap();
    assert!(fs.contains("e^(3*x)/8") && fs.contains("C1") && fs.contains("C2"), "got {fs}");
}

#[test]
fn test_smt_bv_extended_ops() {
    let k = QuantumMathKernel::new();

    // Binary literal + rotl/rotr inverse identity
    let rot = call(&k, "formal_verify", json!({
        "operation": "smt_bv", "bit_width": 8,
        "theorem": "rotr(rotl(x, 3), 3) == x && (0b1010 & 0b1100) == 0b1000"
    }));
    assert_eq!(rot["status"], "PROVED");

    // Arithmetic right shift preserves sign bit on 8-bit 0x80 (-128 >>s 1 = -64 = 0xC0)
    let ashr = call(&k, "formal_verify", json!({
        "operation": "smt_bv", "bit_width": 8,
        "theorem": "(0x80 >>> 1) == 0xC0"
    }));
    assert_eq!(ashr["status"], "PROVED");

    // Signed comparison: -1 (0xFF) s< 0 is TRUE on 8-bit
    let slt = call(&k, "formal_verify", json!({
        "operation": "smt_bv", "bit_width": 8,
        "theorem": "0xFF s< 0 && !(0xFF < 0)"
    }));
    assert_eq!(slt["status"], "PROVED");
}

#[test]
fn test_lean4_expanded_mathlib_tactics() {
    let k = QuantumMathKernel::new();

    let nn = call(&k, "lean_prove", json!({
        "operation": "check_script",
        "script": "theorem t_norm : 2 + 3 = 5 := by norm_num"
    }));
    assert_eq!(nn["status"], "ALL_VERIFIED");

    let fs = call(&k, "lean_prove", json!({
        "operation": "check_script",
        "script": "theorem t_field (x : Real) : (x^2 - 1)/(x - 1) = x + 1 := by field_simp"
    }));
    assert_eq!(fs["status"], "ALL_VERIFIED");

    let _ = call(&k, "lean_prove", json!({
        "operation": "start_proof",
        "proof_session": "upgrade_obtain",
        "goal": "∀ (P Q : Prop), P ∧ Q → P"
    }));
    let _ = call(&k, "lean_prove", json!({ "operation": "apply_tactic", "proof_session": "upgrade_obtain", "tactic": "intro P Q h" }));
    let _ = call(&k, "lean_prove", json!({ "operation": "apply_tactic", "proof_session": "upgrade_obtain", "tactic": "obtain ⟨hp, hq⟩ := h" }));
    let fin = call(&k, "lean_prove", json!({ "operation": "apply_tactic", "proof_session": "upgrade_obtain", "tactic": "exact hp" }));
    assert_eq!(fin["state"]["status"], "QED");
}

#[test]
fn test_wolfram_bracket_calls_in_domain_tools() {
    let k = QuantumMathKernel::new();

    // Limit of Sin[x]/x as x -> 0 == 1
    let lim = k.dispatch("calculus_limits_series", &json!({
        "operation": "limit",
        "expression": "Sin[x]/x",
        "variable": "x",
        "point": 0
    }));
    assert!(lim.ok, "err: {:?}", lim.error);
    assert_eq!(lim.exact.as_ref().and_then(Value::as_str), Some("1"));

    // Derivative of Exp[-x^2]
    let diff = k.dispatch("calculus_diff", &json!({
        "operation": "derivative",
        "expression": "Exp[-x^2]",
        "variable": "x"
    }));
    assert!(diff.ok, "err: {:?}", diff.error);
    let ds = diff.exact.as_ref().and_then(Value::as_str).unwrap();
    assert!(ds.contains("-2") && ds.contains("e^(-x^2)") && ds.contains('x'), "got {ds}");

    // Integral of Sin[x] + Sqrt[x]
    let integ = k.dispatch("calculus_integrate", &json!({
        "operation": "indefinite",
        "expression": "Sin[x]",
        "variable": "x"
    }));
    assert!(integ.ok, "err: {:?}", integ.error);
    assert_eq!(integ.exact.as_ref().and_then(Value::as_str), Some("-cos(x)"));

    let sq = k.dispatch("calculus_integrate", &json!({
        "operation": "definite",
        "expression": "Sqrt[x]",
        "variable": "x",
        "lower": 0,
        "upper": 4
    }));
    assert!(sq.ok, "err: {:?}", sq.error);
    let sq_exact = sq.exact.as_ref().and_then(Value::as_str).unwrap();
    assert!(sq_exact == "16/3" || sq_exact == "2*4^(3/2)/3", "got {sq_exact}");
    if let Some(approx) = sq.approx.as_ref().and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()) {
        assert!((approx - 16.0 / 3.0).abs() < 1e-9, "got approx {approx}");
    }

    // ArcSin[0] canonicalizes to asin(0) and Cos[0] evaluates to 1
    let asin0 = k.dispatch("algebra_transform", &json!({
        "operation": "simplify",
        "expression": "ArcSin[0] + Cos[0]"
    }));
    assert!(asin0.ok, "err: {:?}", asin0.error);
    let as0 = asin0.exact.as_ref().and_then(Value::as_str).unwrap();
    assert!(as0 == "1" || as0 == "asin(0) + 1", "got {as0}");

    let trig = k.dispatch("algebra_transform", &json!({
        "operation": "trig_simplify",
        "expression": "1 - Sin[x]^2"
    }));
    assert!(trig.ok, "err: {:?}", trig.error);
    assert_eq!(trig.exact.as_ref().and_then(Value::as_str), Some("cos(x)^2"));

    // Lists and rectangular matrices remain intact
    let det = call(&k, "linear_algebra", json!({
        "operation": "det",
        "matrix": [[1, 2], [3, 4]]
    }));
    assert_eq!(det["exact"], "-2");
}
