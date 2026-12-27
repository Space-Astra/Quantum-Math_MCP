//! Trusted LCF-Style Independent Proof Certificate Checker (`check_proof`).
//!
//! Independently audits multi-step formal proofs supplied by an AI or user:
//! 1. Propositional Natural Deduction / Hilbert Proofs (verifying each inference rule:
//!    premise, modus_ponens, modus_tollens, and_intro, and_elim, or_intro, contraposition,
//!    hypothetical_syllogism, tautology, derived_entailment via DPLL SAT!)
//! 2. Formal Equational / Algebraic Chain Proofs (verifying every algebraic or calculus step
//!    with exact symbolic equivalence or exact LRA SMT!).

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::cas::expr::Expr;
use crate::cas::parser::parse_expr;
use crate::cas::simplify::{cancel, expand, full_simplify, simplify};
use crate::engines::logic::{BoolExpr, parse_bool, sat_solve_checked};
use crate::formal::{real_alg, smt_lra};
use crate::safety::{MathError, MathResult};

/// Check whether `premises => conclusion` is a valid propositional entailment (UNSAT of `premises & ~conclusion`).
fn prop_entails(premises: &[&BoolExpr], concl: &BoolExpr) -> bool {
    let mut f = BoolExpr::Not(Box::new(concl.clone()));
    for p in premises.iter().rev() {
        f = BoolExpr::And(Box::new((*p).clone()), Box::new(f));
    }
    matches!(sat_solve_checked(&f), Ok(None))
}

pub fn run_check_proof(params: &Value) -> MathResult<Value> {
    let kind = params["proof_kind"].as_str().unwrap_or("propositional").to_lowercase();
    match kind.as_str() {
        "propositional" | "natural_deduction" | "logic" => check_prop_proof(params),
        "equational" | "algebraic" => check_equational_proof(params),
        "calc" | "inequality" | "chain" => check_calc_proof(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown proof_kind '{kind}'. Supported: propositional, equational, calc, inequality."
        ))),
    }
}

