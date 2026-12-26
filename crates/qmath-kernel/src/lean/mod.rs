//! QuantumMath Built-in Pure-Rust Lean 4 Theorem Prover & Interactive Proof Assistant (`lean`).
//!
//! Combines:
//! - Tiny Trusted Dependent Type Theory Kernel (`kernel.rs`: CIC, `Prop`/`Type`, WHNF βδιζη, proof irrelevance)
//! - Authentic Lean 4 Parser (`parser.rs`: Unicode/ASCII terms, `def`, `axiom`, `theorem`/`lemma`/`example`, `#check`, `#eval`, `by ...`)
//! - 22 Interactive Lean 4 / Mathlib Tactics (`tactics.rs`) with Undo/Tree-Search support
//! - Stateful Named Proof Sessions (Pantograph / LeanDojo-style interactive REPL for AI agents!)
//! - Clean Lean 4 `.lean` Script Exporter & Optional Official `lean --stdin` Bridge (`export.rs`)

pub mod export;
pub mod kernel;
pub mod parser;
pub mod tactics;
pub mod term;

use std::collections::HashMap;

use parking_lot::RwLock;
use serde_json::{Value, json};

use crate::lean::export::{export_proof_state_to_lean4, run_external_lean4};
use crate::lean::kernel::LeanEnv;
use crate::lean::parser::{Decl, TheoremProof, parse_lean_script, parse_lean_term};
use crate::lean::tactics::{ProofState, elaborate_proof_term};
use crate::lean::term::Term;
use crate::safety::{MathError, MathResult};

/// Stateful Lean 4 Interactive Prover Manager (thread-safe across MCP tool calls).
pub struct LeanProverManager {
    env: RwLock<LeanEnv>,
    sessions: RwLock<HashMap<String, ProofState>>,
}

impl Default for LeanProverManager {
    fn default() -> Self {
        Self::new()
    }
}

impl LeanProverManager {
    pub fn new() -> Self {
        Self {
            env: RwLock::new(LeanEnv::with_prelude()),
            sessions: RwLock::new(HashMap::new()),
        }
    }

    pub fn dispatch(&self, op: &str, params: &Value) -> MathResult<Value> {
        match op.to_lowercase().as_str() {
            "check_script" | "verify_script" => self.op_check_script(params),
            "start_proof" => self.op_start_proof(params),
            "apply_tactic" | "tactic" => self.op_apply_tactic(params),
            "undo_tactic" | "undo" => self.op_undo_tactic(params),
            "proof_state" | "goals" => self.op_proof_state(params),
            "export_lean4" => self.op_export_lean4(params),
            "check_term" | "infer_type" => self.op_check_term(params),
            "eval_term" => self.op_eval_term(params),
            "list_theorems" | "inspect_env" => self.op_list_env(),
            "reset_env" => {
                *self.env.write() = LeanEnv::with_prelude();
                self.sessions.write().clear();
                Ok(json!({ "reset": true }))
            }
            "run_external_lean" => {
                let code = params["code"]
                    .as_str()
                    .or_else(|| params["script"].as_str())
                    .ok_or_else(|| MathError::Parse("Provide Lean 4 'code' string.".into()))?;
                run_external_lean4(code)
            }
            _ => Err(MathError::Unsupported(format!(
                "Unknown lean_prove operation '{op}'. Supported: check_script, start_proof, apply_tactic, undo_tactic, proof_state, export_lean4, check_term, eval_term, list_theorems, reset_env, run_external_lean."
            ))),
        }
    }

