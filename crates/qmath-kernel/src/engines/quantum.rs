//! Quantum Mechanics & Quantum Computing Mathematics Engine (True to QuantumMath-MCP!).
//!
//! Features:
//! - Multi-qubit statevector & density matrix simulation (up to 14 qubits, Complex64)
//! - Universal quantum gate library (I, X, Y, Z, H, S, Sdg, T, Tdg, SX, Rx, Ry, Rz, Phase, U3, CNOT, CY, CZ, SWAP, Toffoli)
//! - Bloch vector, purity Tr(rho^2), von Neumann entropy S(rho)
//! - Partial trace, entanglement entropy, 2-qubit Wootters concurrence, Schmidt decomposition
//! - Operator algebra: commutator [A,B], anticommutator {A,B}, expectation value, variance,
//!   Heisenberg-Robertson uncertainty check, Hermitian/Unitary verification, unitary evolution e^(-iHt)|psi>
//! - Fidelity & trace distance, Spin-s angular momentum matrices (Sx, Sy, Sz, S+, S-),
//!   exact Clebsch-Gordan coefficients, Hydrogen atom & Quantum Harmonic Oscillator spectra!

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use nalgebra::{Complex, DMatrix, DVector};
use serde_json::{Value, json};
use statrs::function::gamma::ln_gamma;

use crate::cas::expr::format_f64_clean;
use crate::cas::parser::parse_expr;
use crate::cas::simplify::simplify;
use crate::response::f64_to_json;
use crate::safety::{MAX_QUBITS, MathError, MathResult};

type C64 = Complex<f64>;

fn c(re: f64, im: f64) -> C64 {
    Complex::new(re, im)
}

fn parse_complex_json(v: &Value) -> MathResult<C64> {
    if let Some(f) = v.as_f64() {
        return Ok(c(f, 0.0));
    }
    if let Some(s) = v.as_str() {
        let e = simplify(&parse_expr(s)?);
        let z = e.eval_complex(&std::collections::HashMap::new())?;
        return Ok(c(z.re, z.im));
    }
    if let Some(arr) = v.as_array()
        && arr.len() == 2
        && let (Some(re), Some(im)) = (arr[0].as_f64(), arr[1].as_f64())
    {
        return Ok(c(re, im));
    }
    if let Some(obj) = v.as_object() {
        let re = obj.get("re").or_else(|| obj.get("real")).and_then(Value::as_f64).unwrap_or(0.0);
        let im = obj.get("im").or_else(|| obj.get("imag")).and_then(Value::as_f64).unwrap_or(0.0);
        return Ok(c(re, im));
    }
    Err(MathError::Parse(format!("Cannot parse complex entry {v}.")))
}

fn parse_cmat(val: &Value) -> MathResult<DMatrix<C64>> {
    let rows = val
        .as_array()
        .ok_or_else(|| MathError::Parse("Complex matrix must be a 2D array.".into()))?;
    let m = rows.len();
    if m == 0 {
        return Err(MathError::Dimension("Matrix cannot be empty.".into()));
    }
    let n = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Matrix row must be an array.".into()))?
        .len();
    let mut data = Vec::with_capacity(m * n);
    for r in rows {
        let cols = r.as_array().ok_or_else(|| MathError::Parse("Row must be array.".into()))?;
        if cols.len() != n {
            return Err(MathError::Dimension("Ragged complex matrix.".into()));
        }
        for cell in cols {
            data.push(parse_complex_json(cell)?);
        }
    }
    Ok(DMatrix::from_row_slice(m, n, &data))
}

fn c_to_json(z: C64) -> Value {
    let re = if z.re.abs() < 1e-13 { 0.0 } else { z.re };
    let im = if z.im.abs() < 1e-13 { 0.0 } else { z.im };
    if im == 0.0 {
        json!({ "re": re, "im": 0.0, "str": format_f64_clean(re) })
    } else if re == 0.0 {
        json!({ "re": 0.0, "im": im, "str": format!("{}*I", format_f64_clean(im)) })
    } else {
        json!({
            "re": re,
            "im": im,
            "str": format!("{} {} {}*I", format_f64_clean(re), if im >= 0.0 { "+" } else { "-" }, format_f64_clean(im.abs()))
        })
    }
}

fn cmat_to_json(m: &DMatrix<C64>) -> Value {
    Value::Array(
        (0..m.nrows())
            .map(|i| Value::Array((0..m.ncols()).map(|j| c_to_json(m[(i, j)])).collect()))
            .collect(),
    )
}

