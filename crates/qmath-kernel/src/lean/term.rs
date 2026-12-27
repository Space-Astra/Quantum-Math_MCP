//! Core Dependent Type Theory (Calculus of Inductive Constructions / Mini-Lean 4) Term AST.
//!
//! Supports:
//! - Universes: `Prop` (`Sort 0`), `Type` (`Sort 1`), `Type u` (`Sort (u+1)`)
//! - Dependent products `∀ (x : A), B` (`Pi`) and non-dependent arrows `A → B`
//! - Lambda abstractions `fun (x : A) => body` (`Lam`)
//! - Application `f a`, `let x : T := v; body`, `Nat` literals, and named constants
//! - Capture-avoiding substitution & alpha-equivalence!

use std::collections::BTreeSet;
use std::fmt;

/// Universe level: 0 = Prop, 1 = Type 0 (Type), 2 = Type 1, ...
pub type Level = u32;

/// Core Dependent Type Theory term (used for BOTH expressions/proofs AND types/propositions).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Term {
    /// `Sort 0` = `Prop`, `Sort 1` = `Type`, `Sort (u+1)` = `Type u`.
    Sort(Level),
    /// Local bound/free variable.
    Var(String),
    /// Global constant / inductive type / constructor / axiom / theorem / definition.
    Const(String),
    /// Built-in natural number literal (definitionally equal to `Nat.zero` / `Nat.succ ...`).
    NatLit(u64),
    /// Function application `f a`.
    App(Box<Term>, Box<Term>),
    /// Lambda abstraction `fun (x : ty) => body`.
    Lam {
        param: String,
        ty: Box<Term>,
        body: Box<Term>,
    },
    /// Dependent function type `∀ (x : ty), body` (when `x` not free in `body`, this is `ty → body`).
    Pi {
        param: String,
        ty: Box<Term>,
        body: Box<Term>,
    },
    /// Local definition `let x : ty := val; body`.
    Let {
        name: String,
        ty: Box<Term>,
        val: Box<Term>,
        body: Box<Term>,
    },
}

impl Term {
    pub fn prop() -> Self {
        Term::Sort(0)
    }

    pub fn type0() -> Self {
        Term::Sort(1)
    }

    pub fn var(s: impl Into<String>) -> Self {
        Term::Var(s.into())
    }

    pub fn cnst(s: impl Into<String>) -> Self {
        Term::Const(s.into())
    }

    pub fn app(f: Term, a: Term) -> Self {
        Term::App(Box::new(f), Box::new(a))
    }

    pub fn app2(f: Term, a: Term, b: Term) -> Self {
        Term::app(Term::app(f, a), b)
    }

    pub fn app3(f: Term, a: Term, b: Term, c: Term) -> Self {
        Term::app(Term::app2(f, a, b), c)
    }

    pub fn app_many(mut f: Term, args: Vec<Term>) -> Self {
        for a in args {
            f = Term::app(f, a);
        }
        f
    }

    pub fn arrow(a: Term, b: Term) -> Self {
        Term::Pi {
            param: "_".into(),
            ty: Box::new(a),
            body: Box::new(b),
        }
    }

    pub fn pi(param: impl Into<String>, ty: Term, body: Term) -> Self {
        Term::Pi {
            param: param.into(),
            ty: Box::new(ty),
            body: Box::new(body),
        }
    }

    pub fn lam(param: impl Into<String>, ty: Term, body: Term) -> Self {
        Term::Lam {
            param: param.into(),
            ty: Box::new(ty),
            body: Box::new(body),
        }
    }

    pub fn eq(ty: Term, lhs: Term, rhs: Term) -> Self {
        Term::app3(Term::cnst("Eq"), ty, lhs, rhs)
    }

    pub fn and(a: Term, b: Term) -> Self {
        Term::app2(Term::cnst("And"), a, b)
    }

    pub fn or(a: Term, b: Term) -> Self {
        Term::app2(Term::cnst("Or"), a, b)
    }

