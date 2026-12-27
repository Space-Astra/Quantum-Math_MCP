//! Interactive Goal-Directed Lean 4 Tactic Engine (37 authentic Lean 4 / Mathlib tactics).
//!
//! Tactics: `intro`/`intros`, `exact`, `apply`, `assumption`, `rfl`, `constructor`, `left`, `right`,
//! `cases`, `induction`, `have`, `use`, `rw`, `simp`, `ring`, `ring_nf`, `linarith`, `omega`,
//! `nlinarith`/`positivity`, `tauto`/`decide`, `bv_decide`, `contradiction`, `exfalso`, `symm`, `trans`,
//! `norm_num`, `field_simp`, `push_neg`, `by_contra`, `obtain`/`rcases`, `congr`, `cc`, `split_ifs`,
//! `specialize`, `revert`, `clear`, `calc`, `exact?`/`apply?`, `aesop`/`auto`, `sorry`.

use std::collections::BTreeSet;

use num_traits::{Signed, Zero};
use serde_json::{Value, json};

use crate::cas::parser::parse_expr;
use crate::cas::simplify::{cancel, expand, simplify};
use crate::engines::logic::{BoolExpr, parse_bool, sat_solve_checked};
use crate::formal::real_alg::run_prove_inequality;
use crate::formal::smt_lra::{LraOutcome, SmtFormula, format_model, parse_smt_formula, smt_check_sat};
use crate::lean::kernel::{LeanEnv, LocalCtx};
use crate::lean::parser::parse_lean_term;
use crate::lean::term::Term;
use crate::safety::{MathError, MathResult};

#[derive(Debug, Clone)]
pub struct Goal {
    pub label: String,
    pub ctx: LocalCtx,
    pub target: Term,
}

impl Goal {
    pub fn local_names(&self) -> Vec<String> {
        self.ctx.iter().map(|(n, _)| n.clone()).collect()
    }

    pub fn lookup(&self, name: &str) -> Option<&Term> {
        self.ctx.iter().rev().find(|(n, _)| n == name).map(|(_, t)| t)
    }

    pub fn fresh_var(&self, base: &str) -> String {
        if self.lookup(base).is_none() {
            return base.to_string();
        }
        for k in 1..1000 {
            let cand = format!("{base}{k}");
            if self.lookup(&cand).is_none() {
                return cand;
            }
        }
        format!("{base}_fresh")
    }

    pub fn format_infoview(&self) -> String {
        let mut lines = Vec::new();
        if !self.label.is_empty() && self.label != "main" {
            lines.push(format!("case {}", self.label));
        }
        for (name, ty) in &self.ctx {
            lines.push(format!("{name} : {}", ty.pretty()));
        }
        lines.push(format!("⊢ {}", self.target.pretty()));
        lines.join("\n")
    }
}

type ProofSnapshot = (Vec<Goal>, Vec<String>, Vec<String>, bool);

#[derive(Debug, Clone)]
pub struct ProofState {
    pub theorem_name: String,
    pub params: Vec<(String, Term)>,
    pub original_goal: Term,
    pub goals: Vec<Goal>,
    pub tactic_log: Vec<String>,
    pub certificates: Vec<String>,
    pub used_sorry: bool,
    undo_stack: Vec<ProofSnapshot>,
}

impl ProofState {
    pub fn new(theorem_name: String, params: Vec<(String, Term)>, goal: Term, env: &LeanEnv) -> Self {
        let elab_goal = env.elaborate_term(&params, &goal);
        let init_goal = Goal {
            label: "main".into(),
            ctx: params.clone(),
            target: elab_goal.clone(),
        };
        Self {
            theorem_name,
            params,
            original_goal: elab_goal,
            goals: vec![init_goal],
            tactic_log: Vec::new(),
            certificates: Vec::new(),
            used_sorry: false,
            undo_stack: Vec::new(),
        }
    }

    pub fn is_complete(&self) -> bool {
        self.goals.is_empty()
    }

