//! Comprehensive tests for the Pure-Rust Lean 4 Dependent Type Theory Kernel & Interactive Tactic Prover.

use qmath_kernel::QuantumMathKernel;
use serde_json::json;

#[test]
fn test_lean_dependent_type_kernel_and_curry_howard_proof_terms() {
    let k = QuantumMathKernel::new();

    // Direct Curry-Howard proof terms verified by the tiny Dependent Type Theory kernel + #eval + rfl!
    let script = r#"
        def double (n : Nat) : Nat := n + n
        #eval double 21
        #check double

        theorem modus_ponens (P Q : Prop) (hp : P) (hpq : P → Q) : Q := hpq hp
        theorem and_comm_term (P Q : Prop) (h : P ∧ Q) : Q ∧ P := And.intro (And.right h) (And.left h)
        theorem two_plus_two : 2 + 2 = 4 := by rfl
        theorem double_eval_eq : double 7 = 14 := by rfl
    "#;
    let r = k.dispatch("lean_prove", &json!({ "operation": "check_script", "script": script }));
    assert!(r.ok, "err: {:?}", r.error);
    let res = r.result.unwrap();
    assert_eq!(res["status"], "ALL_VERIFIED", "res: {res}");
    let decls = res["declarations"].as_array().unwrap();
    assert_eq!(decls[1]["value"], "42"); // #eval double 21 = 42!
    assert_eq!(decls[3]["status"], "QED");
    assert_eq!(decls[4]["status"], "QED");
    assert_eq!(decls[5]["status"], "QED");
    assert_eq!(decls[6]["status"], "QED");

    // Kernel MUST REJECT ill-typed proof term!
    let bad = k.dispatch("lean_prove", &json!({
        "operation": "check_script",
        "script": "theorem fake (P Q : Prop) (hp : P) : Q := hp"
    }));
    assert!(bad.ok);
    assert_eq!(bad.result.as_ref().unwrap()["status"], "FAILED");
    assert_eq!(bad.result.unwrap()["declarations"][0]["status"], "TYPE_ERROR");
}

#[test]
fn test_lean_interactive_tactic_repl_with_undo_and_export() {
    let k = QuantumMathKernel::new();

    // Start interactive proof of `∀ (P Q : Prop), P ∧ Q → Q ∧ P`
    let s0 = k.dispatch("lean_prove", &json!({
        "operation": "start_proof",
        "proof_session": "s_and_comm",
        "name": "and_comm_interactive",
        "goal": "∀ (P Q : Prop), P ∧ Q → Q ∧ P"
    }));
    assert!(s0.ok, "err: {:?}", s0.error);
    assert_eq!(s0.result.as_ref().unwrap()["state"]["status"], "IN_PROGRESS");

    // Apply tactics step by step
    let s1 = k.dispatch("lean_prove", &json!({
        "operation": "apply_tactic",
        "proof_session": "s_and_comm",
        "tactic": "intro P Q h; cases h; constructor"
    }));
    assert!(s1.ok, "err: {:?}", s1.error);
    assert_eq!(s1.result.as_ref().unwrap()["state"]["remaining_goals_count"], 2);

    // Try a deliberate wrong step (`left` on `Q` fails and preserves state!), or `sorry` then `undo_tactic`!
    let s_sorry = k.dispatch("lean_prove", &json!({
        "operation": "apply_tactic",
        "proof_session": "s_and_comm",
        "tactic": "sorry"
    }));
    assert!(s_sorry.ok);
    assert_eq!(s_sorry.result.as_ref().unwrap()["state"]["used_sorry"], true);

    // Backtrack via undo_tactic!
    let s_undo = k.dispatch("lean_prove", &json!({
        "operation": "undo_tactic",
        "proof_session": "s_and_comm"
    }));
    assert!(s_undo.ok);
    assert_eq!(s_undo.result.as_ref().unwrap()["state"]["used_sorry"], false);
    assert_eq!(s_undo.result.as_ref().unwrap()["state"]["remaining_goals_count"], 2);

    // Finish both subgoals cleanly!
    let s_fin = k.dispatch("lean_prove", &json!({
        "operation": "apply_tactic",
        "proof_session": "s_and_comm",
        "tactics": ["assumption", "assumption"]
    }));
    assert!(s_fin.ok, "err: {:?}", s_fin.error);
    assert_eq!(s_fin.result.as_ref().unwrap()["state"]["status"], "QED");

    // Export standalone Lean 4 code
    let exp = k.dispatch("lean_prove", &json!({
        "operation": "export_lean4",
        "proof_session": "s_and_comm"
    }));
    assert!(exp.ok);
    let lean_code = exp.result.unwrap()["lean4_code"].as_str().unwrap().to_string();
    assert!(lean_code.contains("theorem and_comm_interactive"));
    assert!(lean_code.contains("constructor"));
    assert!(!lean_code.contains("sorry"));
}

#[test]
fn test_lean_mathlib_tactics_induction_ring_linarith_omega_nlinarith_tauto() {
    let k = QuantumMathKernel::new();

    let script = r#"
        -- 1. Peano induction + simp + ring
        theorem add_comm_zero (n : Nat) : 0 + n = n := by
          induction n
          rfl
          ring

        -- 2. Commutative ring algebraic identity
        theorem sq_diff (a b : Real) : (a + b) ^ 2 - (a - b) ^ 2 = 4 * a * b := by
          ring

        -- 3. Linear arithmetic over Real (`linarith`)
        theorem lin_bound (x y : Real) (h1 : x + y ≤ 10) (h2 : x ≥ 3) : y ≤ 7 := by
          linarith

        -- 4. Integer arithmetic over Nat (`omega`, automatically knows `n ≥ 0`!)
        theorem nat_omega (n : Nat) (h : n + 2 ≤ 5) : 2 * n ≤ 6 := by
          omega

        -- 5. Nonlinear polynomial positivity (`nlinarith` / `positivity` via Exact Sturm & SOS!)
        theorem quad_pos (x y : Real) : x ^ 2 + y ^ 2 - 2 * x * y ≥ 0 := by
          nlinarith

        -- 6. Propositional logic tautology (`tauto` via DPLL SAT!)
        theorem contrapositive (P Q : Prop) : (P → Q) → (¬Q → ¬P) := by
          tauto

        -- 7. Existential witness (`use` + `rfl`)
        theorem exists_even : ∃ (k : Nat), k + k = 10 := by
          use 5
          rfl

        -- 8. Equational rewriting (`rw`)
        theorem eq_chain (a b c : Nat) (h1 : a = b) (h2 : b = c) : a = c := by
          rw [h1, h2]
    "#;

    let r = k.dispatch("lean_prove", &json!({ "operation": "check_script", "script": script }));
    assert!(r.ok, "err: {:?}", r.error);
    let res = r.result.unwrap();
    assert_eq!(res["status"], "ALL_VERIFIED", "details: {}", serde_json::to_string_pretty(&res).unwrap());

    // Verify `sorry` NEVER reports ALL_VERIFIED / QED!
    let sorry_res = k.dispatch("lean_prove", &json!({
        "operation": "check_script",
        "script": "theorem cheat (P : Prop) : P := by sorry"
    }));
    assert!(sorry_res.ok);
    assert_eq!(sorry_res.result.as_ref().unwrap()["status"], "FAILED");
    assert_eq!(sorry_res.result.unwrap()["declarations"][0]["status"], "INCOMPLETE_SORRY");
}