fn parse_named_or_vec_state(val: &Value) -> MathResult<(Vec<C64>, usize)> {
    if let Some(name) = val.as_str() {
        let clean = name.trim().trim_start_matches('|').trim_end_matches('>').to_lowercase();
        let sv = match clean.as_str() {
            "0" => vec![c(1.0, 0.0), c(0.0, 0.0)],
            "1" => vec![c(0.0, 0.0), c(1.0, 0.0)],
            "+" => vec![c(FRAC_1_SQRT_2, 0.0), c(FRAC_1_SQRT_2, 0.0)],
            "-" => vec![c(FRAC_1_SQRT_2, 0.0), c(-FRAC_1_SQRT_2, 0.0)],
            "+i" | "i" => vec![c(FRAC_1_SQRT_2, 0.0), c(0.0, FRAC_1_SQRT_2)],
            "-i" => vec![c(FRAC_1_SQRT_2, 0.0), c(0.0, -FRAC_1_SQRT_2)],
            "phi+" | "bell+" | "bell00" => vec![c(FRAC_1_SQRT_2, 0.0), c(0.0, 0.0), c(0.0, 0.0), c(FRAC_1_SQRT_2, 0.0)],
            "phi-" | "bell-" | "bell10" => vec![c(FRAC_1_SQRT_2, 0.0), c(0.0, 0.0), c(0.0, 0.0), c(-FRAC_1_SQRT_2, 0.0)],
            "psi+" | "bell01" => vec![c(0.0, 0.0), c(FRAC_1_SQRT_2, 0.0), c(FRAC_1_SQRT_2, 0.0), c(0.0, 0.0)],
            "psi-" | "singlet" | "bell11" => vec![c(0.0, 0.0), c(FRAC_1_SQRT_2, 0.0), c(-FRAC_1_SQRT_2, 0.0), c(0.0, 0.0)],
            "ghz" | "ghz3" => vec![c(FRAC_1_SQRT_2, 0.0), c(0.0, 0.0), c(0.0, 0.0), c(0.0, 0.0), c(0.0, 0.0), c(0.0, 0.0), c(0.0, 0.0), c(FRAC_1_SQRT_2, 0.0)],
            "w" | "w3" => {
                let s = 1.0 / 3.0_f64.sqrt();
                vec![c(0.0, 0.0), c(s, 0.0), c(s, 0.0), c(0.0, 0.0), c(s, 0.0), c(0.0, 0.0), c(0.0, 0.0), c(0.0, 0.0)]
            }
            bits if bits.chars().all(|ch| ch == '0' || ch == '1') && !bits.is_empty() => {
                let n = bits.len();
                if n > MAX_QUBITS {
                    return Err(MathError::Safety(format!("Qubit count {n} exceeds limit ({MAX_QUBITS}).")));
                }
                let idx = usize::from_str_radix(bits, 2).unwrap_or(0);
                let mut v = vec![c(0.0, 0.0); 1 << n];
                v[idx] = c(1.0, 0.0);
                v
            }
            _ => return Err(MathError::Parse(format!("Unknown named quantum state '{name}'."))),
        };
        let n = (sv.len() as f64).log2().round() as usize;
        return Ok((sv, n));
    }
    let arr = val
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'state' as named ket (e.g. '|00>', '|Phi+>', '|+>') or amplitude array.".into()))?;
    let dim = arr.len();
    if dim < 2 || !dim.is_power_of_two() {
        return Err(MathError::Dimension(format!("Statevector length ({dim}) must be a power of 2 >= 2.")));
    }
    let n = dim.trailing_zeros() as usize;
    if n > MAX_QUBITS {
        return Err(MathError::Safety(format!("Qubit count {n} exceeds limit ({MAX_QUBITS}).")));
    }
    let mut sv: Vec<C64> = arr.iter().map(parse_complex_json).collect::<MathResult<_>>()?;
    let norm: f64 = sv.iter().map(|z| z.norm_sqr()).sum::<f64>().sqrt();
    if norm < 1e-14 {
        return Err(MathError::Domain("Quantum statevector cannot be the zero vector.".into()));
    }
    for z in &mut sv {
        *z /= norm;
    }
    Ok((sv, n))
}

fn format_dirac_ket(sv: &[C64], n_qubits: usize) -> (String, String) {
    let mut parts_txt = Vec::new();
    let mut parts_ltx = Vec::new();
    for (idx, &amp) in sv.iter().enumerate() {
        if amp.norm() < 1e-9 {
            continue;
        }
        let bits = format!("{idx:0width$b}", width = n_qubits);
        let a_s = c_to_json(amp)["str"].as_str().unwrap_or("").to_string();
        parts_txt.push(format!("({a_s})|{bits}>"));
        parts_ltx.push(format!(r"\left({a_s}\right)\left|{bits}\right\rangle"));
    }
    if parts_txt.is_empty() {
        ("0".into(), "0".into())
    } else {
        (parts_txt.join(" + "), parts_ltx.join(" + "))
    }
}

