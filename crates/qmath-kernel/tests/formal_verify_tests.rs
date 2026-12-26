//! Exhaustive tests for all 7 Pure-Rust Formal Verification engines:
//! Exact QF_LRA/QF_LIA SMT, Bit-Vector QF_BV, Sturm/SOS Inequalities, Mathematical Induction,
//! Hoare Logic WP Program Verification, CTL Kripke Model Checking, and LCF Proof Auditing.

use qmath_kernel::QuantumMathKernel;
use serde_json::json;

#[test]
fn test_exact_smt_lra_and_lia_prove_and_refute() {
    let k = QuantumMathKernel::new();

    // 1. QF_LRA Theorem PROVED: (x + y <= 10 & x >= 3) => y <= 7
    let r = k.dispatch("formal_verify", &json!({
        "operation": "smt_prove",
        "assumptions": ["x + y <= 10", "x >= 3"],
        "theorem": "y <= 7"
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "PROVED");

    // 2. QF_LRA Theorem REFUTED with exact rational counterexample: (x + y <= 10 & x >= 3) => y <= 6
    let r = k.dispatch("formal_verify", &json!({
        "operation": "smt_prove",
        "assumptions": ["x + y <= 10", "x >= 3"],
        "theorem": "y <= 6"
    }));
    assert!(r.ok);
    assert_eq!(r.result.as_ref().unwrap()["status"], "REFUTED");
    assert!(r.result.as_ref().unwrap()["counterexample_exact"].is_object());

    // 3. QF_LIA (Integer-only theorem!): 2*x == 3 has NO integer solution -> UNSAT!
    let r = k.dispatch("formal_verify", &json!({
        "operation": "smt_solve",
        "constraints": ["2*x = 3"],
        "int_vars": ["x"]
    }));
    assert!(r.ok);
    assert_eq!(r.result.as_ref().unwrap()["status"], "UNSAT");

    // 4. QF_LIA SAT: 3*x + 2*y == 11, x >= 1, y >= 1 over integers -> finds exact integer model!
    let r = k.dispatch("formal_verify", &json!({
        "operation": "smt_solve",
        "constraints": ["3*x + 2*y = 11", "x >= 1", "y >= 1"],
        "int_vars": ["x", "y"]
    }));
    assert!(r.ok);
    assert_eq!(r.result.as_ref().unwrap()["status"], "SAT");
    let m = &r.result.as_ref().unwrap()["model_exact"];
    let xv: i64 = m["x"].as_str().unwrap().parse().unwrap();
    let yv: i64 = m["y"].as_str().unwrap().parse().unwrap();
    assert_eq!(3 * xv + 2 * yv, 11);
    assert!(xv >= 1 && yv >= 1);

    // 5. Strict inequality over reals: 0 < x & x < 1 is SAT (infinitesimal instantiation!)
    let r = k.dispatch("formal_verify", &json!({
        "operation": "smt_solve",
        "constraints": ["x > 0", "x < 1"]
    }));
    assert!(r.ok);
    assert_eq!(r.result.as_ref().unwrap()["status"], "SAT");
}

#[test]
fn test_bitvector_smt_identities_and_overflow_detection() {
    let k = QuantumMathKernel::new();

    // Classic Hacker's Delight bitwise identity: (x & y) + (x | y) == x + y (8-bit, exact bit-blasted!)
    let r = k.dispatch("formal_verify", &json!({
        "operation": "smt_bv",
        "bit_width": 8,
        "theorem": "(x & y) + (x | y) == x + y"
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "PROVED");

    // Unsigned overflow bug detection: `x + y >= x` FAILS on 8-bit unsigned integers!
    let r = k.dispatch("formal_verify", &json!({
        "operation": "smt_bv",
        "bit_width": 8,
        "theorem": "x + y >= x"
    }));
    assert!(r.ok);
    let res = r.result.unwrap();
    assert_eq!(res["status"], "REFUTED");
    let x = res["counterexample"]["x"]["unsigned"].as_u64().unwrap();
    let y = res["counterexample"]["y"]["unsigned"].as_u64().unwrap();
    assert!(((x + y) & 0xFF) < x, "counterexample must actually overflow 8-bit unsigned!");
}

#[test]
fn test_sturm_and_sum_of_squares_inequality_prover() {
    let k = QuantumMathKernel::new();

    // Univariate strict inequality proved by Exact Sturm's Theorem: x^4 - 2*x^2 + 2 > 0 for all x in R
    let r = k.dispatch("formal_verify", &json!({
        "operation": "prove_inequality",
        "inequality": "x^4 - 2*x^2 + 2 > 0"
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "PROVED");
    assert_eq!(r.result.as_ref().unwrap()["method"], "exact_sturm_theorem");

    // Univariate inequality on bounded interval [0, 1]: x^3 - 3*x + 2 >= 0
    let r = k.dispatch("formal_verify", &json!({
        "operation": "prove_inequality",
        "inequality": "x^3 - 3*x + 2 >= 0",
        "lower": 0,
        "upper": 1
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "PROVED");

    // Multivariate quadratic proved by Exact Rational LDL^T Sum-of-Squares certificate:
    // x^2 + y^2 + z^2 - x*y - y*z - z*x >= 0  (famous symmetric inequality!)
    let r = k.dispatch("formal_verify", &json!({
        "operation": "prove_inequality",
        "inequality": "x^2 + y^2 + z^2 - x*y - y*z - z*x >= 0"
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "PROVED");
    assert!(r.result.as_ref().unwrap()["sos_decomposition"].as_str().unwrap().contains("^2"));

    // False inequality refuted!
    let r = k.dispatch("formal_verify", &json!({
        "operation": "prove_inequality",
        "inequality": "x^2 - 4*x + 3 >= 0"
    }));
    assert!(r.ok);
    assert_eq!(r.result.as_ref().unwrap()["status"], "REFUTED");
}

#[test]
fn test_formal_mathematical_induction() {
    let k = QuantumMathKernel::new();

    // 1. Summation induction: sum_{k=1}^n k^2 == n*(n+1)*(2*n+1)/6
    let r = k.dispatch("formal_verify", &json!({
        "operation": "prove_induction",
        "kind": "summation",
        "term": "k^2",
        "closed_form": "n*(n+1)*(2*n+1)/6",
        "base_n": 1
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "PROVED");

    // 2. Recurrence induction: f(0) = 1, f(n+1) = f(n) + 2*n + 1 => f(n) = n^2 + 1
    let r = k.dispatch("formal_verify", &json!({
        "operation": "prove_induction",
        "kind": "recurrence",
        "base_n": 0,
        "base_value": "1",
        "recurrence_rhs": "f + 2*n + 1",
        "closed_form": "n^2 + 1"
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "PROVED");

    // 3. Divisibility induction: 6 | (n^3 - n) for all integer n >= 1
    let r = k.dispatch("formal_verify", &json!({
        "operation": "prove_induction",
        "kind": "divisibility",
        "expression": "n^3 - n",
        "divisor": 6,
        "base_n": 1
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "PROVED");
}

#[test]
fn test_hoare_weakest_precondition_verifier() {
    let k = QuantumMathKernel::new();

    // 1. Verify total correctness (partial correctness + termination!) of a countdown addition loop:
    // { n >= 0 }  i := 0; s := 0;  while (i < n) inv (s == 2*i & 0 <= i & i <= n) var (n - i) { s := s + 2; i := i + 1; }  { s == 2*n }
    let r = k.dispatch("formal_verify", &json!({
        "operation": "verify_hoare",
        "int_vars": ["n", "i", "s"],
        "precondition": "n >= 0",
        "postcondition": "s = 2*n",
        "statements": [
            { "type": "assign", "var": "i", "expr": "0" },
            { "type": "assign", "var": "s", "expr": "0" },
            {
                "type": "while",
                "condition": "i < n",
                "invariant": "s = 2*i & i >= 0 & i <= n",
                "variant": "n - i",
                "body": [
                    { "type": "assign", "var": "s", "expr": "s + 2" },
                    { "type": "assign", "var": "i", "expr": "i + 1" }
                ]
            }
        ]
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "VERIFIED");

    // 2. Buggy program (off-by-one postcondition s = 2*n + 1) MUST FAIL with counterexample!
    let bad = k.dispatch("formal_verify", &json!({
        "operation": "verify_hoare",
        "int_vars": ["x", "y"],
        "precondition": "x >= 0",
        "postcondition": "y >= 10",
        "statements": [
            { "type": "assign", "var": "y", "expr": "x + 5" }
        ]
    }));
    assert!(bad.ok);
    assert_eq!(bad.result.as_ref().unwrap()["status"], "VERIFICATION_FAILED");
}

#[test]
fn test_ctl_model_checker_mutex_and_counterexample() {
    let k = QuantumMathKernel::new();

    // Mutual Exclusion Protocol: 4 states, verify safety `AG ~(crit1 & crit2)` and liveness `AG (req1 -> AF crit1)`
    let r = k.dispatch("formal_verify", &json!({
        "operation": "model_check",
        "states": ["idle", "try1", "crit1", "crit2"],
        "initial_states": ["idle"],
        "transitions": [
            ["idle", "try1"],
            ["idle", "crit2"],
            ["try1", "crit1"],
            ["crit1", "idle"],
            ["crit2", "idle"]
        ],
        "labels": {
            "idle": [],
            "try1": ["req1"],
            "crit1": ["crit1"],
            "crit2": ["crit2"]
        },
        "property": "AG ~(crit1 & crit2)"
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "SATISFIED");

    // Liveness check: AG (req1 -> AF crit1) holds!
    let live = k.dispatch("formal_verify", &json!({
        "operation": "model_check",
        "states": ["idle", "try1", "crit1", "crit2"],
        "initial_states": ["idle"],
        "transitions": [
            ["idle", "try1"],
            ["idle", "crit2"],
            ["try1", "crit1"],
            ["crit1", "idle"],
            ["crit2", "idle"]
        ],
        "labels": {
            "idle": [],
            "try1": ["req1"],
            "crit1": ["crit1"],
            "crit2": ["crit2"]
        },
        "property": "AG (req1 -> AF crit1)"
    }));
    assert!(live.ok);
    assert_eq!(live.result.as_ref().unwrap()["status"], "SATISFIED");

    // Violated safety property -> returns exact shortest counterexample trace!
    let bad = k.dispatch("formal_verify", &json!({
        "operation": "model_check",
        "states": ["s0", "s1", "bad"],
        "initial_states": ["s0"],
        "transitions": [["s0", "s1"], ["s1", "bad"], ["bad", "bad"]],
        "labels": { "s0": ["safe"], "s1": ["safe"], "bad": ["crash"] },
        "property": "AG ~crash"
    }));
    assert!(bad.ok);
    let bres = bad.result.unwrap();
    assert_eq!(bres["status"], "VIOLATED");
    assert_eq!(bres["trace"], json!(["s0", "s1", "bad"]));
}

#[test]
fn test_lcf_proof_certificate_checker() {
    let k = QuantumMathKernel::new();

    // Valid Propositional Natural Deduction Proof: Premise A->B, Premise B->C, Premise A |- C
    let r = k.dispatch("formal_verify", &json!({
        "operation": "check_proof",
        "proof_kind": "propositional",
        "goal": "C",
        "steps": [
            { "id": 1, "formula": "A -> B", "rule": "premise", "refs": [] },
            { "id": 2, "formula": "B -> C", "rule": "premise", "refs": [] },
            { "id": 3, "formula": "A", "rule": "premise", "refs": [] },
            { "id": 4, "formula": "B", "rule": "modus_ponens", "refs": [1, 3] },
            { "id": 5, "formula": "C", "rule": "modus_ponens", "refs": [2, 4] }
        ]
    }));
    assert!(r.ok, "err: {:?}", r.error);
    assert_eq!(r.result.as_ref().unwrap()["status"], "PROOF_VERIFIED");

    // Invalid Proof (fallacy affirming the consequent: A->B, B |- A) MUST BE REJECTED!
    let bad = k.dispatch("formal_verify", &json!({
        "operation": "check_proof",
        "proof_kind": "propositional",
        "goal": "A",
        "steps": [
            { "id": 1, "formula": "A -> B", "rule": "premise", "refs": [] },
            { "id": 2, "formula": "B", "rule": "premise", "refs": [] },
            { "id": 3, "formula": "A", "rule": "modus_ponens", "refs": [1, 2] }
        ]
    }));
    assert!(bad.ok);
    assert_eq!(bad.result.as_ref().unwrap()["status"], "PROOF_REJECTED");
    assert_eq!(bad.result.as_ref().unwrap()["first_invalid_step_id"], 3);

    // Valid Equational Algebraic Proof (exact symbolic check!)
    let eq_p = k.dispatch("formal_verify", &json!({
        "operation": "check_proof",
        "proof_kind": "equational",
        "steps": [
            { "expr": "(a + b)^2 - (a - b)^2", "rule": "start" },
            { "expr": "(a^2 + 2*a*b + b^2) - (a^2 - 2*a*b + b^2)", "rule": "expand" },
            { "expr": "4*a*b", "rule": "simplify" }
        ]
    }));
    assert!(eq_p.ok);
    assert_eq!(eq_p.result.as_ref().unwrap()["status"], "PROOF_VERIFIED");
}

#[test]
fn test_smt_bv_dag_cdcl_scaling_and_timeout_guard() {
    use std::time::Instant;

    let k = QuantumMathKernel::new();

    // 1. Commutativity `x + y == y + x` across 4..=64 bits (formerly exponential at 10+ bits!)
    for width in [4u64, 6, 8, 10, 16, 32, 64] {
        let t0 = Instant::now();
        let r = k.dispatch("formal_verify", &json!({
            "operation": "smt_bv",
            "bit_width": width,
            "theorem": "x + y == y + x"
        }));
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(r.ok, "width={width} err: {:?}", r.error);
        let res = r.result.unwrap();
        assert_eq!(res["status"], "PROVED", "width={width}: {res}");
        assert!(elapsed_ms < 50.0, "width={width} took too long: {elapsed_ms:.2} ms");
        println!("BV_BENCH x+y==y+x w={width}: {elapsed_ms:.3} ms (vars={}, clauses={})", res["cnf_vars"], res["cnf_clauses"]);
    }

    // 2. Non-syntactic identities at 16-bit, 32-bit, and 64-bit
    let identities = [
        "(x & y) + (x | y) == x + y",
        "(x + y) + z == x + (y + z)",
        "(x ^ y) + ((x & y) << 1) == x + y",
        "x - y == x + (~y) + 1",
    ];
    for width in [16u64, 32, 64] {
        for thm in identities {
            let t0 = Instant::now();
            let r = k.dispatch("formal_verify", &json!({
                "operation": "smt_bv",
                "bit_width": width,
                "theorem": thm
            }));
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert!(r.ok, "width={width} thm={thm} err: {:?}", r.error);
            let res = r.result.unwrap();
            assert_eq!(res["status"], "PROVED", "width={width} thm={thm}: {res}");
            if width == 64 && thm == "(x + y) + z == x + (y + z)" {
                assert!(elapsed_ms < 5.0, "64-bit associativity took too long: {elapsed_ms:.3} ms");
            }
            println!("BV_BENCH {thm} w={width}: {elapsed_ms:.3} ms (vars={}, clauses={})", res["cnf_vars"], res["cnf_clauses"]);
        }
    }

    // 3. Overflow refutation at 16-bit and 32-bit
    for width in [16u64, 32] {
        let mask = (1u64 << width) - 1;
        let r = k.dispatch("formal_verify", &json!({
            "operation": "smt_bv",
            "bit_width": width,
            "theorem": "x + y >= x"
        }));
        assert!(r.ok, "width={width} err: {:?}", r.error);
        let res = r.result.unwrap();
        assert_eq!(res["status"], "REFUTED");
        let x = res["counterexample"]["x"]["unsigned"].as_u64().unwrap();
        let y = res["counterexample"]["y"]["unsigned"].as_u64().unwrap();
        assert!((x.wrapping_add(y) & mask) < x, "invalid {width}-bit overflow cex: x={x}, y={y}");
    }

    // 4. Conflict budget guard: must return UNKNOWN with reason = "conflict_limit" soundly
    let u = k.dispatch("formal_verify", &json!({
        "operation": "smt_bv",
        "bit_width": 32,
        "theorem": "(x & y) + (x | y) == x + y",
        "max_conflicts": 1
    }));
    assert!(u.ok, "err: {:?}", u.error);
    let u_res = u.result.unwrap();
    assert_eq!(u_res["status"], "UNKNOWN", "expected UNKNOWN on max_conflicts=1, got {u_res}");
    assert_eq!(u_res["reason"], "conflict_limit", "expected conflict_limit reason, got {u_res}");
    assert!(u_res["valid"].is_null());
}

#[test]
fn test_smt_bv_multiplication_and_wall_clock_timeout() {
    use std::time::Instant;

    let k = QuantumMathKernel::new();

    // 1. Word-level AC multiplication identities at 8-bit and 64-bit
    for (width, thm) in [
        (8u64, "x * y == y * x"),
        (64, "x * y == y * x"),
        (64, "(x * y) * z == x * (y * z)"),
        (64, "x * y - y * x == 0"),
    ] {
        let t0 = Instant::now();
        let r = k.dispatch("formal_verify", &json!({
            "operation": "smt_bv",
            "bit_width": width,
            "theorem": thm
        }));
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(r.ok, "w={width} thm={thm} err: {:?}", r.error);
        let res = r.result.unwrap();
        assert_eq!(res["status"], "PROVED", "w={width} thm={thm}: {res}");
        assert!(ms < 5.0, "w={width} thm={thm} too slow: {ms:.3} ms");
    }

    // 2. Non-AC identities exercising real bit-blasted multiplication + CDCL
    let sh = k.dispatch("formal_verify", &json!({
        "operation": "smt_bv",
        "bit_width": 32,
        "theorem": "2 * x == x << 1"
    }));
    assert!(sh.ok, "err: {:?}", sh.error);
    assert_eq!(sh.result.unwrap()["status"], "PROVED");

    let dist = k.dispatch("formal_verify", &json!({
        "operation": "smt_bv",
        "bit_width": 4,
        "theorem": "x * (y + z) == x * y + x * z"
    }));
    assert!(dist.ok, "err: {:?}", dist.error);
    assert_eq!(dist.result.unwrap()["status"], "PROVED");

    // 3. SAT integer factoring constraint over 8-bit unsigned multiplication
    let sat = k.dispatch("formal_verify", &json!({
        "operation": "smt_bv",
        "bit_width": 8,
        "prove": false,
        "theorem": "x * y == 15 && x > 1 && y > 1"
    }));
    assert!(sat.ok, "err: {:?}", sat.error);
    let sres = sat.result.unwrap();
    assert_eq!(sres["status"], "SAT");
    let x = sres["model"]["x"]["unsigned"].as_u64().unwrap();
    let y = sres["model"]["y"]["unsigned"].as_u64().unwrap();
    assert_eq!((x * y) & 0xFF, 15, "expected x*y ≡ 15 (mod 256), got {x}*{y}={}", x * y);
    assert!(x > 1 && y > 1);

    // 4. Overflow refutation on 8-bit multiplication
    let refu = k.dispatch("formal_verify", &json!({
        "operation": "smt_bv",
        "bit_width": 8,
        "theorem": "x * y >= x"
    }));
    assert!(refu.ok, "err: {:?}", refu.error);
    let rres = refu.result.unwrap();
    assert_eq!(rres["status"], "REFUTED");
    let rx = rres["counterexample"]["x"]["unsigned"].as_u64().unwrap();
    let ry = rres["counterexample"]["y"]["unsigned"].as_u64().unwrap();
    assert!(((rx * ry) & 0xFF) < rx, "invalid 8-bit mul overflow cex: x={rx}, y={ry}");

    // 5. Real wall-clock timeout path: 64-bit distributivity with tight timeout_ms=50
    let t0 = Instant::now();
    let to = k.dispatch("formal_verify", &json!({
        "operation": "smt_bv",
        "bit_width": 64,
        "theorem": "x * (y + z) == x * y + x * z",
        "timeout_ms": 50,
        "max_conflicts": 5_000_000
    }));
    let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert!(to.ok, "err: {:?}", to.error);
    let tres = to.result.unwrap();
    assert_eq!(tres["status"], "UNKNOWN", "expected UNKNOWN on timeout, got {tres}");
    assert_eq!(tres["reason"], "timeout", "expected reason=timeout, got {tres}");
    assert!(tres["valid"].is_null());
    assert!(wall_ms < 1000.0, "timeout did not abort promptly: {wall_ms:.1} ms");
}
