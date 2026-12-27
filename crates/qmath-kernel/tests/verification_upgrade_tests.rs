//! Comprehensive tests for Lean 4 built-in features (inductive, structure, Prod/List/ite/%/⟨⟩),
//! 10 new Lean 4 tactics (37 total), 4 new lean_prove ops, smt_euf, calc proof checker,
//! and the new 36th MCP tool (`math_verify`).

use qmath_kernel::QuantumMathKernel;
use serde_json::{Value, json};

fn call(k: &QuantumMathKernel, tool: &str, args: Value) -> Value {
    let r = k.dispatch(tool, &args);
    assert!(r.ok, "tool {tool} failed with args {args}: {:?}", r.error);
    r.result.unwrap()
}

#[test]
fn test_lean4_builtins_structure_inductive_and_reduction() {
    let k = QuantumMathKernel::new();

    let script = r#"
        inductive Color where
          | red
          | green
          | blue

        structure Point where
          x : Nat
          y : Nat

        theorem point_proj_x : Point.x (Point.mk 3 7) = 3 := by rfl
        theorem point_proj_y : Point.y (Point.mk 3 7) = 7 := by rfl
        theorem prod_fst_eval : Prod.fst (Prod.mk 10 20) = 10 := by rfl
        theorem prod_snd_angle : Prod.snd ⟨11, 22⟩ = 22 := by rfl
        theorem list_len_eval : List.length (List.cons 1 (List.cons 2 List.nil)) = 2 := by rfl
        theorem list_app_len : List.length (List.append (List.cons 1 List.nil) (List.cons 2 List.nil)) = 2 := by rfl
        theorem ite_true_eval : (if Bool.true then 42 else 99) = 42 := by rfl
        theorem ite_false_eval : (if Bool.false then 42 else 99) = 99 := by rfl
        theorem mod_eval : 17 % 5 = 2 := by rfl
        theorem mod_zero_eval : 17 % 0 = 17 := by rfl
        theorem div_eval : 17 / 5 = 3 := by rfl
        theorem gcd_eval : Nat.gcd 48 18 = 6 := by rfl
        theorem angle_and (P Q : Prop) (hp : P) (hq : Q) : P ∧ Q := ⟨hp, hq⟩
        #reduce List.length (List.cons 5 List.nil)
        #print axioms angle_and
    "#;
    let res = call(&k, "lean_prove", json!({ "operation": "check_script", "script": script }));
    assert_eq!(res["status"], "ALL_VERIFIED", "res: {res}");
    let decls = res["declarations"].as_array().unwrap();
    let red = decls.iter().find(|d| d["kind"] == "#reduce").unwrap();
    assert_eq!(red["value"], "1");
    let ax = decls.iter().find(|d| d["kind"] == "#print axioms").unwrap();
    assert_eq!(ax["axioms_report"]["clean_kernel_proof"], true, "ax: {ax}");
}

