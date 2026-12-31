//! Dual Exact-BigRational + High-Speed `nalgebra` Linear Algebra & Tensor Engine.
//!
//! Supports exact rational RREF (with step-by-step row operations!), exact Det/Inverse/Rank/Nullspace/
//! Columnspace/CharPoly/Ax=b/Gram-Schmidt, PLUS fast numeric SVD, LU, QR, Cholesky, Eigenvalues/
//! Eigenvectors, Matrix Exp (Padé), Matrix Power, Pseudoinverse, Norms, Condition Number,
//! Kronecker Product, Vector Ops, and Matrix Property Inspection.

use nalgebra::{Complex, DMatrix, DVector};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use serde_json::{Value, json};

use crate::cas::expr::{Expr, format_f64_clean};
use crate::cas::format::{to_latex, to_pretty, to_wolfram};
use crate::cas::parser::{float_to_rational, parse_expr};
use crate::cas::simplify::{Poly, cancel, expand, simplify};
use crate::response::f64_to_json;
use crate::safety::{MAX_MATRIX_DIM_EXACT, MAX_MATRIX_DIM_NUMERIC, MathError, MathResult};

/// Parse a JSON 2D array into an exact BigRational matrix (if all entries are rational).
pub fn parse_rat_matrix(val: &Value) -> MathResult<Vec<Vec<BigRational>>> {
    let rows = val
        .as_array()
        .ok_or_else(|| MathError::Parse("Matrix must be a 2D array of numbers or exact fraction strings.".into()))?;
    if rows.is_empty() {
        return Err(MathError::Dimension("Matrix cannot be empty.".into()));
    }
    let m = rows.len();
    let n = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Matrix rows must be arrays.".into()))?
        .len();
    if n == 0 {
        return Err(MathError::Dimension("Matrix cannot have 0 columns.".into()));
    }
    if m > MAX_MATRIX_DIM_EXACT || n > MAX_MATRIX_DIM_EXACT {
        return Err(MathError::Safety(format!(
            "Exact rational matrix dimension ({m}x{n}) exceeds exact limit ({MAX_MATRIX_DIM_EXACT})."
        )));
    }
    let mut out = Vec::with_capacity(m);
    for (r_idx, row) in rows.iter().enumerate() {
        let cols = row
            .as_array()
            .ok_or_else(|| MathError::Parse(format!("Row {r_idx} is not an array.")))?;
        if cols.len() != n {
            return Err(MathError::Dimension(format!(
                "Ragged matrix: row {r_idx} has {} cols, expected {n}.",
                cols.len()
            )));
        }
        let mut rvec = Vec::with_capacity(n);
        for cell in cols {
            rvec.push(json_to_rational(cell)?);
        }
        out.push(rvec);
    }
    Ok(out)
}

pub fn json_to_rational(v: &Value) -> MathResult<BigRational> {
    if let Some(i) = v.as_i64() {
        return Ok(BigRational::from_integer(BigInt::from(i)));
    }
    if let Some(f) = v.as_f64() {
        return float_to_rational(f)
            .ok_or_else(|| MathError::Parse(format!("Cannot convert float {f} to rational.")));
    }
    if let Some(s) = v.as_str() {
        let expr = simplify(&parse_expr(s)?);
        if let Some(r) = expr.as_rational() {
            return Ok(r.clone());
        }
        if let Ok(f) = expr.eval_f64(&std::collections::HashMap::new())
            && let Some(r) = float_to_rational(f)
        {
            return Ok(r);
        }
    }
    Err(MathError::Parse(format!("Cannot parse matrix entry {v} as exact rational.")))
}

/// Parse a JSON 2D array into a numeric `nalgebra::DMatrix<f64>`.
pub fn parse_f64_matrix(val: &Value) -> MathResult<DMatrix<f64>> {
    let rows = val
        .as_array()
        .ok_or_else(|| MathError::Parse("Matrix must be a 2D array.".into()))?;
    if rows.is_empty() {
        return Err(MathError::Dimension("Matrix cannot be empty.".into()));
    }
    let m = rows.len();
    let n = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Matrix rows must be arrays.".into()))?
        .len();
    if n == 0 {
        return Err(MathError::Dimension("Matrix cannot have 0 columns.".into()));
    }
    if m > MAX_MATRIX_DIM_NUMERIC || n > MAX_MATRIX_DIM_NUMERIC {
        return Err(MathError::Safety(format!(
            "Matrix dimension ({m}x{n}) exceeds numeric limit ({MAX_MATRIX_DIM_NUMERIC})."
        )));
    }
    let mut data = Vec::with_capacity(m * n);
    for (r_idx, row) in rows.iter().enumerate() {
        let cols = row
            .as_array()
            .ok_or_else(|| MathError::Parse(format!("Row {r_idx} is not an array.")))?;
        if cols.len() != n {
            return Err(MathError::Dimension(format!("Row {r_idx} has length {}, expected {n}.", cols.len())));
        }
        for c in cols {
            data.push(json_to_f64(c)?);
        }
    }
    Ok(DMatrix::from_row_slice(m, n, &data))
}

pub fn json_to_f64(v: &Value) -> MathResult<f64> {
    if let Some(f) = v.as_f64() {
        return Ok(f);
    }
    if let Some(s) = v.as_str() {
        let e = simplify(&parse_expr(s)?);
        return e.eval_f64(&std::collections::HashMap::new());
    }
    Err(MathError::Parse(format!("Expected numeric entry, got {v}.")))
}