    fn op_check_script(&self, params: &Value) -> MathResult<Value> {
        let script = params["script"]
            .as_str()
            .or_else(|| params["code"].as_str())
            .ok_or_else(|| MathError::Parse("Provide Lean 4 'script' string.".into()))?;
        let persist = params["persist"].as_bool().unwrap_or(false);

        let mut env = if persist {
            self.env.read().clone()
        } else {
            LeanEnv::with_prelude()
        };

        let decls = parse_lean_script(script, &env.global_names())?;
        let mut results = Vec::new();
        let mut all_verified = true;

        for decl in decls {
            match decl {
                Decl::Axiom { name, params: binders, ty } => {
                    let full_ty = wrap_pi(&binders, env.elaborate_term(&binders, &ty));
                    let _ = env.infer_type(&[], &full_ty)?;
                    env.add_axiom(&name, full_ty.clone());
                    results.push(json!({ "kind": "axiom", "name": name, "type": full_ty.pretty(), "status": "ACCEPTED" }));
                }
                Decl::Def { name, params: binders, ret_ty, body } => {
                    let full_ty = wrap_pi(&binders, env.elaborate_term(&binders, &ret_ty));
                    let full_val = wrap_lam(&binders, env.elaborate_term(&binders, &body));
                    env.add_def(&name, full_ty.clone(), full_val.clone())?;
                    results.push(json!({ "kind": "def", "name": name, "type": full_ty.pretty(), "status": "TYPE_CHECKED" }));
                }
                Decl::Theorem { name, params: binders, goal, proof } => {
                    let elab_goal = env.elaborate_term(&binders, &goal);
                    let full_ty = wrap_pi(&binders, elab_goal.clone());
                    match proof {
                        TheoremProof::Term(raw_p) => {
                            let elab_p = elaborate_proof_term(&env, &binders, &raw_p, Some(&elab_goal));
                            let full_p = wrap_lam(&binders, elab_p);
                            match env.add_theorem(&name, full_ty.clone(), full_p.clone()) {
                                Ok(()) => {
                                    results.push(json!({
                                        "kind": "theorem",
                                        "name": name,
                                        "type": full_ty.pretty(),
                                        "status": "QED",
                                        "verified_by": "dependent_type_kernel",
                                        "proof_term": full_p.pretty(),
                                    }));
                                }
                                Err(e) => {
                                    all_verified = false;
                                    results.push(json!({
                                        "kind": "theorem",
                                        "name": name,
                                        "type": full_ty.pretty(),
                                        "status": "TYPE_ERROR",
                                        "error": e.to_string(),
                                    }));
                                }
                            }
                        }
                        TheoremProof::Tactics(tacs) => {
                            let mut state = ProofState::new(name.clone(), binders.clone(), elab_goal, &env);
                            let mut failed_at: Option<(usize, String, String)> = None;
                            for (idx, tac) in tacs.iter().enumerate() {
                                if let Err(e) = state.apply_tactic(&env, tac) {
                                    failed_at = Some((idx + 1, tac.clone(), e.to_string()));
                                    break;
                                }
                            }
                            if failed_at.is_none() && state.is_complete() && !state.used_sorry {
                                if name != "_example" {
                                    // Record proved theorem in environment so subsequent theorems can use it!
                                    let cert = Term::app(Term::cnst("_decision_cert"), full_ty.clone());
                                    let _ = env.add_theorem(&name, full_ty.clone(), cert);
                                }
                                results.push(json!({
                                    "kind": "theorem",
                                    "name": name,
                                    "type": full_ty.pretty(),
                                    "status": "QED",
                                    "tactics_executed": tacs.len(),
                                    "certificates": state.certificates,
                                    "lean4_code": export_proof_state_to_lean4(&state),
                                }));
                            } else {
                                all_verified = false;
                                results.push(json!({
                                    "kind": "theorem",
                                    "name": name,
                                    "type": full_ty.pretty(),
                                    "status": if failed_at.is_some() { "TACTIC_ERROR" } else { state.status() },
                                    "failed_tactic": failed_at.map(|(step, t, err)| json!({ "step": step, "tactic": t, "error": err })),
                                    "remaining_goals": state.goals.len(),
                                    "infoview": state.format_infoview(),
                                }));
                            }
                        }
                    }
                }
                Decl::Check(t) => {
                    let elab = env.elaborate_term(&[], &t);
                    let ty = env.infer_type(&[], &elab)?;
                    results.push(json!({ "kind": "#check", "term": elab.pretty(), "type": ty.pretty() }));
                }
                Decl::Eval(t) => {
                    let elab = env.elaborate_term(&[], &t);
                    let norm = env.normalize(&elab);
                    let ty = env.infer_type(&[], &elab).ok().map(|x| x.pretty());
                    results.push(json!({ "kind": "#eval", "term": elab.pretty(), "value": norm.pretty(), "type": ty }));
                }
                Decl::Print(name) => {
                    if let Some(entry) = env.decls.get(&name) {
                        results.push(json!({ "kind": "#print", "name": name, "type": entry.ty().pretty() }));
                    } else {
                        all_verified = false;
                        results.push(json!({ "kind": "#print", "name": name, "error": "Not found in environment" }));
                    }
                }
            }
        }

        if persist && all_verified {
            *self.env.write() = env;
        }

        Ok(json!({
            "status": if all_verified { "ALL_VERIFIED" } else { "FAILED" },
            "valid": all_verified,
            "declarations": results,
        }))
    }

    fn op_start_proof(&self, params: &Value) -> MathResult<Value> {
        let session = params["proof_session"].as_str().unwrap_or("default").to_string();
        let name = params["name"].as_str().unwrap_or("my_theorem").to_string();
        let goal_s = params["goal"]
            .as_str()
            .ok_or_else(|| MathError::Parse("Provide 'goal' proposition e.g. '∀ (P Q : Prop), P ∧ Q → Q ∧ P'.".into()))?;
        let env = self.env.read();
        let mut binders = Vec::new();
        if let Some(h_arr) = params["hypotheses"].as_array() {
            for h in h_arr {
                let hn = h["name"].as_str().ok_or_else(|| MathError::Parse("Hypothesis needs 'name'.".into()))?;
                let ht = h["type"].as_str().ok_or_else(|| MathError::Parse("Hypothesis needs 'type'.".into()))?;
                let locals: Vec<String> = binders.iter().map(|(n, _): &(String, Term)| n.clone()).collect();
                let ty = env.elaborate_term(&binders, &parse_lean_term(ht, &locals, &env.global_names())?);
                binders.push((hn.to_string(), ty));
            }
        }
        let locals: Vec<String> = binders.iter().map(|(n, _)| n.clone()).collect();
        let goal = parse_lean_term(goal_s, &locals, &env.global_names())?;
        let state = ProofState::new(name, binders, goal, &env);
        let resp = state.to_json();
        self.sessions.write().insert(session.clone(), state);
        Ok(json!({ "proof_session": session, "state": resp }))
    }

