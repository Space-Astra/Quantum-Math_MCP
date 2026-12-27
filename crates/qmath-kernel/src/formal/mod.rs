//! Pure-Rust Formal Verification Engine (`formal`).
//!
//! 7 rigorous, sound, pure-Rust formal verification engines with proof certificates & exact counterexamples:
//! 1. `smt_solve` / `smt_prove`: Exact BigRational Dutertre–de Moura Simplex (`QF_LRA`) + Branch & Bound (`QF_LIA`) + Farkas conflict witness
//! 2. `smt_bv`: Fixed-width Bit-Vector bit-blasted SAT prover (`QF_BV`: bitwise identities & overflow counterexamples)
//! 3. `prove_inequality`: Exact Sturm's Theorem (univariate polynomials) + Exact Rational LDL^T Sum-of-Squares (multivariate quadratics)
//! 4. `prove_induction`: Formal Mathematical Induction (summation identities, recurrences, modular polynomial divisibility)
//! 5. `verify_hoare`: Hoare Logic & Weakest Precondition (`wp`) program verifier with loop invariants & termination variants
//! 6. `model_check`: Finite-State Kripke CTL temporal logic model checker (`AG`, `AF`, `EG`, `EF`, `AX`, `EX`, `AU`, `EU` + shortest counterexample trace)
//! 7. `check_proof`: Trusted LCF-style Natural Deduction & Equational Proof Certificate Checker

pub mod hoare;
pub mod induction;
pub mod model_check;
pub mod proof_checker;
pub mod real_alg;
pub mod smt_bv;
pub mod smt_euf;
pub mod smt_lra;
pub mod verify_math;

use serde_json::Value;

use crate::safety::{MathError, MathResult};

pub fn dispatch_formal(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "smt_solve" => smt_lra::run_smt_lra_lia(params, false),
        "smt_prove" => smt_lra::run_smt_lra_lia(params, true),
        "smt_bv" | "bitvector_prove" => smt_bv::run_smt_bv(params),
        "smt_euf" | "euf" | "congruence_closure" => smt_euf::run_smt_euf(params),
        "prove_inequality" | "sturm_prove" | "sos_prove" => real_alg::run_prove_inequality(params),
        "prove_induction" | "induction" => induction::run_prove_induction(params),
        "verify_hoare" | "hoare" | "wp_verify" => hoare::run_verify_hoare(params),
        "model_check" | "ctl" => model_check::run_model_check(params),
        "check_proof" | "audit_proof" => proof_checker::run_check_proof(params),
        "verify_equivalence" => verify_math::run_verify_equivalence(params),
        "verify_integral" => verify_math::run_verify_integral(params),
        "verify_ode" => verify_math::run_verify_ode(params),
        "verify_eigen" => verify_math::run_verify_eigen(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown formal_verify operation '{op}'. Supported: smt_solve, smt_prove, smt_bv, smt_euf, prove_inequality, prove_induction, verify_hoare, model_check, check_proof, verify_equivalence, verify_integral, verify_ode, verify_eigen."
        ))),
    }
}
