//! Cryptography, Elliptic Curves & Lattice Math Engine (Pure Rust).
//!
//! Operations:
//! - `elliptic_curve_fp`: Exact BigInt E(F_p) point check, add/double, scalar_mul, group order (Hasse), ECDH
//! - `lattice_lll`: LLL lattice basis reduction (Gram-Schmidt + Lovász) & Babai Nearest Plane CVP
//! - `rsa_math`: Exact RSA key parameters (n, phi, lambda, d, CRT), Wiener check & encrypt/decrypt roundtrip
//! - `shamir_secret`: Shamir (t, n) secret sharing split & Lagrange interpolation reconstruction over F_p
//! - `quadratic_residues`: Legendre symbol, exact Tonelli-Shanks modular square root & primitive root

use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{One, Signed, ToPrimitive, Zero};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{Value, json};

use crate::engines::number_theory::{factor_integer, is_prime, jacobi_symbol, mod_inv, mod_pow, parse_bigint};
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `crypto_lattice`.
pub fn dispatch_crypto(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "elliptic_curve_fp" => op_ec_fp(params),
        "lattice_lll" => op_lll(params),
        "rsa_math" => op_rsa(params),
        "shamir_secret" => op_shamir(params),
        "quadratic_residues" => op_quadratic_residues(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown crypto_lattice operation '{op}'. Supported: elliptic_curve_fp, lattice_lll, rsa_math, shamir_secret, quadratic_residues."
        ))),
    }
}

#[inline]
fn m_norm(x: &BigInt, p: &BigInt) -> BigInt {
    x.mod_floor(p)
}

// ============================================================
// 1. Elliptic Curves over F_p: y^2 = x^3 + a*x + b (mod p)
// ============================================================

#[derive(Debug, Clone, PartialEq, Eq)]
enum EcPoint {
    Infinity,
    Affine(BigInt, BigInt),
}

impl EcPoint {
    fn to_json(&self) -> Value {
        match self {
            EcPoint::Infinity => json!("O"),
            EcPoint::Affine(x, y) => json!([x.to_string(), y.to_string()]),
        }
    }
}

fn parse_ec_point(v: &Value, p: &BigInt) -> MathResult<EcPoint> {
    if let Some(s) = v.as_str()
        && (s.eq_ignore_ascii_case("O") || s.eq_ignore_ascii_case("inf") || s.eq_ignore_ascii_case("infinity"))
    {
        return Ok(EcPoint::Infinity);
    }
    let arr = v
        .as_array()
        .filter(|a| a.len() == 2)
        .ok_or_else(|| MathError::Parse("EC point must be [x, y] or \"O\".".into()))?;
    let x = m_norm(&parse_bigint(&arr[0])?, p);
    let y = m_norm(&parse_bigint(&arr[1])?, p);
    Ok(EcPoint::Affine(x, y))
}

fn ec_on_curve(pt: &EcPoint, a: &BigInt, b: &BigInt, p: &BigInt) -> bool {
    match pt {
        EcPoint::Infinity => true,
        EcPoint::Affine(x, y) => {
            let lhs = m_norm(&(y * y), p);
            let rhs = m_norm(&(x * x * x + a * x + b), p);
            lhs == rhs
        }
    }
}

fn ec_add(pt1: &EcPoint, pt2: &EcPoint, a: &BigInt, p: &BigInt) -> MathResult<EcPoint> {
    match (pt1, pt2) {
        (EcPoint::Infinity, q) => Ok(q.clone()),
        (p1, EcPoint::Infinity) => Ok(p1.clone()),
        (EcPoint::Affine(x1, y1), EcPoint::Affine(x2, y2)) => {
            if x1 == x2 && m_norm(&(y1 + y2), p).is_zero() {
                return Ok(EcPoint::Infinity);
            }
            let lam = if x1 == x2 && y1 == y2 {
                let num = m_norm(&(BigInt::from(3) * x1 * x1 + a), p);
                let den = m_norm(&(BigInt::from(2) * y1), p);
                m_norm(&(num * mod_inv(&den, p)?), p)
            } else {
                let num = m_norm(&(y2 - y1), p);
                let den = m_norm(&(x2 - x1), p);
                m_norm(&(num * mod_inv(&den, p)?), p)
            };
            let x3 = m_norm(&(&lam * &lam - x1 - x2), p);
            let y3 = m_norm(&(&lam * (x1 - &x3) - y1), p);
            Ok(EcPoint::Affine(x3, y3))
        }
    }
}

