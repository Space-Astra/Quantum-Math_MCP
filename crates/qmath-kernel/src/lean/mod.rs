//! QuantumMath Built-in Pure-Rust Lean 4 Theorem Prover & Interactive Proof Assistant (`lean`).
//!
//! Combines:
//! - Tiny Trusted Dependent Type Theory Kernel (`kernel.rs`: CIC, `Prop`/`Type`, WHNF βδιζη, proof irrelevance)
//! - Authentic Lean 4 Parser (`parser.rs`: Unicode/ASCII terms, `def`, `axiom`, `theorem`/`lemma`/`example`, `#check`, `#eval`, `by ...`)
//! - 37 Interactive Lean 4 / Mathlib Tactics (`tactics.rs`) with `aesop` automated search & Undo support
//! - Stateful Named Proof Sessions (Pantograph / LeanDojo-style interactive REPL for AI agents!)
//! - Built-in `inductive`, `structure` (with ι-reduction projections), `Prod`/`Sum`/`Option`/`List`, `#reduce`, `#print axioms`
//! - Clean Lean 4 `.lean` Script Exporter & Optional Official `lean --stdin` Bridge (`export.rs`)

pub mod export;
pub mod kernel;
pub mod parser;
pub mod tactics;
pub mod term;

use std::collections::HashMap;
use std::path::Path;

use parking_lot::RwLock;
use serde_json::{Value, json};