fn single_qubit_gate(name: &str, params: &[f64]) -> MathResult<[[C64; 2]; 2]> {
    let p0 = params.first().copied().unwrap_or(0.0);
    let p1 = params.get(1).copied().unwrap_or(0.0);
    let p2 = params.get(2).copied().unwrap_or(0.0);
    match name.to_lowercase().as_str() {
        "i" | "id" => Ok([[c(1.0, 0.0), c(0.0, 0.0)], [c(0.0, 0.0), c(1.0, 0.0)]]),
        "x" | "not" => Ok([[c(0.0, 0.0), c(1.0, 0.0)], [c(1.0, 0.0), c(0.0, 0.0)]]),
        "y" => Ok([[c(0.0, 0.0), c(0.0, -1.0)], [c(0.0, 1.0), c(0.0, 0.0)]]),
        "z" => Ok([[c(1.0, 0.0), c(0.0, 0.0)], [c(0.0, 0.0), c(-1.0, 0.0)]]),
        "h" | "hadamard" => Ok([
            [c(FRAC_1_SQRT_2, 0.0), c(FRAC_1_SQRT_2, 0.0)],
            [c(FRAC_1_SQRT_2, 0.0), c(-FRAC_1_SQRT_2, 0.0)],
        ]),
        "s" => Ok([[c(1.0, 0.0), c(0.0, 0.0)], [c(0.0, 0.0), c(0.0, 1.0)]]),
        "sdg" => Ok([[c(1.0, 0.0), c(0.0, 0.0)], [c(0.0, 0.0), c(0.0, -1.0)]]),
        "t" => Ok([[c(1.0, 0.0), c(0.0, 0.0)], [c(0.0, 0.0), Complex::from_polar(1.0, PI / 4.0)]]),
        "tdg" => Ok([[c(1.0, 0.0), c(0.0, 0.0)], [c(0.0, 0.0), Complex::from_polar(1.0, -PI / 4.0)]]),
        "sx" => Ok([[c(0.5, 0.5), c(0.5, -0.5)], [c(0.5, -0.5), c(0.5, 0.5)]]),
        "rx" => Ok([
            [c((p0 / 2.0).cos(), 0.0), c(0.0, -(p0 / 2.0).sin())],
            [c(0.0, -(p0 / 2.0).sin()), c((p0 / 2.0).cos(), 0.0)],
        ]),
        "ry" => Ok([
            [c((p0 / 2.0).cos(), 0.0), c(-(p0 / 2.0).sin(), 0.0)],
            [c((p0 / 2.0).sin(), 0.0), c((p0 / 2.0).cos(), 0.0)],
        ]),
        "rz" => Ok([
            [Complex::from_polar(1.0, -p0 / 2.0), c(0.0, 0.0)],
            [c(0.0, 0.0), Complex::from_polar(1.0, p0 / 2.0)],
        ]),
        "p" | "phase" => Ok([[c(1.0, 0.0), c(0.0, 0.0)], [c(0.0, 0.0), Complex::from_polar(1.0, p0)]]),
        "u3" | "u" => {
            let ct = (p0 / 2.0).cos();
            let st = (p0 / 2.0).sin();
            Ok([
                [c(ct, 0.0), -Complex::from_polar(st, p2)],
                [Complex::from_polar(st, p1), Complex::from_polar(ct, p1 + p2)],
            ])
        }
        _ => Err(MathError::Unsupported(format!("Unknown single-qubit gate '{name}'."))),
    }
}

/// Apply single-qubit gate to qubit `q` (big-endian: qubit 0 is MSB, matching standard Dirac |q0 q1 ... q_{n-1}>).
fn apply_1q(sv: &mut [C64], n: usize, q: usize, u: [[C64; 2]; 2]) -> MathResult<()> {
    if q >= n {
        return Err(MathError::Dimension(format!("Qubit index {q} out of range for {n}-qubit register.")));
    }
    let bit = 1usize << (n - 1 - q);
    let dim = sv.len();
    for i in 0..dim {
        if i & bit == 0 {
            let j = i | bit;
            let a0 = sv[i];
            let a1 = sv[j];
            sv[i] = u[0][0] * a0 + u[0][1] * a1;
            sv[j] = u[1][0] * a0 + u[1][1] * a1;
        }
    }
    Ok(())
}

/// Apply controlled single-qubit gate (control `ctrl`, target `tgt`).
fn apply_controlled_1q(sv: &mut [C64], n: usize, ctrl: usize, tgt: usize, u: [[C64; 2]; 2]) -> MathResult<()> {
    if ctrl >= n || tgt >= n || ctrl == tgt {
        return Err(MathError::Dimension(format!("Invalid control ({ctrl}) / target ({tgt}) for {n} qubits.")));
    }
    let cbit = 1usize << (n - 1 - ctrl);
    let tbit = 1usize << (n - 1 - tgt);
    for i in 0..sv.len() {
        if (i & cbit != 0) && (i & tbit == 0) {
            let j = i | tbit;
            let a0 = sv[i];
            let a1 = sv[j];
            sv[i] = u[0][0] * a0 + u[0][1] * a1;
            sv[j] = u[1][0] * a0 + u[1][1] * a1;
        }
    }
    Ok(())
}

/// Apply SWAP between q1 and q2.
fn apply_swap(sv: &mut [C64], n: usize, q1: usize, q2: usize) -> MathResult<()> {
    if q1 >= n || q2 >= n {
        return Err(MathError::Dimension("SWAP qubit index out of range.".into()));
    }
    if q1 == q2 {
        return Ok(());
    }
    let b1 = 1usize << (n - 1 - q1);
    let b2 = 1usize << (n - 1 - q2);
    for i in 0..sv.len() {
        if (i & b1 != 0) && (i & b2 == 0) {
            let j = (i & !b1) | b2;
            sv.swap(i, j);
        }
    }
    Ok(())
}