fn ec_mul(pt: &EcPoint, k_in: &BigInt, a: &BigInt, p: &BigInt) -> MathResult<EcPoint> {
    if k_in.is_zero() || matches!(pt, EcPoint::Infinity) {
        return Ok(EcPoint::Infinity);
    }
    let mut k = if k_in.is_negative() { -k_in } else { k_in.clone() };
    let mut base = match (k_in.is_negative(), pt) {
        (true, EcPoint::Affine(x, y)) => EcPoint::Affine(x.clone(), m_norm(&(-y), p)),
        _ => pt.clone(),
    };
    let mut acc = EcPoint::Infinity;
    let two = BigInt::from(2);
    while !k.is_zero() {
        if k.is_odd() {
            acc = ec_add(&acc, &base, a, p)?;
        }
        k /= &two;
        if !k.is_zero() {
            base = ec_add(&base, &base, a, p)?;
        }
    }
    Ok(acc)
}

fn op_ec_fp(params: &Value) -> MathResult<Value> {
    let p = parse_bigint(params.get("p").ok_or_else(|| MathError::Parse("Provide prime 'p'.".into()))?)?;
    if p < BigInt::from(5) || !is_prime(&p) {
        return Err(MathError::Domain("Elliptic curve requires prime p >= 5.".into()));
    }
    let a = m_norm(&parse_bigint(params.get("a").ok_or_else(|| MathError::Parse("Provide curve coeff 'a'.".into()))?)?, &p);
    let b = m_norm(&parse_bigint(params.get("b").ok_or_else(|| MathError::Parse("Provide curve coeff 'b'.".into()))?)?, &p);
    let disc = m_norm(&(BigInt::from(4) * &a * &a * &a + BigInt::from(27) * &b * &b), &p);
    if disc.is_zero() {
        return Err(MathError::Domain("Singular elliptic curve: 4a^3 + 27b^2 ≡ 0 (mod p).".into()));
    }

    let sub_op = params["sub_op"].as_str().unwrap_or("point_check").to_lowercase();
    match sub_op.as_str() {
        "point_check" => {
            let pt = parse_ec_point(params.get("P").ok_or_else(|| MathError::Parse("Provide 'P'.".into()))?, &p)?;
            Ok(json!({ "on_curve": ec_on_curve(&pt, &a, &b, &p), "P": pt.to_json() }))
        }
        "add" => {
            let p1 = parse_ec_point(params.get("P").ok_or_else(|| MathError::Parse("Provide 'P'.".into()))?, &p)?;
            let p2 = parse_ec_point(params.get("Q").ok_or_else(|| MathError::Parse("Provide 'Q'.".into()))?, &p)?;
            if !ec_on_curve(&p1, &a, &b, &p) || !ec_on_curve(&p2, &a, &b, &p) {
                return Err(MathError::Domain("Input point is not on the curve.".into()));
            }
            let sum = ec_add(&p1, &p2, &a, &p)?;
            Ok(json!({ "P": p1.to_json(), "Q": p2.to_json(), "result": sum.to_json() }))
        }
        "scalar_mul" => {
            let p1 = parse_ec_point(params.get("P").ok_or_else(|| MathError::Parse("Provide 'P'.".into()))?, &p)?;
            let k = parse_bigint(params.get("k").ok_or_else(|| MathError::Parse("Provide scalar 'k'.".into()))?)?;
            if !ec_on_curve(&p1, &a, &b, &p) {
                return Err(MathError::Domain("Input point is not on the curve.".into()));
            }
            let res = ec_mul(&p1, &k, &a, &p)?;
            Ok(json!({ "k": k.to_string(), "P": p1.to_json(), "result": res.to_json() }))
        }
        "group_order" => {
            let p_u64 = p.to_u64().ok_or_else(|| MathError::Safety("group_order counting limited to p <= 50,000.".into()))?;
            if p_u64 > 50_000 {
                return Err(MathError::Safety("group_order counting limited to p <= 50,000.".into()));
            }
            let mut order = 1u64; // point at infinity
            for x in 0..p_u64 {
                let xb = BigInt::from(x);
                let rhs = m_norm(&(&xb * &xb * &xb + &a * &xb + &b), &p);
                let leg = jacobi_symbol(&rhs, &p)?;
                order += (1 + leg) as u64;
            }
            let sqrt_p = (p_u64 as f64).sqrt();
            let lo = ((p_u64 as f64) + 1.0 - 2.0 * sqrt_p).ceil() as u64;
            let hi = ((p_u64 as f64) + 1.0 + 2.0 * sqrt_p).floor() as u64;
            Ok(json!({
                "p": p.to_string(),
                "order": order,
                "hasse_interval": [lo, hi],
                "hasse_satisfied": order >= lo && order <= hi,
            }))
        }
        "ecdh" => {
            let g = parse_ec_point(params.get("G").ok_or_else(|| MathError::Parse("Provide generator 'G'.".into()))?, &p)?;
            let da = parse_bigint(params.get("priv_a").ok_or_else(|| MathError::Parse("Provide 'priv_a'.".into()))?)?;
            let priv_b = parse_bigint(params.get("priv_b").ok_or_else(|| MathError::Parse("Provide 'priv_b'.".into()))?)?;
            if !ec_on_curve(&g, &a, &b, &p) {
                return Err(MathError::Domain("Generator G is not on the curve.".into()));
            }
            let pub_a = ec_mul(&g, &da, &a, &p)?;
            let pub_b = ec_mul(&g, &priv_b, &a, &p)?;
            let s_a = ec_mul(&pub_b, &da, &a, &p)?;
            let s_b = ec_mul(&pub_a, &priv_b, &a, &p)?;
            Ok(json!({
                "pub_a": pub_a.to_json(),
                "pub_b": pub_b.to_json(),
                "shared_secret": s_a.to_json(),
                "match": s_a == s_b,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown elliptic_curve_fp sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 2. LLL Lattice Basis Reduction & Babai Nearest Plane (CVP)
// ============================================================

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn norm(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}

fn gram_schmidt(basis: &[Vec<f64>]) -> (Vec<Vec<f64>>, Vec<Vec<f64>>, Vec<f64>) {
    let m = basis.len();
    let d = basis[0].len();
    let mut ortho = vec![vec![0.0; d]; m];
    let mut mu = vec![vec![0.0; m]; m];
    let mut b_sq = vec![0.0; m];
    for i in 0..m {
        let mut v = basis[i].clone();
        for j in 0..i {
            let coeff = if b_sq[j] > 1e-18 { dot(&basis[i], &ortho[j]) / b_sq[j] } else { 0.0 };
            mu[i][j] = coeff;
            for c in 0..d {
                v[c] -= coeff * ortho[j][c];
            }
        }
        b_sq[i] = dot(&v, &v);
        ortho[i] = v;
    }
    (ortho, mu, b_sq)
}

fn op_lll(params: &Value) -> MathResult<Value> {
    let rows = params["basis"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'basis' 2D array of row vectors.".into()))?;
    let m = rows.len();
    if m == 0 || m > 24 {
        return Err(MathError::Dimension(format!("Lattice rank ({m}) must be in 1..=24.")));
    }
    let d = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Basis rows must be arrays.".into()))?
        .len();
    if d == 0 || d > 24 {
        return Err(MathError::Dimension(format!("Vector dim ({d}) must be in 1..=24.")));
    }
    let mut basis = Vec::with_capacity(m);
    for r in rows {
        let ca = r.as_array().ok_or_else(|| MathError::Parse("Basis rows must be arrays.".into()))?;
        if ca.len() != d {
            return Err(MathError::Dimension("Ragged lattice basis.".into()));
        }
        let row: Vec<f64> = ca
            .iter()
            .map(|x| {
                x.as_f64()
                    .or_else(|| x.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
                    .ok_or_else(|| MathError::Parse("Basis entries must be numeric.".into()))
            })
            .collect::<MathResult<_>>()?;
        basis.push(row);
    }

    let delta = params["delta"].as_f64().unwrap_or(0.75);
    if !(0.25..1.0).contains(&delta) || (delta - 0.25).abs() < 1e-12 {
        return Err(MathError::Domain("Lovász delta must be in (0.25, 1.0).".into()));
    }

    let (mut ortho, mut mu, mut b_sq) = gram_schmidt(&basis);
    let mut k = 1usize;
    let mut swaps = 0usize;
    while k < m && swaps < 50_000 {
        for j in (0..k).rev() {
            if mu[k][j].abs() > 0.5 {
                let q = mu[k][j].round();
                for c in 0..d {
                    basis[k][c] -= q * basis[j][c];
                }
                (ortho, mu, b_sq) = gram_schmidt(&basis);
            }
        }
        if b_sq[k] >= (delta - mu[k][k - 1] * mu[k][k - 1]) * b_sq[k - 1] {
            k += 1;
        } else {
            basis.swap(k, k - 1);
            (ortho, mu, b_sq) = gram_schmidt(&basis);
            k = k.saturating_sub(1).max(1);
            swaps += 1;
        }
    }

    let b_norms: Vec<f64> = basis.iter().map(|v| norm(v)).collect();
    let gs_norms: Vec<f64> = b_sq.iter().map(|s| s.max(0.0).sqrt()).collect();
    let vol: f64 = gs_norms.iter().product();
    let orth_defect = if vol > 1e-15 {
        b_norms.iter().product::<f64>() / vol
    } else {
        f64::INFINITY
    };
    let hermite = if vol > 1e-15 {
        b_norms[0] / vol.powf(1.0 / (m as f64))
    } else {
        f64::INFINITY
    };

    let (short_idx, &short_norm) = b_norms
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();

    let mut out = json!({
        "reduced_basis": basis,
        "shortest_vector": basis[short_idx],
        "shortest_norm": short_norm,
        "gram_schmidt_norms": gs_norms,
        "lattice_volume": vol,
        "orthogonality_defect": f64_to_json(orth_defect),
        "hermite_factor": f64_to_json(hermite),
        "swaps": swaps,
    });

    if let Some(t_arr) = params.get("target").and_then(Value::as_array) {
        if t_arr.len() != d {
            return Err(MathError::Dimension("Target vector dimension must match basis dimension.".into()));
        }
        let target: Vec<f64> = t_arr
            .iter()
            .map(|x| x.as_f64().ok_or_else(|| MathError::Parse("Target entries must be numeric.".into())))
            .collect::<MathResult<_>>()?;
        let mut b_rem = target.clone();
        let mut closest = vec![0.0; d];
        for i in (0..m).rev() {
            if b_sq[i] > 1e-18 {
                let c_i = (dot(&b_rem, &ortho[i]) / b_sq[i]).round();
                for c in 0..d {
                    b_rem[c] -= c_i * basis[i][c];
                    closest[c] += c_i * basis[i][c];
                }
            }
        }
        let diff: Vec<f64> = target.iter().zip(closest.iter()).map(|(a, b)| a - b).collect();
        out["babai_cvp"] = json!({
            "target": target,
            "nearest_vector": closest,
            "residual_distance": norm(&diff),
        });
    }

    Ok(out)
}

// ============================================================
// 3. RSA Math & Wiener Bound
// ============================================================

fn op_rsa(params: &Value) -> MathResult<Value> {
    let p = parse_bigint(params.get("p").ok_or_else(|| MathError::Parse("Provide prime 'p'.".into()))?)?;
    let q = parse_bigint(params.get("q").ok_or_else(|| MathError::Parse("Provide prime 'q'.".into()))?)?;
    if p <= BigInt::from(2) || q <= BigInt::from(2) || !is_prime(&p) || !is_prime(&q) || p == q {
        return Err(MathError::Domain("RSA requires distinct primes p, q > 2.".into()));
    }
    let e = if let Some(ev) = params.get("e") {
        parse_bigint(ev)?
    } else {
        BigInt::from(65537)
    };
    let n = &p * &q;
    let p1: BigInt = &p - 1;
    let q1: BigInt = &q - 1;
    let phi = &p1 * &q1;
    let lambda = p1.lcm(&q1);
    let d_phi = mod_inv(&e, &phi)?;
    let d_lambda = mod_inv(&e, &lambda)?;
    let dp = &d_phi % &p1;
    let dq = &d_phi % &q1;
    let q_inv = mod_inv(&q, &p)?;

    // Wiener vulnerability: d < (1/3) * n^(1/4)
    let wiener_rhs = (BigInt::from(81) * &d_lambda * &d_lambda * &d_lambda * &d_lambda) < n;

    let mut out = json!({
        "n": n.to_string(),
        "e": e.to_string(),
        "phi": phi.to_string(),
        "carmichael_lambda": lambda.to_string(),
        "d_phi": d_phi.to_string(),
        "d_lambda": d_lambda.to_string(),
        "crt": {
            "dp": dp.to_string(),
            "dq": dq.to_string(),
            "q_inv_mod_p": q_inv.to_string(),
        },
        "wiener_vulnerable": wiener_rhs,
    });

    if let Some(mv) = params.get("message") {
        let m = parse_bigint(mv)?;
        if m.is_negative() || m >= n {
            return Err(MathError::Domain("Message must satisfy 0 <= m < n.".into()));
        }
        let ct = mod_pow(&m, &e, &n)?;
        let pt = mod_pow(&ct, &d_lambda, &n)?;
        out["roundtrip"] = json!({
            "message": m.to_string(),
            "ciphertext": ct.to_string(),
            "decrypted": pt.to_string(),
            "verified": pt == m,
        });
    }
    Ok(out)
}

// ============================================================
// 4. Shamir (t, n) Secret Sharing over F_p
// ============================================================

fn op_shamir(params: &Value) -> MathResult<Value> {
    let p = parse_bigint(params.get("p").ok_or_else(|| MathError::Parse("Provide prime 'p'.".into()))?)?;
    if !is_prime(&p) {
        return Err(MathError::Domain("Modulus 'p' must be prime.".into()));
    }
    let sub_op = params["sub_op"].as_str().unwrap_or("split").to_lowercase();
    match sub_op.as_str() {
        "split" => {
            let secret = m_norm(
                &parse_bigint(params.get("secret").ok_or_else(|| MathError::Parse("Provide 'secret'.".into()))?)?,
                &p,
            );
            let t = params["threshold"].as_u64().unwrap_or(3).max(2) as usize;
            let n = params["shares"].as_u64().unwrap_or(5).clamp(t as u64, 64) as usize;
            let mut coeffs = vec![secret.clone()];
            if let Some(carr) = params.get("coeffs").and_then(Value::as_array) {
                for cv in carr {
                    coeffs.push(m_norm(&parse_bigint(cv)?, &p));
                }
            } else {
                let seed = params["seed"].as_u64().unwrap_or(42);
                let mut rng = StdRng::seed_from_u64(seed);
                let p_u64 = p.to_u64().unwrap_or(u64::MAX);
                for _ in 1..t {
                    let r = rng.gen_range(1..p_u64.max(2));
                    coeffs.push(BigInt::from(r) % &p);
                }
            }
            while coeffs.len() < t {
                coeffs.push(BigInt::one());
            }
            let mut shares = Vec::with_capacity(n);
            for x in 1..=n {
                let xb = BigInt::from(x);
                let mut y = BigInt::zero();
                for c in coeffs.iter().rev() {
                    y = m_norm(&(y * &xb + c), &p);
                }
                shares.push(json!([x.to_string(), y.to_string()]));
            }
            Ok(json!({
                "p": p.to_string(),
                "threshold": t,
                "num_shares": n,
                "shares": shares,
            }))
        }
        "reconstruct" => {
            let arr = params["shares"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'shares' array of [x, y].".into()))?;
            if arr.len() < 2 {
                return Err(MathError::Dimension("Need at least 2 shares to reconstruct.".into()));
            }
            let mut pts = Vec::with_capacity(arr.len());
            for item in arr {
                let pair = item.as_array().filter(|a| a.len() == 2).ok_or_else(|| MathError::Parse("Each share must be [x, y].".into()))?;
                pts.push((m_norm(&parse_bigint(&pair[0])?, &p), m_norm(&parse_bigint(&pair[1])?, &p)));
            }
            // Lagrange interpolation at x = 0 over F_p
            let mut secret = BigInt::zero();
            for i in 0..pts.len() {
                let (ref xi, ref yi) = pts[i];
                let mut num = BigInt::one();
                let mut den = BigInt::one();
                for (j, (xj, _)) in pts.iter().enumerate() {
                    if i == j {
                        continue;
                    }
                    if xi == xj {
                        return Err(MathError::Domain("Share x-coordinates must be distinct mod p.".into()));
                    }
                    num = m_norm(&(num * (-xj)), &p);
                    den = m_norm(&(den * (xi - xj)), &p);
                }
                let lag = m_norm(&(num * mod_inv(&den, &p)?), &p);
                secret = m_norm(&(secret + yi * lag), &p);
            }
            Ok(json!({ "p": p.to_string(), "reconstructed_secret": secret.to_string() }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown shamir_secret sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 5. Quadratic Residues (Legendre, Tonelli-Shanks, Primitive Root)
// ============================================================

fn tonelli_shanks(n: &BigInt, p: &BigInt) -> MathResult<Option<BigInt>> {
    let n = m_norm(n, p);
    if n.is_zero() {
        return Ok(Some(BigInt::zero()));
    }
    if jacobi_symbol(&n, p)? != 1 {
        return Ok(None);
    }
    let two = BigInt::from(2);
    if p % BigInt::from(4) == BigInt::from(3) {
        let exp = (p + 1) / BigInt::from(4);
        return Ok(Some(mod_pow(&n, &exp, p)?));
    }
    let mut q: BigInt = p - 1;
    let mut s = 0u64;
    while q.is_even() {
        q /= &two;
        s += 1;
    }
    let mut z = BigInt::from(2);
    while jacobi_symbol(&z, p)? != -1 {
        z += 1;
    }
    let mut m = s;
    let mut c = mod_pow(&z, &q, p)?;
    let mut t = mod_pow(&n, &q, p)?;
    let mut r = mod_pow(&n, &((&q + 1) / &two), p)?;

    loop {
        if t.is_one() {
            return Ok(Some(r));
        }
        let mut i = 1u64;
        let mut t2 = m_norm(&(&t * &t), p);
        while i < m && !t2.is_one() {
            t2 = m_norm(&(&t2 * &t2), p);
            i += 1;
        }
        let b_exp = BigInt::from(1u64 << (m - i - 1));
        let b = mod_pow(&c, &b_exp, p)?;
        m = i;
        c = m_norm(&(&b * &b), p);
        t = m_norm(&(&t * &c), p);
        r = m_norm(&(&r * &b), p);
    }
}

fn op_quadratic_residues(params: &Value) -> MathResult<Value> {
    let a = parse_bigint(params.get("a").ok_or_else(|| MathError::Parse("Provide 'a'.".into()))?)?;
    let p = parse_bigint(params.get("p").ok_or_else(|| MathError::Parse("Provide odd prime 'p'.".into()))?)?;
    if p <= BigInt::from(2) || !is_prime(&p) {
        return Err(MathError::Domain("Requires odd prime p > 2.".into()));
    }
    let leg = jacobi_symbol(&a, &p)?;
    let root = tonelli_shanks(&a, &p)?;
    let roots = root.map(|r| {
        let r2 = m_norm(&(&p - &r), &p);
        if r == r2 {
            json!([r.to_string()])
        } else {
            json!([r.to_string(), r2.to_string()])
        }
    });

    let mut prim_root = Value::Null;
    if params["find_primitive_root"].as_bool().unwrap_or(false)
        && let Some(p_u64) = p.to_u64()
        && p_u64 <= 1_000_000_000_000
    {
        let pm1 = &p - 1;
        let facs = factor_integer(&pm1)?;
        let mut g = BigInt::from(2);
        while g < p {
            let mut ok = true;
            for q in facs.keys() {
                if mod_pow(&g, &(&pm1 / q), &p)?.is_one() {
                    ok = false;
                    break;
                }
            }
            if ok {
                prim_root = json!(g.to_string());
                break;
            }
            g += 1;
        }
    }

    Ok(json!({
        "a": a.to_string(),
        "p": p.to_string(),
        "legendre_symbol": leg,
        "is_quadratic_residue": leg == 1 || m_norm(&a, &p).is_zero(),
        "sqrt_mod_p": roots.unwrap_or(Value::Null),
        "smallest_primitive_root": prim_root,
    }))
}