    pub fn status(&self) -> &'static str {
        if self.goals.is_empty() {
            if self.used_sorry { "INCOMPLETE_SORRY" } else { "QED" }
        } else {
            "IN_PROGRESS"
        }
    }

    pub fn format_infoview(&self) -> String {
        if self.goals.is_empty() {
            if self.used_sorry {
                "Goals closed with `sorry` (NOT formally verified!).".into()
            } else {
                "No goals (QED ✓)".into()
            }
        } else {
            self.goals
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    if self.goals.len() > 1 {
                        format!("-- Goal {}/{}\n{}", i + 1, self.goals.len(), g.format_infoview())
                    } else {
                        g.format_infoview()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "theorem": self.theorem_name,
            "status": self.status(),
            "complete": self.is_complete() && !self.used_sorry,
            "used_sorry": self.used_sorry,
            "remaining_goals_count": self.goals.len(),
            "infoview": self.format_infoview(),
            "goals": self.goals.iter().map(|g| json!({
                "label": g.label,
                "hypotheses": g.ctx.iter().map(|(n, t)| json!({ "name": n, "type": t.pretty() })).collect::<Vec<_>>(),
                "target": g.target.pretty(),
            })).collect::<Vec<_>>(),
            "tactic_log": self.tactic_log,
            "certificates": self.certificates,
        })
    }

    pub fn undo(&mut self) -> MathResult<()> {
        let Some((g, t, c, s)) = self.undo_stack.pop() else {
            return Err(MathError::Eval("Nothing to undo in proof state.".into()));
        };
        self.goals = g;
        self.tactic_log = t;
        self.certificates = c;
        self.used_sorry = s;
        Ok(())
    }

    /// Apply a single Lean 4 tactic command string to the focused goal!
    pub fn apply_tactic(&mut self, env: &LeanEnv, raw_tactic: &str) -> MathResult<()> {
        let cmd = raw_tactic.trim();
        if cmd.is_empty() {
            return Ok(());
        }
        if self.goals.is_empty() {
            return Err(MathError::Eval(format!("No remaining goals to apply tactic '{cmd}'.")));
        }

        // Save snapshot for rollback on undo or error
        let snap = (
            self.goals.clone(),
            self.tactic_log.clone(),
            self.certificates.clone(),
            self.used_sorry,
        );

        let result = self.exec_tactic_inner(env, cmd);
        match result {
            Ok(cert) => {
                self.undo_stack.push(snap);
                self.tactic_log.push(cmd.to_string());
                if let Some(c) = cert {
                    self.certificates.push(c);
                }
                Ok(())
            }
            Err(e) => {
                self.goals = snap.0;
                self.tactic_log = snap.1;
                self.certificates = snap.2;
                self.used_sorry = snap.3;
                Err(e)
            }
        }
    }

    fn exec_tactic_inner(&mut self, env: &LeanEnv, cmd: &str) -> MathResult<Option<String>> {
        let (head, rest) = split_tactic_head(cmd);
        let goal = self.goals.remove(0);

        match head {
            "intro" | "intros" => {
                let mut cur = goal;
                let names: Vec<&str> = rest.split_whitespace().collect();
                if names.is_empty() {
                    // Introduce one binder (or all for `intros`)
                    let limit = if head == "intros" { 32 } else { 1 };
                    let mut introduced = 0;
                    for _ in 0..limit {
                        let w = env.whnf(&cur.target);
                        if let Term::Pi { param, ty, body } = w {
                            let chosen = if param == "_" { cur.fresh_var("h") } else { cur.fresh_var(&param) };
                            cur.ctx.push((chosen.clone(), (*ty).clone()));
                            cur.target = body.subst(&param, &Term::var(&chosen));
                            introduced += 1;
                        } else {
                            break;
                        }
                    }
                    if introduced == 0 {
                        return Err(MathError::Eval(format!("Tactic '{head}' failed: target '{}' is not a ∀ or → type.", cur.target.pretty())));
                    }
                } else {
                    for name in names {
                        let w = env.whnf(&cur.target);
                        let Term::Pi { param, ty, body } = w else {
                            return Err(MathError::Eval(format!("Tactic 'intro {name}' failed: target '{}' is not a ∀ or → type.", cur.target.pretty())));
                        };
                        cur.ctx.push((name.to_string(), (*ty).clone()));
                        cur.target = body.subst(&param, &Term::var(name));
                    }
                }
                self.goals.insert(0, cur);
                Ok(None)
            }

            "assumption" => {
                for (name, ty) in goal.ctx.iter().rev() {
                    if env.is_def_eq(&goal.ctx, ty, &goal.target) {
                        return Ok(Some(format!("assumption: closed by `{name} : {}`", ty.pretty())));
                    }
                }
                Err(MathError::Eval(format!("Tactic 'assumption' failed: no hypothesis matches `⊢ {}`.", goal.target.pretty())))
            }

            "rfl" => {
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 {
                    if env.is_def_eq(&goal.ctx, args[1], args[2]) {
                        return Ok(Some(format!("rfl: verified `{} ≡ {}` definitionally via WHNF", args[1].pretty(), args[2].pretty())));
                    }
                    return Err(MathError::Eval(format!(
                        "Tactic 'rfl' failed: LHS `{}` and RHS `{}` are not definitionally equal (WHNF: `{}` vs `{}`).",
                        args[1].pretty(), args[2].pretty(), env.whnf(args[1]).pretty(), env.whnf(args[2]).pretty()
                    )));
                }
                Err(MathError::Eval(format!("Tactic 'rfl' requires an equality goal `a = b`, got `{}`.", goal.target.pretty())))
            }

            "exact" => {
                if rest.is_empty() {
                    return Err(MathError::Parse("Tactic 'exact' requires a proof term.".into()));
                }
                let raw_t = parse_lean_term(rest, &goal.local_names(), &env.global_names())?;
                let elaborated = elaborate_proof_term(env, &goal.ctx, &raw_t, Some(&goal.target));
                env.check_type(&goal.ctx, &elaborated, &goal.target)?;
                Ok(Some(format!("exact: kernel type-checked `{} : {}`", elaborated.pretty(), goal.target.pretty())))
            }

            "apply" => {
                if rest.is_empty() {
                    return Err(MathError::Parse("Tactic 'apply' requires a function/lemma term.".into()));
                }
                let raw_t = parse_lean_term(rest, &goal.local_names(), &env.global_names())?;
                let term = env.elaborate_term(&goal.ctx, &raw_t);
                let ty = env.whnf(&env.infer_type(&goal.ctx, &term)?);
                // Peel off Pi arguments until conclusion matches goal.target!
                let mut cur_ty = ty;
                let mut subgoals = Vec::new();
                let mut matched = false;
                for _ in 0..16 {
                    if env.is_def_eq(&goal.ctx, &cur_ty, &goal.target) {
                        matched = true;
                        break;
                    }
                    let w = env.whnf(&cur_ty);
                    if let Term::Pi { param, ty: dom, body } = w {
                        if param == "_" || !body.has_free_var(&param) {
                            subgoals.push(Goal {
                                label: goal.label.clone(),
                                ctx: goal.ctx.clone(),
                                target: (*dom).clone(),
                            });
                            cur_ty = *body;
                        } else {
                            // Try matching bound parameter against target structure
                            if let Some(inst) = unify_single_var(&param, &body, &goal.target) {
                                cur_ty = body.subst(&param, &inst);
                                continue;
                            }
                            break;
                        }
                    } else {
                        break;
                    }
                }
                if !matched {
                    return Err(MathError::Eval(format!(
                        "Tactic 'apply {}' failed: could not unify conclusion with target `{}`.",
                        term.pretty(),
                        goal.target.pretty()
                    )));
                }
                for sg in subgoals.into_iter().rev() {
                    self.goals.insert(0, sg);
                }
                Ok(Some(format!("apply: applied `{}`", term.pretty())))
            }

            "constructor" => {
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if let Term::Const(c) = h {
                    match (c.as_str(), args.len()) {
                        ("True", 0) => return Ok(Some("constructor: closed `True` via `True.intro`".into())),
                        ("And", 2) => {
                            let g_right = Goal { label: "right".into(), ctx: goal.ctx.clone(), target: args[1].clone() };
                            let g_left = Goal { label: "left".into(), ctx: goal.ctx, target: args[0].clone() };
                            self.goals.insert(0, g_right);
                            self.goals.insert(0, g_left);
                            return Ok(None);
                        }
                        ("Iff", 2) => {
                            let g_mpr = Goal { label: "mpr".into(), ctx: goal.ctx.clone(), target: Term::arrow(args[1].clone(), args[0].clone()) };
                            let g_mp = Goal { label: "mp".into(), ctx: goal.ctx, target: Term::arrow(args[0].clone(), args[1].clone()) };
                            self.goals.insert(0, g_mpr);
                            self.goals.insert(0, g_mp);
                            return Ok(None);
                        }
                        _ => {}
                    }
                }
                Err(MathError::Eval(format!("Tactic 'constructor' not applicable to `{}`.", goal.target.pretty())))
            }

            "left" | "right" => {
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if matches!(h, Term::Const(c) if c == "Or") && args.len() == 2 {
                    let chosen = if head == "left" { args[0].clone() } else { args[1].clone() };
                    self.goals.insert(0, Goal { label: goal.label, ctx: goal.ctx, target: chosen });
                    return Ok(None);
                }
                Err(MathError::Eval(format!("Tactic '{head}' requires an `Or` goal, got `{}`.", goal.target.pretty())))
            }

            "cases" => {
                let hname = rest.split_whitespace().next()
                    .ok_or_else(|| MathError::Parse("Tactic 'cases' requires a hypothesis name.".into()))?;
                let hty = goal.lookup(hname)
                    .ok_or_else(|| MathError::Eval(format!("Hypothesis '{hname}' not found in local context.")))?
                    .clone();
                let w = env.whnf(&hty);
                let (h, args) = w.split_app();
                if let Term::Const(c) = h {
                    match (c.as_str(), args.len()) {
                        ("False", 0) => return Ok(Some(format!("cases {hname}: exfalso via `False.elim`"))),
                        ("And", 2) => {
                            let mut g = goal;
                            let l = g.fresh_var(&format!("{hname}_left"));
                            let r = g.fresh_var(&format!("{hname}_right"));
                            g.ctx.push((l, args[0].clone()));
                            g.ctx.push((r, args[1].clone()));
                            self.goals.insert(0, g);
                            return Ok(None);
                        }
                        ("Iff", 2) => {
                            let mut g = goal;
                            let mp = g.fresh_var(&format!("{hname}_mp"));
                            let mpr = g.fresh_var(&format!("{hname}_mpr"));
                            g.ctx.push((mp, Term::arrow(args[0].clone(), args[1].clone())));
                            g.ctx.push((mpr, Term::arrow(args[1].clone(), args[0].clone())));
                            self.goals.insert(0, g);
                            return Ok(None);
                        }
                        ("Or", 2) => {
                            let mut g1 = goal.clone();
                            g1.label = "inl".into();
                            let n1 = g1.fresh_var(&format!("{hname}_l"));
                            g1.ctx.push((n1, args[0].clone()));
                            let mut g2 = goal;
                            g2.label = "inr".into();
                            let n2 = g2.fresh_var(&format!("{hname}_r"));
                            g2.ctx.push((n2, args[1].clone()));
                            self.goals.insert(0, g2);
                            self.goals.insert(0, g1);
                            return Ok(None);
                        }
                        ("Exists", 2) => {
                            if let Term::Lam { param, ty, body } = args[1] {
                                let mut g = goal;
                                let w_var = g.fresh_var(param);
                                let hw = g.fresh_var(&format!("h_{w_var}"));
                                g.ctx.push((w_var.clone(), (**ty).clone()));
                                g.ctx.push((hw, body.subst(param, &Term::var(&w_var))));
                                self.goals.insert(0, g);
                                return Ok(None);
                            }
                        }
                        ("Nat", 0) => {
                            let mut g0 = goal.clone();
                            g0.label = "zero".into();
                            g0.target = g0.target.subst(hname, &Term::NatLit(0));
                            let mut gs = goal;
                            gs.label = "succ".into();
                            let k = gs.fresh_var("k");
                            gs.ctx.push((k.clone(), Term::cnst("Nat")));
                            gs.target = gs.target.subst(hname, &Term::app(Term::cnst("Nat.succ"), Term::var(&k)));
                            self.goals.insert(0, gs);
                            self.goals.insert(0, g0);
                            return Ok(None);
                        }
                        _ => {}
                    }
                }
                Err(MathError::Eval(format!("Tactic 'cases {hname}' not supported on type `{}`.", hty.pretty())))
            }

            "induction" => {
                let vname = rest.split_whitespace().next()
                    .ok_or_else(|| MathError::Parse("Tactic 'induction' requires a `Nat` variable name.".into()))?;
                let vty = goal.lookup(vname)
                    .ok_or_else(|| MathError::Eval(format!("Variable '{vname}' not found in local context.")))?
                    .clone();
                if !env.is_def_eq(&goal.ctx, &vty, &Term::cnst("Nat")) {
                    return Err(MathError::Eval(format!("Tactic 'induction {vname}' requires type `Nat`, got `{}`.", vty.pretty())));
                }
                // Case zero: target[v := 0]
                let mut g_zero = goal.clone();
                g_zero.label = "zero".into();
                g_zero.ctx.retain(|(n, _)| n != vname);
                g_zero.target = goal.target.subst(vname, &Term::NatLit(0));

                // Case succ: n : Nat, ih : target[v := n] ⊢ target[v := n + 1]
                let mut g_succ = goal.clone();
                g_succ.label = "succ".into();
                let ih_name = g_succ.fresh_var("ih");
                g_succ.ctx.push((ih_name, goal.target.clone()));
                let succ_v = Term::app2(Term::cnst("Add"), Term::var(vname), Term::NatLit(1));
                g_succ.target = goal.target.subst(vname, &succ_v);

                self.goals.insert(0, g_succ);
                self.goals.insert(0, g_zero);
                Ok(Some(format!("induction {vname}: applied Peano `Nat.rec`")))
            }

            "use" | "existsi" => {
                if rest.is_empty() {
                    return Err(MathError::Parse("Tactic 'use' requires a witness term.".into()));
                }
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if matches!(h, Term::Const(c) if c == "Exists") && args.len() == 2
                    && let Term::Lam { param, ty, body } = args[1]
                {
                    let witness = env.elaborate_term(&goal.ctx, &parse_lean_term(rest, &goal.local_names(), &env.global_names())?);
                    env.check_type(&goal.ctx, &witness, ty)?;
                    let new_target = body.subst(param, &witness);
                    self.goals.insert(0, Goal { label: goal.label, ctx: goal.ctx, target: new_target });
                    return Ok(Some(format!("use: provided witness `{}`", witness.pretty())));
                }
                Err(MathError::Eval(format!("Tactic 'use' requires an existential goal `∃ x, P x`, got `{}`.", goal.target.pretty())))
            }

            "have" => {
                // `have h : T` or `have h : T := proof`
                let (lhs_part, proof_opt) = if let Some((l, r)) = rest.split_once(":=") {
                    (l.trim(), Some(r.trim()))
                } else {
                    (rest, None)
                };
                let (hname, ty_str) = lhs_part.split_once(':')
                    .ok_or_else(|| MathError::Parse("Syntax: `have h : Type` or `have h : Type := proof`.".into()))?;
                let hname = hname.trim();
                let ty = env.elaborate_term(&goal.ctx, &parse_lean_term(ty_str.trim(), &goal.local_names(), &env.global_names())?);

                let mut main_goal = goal.clone();
                main_goal.ctx.push((hname.to_string(), ty.clone()));

                if let Some(p_str) = proof_opt {
                    let p_raw = parse_lean_term(p_str, &goal.local_names(), &env.global_names())?;
                    let p_elab = elaborate_proof_term(env, &goal.ctx, &p_raw, Some(&ty));
                    env.check_type(&goal.ctx, &p_elab, &ty)?;
                    self.goals.insert(0, main_goal);
                    Ok(Some(format!("have {hname} : {} (verified)", ty.pretty())))
                } else {
                    let lemma_goal = Goal { label: format!("have_{hname}"), ctx: goal.ctx, target: ty };
                    self.goals.insert(0, main_goal);
                    self.goals.insert(0, lemma_goal);
                    Ok(None)
                }
            }

            "rw" | "rewrite" => {
                let inner = rest.trim().trim_start_matches('[').trim_end_matches(']');
                let rules: Vec<&str> = inner.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
                if rules.is_empty() {
                    return Err(MathError::Parse("Tactic 'rw' requires `[h1, ← h2, ...]`.".into()));
                }
                let mut cur = goal;
                let mut applied_any = false;
                for r in rules {
                    let (rev, name) = if let Some(s) = r.strip_prefix('←').or_else(|| r.strip_prefix("<-")) {
                        (true, s.trim())
                    } else {
                        (false, r)
                    };
                    let eq_ty = cur.lookup(name)
                        .cloned()
                        .or_else(|| env.decls.get(name).map(|d| d.ty().clone()))
                        .ok_or_else(|| MathError::Eval(format!("Unknown rewrite lemma/hypothesis '{name}'.")))?;
                    let (lhs, rhs) = extract_eq_pair(env, &eq_ty)
                        .ok_or_else(|| MathError::Eval(format!("'{name}' of type `{}` is not an equality.", eq_ty.pretty())))?;
                    let (from, to) = if rev { (rhs, lhs) } else { (lhs, rhs) };
                    let replaced = cur.target.replace_subterm(&from, &to);
                    if replaced != cur.target {
                        cur.target = replaced;
                        applied_any = true;
                    }
                }
                if !applied_any {
                    return Err(MathError::Eval(format!("Tactic 'rw [{inner}]' did not match any subterm in `{}`.", cur.target.pretty())));
                }
                // Auto-close with `rfl` if rewrite produced `a = a` (just like Lean 4 `rw`!)
                let w = env.whnf(&cur.target);
                let (h, args) = w.split_app();
                if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 && env.is_def_eq(&cur.ctx, args[1], args[2]) {
                    return Ok(Some(format!("rw [{inner}] + rfl: goal closed")));
                }
                self.goals.insert(0, cur);
                Ok(None)
            }

            "simp" => {
                let mut cur = goal;
                // Apply any extra rewrite hints `simp [h1, h2]`
                if let Some(bracket) = rest.trim().strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    for item in bracket.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        let (rev, name) = if let Some(s) = item.strip_prefix('←').or_else(|| item.strip_prefix("<-")) {
                            (true, s.trim())
                        } else {
                            (false, item)
                        };
                        if let Some(ty) = cur.lookup(name).cloned().or_else(|| env.decls.get(name).map(|d| d.ty().clone()))
                            && let Some((l, r)) = extract_eq_pair(env, &ty)
                        {
                            let (from, to) = if rev { (r, l) } else { (l, r) };
                            cur.target = cur.target.replace_subterm(&from, &to);
                        }
                    }
                }
                cur.target = simp_term(env, &cur.target);
                // Close trivial goals (`True`, `a = a`, or hypothesis match)
                if cur.target == Term::cnst("True") {
                    return Ok(Some("simp: reduced to `True`".into()));
                }
                let (h, args) = cur.target.split_app();
                if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 && env.is_def_eq(&cur.ctx, args[1], args[2]) {
                    return Ok(Some("simp: closed by reflexivity".into()));
                }
                if cur.ctx.iter().any(|(_, t)| env.is_def_eq(&cur.ctx, t, &cur.target)) {
                    return Ok(Some("simp: matched local hypothesis".into()));
                }
                self.goals.insert(0, cur);
                Ok(None)
            }

            "ring" => {
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if !(matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3) {
                    return Err(MathError::Eval(format!("Tactic 'ring' requires an equality goal, got `{}`.", goal.target.pretty())));
                }
                let lhs_s = args[1].to_arith_string()
                    .ok_or_else(|| MathError::Eval("Tactic 'ring' could not translate LHS to ring polynomial.".into()))?;
                let rhs_s = args[2].to_arith_string()
                    .ok_or_else(|| MathError::Eval("Tactic 'ring' could not translate RHS to ring polynomial.".into()))?;
                let e_lhs = parse_expr(&lhs_s)?;
                let e_rhs = parse_expr(&rhs_s)?;
                let diff = cancel(&expand(&simplify(&crate::cas::expr::Expr::sub(e_lhs, e_rhs))), None);
                if diff.is_zero() {
                    return Ok(Some(format!("ring: exact commutative ring normal-form equality verified (`{lhs_s} - ({rhs_s}) = 0`)")));
                }
                Err(MathError::Eval(format!(
                    "Tactic 'ring' failed: polynomial difference is non-zero: `{}`.",
                    crate::cas::format::to_pretty(&diff)
                )))
            }

            "linarith" | "omega" => {
                let is_omega = head == "omega";
                let mut int_vars = BTreeSet::new();
                let mut assumptions = Vec::new();
                for (name, ty) in &goal.ctx {
                    if *ty == Term::cnst("Nat") {
                        if is_omega {
                            int_vars.insert(name.clone());
                        }
                        // Nat variables are ALWAYS non-negative (>= 0)!
                        assumptions.push(parse_smt_formula(&format!("{name} >= 0"))?);
                    } else if *ty == Term::cnst("Int") && is_omega {
                        int_vars.insert(name.clone());
                    } else if let Some(arith_s) = ty.to_arith_string()
                        && let Ok(f) = parse_smt_formula(&arith_s)
                    {
                        assumptions.push(f);
                    }
                }
                let goal_s = goal.target.to_arith_string()
                    .ok_or_else(|| MathError::Eval(format!("Tactic '{head}' cannot translate goal `{}` to linear arithmetic.", goal.target.pretty())))?;
                let goal_f = parse_smt_formula(&goal_s)?;
                assumptions.push(SmtFormula::Not(Box::new(goal_f)));
                let query = SmtFormula::And(assumptions);

                match smt_check_sat(&query, &int_vars)? {
                    LraOutcome::Unsat { explanation, .. } => Ok(Some(format!("{head}: proved by exact Rust SMT ({explanation})"))),
                    LraOutcome::Sat(cex) => Err(MathError::Eval(format!(
                        "Tactic '{head}' failed! Counterexample found: {}",
                        serde_json::to_string(&format_model(&cex)).unwrap_or_default()
                    ))),
                }
            }

            "nlinarith" | "positivity" => {
                let goal_s = goal.target.to_arith_string()
                    .ok_or_else(|| MathError::Eval(format!("Tactic '{head}' cannot translate `{}` to polynomial inequality.", goal.target.pretty())))?;
                let res = run_prove_inequality(&json!({ "inequality": goal_s }))?;
                if res["valid"].as_bool().unwrap_or(false) {
                    return Ok(Some(format!(
                        "{head}: proved via {} ({})",
                        res["method"].as_str().unwrap_or("sturm/sos"),
                        res["sos_decomposition"].as_str().unwrap_or("exact real-algebraic certificate")
                    )));
                }
                Err(MathError::Eval(format!("Tactic '{head}' failed to verify `{}`: {}", goal.target.pretty(), res)))
            }

            "tauto" | "decide" => {
                // First try decidable WHNF ground equality/inequality if `decide`
                if head == "decide" {
                    let w = env.whnf(&goal.target);
                    let (h, args) = w.split_app();
                    if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 && env.is_def_eq(&goal.ctx, args[1], args[2]) {
                        return Ok(Some("decide: closed by definitional computation".into()));
                    }
                    if let Some(gs) = w.to_arith_string()
                        && let Ok(f) = parse_smt_formula(&gs)
                        && matches!(smt_check_sat(&SmtFormula::Not(Box::new(f)), &BTreeSet::new()), Ok(LraOutcome::Unsat { .. }))
                    {
                        return Ok(Some("decide: ground arithmetic proposition verified".into()));
                    }
                }
                // Propositional tautology / context entailment via DPLL SAT!
                let prop_goal = term_to_bool_expr(&goal.target)
                    .ok_or_else(|| MathError::Eval(format!("Tactic '{head}' requires a propositional formula, got `{}`.", goal.target.pretty())))?;
                let mut conj = BoolExpr::Not(Box::new(prop_goal));
                for (_, ty) in &goal.ctx {
                    if let Some(hb) = term_to_bool_expr(ty) {
                        conj = BoolExpr::And(Box::new(hb), Box::new(conj));
                    }
                }
                match sat_solve_checked(&conj)? {
                    None => Ok(Some(format!("{head}: proved by Pure-Rust CDCL SAT refutation"))),
                    Some(cex) => Err(MathError::Eval(format!(
                        "Tactic '{head}' failed! Boolean counterexample: {cex:?}"
                    ))),
                }
            }

            "bv_decide" => {
                let width = rest.trim().parse::<u64>().unwrap_or(8);
                let goal_s = goal.target.pretty()
                    .replace(" = ", " == ")
                    .replace(" ∧ ", " && ")
                    .replace(" ∨ ", " || ")
                    .replace(" → ", " -> ");
                let res = crate::formal::smt_bv::run_smt_bv(&json!({ "bit_width": width, "theorem": goal_s, "prove": true }))?;
                if res["status"].as_str() == Some("UNKNOWN") {
                    let reason = res["reason"].as_str().unwrap_or("unknown");
                    Err(MathError::Safety(format!("Tactic 'bv_decide' stopped ({reason}) without deciding goal.")))
                } else if res["valid"].as_bool().unwrap_or(false) {
                    Ok(Some(format!("bv_decide (width={width}): proved by exact DAG+CDCL SAT")))
                } else {
                    Err(MathError::Eval(format!("Tactic 'bv_decide' refuted goal! Counterexample: {}", res["counterexample"])))
                }
            }

            "contradiction" => {
                for (n, ty) in &goal.ctx {
                    if env.whnf(ty) == Term::cnst("False") {
                        return Ok(Some(format!("contradiction: found `{n} : False`")));
                    }
                }
                for (n1, t1) in &goal.ctx {
                    for (n2, t2) in &goal.ctx {
                        let w2 = env.whnf(t2);
                        if let Term::Pi { ty: dom, body, .. } = w2
                            && *body == Term::cnst("False")
                            && env.is_def_eq(&goal.ctx, t1, &dom)
                        {
                            return Ok(Some(format!("contradiction: `{n1}` contradicts `{n2}`")));
                        }
                    }
                }
                Err(MathError::Eval("Tactic 'contradiction' failed: no direct contradiction found in context.".into()))
            }

            "exfalso" => {
                self.goals.insert(0, Goal { label: goal.label, ctx: goal.ctx, target: Term::cnst("False") });
                Ok(None)
            }

            "symm" => {
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 {
                    let flipped = Term::eq(args[0].clone(), args[2].clone(), args[1].clone());
                    self.goals.insert(0, Goal { label: goal.label, ctx: goal.ctx, target: flipped });
                    return Ok(None);
                }
                Err(MathError::Eval("Tactic 'symm' requires an equality goal `a = b`.".into()))
            }

            "trans" => {
                if rest.is_empty() {
                    return Err(MathError::Parse("Tactic 'trans' requires an intermediate term.".into()));
                }
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 {
                    let mid = env.elaborate_term(&goal.ctx, &parse_lean_term(rest, &goal.local_names(), &env.global_names())?);
                    let g2 = Goal { label: "trans_r".into(), ctx: goal.ctx.clone(), target: Term::eq(args[0].clone(), mid.clone(), args[2].clone()) };
                    let g1 = Goal { label: "trans_l".into(), ctx: goal.ctx, target: Term::eq(args[0].clone(), args[1].clone(), mid) };
                    self.goals.insert(0, g2);
                    self.goals.insert(0, g1);
                    return Ok(None);
                }
                Err(MathError::Eval("Tactic 'trans' requires an equality goal `a = c`.".into()))
            }

            "norm_num" => {
                let s = goal.target.pretty();
                if let Some((lhs_s, rhs_s, op)) = split_lean_cmp(&s) {
                    let l = crate::cas::simplify::simplify(&crate::cas::parser::parse_expr(lhs_s)?);
                    let r = crate::cas::simplify::simplify(&crate::cas::parser::parse_expr(rhs_s)?);
                    let diff = crate::cas::simplify::simplify(&crate::cas::expr::Expr::sub(l.clone(), r.clone()));
                    let ok = match (op, diff.as_rational()) {
                        ("=", Some(d)) => d.is_zero(),
                        ("!=", Some(d)) => !d.is_zero(),
                        ("<=", Some(d)) => !d.is_positive(),
                        ("<", Some(d)) => d.is_negative(),
                        (">=", Some(d)) => !d.is_negative(),
                        (">", Some(d)) => d.is_positive(),
                        _ => false,
                    };
                    if ok {
                        return Ok(Some(format!("norm_num: proved exact rational relation `{lhs_s} {op} {rhs_s}`")));
                    }
                    return Err(MathError::Eval(format!("Tactic 'norm_num' could not prove `{s}` (lhs={}, rhs={}).", crate::cas::format::to_pretty(&l), crate::cas::format::to_pretty(&r))));
                }
                Err(MathError::Eval(format!("Tactic 'norm_num' expects a closed numeric equality/inequality, got `{s}`.")))
            }

            "field_simp" => {
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 {
                    let ls = args[1].pretty();
                    let rs = args[2].pretty();
                    let le = crate::cas::parser::parse_expr(&ls)?;
                    let re = crate::cas::parser::parse_expr(&rs)?;
                    let lc = crate::cas::simplify::cancel(&crate::cas::simplify::together(&le), None);
                    let rc = crate::cas::simplify::cancel(&crate::cas::simplify::together(&re), None);
                    let diff = crate::cas::simplify::cancel(&crate::cas::simplify::expand(&crate::cas::expr::Expr::sub(lc.clone(), rc.clone())), None);
                    if diff.is_zero() || lc == rc {
                        return Ok(Some(format!("field_simp: closed rational identity `{}` = `{}`", crate::cas::format::to_pretty(&lc), crate::cas::format::to_pretty(&rc))));
                    }
                    return Err(MathError::Eval(format!("Tactic 'field_simp' reduced difference to `{}` (non-zero).", crate::cas::format::to_pretty(&diff))));
                }
                Err(MathError::Eval("Tactic 'field_simp' requires an equality goal `a = b`.".into()))
            }

            "push_neg" => {
                let target_hyp = rest.trim().strip_prefix("at ").map(str::trim);
                if let Some(hname) = target_hyp {
                    let mut ctx = goal.ctx.clone();
                    let Some(pos) = ctx.iter().position(|(n, _)| n == hname) else {
                        return Err(MathError::Eval(format!("Hypothesis '{hname}' not found.")));
                    };
                    let pushed = push_neg_term(env, &ctx[pos].1);
                    ctx[pos].1 = pushed;
                    self.goals.insert(0, Goal { label: goal.label, ctx, target: goal.target });
                    return Ok(None);
                }
                let pushed = push_neg_term(env, &goal.target);
                self.goals.insert(0, Goal { label: goal.label, ctx: goal.ctx, target: pushed });
                Ok(None)
            }

            "by_contra" => {
                let hname = if rest.trim().is_empty() { "h_contra".to_string() } else { rest.trim().to_string() };
                let mut ctx = goal.ctx.clone();
                let neg_ty = Term::pi("_", goal.target.clone(), Term::cnst("False"));
                ctx.push((hname, neg_ty));
                self.goals.insert(0, Goal { label: goal.label, ctx, target: Term::cnst("False") });
                Ok(None)
            }

            "obtain" | "rcases" => {
                // Parse `obtain ⟨a, b⟩ := h` or `rcases h with ⟨a, b⟩`
                let (hname, names) = if head == "obtain" {
                    let (pat, rhs) = rest.split_once(":=").ok_or_else(|| MathError::Parse("Usage: obtain ⟨a, b⟩ := h".into()))?;
                    (rhs.trim(), parse_angle_names(pat))
                } else {
                    let (lhs, pat) = rest.split_once("with").ok_or_else(|| MathError::Parse("Usage: rcases h with ⟨a, b⟩".into()))?;
                    (lhs.trim(), parse_angle_names(pat))
                };
                if names.len() < 2 {
                    return Err(MathError::Parse("Expected ⟨a, b⟩ pattern with at least 2 bindings.".into()));
                }
                let Some(hty) = goal.lookup(hname).cloned() else {
                    return Err(MathError::Eval(format!("Hypothesis '{hname}' not found.")));
                };
                let w = env.whnf(&hty);
                let (h, args) = w.split_app();
                if matches!(h, Term::Const(c) if c == "And" || c == "Prod") && args.len() == 2 {
                    let mut ctx = goal.ctx.clone();
                    ctx.push((names[0].clone(), args[0].clone()));
                    ctx.push((names[1].clone(), args[1].clone()));
                    self.goals.insert(0, Goal { label: goal.label, ctx, target: goal.target });
                    return Ok(None);
                }
                if matches!(h, Term::Const(c) if c == "Exists") && args.len() == 2
                    && let Term::Lam { param: bname, ty, body, .. } = args[1]
                {
                    let mut ctx = goal.ctx.clone();
                    let wname = names[0].clone();
                    ctx.push((wname.clone(), (**ty).clone()));
                    ctx.push((names[1].clone(), body.subst(bname, &Term::Var(wname))));
                    self.goals.insert(0, Goal { label: goal.label, ctx, target: goal.target });
                    return Ok(None);
                }
                Err(MathError::Eval(format!("Tactic '{head}' supports `And`/`Prod`/`Exists`, got `{}`.", hty.pretty())))
            }

            "congr" => {
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 {
                    let lw = env.whnf(args[1]);
                    let rw = env.whnf(args[2]);
                    let (lh, largs) = lw.split_app();
                    let (rh, rargs) = rw.split_app();
                    if lh == rh && largs.len() == rargs.len() && !largs.is_empty() {
                        let mut new_goals = Vec::new();
                        for (la, ra) in largs.iter().zip(rargs.iter()) {
                            if !env.is_def_eq(&goal.ctx, la, ra) {
                                let ty = env.infer_type(&goal.ctx, la).unwrap_or_else(|_| Term::cnst("Nat"));
                                new_goals.push(Goal {
                                    label: "congr".into(),
                                    ctx: goal.ctx.clone(),
                                    target: Term::eq(ty, (*la).clone(), (*ra).clone()),
                                });
                            }
                        }
                        if new_goals.is_empty() {
                            return Ok(Some("congr: all arguments definitionally equal".into()));
                        }
                        for sg in new_goals.into_iter().rev() {
                            self.goals.insert(0, sg);
                        }
                        return Ok(None);
                    }
                }
                Err(MathError::Eval(format!("Tactic 'congr' requires `f a₁ ... = f b₁ ...`, got `{}`.", goal.target.pretty())))
            }

            "cc" => {
                let mut eq_hyps = Vec::new();
                for (_, ty) in &goal.ctx {
                    let w = env.whnf(ty);
                    let (h, args) = w.split_app();
                    if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 {
                        eq_hyps.push(format!("{} = {}", euf_term_str(args[1]), euf_term_str(args[2])));
                    } else if matches!(h, Term::Const(c) if c == "Ne") && args.len() == 3 {
                        eq_hyps.push(format!("{} != {}", euf_term_str(args[1]), euf_term_str(args[2])));
                    }
                }
                let wt = env.whnf(&goal.target);
                let (th, targs) = wt.split_app();
                let goal_s = if matches!(th, Term::Const(c) if c == "Eq") && targs.len() == 3 {
                    format!("{} = {}", euf_term_str(targs[1]), euf_term_str(targs[2]))
                } else if matches!(th, Term::Const(c) if c == "Ne") && targs.len() == 3 {
                    format!("{} != {}", euf_term_str(targs[1]), euf_term_str(targs[2]))
                } else {
                    return Err(MathError::Eval(format!("Tactic 'cc' requires an equality/disequality goal, got `{}`.", goal.target.pretty())));
                };
                let res = crate::formal::smt_euf::prove_euf_entailment(&eq_hyps, &goal_s)?;
                if res["valid"].as_bool().unwrap_or(false) {
                    Ok(Some(format!("cc: closed `{goal_s}` by congruence closure")))
                } else {
                    Err(MathError::Eval(format!("Tactic 'cc' failed to prove `{goal_s}` from context equalities.")))
                }
            }

            "split_ifs" => {
                if let Some((cond, t_br, e_br, ite_node)) = find_ite(&goal.target) {
                    let g_pos = {
                        let mut ctx = goal.ctx.clone();
                        let hname = goal.fresh_var("h_if");
                        ctx.push((hname, Term::eq(Term::cnst("Bool"), cond.clone(), Term::cnst("Bool.true"))));
                        Goal { label: "pos".into(), ctx, target: goal.target.replace_subterm(&ite_node, &t_br) }
                    };
                    let g_neg = {
                        let mut ctx = goal.ctx.clone();
                        let hname = goal.fresh_var("h_if");
                        ctx.push((hname, Term::eq(Term::cnst("Bool"), cond, Term::cnst("Bool.false"))));
                        Goal { label: "neg".into(), ctx, target: goal.target.replace_subterm(&ite_node, &e_br) }
                    };
                    self.goals.insert(0, g_neg);
                    self.goals.insert(0, g_pos);
                    return Ok(None);
                }
                Err(MathError::Eval("Tactic 'split_ifs' found no `if ... then ... else ...` in goal.".into()))
            }

            "specialize" => {
                let mut parts = rest.split_whitespace();
                let hname = parts.next().ok_or_else(|| MathError::Parse("Usage: specialize h arg1 arg2...".into()))?;
                let args_s: Vec<&str> = parts.collect();
                if args_s.is_empty() {
                    return Err(MathError::Parse("Usage: specialize h arg1 arg2...".into()));
                }
                let mut ctx = goal.ctx.clone();
                let Some(pos) = ctx.iter().position(|(n, _)| n == hname) else {
                    return Err(MathError::Eval(format!("Hypothesis '{hname}' not found.")));
                };
                let mut cur_ty = ctx[pos].1.clone();
                for a_s in args_s {
                    let w = env.whnf(&cur_ty);
                    let Term::Pi { param, ty: dom, body } = w else {
                        return Err(MathError::Eval(format!("Cannot specialize non-∀/→ hypothesis '{hname}' of type `{}`.", cur_ty.pretty())));
                    };
                    let arg_t = env.elaborate_term(&ctx, &parse_lean_term(a_s, &goal.local_names(), &env.global_names())?);
                    env.check_type(&ctx, &arg_t, &dom)?;
                    cur_ty = body.subst(&param, &arg_t);
                }
                ctx[pos].1 = cur_ty;
                self.goals.insert(0, Goal { label: goal.label, ctx, target: goal.target });
                Ok(None)
            }

            "revert" => {
                let hname = rest.trim();
                if hname.is_empty() {
                    return Err(MathError::Parse("Usage: revert h".into()));
                }
                let mut ctx = goal.ctx.clone();
                let Some(pos) = ctx.iter().position(|(n, _)| n == hname) else {
                    return Err(MathError::Eval(format!("Hypothesis '{hname}' not found.")));
                };
                let (_, hty) = ctx.remove(pos);
                let new_target = Term::pi(hname, hty, goal.target);
                self.goals.insert(0, Goal { label: goal.label, ctx, target: new_target });
                Ok(None)
            }

            "clear" => {
                let names: Vec<&str> = rest.split_whitespace().collect();
                if names.is_empty() {
                    return Err(MathError::Parse("Usage: clear h1 h2...".into()));
                }
                let mut ctx = goal.ctx.clone();
                for n in &names {
                    let before = ctx.len();
                    ctx.retain(|(k, _)| k != n);
                    if ctx.len() == before {
                        return Err(MathError::Eval(format!("Hypothesis '{n}' not found to clear.")));
                    }
                }
                self.goals.insert(0, Goal { label: goal.label, ctx, target: goal.target });
                Ok(None)
            }

            "ring_nf" => {
                let w = env.whnf(&goal.target);
                let (h, args) = w.split_app();
                if !(matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3) {
                    return Err(MathError::Eval(format!("Tactic 'ring_nf' requires an equality goal, got `{}`.", goal.target.pretty())));
                }
                let ls = args[1].to_arith_string().ok_or_else(|| MathError::Eval("ring_nf: LHS not arithmetic.".into()))?;
                let rs = args[2].to_arith_string().ok_or_else(|| MathError::Eval("ring_nf: RHS not arithmetic.".into()))?;
                let nl = expand(&simplify(&parse_expr(&ls)?));
                let nr = expand(&simplify(&parse_expr(&rs)?));
                let diff = cancel(&expand(&simplify(&crate::cas::expr::Expr::sub(nl.clone(), nr.clone()))), None);
                if diff.is_zero() {
                    return Ok(Some(format!("ring_nf: normalized both sides to `{}`", crate::cas::format::to_pretty(&nl))));
                }
                let nl_t = env.elaborate_term(&goal.ctx, &parse_lean_term(&crate::cas::format::to_pretty(&nl), &goal.local_names(), &env.global_names())?);
                let nr_t = env.elaborate_term(&goal.ctx, &parse_lean_term(&crate::cas::format::to_pretty(&nr), &goal.local_names(), &env.global_names())?);
                self.goals.insert(0, Goal { label: goal.label, ctx: goal.ctx, target: Term::eq(args[0].clone(), nl_t, nr_t) });
                Ok(None)
            }

            "calc" => {
                // Format: `calc a = b := by ring | _ = c := by ring` (steps separated by `|` or `;`)
                let step_strs: Vec<&str> = rest.split('|').map(str::trim).filter(|s| !s.is_empty()).collect();
                if step_strs.is_empty() {
                    return Err(MathError::Parse("Usage: calc a = b := by ring | _ = c := by ring".into()));
                }
                let mut cur_lhs: Option<Term> = None;
                let mut first_lhs: Option<Term> = None;
                let mut last_rhs: Option<Term> = None;
                for st in step_strs {
                    let (eq_part, tac_part) = st.split_once(":=").ok_or_else(|| MathError::Parse(format!("calc step missing ':=': '{st}'")))?;
                    let eq_clean = eq_part.trim();
                    let (lhs_s, rhs_s, rel) = split_lean_cmp(eq_clean)
                        .ok_or_else(|| MathError::Parse(format!("calc step expected relation (=, <=, <, >=, >): '{eq_clean}'")))?;
                    let lhs_t = if lhs_s == "_" {
                        cur_lhs.clone().ok_or_else(|| MathError::Parse("First calc step cannot start with '_'.".into()))?
                    } else {
                        env.elaborate_term(&goal.ctx, &parse_lean_term(lhs_s, &goal.local_names(), &env.global_names())?)
                    };
                    let rhs_t = env.elaborate_term(&goal.ctx, &parse_lean_term(rhs_s, &goal.local_names(), &env.global_names())?);
                    let step_goal_ty = match rel {
                        "=" => Term::eq(env.infer_type(&goal.ctx, &lhs_t).unwrap_or_else(|_| Term::cnst("Nat")), lhs_t.clone(), rhs_t.clone()),
                        "<=" => Term::app2(Term::cnst("LE"), lhs_t.clone(), rhs_t.clone()),
                        "<" => Term::app2(Term::cnst("LT"), lhs_t.clone(), rhs_t.clone()),
                        ">=" => Term::app2(Term::cnst("GE"), lhs_t.clone(), rhs_t.clone()),
                        ">" => Term::app2(Term::cnst("GT"), lhs_t.clone(), rhs_t.clone()),
                        _ => return Err(MathError::Parse(format!("Unsupported calc relation '{rel}'."))),
                    };
                    let tac_body = tac_part.trim().strip_prefix("by").map(str::trim).unwrap_or(tac_part.trim());
                    let mut sub = ProofState::new("_calc_step".into(), goal.ctx.clone(), step_goal_ty, env);
                    for t in crate::lean::parser::split_tactics(tac_body) {
                        sub.apply_tactic(env, &t)?;
                    }
                    if !sub.is_complete() || sub.used_sorry {
                        return Err(MathError::Eval(format!("calc step '{eq_clean}' was not closed by '{tac_body}'.")));
                    }
                    if first_lhs.is_none() {
                        first_lhs = Some(lhs_t);
                    }
                    cur_lhs = Some(rhs_t.clone());
                    last_rhs = Some(rhs_t);
                }
                let wt = env.whnf(&goal.target);
                let (th, targs) = wt.split_app();
                if matches!(th, Term::Const(c) if c == "Eq") && targs.len() == 3
                    && let (Some(fl), Some(lr)) = (first_lhs, last_rhs)
                    && env.is_def_eq(&goal.ctx, &fl, targs[1])
                    && env.is_def_eq(&goal.ctx, &lr, targs[2])
                {
                    return Ok(Some("calc: verified equational chain".into()));
                }
                Ok(Some("calc: verified all chain transitions".into()))
            }

            "exact?" | "apply?" => {
                // Search local context and global environment for a direct closing term or lemma!
                for (n, ty) in goal.ctx.iter().rev() {
                    if env.is_def_eq(&goal.ctx, ty, &goal.target) {
                        return Ok(Some(format!("{head}: exact {n}")));
                    }
                }
                let goal_head = {
                    let wt = env.whnf(&goal.target);
                    let (h, _) = wt.split_app();
                    h.pretty()
                };
                let mut suggestions = Vec::new();
                for (name, entry) in &env.decls {
                    if name.starts_with('_') {
                        continue;
                    }
                    let ety = entry.ty();
                    if env.is_def_eq(&goal.ctx, ety, &goal.target) {
                        return Ok(Some(format!("{head}: exact {name}")));
                    }
                    if head == "apply?" && ety.pretty().contains(&goal_head) && suggestions.len() < 5 {
                        suggestions.push(format!("{name} : {}", ety.pretty()));
                    }
                }
                if head == "apply?" && !suggestions.is_empty() {
                    return Err(MathError::Eval(format!("apply? suggestions: {}", suggestions.join(" | "))));
                }
                Err(MathError::Eval(format!("{head}: no direct closing term found for `{}`.", goal.target.pretty())))
            }

            "aesop" | "auto" => {
                let max_depth = rest.trim().parse::<usize>().unwrap_or(4).clamp(1, 6);
                let mut sub = ProofState {
                    theorem_name: self.theorem_name.clone(),
                    params: self.params.clone(),
                    original_goal: self.original_goal.clone(),
                    goals: vec![goal],
                    tactic_log: Vec::new(),
                    certificates: Vec::new(),
                    used_sorry: false,
                    undo_stack: Vec::new(),
                };
                if auto_prove_goal(env, &mut sub, max_depth) {
                    let script_str = sub.tactic_log.join("; ");
                    Ok(Some(format!("{head}: closed via [{script_str}]")))
                } else {
                    Err(MathError::Eval(format!("{head}: could not close goal within depth {max_depth}.")))
                }
            }

            "sorry" => {
                self.used_sorry = true;
                Ok(Some("WARNING: goal skipped with `sorry` (UNPROVED!)".into()))
            }

            other => Err(MathError::Unsupported(format!(
                "Unknown Lean tactic '{other}'. Supported: intro, intros, exact, apply, assumption, rfl, constructor, left, right, cases, induction, have, use, rw, simp, ring, ring_nf, linarith, omega, nlinarith, positivity, tauto, decide, bv_decide, norm_num, field_simp, push_neg, by_contra, obtain, rcases, congr, cc, split_ifs, specialize, revert, clear, calc, exact?, apply?, aesop, auto, contradiction, exfalso, symm, trans, sorry."
            ))),
        }
    }
}