    pub fn iff(a: Term, b: Term) -> Self {
        Term::app2(Term::cnst("Iff"), a, b)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn not(a: Term) -> Self {
        Term::app(Term::cnst("Not"), a)
    }

    pub fn exists(var: impl Into<String>, ty: Term, body: Term) -> Self {
        let v = var.into();
        Term::app2(Term::cnst("Exists"), ty.clone(), Term::lam(v, ty, body))
    }

    /// Unwrap head and arguments of nested applications: `((f a) b) c` -> `(f, [a, b, c])`.
    pub fn split_app(&self) -> (&Term, Vec<&Term>) {
        let mut args = Vec::new();
        let mut cur = self;
        while let Term::App(f, a) = cur {
            args.push(a.as_ref());
            cur = f.as_ref();
        }
        args.reverse();
        (cur, args)
    }

    /// Free variables occurring in this term.
    pub fn free_vars(&self) -> BTreeSet<String> {
        let mut s = BTreeSet::new();
        self.collect_fv(&mut BTreeSet::new(), &mut s);
        s
    }

    fn collect_fv(&self, bound: &mut BTreeSet<String>, out: &mut BTreeSet<String>) {
        match self {
            Term::Sort(_) | Term::Const(_) | Term::NatLit(_) => {}
            Term::Var(v) => {
                if !bound.contains(v) {
                    out.insert(v.clone());
                }
            }
            Term::App(f, a) => {
                f.collect_fv(bound, out);
                a.collect_fv(bound, out);
            }
            Term::Lam { param, ty, body } | Term::Pi { param, ty, body } => {
                ty.collect_fv(bound, out);
                let inserted = bound.insert(param.clone());
                body.collect_fv(bound, out);
                if inserted {
                    bound.remove(param);
                }
            }
            Term::Let { name, ty, val, body } => {
                ty.collect_fv(bound, out);
                val.collect_fv(bound, out);
                let inserted = bound.insert(name.clone());
                body.collect_fv(bound, out);
                if inserted {
                    bound.remove(name);
                }
            }
        }
    }

    pub fn has_free_var(&self, name: &str) -> bool {
        match self {
            Term::Sort(_) | Term::Const(_) | Term::NatLit(_) => false,
            Term::Var(v) => v == name,
            Term::App(f, a) => f.has_free_var(name) || a.has_free_var(name),
            Term::Lam { param, ty, body } | Term::Pi { param, ty, body } => {
                ty.has_free_var(name) || (param != name && body.has_free_var(name))
            }
            Term::Let { name: lname, ty, val, body } => {
                ty.has_free_var(name)
                    || val.has_free_var(name)
                    || (lname != name && body.has_free_var(name))
            }
        }
    }

    /// Capture-avoiding substitution `self[target := repl]`.
    pub fn subst(&self, target: &str, repl: &Term) -> Term {
        if target == "_" || !self.has_free_var(target) {
            return self.clone();
        }
        let repl_fv = repl.free_vars();
        self.subst_inner(target, repl, &repl_fv)
    }

    fn subst_inner(&self, target: &str, repl: &Term, repl_fv: &BTreeSet<String>) -> Term {
        match self {
            Term::Sort(_) | Term::Const(_) | Term::NatLit(_) => self.clone(),
            Term::Var(v) => {
                if v == target {
                    repl.clone()
                } else {
                    self.clone()
                }
            }
            Term::App(f, a) => Term::App(
                Box::new(f.subst_inner(target, repl, repl_fv)),
                Box::new(a.subst_inner(target, repl, repl_fv)),
            ),
            Term::Lam { param, ty, body } => {
                let new_ty = Box::new(ty.subst_inner(target, repl, repl_fv));
                if param == target {
                    Term::Lam { param: param.clone(), ty: new_ty, body: body.clone() }
                } else if repl_fv.contains(param) && body.has_free_var(target) {
                    let fresh = fresh_name(param, &body.free_vars(), repl_fv);
                    let renamed_body = body.subst_inner(param, &Term::var(&fresh), &BTreeSet::new());
                    Term::Lam {
                        param: fresh,
                        ty: new_ty,
                        body: Box::new(renamed_body.subst_inner(target, repl, repl_fv)),
                    }
                } else {
                    Term::Lam {
                        param: param.clone(),
                        ty: new_ty,
                        body: Box::new(body.subst_inner(target, repl, repl_fv)),
                    }
                }
            }
            Term::Pi { param, ty, body } => {
                let new_ty = Box::new(ty.subst_inner(target, repl, repl_fv));
                if param == target {
                    Term::Pi { param: param.clone(), ty: new_ty, body: body.clone() }
                } else if repl_fv.contains(param) && body.has_free_var(target) {
                    let fresh = fresh_name(param, &body.free_vars(), repl_fv);
                    let renamed_body = body.subst_inner(param, &Term::var(&fresh), &BTreeSet::new());
                    Term::Pi {
                        param: fresh,
                        ty: new_ty,
                        body: Box::new(renamed_body.subst_inner(target, repl, repl_fv)),
                    }
                } else {
                    Term::Pi {
                        param: param.clone(),
                        ty: new_ty,
                        body: Box::new(body.subst_inner(target, repl, repl_fv)),
                    }
                }
            }
            Term::Let { name, ty, val, body } => {
                let new_ty = Box::new(ty.subst_inner(target, repl, repl_fv));
                let new_val = Box::new(val.subst_inner(target, repl, repl_fv));
                if name == target {
                    Term::Let { name: name.clone(), ty: new_ty, val: new_val, body: body.clone() }
                } else if repl_fv.contains(name) && body.has_free_var(target) {
                    let fresh = fresh_name(name, &body.free_vars(), repl_fv);
                    let renamed_body = body.subst_inner(name, &Term::var(&fresh), &BTreeSet::new());
                    Term::Let {
                        name: fresh,
                        ty: new_ty,
                        val: new_val,
                        body: Box::new(renamed_body.subst_inner(target, repl, repl_fv)),
                    }
                } else {
                    Term::Let {
                        name: name.clone(),
                        ty: new_ty,
                        val: new_val,
                        body: Box::new(body.subst_inner(target, repl, repl_fv)),
                    }
                }
            }
        }
    }

    /// Replace all occurrences of subterm `from` with `to` (used by `rw`).
    pub fn replace_subterm(&self, from: &Term, to: &Term) -> Term {
        if self == from {
            return to.clone();
        }
        match self {
            Term::App(f, a) => Term::App(
                Box::new(f.replace_subterm(from, to)),
                Box::new(a.replace_subterm(from, to)),
            ),
            Term::Lam { param, ty, body } => Term::Lam {
                param: param.clone(),
                ty: Box::new(ty.replace_subterm(from, to)),
                body: Box::new(body.replace_subterm(from, to)),
            },
            Term::Pi { param, ty, body } => Term::Pi {
                param: param.clone(),
                ty: Box::new(ty.replace_subterm(from, to)),
                body: Box::new(body.replace_subterm(from, to)),
            },
            Term::Let { name, ty, val, body } => Term::Let {
                name: name.clone(),
                ty: Box::new(ty.replace_subterm(from, to)),
                val: Box::new(val.replace_subterm(from, to)),
                body: Box::new(body.replace_subterm(from, to)),
            },
            _ => self.clone(),
        }
    }

    /// Alpha-equivalence check up to bound variable renaming.
    pub fn alpha_eq(&self, other: &Term) -> bool {
        alpha_eq_rec(self, other, &[], &[])
    }

    /// Pretty-print in authentic Lean 4 notation!
    pub fn pretty(&self) -> String {
        pretty_prec(self, 0)
    }

    /// Convert arithmetic / relational term into standard CAS/SMT formula string (for `ring`, `linarith`, `omega`, `nlinarith`).
    pub fn to_arith_string(&self) -> Option<String> {
        let (head, args) = self.split_app();
        if let Term::Const(name) = head {
            match (name.as_str(), args.len()) {
                ("Eq", 3) => return Some(format!("({}) = ({})", args[1].to_arith_string()?, args[2].to_arith_string()?)),
                ("Ne", 3) => return Some(format!("({}) != ({})", args[1].to_arith_string()?, args[2].to_arith_string()?)),
                ("LT" | "Nat.lt" | "Int.lt" | "Real.lt", 2) => return Some(format!("({}) < ({})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("LE" | "Nat.le" | "Int.le" | "Real.le", 2) => return Some(format!("({}) <= ({})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("GT", 2) => return Some(format!("({}) > ({})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("GE", 2) => return Some(format!("({}) >= ({})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Not", 1) => return Some(format!("~({})", args[0].to_arith_string()?)),
                ("And", 2) => return Some(format!("(({}) & ({}))", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Or", 2) => return Some(format!("(({}) | ({}))", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Iff", 2) => return Some(format!("(({}) <-> ({}))", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Nat.add" | "Int.add" | "Real.add" | "Add", 2) => return Some(format!("({} + {})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Nat.sub" | "Int.sub" | "Real.sub" | "Sub", 2) => return Some(format!("({} - {})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Nat.mul" | "Int.mul" | "Real.mul" | "Mul", 2) => return Some(format!("({} * {})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Nat.mod", 2) => return Some(format!("mod({}, {})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Div" | "Real.div", 2) => return Some(format!("({} / {})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Pow" | "Nat.pow" | "Real.pow", 2) => return Some(format!("({} ^ {})", args[0].to_arith_string()?, args[1].to_arith_string()?)),
                ("Neg" | "Int.neg" | "Real.neg", 1) => return Some(format!("(-({}))", args[0].to_arith_string()?)),
                ("Nat.succ", 1) => return Some(format!("({} + 1)", args[0].to_arith_string()?)),
                ("Nat.zero", 0) => return Some("0".into()),
                ("True", 0) => return Some("true".into()),
                ("False", 0) => return Some("false".into()),
                _ => {}
            }
        }
        match self {
            Term::NatLit(n) => Some(n.to_string()),
            Term::Var(s) => Some(s.clone()),
            Term::Pi { param, ty, body } if param == "_" || !body.has_free_var(param) => {
                Some(format!("(({}) -> ({}))", ty.to_arith_string()?, body.to_arith_string()?))
            }
            _ => None,
        }
    }
}

fn fresh_name(base: &str, a: &BTreeSet<String>, b: &BTreeSet<String>) -> String {
    let clean = base.trim_end_matches(|c: char| c.is_ascii_digit() || c == '\'');
    let root = if clean.is_empty() { "x" } else { clean };
    for k in 1..10_000 {
        let cand = format!("{root}{k}");
        if !a.contains(&cand) && !b.contains(&cand) {
            return cand;
        }
    }
    format!("{root}_fresh")
}

fn alpha_eq_rec(a: &Term, b: &Term, env_a: &[String], env_b: &[String]) -> bool {
    match (a, b) {
        (Term::Sort(u), Term::Sort(v)) => u == v,
        (Term::Const(x), Term::Const(y)) => x == y,
        (Term::NatLit(x), Term::NatLit(y)) => x == y,
        (Term::Var(x), Term::Var(y)) => {
            let pa = env_a.iter().rposition(|n| n == x);
            let pb = env_b.iter().rposition(|n| n == y);
            match (pa, pb) {
                (Some(ia), Some(ib)) => (env_a.len() - ia) == (env_b.len() - ib),
                (None, None) => x == y,
                _ => false,
            }
        }
        (Term::App(f1, a1), Term::App(f2, a2)) => {
            alpha_eq_rec(f1, f2, env_a, env_b) && alpha_eq_rec(a1, a2, env_a, env_b)
        }
        (
            Term::Lam { param: p1, ty: t1, body: b1 },
            Term::Lam { param: p2, ty: t2, body: b2 },
        )
        | (
            Term::Pi { param: p1, ty: t1, body: b1 },
            Term::Pi { param: p2, ty: t2, body: b2 },
        ) => {
            if !alpha_eq_rec(t1, t2, env_a, env_b) {
                return false;
            }
            let mut na = env_a.to_vec();
            let mut nb = env_b.to_vec();
            na.push(p1.clone());
            nb.push(p2.clone());
            alpha_eq_rec(b1, b2, &na, &nb)
        }
        (
            Term::Let { name: n1, ty: t1, val: v1, body: b1 },
            Term::Let { name: n2, ty: t2, val: v2, body: b2 },
        ) => {
            if !alpha_eq_rec(t1, t2, env_a, env_b) || !alpha_eq_rec(v1, v2, env_a, env_b) {
                return false;
            }
            let mut na = env_a.to_vec();
            let mut nb = env_b.to_vec();
            na.push(n1.clone());
            nb.push(n2.clone());
            alpha_eq_rec(b1, b2, &na, &nb)
        }
        _ => false,
    }
}

fn pretty_prec(t: &Term, parent_prec: u8) -> String {
    // Pretty sugar for standard Lean 4 connectives & operators
    let (head, args) = t.split_app();
    if let Term::Const(name) = head {
        match (name.as_str(), args.len()) {
            ("And", 2) => return wrap_p(format!("{} ∧ {}", pretty_prec(args[0], 35), pretty_prec(args[1], 34)), 34, parent_prec),
            ("Or", 2) => return wrap_p(format!("{} ∨ {}", pretty_prec(args[0], 30), pretty_prec(args[1], 29)), 29, parent_prec),
            ("Iff", 2) => return wrap_p(format!("{} ↔ {}", pretty_prec(args[0], 20), pretty_prec(args[1], 20)), 20, parent_prec),
            ("Not", 1) => return wrap_p(format!("¬{}", pretty_prec(args[0], 40)), 40, parent_prec),
            ("Eq", 3) => return wrap_p(format!("{} = {}", pretty_prec(args[1], 50), pretty_prec(args[2], 50)), 50, parent_prec),
            ("Ne", 3) => return wrap_p(format!("{} ≠ {}", pretty_prec(args[1], 50), pretty_prec(args[2], 50)), 50, parent_prec),
            ("LT" | "Nat.lt" | "Int.lt" | "Real.lt", 2) => return wrap_p(format!("{} < {}", pretty_prec(args[0], 50), pretty_prec(args[1], 50)), 50, parent_prec),
            ("LE" | "Nat.le" | "Int.le" | "Real.le", 2) => return wrap_p(format!("{} ≤ {}", pretty_prec(args[0], 50), pretty_prec(args[1], 50)), 50, parent_prec),
            ("GT", 2) => return wrap_p(format!("{} > {}", pretty_prec(args[0], 50), pretty_prec(args[1], 50)), 50, parent_prec),
            ("GE", 2) => return wrap_p(format!("{} ≥ {}", pretty_prec(args[0], 50), pretty_prec(args[1], 50)), 50, parent_prec),
            ("Add" | "Nat.add" | "Int.add" | "Real.add", 2) => return wrap_p(format!("{} + {}", pretty_prec(args[0], 65), pretty_prec(args[1], 66)), 65, parent_prec),
            ("Sub" | "Nat.sub" | "Int.sub" | "Real.sub", 2) => return wrap_p(format!("{} - {}", pretty_prec(args[0], 65), pretty_prec(args[1], 66)), 65, parent_prec),
            ("Mul" | "Nat.mul" | "Int.mul" | "Real.mul", 2) => return wrap_p(format!("{} * {}", pretty_prec(args[0], 70), pretty_prec(args[1], 71)), 70, parent_prec),
            ("Nat.mod", 2) => return wrap_p(format!("{} % {}", pretty_prec(args[0], 70), pretty_prec(args[1], 71)), 70, parent_prec),
            ("Div" | "Real.div", 2) => return wrap_p(format!("{} / {}", pretty_prec(args[0], 70), pretty_prec(args[1], 71)), 70, parent_prec),
            ("Prod.mk", 2) => return format!("⟨{}, {}⟩", args[0].pretty(), args[1].pretty()),
            ("Prod.mk", 4) => return format!("⟨{}, {}⟩", args[2].pretty(), args[3].pretty()),
            ("List.nil", 0) => return "[]".into(),
            ("List.cons", 2) => return wrap_p(format!("{} :: {}", pretty_prec(args[0], 68), pretty_prec(args[1], 67)), 67, parent_prec),
            ("ite", 3) => return wrap_p(format!("if {} then {} else {}", args[0].pretty(), args[1].pretty(), args[2].pretty()), 10, parent_prec),
            ("ite", 4) => return wrap_p(format!("if {} then {} else {}", args[1].pretty(), args[2].pretty(), args[3].pretty()), 10, parent_prec),
            ("Pow" | "Nat.pow" | "Real.pow", 2) => return wrap_p(format!("{}^{}", pretty_prec(args[0], 81), pretty_prec(args[1], 80)), 80, parent_prec),
            ("Neg" | "Int.neg" | "Real.neg", 1) => return wrap_p(format!("-{}", pretty_prec(args[0], 75)), 75, parent_prec),
            ("Exists", 2) => {
                if let Term::Lam { param, ty, body } = args[1] {
                    return wrap_p(format!("∃ ({param} : {}), {}", ty.pretty(), body.pretty()), 10, parent_prec);
                }
            }
            ("Nat.zero", 0) => return "0".into(),
            _ => {}
        }
    }

    match t {
        Term::Sort(0) => "Prop".into(),
        Term::Sort(1) => "Type".into(),
        Term::Sort(u) => format!("Type {}", u - 1),
        Term::Var(s) | Term::Const(s) => s.clone(),
        Term::NatLit(n) => n.to_string(),
        Term::App(f, a) => {
            let s = format!("{} {}", pretty_prec(f, 90), pretty_prec(a, 91));
            wrap_p(s, 90, parent_prec)
        }
        Term::Lam { param, ty, body } => {
            let s = format!("fun ({param} : {}) => {}", ty.pretty(), body.pretty());
            wrap_p(s, 10, parent_prec)
        }
        Term::Pi { param, ty, body } => {
            if param == "_" || !body.has_free_var(param) {
                let s = format!("{} → {}", pretty_prec(ty, 26), pretty_prec(body, 25));
                wrap_p(s, 25, parent_prec)
            } else {
                let s = format!("∀ ({param} : {}), {}", ty.pretty(), body.pretty());
                wrap_p(s, 10, parent_prec)
            }
        }
        Term::Let { name, ty, val, body } => {
            let s = format!("let {name} : {} := {}; {}", ty.pretty(), val.pretty(), body.pretty());
            wrap_p(s, 10, parent_prec)
        }
    }
}

fn wrap_p(s: String, prec: u8, parent_prec: u8) -> String {
    if prec < parent_prec { format!("({s})") } else { s }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.pretty())
    }
}