    fn op_apply_tactic(&self, params: &Value) -> MathResult<Value> {
        let session = params["proof_session"].as_str().unwrap_or("default");
        let tacs: Vec<String> = if let Some(arr) = params["tactics"].as_array() {
            arr.iter().filter_map(|v| v.as_str().map(String::from)).collect()
        } else if let Some(s) = params["tactic"].as_str() {
            crate::lean::parser::split_tactics(s)
        } else {
            return Err(MathError::Parse("Provide 'tactic' string or 'tactics' array.".into()));
        };

        let env = self.env.read();
        let mut sessions = self.sessions.write();
        let state = sessions
            .get_mut(session)
            .ok_or_else(|| MathError::Session(format!("No active proof session '{session}'. Call start_proof first.")))?;

        for t in &tacs {
            state.apply_tactic(&env, t)?;
        }
        let mut out = state.to_json();
        if state.is_complete() && !state.used_sorry {
            out["lean4_code"] = json!(export_proof_state_to_lean4(state));
        }
        Ok(json!({ "proof_session": session, "applied": tacs, "state": out }))
    }

    fn op_undo_tactic(&self, params: &Value) -> MathResult<Value> {
        let session = params["proof_session"].as_str().unwrap_or("default");
        let mut sessions = self.sessions.write();
        let state = sessions
            .get_mut(session)
            .ok_or_else(|| MathError::Session(format!("No active proof session '{session}'.")))?;
        state.undo()?;
        Ok(json!({ "proof_session": session, "state": state.to_json() }))
    }

    fn op_proof_state(&self, params: &Value) -> MathResult<Value> {
        let session = params["proof_session"].as_str().unwrap_or("default");
        let sessions = self.sessions.read();
        let state = sessions
            .get(session)
            .ok_or_else(|| MathError::Session(format!("No active proof session '{session}'.")))?;
        Ok(json!({ "proof_session": session, "state": state.to_json() }))
    }

    fn op_export_lean4(&self, params: &Value) -> MathResult<Value> {
        let session = params["proof_session"].as_str().unwrap_or("default");
        let sessions = self.sessions.read();
        let state = sessions
            .get(session)
            .ok_or_else(|| MathError::Session(format!("No active proof session '{session}'.")))?;
        let code = export_proof_state_to_lean4(state);
        Ok(json!({
            "proof_session": session,
            "status": state.status(),
            "lean4_code": code,
        }))
    }

    fn op_check_term(&self, params: &Value) -> MathResult<Value> {
        let term_s = params["term"].as_str().ok_or_else(|| MathError::Parse("Provide 'term'.".into()))?;
        let env = self.env.read();
        let t = env.elaborate_term(&[], &parse_lean_term(term_s, &[], &env.global_names())?);
        let ty = env.infer_type(&[], &t)?;
        Ok(json!({ "term": t.pretty(), "type": ty.pretty() }))
    }

    fn op_eval_term(&self, params: &Value) -> MathResult<Value> {
        let term_s = params["term"].as_str().ok_or_else(|| MathError::Parse("Provide 'term'.".into()))?;
        let env = self.env.read();
        let t = env.elaborate_term(&[], &parse_lean_term(term_s, &[], &env.global_names())?);
        let norm = env.normalize(&t);
        let ty = env.infer_type(&[], &t).ok().map(|x| x.pretty());
        Ok(json!({ "term": t.pretty(), "normalized": norm.pretty(), "type": ty }))
    }

    fn op_list_env(&self) -> MathResult<Value> {
        let env = self.env.read();
        let entries: Vec<Value> = env
            .decls
            .iter()
            .filter(|(k, _)| !k.starts_with('_'))
            .map(|(k, v)| json!({ "name": k, "type": v.ty().pretty() }))
            .collect();
        Ok(json!({ "count": entries.len(), "declarations": entries }))
    }
}

fn wrap_pi(binders: &[(String, Term)], mut body: Term) -> Term {
    for (p, ty) in binders.iter().rev() {
        body = Term::pi(p.clone(), ty.clone(), body);
    }
    body
}

fn wrap_lam(binders: &[(String, Term)], mut body: Term) -> Term {
    for (p, ty) in binders.iter().rev() {
        body = Term::lam(p.clone(), ty.clone(), body);
    }
    body
}