/// Apply Toffoli (CCX) gate.
fn apply_toffoli(sv: &mut [C64], n: usize, c1: usize, c2: usize, tgt: usize) -> MathResult<()> {
    if c1 >= n || c2 >= n || tgt >= n || c1 == c2 || c1 == tgt || c2 == tgt {
        return Err(MathError::Dimension("Invalid Toffoli qubit indices.".into()));
    }
    let b1 = 1usize << (n - 1 - c1);
    let b2 = 1usize << (n - 1 - c2);
    let bt = 1usize << (n - 1 - tgt);
    for i in 0..sv.len() {
        if (i & b1 != 0) && (i & b2 != 0) && (i & bt == 0) {
            sv.swap(i, i | bt);
        }
    }
    Ok(())
}

/// Compute partial trace of pure state |psi> tracing out `trace_out` qubits, returning reduced density matrix rho_keep.
pub fn partial_trace_state(sv: &[C64], n: usize, keep_qubits: &[usize]) -> MathResult<DMatrix<C64>> {
    let k = keep_qubits.len();
    if k == 0 || k > n {
        return Err(MathError::Dimension("keep_qubits must be non-empty subset of 0..n.".into()));
    }
    let mut seen = vec![false; n];
    for &q in keep_qubits {
        if q >= n {
            return Err(MathError::Dimension(format!(
                "Qubit index {q} out of range for {n}-qubit state (expected 0..{n})."
            )));
        }
        if seen[q] {
            return Err(MathError::Dimension(format!(
                "Duplicate qubit index {q} in keep_qubits."
            )));
        }
        seen[q] = true;
    }
    let trace_qubits: Vec<usize> = (0..n).filter(|&q| !seen[q]).collect();
    let dim_a = 1usize << k;
    let dim_b = 1usize << trace_qubits.len();
    let mut rho = DMatrix::<C64>::zeros(dim_a, dim_a);

    let a_masks: Vec<usize> = (0..dim_a)
        .map(|a_bits| {
            let mut mask = 0usize;
            for (pos, &q) in keep_qubits.iter().enumerate() {
                if (a_bits >> (k - 1 - pos)) & 1 == 1 {
                    mask |= 1usize << (n - 1 - q);
                }
            }
            mask
        })
        .collect();

    let tb = trace_qubits.len();
    let b_masks: Vec<usize> = (0..dim_b)
        .map(|b_bits| {
            let mut mask = 0usize;
            for (pos, &q) in trace_qubits.iter().enumerate() {
                if (b_bits >> (tb - 1 - pos)) & 1 == 1 {
                    mask |= 1usize << (n - 1 - q);
                }
            }
            mask
        })
        .collect();

    for i in 0..dim_a {
        let ai = a_masks[i];
        for j in i..dim_a {
            let aj = a_masks[j];
            let mut acc = c(0.0, 0.0);
            for &bm in &b_masks {
                acc += sv[ai | bm] * sv[aj | bm].conj();
            }
            rho[(i, j)] = acc;
            if i != j {
                rho[(j, i)] = acc.conj();
            }
        }
    }
    Ok(rho)
}

/// Von Neumann entropy S(rho) = -sum lambda_i log2(lambda_i) for Hermitian density matrix rho.
fn von_neumann_entropy(rho: &DMatrix<C64>) -> (f64, Vec<f64>) {
    let eig = rho.clone().symmetric_eigen();
    let mut evals: Vec<f64> = eig.eigenvalues.iter().map(|&v| v.max(0.0)).collect();
    evals.sort_by(|a, b| b.total_cmp(a));
    let mut s = 0.0;
    for &lam in &evals {
        if lam > 1e-13 {
            s -= lam * lam.log2();
        }
    }
    (if s.abs() < 1e-13 { 0.0 } else { s }, evals)
}

/// Complex matrix exponential exp(M) via scaling & squaring [6/6] Padé (used for unitary evolution e^{-iHt}).
fn cmat_exp(a: &DMatrix<C64>) -> MathResult<DMatrix<C64>> {
    let n = a.nrows();
    let norm1 = (0..n)
        .map(|j| (0..n).map(|i| a[(i, j)].norm()).sum::<f64>())
        .fold(0.0_f64, f64::max);
    let s = ((norm1 / 0.5).log2().ceil().max(0.0)) as u32;
    let scale = c(2.0_f64.powi(-(s as i32)), 0.0);
    let a_s = a * scale;
    let b = [1.0, 0.5, 5.0 / 44.0, 1.0 / 66.0, 1.0 / 792.0, 1.0 / 15840.0, 1.0 / 665280.0];
    let eye = DMatrix::<C64>::identity(n, n);
    let a2 = &a_s * &a_s;
    let a4 = &a2 * &a2;
    let a6 = &a4 * &a2;
    let u = &a_s * (&eye * c(b[1], 0.0) + &a2 * c(b[3], 0.0) + &a4 * c(b[5], 0.0));
    let v = &eye * c(b[0], 0.0) + &a2 * c(b[2], 0.0) + &a4 * c(b[4], 0.0) + &a6 * c(b[6], 0.0);
    let num = &v + &u;
    let den = &v - &u;
    let Some(mut res) = den.lu().solve(&num) else {
        return Err(MathError::Eval("Padé denominator singular in complex matrix_exp.".into()));
    };
    for _ in 0..s {
        res = &res * &res;
    }
    Ok(res)
}