#[test]
fn test_lean4_new_tactics_and_manager_ops() {
    let k = QuantumMathKernel::new();

    // 1. congr
    let s1 = call(&k, "lean_prove", json!({
        "operation": "check_script",
        "script": "theorem t_congr (f : Nat → Nat) (a b : Nat) (h : a = b) : f a = f b := by congr; assumption"
    }));
    assert_eq!(s1["status"], "ALL_VERIFIED", "s1: {s1}");

    // 2. cc (congruence closure)
    let s2 = call(&k, "lean_prove", json!({
        "operation": "check_script",
        "script": "theorem t_cc (f : Nat → Nat) (a b : Nat) (h : a = b) : f (f a) = f (f b) := by cc"
    }));
    assert_eq!(s2["status"], "ALL_VERIFIED", "s2: {s2}");

    // 3. split_ifs
    let s3 = call(&k, "lean_prove", json!({
        "operation": "check_script",
        "script": "theorem t_ite (c : Bool) : (if c then 5 else 5) = 5 := by split_ifs; rfl; rfl"
    }));
    assert_eq!(s3["status"], "ALL_VERIFIED", "s3: {s3}");

    // 4. specialize, revert, clear
    let _ = call(&k, "lean_prove", json!({
        "operation": "start_proof",
        "proof_session": "tac_ops",
        "goal": "∀ (P Q : Prop) (h : P → Q) (hp : P), Q"
    }));
    let r = call(&k, "lean_prove", json!({
        "operation": "apply_tactic",
        "proof_session": "tac_ops",
        "tactics": ["intro P Q h hp", "specialize h hp", "clear hp", "revert h", "intro hq", "assumption"]
    }));
    assert_eq!(r["state"]["status"], "QED", "r: {r}");

    // 5. ring_nf
    let s5 = call(&k, "lean_prove", json!({
        "operation": "check_script",
        "script": "theorem t_rnf (x : Real) : (x + 1)^2 = x^2 + 2*x + 1 := by ring_nf"
    }));
    assert_eq!(s5["status"], "ALL_VERIFIED", "s5: {s5}");

    // 6. calc tactic
    let s6 = call(&k, "lean_prove", json!({
        "operation": "check_script",
        "script": "theorem t_calc (x : Real) : (x + 1)^2 = x^2 + 2*x + 1 := by calc (x + 1)^2 = (x + 1)*(x + 1) := by ring | _ = x^2 + 2*x + 1 := by ring"
    }));
    assert_eq!(s6["status"], "ALL_VERIFIED", "s6: {s6}");

    // 7. exact?
    let s7 = call(&k, "lean_prove", json!({
        "operation": "check_script",
        "script": "theorem t_exact_q (P : Prop) (hp : P) : P := by exact?"
    }));
    assert_eq!(s7["status"], "ALL_VERIFIED", "s7: {s7}");

    // 8. aesop / auto tactic & auto_prove manager op
    let s8 = call(&k, "lean_prove", json!({
        "operation": "check_script",
        "script": "theorem t_aesop (P Q : Prop) : P ∧ Q → Q ∧ P := by aesop"
    }));
    assert_eq!(s8["status"], "ALL_VERIFIED", "s8: {s8}");

    let ap = call(&k, "lean_prove", json!({
        "operation": "auto_prove",
        "name": "auto_lin",
        "goal": "∀ (x y : Real), x + y ≤ 10 → x ≥ 3 → y ≤ 7"
    }));
    assert_eq!(ap["status"], "QED", "ap: {ap}");
    assert_eq!(ap["proved"], true);

    // 9. search_lemmas
    let sl = call(&k, "lean_prove", json!({ "operation": "search_lemmas", "query": "add_comm" }));
    assert!(sl["count"].as_u64().unwrap() >= 1, "sl: {sl}");

    // 10. verify_axioms
    let va = call(&k, "lean_prove", json!({
        "operation": "verify_axioms",
        "script": "theorem pure_id (P : Prop) (h : P) : P := h"
    }));
    assert_eq!(va["script_valid"], true, "va: {va}");
    assert_eq!(va["reports"][0]["clean_kernel_proof"], true, "va: {va}");

    // 11. batch_check
    let bc = call(&k, "lean_prove", json!({
        "operation": "batch_check",
        "items": [
            { "id": "scr", "script": "theorem b1 : 2 + 2 = 4 := by rfl" },
            { "id": "gol", "goal": "∀ (P : Prop), P → P" }
        ]
    }));
    assert_eq!(bc["all_verified"], true, "bc: {bc}");
    assert_eq!(bc["passed"], 2);
}

#[test]
fn test_smt_euf_and_calc_proof_checker() {
    let k = QuantumMathKernel::new();

    // EUF PROVED via congruence closure
    let euf_ok = call(&k, "formal_verify", json!({
        "operation": "smt_euf",
        "assumptions": ["a = b", "f(b) = c"],
        "theorem": "g(f(a)) = g(c)"
    }));
    assert_eq!(euf_ok["status"], "PROVED", "euf_ok: {euf_ok}");
    assert_eq!(euf_ok["valid"], true);

    // EUF REFUTED with finite model
    let euf_bad = call(&k, "formal_verify", json!({
        "operation": "smt_euf",
        "assumptions": ["a = b"],
        "theorem": "f(a) = g(b)"
    }));
    assert_eq!(euf_bad["status"], "REFUTED", "euf_bad: {euf_bad}");
    assert_eq!(euf_bad["valid"], false);

    // EUF satisfiability UNSAT / SAT
    let euf_unsat = call(&k, "formal_verify", json!({
        "operation": "smt_euf",
        "prove": false,
        "constraints": ["a = b", "f(a) != f(b)"]
    }));
    assert_eq!(euf_unsat["status"], "UNSAT", "euf_unsat: {euf_unsat}");

    let euf_sat = call(&k, "formal_verify", json!({
        "operation": "smt_euf",
        "prove": false,
        "constraints": ["a = b", "f(a) != g(b)"]
    }));
    assert_eq!(euf_sat["status"], "SAT", "euf_sat: {euf_sat}");

    // calc proof checker: valid mixed chain under assumptions
    let calc_ok = call(&k, "formal_verify", json!({
        "operation": "check_proof",
        "proof_kind": "calc",
        "assumptions": ["x >= 2"],
        "chain": ["x + 1", "=", "1 + x", ">=", "3"]
    }));
    assert_eq!(calc_ok["status"], "PROOF_VERIFIED", "calc_ok: {calc_ok}");
    assert_eq!(calc_ok["valid"], true);

    // calc proof checker: invalid chain rejected at step 2
    let calc_bad = call(&k, "formal_verify", json!({
        "operation": "check_proof",
        "proof_kind": "calc",
        "assumptions": ["x >= 0"],
        "chain": ["x + 1", "=", "1 + x", ">=", "100"]
    }));
    assert_eq!(calc_bad["status"], "PROOF_REJECTED", "calc_bad: {calc_bad}");
    assert_eq!(calc_bad["valid"], false);
    assert_eq!(calc_bad["first_invalid_step"], 2);
}

