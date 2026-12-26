//! Safety guards, complexity bounds, and unified error types for the Rust math kernel.

use std::cell::Cell;
use std::time::{Duration, Instant};

use thiserror::Error;

thread_local! {
    static CALL_DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// RAII guard restoring the previous thread-local cooperative call deadline on drop.
pub struct CallDeadlineGuard {
    prev: Option<Instant>,
}

impl Drop for CallDeadlineGuard {
    fn drop(&mut self) {
        CALL_DEADLINE.with(|c| c.set(self.prev));
    }
}

/// Install a cooperative call deadline, keeping the earlier deadline if nested.
pub fn enter_deadline(timeout: Duration) -> CallDeadlineGuard {
    let target = Instant::now() + timeout;
    let prev = CALL_DEADLINE.with(|c| {
        let old = c.get();
        let next = match old {
            Some(existing) if existing < target => existing,
            _ => target,
        };
        c.set(Some(next));
        old
    });
    CallDeadlineGuard { prev }
}

/// Return the currently active cooperative call deadline, if any.
pub fn current_deadline() -> Option<Instant> {
    CALL_DEADLINE.with(Cell::get)
}

/// Fail cleanly with `MathError::Safety` if the active cooperative deadline has expired.
pub fn check_deadline(context: &str) -> MathResult<()> {
    if let Some(deadline) = current_deadline()
        && Instant::now() >= deadline
    {
        return Err(MathError::Safety(format!(
            "Execution timed out in {context}."
        )));
    }
    Ok(())
}

pub const MAX_EXPRESSION_LENGTH: usize = 16_384;
pub const MAX_AST_DEPTH: usize = 128;
pub const MAX_AST_NODES: usize = 20_000;
pub const MAX_PRECISION_DIGITS: usize = 2_000;
pub const MAX_FACTORIAL_N: u64 = 10_000;
pub const MAX_EXPONENT_ABS: i64 = 10_000;
pub const MAX_MATRIX_DIM_EXACT: usize = 32;
pub const MAX_MATRIX_DIM_NUMERIC: usize = 400;
pub const MAX_SERIES_ORDER: usize = 40;
pub const MAX_QUBITS: usize = 14; // 2^14 = 16384 amplitudes, fast and safe in pure Rust

#[derive(Debug, Error)]
pub enum MathError {
    #[error("Safety limit exceeded: {0}")]
    Safety(String),

    #[error("Syntax/Parse error: {0}")]
    Parse(String),

    #[error("Mathematical domain error: {0}")]
    Domain(String),

    #[error("Evaluation error: {0}")]
    Eval(String),

    #[error("Dimension/Shape mismatch: {0}")]
    Dimension(String),

    #[error("Unsupported operation: {0}")]
    Unsupported(String),

    #[error("Session error: {0}")]
    Session(String),
}

pub type MathResult<T> = Result<T, MathError>;

pub fn validate_input_text(input: &str) -> MathResult<&str> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(MathError::Parse("Input expression cannot be empty.".into()));
    }
    if trimmed.len() > MAX_EXPRESSION_LENGTH {
        return Err(MathError::Safety(format!(
            "Input length ({}) exceeds limit ({} chars).",
            trimmed.len(),
            MAX_EXPRESSION_LENGTH
        )));
    }
    Ok(trimmed)
}

pub fn validate_precision(digits: usize) -> MathResult<usize> {
    if digits == 0 {
        return Err(MathError::Safety("Precision digits must be >= 1.".into()));
    }
    if digits > MAX_PRECISION_DIGITS {
        return Err(MathError::Safety(format!(
            "Precision digits ({digits}) exceeds safety limit ({MAX_PRECISION_DIGITS})."
        )));
    }
    Ok(digits)
}