/// Spin-s angular momentum matrices (Sx, Sy, Sz, S+, S-) in units of hbar = 1.
fn spin_matrices(s: f64) -> MathResult<Value> {
    let two_s = (2.0 * s).round();
    if s < 0.0 || (2.0 * s - two_s).abs() > 1e-9 || two_s > 20.0 {
        return Err(MathError::Domain("Spin s must be a non-negative half-integer <= 10 (e.g. 0.5, 1, 1.5, 2).".into()));
    }
    let dim = (two_s as usize) + 1;
    let mut sp = DMatrix::<C64>::zeros(dim, dim);
    let mut sm = DMatrix::<C64>::zeros(dim, dim);
    let mut sz = DMatrix::<C64>::zeros(dim, dim);

    for i in 0..dim {
        let m = s - (i as f64);
        sz[(i, i)] = c(m, 0.0);
        if i + 1 < dim {
            let m_lower = s - ((i + 1) as f64);
            let val = (s * (s + 1.0) - m_lower * (m_lower + 1.0)).sqrt();
            sp[(i, i + 1)] = c(val, 0.0);
            sm[(i + 1, i)] = c(val, 0.0);
        }
    }
    let sx = (&sp + &sm) * c(0.5, 0.0);
    let sy = (&sp - &sm) * c(0.0, -0.5);
    Ok(json!({
        "spin": s,
        "dimension": dim,
        "casimir_s2_eigenvalue": s * (s + 1.0),
        "Sx": cmat_to_json(&sx),
        "Sy": cmat_to_json(&sy),
        "Sz": cmat_to_json(&sz),
        "S_plus": cmat_to_json(&sp),
        "S_minus": cmat_to_json(&sm),
    }))
}

/// Clebsch-Gordan coefficient <j1 m1; j2 m2 | J M> using Racah's exact sum formula.
fn clebsch_gordan(j1: f64, m1: f64, j2: f64, m2: f64, j: f64, m: f64) -> f64 {
    let is_half_int = |x: f64| (2.0 * x - (2.0 * x).round()).abs() < 1e-9;
    let is_int = |x: f64| (x - x.round()).abs() < 1e-9;
    if !(is_half_int(j1) && is_half_int(j2) && is_half_int(j) && is_half_int(m1) && is_half_int(m2) && is_half_int(m)) {
        return 0.0;
    }
    if (m1 + m2 - m).abs() > 1e-9
        || m1.abs() > j1 + 1e-9
        || m2.abs() > j2 + 1e-9
        || m.abs() > j + 1e-9
        || j < (j1 - j2).abs() - 1e-9
        || j > j1 + j2 + 1e-9
        || !is_int(j1 + j2 + j)
        || !is_int(j1 - m1)
        || !is_int(j2 - m2)
        || !is_int(j - m)
    {
        return 0.0;
    }
    let lf = |x: f64| ln_gamma(x + 1.0);
    let pre_log = 0.5
        * ((2.0 * j + 1.0).ln()
            + lf(j + j1 - j2)
            + lf(j - j1 + j2)
            + lf(j1 + j2 - j)
            - lf(j1 + j2 + j + 1.0)
            + lf(j1 + m1)
            + lf(j1 - m1)
            + lf(j2 + m2)
            + lf(j2 - m2)
            + lf(j + m)
            + lf(j - m));

    let k_min = [0.0, j2 - j - m1, j1 - j + m2]
        .into_iter()
        .fold(0.0_f64, f64::max)
        .round() as i64;
    let k_max = [j1 + j2 - j, j1 - m1, j2 + m2]
        .into_iter()
        .fold(f64::INFINITY, f64::min)
        .round() as i64;

    let mut sum = 0.0;
    for k in k_min..=k_max {
        let kf = k as f64;
        let denom_log = lf(kf)
            + lf(j1 + j2 - j - kf)
            + lf(j1 - m1 - kf)
            + lf(j2 + m2 - kf)
            + lf(j - j2 + m1 + kf)
            + lf(j - j1 - m2 + kf);
        let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
        sum += sign * (pre_log - denom_log).exp();
    }
    if sum.abs() < 1e-13 { 0.0 } else { sum }
}

