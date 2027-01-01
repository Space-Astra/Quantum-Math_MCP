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

#[test]
fn test_lean4_preamble_adaptation_and_external_bridge() {
    let k = QuantumMathKernel::new();

    // Real Lean 4 `.lean` file preamble: import, open, set_option, variable, private, true/false, [], multi-line calc!
    let script = r#"
        import Mathlib
        open Real
        set_option linter.unusedVariables false
        section Demo
        variable (a b : Real)

        private theorem calc_identity : (a + b) ^ 2 = a ^ 2 + 2 * a * b + b ^ 2 := by
          calc
            (a + b) ^ 2 = a ^ 2 + b ^ 2 + 2 * a * b := by ring
            _ = a ^ 2 + 2 * a * b + b ^ 2 := by ring

        #eval if true then 1 else 2
        #check []
        end Demo
    "#;
    let res = k.dispatch("lean_prove", &json!({ "operation": "check_script", "script": script }));
    assert!(res.ok, "err: {:?}", res.error);
    let r = res.result.unwrap();
    assert_eq!(r["status"], "ALL_VERIFIED", "res: {r}");
    assert_eq!(r["preamble"]["imports"], json!(["Mathlib"]));
    assert_eq!(r["preamble"]["opens"], json!(["Real"]));
    assert_eq!(r["preamble"]["options"], json!(["linter.unusedVariables false"]));
    assert_eq!(r["declarations"][0]["status"], "QED");
    assert_eq!(r["declarations"][1]["value"], "1");
    assert!(r["declarations"][2]["type"].as_str().unwrap().contains("List"));

    // Structured diagnostic parser handles both <stdin> and Windows drive-letter paths + multi-line messages!
    let stderr = concat!(
        "<stdin>:3:2: error: unknown identifier 'foo'\n",
        "  some continuation detail\n",
        "F:\\proj\\Main.lean:10:4: warning: unused variable `x`\n",
        "Main.lean:2:0: info: 42\n"
    );
    let diags = qmath_kernel::lean::export::parse_lean_diagnostics(stderr);
    assert_eq!(diags.len(), 3, "diags: {diags:?}");
    assert_eq!(diags[0]["file"], "<stdin>");
    assert_eq!(diags[0]["line"], 3);
    assert_eq!(diags[0]["col"], 2);
    assert_eq!(diags[0]["severity"], "error");
    assert!(diags[0]["message"].as_str().unwrap().contains("continuation detail"));
    assert_eq!(diags[1]["file"], "F:\\proj\\Main.lean");
    assert_eq!(diags[1]["line"], 10);
    assert_eq!(diags[1]["severity"], "warning");
    assert_eq!(diags[2]["severity"], "info");

    // lean_status reports builtin kernel ready and honest toolchain availability
    let status = k.dispatch("lean_prove", &json!({ "operation": "lean_status" }));
    assert!(status.ok, "err: {:?}", status.error);
    let st = status.result.unwrap();
    assert_eq!(st["builtin_kernel"]["ready"], true);
    assert_eq!(st["builtin_kernel"]["tactics_count"], 37);
    assert!(st["lean_available"].is_boolean());
    assert!(st["install_guide"]["windows_winget"].is_string());

    // verify_with_lean4 dual-verification returns builtin_valid=true and honest agreement
    let dv = k.dispatch("lean_prove", &json!({
        "operation": "verify_with_lean4",
        "script": "theorem t_ok (P : Prop) (h : P) : P := h"
    }));
    assert!(dv.ok, "err: {:?}", dv.error);
    let dvr = dv.result.unwrap();
    assert_eq!(dvr["builtin_valid"], true);
    if dvr["external_lean_available"] == true {
        assert_eq!(dvr["dual_verified"], true);
        assert_eq!(dvr["agreement"], "AGREE_VALID");
    } else {
        assert_eq!(dvr["dual_verified"], false);
        assert_eq!(dvr["agreement"], "EXTERNAL_UNAVAILABLE");
        assert_eq!(dvr["status"], "BUILTIN_VERIFIED_ONLY");
    }

    // export_lake_project generates lean-toolchain, lakefile.toml, and <Name>.lean (Mathlib & bare)
    let proj_ml = k.dispatch("lean_prove", &json!({
        "operation": "export_lake_project",
        "project_name": "MyProofs",
        "script": "theorem sq_id (x : Real) : x ^ 2 = x * x := by ring",
        "lean_version": "4.14.0"
    }));
    assert!(proj_ml.ok, "err: {:?}", proj_ml.error);
    let pm = proj_ml.result.unwrap();
    assert_eq!(pm["uses_mathlib"], true);
    assert_eq!(pm["files"]["lean-toolchain"], "leanprover/lean4:v4.14.0\n");
    assert!(pm["files"]["lakefile.toml"].as_str().unwrap().contains("mathlib4"));
    assert!(pm["files"]["MyProofs.lean"].as_str().unwrap().contains("import Mathlib"));

    let proj_bare = k.dispatch("lean_prove", &json!({
        "operation": "export_lake_project",
        "project_name": "CoreProofs",
        "script": "theorem id_prop (P : Prop) (h : P) : P := h",
        "use_mathlib": false
    }));
    assert!(proj_bare.ok, "err: {:?}", proj_bare.error);
    let pb = proj_bare.result.unwrap();
    assert_eq!(pb["uses_mathlib"], false);
    assert!(!pb["files"]["lakefile.toml"].as_str().unwrap().contains("mathlib4"));

    // check_lean_file reads & verifies a real .lean file on disk
    let tmp_path = std::env::temp_dir().join(format!("qmath_lean_test_{}.lean", std::process::id()));
    std::fs::write(&tmp_path, "theorem file_ok (P Q : Prop) : P ∧ Q → Q ∧ P := by tauto\n").unwrap();
    let cf = k.dispatch("lean_prove", &json!({
        "operation": "check_lean_file",
        "file_path": tmp_path.to_string_lossy().to_string(),
        "engine": "both"
    }));
    let _ = std::fs::remove_file(&tmp_path);
    assert!(cf.ok, "err: {:?}", cf.error);
    let cfr = cf.result.unwrap();
    assert_eq!(cfr["builtin_valid"], true);
}