fn check_prop_proof(params: &Value) -> MathResult<Value> {
    let steps_arr = params["steps"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'steps' array: [{\"id\": 1, \"formula\": \"A -> B\", \"rule\": \"premise\", \"refs\": []}].".into()))?;
    let goal_s = params["goal"].as_str();

    let mut verified_lines: HashMap<i64, BoolExpr> = HashMap::new();
    let mut audit = Vec::new();
    let mut all_ok = true;
    let mut first_fail: Option<i64> = None;

    for (idx, st) in steps_arr.iter().enumerate() {
        let id = st["id"].as_i64().unwrap_or((idx + 1) as i64);
        let form_s = st["formula"]
            .as_str()
            .ok_or_else(|| MathError::Parse(format!("Proof step #{id} missing 'formula'.")))?;
        let rule = st["rule"].as_str().unwrap_or("entails").to_lowercase();
        let refs: Vec<i64> = st["refs"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();

        let formula = parse_bool(form_s)?;
        let mut ref_exprs: Vec<&BoolExpr> = Vec::new();
        let mut missing_ref = None;
        for &r in &refs {
            if let Some(e) = verified_lines.get(&r) {
                ref_exprs.push(e);
            } else {
                missing_ref = Some(r);
                break;
            }
        }

        let (step_valid, note) = if let Some(mr) = missing_ref {
            (false, format!("References unverified or future step #{mr}."))
        } else {
            match rule.as_str() {
                "premise" | "axiom" | "given" => (true, "Accepted as stated premise/axiom.".into()),
                "tautology" => {
                    let ok = prop_entails(&[], &formula);
                    (ok, if ok { "Verified propositional tautology (negation UNSAT).".into() } else { "NOT a tautology!".into() })
                }
                "modus_ponens" | "mp" => {
                    if ref_exprs.len() != 2 {
                        (false, "Modus Ponens requires exactly 2 referenced lines (P and P -> Q).".into())
                    } else {
                        let structural = matches!(ref_exprs[0], BoolExpr::Implies(a, b) if **a == *ref_exprs[1] && **b == formula)
                            || matches!(ref_exprs[1], BoolExpr::Implies(a, b) if **a == *ref_exprs[0] && **b == formula);
                        let sound = structural || prop_entails(&ref_exprs, &formula);
                        (sound, if structural { "Exact Modus Ponens match verified.".into() } else if sound { "Semantically valid Modus Ponens.".into() } else { "Modus Ponens failed: conclusion does not follow from refs.".into() })
                    }
                }
                "modus_tollens" | "mt" | "and_intro" | "and_elim" | "or_intro" | "contraposition"
                | "hypothetical_syllogism" | "double_neg" | "de_morgan" | "resolution" | "entails" => {
                    let ok = prop_entails(&ref_exprs, &formula);
                    (ok, if ok { format!("Rule '{rule}' formally verified by DPLL refutation.") } else { format!("INVALID inference under rule '{rule}': referenced lines do NOT entail '{form_s}'.") })
                }
                other => (false, format!("Unknown inference rule '{other}'.")),
            }
        };

        if step_valid {
            verified_lines.insert(id, formula);
        } else {
            all_ok = false;
            if first_fail.is_none() {
                first_fail = Some(id);
            }
        }
        audit.push(json!({
            "id": id,
            "formula": form_s,
            "rule": rule,
            "refs": refs,
            "valid": step_valid,
            "note": note,
        }));
    }

    let goal_reached = if let Some(gs) = goal_s {
        let g = parse_bool(gs)?;
        verified_lines.values().any(|line| prop_entails(&[line], &g))
    } else {
        true
    };

    let complete = all_ok && goal_reached;
    Ok(json!({
        "status": if complete { "PROOF_VERIFIED" } else { "PROOF_REJECTED" },
        "valid": complete,
        "all_steps_sound": all_ok,
        "goal_reached": goal_reached,
        "first_invalid_step_id": first_fail,
        "audit_log": audit,
    }))
}

fn check_equational_proof(params: &Value) -> MathResult<Value> {
    let steps_arr = params["steps"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'steps' array of expression strings or {\"expr\": ..., \"rule\": ...} objects.".into()))?;
    if steps_arr.len() < 2 {
        return Err(MathError::Parse("Equational proof requires at least 2 steps.".into()));
    }

    let mut exprs: Vec<(String, Expr, String)> = Vec::new();
    for st in steps_arr {
        if let Some(s) = st.as_str() {
            exprs.push((s.to_string(), parse_expr(s)?, "exact_algebra".into()));
        } else if let Some(obj) = st.as_object() {
            let s = obj.get("expr").or_else(|| obj.get("expression")).and_then(Value::as_str)
                .ok_or_else(|| MathError::Parse("Equational step object needs 'expr'.".into()))?;
            let rule = obj.get("rule").and_then(Value::as_str).unwrap_or("exact_algebra").to_string();
            exprs.push((s.to_string(), parse_expr(s)?, rule));
        } else {
            return Err(MathError::Parse("Invalid equational proof step.".into()));
        }
    }

    let mut audit = Vec::new();
    let mut all_ok = true;
    let mut first_fail = None;

    for i in 0..(exprs.len() - 1) {
        let (ref s1, ref e1, _) = exprs[i];
        let (ref s2, ref e2, ref rule) = exprs[i + 1];
        let diff = cancel(&expand(&simplify(&Expr::sub(e1.clone(), e2.clone()))), None);
        let exact_zero = diff.is_zero();
        let (valid, method) = if exact_zero {
            (true, "exact_symbolic_zero_difference")
        } else {
            // Check exact trig expansion too
            let tdiff = simplify(&Expr::sub(
                crate::cas::simplify::trig_expand(e1),
                crate::cas::simplify::trig_expand(e2),
            ));
            if cancel(&expand(&tdiff), None).is_zero() {
                (true, "exact_trig_expansion_zero_difference")
            } else {
                (false, "symbolic_difference_nonzero")
            }
        };
        if !valid {
            all_ok = false;
            if first_fail.is_none() {
                first_fail = Some(i + 1);
            }
        }
        audit.push(json!({
            "transition": format!("Step {} -> Step {}", i, i + 1),
            "from": s1,
            "to": s2,
            "claimed_rule": rule,
            "valid": valid,
            "verification_method": method,
            "residual_difference": crate::cas::format::to_pretty(&diff),
        }));
    }

    Ok(json!({
        "status": if all_ok { "PROOF_VERIFIED" } else { "PROOF_REJECTED" },
        "valid": all_ok,
        "first_invalid_step": first_fail,
        "transitions": audit,
    }))
}

pub fn check_calc_proof(params: &Value) -> MathResult<Value> {
    let assumptions: Vec<String> = params["assumptions"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_default();

    // Accept either `steps: [{ expr, rel?, rule? }]` or alternating `chain: ["a", "<=", "b", "=", "c"]`
    let mut items: Vec<(String, String, String)> = Vec::new();
    if let Some(chain) = params["chain"].as_array() {
        if chain.len() < 3 || chain.len() % 2 == 0 {
            return Err(MathError::Parse("calc 'chain' must be [expr0, rel1, expr1, rel2, expr2, ...].".into()));
        }
        items.push((chain[0].as_str().unwrap_or("").to_string(), "".into(), "start".into()));
        let mut idx = 1;
        while idx + 1 < chain.len() {
            let rel = chain[idx].as_str().unwrap_or("=").to_string();
            let expr = chain[idx + 1].as_str().unwrap_or("").to_string();
            items.push((expr, rel, "calc_step".into()));
            idx += 2;
        }
    } else if let Some(steps) = params["steps"].as_array() {
        if steps.len() < 2 {
            return Err(MathError::Parse("calc proof requires at least 2 steps.".into()));
        }
        for (i, st) in steps.iter().enumerate() {
            let expr = st["expr"].as_str().or_else(|| st["expression"].as_str()).or_else(|| st.as_str())
                .ok_or_else(|| MathError::Parse(format!("calc step #{i} missing 'expr'.")))?
                .to_string();
            let rel = if i == 0 {
                "".into()
            } else {
                st["rel"].as_str().unwrap_or("=").to_string()
            };
            let rule = st["rule"].as_str().unwrap_or("calc_step").to_string();
            items.push((expr, rel, rule));
        }
    } else {
        return Err(MathError::Parse("Provide 'steps' or 'chain' for calc proof verification.".into()));
    }

    let mut audit = Vec::new();
    let mut all_ok = true;
    let mut first_fail: Option<usize> = None;
    let mut seen_eq_only = true;
    let mut has_strict = false;
    let mut dir: i8 = 0; // -1 for <=/<, +1 for >=/>, 0 for =

    for i in 1..items.len() {
        let (ref lhs_s, _, _) = items[i - 1];
        let (ref rhs_s, ref raw_rel, ref rule) = items[i];
        let rel = match raw_rel.trim() {
            "=" | "==" => "=",
            "<=" | "≤" => { seen_eq_only = false; if dir == 1 { dir = 99; } else { dir = -1; } "<=" }
            "<" => { seen_eq_only = false; has_strict = true; if dir == 1 { dir = 99; } else { dir = -1; } "<" }
            ">=" | "≥" => { seen_eq_only = false; if dir == -1 { dir = 99; } else { dir = 1; } ">=" }
            ">" => { seen_eq_only = false; has_strict = true; if dir == -1 { dir = 99; } else { dir = 1; } ">" }
            other => return Err(MathError::Parse(format!("Unsupported calc relation '{other}'."))),
        };

        let e1 = parse_expr(lhs_s)?;
        let e2 = parse_expr(rhs_s)?;
        let diff = Expr::sub(e1.clone(), e2.clone());
        let (valid, method) = if rel == "=" {
            let d = cancel(&expand(&simplify(&diff)), None);
            if d.is_zero() || full_simplify(&diff).is_zero() {
                (true, "exact_symbolic_equality")
            } else if cancel(&expand(&simplify(&Expr::sub(
                crate::cas::simplify::trig_expand(&e1),
                crate::cas::simplify::trig_expand(&e2),
            ))), None).is_zero() {
                (true, "exact_trig_equality")
            } else {
                let thm = format!("({lhs_s}) = ({rhs_s})");
                let ok = smt_lra::run_smt_lra_lia(&json!({ "assumptions": assumptions, "theorem": thm }), true)
                    .ok()
                    .and_then(|v| v["valid"].as_bool())
                    .unwrap_or(false);
                (ok, if ok { "smt_lra_equality" } else { "equality_unproved" })
            }
        } else {
            let thm = format!("({lhs_s}) {rel} ({rhs_s})");
            let lra_ok = smt_lra::run_smt_lra_lia(&json!({ "assumptions": assumptions, "theorem": thm }), true)
                .ok()
                .and_then(|v| v["valid"].as_bool())
                .unwrap_or(false);
            if lra_ok {
                (true, "smt_lra")
            } else {
                let ineq = format!("({lhs_s}) - ({rhs_s}) {rel} 0");
                let alg_ok = real_alg::run_prove_inequality(&json!({ "inequality": ineq }))
                    .ok()
                    .and_then(|v| v["valid"].as_bool())
                    .unwrap_or(false);
                (alg_ok, if alg_ok { "sturm_or_sos" } else { "inequality_unproved" })
            }
        };

        if !valid {
            all_ok = false;
            if first_fail.is_none() {
                first_fail = Some(i);
            }
        }
        audit.push(json!({
            "step": i,
            "transition": format!("({lhs_s}) {rel} ({rhs_s})"),
            "claimed_rule": rule,
            "valid": valid,
            "method": method,
        }));
    }

    let overall_rel = if seen_eq_only {
        "="
    } else if dir == -1 {
        if has_strict { "<" } else { "<=" }
    } else if dir == 1 {
        if has_strict { ">" } else { ">=" }
    } else {
        "mixed_non_transitive"
    };

    Ok(json!({
        "status": if all_ok { "PROOF_VERIFIED" } else { "PROOF_REJECTED" },
        "valid": all_ok,
        "overall_relation": if overall_rel == "mixed_non_transitive" {
            Value::Null
        } else {
            json!(format!("({}) {} ({})", items[0].0, overall_rel, items.last().unwrap().0))
        },
        "first_invalid_step": first_fail,
        "transitions": audit,
    }))
}