pub fn rat_matrix_to_json(m: &[Vec<BigRational>]) -> Value {
    Value::Array(
        m.iter()
            .map(|r| {
                Value::Array(
                    r.iter()
                        .map(|c| {
                            if c.is_integer() {
                                c.numer()
                                    .to_i64()
                                    .map(|i| json!(i))
                                    .unwrap_or_else(|| json!(c.to_string()))
                            } else {
                                json!(c.to_string())
                            }
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}

pub fn rat_matrix_to_latex(m: &[Vec<BigRational>]) -> String {
    let body = m
        .iter()
        .map(|r| {
            r.iter()
                .map(|c| {
                    if c.is_integer() {
                        c.numer().to_string()
                    } else if c.is_negative() {
                        let p = -c;
                        format!(r"-\frac{{{}}}{{{}}}", p.numer(), p.denom())
                    } else {
                        format!(r"\frac{{{}}}{{{}}}", c.numer(), c.denom())
                    }
                })
                .collect::<Vec<_>>()
                .join(" & ")
        })
        .collect::<Vec<_>>()
        .join(r" \\ ");
    format!(r"\begin{{pmatrix}} {body} \end{{pmatrix}}")
}

pub fn f64_matrix_to_json(m: &DMatrix<f64>) -> Value {
    Value::Array(
        (0..m.nrows())
            .map(|i| {
                Value::Array(
                    (0..m.ncols())
                        .map(|j| {
                            let v = m[(i, j)];
                            f64_to_json(if v.abs() < 1e-13 { 0.0 } else { v })
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}

/// Exact RREF over BigRational, returning (rref_matrix, pivot_columns, step_log).
pub fn exact_rref(mat: &[Vec<BigRational>]) -> (Vec<Vec<BigRational>>, Vec<usize>, Vec<String>) {
    let m = mat.len();
    let n = mat[0].len();
    let mut a = mat.to_vec();
    let mut pivots = Vec::new();
    let mut steps = Vec::new();
    let mut row = 0usize;

    for col in 0..n {
        if row >= m {
            break;
        }
        let Some(p) = (row..m).find(|&r| !a[r][col].is_zero()) else {
            continue;
        };
        if p != row {
            a.swap(row, p);
            steps.push(format!("Swap R{} <-> R{}", row + 1, p + 1));
        }
        let pv = a[row][col].clone();
        if !pv.is_one() {
            for cell in &mut a[row][col..n] {
                *cell = &*cell / &pv;
            }
            steps.push(format!("R{} <- R{} / ({pv})", row + 1, row + 1));
        }
        for r in 0..m {
            if r != row && !a[r][col].is_zero() {
                let factor = a[r][col].clone();
                for c in col..n {
                    let sub = &factor * &a[row][c];
                    a[r][c] -= sub;
                }
                steps.push(format!("R{} <- R{} - ({factor})*R{}", r + 1, r + 1, row + 1));
            }
        }
        pivots.push(col);
        row += 1;
    }
    (a, pivots, steps)
}

/// Exact determinant over BigRational via Bareiss/Gaussian elimination.
pub fn exact_det(mat: &[Vec<BigRational>]) -> MathResult<BigRational> {
    let n = mat.len();
    if n == 0 || mat[0].len() != n {
        return Err(MathError::Dimension("Determinant requires a square matrix.".into()));
    }
    let mut a = mat.to_vec();
    let mut det = BigRational::one();
    for col in 0..n {
        let Some(p) = (col..n).find(|&r| !a[r][col].is_zero()) else {
            return Ok(BigRational::zero());
        };
        if p != col {
            a.swap(col, p);
            det = -det;
        }
        let pv = a[col][col].clone();
        det *= &pv;
        for r in (col + 1)..n {
            if !a[r][col].is_zero() {
                let factor = &a[r][col] / &pv;
                for c in col..n {
                    let sub = &factor * &a[col][c];
                    a[r][c] -= sub;
                }
            }
        }
    }
    Ok(det)
}

/// Exact matrix inverse via Gauss-Jordan elimination on [A | I].
pub fn exact_inverse(mat: &[Vec<BigRational>]) -> MathResult<Vec<Vec<BigRational>>> {
    let n = mat.len();
    if n == 0 || mat[0].len() != n {
        return Err(MathError::Dimension("Matrix inverse requires a square matrix.".into()));
    }
    let mut aug = vec![vec![BigRational::zero(); 2 * n]; n];
    for i in 0..n {
        for j in 0..n {
            aug[i][j] = mat[i][j].clone();
        }
        aug[i][n + i] = BigRational::one();
    }
    let (rref, pivots, _) = exact_rref(&aug);
    if pivots.len() < n || pivots[n - 1] >= n {
        return Err(MathError::Domain("Matrix is singular (determinant = 0) and has no inverse.".into()));
    }
    Ok(rref.into_iter().map(|r| r[n..].to_vec()).collect())
}

/// Exact nullspace basis vectors from RREF.
pub fn exact_nullspace(mat: &[Vec<BigRational>]) -> Vec<Vec<BigRational>> {
    let n = mat[0].len();
    let (rref, pivots, _) = exact_rref(mat);
    let free_cols: Vec<usize> = (0..n).filter(|c| !pivots.contains(c)).collect();
    let mut basis = Vec::new();
    for &fc in &free_cols {
        let mut vec = vec![BigRational::zero(); n];
        vec[fc] = BigRational::one();
        for (row_idx, &pc) in pivots.iter().enumerate() {
            vec[pc] = -rref[row_idx][fc].clone();
        }
        basis.push(vec);
    }
    basis
}

/// Exact matrix multiplication over BigRational.
pub fn rat_matmul(a: &[Vec<BigRational>], b: &[Vec<BigRational>]) -> MathResult<Vec<Vec<BigRational>>> {
    let m = a.len();
    let k = a[0].len();
    if b.len() != k {
        return Err(MathError::Dimension(format!(
            "Cannot multiply {}x{} by {}x{}.",
            m,
            k,
            b.len(),
            b[0].len()
        )));
    }
    let n = b[0].len();
    let mut c = vec![vec![BigRational::zero(); n]; m];
    for i in 0..m {
        for p in 0..k {
            if a[i][p].is_zero() {
                continue;
            }
            for j in 0..n {
                c[i][j] += &a[i][p] * &b[p][j];
            }
        }
    }
    Ok(c)
}

/// Exact trace of square matrix.
pub fn exact_trace(mat: &[Vec<BigRational>]) -> MathResult<BigRational> {
    let n = mat.len();
    if n == 0 || mat[0].len() != n {
        return Err(MathError::Dimension("Trace requires a square matrix.".into()));
    }
    let mut tr = BigRational::zero();
    for (i, row) in mat.iter().enumerate().take(n) {
        tr += &row[i];
    }
    Ok(tr)
}

/// Exact characteristic polynomial det(λI - A) via Faddeev-LeVerrier algorithm over BigRational!
pub fn exact_charpoly(mat: &[Vec<BigRational>], var: &str) -> MathResult<(Poly, Expr)> {
    let n = mat.len();
    if n == 0 || mat[0].len() != n {
        return Err(MathError::Dimension("Characteristic polynomial requires a square matrix.".into()));
    }
    // c_n = 1, M_1 = A, c_{n-1} = -tr(M_1), M_k = A*(M_{k-1} + c_{n-k+1}*I), c_{n-k} = -tr(M_k)/k
    let mut coeffs = vec![BigRational::zero(); n + 1];
    coeffs[n] = BigRational::one();
    let mut m_cur = vec![vec![BigRational::zero(); n]; n];
    for k in 1..=n {
        if k == 1 {
            m_cur = mat.to_vec();
        } else {
            let mut shifted = m_cur.clone();
            let c_prev = coeffs[n - k + 1].clone();
            for (i, row) in shifted.iter_mut().enumerate().take(n) {
                row[i] += &c_prev;
            }
            m_cur = rat_matmul(mat, &shifted)?;
        }
        let tr = exact_trace(&m_cur)?;
        coeffs[n - k] = -tr / BigRational::from_integer(BigInt::from(k));
    }
    let poly = Poly::from_coeffs(coeffs);
    let expr = poly.to_expr(var);
    Ok((poly, expr))
}

/// Matrix exponential exp(A) via scaling & squaring with [6/6] Padé approximant (Higham 2005).
pub fn matrix_exp_f64(a: &DMatrix<f64>) -> MathResult<DMatrix<f64>> {
    if !a.is_square() {
        return Err(MathError::Dimension("Matrix exponential requires a square matrix.".into()));
    }
    let n = a.nrows();
    // Compute 1-norm
    let norm1 = (0..n)
        .map(|j| (0..n).map(|i| a[(i, j)].abs()).sum::<f64>())
        .fold(0.0_f64, f64::max);
    let s = ((norm1 / 0.5).log2().ceil().max(0.0)) as u32;
    let scale = 2.0_f64.powi(-(s as i32));
    let a_s = a * scale;

    // [6/6] Padé coefficients: b_k = (12 - k)! 6! / (12! k! (6 - k)!)
    let b = [1.0, 0.5, 5.0 / 44.0, 1.0 / 66.0, 1.0 / 792.0, 1.0 / 15840.0, 1.0 / 665280.0];
    let eye = DMatrix::<f64>::identity(n, n);
    let a2 = &a_s * &a_s;
    let a4 = &a2 * &a2;
    let a6 = &a4 * &a2;

    let u = &a_s * (&eye * b[1] + &a2 * b[3] + &a4 * b[5]);
    let v = &eye * b[0] + &a2 * b[2] + &a4 * b[4] + &a6 * b[6];
    let num = &v + &u;
    let den = &v - &u;
    let Some(mut res) = den.lu().solve(&num) else {
        return Err(MathError::Eval("Padé denominator became singular during matrix_exp.".into()));
    };
    for _ in 0..s {
        res = &res * &res;
    }
    Ok(res)
}

/// Compute eigenvalues & eigenvectors (exact symmetric or general real Schur + complex eigenvalues).
pub fn eigen_analysis(a: &DMatrix<f64>) -> MathResult<Value> {
    if !a.is_square() {
        return Err(MathError::Dimension("Eigendecomposition requires a square matrix.".into()));
    }
    let n = a.nrows();
    let is_sym = (0..n).all(|i| (0..n).all(|j| (a[(i, j)] - a[(j, i)]).abs() < 1e-11));

    if is_sym {
        let eig = a.clone().symmetric_eigen();
        let vals: Vec<Value> = eig.eigenvalues.iter().map(|&v| f64_to_json(if v.abs() < 1e-13 { 0.0 } else { v })).collect();
        let vecs = f64_matrix_to_json(&eig.eigenvectors);
        return Ok(json!({
            "symmetric": true,
            "is_exact": false,
            "method": "numeric_floating_point",
            "eigenvalues": vals,
            "eigenvalues_approx": vals,
            "eigenvectors_columns": vecs,
        }));
    }

    let c_eigs = a.complex_eigenvalues();
    let formatted: Vec<Value> = c_eigs
        .iter()
        .map(|z: &Complex<f64>| {
            if z.im.abs() < 1e-11 {
                json!({"real": if z.re.abs() < 1e-13 { 0.0 } else { z.re }, "imag": 0.0, "str": format_f64_clean(z.re)})
            } else {
                json!({
                    "real": z.re,
                    "imag": z.im,
                    "str": format!("{} {} {}*I", format_f64_clean(z.re), if z.im >= 0.0 { "+" } else { "-" }, format_f64_clean(z.im.abs()))
                })
            }
        })
        .collect();

    // For real eigenvalues, compute eigenvectors via nullspace of (A - lambda*I) via SVD!
    let mut real_evecs = Vec::new();
    for z in c_eigs.iter() {
        if z.im.abs() < 1e-10 {
            let shifted = a - DMatrix::<f64>::identity(n, n) * z.re;
            let svd = shifted.svd(false, true);
            if let Some(vt) = svd.v_t {
                let last_row = vt.row(n - 1);
                let vec: Vec<Value> = last_row.iter().map(|&v| f64_to_json(if v.abs() < 1e-13 { 0.0 } else { v })).collect();
                real_evecs.push(json!({"eigenvalue": z.re, "eigenvector": vec}));
            }
        }
    }

    Ok(json!({
        "symmetric": false,
        "is_exact": false,
        "method": "numeric_floating_point",
        "eigenvalues": formatted,
        "eigenvalues_approx": formatted,
        "real_eigenvectors": real_evecs,
    }))
}

/// Element `a + b*ω` in the quadratic extension `Q(ω)` where `ω² = d`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct QuadElem {
    a: BigRational,
    b: BigRational,
}

impl QuadElem {
    fn zero() -> Self {
        Self { a: BigRational::zero(), b: BigRational::zero() }
    }

    fn one() -> Self {
        Self { a: BigRational::one(), b: BigRational::zero() }
    }

    fn from_rat(r: BigRational) -> Self {
        Self { a: r, b: BigRational::zero() }
    }

    fn is_zero(&self) -> bool {
        self.a.is_zero() && self.b.is_zero()
    }

    fn neg(&self) -> Self {
        Self { a: -&self.a, b: -&self.b }
    }

    fn sub(&self, o: &Self) -> Self {
        Self { a: &self.a - &o.a, b: &self.b - &o.b }
    }

    fn mul(&self, o: &Self, d: &BigRational) -> Self {
        Self {
            a: &self.a * &o.a + &self.b * &o.b * d,
            b: &self.a * &o.b + &self.b * &o.a,
        }
    }

    fn inv(&self, d: &BigRational) -> Option<Self> {
        let norm = &self.a * &self.a - &self.b * &self.b * d;
        if norm.is_zero() {
            return None;
        }
        Some(Self { a: &self.a / &norm, b: -&self.b / &norm })
    }

    fn to_expr(&self, d: &BigRational) -> Expr {
        simplify(&Expr::add(
            Expr::Rat(self.a.clone()),
            Expr::mul(Expr::Rat(self.b.clone()), Expr::sqrt(Expr::Rat(d.clone()))),
        ))
    }
}

/// Exact nullspace basis of `(rm - lam * I)` over `Q(ω)` where `ω² = d`.
fn exact_quad_nullspace(
    rm: &[Vec<BigRational>],
    lam: &QuadElem,
    d: &BigRational,
) -> Option<Vec<Vec<QuadElem>>> {
    let n = rm.len();
    if n == 0 || rm[0].len() != n {
        return Some(vec![]);
    }
    let mut m: Vec<Vec<QuadElem>> = rm
        .iter()
        .enumerate()
        .map(|(i, row)| {
            row.iter()
                .enumerate()
                .map(|(j, val)| {
                    let q = QuadElem::from_rat(val.clone());
                    if i == j { q.sub(lam) } else { q }
                })
                .collect()
        })
        .collect();

    let mut pivots = Vec::new();
    let mut row_idx = 0usize;
    for col in 0..n {
        if row_idx >= n {
            break;
        }
        let Some(p_row) = (row_idx..n).find(|&r| !m[r][col].is_zero()) else {
            continue;
        };
        m.swap(row_idx, p_row);
        let p_inv = m[row_idx][col].inv(d)?;
        for cell in m[row_idx].iter_mut().take(n).skip(col) {
            *cell = cell.mul(&p_inv, d);
        }
        for r in 0..n {
            if r == row_idx || m[r][col].is_zero() {
                continue;
            }
            let factor = m[r][col].clone();
            for c in col..n {
                let prod = factor.mul(&m[row_idx][c], d);
                m[r][c] = m[r][c].sub(&prod);
            }
        }
        pivots.push(col);
        row_idx += 1;
    }

    let free_cols: Vec<usize> = (0..n).filter(|c| !pivots.contains(c)).collect();
    let mut basis = Vec::with_capacity(free_cols.len());
    for &fc in &free_cols {
        let mut vec = vec![QuadElem::zero(); n];
        vec[fc] = QuadElem::one();
        for (ri, &pc) in pivots.iter().enumerate() {
            vec[pc] = m[ri][fc].neg();
        }
        basis.push(vec);
    }
    Some(basis)
}

/// Exact algebraic eigenvalue/eigenvector analysis over Q (and quadratic extensions Q(√d)) paired with numeric eigendecomposition.
pub fn exact_eigen_analysis(rm: &[Vec<BigRational>], numeric_a: &DMatrix<f64>) -> MathResult<Value> {
    let mut num_val = eigen_analysis(numeric_a)?;
    let n = rm.len();
    if n == 0 || n > 8 || rm[0].len() != n {
        return Ok(num_val);
    }

    let (char_poly, char_expr) = exact_charpoly(rm, "lambda")?;
    let (_, factors) = char_poly.factor_over_q();
    let mut eigenvalues_are_exact = true;
    let mut eigenvectors_are_exact = true;
    let mut exact_eigs = Vec::new();
    let mut exact_flat_strings = Vec::new();
    let mut exact_evecs = Vec::new();
    let mut missing_evecs = Vec::new();

    for (fp, mult) in factors {
        let deg = fp.degree();
        if deg == 1 {
            let lam = -&fp.coeffs[0] / &fp.coeffs[1];
            let r = Expr::Rat(lam.clone());
            let pretty = to_pretty(&r);
            for _ in 0..mult {
                exact_flat_strings.push(Value::String(pretty.clone()));
            }
            exact_eigs.push(json!({
                "value": pretty,
                "approx": r.try_approx_string(),
                "latex": to_latex(&r),
                "wolfram": to_wolfram(&r),
                "multiplicity": mult,
                "is_exact": true,
            }));

            let mut shifted = rm.to_vec();
            for (i, row) in shifted.iter_mut().enumerate().take(n) {
                row[i] -= &lam;
            }
            let basis = exact_nullspace(&shifted);
            if !basis.is_empty() {
                let gmult = basis.len();
                let fmt_basis: Vec<Vec<String>> = basis
                    .iter()
                    .map(|v| v.iter().map(ToString::to_string).collect())
                    .collect();
                let fmt_latex: Vec<Vec<String>> = basis
                    .iter()
                    .map(|v| v.iter().map(format_rat_latex).collect())
                    .collect();
                let fmt_wolfram: Vec<Vec<String>> = basis
                    .iter()
                    .map(|v| v.iter().map(ToString::to_string).collect())
                    .collect();
                exact_evecs.push(json!({
                    "eigenvalue": lam.to_string(),
                    "basis": fmt_basis,
                    "latex": fmt_latex,
                    "wolfram": fmt_wolfram,
                    "geometric_multiplicity": gmult,
                    "algebraic_multiplicity": mult,
                }));
            } else {
                eigenvectors_are_exact = false;
                missing_evecs.push(pretty);
            }
            continue;
        }

        if deg == 2 {
            let c0 = &fp.coeffs[0];
            let c1 = &fp.coeffs[1];
            let c2 = &fp.coeffs[2];
            let two = BigRational::from_integer(BigInt::from(2));
            let four = BigRational::from_integer(BigInt::from(4));
            let disc = c1 * c1 - &four * c2 * c0;
            if !disc.is_zero() {
                let two_c2 = c2 * &two;
                let a_part = -c1 / &two_c2;
                let b_mag = BigRational::one() / &two_c2;
                for sign in [BigRational::one(), -BigRational::one()] {
                    let lam_q = QuadElem { a: a_part.clone(), b: &b_mag * &sign };
                    let r = lam_q.to_expr(&disc);
                    let is_ex = r.is_exact();
                    if !is_ex {
                        eigenvalues_are_exact = false;
                    }
                    let pretty = to_pretty(&r);
                    if is_ex {
                        for _ in 0..mult {
                            exact_flat_strings.push(Value::String(pretty.clone()));
                        }
                    }
                    exact_eigs.push(json!({
                        "value": if is_ex { json!(pretty) } else { Value::Null },
                        "approx": if is_ex { json!(r.try_approx_string()) } else { json!(pretty) },
                        "latex": to_latex(&r),
                        "wolfram": to_wolfram(&r),
                        "multiplicity": mult,
                        "is_exact": is_ex,
                    }));

                    let quad_basis = exact_quad_nullspace(rm, &lam_q, &disc);
                    if let Some(basis) = quad_basis
                        && !basis.is_empty()
                    {
                        let gmult = basis.len();
                        let expr_basis: Vec<Vec<Expr>> = basis
                            .into_iter()
                            .map(|v| v.into_iter().map(|q| q.to_expr(&disc)).collect())
                            .collect();
                        let fmt_basis: Vec<Vec<String>> = expr_basis
                            .iter()
                            .map(|v| v.iter().map(to_pretty).collect())
                            .collect();
                        let fmt_latex: Vec<Vec<String>> = expr_basis
                            .iter()
                            .map(|v| v.iter().map(to_latex).collect())
                            .collect();
                        let fmt_wolfram: Vec<Vec<String>> = expr_basis
                            .iter()
                            .map(|v| v.iter().map(to_wolfram).collect())
                            .collect();
                        exact_evecs.push(json!({
                            "eigenvalue": pretty,
                            "basis": fmt_basis,
                            "latex": fmt_latex,
                            "wolfram": fmt_wolfram,
                            "geometric_multiplicity": gmult,
                            "algebraic_multiplicity": mult,
                        }));
                    } else if let Some(lam_r) = r.as_rational() {
                        let mut shifted = rm.to_vec();
                        for (i, row) in shifted.iter_mut().enumerate().take(n) {
                            row[i] -= lam_r;
                        }
                        let basis = exact_nullspace(&shifted);
                        if !basis.is_empty() {
                            let gmult = basis.len();
                            let fmt_basis: Vec<Vec<String>> = basis
                                .iter()
                                .map(|v| v.iter().map(ToString::to_string).collect())
                                .collect();
                            let fmt_latex: Vec<Vec<String>> = basis
                                .iter()
                                .map(|v| v.iter().map(format_rat_latex).collect())
                                .collect();
                            let fmt_wolfram: Vec<Vec<String>> = basis
                                .iter()
                                .map(|v| v.iter().map(ToString::to_string).collect())
                                .collect();
                            exact_evecs.push(json!({
                                "eigenvalue": lam_r.to_string(),
                                "basis": fmt_basis,
                                "latex": fmt_latex,
                                "wolfram": fmt_wolfram,
                                "geometric_multiplicity": gmult,
                                "algebraic_multiplicity": mult,
                            }));
                        } else {
                            eigenvectors_are_exact = false;
                            missing_evecs.push(pretty);
                        }
                    } else {
                        eigenvectors_are_exact = false;
                        missing_evecs.push(pretty);
                    }
                }
                continue;
            }
        }

        let fp_expr = fp.to_expr("lambda");
        let Ok((roots, _)) = crate::cas::solve::solve_equation(&fp_expr, "lambda") else {
            eigenvalues_are_exact = false;
            eigenvectors_are_exact = false;
            missing_evecs.push(format!("roots of {}", to_pretty(&fp_expr)));
            continue;
        };
        for r in roots {
            let is_ex = r.is_exact();
            if !is_ex {
                eigenvalues_are_exact = false;
            }
            let pretty = to_pretty(&r);
            if is_ex {
                for _ in 0..mult {
                    exact_flat_strings.push(Value::String(pretty.clone()));
                }
            }
            exact_eigs.push(json!({
                "value": if is_ex { json!(pretty) } else { Value::Null },
                "approx": if is_ex { json!(r.try_approx_string()) } else { json!(pretty) },
                "latex": to_latex(&r),
                "wolfram": to_wolfram(&r),
                "multiplicity": mult,
                "is_exact": is_ex,
            }));

            if let Some(lam) = r.as_rational() {
                let mut shifted = rm.to_vec();
                for (i, row) in shifted.iter_mut().enumerate().take(n) {
                    row[i] -= lam;
                }
                let basis = exact_nullspace(&shifted);
                if !basis.is_empty() {
                    let gmult = basis.len();
                    let fmt_basis: Vec<Vec<String>> = basis
                        .iter()
                        .map(|v| v.iter().map(ToString::to_string).collect())
                        .collect();
                    let fmt_latex: Vec<Vec<String>> = basis
                        .iter()
                        .map(|v| v.iter().map(format_rat_latex).collect())
                        .collect();
                    let fmt_wolfram: Vec<Vec<String>> = basis
                        .iter()
                        .map(|v| v.iter().map(ToString::to_string).collect())
                        .collect();
                    exact_evecs.push(json!({
                        "eigenvalue": lam.to_string(),
                        "basis": fmt_basis,
                        "latex": fmt_latex,
                        "wolfram": fmt_wolfram,
                        "geometric_multiplicity": gmult,
                        "algebraic_multiplicity": mult,
                    }));
                } else {
                    eigenvectors_are_exact = false;
                    missing_evecs.push(pretty);
                }
            } else {
                eigenvectors_are_exact = false;
                missing_evecs.push(pretty);
            }
        }
    }

    let all_exact = eigenvalues_are_exact && eigenvectors_are_exact && !exact_eigs.is_empty();
    if let Some(obj) = num_val.as_object_mut() {
        obj.insert("characteristic_polynomial".into(), json!(to_pretty(&char_expr)));
        obj.insert("is_exact".into(), json!(all_exact));
        obj.insert("eigenvalues_are_exact".into(), json!(eigenvalues_are_exact));
        obj.insert("eigenvectors_are_exact".into(), json!(eigenvectors_are_exact));
        obj.insert(
            "method".into(),
            json!(if all_exact {
                "exact_algebraic"
            } else if eigenvalues_are_exact {
                "exact_eigenvalues_numeric_eigenvectors"
            } else {
                "mixed_or_numeric_floating_point"
            }),
        );
        obj.insert(
            "eigenvalues_exact".into(),
            if eigenvalues_are_exact { json!(exact_eigs) } else { Value::Null },
        );
        if eigenvectors_are_exact {
            obj.insert("eigenvectors_exact".into(), json!(exact_evecs));
        } else if exact_evecs.is_empty() {
            obj.insert("eigenvectors_exact".into(), Value::Null);
            obj.insert(
                "eigenvectors_exact_note".into(),
                json!("Exact algebraic eigenvectors were not computed for degree >= 3 irrational eigenvalues; use real_eigenvectors / eigenvectors_columns for floating-point approximations."),
            );
        } else {
            obj.insert("eigenvectors_exact".into(), json!(exact_evecs));
            obj.insert("eigenvectors_exact_partial".into(), json!(true));
            obj.insert("eigenvectors_exact_missing".into(), json!(missing_evecs));
        }
        if eigenvalues_are_exact {
            obj.insert("eigenvalues".into(), Value::Array(exact_flat_strings));
        }
    }
    Ok(num_val)
}

/// Inspect matrix mathematical properties (symmetric, skew-symmetric, orthogonal, PD, PSD, invertible, norms, condition number).
pub fn matrix_properties(a: &DMatrix<f64>) -> Value {
    let m = a.nrows();
    let n = a.ncols();
    let square = m == n;
    let frob = a.norm();
    let norm_1 = (0..n)
        .map(|j| (0..m).map(|i| a[(i, j)].abs()).sum::<f64>())
        .fold(0.0_f64, f64::max);
    let norm_inf = (0..m)
        .map(|i| (0..n).map(|j| a[(i, j)].abs()).sum::<f64>())
        .fold(0.0_f64, f64::max);
    let svd = a.clone().svd(false, false);
    let svals: Vec<f64> = svd.singular_values.iter().copied().collect();
    let s_max = svals.first().copied().unwrap_or(0.0);
    let s_min = svals.last().copied().unwrap_or(0.0);
    let tol = (m.max(n) as f64) * f64::EPSILON * s_max.max(1.0);
    let rank = svals.iter().filter(|&&s| s > tol).count();
    let cond = if s_min > 1e-15 { s_max / s_min } else { f64::INFINITY };

    let mut props = json!({
        "shape": [m, n],
        "is_square": square,
        "rank": rank,
        "norms": {
            "frobenius": frob,
            "spectral_2": s_max,
            "l1_col": norm_1,
            "linf_row": norm_inf,
            "nuclear": svals.iter().sum::<f64>(),
        },
        "condition_number": f64_to_json(cond),
        "singular_values": svals.iter().map(|&v| f64_to_json(v)).collect::<Vec<_>>(),
    });

    if square {
        let is_sym = (0..n).all(|i| (0..n).all(|j| (a[(i, j)] - a[(j, i)]).abs() < 1e-10));
        let is_skew = (0..n).all(|i| (0..n).all(|j| (a[(i, j)] + a[(j, i)]).abs() < 1e-10));
        let ata = a.transpose() * a;
        let eye = DMatrix::<f64>::identity(n, n);
        let is_orth = (ata - eye).norm() < 1e-9;
        let is_pd = is_sym && a.clone().cholesky().is_some();
        let det = a.determinant();
        let tr = a.trace();
        if let Some(obj) = props.as_object_mut() {
            obj.insert("determinant".into(), f64_to_json(det));
            obj.insert("trace".into(), f64_to_json(tr));
            obj.insert("is_invertible".into(), json!(det.abs() > 1e-12));
            obj.insert("is_symmetric".into(), json!(is_sym));
            obj.insert("is_skew_symmetric".into(), json!(is_skew));
            obj.insert("is_orthogonal".into(), json!(is_orth));
            obj.insert("is_positive_definite".into(), json!(is_pd));
        }
    }
    props
}

/// Master dispatcher for `linear_algebra` tool operations.
pub fn dispatch_linalg(op: &str, params: &Value) -> MathResult<Value> {
    let lower = op.to_lowercase();
    match lower.as_str() {
        "det" | "determinant" => {
            if let Ok(rm) = parse_rat_matrix(&params["matrix"]) {
                let d = exact_det(&rm)?;
                return Ok(json!({
                    "exact": d.to_string(),
                    "approx": d.to_f64(),
                    "latex": format_rat_latex(&d),
                }));
            }
            if let Ok(m) = parse_f64_matrix(&params["matrix"]) {
                return Ok(json!({ "determinant": f64_to_json(m.determinant()) }));
            }
            let sm = parse_sym_matrix(&params["matrix"])?;
            let d = sym_det(&sm)?;
            Ok(json!({
                "is_exact": true,
                "mode": "symbolic",
                "exact": to_pretty(&d),
                "latex": to_latex(&d),
                "wolfram": to_wolfram(&d),
            }))
        }
        "trace" => {
            if let Ok(rm) = parse_rat_matrix(&params["matrix"]) {
                let t = exact_trace(&rm)?;
                return Ok(json!({ "exact": t.to_string(), "approx": t.to_f64() }));
            }
            if let Ok(m) = parse_f64_matrix(&params["matrix"]) {
                return Ok(json!({ "trace": f64_to_json(m.trace()) }));
            }
            let sm = parse_sym_matrix(&params["matrix"])?;
            let t = sym_trace(&sm)?;
            Ok(json!({
                "is_exact": true,
                "mode": "symbolic",
                "exact": to_pretty(&t),
                "latex": to_latex(&t),
                "wolfram": to_wolfram(&t),
            }))
        }
        "rref" => {
            let rm = parse_rat_matrix(&params["matrix"])?;
            let (rref, pivots, steps) = exact_rref(&rm);
            Ok(json!({
                "rref": rat_matrix_to_json(&rref),
                "latex": rat_matrix_to_latex(&rref),
                "pivot_columns": pivots,
                "rank": pivots.len(),
                "steps": steps,
            }))
        }
        "rank" => {
            if let Ok(rm) = parse_rat_matrix(&params["matrix"]) {
                let (_, pivots, _) = exact_rref(&rm);
                return Ok(json!({ "rank": pivots.len(), "pivot_columns": pivots }));
            }
            let m = parse_f64_matrix(&params["matrix"])?;
            let p = matrix_properties(&m);
            Ok(json!({ "rank": p["rank"] }))
        }
        "inverse" => {
            if let Ok(rm) = parse_rat_matrix(&params["matrix"]) {
                let inv = exact_inverse(&rm)?;
                return Ok(json!({
                    "exact": rat_matrix_to_json(&inv),
                    "latex": rat_matrix_to_latex(&inv),
                }));
            }
            if let Ok(m) = parse_f64_matrix(&params["matrix"]) {
                let inv = m
                    .try_inverse()
                    .ok_or_else(|| MathError::Domain("Matrix is singular and not invertible.".into()))?;
                return Ok(json!({ "inverse": f64_matrix_to_json(&inv) }));
            }
            let sm = parse_sym_matrix(&params["matrix"])?;
            let inv = sym_inverse(&sm)?;
            Ok(sym_matrix_response(&inv))
        }
        "pseudoinverse" | "pinv" => {
            let m = parse_f64_matrix(&params["matrix"])?;
            let pinv = m
                .pseudo_inverse(1e-12)
                .map_err(|e| MathError::Eval(format!("Pseudoinverse failed: {e}")))?;
            Ok(json!({ "pseudoinverse": f64_matrix_to_json(&pinv) }))
        }
        "nullspace" | "kernel" => {
            let rm = parse_rat_matrix(&params["matrix"])?;
            let ns = exact_nullspace(&rm);
            Ok(json!({
                "nullity": ns.len(),
                "basis": rat_matrix_to_json(&ns),
            }))
        }
        "columnspace" => {
            let rm = parse_rat_matrix(&params["matrix"])?;
            let (_, pivots, _) = exact_rref(&rm);
            let basis: Vec<Vec<BigRational>> = pivots
                .iter()
                .map(|&pc| rm.iter().map(|row| row[pc].clone()).collect())
                .collect();
            Ok(json!({
                "dimension": basis.len(),
                "pivot_columns": pivots,
                "basis": rat_matrix_to_json(&basis),
            }))
        }
        "solve_linear" | "solve" => {
            let b_arr = params["vector"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide RHS vector in 'vector'.".into()))?;
            if let Ok(a) = parse_f64_matrix(&params["matrix"]) {
                let b_vals: Vec<f64> = b_arr.iter().map(json_to_f64).collect::<MathResult<_>>()?;
                if a.nrows() != b_vals.len() {
                    return Err(MathError::Dimension("Row count of A must match length of b.".into()));
                }
                // Try exact rational solve first for square matrices
                if a.is_square()
                    && let Ok(rm) = parse_rat_matrix(&params["matrix"])
                    && let Ok(rb) = b_arr.iter().map(json_to_rational).collect::<MathResult<Vec<_>>>()
                {
                    let n = rm.len();
                    let mut aug = rm;
                    for i in 0..n {
                        aug[i].push(rb[i].clone());
                    }
                    if let Ok(sol) = crate::cas::simplify::solve_rat_linear_unique(&mut aug) {
                        return Ok(json!({
                            "mode": "exact_unique",
                            "exact": sol.iter().map(ToString::to_string).collect::<Vec<_>>(),
                            "approx": sol.iter().map(|r| r.to_f64()).collect::<Vec<_>>(),
                        }));
                    }
                }
                let bvec = DVector::from_vec(b_vals);
                let svd = a.clone().svd(true, true);
                let x = svd
                    .solve(&bvec, 1e-12)
                    .map_err(|e| MathError::Eval(format!("Linear solve failed: {e}")))?;
                let residual = (&a * &x - &bvec).norm();
                return Ok(json!({
                    "mode": if a.is_square() && residual < 1e-9 { "numeric_unique" } else { "least_squares" },
                    "solution": x.iter().map(|&v| f64_to_json(v)).collect::<Vec<_>>(),
                    "residual_norm": residual,
                }));
            }
            let sa = parse_sym_matrix(&params["matrix"])?;
            let sb: Vec<Expr> = b_arr.iter().map(json_to_sym_expr).collect::<MathResult<_>>()?;
            let sol = sym_solve_linear(&sa, &sb)?;
            Ok(json!({
                "is_exact": true,
                "mode": "symbolic_cramer",
                "exact": sol.iter().map(to_pretty).collect::<Vec<_>>(),
                "latex": sol.iter().map(to_latex).collect::<Vec<_>>(),
                "wolfram": sol.iter().map(to_wolfram).collect::<Vec<_>>(),
            }))
        }
        "eigen" | "eigenvalues" => {
            if let Ok(a) = parse_f64_matrix(&params["matrix"]) {
                return if a.nrows() <= 8
                    && let Ok(rm) = parse_rat_matrix(&params["matrix"])
                {
                    exact_eigen_analysis(&rm, &a)
                } else {
                    eigen_analysis(&a)
                };
            }
            let sm = parse_sym_matrix(&params["matrix"])?;
            sym_eigen_2x2(&sm)
        }
        "charpoly" => {
            let var = params["variable"].as_str().unwrap_or("lambda");
            if let Ok(rm) = parse_rat_matrix(&params["matrix"]) {
                let (_, expr) = exact_charpoly(&rm, var)?;
                return Ok(json!({
                    "polynomial": crate::cas::format::to_pretty(&expr),
                    "latex": crate::cas::format::to_latex(&expr),
                    "wolfram": crate::cas::format::to_wolfram(&expr),
                }));
            }
            let sm = parse_sym_matrix(&params["matrix"])?;
            let p = sym_charpoly(&sm, var)?;
            Ok(json!({
                "is_exact": true,
                "mode": "symbolic",
                "polynomial": to_pretty(&p),
                "latex": to_latex(&p),
                "wolfram": to_wolfram(&p),
            }))
        }
        "svd" => {
            let a = parse_f64_matrix(&params["matrix"])?;
            let svd = a.svd(true, true);
            Ok(json!({
                "singular_values": svd.singular_values.iter().map(|&v| f64_to_json(v)).collect::<Vec<_>>(),
                "U": svd.u.as_ref().map(f64_matrix_to_json),
                "V_transpose": svd.v_t.as_ref().map(f64_matrix_to_json),
            }))
        }
        "qr" => {
            let a = parse_f64_matrix(&params["matrix"])?;
            let qr = a.qr();
            Ok(json!({
                "Q": f64_matrix_to_json(&qr.q()),
                "R": f64_matrix_to_json(&qr.r()),
            }))
        }
        "lu" => {
            let a = parse_f64_matrix(&params["matrix"])?;
            let lu = a.lu();
            let (p, l, u) = lu.unpack();
            let mut p_mat = DMatrix::<f64>::identity(l.nrows(), l.nrows());
            p.permute_rows(&mut p_mat);
            Ok(json!({
                "P": f64_matrix_to_json(&p_mat),
                "L": f64_matrix_to_json(&l),
                "U": f64_matrix_to_json(&u),
            }))
        }
        "cholesky" => {
            let a = parse_f64_matrix(&params["matrix"])?;
            let chol = a
                .cholesky()
                .ok_or_else(|| MathError::Domain("Matrix is not symmetric positive definite (Cholesky failed).".into()))?;
            Ok(json!({ "L": f64_matrix_to_json(&chol.l()) }))
        }
        "matrix_exp" | "expm" => {
            let a = parse_f64_matrix(&params["matrix"])?;
            let e = matrix_exp_f64(&a)?;
            Ok(json!({ "exp_matrix": f64_matrix_to_json(&e) }))
        }
        "matrix_power" | "power" => {
            let k = params["power"]
                .as_i64()
                .ok_or_else(|| MathError::Parse("Provide integer 'power' for matrix_power.".into()))?;
            if k.abs() > 1000 {
                return Err(MathError::Safety("Matrix power |k| capped at 1000.".into()));
            }
            if let Ok(rm) = parse_rat_matrix(&params["matrix"]) {
                let n = rm.len();
                if rm[0].len() != n {
                    return Err(MathError::Dimension("Matrix power requires a square matrix.".into()));
                }
                let mut base = if k < 0 { exact_inverse(&rm)? } else { rm };
                let mut e = k.unsigned_abs();
                let mut acc = vec![vec![BigRational::zero(); n]; n];
                for (i, row) in acc.iter_mut().enumerate().take(n) {
                    row[i] = BigRational::one();
                }
                while e > 0 {
                    if e & 1 == 1 {
                        acc = rat_matmul(&acc, &base)?;
                    }
                    e >>= 1;
                    if e > 0 {
                        base = rat_matmul(&base, &base)?;
                    }
                }
                return Ok(json!({
                    "exact": rat_matrix_to_json(&acc),
                    "latex": rat_matrix_to_latex(&acc),
                }));
            }
            let mut base = parse_f64_matrix(&params["matrix"])?;
            if k < 0 {
                base = base.try_inverse().ok_or_else(|| MathError::Domain("Singular matrix for negative power.".into()))?;
            }
            let n = base.nrows();
            let mut acc = DMatrix::<f64>::identity(n, n);
            let mut e = k.unsigned_abs();
            while e > 0 {
                if e & 1 == 1 {
                    acc = &acc * &base;
                }
                base = &base * &base;
                e >>= 1;
            }
            Ok(json!({ "result": f64_matrix_to_json(&acc) }))
        }
        "multiply" | "matmul" => {
            if let (Ok(a), Ok(b)) = (parse_rat_matrix(&params["matrix"]), parse_rat_matrix(&params["matrix_b"])) {
                let c = rat_matmul(&a, &b)?;
                return Ok(json!({
                    "exact": rat_matrix_to_json(&c),
                    "latex": rat_matrix_to_latex(&c),
                }));
            }
            if let (Ok(a), Ok(b)) = (parse_f64_matrix(&params["matrix"]), parse_f64_matrix(&params["matrix_b"])) {
                if a.ncols() != b.nrows() {
                    return Err(MathError::Dimension("Inner matrix dimensions must match for multiplication.".into()));
                }
                return Ok(json!({ "result": f64_matrix_to_json(&(a * b)) }));
            }
            let sa = parse_sym_matrix(&params["matrix"])?;
            let sb = parse_sym_matrix(&params["matrix_b"])?;
            let sc = sym_matmul(&sa, &sb)?;
            Ok(sym_matrix_response(&sc))
        }
        "kronecker" => {
            let a = parse_f64_matrix(&params["matrix"])?;
            let b = parse_f64_matrix(&params["matrix_b"])?;
            let k = a.kronecker(&b);
            Ok(json!({
                "shape": [k.nrows(), k.ncols()],
                "result": f64_matrix_to_json(&k),
            }))
        }
        "gram_schmidt" => {
            let a = parse_f64_matrix(&params["matrix"])?;
            // Treat rows (or columns) as input vectors; treat rows as vectors
            let mut ortho: Vec<DVector<f64>> = Vec::new();
            for i in 0..a.nrows() {
                let mut v = DVector::from_iterator(a.ncols(), a.row(i).iter().copied());
                for u in &ortho {
                    let proj = v.dot(u);
                    v -= u * proj;
                }
                let nrm = v.norm();
                if nrm > 1e-12 {
                    ortho.push(v / nrm);
                }
            }
            let out: Vec<Vec<Value>> = ortho
                .iter()
                .map(|v| v.iter().map(|&x| f64_to_json(if x.abs() < 1e-13 { 0.0 } else { x })).collect())
                .collect();
            Ok(json!({ "orthonormal_basis": out, "dimension": out.len() }))
        }
        "properties" | "norms" | "condition_number" => {
            let a = parse_f64_matrix(&params["matrix"])?;
            Ok(matrix_properties(&a))
        }
        "transpose" => {
            if let Ok(a) = parse_f64_matrix(&params["matrix"]) {
                return Ok(json!({ "transpose": f64_matrix_to_json(&a.transpose()) }));
            }
            let sm = parse_sym_matrix(&params["matrix"])?;
            let t = sym_transpose(&sm);
            Ok(sym_matrix_response(&t))
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown linear_algebra operation '{op}'. Supported: det, trace, rank, rref, inverse, pseudoinverse, nullspace, columnspace, solve_linear, eigen, charpoly, svd, qr, lu, cholesky, matrix_exp, matrix_power, multiply, kronecker, gram_schmidt, transpose, properties."
        ))),
    }
}

fn format_rat_latex(r: &BigRational) -> String {
    if r.is_integer() {
        r.numer().to_string()
    } else if r.is_negative() {
        let p = -r;
        format!(r"-\frac{{{}}}{{{}}}", p.numer(), p.denom())
    } else {
        format!(r"\frac{{{}}}{{{}}}", r.numer(), r.denom())
    }
}

// ============================================================================
// Exact Symbolic Matrix Algebra (up to 6x6 arbitrary CAS expressions)
// ============================================================================

fn json_to_sym_expr(v: &Value) -> MathResult<Expr> {
    if let Some(i) = v.as_i64() {
        return Ok(Expr::int(i));
    }
    if let Some(f) = v.as_f64() {
        return Ok(if let Some(r) = float_to_rational(f) {
            Expr::Rat(r)
        } else {
            Expr::float(f)
        });
    }
    if let Some(s) = v.as_str() {
        return Ok(simplify(&parse_expr(s)?));
    }
    Err(MathError::Parse(format!("Cannot parse symbolic matrix entry {v}.")))
}

/// Parse a 2D JSON array into an exact symbolic matrix (up to 6x6).
pub fn parse_sym_matrix(val: &Value) -> MathResult<Vec<Vec<Expr>>> {
    let rows = val
        .as_array()
        .ok_or_else(|| MathError::Parse("Matrix must be a 2D array of expressions.".into()))?;
    let m = rows.len();
    if m == 0 {
        return Err(MathError::Dimension("Matrix cannot be empty.".into()));
    }
    let n = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Matrix rows must be arrays.".into()))?
        .len();
    if n == 0 {
        return Err(MathError::Dimension("Matrix cannot have 0 columns.".into()));
    }
    if m > 6 || n > 6 {
        return Err(MathError::Safety(format!("Symbolic matrix dimension ({m}x{n}) exceeds limit (6x6).")));
    }
    let mut out = Vec::with_capacity(m);
    for (ri, r) in rows.iter().enumerate() {
        let cols = r.as_array().ok_or_else(|| MathError::Parse(format!("Row {ri} is not an array.")))?;
        if cols.len() != n {
            return Err(MathError::Dimension(format!("Row {ri} has length {}, expected {n}.", cols.len())));
        }
        out.push(cols.iter().map(json_to_sym_expr).collect::<MathResult<_>>()?);
    }
    Ok(out)
}

fn sym_minor(m: &[Vec<Expr>], skip_r: usize, skip_c: usize) -> Vec<Vec<Expr>> {
    m.iter()
        .enumerate()
        .filter(|(r, _)| *r != skip_r)
        .map(|(_, row)| {
            row.iter()
                .enumerate()
                .filter(|(c, _)| *c != skip_c)
                .map(|(_, x)| x.clone())
                .collect()
        })
        .collect()
}

pub fn sym_det(m: &[Vec<Expr>]) -> MathResult<Expr> {
    let n = m.len();
    if m.iter().any(|r| r.len() != n) {
        return Err(MathError::Dimension("Determinant requires a square matrix.".into()));
    }
    Ok(match n {
        1 => simplify(&m[0][0]),
        2 => cancel(&simplify(&Expr::sub(
            Expr::mul(m[0][0].clone(), m[1][1].clone()),
            Expr::mul(m[0][1].clone(), m[1][0].clone()),
        )), None),
        3 => {
            let p1 = Expr::Mul(vec![m[0][0].clone(), m[1][1].clone(), m[2][2].clone()]);
            let p2 = Expr::Mul(vec![m[0][1].clone(), m[1][2].clone(), m[2][0].clone()]);
            let p3 = Expr::Mul(vec![m[0][2].clone(), m[1][0].clone(), m[2][1].clone()]);
            let n1 = Expr::Mul(vec![m[0][2].clone(), m[1][1].clone(), m[2][0].clone()]);
            let n2 = Expr::Mul(vec![m[0][0].clone(), m[1][2].clone(), m[2][1].clone()]);
            let n3 = Expr::Mul(vec![m[0][1].clone(), m[1][0].clone(), m[2][2].clone()]);
            cancel(&simplify(&Expr::sub(Expr::Add(vec![p1, p2, p3]), Expr::Add(vec![n1, n2, n3]))), None)
        }
        _ => {
            let mut acc = Expr::zero();
            for c in 0..n {
                if m[0][c].is_zero() {
                    continue;
                }
                let sub = sym_minor(m, 0, c);
                let cof = Expr::mul(m[0][c].clone(), sym_det(&sub)?);
                acc = if c % 2 == 0 {
                    Expr::add(acc, cof)
                } else {
                    Expr::sub(acc, cof)
                };
            }
            cancel(&simplify(&acc), None)
        }
    })
}

pub fn sym_trace(m: &[Vec<Expr>]) -> MathResult<Expr> {
    let n = m.len();
    if m.iter().any(|r| r.len() != n) {
        return Err(MathError::Dimension("Trace requires a square matrix.".into()));
    }
    Ok(simplify(&Expr::Add((0..n).map(|i| m[i][i].clone()).collect())))
}

pub fn sym_transpose(m: &[Vec<Expr>]) -> Vec<Vec<Expr>> {
    let rows = m.len();
    let cols = m[0].len();
    (0..cols)
        .map(|c| (0..rows).map(|r| m[r][c].clone()).collect())
        .collect()
}

pub fn sym_matmul(a: &[Vec<Expr>], b: &[Vec<Expr>]) -> MathResult<Vec<Vec<Expr>>> {
    let m = a.len();
    let k = a[0].len();
    if b.len() != k {
        return Err(MathError::Dimension("Inner matrix dimensions must match for symbolic multiplication.".into()));
    }
    let n = b[0].len();
    let mut out = Vec::with_capacity(m);
    for row_a in a {
        let mut rvec = Vec::with_capacity(n);
        #[allow(clippy::needless_range_loop)]
        for c in 0..n {
            let terms: Vec<Expr> = (0..k).map(|j| Expr::mul(row_a[j].clone(), b[j][c].clone())).collect();
            rvec.push(cancel(&simplify(&Expr::Add(terms)), None));
        }
        out.push(rvec);
    }
    Ok(out)
}

pub fn sym_inverse(m: &[Vec<Expr>]) -> MathResult<Vec<Vec<Expr>>> {
    let n = m.len();
    if m.iter().any(|r| r.len() != n) {
        return Err(MathError::Dimension("Inverse requires a square matrix.".into()));
    }
    let d = sym_det(m)?;
    if d.is_zero() {
        return Err(MathError::Domain("Symbolic matrix is singular (det = 0).".into()));
    }
    if n == 1 {
        return Ok(vec![vec![cancel(&simplify(&Expr::div(Expr::one(), d)), None)]]);
    }
    let mut inv = vec![vec![Expr::zero(); n]; n];
    for (c, inv_col) in inv.iter_mut().enumerate().take(n) {
        for (r, slot) in inv_col.iter_mut().enumerate().take(n) {
            let sub = sym_minor(m, r, c);
            let sub_d = sym_det(&sub)?;
            let signed = if (r + c) % 2 == 0 { sub_d } else { Expr::neg(sub_d) };
            *slot = cancel(&simplify(&Expr::div(signed, d.clone())), None);
        }
    }
    Ok(inv)
}

pub fn sym_charpoly(m: &[Vec<Expr>], var: &str) -> MathResult<Expr> {
    let n = m.len();
    if m.iter().any(|r| r.len() != n) {
        return Err(MathError::Dimension("Characteristic polynomial requires a square matrix.".into()));
    }
    let lam = Expr::sym(var);
    let mut mat = Vec::with_capacity(n);
    for (r, row) in m.iter().enumerate() {
        let mut rvec = Vec::with_capacity(n);
        for (c, x) in row.iter().enumerate() {
            rvec.push(if r == c {
                simplify(&Expr::sub(lam.clone(), x.clone()))
            } else {
                simplify(&Expr::neg(x.clone()))
            });
        }
        mat.push(rvec);
    }
    let det = sym_det(&mat)?;
    Ok(crate::cas::simplify::collect(&expand(&det), var))
}

pub fn sym_solve_linear(a: &[Vec<Expr>], b: &[Expr]) -> MathResult<Vec<Expr>> {
    let n = a.len();
    if a.iter().any(|r| r.len() != n) || b.len() != n {
        return Err(MathError::Dimension("Symbolic Cramer's rule requires square A (n x n) and vector b (len n).".into()));
    }
    let det_a = sym_det(a)?;
    if det_a.is_zero() {
        return Err(MathError::Domain("Symbolic system is singular (det(A) = 0).".into()));
    }
    let mut sol = Vec::with_capacity(n);
    for j in 0..n {
        let mut aj = a.to_vec();
        for (r, val) in b.iter().enumerate() {
            aj[r][j] = val.clone();
        }
        let det_j = sym_det(&aj)?;
        sol.push(cancel(&simplify(&Expr::div(det_j, det_a.clone())), None));
    }
    Ok(sol)
}

fn sym_eigen_2x2(m: &[Vec<Expr>]) -> MathResult<Value> {
    if m.len() != 2 || m[0].len() != 2 || m[1].len() != 2 {
        return Err(MathError::Unsupported(
            "Symbolic eigenvalues with free variables are supported for 2x2 matrices; use 'charpoly' for 3x3..=6x6.".into(),
        ));
    }
    let tr = sym_trace(m)?;
    let det = sym_det(m)?;
    let disc = simplify(&Expr::sub(
        Expr::pow(tr.clone(), Expr::int(2)),
        Expr::mul(Expr::int(4), det),
    ));
    let sqrt_d = simplify(&Expr::sqrt(disc));
    let l1 = cancel(&simplify(&Expr::div(Expr::add(tr.clone(), sqrt_d.clone()), Expr::int(2))), None);
    let l2 = cancel(&simplify(&Expr::div(Expr::sub(tr, sqrt_d), Expr::int(2))), None);
    Ok(json!({
        "is_exact": true,
        "mode": "symbolic_2x2",
        "eigenvalues_exact": [to_pretty(&l1), to_pretty(&l2)],
        "latex": [to_latex(&l1), to_latex(&l2)],
        "wolfram": [to_wolfram(&l1), to_wolfram(&l2)],
    }))
}

fn sym_matrix_response(m: &[Vec<Expr>]) -> Value {
    let exact: Vec<Vec<String>> = m.iter().map(|r| r.iter().map(to_pretty).collect()).collect();
    let latex_rows: Vec<String> = m
        .iter()
        .map(|r| r.iter().map(to_latex).collect::<Vec<_>>().join(" & "))
        .collect();
    let latex = format!(r"\begin{{pmatrix}} {} \end{{pmatrix}}", latex_rows.join(r" \\ "));
    let wolfram = format!(
        "{{{}}}",
        m.iter()
            .map(|r| format!("{{{}}}", r.iter().map(to_wolfram).collect::<Vec<_>>().join(", ")))
            .collect::<Vec<_>>()
            .join(", ")
    );
    json!({
        "is_exact": true,
        "mode": "symbolic",
        "exact": exact,
        "latex": latex,
        "wolfram": wolfram,
    })
}
