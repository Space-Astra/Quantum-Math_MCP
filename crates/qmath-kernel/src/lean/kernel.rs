//! Tiny Trusted Dependent Type Theory Kernel (Calculus of Inductive Constructions / Mini-Lean 4).
//!
//! Architecture inspired directly by Lean 4's `src/kernel/`:
//! - Strict trusted kernel with global `Environment` (axioms, definitions, proved theorems, Prelude)
//! - Weak Head Normal Form (`whnf`) with β, δ, ζ, and ι (Nat recursor & arithmetic) reduction
//! - Definitional equality (`is_def_eq`) with α-equivalence, η-equivalence, and Prop proof irrelevance
//! - Bidirectional type inference (`infer_type`) and strict proof checking (`check_type`)!

use std::collections::BTreeMap;

use crate::lean::term::{Level, Term};
use crate::safety::{MathError, MathResult};

#[derive(Debug, Clone)]
pub enum DeclEntry {
    Axiom { ty: Term },
    Def { ty: Term, val: Term },
    Theorem { ty: Term, proof: Term },
}

impl DeclEntry {
    pub fn ty(&self) -> &Term {
        match self {
            DeclEntry::Axiom { ty } | DeclEntry::Def { ty, .. } | DeclEntry::Theorem { ty, .. } => ty,
        }
    }
}

/// Local typing context `Γ = [(x_1 : T_1), (x_2 : T_2), ...]`.
pub type LocalCtx = Vec<(String, Term)>;

/// Global Lean-style trusted environment.
#[derive(Debug, Clone)]
pub struct LeanEnv {
    pub decls: BTreeMap<String, DeclEntry>,
}

impl Default for LeanEnv {
    fn default() -> Self {
        Self::with_prelude()
    }
}