/// Master dispatcher for `quantum_math` tool.
pub fn dispatch_quantum(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "state_info" => {
            let (sv, n) = parse_named_or_vec_state(&params["state"])?;
            let (ket_txt, ket_ltx) = format_dirac_ket(&sv, n);
            let probs: Vec<Value> = sv
                .iter()
                .enumerate()
                .filter(|(_, z)| z.norm_sqr() > 1e-12)
                .map(|(i, z)| json!({
                    "basis": format!("|{:0w$b}>", i, w = n),
                    "amplitude": c_to_json(*z),
                    "probability": z.norm_sqr(),
                }))
                .collect();
            let bloch = if n == 1 {
                let (a, b) = (sv[0], sv[1]);
                let x = 2.0 * (a.conj() * b).re;
                let y = 2.0 * (a.conj() * b).im;
                let z = a.norm_sqr() - b.norm_sqr();
                Some(json!({ "x": x, "y": y, "z": z }))
            } else {
                None
            };
            let rho = if n <= 4 {
                let v = DVector::from_vec(sv.clone());
                let dm = &v * v.adjoint();
                Some(cmat_to_json(&dm))
            } else {
                None
            };
            Ok(json!({
                "num_qubits": n,
                "dirac": ket_txt,
                "latex": ket_ltx,
                "nonzero_probabilities": probs,
                "purity": 1.0,
                "von_neumann_entropy_bits": 0.0,
                "bloch_vector": bloch,
                "density_matrix": rho,
            }))
        }
        "apply_circuit" | "circuit" => {
            let (mut sv, n) = if !params["initial_state"].is_null() {
                parse_named_or_vec_state(&params["initial_state"])?
            } else {
                let nq = params["num_qubits"].as_u64().unwrap_or(2) as usize;
                if nq == 0 || nq > MAX_QUBITS {
                    return Err(MathError::Safety(format!("num_qubits must be in 1..={MAX_QUBITS}.")));
                }
                let mut v = vec![c(0.0, 0.0); 1 << nq];
                v[0] = c(1.0, 0.0);
                (v, nq)
            };
            let gates = params["gates"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'gates' array like [{\"gate\":\"H\",\"target\":0}, {\"gate\":\"CNOT\",\"control\":0,\"target\":1}].".into()))?;

            for g in gates {
                let name = g["gate"].as_str().ok_or_else(|| MathError::Parse("Gate missing 'gate' name.".into()))?;
                let lower = name.to_lowercase();
                let gparams: Vec<f64> = g["params"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_f64).collect())
                    .or_else(|| g["angle"].as_f64().map(|a| vec![a]))
                    .unwrap_or_default();
                match lower.as_str() {
                    "cnot" | "cx" => {
                        let ctrl = g["control"].as_u64().ok_or_else(|| MathError::Parse("CNOT requires 'control'.".into()))? as usize;
                        let tgt = g["target"].as_u64().ok_or_else(|| MathError::Parse("CNOT requires 'target'.".into()))? as usize;
                        apply_controlled_1q(&mut sv, n, ctrl, tgt, single_qubit_gate("x", &[])?)?;
                    }
                    "cz" => {
                        let ctrl = g["control"].as_u64().ok_or_else(|| MathError::Parse("CZ requires 'control'.".into()))? as usize;
                        let tgt = g["target"].as_u64().ok_or_else(|| MathError::Parse("CZ requires 'target'.".into()))? as usize;
                        apply_controlled_1q(&mut sv, n, ctrl, tgt, single_qubit_gate("z", &[])?)?;
                    }
                    "cy" => {
                        let ctrl = g["control"].as_u64().ok_or_else(|| MathError::Parse("CY requires 'control'.".into()))? as usize;
                        let tgt = g["target"].as_u64().ok_or_else(|| MathError::Parse("CY requires 'target'.".into()))? as usize;
                        apply_controlled_1q(&mut sv, n, ctrl, tgt, single_qubit_gate("y", &[])?)?;
                    }
                    "crz" | "cphase" => {
                        let ctrl = g["control"].as_u64().ok_or_else(|| MathError::Parse("Controlled phase requires 'control'.".into()))? as usize;
                        let tgt = g["target"].as_u64().ok_or_else(|| MathError::Parse("Controlled phase requires 'target'.".into()))? as usize;
                        let base = if lower == "crz" { "rz" } else { "phase" };
                        apply_controlled_1q(&mut sv, n, ctrl, tgt, single_qubit_gate(base, &gparams)?)?;
                    }
                    "swap" => {
                        let qs = g["targets"].as_array().ok_or_else(|| MathError::Parse("SWAP requires 'targets': [q1, q2].".into()))?;
                        apply_swap(&mut sv, n, qs[0].as_u64().unwrap_or(0) as usize, qs[1].as_u64().unwrap_or(1) as usize)?;
                    }
                    "toffoli" | "ccx" => {
                        let cs = g["controls"].as_array().ok_or_else(|| MathError::Parse("Toffoli requires 'controls': [c1, c2].".into()))?;
                        let tgt = g["target"].as_u64().ok_or_else(|| MathError::Parse("Toffoli requires 'target'.".into()))? as usize;
                        apply_toffoli(&mut sv, n, cs[0].as_u64().unwrap_or(0) as usize, cs[1].as_u64().unwrap_or(1) as usize, tgt)?;
                    }
                    _ => {
                        let tgt = g["target"].as_u64().ok_or_else(|| MathError::Parse(format!("Gate '{name}' requires 'target'.")))? as usize;
                        let u = single_qubit_gate(name, &gparams)?;
                        apply_1q(&mut sv, n, tgt, u)?;
                    }
                }
            }

            let (ket_txt, ket_ltx) = format_dirac_ket(&sv, n);
            let probs: Vec<Value> = sv
                .iter()
                .enumerate()
                .filter(|(_, z)| z.norm_sqr() > 1e-12)
                .map(|(i, z)| json!({
                    "basis": format!("|{:0w$b}>", i, w = n),
                    "amplitude": c_to_json(*z),
                    "probability": z.norm_sqr(),
                }))
                .collect();
            let bloch = if n == 1 {
                let (a, b) = (sv[0], sv[1]);
                Some(json!({
                    "x": 2.0 * (a.conj() * b).re,
                    "y": 2.0 * (a.conj() * b).im,
                    "z": a.norm_sqr() - b.norm_sqr(),
                }))
            } else {
                None
            };

            Ok(json!({
                "num_qubits": n,
                "gate_count": gates.len(),
                "final_state_dirac": ket_txt,
                "latex": ket_ltx,
                "measurement_probabilities": probs,
                "bloch_vector": bloch,
            }))
        }
        "entanglement" | "partial_trace" => {
            let (sv, n) = parse_named_or_vec_state(&params["state"])?;
            if n < 2 {
                return Err(MathError::Domain("Entanglement analysis requires at least 2 qubits.".into()));
            }
            let keep: Vec<usize> = params["keep_qubits"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_u64().map(|u| u as usize)).collect())
                .unwrap_or_else(|| vec![0]);
            let rho_a = partial_trace_state(&sv, n, &keep)?;
            let (entropy, evals) = von_neumann_entropy(&rho_a);
            let purity: f64 = evals.iter().map(|&l| l * l).sum();
            let schmidt: Vec<f64> = evals.iter().filter(|&&l| l > 1e-12).map(|&l| l.sqrt()).collect();
            // Wootters concurrence for pure 2-qubit state: C = 2 |a00*a11 - a01*a10|
            let concurrence = if n == 2 {
                Some(2.0 * (sv[0] * sv[3] - sv[1] * sv[2]).norm())
            } else {
                None
            };
            Ok(json!({
                "keep_qubits": keep,
                "is_entangled": entropy > 1e-9,
                "entanglement_entropy_ebits": entropy,
                "reduced_purity": purity,
                "schmidt_coefficients": schmidt,
                "schmidt_rank": schmidt.len(),
                "concurrence_2qubit": concurrence,
                "reduced_density_matrix": cmat_to_json(&rho_a),
            }))
        }
        "operator_algebra" => {
            let sub = params["sub_op"].as_str().unwrap_or("commutator").to_lowercase();
            let a = parse_cmat(&params["operator_a"])?;
            match sub.as_str() {
                "commutator" | "anticommutator" => {
                    let b = parse_cmat(&params["operator_b"])?;
                    if a.ncols() != b.nrows() || b.ncols() != a.nrows() {
                        return Err(MathError::Dimension("Operators must be compatible square matrices.".into()));
                    }
                    let res = if sub == "commutator" { &a * &b - &b * &a } else { &a * &b + &b * &a };
                    let zero = res.norm() < 1e-11;
                    Ok(json!({
                        "sub_op": sub,
                        "commutes_or_vanishes": zero,
                        "norm": res.norm(),
                        "matrix": cmat_to_json(&res),
                    }))
                }
                "expectation" | "uncertainty" => {
                    let (sv, _) = parse_named_or_vec_state(&params["state"])?;
                    let psi = DVector::from_vec(sv);
                    if a.nrows() != psi.len() || !a.is_square() {
                        return Err(MathError::Dimension("Operator dimension must match statevector dimension.".into()));
                    }
                    let exp_a = (psi.adjoint() * &a * &psi)[(0, 0)];
                    let exp_a2 = (psi.adjoint() * (&a * &a) * &psi)[(0, 0)];
                    let var_a = (exp_a2.re - exp_a.re * exp_a.re).max(0.0);
                    let std_a = var_a.sqrt();

                    if sub == "uncertainty" && !params["operator_b"].is_null() {
                        let b = parse_cmat(&params["operator_b"])?;
                        let exp_b = (psi.adjoint() * &b * &psi)[(0, 0)];
                        let exp_b2 = (psi.adjoint() * (&b * &b) * &psi)[(0, 0)];
                        let std_b = (exp_b2.re - exp_b.re * exp_b.re).max(0.0).sqrt();
                        let comm = &a * &b - &b * &a;
                        let exp_comm = (psi.adjoint() * comm * &psi)[(0, 0)];
                        let rhs_bound = 0.5 * exp_comm.norm();
                        return Ok(json!({
                            "delta_A": std_a,
                            "delta_B": std_b,
                            "product_deltaA_deltaB": std_a * std_b,
                            "robertson_lower_bound": rhs_bound,
                            "uncertainty_satisfied": std_a * std_b + 1e-11 >= rhs_bound,
                        }));
                    }
                    Ok(json!({
                        "expectation_value": c_to_json(exp_a),
                        "variance": var_a,
                        "std_dev": std_a,
                    }))
                }
                "time_evolution" => {
                    let (sv, n) = parse_named_or_vec_state(&params["state"])?;
                    let t = params["time"].as_f64().unwrap_or(1.0);
                    let hbar = params["hbar"].as_f64().unwrap_or(1.0);
                    let generator = &a * c(0.0, -t / hbar);
                    let u = cmat_exp(&generator)?;
                    let psi0 = DVector::from_vec(sv);
                    let psit = &u * &psi0;
                    let sv_t: Vec<C64> = psit.iter().copied().collect();
                    let (dirac, ltx) = format_dirac_ket(&sv_t, n);
                    Ok(json!({
                        "time": t,
                        "hbar": hbar,
                        "evolved_state_dirac": dirac,
                        "latex": ltx,
                        "probabilities": sv_t.iter().enumerate().map(|(i, z)| json!({"basis": format!("|{:0w$b}>", i, w = n), "prob": z.norm_sqr()})).collect::<Vec<_>>(),
                    }))
                }
                "properties" => {
                    let dag = a.adjoint();
                    let is_hermitian = (&a - &dag).norm() < 1e-10;
                    let eye = DMatrix::<C64>::identity(a.nrows(), a.ncols());
                    let is_unitary = (&dag * &a - &eye).norm() < 1e-10;
                    let is_normal = (&dag * &a - &a * &dag).norm() < 1e-10;
                    Ok(json!({
                        "is_hermitian": is_hermitian,
                        "is_unitary": is_unitary,
                        "is_normal": is_normal,
                        "trace": c_to_json(a.trace()),
                    }))
                }
                _ => Err(MathError::Unsupported(format!("Unknown operator_algebra sub_op '{sub}'."))),
            }
        }
        "fidelity" => {
            let (s1, n1) = parse_named_or_vec_state(&params["state"])?;
            let (s2, n2) = parse_named_or_vec_state(&params["state_b"])?;
            if n1 != n2 {
                return Err(MathError::Dimension("States must have identical qubit count.".into()));
            }
            let overlap: C64 = s1.iter().zip(s2.iter()).map(|(a, b)| a.conj() * b).sum();
            let fidelity = overlap.norm_sqr();
            let trace_dist = (1.0 - fidelity).max(0.0).sqrt();
            Ok(json!({
                "inner_product": c_to_json(overlap),
                "fidelity": fidelity,
                "trace_distance": trace_dist,
            }))
        }
        "spin_matrices" => {
            let s = params["spin"].as_f64().unwrap_or(0.5);
            spin_matrices(s)
        }
        "clebsch_gordan" => {
            let j1 = params["j1"].as_f64().ok_or_else(|| MathError::Parse("Provide j1.".into()))?;
            let m1 = params["m1"].as_f64().ok_or_else(|| MathError::Parse("Provide m1.".into()))?;
            let j2 = params["j2"].as_f64().ok_or_else(|| MathError::Parse("Provide j2.".into()))?;
            let m2 = params["m2"].as_f64().ok_or_else(|| MathError::Parse("Provide m2.".into()))?;
            let j = params["J"].as_f64().or_else(|| params["j"].as_f64()).ok_or_else(|| MathError::Parse("Provide J.".into()))?;
            let m = params["M"].as_f64().or_else(|| params["m"].as_f64()).ok_or_else(|| MathError::Parse("Provide M.".into()))?;
            let cg = clebsch_gordan(j1, m1, j2, m2, j, m);
            Ok(json!({
                "ket": format!("<{j1}, {m1}; {j2}, {m2} | {j}, {m}>"),
                "value": f64_to_json(cg),
                "probability_squared": f64_to_json(cg * cg),
            }))
        }
        "hydrogen_level" => {
            let n = params["n"].as_u64().unwrap_or(1);
            let z = params["Z"].as_f64().unwrap_or(1.0);
            if n == 0 {
                return Err(MathError::Domain("Principal quantum number n must be >= 1.".into()));
            }
            let nf = n as f64;
            let energy_ev = -13.605693122994 * z * z / (nf * nf);
            let bohr_r_pm = 52.9177210903 * nf * nf / z;
            Ok(json!({
                "n": n,
                "Z": z,
                "energy_eV": energy_ev,
                "energy_Hartree": -0.5 * z * z / (nf * nf),
                "degeneracy_with_spin": 2 * n * n,
                "orbital_radius_pm": bohr_r_pm,
            }))
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown quantum_math operation '{op}'. Supported: state_info, apply_circuit, entanglement, partial_trace, operator_algebra, fidelity, spin_matrices, clebsch_gordan, hydrogen_level."
        ))),
    }
}
