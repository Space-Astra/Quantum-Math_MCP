//! Hoare Logic & Dijkstra Weakest Precondition (`wp`) Program Verifier.
//!
//! Verifies Hoare triples `{P} Program {Q}` (assignments, conditionals, assertions,
//! assumptions, and invariant/variant-annotated while loops for partial & total correctness)
//! by generating exact Verification Conditions (VCs) and discharging every VC with the
//! Pure-Rust Exact `BigRational` SMT Solver (`QF_LRA` / `QF_LIA`).

use std::collections::{BTreeSet, HashMap};

use serde_json::{Value, json};

use crate::cas::expr::Expr;
use crate::cas::format::to_pretty;
use crate::cas::parser::parse_expr;
use crate::cas::simplify::simplify;
use crate::formal::smt_lra::{LraOutcome, SmtFormula, format_model, parse_smt_formula, smt_check_sat};
use crate::safety::{MathError, MathResult};

#[derive(Debug, Clone)]
enum Stmt {
    Assign(String, Expr),
    Assert(String),
    Assume(String),
    #[allow(dead_code)]
    Seq(Vec<Stmt>),
    If {
        cond: String,
        then_branch: Vec<Stmt>,
        else_branch: Vec<Stmt>,
    },
    While {
        cond: String,
        invariant: String,
        variant: Option<String>,
        body: Vec<Stmt>,
    },
}

fn parse_stmts_json(val: &Value) -> MathResult<Vec<Stmt>> {
    let arr = val
        .as_array()
        .ok_or_else(|| MathError::Parse("Program 'statements' must be an array of statement objects.".into()))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let kind = item["type"]
            .as_str()
            .or_else(|| item["kind"].as_str())
            .ok_or_else(|| MathError::Parse("Each statement needs 'type' (assign, if, while, assert, assume).".into()))?
            .to_lowercase();
        match kind.as_str() {
            "assign" => {
                let var = item["var"].as_str().ok_or_else(|| MathError::Parse("assign needs 'var'.".into()))?;
                let expr_s = item["expr"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| item["expr"].to_string());
                let parsed = crate::formal::smt_lra::demote_i_e_to_syms(&parse_expr(&expr_s)?);
                out.push(Stmt::Assign(var.to_string(), parsed));
            }
            "assert" => {
                let cond = item["condition"].as_str().or_else(|| item["expr"].as_str())
                    .ok_or_else(|| MathError::Parse("assert needs 'condition'.".into()))?;
                out.push(Stmt::Assert(cond.to_string()));
            }
            "assume" => {
                let cond = item["condition"].as_str().or_else(|| item["expr"].as_str())
                    .ok_or_else(|| MathError::Parse("assume needs 'condition'.".into()))?;
                out.push(Stmt::Assume(cond.to_string()));
            }
            "if" => {
                let cond = item["condition"].as_str().ok_or_else(|| MathError::Parse("if needs 'condition'.".into()))?;
                let then_b = parse_stmts_json(&item["then"])?;
                let else_b = if item["else"].is_null() { vec![] } else { parse_stmts_json(&item["else"])? };
                out.push(Stmt::If {
                    cond: cond.to_string(),
                    then_branch: then_b,
                    else_branch: else_b,
                });
            }
            "while" => {
                let cond = item["condition"].as_str().ok_or_else(|| MathError::Parse("while needs 'condition'.".into()))?;
                let inv = item["invariant"].as_str().ok_or_else(|| MathError::Parse("while loop requires loop 'invariant'.".into()))?;
                let variant = item["variant"].as_str().map(String::from);
                let body = parse_stmts_json(&item["body"])?;
                out.push(Stmt::While {
                    cond: cond.to_string(),
                    invariant: inv.to_string(),
                    variant,
                    body,
                });
            }
            other => return Err(MathError::Parse(format!("Unknown Hoare statement type '{other}'."))),
        }
    }
    Ok(out)
}

/// Substitute `var -> repl_expr` inside a formula string containing linear constraints and boolean connectives.
fn subst_formula_str(formula: &str, var: &str, repl: &Expr) -> MathResult<String> {
    let mut map = HashMap::new();
    map.insert(var.to_string(), repl.clone());
    subst_smt_node(&parse_smt_formula(formula)?, &map)
}

fn subst_smt_node(f: &SmtFormula, map: &HashMap<String, Expr>) -> MathResult<String> {
    match f {
        SmtFormula::True => Ok("true".into()),
        SmtFormula::False => Ok("false".into()),
        SmtFormula::Not(a) => Ok(format!("~({})", subst_smt_node(a, map)?)),
        SmtFormula::And(xs) => {
            let parts: Vec<String> = xs.iter().map(|x| subst_smt_node(x, map)).collect::<MathResult<_>>()?;
            Ok(format!("({})", parts.join(" & ")))
        }
        SmtFormula::Or(xs) => {
            let parts: Vec<String> = xs.iter().map(|x| subst_smt_node(x, map)).collect::<MathResult<_>>()?;
            Ok(format!("({})", parts.join(" | ")))
        }
        SmtFormula::Implies(a, b) => Ok(format!("(({}) -> ({}))", subst_smt_node(a, map)?, subst_smt_node(b, map)?)),
        SmtFormula::Iff(a, b) => Ok(format!("(({}) <-> ({}))", subst_smt_node(a, map)?, subst_smt_node(b, map)?)),
        SmtFormula::Atom(atom) => {
            // Reconstruct linear Expr: sum c_i * x_i  OP  rhs, substitute map, simplify
            let mut terms = Vec::new();
            for (v, c) in &atom.coeffs {
                terms.push(Expr::mul(Expr::Rat(c.clone()), Expr::sym(v)));
            }
            let lhs_e = if terms.is_empty() { Expr::zero() } else { Expr::Add(terms) };
            let sub_lhs = simplify(&lhs_e.substitute(map));
            let rhs_e = Expr::Rat(atom.rhs.clone());
            Ok(format!("({} {} {})", to_pretty(&sub_lhs), atom.op.symbol(), to_pretty(&rhs_e)))
        }
    }
}

