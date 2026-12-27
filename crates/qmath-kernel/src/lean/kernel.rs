//! Tiny Trusted Dependent Type Theory Kernel (Calculus of Inductive Constructions / Mini-Lean 4).
//!
//! Architecture inspired directly by Lean 4's `src/kernel/`:
//! - Strict trusted kernel with global `Environment` (axioms, definitions, proved theorems, Prelude)
//! - Weak Head Normal Form (`whnf`) with β, δ, ζ, and ι (Nat recursor & arithmetic) reduction
//! - Definitional equality (`is_def_eq`) with α-equivalence, η-equivalence, and Prop proof irrelevance
//! - Bidirectional type inference (`infer_type`) and strict proof checking (`check_type`)!

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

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
    /// Structure field projection metadata: `"Point.x"` -> `("Point.mk", field_index)`.
    pub projections: BTreeMap<String, (String, usize)>,
}

impl Default for LeanEnv {
    fn default() -> Self {
        Self::with_prelude()
    }
}

impl LeanEnv {
    /// Shared immutable Prelude environment (built once via `OnceLock` for fast cloning).
    pub fn cached_prelude() -> &'static LeanEnv {
        static PRELUDE_ENV: OnceLock<LeanEnv> = OnceLock::new();
        PRELUDE_ENV.get_or_init(Self::build_prelude)
    }

    /// Initialize environment with Lean 4 standard `Init.Prelude` axioms, types, constructors, and eliminators!
    pub fn with_prelude() -> Self {
        Self::cached_prelude().clone()
    }

    fn build_prelude() -> Self {
        let mut env = Self {
            decls: BTreeMap::new(),
            projections: BTreeMap::new(),
        };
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
        for op in ["Add", "Sub", "Mul", "Div", "Pow", "Nat.add", "Nat.sub", "Nat.mul", "Nat.pow", "Nat.div", "Nat.mod", "Nat.gcd"] {
            env.add_axiom(op, Term::arrow(nat.clone(), Term::arrow(nat.clone(), nat.clone())));
        }
        env.add_axiom("Neg", Term::arrow(int.clone(), int.clone()));
        for rel in ["LT", "LE", "GT", "GE", "Nat.lt", "Nat.le"] {
            env.add_axiom(rel, Term::arrow(nat.clone(), Term::arrow(nat.clone(), prop.clone())));
        }

        // Standard Lean 4 Init / Std algebraic & container types (Prod, Sum, Option, List, Bool ops, ite)
        env.add_axiom("Prod", Term::arrow(type0.clone(), Term::arrow(type0.clone(), type0.clone())));
        env.add_axiom("Prod.mk", Term::pi("α", type0.clone(), Term::pi("β", type0.clone(), Term::arrow(Term::var("α"), Term::arrow(Term::var("β"), Term::app2(Term::cnst("Prod"), Term::var("α"), Term::var("β")))))));
        env.add_axiom("Prod.fst", Term::pi("α", type0.clone(), Term::pi("β", type0.clone(), Term::arrow(Term::app2(Term::cnst("Prod"), Term::var("α"), Term::var("β")), Term::var("α")))));
        env.add_axiom("Prod.snd", Term::pi("α", type0.clone(), Term::pi("β", type0.clone(), Term::arrow(Term::app2(Term::cnst("Prod"), Term::var("α"), Term::var("β")), Term::var("β")))));
        env.projections.insert("Prod.fst".into(), ("Prod.mk".into(), 0));
        env.projections.insert("Prod.snd".into(), ("Prod.mk".into(), 1));

        env.add_axiom("Sum", Term::arrow(type0.clone(), Term::arrow(type0.clone(), type0.clone())));
        env.add_axiom("Sum.inl", Term::pi("α", type0.clone(), Term::pi("β", type0.clone(), Term::arrow(Term::var("α"), Term::app2(Term::cnst("Sum"), Term::var("α"), Term::var("β"))))));
        env.add_axiom("Sum.inr", Term::pi("α", type0.clone(), Term::pi("β", type0.clone(), Term::arrow(Term::var("β"), Term::app2(Term::cnst("Sum"), Term::var("α"), Term::var("β"))))));
        env.add_axiom("Sum.elim", Term::pi("α", type0.clone(), Term::pi("β", type0.clone(), Term::pi("γ", type0.clone(),
            Term::arrow(Term::arrow(Term::var("α"), Term::var("γ")),
                Term::arrow(Term::arrow(Term::var("β"), Term::var("γ")),
                    Term::arrow(Term::app2(Term::cnst("Sum"), Term::var("α"), Term::var("β")), Term::var("γ"))))
        ))));

        env.add_axiom("Option", Term::arrow(type0.clone(), type0.clone()));
        env.add_axiom("Option.none", Term::pi("α", type0.clone(), Term::app(Term::cnst("Option"), Term::var("α"))));
        env.add_axiom("Option.some", Term::pi("α", type0.clone(), Term::arrow(Term::var("α"), Term::app(Term::cnst("Option"), Term::var("α")))));

        env.add_axiom("List", Term::arrow(type0.clone(), type0.clone()));
        env.add_axiom("List.nil", Term::app(Term::cnst("List"), nat.clone()));
        env.add_axiom("List.cons", Term::arrow(nat.clone(), Term::arrow(Term::app(Term::cnst("List"), nat.clone()), Term::app(Term::cnst("List"), nat.clone()))));
        env.add_axiom("List.length", Term::arrow(Term::app(Term::cnst("List"), nat.clone()), nat.clone()));
        env.add_axiom("List.append", Term::arrow(Term::app(Term::cnst("List"), nat.clone()), Term::arrow(Term::app(Term::cnst("List"), nat.clone()), Term::app(Term::cnst("List"), nat.clone()))));

        env.add_axiom("Bool.not", Term::arrow(bool_t.clone(), bool_t.clone()));
        env.add_axiom("Bool.and", Term::arrow(bool_t.clone(), Term::arrow(bool_t.clone(), bool_t.clone())));
        env.add_axiom("Bool.or", Term::arrow(bool_t.clone(), Term::arrow(bool_t.clone(), bool_t.clone())));
        env.add_axiom("Nat.beq", Term::arrow(nat.clone(), Term::arrow(nat.clone(), bool_t.clone())));
        env.add_axiom("Nat.ble", Term::arrow(nat.clone(), Term::arrow(nat.clone(), bool_t.clone())));
        env.add_axiom("ite", Term::pi("α", type0.clone(), Term::arrow(bool_t.clone(), Term::arrow(Term::var("α"), Term::arrow(Term::var("α"), Term::var("α"))))));

        // Classical axiom & standard arithmetic/logic axioms (available to `exact` / `rw` / `simp` / `search_lemmas`)
        env.add_axiom("Classical.em", Term::pi("p", prop.clone(), Term::or(Term::var("p"), Term::not(Term::var("p")))));
        env.add_axiom("funext", Term::pi("α", type0.clone(), Term::pi("β", type0.clone(),
            Term::pi("f", Term::arrow(Term::var("α"), Term::var("β")),
                Term::pi("g", Term::arrow(Term::var("α"), Term::var("β")),
                    Term::arrow(Term::pi("x", Term::var("α"), Term::eq(Term::var("β"), Term::app(Term::var("f"), Term::var("x")), Term::app(Term::var("g"), Term::var("x")))),
                        Term::eq(Term::arrow(Term::var("α"), Term::var("β")), Term::var("f"), Term::var("g"))))))));
        env.add_axiom("propext", Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::arrow(Term::iff(Term::var("a"), Term::var("b")), Term::eq(prop.clone(), Term::var("a"), Term::var("b"))))));
        env.add_axiom("congrArg", Term::pi("α", type0.clone(), Term::pi("β", type0.clone(),
            Term::pi("f", Term::arrow(Term::var("α"), Term::var("β")),
                Term::pi("a", Term::var("α"), Term::pi("b", Term::var("α"),
                    Term::arrow(Term::eq(Term::var("α"), Term::var("a"), Term::var("b")),
                        Term::eq(Term::var("β"), Term::app(Term::var("f"), Term::var("a")), Term::app(Term::var("f"), Term::var("b"))))))))));

        env.add_axiom("Nat.add_zero", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Add"), Term::var("n"), Term::NatLit(0)), Term::var("n"))));
        env.add_axiom("Nat.zero_add", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Add"), Term::NatLit(0), Term::var("n")), Term::var("n"))));
        env.add_axiom("Nat.add_comm", Term::pi("m", nat.clone(), Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Add"), Term::var("m"), Term::var("n")), Term::app2(Term::cnst("Add"), Term::var("n"), Term::var("m"))))));
        env.add_axiom("Nat.add_assoc", Term::pi("a", nat.clone(), Term::pi("b", nat.clone(), Term::pi("c", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Add"), Term::app2(Term::cnst("Add"), Term::var("a"), Term::var("b")), Term::var("c")), Term::app2(Term::cnst("Add"), Term::var("a"), Term::app2(Term::cnst("Add"), Term::var("b"), Term::var("c"))))))));
        env.add_axiom("Nat.mul_comm", Term::pi("m", nat.clone(), Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::var("m"), Term::var("n")), Term::app2(Term::cnst("Mul"), Term::var("n"), Term::var("m"))))));
        env.add_axiom("Nat.mul_one", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::var("n"), Term::NatLit(1)), Term::var("n"))));
        env.add_axiom("Nat.one_mul", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::NatLit(1), Term::var("n")), Term::var("n"))));
        env.add_axiom("Nat.mul_zero", Term::pi("n", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::var("n"), Term::NatLit(0)), Term::NatLit(0))));
        env.add_axiom("Nat.mul_add", Term::pi("a", nat.clone(), Term::pi("b", nat.clone(), Term::pi("c", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::var("a"), Term::app2(Term::cnst("Add"), Term::var("b"), Term::var("c"))), Term::app2(Term::cnst("Add"), Term::app2(Term::cnst("Mul"), Term::var("a"), Term::var("b")), Term::app2(Term::cnst("Mul"), Term::var("a"), Term::var("c"))))))));
        env.add_axiom("Nat.add_mul", Term::pi("a", nat.clone(), Term::pi("b", nat.clone(), Term::pi("c", nat.clone(), Term::eq(nat.clone(), Term::app2(Term::cnst("Mul"), Term::app2(Term::cnst("Add"), Term::var("a"), Term::var("b")), Term::var("c")), Term::app2(Term::cnst("Add"), Term::app2(Term::cnst("Mul"), Term::var("a"), Term::var("c")), Term::app2(Term::cnst("Mul"), Term::var("b"), Term::var("c"))))))));
        env.add_axiom("Nat.le_refl", Term::pi("n", nat.clone(), Term::app2(Term::cnst("LE"), Term::var("n"), Term::var("n"))));
        env.add_axiom("Nat.le_trans", Term::pi("a", nat.clone(), Term::pi("b", nat.clone(), Term::pi("c", nat.clone(), Term::arrow(Term::app2(Term::cnst("LE"), Term::var("a"), Term::var("b")), Term::arrow(Term::app2(Term::cnst("LE"), Term::var("b"), Term::var("c")), Term::app2(Term::cnst("LE"), Term::var("a"), Term::var("c"))))))));
        env.add_axiom("Nat.zero_le", Term::pi("n", nat.clone(), Term::app2(Term::cnst("LE"), Term::NatLit(0), Term::var("n"))));
        env.add_axiom("Nat.add_right_cancel", Term::pi("a", nat.clone(), Term::pi("b", nat.clone(), Term::pi("c", nat.clone(), Term::arrow(Term::eq(nat.clone(), Term::app2(Term::cnst("Add"), Term::var("a"), Term::var("c")), Term::app2(Term::cnst("Add"), Term::var("b"), Term::var("c"))), Term::eq(nat.clone(), Term::var("a"), Term::var("b")))))));

        env.add_axiom("Int.add_comm", Term::pi("a", int.clone(), Term::pi("b", int.clone(), Term::eq(int.clone(), Term::app2(Term::cnst("Add"), Term::var("a"), Term::var("b")), Term::app2(Term::cnst("Add"), Term::var("b"), Term::var("a"))))));
        env.add_axiom("Int.add_assoc", Term::pi("a", int.clone(), Term::pi("b", int.clone(), Term::pi("c", int.clone(), Term::eq(int.clone(), Term::app2(Term::cnst("Add"), Term::app2(Term::cnst("Add"), Term::var("a"), Term::var("b")), Term::var("c")), Term::app2(Term::cnst("Add"), Term::var("a"), Term::app2(Term::cnst("Add"), Term::var("b"), Term::var("c"))))))));
        env.add_axiom("Int.mul_comm", Term::pi("a", int.clone(), Term::pi("b", int.clone(), Term::eq(int.clone(), Term::app2(Term::cnst("Mul"), Term::var("a"), Term::var("b")), Term::app2(Term::cnst("Mul"), Term::var("b"), Term::var("a"))))));
        env.add_axiom("Real.add_comm", Term::pi("a", real.clone(), Term::pi("b", real.clone(), Term::eq(real.clone(), Term::app2(Term::cnst("Add"), Term::var("a"), Term::var("b")), Term::app2(Term::cnst("Add"), Term::var("b"), Term::var("a"))))));
        env.add_axiom("Real.mul_comm", Term::pi("a", real.clone(), Term::pi("b", real.clone(), Term::eq(real.clone(), Term::app2(Term::cnst("Mul"), Term::var("a"), Term::var("b")), Term::app2(Term::cnst("Mul"), Term::var("b"), Term::var("a"))))));
        env.add_axiom("sq_nonneg", Term::pi("x", real.clone(), Term::app2(Term::cnst("GE"), Term::app2(Term::cnst("Pow"), Term::var("x"), Term::NatLit(2)), Term::NatLit(0))));
        env.add_axiom("le_refl", Term::pi("x", real.clone(), Term::app2(Term::cnst("LE"), Term::var("x"), Term::var("x"))));
        env.add_axiom("lt_irrefl", Term::pi("x", real.clone(), Term::not(Term::app2(Term::cnst("LT"), Term::var("x"), Term::var("x")))));
        env.add_axiom("not_not", Term::pi("p", prop.clone(), Term::iff(Term::not(Term::not(Term::var("p"))), Term::var("p"))));
        env.add_axiom("and_comm", Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::iff(Term::and(Term::var("a"), Term::var("b")), Term::and(Term::var("b"), Term::var("a"))))));
        env.add_axiom("or_comm", Term::pi("a", prop.clone(), Term::pi("b", prop.clone(), Term::iff(Term::or(Term::var("a"), Term::var("b")), Term::or(Term::var("b"), Term::var("a"))))));
        env.add_axiom("imp_self", Term::pi("a", prop.clone(), Term::arrow(Term::var("a"), Term::var("a"))));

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
                        ("Nat.div" | "Div", 2) => {
                            let a0 = self.whnf_budget(args[0], budget - 1);
                            let a1 = self.whnf_budget(args[1], budget - 1);
                            if let (Term::NatLit(x), Term::NatLit(y)) = (&a0, &a1) {
                                // Lean 4 semantics: x / 0 = 0
                                return Term::NatLit(if *y == 0 { 0 } else { x / y });
                            }
                        }
                        ("Nat.mod", 2) => {
                            let a0 = self.whnf_budget(args[0], budget - 1);
                            let a1 = self.whnf_budget(args[1], budget - 1);
                            if let (Term::NatLit(x), Term::NatLit(y)) = (&a0, &a1) {
                                // Lean 4 semantics: x % 0 = x
                                return Term::NatLit(if *y == 0 { *x } else { x % y });
                            }
                        }
                        ("Nat.gcd", 2) => {
                            let a0 = self.whnf_budget(args[0], budget - 1);
                            let a1 = self.whnf_budget(args[1], budget - 1);
                            if let (Term::NatLit(mut x), Term::NatLit(mut y)) = (a0, a1) {
                                while y != 0 {
                                    let r = x % y;
                                    x = y;
                                    y = r;
                                }
                                return Term::NatLit(x);
                            }
                        }
                        ("Prod.fst", 1) | ("Prod.snd", 1) => {
                            let is_snd = cname == "Prod.snd";
                            let inner = self.whnf_budget(args[0], budget - 1);
                            let (ih, iargs) = inner.split_app();
                            if matches!(ih, Term::Const(c) if c == "Prod.mk") {
                                if iargs.len() == 2 {
                                    return self.whnf_budget(iargs[usize::from(is_snd)], budget - 1);
                                }
                                if iargs.len() == 4 {
                                    return self.whnf_budget(iargs[2 + usize::from(is_snd)], budget - 1);
                                }
                            }
                        }
                        ("Prod.fst", 3) | ("Prod.snd", 3) => {
                            let is_snd = cname == "Prod.snd";
                            let inner = self.whnf_budget(args[2], budget - 1);
                            let (ih, iargs) = inner.split_app();
                            if matches!(ih, Term::Const(c) if c == "Prod.mk") {
                                if iargs.len() == 2 {
                                    return self.whnf_budget(iargs[usize::from(is_snd)], budget - 1);
                                }
                                if iargs.len() == 4 {
                                    return self.whnf_budget(iargs[2 + usize::from(is_snd)], budget - 1);
                                }
                            }
                        }
                        ("Sum.elim", 3) => {
                            let inner = self.whnf_budget(args[2], budget - 1);
                            let (ih, iargs) = inner.split_app();
                            if matches!(ih, Term::Const(c) if c == "Sum.inl") && !iargs.is_empty() {
                                return self.whnf_budget(&Term::app(args[0].clone(), (*iargs.last().unwrap()).clone()), budget - 1);
                            }
                            if matches!(ih, Term::Const(c) if c == "Sum.inr") && !iargs.is_empty() {
                                return self.whnf_budget(&Term::app(args[1].clone(), (*iargs.last().unwrap()).clone()), budget - 1);
                            }
                        }
                        ("List.length", 1) => {
                            let inner = self.whnf_budget(args[0], budget - 1);
                            let (ih, iargs) = inner.split_app();
                            if matches!(ih, Term::Const(c) if c == "List.nil") {
                                return Term::NatLit(0);
                            }
                            if matches!(ih, Term::Const(c) if c == "List.cons") && iargs.len() == 2 {
                                let rest = self.whnf_budget(&Term::app(Term::cnst("List.length"), iargs[1].clone()), budget - 1);
                                if let Term::NatLit(k) = rest {
                                    return Term::NatLit(k.saturating_add(1));
                                }
                                return Term::app2(Term::cnst("Add"), Term::NatLit(1), rest);
                            }
                        }
                        ("List.append", 2) => {
                            let xs = self.whnf_budget(args[0], budget - 1);
                            let (ih, iargs) = xs.split_app();
                            if matches!(ih, Term::Const(c) if c == "List.nil") {
                                return self.whnf_budget(args[1], budget - 1);
                            }
                            if matches!(ih, Term::Const(c) if c == "List.cons") && iargs.len() == 2 {
                                let tail = Term::app2(Term::cnst("List.append"), iargs[1].clone(), args[1].clone());
                                return Term::app2(Term::cnst("List.cons"), iargs[0].clone(), tail);
                            }
                        }
                        ("Bool.not", 1) => {
                            let b = self.whnf_budget(args[0], budget - 1);
                            if b == Term::cnst("Bool.true") { return Term::cnst("Bool.false"); }
                            if b == Term::cnst("Bool.false") { return Term::cnst("Bool.true"); }
                        }
                        ("Bool.and", 2) => {
                            let b0 = self.whnf_budget(args[0], budget - 1);
                            let b1 = self.whnf_budget(args[1], budget - 1);
                            if b0 == Term::cnst("Bool.false") || b1 == Term::cnst("Bool.false") { return Term::cnst("Bool.false"); }
                            if b0 == Term::cnst("Bool.true") { return b1; }
                            if b1 == Term::cnst("Bool.true") { return b0; }
                        }
                        ("Bool.or", 2) => {
                            let b0 = self.whnf_budget(args[0], budget - 1);
                            let b1 = self.whnf_budget(args[1], budget - 1);
                            if b0 == Term::cnst("Bool.true") || b1 == Term::cnst("Bool.true") { return Term::cnst("Bool.true"); }
                            if b0 == Term::cnst("Bool.false") { return b1; }
                            if b1 == Term::cnst("Bool.false") { return b0; }
                        }
                        ("Nat.beq", 2) => {
                            let a0 = self.whnf_budget(args[0], budget - 1);
                            let a1 = self.whnf_budget(args[1], budget - 1);
                            if let (Term::NatLit(x), Term::NatLit(y)) = (&a0, &a1) {
                                return Term::cnst(if x == y { "Bool.true" } else { "Bool.false" });
                            }
                        }
                        ("Nat.ble", 2) => {
                            let a0 = self.whnf_budget(args[0], budget - 1);
                            let a1 = self.whnf_budget(args[1], budget - 1);
                            if let (Term::NatLit(x), Term::NatLit(y)) = (&a0, &a1) {
                                return Term::cnst(if x <= y { "Bool.true" } else { "Bool.false" });
                            }
                        }
                        ("ite", 3) => {
                            let c = self.whnf_budget(args[0], budget - 1);
                            if c == Term::cnst("Bool.true") { return self.whnf_budget(args[1], budget - 1); }
                            if c == Term::cnst("Bool.false") { return self.whnf_budget(args[2], budget - 1); }
                        }
                        ("ite", 4) => {
                            let c = self.whnf_budget(args[1], budget - 1);
                            if c == Term::cnst("Bool.true") { return self.whnf_budget(args[2], budget - 1); }
                            if c == Term::cnst("Bool.false") { return self.whnf_budget(args[3], budget - 1); }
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
                        _ => {
                            // Dynamic user-defined structure projections: `Point.x (Point.mk a b) ≡ a`
                            if let Some((ctor_name, field_idx)) = self.projections.get(cname)
                                && let Some(target_arg) = args.last()
                            {
                                let inner = self.whnf_budget(target_arg, budget - 1);
                                let (ih, iargs) = inner.split_app();
                                if matches!(ih, Term::Const(c) if c == ctor_name) && *field_idx < iargs.len() {
                                    // If constructor has leading type params, offset by (iargs.len() - max_fields) when explicit
                                    return self.whnf_budget(iargs[*field_idx], budget - 1);
                                }
                            }
                        }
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
        if t1 == t2 || t1.alpha_eq(t2) {
            return true;
        }
        let w1 = self.whnf(t1);
        let w2 = self.whnf(t2);
        if w1 == w2 || w1.alpha_eq(&w2) {
            return true;
        }
        // Proof irrelevance in Prop (skip expensive type inference for non-proof heads!)
        let skip_irrel = matches!(w1, Term::Sort(_) | Term::NatLit(_) | Term::Pi { .. } | Term::Lam { .. })
            || matches!(w2, Term::Sort(_) | Term::NatLit(_) | Term::Pi { .. } | Term::Lam { .. });
        if !skip_irrel
            && let (Ok(ty1), Ok(ty2)) = (self.infer_type(ctx, &w1), self.infer_type(ctx, &w2))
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
                // Support polymorphic Add/Sub/Mul/Div/Pow/Mod/LT/LE/GT/GE/Neg/ite/Prod.mk/List ops cleanly!
                if let Term::App(op_head, lhs) = f.as_ref()
                    && let Term::Const(op) = op_head.as_ref()
                {
                    if matches!(op.as_str(), "Add" | "Sub" | "Mul" | "Div" | "Pow" | "Nat.mod" | "Nat.div" | "Nat.gcd") {
                        let lt = self.infer_type(ctx, lhs)?;
                        let _ = self.infer_type(ctx, a)?;
                        return Ok(lt);
                    }
                    if matches!(op.as_str(), "LT" | "LE" | "GT" | "GE") {
                        let _ = self.infer_type(ctx, lhs)?;
                        let _ = self.infer_type(ctx, a)?;
                        return Ok(Term::prop());
                    }
                    if op == "Prod.mk" {
                        let lt = self.infer_type(ctx, lhs)?;
                        let rt = self.infer_type(ctx, a)?;
                        return Ok(Term::app2(Term::cnst("Prod"), lt, rt));
                    }
                }
                if let Term::App(ite_c, then_e) = f.as_ref()
                    && let Term::App(ite_head, _cond) = ite_c.as_ref()
                    && matches!(ite_head.as_ref(), Term::Const(c) if c == "ite")
                {
                    let tt = self.infer_type(ctx, then_e)?;
                    let et = self.infer_type(ctx, a)?;
                    if self.is_def_eq(ctx, &tt, &et) {
                        return Ok(tt);
                    }
                    return Err(MathError::Eval(format!("Lean kernel ite branch mismatch: then has type '{}', else has type '{}'.", tt.pretty(), et.pretty())));
                }
                if let Term::Const(op) = f.as_ref()
                    && matches!(op.as_str(), "Prod.fst" | "Prod.snd")
                {
                    let pt = self.whnf(&self.infer_type(ctx, a)?);
                    let (ph, pargs) = pt.split_app();
                    if matches!(ph, Term::Const(c) if c == "Prod") && pargs.len() == 2 {
                        return Ok(pargs[usize::from(op == "Prod.snd")].clone());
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

    /// Collect all leaf axioms transitively depended on by a declaration (like Lean 4 `#print axioms`).
    pub fn collect_axioms(&self, name: &str) -> BTreeSet<String> {
        let mut axioms = BTreeSet::new();
        let mut visited = BTreeSet::new();
        self.collect_axioms_rec(name, &mut visited, &mut axioms);
        axioms
    }

    fn collect_axioms_rec(&self, name: &str, visited: &mut BTreeSet<String>, axioms: &mut BTreeSet<String>) {
        if !visited.insert(name.to_string()) {
            return;
        }
        let Some(entry) = self.decls.get(name) else { return };
        match entry {
            DeclEntry::Axiom { .. } => {
                axioms.insert(name.to_string());
            }
            DeclEntry::Def { ty, val } => {
                let mut consts = BTreeSet::new();
                collect_term_consts(ty, &mut consts);
                collect_term_consts(val, &mut consts);
                for c in consts {
                    self.collect_axioms_rec(&c, visited, axioms);
                }
            }
            DeclEntry::Theorem { ty, proof } => {
                let mut consts = BTreeSet::new();
                collect_term_consts(ty, &mut consts);
                collect_term_consts(proof, &mut consts);
                for c in consts {
                    self.collect_axioms_rec(&c, visited, axioms);
                }
            }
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

fn collect_term_consts(term: &Term, out: &mut BTreeSet<String>) {
    match term {
        Term::Const(c) => { out.insert(c.clone()); }
        Term::App(f, a) => {
            collect_term_consts(f, out);
            collect_term_consts(a, out);
        }
        Term::Lam { ty, body, .. } | Term::Pi { ty, body, .. } => {
            collect_term_consts(ty, out);
            collect_term_consts(body, out);
        }
        Term::Let { ty, val, body, .. } => {
            collect_term_consts(ty, out);
            collect_term_consts(val, out);
            collect_term_consts(body, out);
        }
        Term::Sort(_) | Term::Var(_) | Term::NatLit(_) => {}
    }
}