#[test]
fn test_math_verify_36th_tool() {
    let k = QuantumMathKernel::new();

    // 1. verify_equivalence (exact proof + concrete counterexample refutation)
    let eq_ok = call(&k, "math_verify", json!({
        "operation": "verify_equivalence",
        "lhs": "(sin(x) + cos(x))^2 - 1",
        "rhs": "2*sin(x)*cos(x)"
    }));
    assert_eq!(eq_ok["status"], "PROVED_EQUIVALENT", "eq_ok: {eq_ok}");
    assert_eq!(eq_ok["valid"], true);

    let eq_bad = call(&k, "math_verify", json!({
        "operation": "verify_equivalence",
        "lhs": "(x + 1)^2",
        "rhs": "x^2 + 1"
    }));
    assert_eq!(eq_bad["status"], "REFUTED", "eq_bad: {eq_bad}");
    assert_eq!(eq_bad["valid"], false);
    assert!(eq_bad["counterexample"].is_object());

    // 2. verify_integral (indefinite + definite)
    let int_indef = call(&k, "math_verify", json!({
        "operation": "verify_integral",
        "integrand": "2*x*cos(x^2)",
        "antiderivative": "sin(x^2)",
        "variable": "x"
    }));
    assert_eq!(int_indef["status"], "PROVED", "int_indef: {int_indef}");

    let int_def = call(&k, "math_verify", json!({
        "operation": "verify_integral",
        "integrand": "sin(x)^2",
        "variable": "x",
        "lower": 0,
        "upper": "pi",
        "claimed_value": "pi/2"
    }));
    assert_eq!(int_def["status"], "PROVED", "int_def: {int_def}");

    // 3. verify_ode (valid with ICs + wrong solution refuted)
    let ode_ok = call(&k, "math_verify", json!({
        "operation": "verify_ode",
        "ode": "y'' + y == 0",
        "solution": "cos(x)",
        "initial_conditions": [{ "x": 0, "y": 1, "yp": 0 }]
    }));
    assert_eq!(ode_ok["status"], "PROVED", "ode_ok: {ode_ok}");

    let ode_bad = call(&k, "math_verify", json!({
        "operation": "verify_ode",
        "ode": "y'' + y == 0",
        "solution": "exp(x)"
    }));
    assert_eq!(ode_bad["status"], "REFUTED", "ode_bad: {ode_bad}");

    // 4. verify_eigen (exact valid + invalid)
    let eig_ok = call(&k, "math_verify", json!({
        "operation": "verify_eigen",
        "matrix": [[2, 1], [1, 2]],
        "eigenvalue": 3,
        "eigenvector": [1, 1]
    }));
    assert_eq!(eig_ok["status"], "PROVED", "eig_ok: {eig_ok}");

    let eig_bad = call(&k, "math_verify", json!({
        "operation": "verify_eigen",
        "matrix": [[2, 1], [1, 2]],
        "eigenvalue": 5,
        "eigenvector": [1, 1]
    }));
    assert_eq!(eig_bad["status"], "REFUTED", "eig_bad: {eig_bad}");

    // 5. verify_calc_chain & smt_euf & lean_auto_prove routed through math_verify
    let mv_euf = call(&k, "math_verify", json!({
        "operation": "smt_euf",
        "assumptions": ["x = y"],
        "theorem": "h(x) = h(y)"
    }));
    assert_eq!(mv_euf["status"], "PROVED");

    let mv_ap = call(&k, "math_verify", json!({
        "operation": "lean_auto_prove",
        "goal": "∀ (P Q : Prop), P ∧ Q → Q"
    }));
    assert_eq!(mv_ap["status"], "QED");
}