struct VerificationCondition {
    name: String,
    formula: String,
}

fn compute_wp_seq(stmts: &[Stmt], post: &str, vcs: &mut Vec<VerificationCondition>) -> MathResult<String> {
    let mut cur = post.to_string();
    for s in stmts.iter().rev() {
        cur = compute_wp(s, &cur, vcs)?;
    }
    Ok(cur)
}

fn compute_wp(stmt: &Stmt, post: &str, vcs: &mut Vec<VerificationCondition>) -> MathResult<String> {
    match stmt {
        Stmt::Assign(var, expr) => subst_formula_str(post, var, expr),
        Stmt::Assert(cond) => Ok(format!("(({cond}) & ({post}))")),
        Stmt::Assume(cond) => Ok(format!("(({cond}) -> ({post}))")),
        Stmt::Seq(list) => compute_wp_seq(list, post, vcs),
        Stmt::If { cond, then_branch, else_branch } => {
            let wp_then = compute_wp_seq(then_branch, post, vcs)?;
            let wp_else = compute_wp_seq(else_branch, post, vcs)?;
            Ok(format!("((({cond}) -> ({wp_then})) & (~({cond}) -> ({wp_else})))"))
        }
        Stmt::While { cond, invariant, variant, body } => {
            // VC 1: Loop invariant preservation: (I & B) -> wp(body, I)
            let wp_body_inv = compute_wp_seq(body, invariant, vcs)?;
            vcs.push(VerificationCondition {
                name: format!("Loop Invariant Preservation ({cond})"),
                formula: format!("((({invariant}) & ({cond})) -> ({wp_body_inv}))"),
            });
            // VC 2: Loop exit implies postcondition: (I & ~B) -> Q
            vcs.push(VerificationCondition {
                name: format!("Loop Exit -> Postcondition ({cond})"),
                formula: format!("((({invariant}) & ~({cond})) -> ({post}))"),
            });
            // Optional VC 3 & 4: Total correctness termination via ranking function V!
            if let Some(v_str) = variant {
                vcs.push(VerificationCondition {
                    name: format!("Loop Variant Non-Negative ({v_str} >= 0)"),
                    formula: format!("((({invariant}) & ({cond})) -> (({v_str}) >= 0))"),
                });
                let old_v = "__variant_old__";
                let dec_post = format!("(({v_str}) < {old_v})");
                let wp_dec = compute_wp_seq(body, &dec_post, vcs)?;
                vcs.push(VerificationCondition {
                    name: format!("Loop Variant Strictly Decreases ({v_str})"),
                    formula: format!("((({invariant}) & ({cond}) & ({old_v} == ({v_str}))) -> ({wp_dec}))"),
                });
            }
            // wp(while, Q) = I
            Ok(invariant.clone())
        }
    }
}

/// Verify a Hoare triple `{precondition} statements {postcondition}` using Weakest Preconditions + Exact SMT!
pub fn run_verify_hoare(params: &Value) -> MathResult<Value> {
    let pre = params["precondition"].as_str().unwrap_or("true");
    let post = params["postcondition"]
        .as_str()
        .ok_or_else(|| MathError::Parse("Provide 'postcondition' formula.".into()))?;
    let stmts = parse_stmts_json(&params["statements"])?;
    let mut int_vars: BTreeSet<String> = params["int_vars"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if !int_vars.is_empty() {
        int_vars.insert("__variant_old__".into());
    }

    let mut vcs = Vec::new();
    let wp_prog = compute_wp_seq(&stmts, post, &mut vcs)?;

    // Top-level VC: Precondition -> wp(Program, Postcondition)
    let mut all_vcs = vec![VerificationCondition {
        name: "Precondition -> Weakest Precondition".into(),
        formula: format!("(({pre}) -> ({wp_prog}))"),
    }];
    all_vcs.extend(vcs);

    let mut all_proved = true;
    let mut vc_reports = Vec::new();

    for vc in all_vcs {
        let parsed = parse_smt_formula(&vc.formula)?;
        let neg = SmtFormula::Not(Box::new(parsed));
        match smt_check_sat(&neg, &int_vars)? {
            LraOutcome::Unsat { explanation, .. } => {
                vc_reports.push(json!({
                    "name": vc.name,
                    "status": "PROVED",
                    "formula": vc.formula,
                    "proof": explanation,
                }));
            }
            LraOutcome::Sat(cex) => {
                all_proved = false;
                vc_reports.push(json!({
                    "name": vc.name,
                    "status": "FAILED",
                    "formula": vc.formula,
                    "counterexample_exact": format_model(&cex),
                }));
            }
        }
    }

    Ok(json!({
        "status": if all_proved { "VERIFIED" } else { "VERIFICATION_FAILED" },
        "valid": all_proved,
        "method": "hoare_weakest_precondition_exact_smt",
        "precondition": pre,
        "postcondition": post,
        "weakest_precondition": wp_prog,
        "verification_conditions": vc_reports,
    }))
}