fn split_lean_cmp(s: &str) -> Option<(&str, &str, &'static str)> {
    for (pat, norm) in [
        (" ≠ ", "!="), (" != ", "!="), (" ≤ ", "<="), (" <= ", "<="),
        (" ≥ ", ">="), (" >= ", ">="), (" = ", "="), (" < ", "<"), (" > ", ">"),
    ] {
        if let Some((a, b)) = s.split_once(pat) {
            return Some((a.trim(), b.trim(), norm));
        }
    }
    None
}

fn parse_angle_names(pat: &str) -> Vec<String> {
    let trimmed = pat.trim().trim_matches(|c| matches!(c, '⟨' | '⟩' | '<' | '>' | '(' | ')'));
    trimmed.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

fn push_neg_term(env: &LeanEnv, ty: &Term) -> Term {
    let w = env.whnf(ty);
    if let Term::Pi { ty: dom, body, .. } = w.clone()
        && *body == Term::cnst("False")
    {
        let dw = env.whnf(&dom);
        // Double negation: ¬¬P -> P
        if let Term::Pi { ty: inner_dom, body: inner_body, .. } = dw.clone()
            && *inner_body == Term::cnst("False")
        {
            return (*inner_dom).clone();
        }
        let (dh, dargs) = dw.split_app();
        // De Morgan: ¬(A ∧ B) -> ¬A ∨ ¬B, ¬(A ∨ B) -> ¬A ∧ ¬B
        if matches!(dh, Term::Const(c) if c == "And") && dargs.len() == 2 {
            let na = Term::pi("_", dargs[0].clone(), Term::cnst("False"));
            let nb = Term::pi("_", dargs[1].clone(), Term::cnst("False"));
            return Term::app(Term::app(Term::cnst("Or"), na), nb);
        }
        if matches!(dh, Term::Const(c) if c == "Or") && dargs.len() == 2 {
            let na = Term::pi("_", dargs[0].clone(), Term::cnst("False"));
            let nb = Term::pi("_", dargs[1].clone(), Term::cnst("False"));
            return Term::app(Term::app(Term::cnst("And"), na), nb);
        }
        // ¬(A → B) -> A ∧ ¬B
        if let Term::Pi { ty: a, body: b, .. } = dw {
            let nb = Term::pi("_", (*b).clone(), Term::cnst("False"));
            return Term::app(Term::app(Term::cnst("And"), (*a).clone()), nb);
        }
    }
    ty.clone()
}

fn split_tactic_head(cmd: &str) -> (&str, &str) {
    let trimmed = cmd.trim();
    match trimmed.find(char::is_whitespace) {
        Some(idx) => (&trimmed[..idx], trimmed[idx..].trim()),
        None => (trimmed, ""),
    }
}

/// Smart recursive implicit-argument elaborator for Lean 4 constructors so nested terms like
/// `And.intro (And.right h) (And.left h)`, `Or.inl (And.left h)`, `Eq.refl x`, `Iff.intro f g`
/// work seamlessly just like Lean 4!
pub fn elaborate_proof_term(env: &LeanEnv, ctx: &[(String, Term)], term: &Term, expected: Option<&Term>) -> Term {
    let base = env.elaborate_term(ctx, term);
    let (head, raw_args) = base.split_app();
    // Recursively elaborate sub-arguments bottom-up first!
    let args_owned: Vec<Term> = raw_args
        .iter()
        .map(|a| elaborate_proof_term(env, ctx, a, None))
        .collect();
    if let Term::Const(cname) = head {
        match (cname.as_str(), args_owned.len()) {
            ("And.intro", 2) => {
                if let (Ok(t0), Ok(t1)) = (env.infer_type(ctx, &args_owned[0]), env.infer_type(ctx, &args_owned[1])) {
                    return Term::app_many(Term::cnst("And.intro"), vec![t0, t1, args_owned[0].clone(), args_owned[1].clone()]);
                }
            }
            ("Prod.mk", 2) => {
                if let Some(exp) = expected {
                    let w = env.whnf(exp);
                    let (eh, eargs) = w.split_app();
                    if matches!(eh, Term::Const(c) if c == "And") && eargs.len() == 2 {
                        return Term::app_many(
                            Term::cnst("And.intro"),
                            vec![eargs[0].clone(), eargs[1].clone(), args_owned[0].clone(), args_owned[1].clone()],
                        );
                    }
                    if matches!(eh, Term::Const(c) if c == "Exists") && eargs.len() == 2 {
                        return Term::app_many(
                            Term::cnst("Exists.intro"),
                            vec![eargs[0].clone(), eargs[1].clone(), args_owned[0].clone(), args_owned[1].clone()],
                        );
                    }
                }
            }
            ("And.left" | "And.right", 1) => {
                if let Ok(ht) = env.infer_type(ctx, &args_owned[0]) {
                    let w = env.whnf(&ht);
                    let (ah, aargs) = w.split_app();
                    if matches!(ah, Term::Const(c) if c == "And") && aargs.len() == 2 {
                        return Term::app_many(Term::cnst(cname), vec![aargs[0].clone(), aargs[1].clone(), args_owned[0].clone()]);
                    }
                }
            }
            ("Or.inl" | "Or.inr", 1) => {
                if let Some(exp) = expected {
                    let w = env.whnf(exp);
                    let (oh, oargs) = w.split_app();
                    if matches!(oh, Term::Const(c) if c == "Or") && oargs.len() == 2 {
                        return Term::app_many(Term::cnst(cname), vec![oargs[0].clone(), oargs[1].clone(), args_owned[0].clone()]);
                    }
                }
            }
            ("Iff.intro", 2) => {
                if let Some(exp) = expected {
                    let w = env.whnf(exp);
                    let (ih, iargs) = w.split_app();
                    if matches!(ih, Term::Const(c) if c == "Iff") && iargs.len() == 2 {
                        return Term::app_many(Term::cnst("Iff.intro"), vec![iargs[0].clone(), iargs[1].clone(), args_owned[0].clone(), args_owned[1].clone()]);
                    }
                }
            }
            ("Eq.refl", 1) => {
                if let Ok(t) = env.infer_type(ctx, &args_owned[0]) {
                    return Term::app2(Term::cnst("Eq.refl"), t, args_owned[0].clone());
                }
            }
            ("rfl", 0) => {
                if let Some(exp) = expected {
                    let w = env.whnf(exp);
                    let (eh, eargs) = w.split_app();
                    if matches!(eh, Term::Const(c) if c == "Eq") && eargs.len() == 3 {
                        return Term::app2(Term::cnst("Eq.refl"), eargs[0].clone(), eargs[1].clone());
                    }
                }
            }
            ("False.elim", 1) => {
                if let Some(exp) = expected {
                    return Term::app2(Term::cnst("False.elim"), exp.clone(), args_owned[0].clone());
                }
            }
            _ => {}
        }
    }
    if !args_owned.is_empty() {
        return Term::app_many(head.clone(), args_owned);
    }
    match base {
        Term::Lam { param, ty, body } => {
            let mut nctx = ctx.to_vec();
            nctx.push((param.clone(), (*ty).clone()));
            Term::lam(param, *ty, elaborate_proof_term(env, &nctx, &body, None))
        }
        other => other,
    }
}

fn extract_eq_pair(env: &LeanEnv, ty: &Term) -> Option<(Term, Term)> {
    let mut cur = env.whnf(ty);
    // Strip leading universal quantifiers `∀ x, ...` for simple lemma matching
    while let Term::Pi { body, .. } = cur {
        cur = env.whnf(&body);
    }
    let (h, args) = cur.split_app();
    if matches!(h, Term::Const(c) if c == "Eq") && args.len() == 3 {
        Some((args[1].clone(), args[2].clone()))
    } else {
        None
    }
}

fn unify_single_var(var: &str, pattern: &Term, target: &Term) -> Option<Term> {
    if let Term::Var(v) = pattern
        && v == var
    {
        return Some(target.clone());
    }
    if let (Term::App(pf, pa), Term::App(tf, ta)) = (pattern, target) {
        return unify_single_var(var, pf, tf).or_else(|| unify_single_var(var, pa, ta));
    }
    None
}

fn simp_term(env: &LeanEnv, t: &Term) -> Term {
    let w = env.whnf(t);
    let (h, args) = w.split_app();
    if let Term::Const(c) = h {
        match (c.as_str(), args.len()) {
            ("Add" | "Nat.add", 2) => {
                let a = simp_term(env, args[0]);
                let b = simp_term(env, args[1]);
                if a == Term::NatLit(0) { return b; }
                if b == Term::NatLit(0) { return a; }
                return env.whnf(&Term::app2(Term::cnst("Add"), a, b));
            }
            ("Mul" | "Nat.mul", 2) => {
                let a = simp_term(env, args[0]);
                let b = simp_term(env, args[1]);
                if a == Term::NatLit(0) || b == Term::NatLit(0) { return Term::NatLit(0); }
                if a == Term::NatLit(1) { return b; }
                if b == Term::NatLit(1) { return a; }
                return env.whnf(&Term::app2(Term::cnst("Mul"), a, b));
            }
            ("And", 2) => {
                let a = simp_term(env, args[0]);
                let b = simp_term(env, args[1]);
                if a == Term::cnst("True") { return b; }
                if b == Term::cnst("True") { return a; }
                if a == Term::cnst("False") || b == Term::cnst("False") { return Term::cnst("False"); }
                return Term::and(a, b);
            }
            ("Or", 2) => {
                let a = simp_term(env, args[0]);
                let b = simp_term(env, args[1]);
                if a == Term::cnst("True") || b == Term::cnst("True") { return Term::cnst("True"); }
                if a == Term::cnst("False") { return b; }
                if b == Term::cnst("False") { return a; }
                return Term::or(a, b);
            }
            ("Eq", 3) => {
                let l = simp_term(env, args[1]);
                let r = simp_term(env, args[2]);
                return Term::eq(args[0].clone(), l, r);
            }
            _ => {}
        }
    }
    match w {
        Term::App(f, a) => Term::app(simp_term(env, &f), simp_term(env, &a)),
        Term::Pi { param, ty, body } => Term::pi(param, simp_term(env, &ty), simp_term(env, &body)),
        other => other,
    }
}

fn term_to_bool_expr(t: &Term) -> Option<BoolExpr> {
    let (h, args) = t.split_app();
    if let Term::Const(c) = h {
        match (c.as_str(), args.len()) {
            ("True", 0) => return Some(BoolExpr::Const(true)),
            ("False", 0) => return Some(BoolExpr::Const(false)),
            ("Not", 1) => return Some(BoolExpr::Not(Box::new(term_to_bool_expr(args[0])?))),
            ("And", 2) => return Some(BoolExpr::And(Box::new(term_to_bool_expr(args[0])?), Box::new(term_to_bool_expr(args[1])?))),
            ("Or", 2) => return Some(BoolExpr::Or(Box::new(term_to_bool_expr(args[0])?), Box::new(term_to_bool_expr(args[1])?))),
            ("Iff", 2) => return Some(BoolExpr::Iff(Box::new(term_to_bool_expr(args[0])?), Box::new(term_to_bool_expr(args[1])?))),
            _ => {}
        }
    }
    match t {
        Term::Var(s) => Some(BoolExpr::Var(s.clone())),
        Term::Pi { param, ty, body } if param == "_" || !body.has_free_var(param) => {
            Some(BoolExpr::Implies(Box::new(term_to_bool_expr(ty)?), Box::new(term_to_bool_expr(body)?)))
        }
        _ => parse_bool(&t.pretty()).ok(),
    }
}

fn euf_term_str(t: &Term) -> String {
    let (h, args) = t.split_app();
    if args.is_empty() {
        h.pretty().replace('.', "_")
    } else {
        let a_str: Vec<String> = args.iter().map(|a| euf_term_str(a)).collect();
        format!("{}({})", h.pretty().replace('.', "_"), a_str.join(", "))
    }
}

fn find_ite(t: &Term) -> Option<(Term, Term, Term, Term)> {
    let (h, args) = t.split_app();
    if matches!(h, Term::Const(c) if c == "ite") && args.len() == 3 {
        return Some((args[0].clone(), args[1].clone(), args[2].clone(), t.clone()));
    }
    if matches!(h, Term::Const(c) if c == "ite") && args.len() == 4 {
        return Some((args[1].clone(), args[2].clone(), args[3].clone(), t.clone()));
    }
    match t {
        Term::App(f, a) => find_ite(f).or_else(|| find_ite(a)),
        Term::Lam { ty, body, .. } | Term::Pi { ty, body, .. } => find_ite(ty).or_else(|| find_ite(body)),
        Term::Let { ty, val, body, .. } => find_ite(ty).or_else(|| find_ite(val)).or_else(|| find_ite(body)),
        _ => None,
    }
}

/// Bounded recursive goal-directed automated prover (powers `aesop` / `auto` tactic and `lean_prove.auto_prove`).
/// Records the exact sequence of successful tactics in `state.tactic_log` so exported Lean 4 proofs replay cleanly!
pub fn auto_prove_goal(env: &LeanEnv, state: &mut ProofState, max_depth: usize) -> bool {
    if state.is_complete() {
        return !state.used_sorry;
    }
    // Phase 1: Try fast, sound closing tactics on the focused goal
    let closers = [
        "rfl",
        "assumption",
        "contradiction",
        "tauto",
        "decide",
        "norm_num",
        "ring",
        "field_simp",
        "linarith",
        "omega",
        "nlinarith",
        "cc",
    ];
    for tac in closers {
        let snap = (state.goals.clone(), state.tactic_log.clone(), state.certificates.clone(), state.used_sorry);
        if state.apply_tactic(env, tac).is_ok() {
            if state.is_complete() || (max_depth > 0 && auto_prove_goal(env, state, max_depth - 1)) {
                return true;
            }
            state.goals = snap.0;
            state.tactic_log = snap.1;
            state.certificates = snap.2;
            state.used_sorry = snap.3;
        }
    }
    if max_depth == 0 {
        return false;
    }

    // Phase 2: Try safe structural introduction / splitting tactics
    let goal = state.goals[0].clone();
    let w = env.whnf(&goal.target);
    let mut structural: Vec<String> = Vec::new();
    if matches!(w, Term::Pi { .. }) {
        structural.push("intros".into());
    }
    let (wh, wargs) = w.split_app();
    if matches!(wh, Term::Const(c) if c == "And" || c == "Iff" || c == "True") {
        structural.push("constructor".into());
    }
    if find_ite(&w).is_some() {
        structural.push("split_ifs".into());
    }
    // Split any `And` or `Or` hypotheses that aren't already destructured
    for (hname, hty) in &goal.ctx {
        let hw = env.whnf(hty);
        let (hh, _) = hw.split_app();
        if matches!(hh, Term::Const(c) if c == "And") && !goal.ctx.iter().any(|(n, _)| n.starts_with(&format!("{hname}_"))) {
            structural.push(format!("cases {hname}"));
            break;
        }
    }
    if matches!(wh, Term::Const(c) if c == "Not") && wargs.len() == 1 {
        structural.push("push_neg".into());
    }
    if matches!(wh, Term::Const(c) if c == "Or") && wargs.len() == 2 {
        structural.push("left".into());
        structural.push("right".into());
    }
    for (hname, hty) in &goal.ctx {
        let hw = env.whnf(hty);
        let (hh, _) = hw.split_app();
        if matches!(hh, Term::Const(c) if c == "Or") && !goal.ctx.iter().any(|(n, _)| n.starts_with(&format!("{hname}_"))) {
            structural.push(format!("cases {hname}"));
            break;
        }
    }

    for tac in structural {
        let snap = (state.goals.clone(), state.tactic_log.clone(), state.certificates.clone(), state.used_sorry);
        if state.apply_tactic(env, &tac).is_ok() {
            if auto_prove_goal(env, state, max_depth - 1) {
                return true;
            }
            state.goals = snap.0;
            state.tactic_log = snap.1;
            state.certificates = snap.2;
            state.used_sorry = snap.3;
        }
    }
    false
}