use crate::lean::export::{
    ExternalLeanOpts, detect_lean_toolchain, export_proof_state_to_lean4,
    find_ancestor_lake_root, run_external_lean4_opts, scaffold_lake_project,
};
use crate::lean::kernel::LeanEnv;
use crate::lean::parser::{Decl, TheoremProof, parse_lean_script, parse_lean_script_with_meta, parse_lean_term};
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
            "auto_prove" => self.op_auto_prove(params),
            "search_lemmas" => self.op_search_lemmas(params),
            "verify_axioms" | "print_axioms" => self.op_verify_axioms(params),
            "batch_check" => self.op_batch_check(params),
            "list_theorems" | "inspect_env" => self.op_list_env(),
            "reset_env" => {
                *self.env.write() = LeanEnv::with_prelude();
                self.sessions.write().clear();
                Ok(json!({ "reset": true }))
            }
            "run_external_lean" => {
                let code = params["code"].as_str().or_else(|| params["script"].as_str());
                let file_path = params["file_path"].as_str();
                let project_dir = params["project_dir"].as_str();
                let timeout_ms = params["timeout_ms"].as_u64().unwrap_or(15_000);
                let lake_build_target = params["lake_build_target"].as_str();
                run_external_lean4_opts(ExternalLeanOpts {
                    code,
                    file_path,
                    project_dir,
                    timeout_ms,
                    lake_build_target,
                })
            }
            "lean_status" | "detect_toolchain" | "toolchain_status" => self.op_lean_status(params),
            "check_lean_file" | "verify_file" => self.op_check_lean_file(params),
            "verify_with_lean4" | "dual_verify" => self.op_verify_with_lean4(params),
            "export_lake_project" | "scaffold_lake" => self.op_export_lake_project(params),
            _ => Err(MathError::Unsupported(format!(
                "Unknown lean_prove operation '{op}'. Supported: check_script, start_proof, apply_tactic, undo_tactic, proof_state, export_lean4, check_term, eval_term, auto_prove, search_lemmas, verify_axioms, batch_check, list_theorems, reset_env, run_external_lean, lean_status, check_lean_file, verify_with_lean4, export_lake_project."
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

        let (decls, meta) = parse_lean_script_with_meta(script, &env.global_names())?;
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
                    let mut elab_binders = Vec::with_capacity(binders.len());
                    for (bn, bty) in &binders {
                        let ebty = env.elaborate_term(&elab_binders, bty);
                        elab_binders.push((bn.clone(), ebty));
                    }
                    let binders = elab_binders;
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
                Decl::Inductive { name, params: binders, ctors } => {
                    let type_ty = wrap_pi(&binders, Term::type0());
                    env.add_axiom(&name, type_ty.clone());
                    let mut ctor_names = Vec::new();
                    for (cname, cty) in ctors {
                        let full_cname = format!("{name}.{cname}");
                        let full_cty = wrap_pi(&binders, env.elaborate_term(&binders, &cty));
                        env.add_axiom(&full_cname, full_cty);
                        ctor_names.push(full_cname);
                    }
                    let rec_name = format!("{name}.rec");
                    env.add_axiom(&rec_name, Term::pi("P", Term::arrow(Term::cnst(&name), Term::prop()), Term::pi("x", Term::cnst(&name), Term::app(Term::var("P"), Term::var("x")))));
                    results.push(json!({
                        "kind": "inductive",
                        "name": name,
                        "type": type_ty.pretty(),
                        "constructors": ctor_names,
                        "status": "ACCEPTED",
                    }));
                }
                Decl::Structure { name, params: binders, fields } => {
                    let type_ty = wrap_pi(&binders, Term::type0());
                    env.add_axiom(&name, type_ty.clone());
                    let mut ret = Term::cnst(&name);
                    for (p, _) in &binders {
                        ret = Term::app(ret, Term::var(p));
                    }
                    let mut mk_ty = ret.clone();
                    for (fname, fty) in fields.iter().rev() {
                        mk_ty = Term::pi(fname, env.elaborate_term(&binders, fty), mk_ty);
                    }
                    let full_mk_ty = wrap_pi(&binders, mk_ty);
                    let mk_name = format!("{name}.mk");
                    env.add_axiom(&mk_name, full_mk_ty);
                    let mut proj_names = Vec::new();
                    for (idx, (fname, fty)) in fields.iter().enumerate() {
                        let pname = format!("{name}.{fname}");
                        let pty = wrap_pi(&binders, Term::arrow(ret.clone(), env.elaborate_term(&binders, fty)));
                        env.add_axiom(&pname, pty);
                        env.projections.insert(pname.clone(), (mk_name.clone(), idx));
                        proj_names.push(pname);
                    }
                    results.push(json!({
                        "kind": "structure",
                        "name": name,
                        "constructor": mk_name,
                        "projections": proj_names,
                        "status": "ACCEPTED",
                    }));
                }
                Decl::Reduce(t) => {
                    let elab = env.elaborate_term(&[], &t);
                    let norm = env.normalize(&elab);
                    let ty = env.infer_type(&[], &elab).ok().map(|x| x.pretty());
                    results.push(json!({ "kind": "#reduce", "term": elab.pretty(), "value": norm.pretty(), "type": ty }));
                }
                Decl::PrintAxioms(name) => {
                    if env.decls.contains_key(&name) {
                        let report = axiom_report(&env, &name);
                        results.push(json!({ "kind": "#print axioms", "name": name, "axioms_report": report }));
                    } else {
                        all_verified = false;
                        results.push(json!({ "kind": "#print axioms", "name": name, "error": "Not found in environment" }));
                    }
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

        let mut out = json!({
            "status": if all_verified { "ALL_VERIFIED" } else { "FAILED" },
            "valid": all_verified,
            "declarations": results,
        });
        if !meta.imports.is_empty()
            || !meta.opens.is_empty()
            || !meta.options.is_empty()
            || !meta.ignored_directives.is_empty()
        {
            out["preamble"] = json!({
                "imports": meta.imports,
                "opens": meta.opens,
                "options": meta.options,
                "ignored_directives": meta.ignored_directives,
            });
        }
        Ok(out)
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

    fn op_auto_prove(&self, params: &Value) -> MathResult<Value> {
        let goal_s = params["goal"]
            .as_str()
            .ok_or_else(|| MathError::Parse("Provide 'goal' proposition for auto_prove.".into()))?;
        let name = params["name"].as_str().unwrap_or("auto_theorem").to_string();
        let max_depth = params["max_depth"].as_u64().unwrap_or(4).clamp(1, 6) as usize;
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
        let mut state = ProofState::new(name, binders, goal, &env);
        let proved = crate::lean::tactics::auto_prove_goal(&env, &mut state, max_depth);
        Ok(json!({
            "status": if proved { "QED" } else { "IN_PROGRESS" },
            "proved": proved,
            "tactics": state.tactic_log,
            "certificates": state.certificates,
            "lean4_code": export_proof_state_to_lean4(&state),
            "infoview": state.format_infoview(),
        }))
    }

    fn op_search_lemmas(&self, params: &Value) -> MathResult<Value> {
        let query = params["query"]
            .as_str()
            .or_else(|| params["goal"].as_str())
            .unwrap_or("")
            .to_lowercase();
        let limit = params["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize;
        let env = self.env.read();
        let mut hits: Vec<(usize, Value)> = Vec::new();
        for (name, entry) in &env.decls {
            if name.starts_with('_') {
                continue;
            }
            let ty_s = entry.ty().pretty();
            let nl = name.to_lowercase();
            let tl = ty_s.to_lowercase();
            let score = if query.is_empty() {
                1
            } else if nl == query {
                100
            } else if nl.contains(&query) {
                50
            } else if tl.contains(&query) {
                20
            } else {
                query
                    .split_whitespace()
                    .filter(|tok| tok.len() >= 2 && (nl.contains(tok) || tl.contains(tok)))
                    .count()
            };
            if score > 0 {
                let kind = match entry {
                    crate::lean::kernel::DeclEntry::Axiom { .. } => "axiom",
                    crate::lean::kernel::DeclEntry::Def { .. } => "def",
                    crate::lean::kernel::DeclEntry::Theorem { .. } => "theorem",
                };
                hits.push((score, json!({ "name": name, "kind": kind, "type": ty_s, "score": score })));
            }
        }
        hits.sort_by_key(|a| std::cmp::Reverse(a.0));
        let results: Vec<Value> = hits.into_iter().take(limit).map(|(_, v)| v).collect();
        Ok(json!({ "query": query, "count": results.len(), "matches": results }))
    }

    fn op_verify_axioms(&self, params: &Value) -> MathResult<Value> {
        if let Some(script) = params["script"].as_str() {
            let mut tmp_env = self.env.read().clone();
            let check = self.op_check_script(&json!({ "script": script, "persist": false }))?;
            let decls = parse_lean_script(script, &tmp_env.global_names())?;
            let mut reports = Vec::new();
            for d in decls {
                if let Decl::Theorem { name, params: binders, goal, proof } = d {
                    let full_ty = wrap_pi(&binders, tmp_env.elaborate_term(&binders, &goal));
                    match proof {
                        TheoremProof::Term(p) => {
                            let elab_p = elaborate_proof_term(&tmp_env, &binders, &p, Some(&goal));
                            let full_p = wrap_lam(&binders, elab_p);
                            let _ = tmp_env.add_theorem(&name, full_ty, full_p);
                        }
                        TheoremProof::Tactics(_) => {
                            let _ = tmp_env.add_theorem(&name, full_ty.clone(), Term::app(Term::cnst("_decision_cert"), full_ty));
                        }
                    }
                    reports.push(axiom_report(&tmp_env, &name));
                }
            }
            return Ok(json!({ "script_valid": check["valid"], "reports": reports }));
        }
        let name = params["name"]
            .as_str()
            .ok_or_else(|| MathError::Parse("Provide 'name' or 'script' for verify_axioms.".into()))?;
        let env = self.env.read();
        if !env.decls.contains_key(name) {
            return Err(MathError::Eval(format!("Declaration '{name}' not found in environment.")));
        }
        Ok(axiom_report(&env, name))
    }

    fn op_batch_check(&self, params: &Value) -> MathResult<Value> {
        let items = params["items"]
            .as_array()
            .ok_or_else(|| MathError::Parse("Provide 'items' array of { id?, script? | goal? }.".into()))?;
        let mut results = Vec::new();
        let mut passed = 0usize;
        for (idx, item) in items.iter().enumerate() {
            let id = item["id"].as_str().map(String::from).unwrap_or_else(|| format!("item_{idx}"));
            let res = if item.get("script").is_some() {
                self.op_check_script(item)
            } else if item.get("goal").is_some() {
                self.op_auto_prove(item)
            } else {
                Err(MathError::Parse("Each batch_check item requires 'script' or 'goal'.".into()))
            };
            match res {
                Ok(v) => {
                    let ok = v["valid"].as_bool().or_else(|| v["proved"].as_bool()).unwrap_or(false);
                    if ok {
                        passed += 1;
                    }
                    results.push(json!({ "id": id, "ok": ok, "result": v }));
                }
                Err(e) => {
                    results.push(json!({ "id": id, "ok": false, "error": e.to_string() }));
                }
            }
        }
        Ok(json!({
            "all_verified": passed == items.len(),
            "passed": passed,
            "total": items.len(),
            "results": results,
        }))
    }

    fn op_lean_status(&self, params: &Value) -> MathResult<Value> {
        let mut status = detect_lean_toolchain(params["project_dir"].as_str());
        let decl_count = self.env.read().decls.len();
        status["builtin_kernel"] = json!({
            "ready": true,
            "tactics_count": 37,
            "prelude_declarations": decl_count,
        });
        Ok(status)
    }

    fn op_check_lean_file(&self, params: &Value) -> MathResult<Value> {
        let file_path = params["file_path"]
            .as_str()
            .ok_or_else(|| MathError::Parse("Provide 'file_path' pointing to a .lean file.".into()))?;
        let path = Path::new(file_path);
        let meta = std::fs::metadata(path)
            .map_err(|e| MathError::Eval(format!("Cannot access Lean file '{file_path}': {e}")))?;
        if !meta.is_file() {
            return Err(MathError::Parse(format!("Path '{file_path}' is not a regular file.")));
        }
        if meta.len() > 1_048_576 {
            return Err(MathError::Safety("Lean file exceeds 1 MiB limit.".into()));
        }
        let detected_proj = params["project_dir"]
            .as_str()
            .map(String::from)
            .or_else(|| find_ancestor_lake_root(path).map(|p| p.display().to_string()));
        let engine = params["engine"].as_str().unwrap_or("auto").to_lowercase();
        let timeout_ms = params["timeout_ms"].as_u64().unwrap_or(15_000);

        let builtin = if engine != "external" {
            let content = std::fs::read_to_string(path)
                .map_err(|e| MathError::Eval(format!("Failed reading '{file_path}': {e}")))?;
            Some(self.op_check_script(&json!({ "script": content, "persist": false }))?)
        } else {
            None
        };

        let external = if engine != "builtin" {
            Some(run_external_lean4_opts(ExternalLeanOpts {
                file_path: Some(file_path),
                project_dir: detected_proj.as_deref(),
                timeout_ms,
                ..Default::default()
            })?)
        } else {
            None
        };

        let builtin_valid = builtin.as_ref().and_then(|v| v["valid"].as_bool());
        let ext_avail = external
            .as_ref()
            .and_then(|v| v["external_lean_available"].as_bool())
            .unwrap_or(false);
        let ext_verified = external.as_ref().and_then(|v| v["verified"].as_bool());
        let dual_verified = matches!((builtin_valid, ext_verified), (Some(true), Some(true)));

        Ok(json!({
            "file_path": file_path,
            "detected_project_dir": detected_proj,
            "engine": engine,
            "builtin_valid": builtin_valid,
            "external_lean_available": ext_avail,
            "external_verified": ext_verified,
            "dual_verified": dual_verified,
            "builtin": builtin,
            "external": external,
        }))
    }

    fn op_verify_with_lean4(&self, params: &Value) -> MathResult<Value> {
        let project_dir = params["project_dir"].as_str();
        let timeout_ms = params["timeout_ms"].as_u64().unwrap_or(15_000);
        let require_external = params["require_external"].as_bool().unwrap_or(false);

        let (code, builtin_valid, builtin_report): (String, bool, Value) =
            if let Some(s) = params["script"].as_str().or_else(|| params["code"].as_str()) {
                let res = self.op_check_script(&json!({ "script": s, "persist": false }))?;
                let ok = res["valid"].as_bool().unwrap_or(false);
                (s.to_string(), ok, res)
            } else {
                let session = params["proof_session"].as_str().unwrap_or("default");
                let sessions = self.sessions.read();
                let state = sessions.get(session).ok_or_else(|| {
                    MathError::Session(format!(
                        "No active proof session '{session}'. Provide 'script'/'code' or call start_proof first."
                    ))
                })?;
                let exported = export_proof_state_to_lean4(state);
                let ok = state.is_complete() && !state.used_sorry;
                (exported, ok, state.to_json())
            };

        let external = run_external_lean4_opts(ExternalLeanOpts {
            code: Some(&code),
            project_dir,
            timeout_ms,
            ..Default::default()
        })?;
        let ext_avail = external["external_lean_available"].as_bool().unwrap_or(false);
        let ext_verified = ext_avail && external["verified"].as_bool().unwrap_or(false);

        let agreement = if !ext_avail {
            "EXTERNAL_UNAVAILABLE"
        } else if builtin_valid && ext_verified {
            "AGREE_VALID"
        } else if !builtin_valid && !ext_verified {
            "AGREE_INVALID"
        } else {
            "DISAGREE"
        };
        let dual_verified = builtin_valid && ext_verified;
        let status = if require_external && !ext_avail {
            "EXTERNAL_LEAN_UNAVAILABLE"
        } else if dual_verified {
            "DUAL_VERIFIED"
        } else if !ext_avail && builtin_valid {
            "BUILTIN_VERIFIED_ONLY"
        } else {
            agreement
        };

        Ok(json!({
            "status": status,
            "agreement": agreement,
            "builtin_valid": builtin_valid,
            "external_lean_available": ext_avail,
            "external_verified": ext_avail.then_some(ext_verified),
            "dual_verified": dual_verified,
            "lean4_code": code,
            "builtin": builtin_report,
            "external": external,
        }))
    }

    fn op_export_lake_project(&self, params: &Value) -> MathResult<Value> {
        let project_name = params["project_name"].as_str().unwrap_or("QuantumProofs");
        let lean_version = params["lean_version"].as_str();
        let use_mathlib = params["use_mathlib"].as_bool();
        let output_dir = params["output_dir"].as_str();

        let code = if let Some(s) = params["script"].as_str().or_else(|| params["code"].as_str()) {
            s.to_string()
        } else {
            let session = params["proof_session"].as_str().unwrap_or("default");
            let sessions = self.sessions.read();
            let state = sessions.get(session).ok_or_else(|| {
                MathError::Session(format!(
                    "No active proof session '{session}'. Provide 'script'/'code' or call start_proof first."
                ))
            })?;
            export_proof_state_to_lean4(state)
        };

        scaffold_lake_project(project_name, &code, lean_version, use_mathlib, output_dir)
    }
}

fn axiom_report(env: &LeanEnv, name: &str) -> Value {
    let axioms: Vec<String> = env.collect_axioms(name).into_iter().collect();
    let uses_sorry = axioms.iter().any(|a| a == "sorryAx");
    let uses_classical = axioms.iter().any(|a| a == "Classical.em" || a == "propext" || a == "funext");
    let uses_decision_cert = axioms.iter().any(|a| a == "_decision_cert");
    let standard = [
        "Nat", "Int", "Real", "Bool", "Bool.true", "Bool.false",
        "True", "True.intro", "False", "False.elim", "Not", "And", "And.intro", "And.left", "And.right",
        "Or", "Or.inl", "Or.inr", "Or.elim", "Iff", "Iff.intro", "Iff.mp", "Iff.mpr",
        "Exists", "Exists.intro", "Eq", "Ne", "Eq.refl", "Eq.symm", "Eq.trans", "Eq.subst",
        "Nat.zero", "Nat.succ", "Nat.rec", "Add", "Sub", "Mul", "Div", "Pow", "Neg",
        "LT", "LE", "GT", "GE", "Nat.add", "Nat.sub", "Nat.mul", "Nat.pow", "Nat.div", "Nat.mod", "Nat.gcd",
        "Prod", "Prod.mk", "Prod.fst", "Prod.snd", "Sum", "Sum.inl", "Sum.inr", "Sum.elim",
        "Option", "Option.none", "Option.some", "List", "List.nil", "List.cons", "List.length", "List.append",
        "ite", "Bool.not", "Bool.and", "Bool.or", "Nat.beq", "Nat.ble",
        "Classical.em", "funext", "propext", "congrArg", "_decision_cert",
    ];
    let custom_axioms: Vec<String> = axioms.iter().filter(|a| !standard.contains(&a.as_str())).cloned().collect();
    json!({
        "name": name,
        "axioms": axioms,
        "uses_sorry": uses_sorry,
        "uses_classical": uses_classical,
        "uses_decision_cert": uses_decision_cert,
        "custom_axioms": custom_axioms,
        "clean_kernel_proof": !uses_sorry && !uses_decision_cert && custom_axioms.is_empty(),
    })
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
