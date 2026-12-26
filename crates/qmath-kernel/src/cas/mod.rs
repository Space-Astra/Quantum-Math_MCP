//! Pure-Rust Symbolic Computer Algebra System (CAS).
//!
//! Provides exact arbitrary-precision symbolic expressions, LaTeX & standard math parsing,
//! canonical algebraic simplification, polynomial arithmetic & factoring, symbolic differentiation,
//! symbolic integration, Taylor/Laurent series, symbolic limits, sums/products, ODE solving,
//! and exact symbolic equation/system/inequality solving.

pub mod calculus;
pub mod expr;
pub mod format;
pub mod parser;
pub mod simplify;
pub mod solve;