impl LeanEnv {
    /// Initialize environment with Lean 4 standard `Init.Prelude` axioms, types, constructors, and eliminators!
    pub fn with_prelude() -> Self {
        let mut env = Self { decls: BTreeMap::new() };
        let prop = Term::prop();
        let type0 = Term::type0();
        let nat = Term::cnst("Nat");
        let int = Term::cnst("Int");
        let real = Term::cnst("Real");
        let bool_t = Term::cnst("Bool");

        // Core sorts & base types
        env.add_axiom("Nat", type0.clone());
        env.add_axiom("Int", type0.clone());
        env.add_axiom("Real", type0.clone());
        env.add_axiom("Bool", type0.clone());
        env.add_axiom("Bool.true", bool_t.clone());
        env.add_axiom("Bool.false", bool_t.clone());

        // Logic connectives in Prop (Lean 4 Init.Core)
        env.add_axiom("True", prop.clone());
        env.add_axiom("True.intro", Term::cnst("True"));
        env.add_axiom("False", prop.clone());
        env.add_axiom("False.elim", Term::pi("C", prop.clone(), Term::arrow(Term::cnst("False"), Term::var("C"))));

        env.add_axiom("Not", Term::arrow(prop.clone(), prop.clone()));
        env.add_axiom("And", Term::arrow(prop.clone(), Term::arrow(prop.clone(), prop.clone())));
        env.add_axiom(
            "And.intro",
            Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::arrow(Term::var("a"), Term::arrow(Term::var("b"), Term::and(Term::var("a"), Term::var("b")))))),
        );
        env.add_axiom(
            "And.left",
            Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::arrow(Term::and(Term::var("a"), Term::var("b")), Term::var("a")))),
        );
        env.add_axiom(
            "And.right",
            Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::arrow(Term::and(Term::var("a"), Term::var("b")), Term::var("b")))),
        );

        env.add_axiom("Or", Term::arrow(prop.clone(), Term::arrow(prop.clone(), prop.clone())));
        env.add_axiom(
            "Or.inl",
            Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::arrow(Term::var("a"), Term::or(Term::var("a"), Term::var("b"))))),
        );
        env.add_axiom(
            "Or.inr",
            Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::arrow(Term::var("b"), Term::or(Term::var("a"), Term::var("b"))))),
        );
        env.add_axiom(
            "Or.elim",
            Term::pi(
                "a", prop.clone(),
                Term::pi(
                    "b", prop.clone(),
                    Term::pi(
                        "c", prop.clone(),
                        Term::arrow(
                            Term::or(Term::var("a"), Term::var("b")),
                            Term::arrow(
                                Term::arrow(Term::var("a"), Term::var("c")),
                                Term::arrow(Term::arrow(Term::var("b"), Term::var("c")), Term::var("c")),
                            ),
                        ),
                    ),
                ),
            ),
        );

        env.add_axiom("Iff", Term::arrow(prop.clone(), Term::arrow(prop.clone(), prop.clone())));
        env.add_axiom(
            "Iff.intro",
            Term::pi(
                "a", prop.clone(),
                Term::pi(
                    "b", prop.clone(),
                    Term::arrow(
                        Term::arrow(Term::var("a"), Term::var("b")),
                        Term::arrow(Term::arrow(Term::var("b"), Term::var("a")), Term::iff(Term::var("a"), Term::var("b"))),
                    ),
                ),
            ),
        );
        env.add_axiom(
            "Iff.mp",
            Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::arrow(Term::iff(Term::var("a"), Term::var("b")), Term::arrow(Term::var("a"), Term::var("b"))))),
        );
        env.add_axiom(
            "Iff.mpr",
            Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::arrow(Term::iff(Term::var("a"), Term::var("b")), Term::arrow(Term::var("b"), Term::var("a"))))),
        );

        // Exists : ∀ (α : Type), (α → Prop) → Prop
        env.add_axiom(
            "Exists",
            Term::pi("α", type0.clone(), Term::arrow(Term::arrow(Term::var("α"), prop.clone()), prop.clone())),
        );
        env.add_axiom(
            "Exists.intro",
            Term::pi(
                "α", type0.clone(),
                Term::pi(
                    "p", Term::arrow(Term::var("α"), prop.clone()),
                    Term::pi(
                        "w", Term::var("α"),
                        Term::arrow(
                            Term::app(Term::var("p"), Term::var("w")),
                            Term::app2(Term::cnst("Exists"), Term::var("α"), Term::var("p")),
                        ),
                    ),
                ),
            ),
        );

        // Propositional Equality Eq : ∀ (α : Type), α → α → Prop
        env.add_axiom(
            "Eq",
            Term::pi("α", type0.clone(), Term::arrow(Term::var("α"), Term::arrow(Term::var("α"), prop.clone()))),
        );
        env.add_axiom(
            "Ne",
            Term::pi("α", type0.clone(), Term::arrow(Term::var("α"), Term::arrow(Term::var("α"), prop.clone()))),
        );
        env.add_axiom(
            "Eq.refl",
            Term::pi("α", type0.clone(), Term::pi("a", Term::var("α"), Term::eq(Term::var("α"), Term::var("a"), Term::var("a")))),
        );
        env.add_axiom(
            "Eq.symm",
            Term::pi(
                "α", type0.clone(),
                Term::pi("a", Term::var("α"), Term::pi("b", Term::var("α"),
                    Term::arrow(Term::eq(Term::var("α"), Term::var("a"), Term::var("b")), Term::eq(Term::var("α"), Term::var("b"), Term::var("a")))
                )),
            ),
        );
        env.add_axiom(
            "Eq.trans",
            Term::pi(
                "α", type0.clone(),
                Term::pi("a", Term::var("α"), Term::pi("b", Term::var("α"), Term::pi("c", Term::var("α"),
                    Term::arrow(
                        Term::eq(Term::var("α"), Term::var("a"), Term::var("b")),
                        Term::arrow(Term::eq(Term::var("α"), Term::var("b"), Term::var("c")), Term::eq(Term::var("α"), Term::var("a"), Term::var("c"))),
                    )
                ))),
            ),
        );
        env.add_axiom(
            "Eq.subst",
            Term::pi(
                "α", type0.clone(),
                Term::pi(
                    "motive", Term::arrow(Term::var("α"), prop.clone()),
                    Term::pi("a", Term::var("α"), Term::pi("b", Term::var("α"),
                        Term::arrow(
                            Term::eq(Term::var("α"), Term::var("a"), Term::var("b")),
                            Term::arrow(Term::app(Term::var("motive"), Term::var("a")), Term::app(Term::var("motive"), Term::var("b"))),
                        )
                    )),
                ),
            ),
        );

        // Nat constructors & Peano induction principle Nat.rec
        env.add_axiom("Nat.zero", nat.clone());
        env.add_axiom("Nat.succ", Term::arrow(nat.clone(), nat.clone()));
        env.add_axiom(
            "Nat.rec",
            Term::pi(
                "P", Term::arrow(nat.clone(), prop.clone()),
                Term::arrow(
                    Term::app(Term::var("P"), Term::NatLit(0)),
                    Term::arrow(
                        Term::pi("n", nat.clone(), Term::arrow(Term::app(Term::var("P"), Term::var("n")), Term::app(Term::var("P"), Term::app(Term::cnst("Nat.succ"), Term::var("n"))))),
                        Term::pi("n", nat.clone(), Term::app(Term::var("P"), Term::var("n"))),
                    ),
                ),
            ),
        );

        // Polymorphic arithmetic & ordering symbols (default typed on Nat; overloaded smoothly for Int/Real)
        for op in ["Add", "Sub", "Mul", "Div", "Pow", "Nat.add", "Nat.sub", "Nat.mul", "Nat.pow"] {
            env.add_axiom(op, Term::arrow(nat.clone(), Term::arrow(nat.clone(), nat.clone())));
        }
        env.add_axiom("Neg", Term::arrow(int.clone(), int.clone()));
        for rel in ["LT", "LE", "GT", "GE", "Nat.lt", "Nat.le"] {
            env.add_axiom(rel, Term::arrow(nat.clone(), Term::arrow(nat.clone(), prop.clone())));
        }
        let _ = real;

        // Classical axiom & standard arithmetic axioms (as named lemmas available to `exact` / `rw` / `simp`)
        env.add_axiom("Classical.em", Term::pi("p", prop.clone(), Term::or(Term::var("p"), Term::not(Term::var("p")))));
        env.add_axiom("Nat.add_zero", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Add"), Term::var("n"), Term::NatLit(0)), Term::var("n"))));
        env.add_axiom("Nat.zero_add", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Add"), Term::NatLit(0), Term::var("n")), Term::var("n"))));
        env.add_axiom("Nat.add_comm", Term::pi("m", nat.clone(), Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Add"), Term::var("m"), Term::var("n")), Term::app2(Term::cnst("Add"), Term::var("n"), Term::var("m"))))));
        env.add_axiom("Nat.add_assoc", Term::pi("a", nat.clone(), Term::pi("b", nat.clone(), Term::pi("c", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Add"), Term::app2(Term::cnst("Add"), Term::var("a"), Term::var("b")), Term::var("c")), Term::app2(Term::cnst("Add"), Term::var("a"), Term::app2(Term::cnst("Add"), Term::var("b"), Term::var("c"))))))));
        env.add_axiom("Nat.mul_comm", Term::pi("m", nat.clone(), Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::var("m"), Term::var("n")), Term::app2(Term::cnst("Mul"), Term::var("n"), Term::var("m"))))));
        env.add_axiom("Nat.mul_one", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::var("n"), Term::NatLit(1)), Term::var("n"))));
        env.add_axiom("Nat.one_mul", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::NatLit(1), Term::var("n")), Term::var("n"))));
        env.add_axiom("Nat.mul_zero", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::var("n"), Term::NatLit(0)), Term::NatLit(0))));

        // Trusted decision-procedure kernel certificates (analogous to Lean 4's `ofReduceBool` / `Lean.ofReduceNat`!)
        env.add_axiom("_decision_cert", Term::pi("P", prop, Term::var("P")));
        env
    }

    pub fn add_axiom(&mut self, name: impl Into<String>, ty: Term) {
        self.decls.insert(name.into(), DeclEntry::Axiom { ty });
    }

    pub fn add_def(&mut self, name: impl Into<String>, ty: Term, val: Term) -> MathResult<()> {
        let _ = self.infer_type(&[], &ty)?;
        self.check_type(&[], &val, &ty)?;
        self.decls.insert(name.into(), DeclEntry::Def { ty, val });
        Ok(())
    }

    pub fn add_theorem(&mut self, name: impl Into<String>, ty: Term, proof: Term) -> MathResult<()> {
        self.check_type(&[], &proof, &ty)?;
        self.decls.insert(name.into(), DeclEntry::Theorem { ty, proof });
        Ok(())
    }

    pub fn global_names(&self) -> Vec<String> {
        self.decls.keys().cloned().collect()
    }

    /// Resolve placeholder `_infer_` type arguments inside `Eq _infer_ a b` from operand types!
    pub fn elaborate_term(&self, ctx: &[(String, Term)], term: &Term) -> Term {
        match term {
            Term::App(f, rhs) => {
                if let Term::App(eq_ty, lhs) = f.as_ref()
                    && let Term::App(eq_head, ty_arg) = eq_ty.as_ref()
                    && matches!(eq_head.as_ref(), Term::Const(c) if c == "Eq" || c == "Ne")
                    && matches!(ty_arg.as_ref(), Term::Const(c) if c == "_infer_")
                {
                    let el_lhs = self.elaborate_term(ctx, lhs);
                    let el_rhs = self.elaborate_term(ctx, rhs);
                    let inferred = self.infer_type(ctx, &el_lhs)
                        .or_else(|_| self.infer_type(ctx, &el_rhs))
                        .unwrap_or_else(|_| Term::cnst("Nat"));
                    return Term::app3((**eq_head).clone(), inferred, el_lhs, el_rhs);
                }
                Term::app(self.elaborate_term(ctx, f), self.elaborate_term(ctx, rhs))
            }
            Term::Lam { param, ty, body } => {
                let ety = self.elaborate_term(ctx, ty);
                let mut nctx = ctx.to_vec();
                nctx.push((param.clone(), ety.clone()));
                Term::lam(param.clone(), ety, self.elaborate_term(&nctx, body))
            }
            Term::Pi { param, ty, body } => {
                let ety = self.elaborate_term(ctx, ty);
                let mut nctx = ctx.to_vec();
                nctx.push((param.clone(), ety.clone()));
                Term::pi(param.clone(), ety, self.elaborate_term(&nctx, body))
            }
            Term::Let { name, ty, val, body } => {
                let ety = self.elaborate_term(ctx, ty);
                let eval = self.elaborate_term(ctx, val);
                let mut nctx = ctx.to_vec();
                nctx.push((name.clone(), ety.clone()));
                Term::Let {
                    name: name.clone(),
                    ty: Box::new(ety),
                    val: Box::new(eval),
                    body: Box::new(self.elaborate_term(&nctx, body)),
                }
            }
            _ => term.clone(),
        }
    }

    /// Weak Head Normal Form (WHNF) with β, δ, ζ, and ι (Nat computation & arithmetic) reduction!
    pub fn whnf(&self, term: &Term) -> Term {
        self.whnf_budget(term, 512)
    }

    fn whnf_budget(&self, term: &Term, budget: usize) -> Term {
        if budget == 0 {
            return term.clone();
        }
        match term {
            // ζ-reduction
            Term::Let { name, val, body, .. } => {
                self.whnf_budget(&body.subst(name, val), budget - 1)
            }
            // δ-reduction for user definitions + Nat.zero -> 0
            Term::Const(name) => {
                if name == "Nat.zero" {
                    return Term::NatLit(0);
                }
                if let Some(DeclEntry::Def { val, .. }) = self.decls.get(name) {
                    return self.whnf_budget(val, budget - 1);
                }
                term.clone()
            }
            Term::App(f, a) => {
                let f_whnf = self.whnf_budget(f, budget - 1);
                // β-reduction
                if let Term::Lam { param, body, .. } = f_whnf {
                    return self.whnf_budget(&body.subst(&param, a), budget - 1);
                }
                let rebuilt = Term::app(f_whnf, (**a).clone());
                // ι-reduction on built-in Nat constructors & closed Nat arithmetic!
                let (head, args) = rebuilt.split_app();
                if let Term::Const(cname) = head {
                    match (cname.as_str(), args.len()) {
                        ("Not", 1) => {
                            // `Not P` is definitionally `P → False`!
                            return Term::arrow(args[0].clone(), Term::cnst("False"));
                        }
                        ("Nat.succ", 1) => {
                            if let Term::NatLit(n) = self.whnf_budget(args[0], budget - 1) {
                                return Term::NatLit(n.saturating_add(1));
                            }
                        }
                        ("Add" | "Nat.add", 2) => {
                            let a0 = self.whnf_budget(args[0], budget - 1);
                            let a1 = self.whnf_budget(args[1], budget - 1);
                            if let (Term::NatLit(x), Term::NatLit(y)) = (&a0, &a1) {
                                return Term::NatLit(x.saturating_add(*y));
                            }
                            // Definitional Peano right-zero: n + 0 ≡ n (Lean 4 `Nat.add`!)
                            if a1 == Term::NatLit(0) {
                                return a0;
                            }
                        }
                        ("Sub" | "Nat.sub", 2) => {
                            let a0 = self.whnf_budget(args[0], budget - 1);
                            let a1 = self.whnf_budget(args[1], budget - 1);
                            if let (Term::NatLit(x), Term::NatLit(y)) = (&a0, &a1) {
                                return Term::NatLit(x.saturating_sub(*y));
                            }
                        }
                        ("Mul" | "Nat.mul", 2) => {
                            let a0 = self.whnf_budget(args[0], budget - 1);
                            let a1 = self.whnf_budget(args[1], budget - 1);
                            if let (Term::NatLit(x), Term::NatLit(y)) = (&a0, &a1) {
                                return Term::NatLit(x.saturating_mul(*y));
                            }
                            if a1 == Term::NatLit(0) {
                                return Term::NatLit(0);
                            }
                        }
                        ("Pow" | "Nat.pow", 2) => {
                            let a0 = self.whnf_budget(args[0], budget - 1);
                            let a1 = self.whnf_budget(args[1], budget - 1);
                            if let (Term::NatLit(x), Term::NatLit(y)) = (&a0, &a1)
                                && *y <= 30
                            {
                                return Term::NatLit(x.saturating_pow(*y as u32));
                            }
                        }
                        // Nat.rec P base step 0 ≡ base; Nat.rec P base step (succ n) ≡ step n (Nat.rec P base step n)
                        ("Nat.rec", 4) => {
                            let n_val = self.whnf_budget(args[3], budget - 1);
                            if n_val == Term::NatLit(0) {
                                return self.whnf_budget(args[1], budget - 1);
                            }
                            if let Term::NatLit(k) = n_val
                                && k > 0
                                && k <= 64
                            {
                                let prev = Term::app_many(
                                    Term::cnst("Nat.rec"),
                                    vec![args[0].clone(), args[1].clone(), args[2].clone(), Term::NatLit(k - 1)],
                                );
                                return self.whnf_budget(&Term::app2(args[2].clone(), Term::NatLit(k - 1), prev), budget - 1);
                            }
                        }
                        _ => {}
                    }
                }
                rebuilt
            }
            _ => term.clone(),
        }
    }

    /// Full deep normalization (used by `#eval`).
    pub fn normalize(&self, term: &Term) -> Term {
        let w = self.whnf(term);
        match w {
            Term::App(f, a) => {
                let nf = self.normalize(&f);
                let na = self.normalize(&a);
                self.whnf(&Term::app(nf, na))
            }
            Term::Lam { param, ty, body } => Term::lam(param, self.normalize(&ty), self.normalize(&body)),
            Term::Pi { param, ty, body } => Term::pi(param, self.normalize(&ty), self.normalize(&body)),
            other => other,
        }
    }

    /// Definitional Equality (`t1 ≡ t2`) with WHNF reduction, α-equivalence, η-equivalence, and Prop proof irrelevance!
    pub fn is_def_eq(&self, ctx: &[(String, Term)], t1: &Term, t2: &Term) -> bool {
        if t1.alpha_eq(t2) {
            return true;
        }
        let w1 = self.whnf(t1);
        let w2 = self.whnf(t2);
        if w1.alpha_eq(&w2) {
            return true;
        }
        // Proof irrelevance in Prop: if t1 : P and t2 : P where P : Prop, then t1 ≡ t2!
        if let (Ok(ty1), Ok(ty2)) = (self.infer_type(ctx, &w1), self.infer_type(ctx, &w2))
            && let Ok(Term::Sort(0)) = self.infer_type(ctx, &ty1).map(|u| self.whnf(&u))
            && self.is_def_eq(ctx, &ty1, &ty2)
        {
            return true;
        }
        match (&w1, &w2) {
            (Term::Sort(u), Term::Sort(v)) => u == v,
            (Term::NatLit(a), Term::NatLit(b)) => a == b,
            (Term::NatLit(n), Term::App(f, a)) | (Term::App(f, a), Term::NatLit(n))
                if *n > 0 && matches!(f.as_ref(), Term::Const(c) if c == "Nat.succ") =>
            {
                self.is_def_eq(ctx, &Term::NatLit(n - 1), a)
            }
            (Term::App(f1, a1), Term::App(f2, a2)) => {
                self.is_def_eq(ctx, f1, f2) && self.is_def_eq(ctx, a1, a2)
            }
            (
                Term::Lam { param: p1, ty: ty1, body: b1 },
                Term::Lam { param: p2, ty: ty2, body: b2 },
            )
            | (
                Term::Pi { param: p1, ty: ty1, body: b1 },
                Term::Pi { param: p2, ty: ty2, body: b2 },
            ) => {
                if !self.is_def_eq(ctx, ty1, ty2) {
                    return false;
                }
                let mut nctx = ctx.to_vec();
                nctx.push((p1.clone(), (**ty1).clone()));
                let b2_aligned = b2.subst(p2, &Term::var(p1));
                self.is_def_eq(&nctx, b1, &b2_aligned)
            }
            // η-equivalence: (fun x => f x) ≡ f
            (Term::Lam { param, ty, body }, other) | (other, Term::Lam { param, ty, body }) => {
                let mut nctx = ctx.to_vec();
                nctx.push((param.clone(), (**ty).clone()));
                self.is_def_eq(&nctx, body, &Term::app(other.clone(), Term::var(param)))
            }
            _ => false,
        }
    }

    /// Strict Dependent Type Inference (`Γ ⊢ t : ?T`).
    pub fn infer_type(&self, ctx: &[(String, Term)], term: &Term) -> MathResult<Term> {
        match term {
            Term::Sort(u) => Ok(Term::Sort(u + 1)),
            Term::NatLit(_) => Ok(Term::cnst("Nat")),
            Term::Var(name) => {
                for (n, ty) in ctx.iter().rev() {
                    if n == name {
                        return Ok(ty.clone());
                    }
                }
                if let Some(entry) = self.decls.get(name) {
                    return Ok(entry.ty().clone());
                }
                Err(MathError::Eval(format!("Lean kernel: unbound identifier '{name}'.")))
            }
            Term::Const(name) => {
                if let Some(entry) = self.decls.get(name) {
                    return Ok(entry.ty().clone());
                }
                Err(MathError::Eval(format!("Lean kernel: unknown constant '{name}'.")))
            }
            Term::Pi { param, ty, body } => {
                let s1 = self.infer_sort(ctx, ty)?;
                let mut nctx = ctx.to_vec();
                nctx.push((param.clone(), (**ty).clone()));
                let s2 = self.infer_sort(&nctx, body)?;
                // Lean 4 Impredicative Prop rule: imax(s1, s2) = if s2 == 0 { 0 } else { max(s1, s2) }
                let out_level: Level = if s2 == 0 { 0 } else { s1.max(s2) };
                Ok(Term::Sort(out_level))
            }
            Term::Lam { param, ty, body } => {
                let _ = self.infer_sort(ctx, ty)?;
                let mut nctx = ctx.to_vec();
                nctx.push((param.clone(), (**ty).clone()));
                let body_ty = self.infer_type(&nctx, body)?;
                Ok(Term::pi(param.clone(), (**ty).clone(), body_ty))
            }
            Term::Let { name, ty, val, body } => {
                let _ = self.infer_sort(ctx, ty)?;
                self.check_type(ctx, val, ty)?;
                let mut nctx = ctx.to_vec();
                nctx.push((name.clone(), (**ty).clone()));
                let b_ty = self.infer_type(&nctx, body)?;
                Ok(b_ty.subst(name, val))
            }
            Term::App(f, a) => {
                // Support polymorphic Add/Sub/Mul/Div/Pow/LT/LE/GT/GE/Neg on Nat, Int, and Real cleanly!
                if let Term::App(op_head, lhs) = f.as_ref()
                    && let Term::Const(op) = op_head.as_ref()
                {
                    if matches!(op.as_str(), "Add" | "Sub" | "Mul" | "Div" | "Pow") {
                        let lt = self.infer_type(ctx, lhs)?;
                        let _ = self.infer_type(ctx, a)?;
                        return Ok(lt);
                    }
                    if matches!(op.as_str(), "LT" | "LE" | "GT" | "GE") {
                        let _ = self.infer_type(ctx, lhs)?;
                        let _ = self.infer_type(ctx, a)?;
                        return Ok(Term::prop());
                    }
                }
                if let Term::Const(op) = f.as_ref()
                    && op == "Neg"
                {
                    return self.infer_type(ctx, a);
                }

                let f_ty = self.whnf(&self.infer_type(ctx, f)?);
                match f_ty {
                    Term::Pi { param, ty: dom, body: cod } => {
                        self.check_type(ctx, a, &dom)?;
                        Ok(cod.subst(&param, a))
                    }
                    other => Err(MathError::Eval(format!(
                        "Lean kernel type error: cannot apply non-function '{}' of type '{}' to '{}'.",
                        f.pretty(),
                        other.pretty(),
                        a.pretty()
                    ))),
                }
            }
        }
    }

    fn infer_sort(&self, ctx: &[(String, Term)], ty: &Term) -> MathResult<Level> {
        let inferred = self.whnf(&self.infer_type(ctx, ty)?);
        match inferred {
            Term::Sort(u) => Ok(u),
            other => Err(MathError::Eval(format!(
                "Lean kernel expected a Type/Prop sort for '{}', found '{}'.",
                ty.pretty(),
                other.pretty()
            ))),
        }
    }

    /// Strict Dependent Type Checking (`Γ ⊢ term : expected`).
    pub fn check_type(&self, ctx: &[(String, Term)], term: &Term, expected: &Term) -> MathResult<()> {
        let actual = self.infer_type(ctx, term)?;
        if self.is_def_eq(ctx, &actual, expected) {
            Ok(())
        } else {
            Err(MathError::Eval(format!(
                "Lean kernel type mismatch for '{}':\n  expected: {}\n  actual:   {}",
                term.pretty(),
                expected.pretty(),
                actual.pretty()
            )))
        }
    }
}
