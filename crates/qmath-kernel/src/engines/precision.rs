//! Arbitrary-Precision Arithmetic (up to 2,000+ decimal digits using Pure-Rust `dashu`),
//! Special Functions, Continued Fractions, Closed-Form Constant Identifier, and Complex Analysis.

use std::collections::HashMap;
use std::str::FromStr;

use dashu_float::DBig;
use dashu_float::ops::Abs;
use dashu_float::round::mode::HalfEven;
use dashu_int::{IBig, UBig};
use num_complex::Complex64;
use parking_lot::RwLock;
use serde_json::{Value, json};
use statrs::function::beta::beta as statrs_beta;
use statrs::function::erf::{erf as statrs_erf, erfc as statrs_erfc};
use statrs::function::gamma::{gamma as statrs_gamma, ln_gamma as statrs_ln_gamma};

use crate::cas::expr::{Expr, MathConst, bessel_j_f64, format_f64_clean, lambert_w0, riemann_zeta_f64};
use crate::cas::format::to_pretty;
use crate::safety::{MathError, MathResult, validate_precision};

type Dec = DBig;

static PI_CACHE: RwLock<Option<(usize, Dec)>> = RwLock::new(None);
static E_CACHE: RwLock<Option<(usize, Dec)>> = RwLock::new(None);

fn dec_from_i64(n: i64, prec: usize) -> Dec {
    Dec::from(n).with_precision(prec).value()
}

fn dec_from_str_prec(s: &str, prec: usize) -> MathResult<Dec> {
    let raw = Dec::from_str(s).map_err(|e| MathError::Parse(format!("Invalid decimal '{s}': {e}")))?;
    Ok(raw.with_precision(prec).value())
}

fn format_dec_digits(val: &Dec, digits: usize) -> String {
    let rounded = val.clone().with_precision(digits).value();
    rounded.to_string()
}

/// Compute Pi to `digits` decimal places via the Chudnovsky series (14.18 digits per term!),
/// reusing a thread-safe cached value when a sufficient precision was already computed.
pub fn compute_pi(digits: usize) -> MathResult<Dec> {
    let digits = validate_precision(digits)?;
    let target_prec = digits + 8;
    {
        let guard = PI_CACHE.read();
        if let Some((cached_prec, ref val)) = *guard
            && cached_prec >= target_prec
        {
            return Ok(val.clone().with_precision(digits).value());
        }
    }

    let work_prec = target_prec + 24;
    let terms = (target_prec / 14) + 3;

    // Chudnovsky formula:
    // 1 / pi = 12 * sum_{k=0}^inf (-1)^k (6k)! (13591409 + 545140134*k) / ((3k)! (k!)^3 640320^(3k + 3/2))
    let c_const = dec_from_i64(640320, work_prec);
    let c3 = (&c_const * &c_const) * &c_const; // 640320^3 = 262537412640768000
    let c3_over_24 = &c3 / dec_from_i64(24, work_prec);

    let mut sum = dec_from_i64(13591409, work_prec);
    let mut m_term = dec_from_i64(1, work_prec);

    for k in 1..=terms {
        let kf = k as i64;
        // Ratio M_k / M_{k-1} = -(6k-5)(2k-1)(6k-1) / (k^3 * (640320^3 / 24))
        let num = -dec_from_i64(6 * kf - 5, work_prec)
            * dec_from_i64(2 * kf - 1, work_prec)
            * dec_from_i64(6 * kf - 1, work_prec);
        let k_dec = dec_from_i64(kf, work_prec);
        let den = (&k_dec * &k_dec * &k_dec) * &c3_over_24;
        m_term = (&m_term * &num / &den).with_precision(work_prec).value();

        let l_term = dec_from_i64(13591409, work_prec)
            + dec_from_i64(545140134, work_prec) * dec_from_i64(kf, work_prec);
        sum = (&sum + &m_term * &l_term).with_precision(work_prec).value();
    }

    // pi = 426880 * sqrt(10005) / sum
    let sqrt_10005 = dec_sqrt(&dec_from_i64(10005, work_prec), work_prec)?;
    let pi_cached = (dec_from_i64(426880, work_prec) * sqrt_10005 / sum)
        .with_precision(target_prec)
        .value();
    let result = pi_cached.clone().with_precision(digits).value();

    let mut guard = PI_CACHE.write();
    if guard.as_ref().is_none_or(|(p, _)| *p < target_prec) {
        *guard = Some((target_prec, pi_cached));
    }
    Ok(result)
}

/// Arbitrary-precision sqrt(x) via Newton-Raphson.
pub fn dec_sqrt(x: &Dec, prec: usize) -> MathResult<Dec> {
    if *x < Dec::ZERO {
        return Err(MathError::Domain("Real arbitrary-precision sqrt of negative number.".into()));
    }
    if *x == Dec::ZERO {
        return Ok(Dec::ZERO);
    }
    let work = prec + 16;
    let xw = x.clone().with_precision(work).value();
    let xf: f64 = xw.to_f64().value();
    let mut g = if xf.is_finite() && xf > 0.0 {
        dec_from_str_prec(&format!("{:.16e}", xf.sqrt()), work)?
    } else {
        dec_from_i64(1, work)
    };
    let half = dec_from_str_prec("0.5", work)?;
    let iters = ((work as f64).log2().ceil() as usize + 8).min(64);
    for _ in 0..iters {
        let next = (&half * (&g + (&xw / &g))).with_precision(work).value();
        if next == g {
            break;
        }
        g = next;
    }
    Ok(g.with_precision(prec).value())
}

/// Arbitrary-precision exp(x) via argument halving + Taylor series.
pub fn dec_exp(x: &Dec, prec: usize) -> MathResult<Dec> {
    let work = prec + 24;
    let mut xv = x.clone().with_precision(work).value();
    let mut halvings = 0u32;
    let half = dec_from_str_prec("0.5", work)?;
    let bound = dec_from_str_prec("0.25", work)?;
    while xv.clone().abs() > bound && halvings < 64 {
        xv = (&xv * &half).with_precision(work).value();
        halvings += 1;
    }
    let mut sum = dec_from_i64(1, work);
    let mut term = dec_from_i64(1, work);
    let max_k = work * 4 + 30;
    for k in 1..=max_k {
        term = (&term * &xv / dec_from_i64(k as i64, work))
            .with_precision(work)
            .value();
        let next = (&sum + &term).with_precision(work).value();
        if next == sum {
            break;
        }
        sum = next;
    }
    for _ in 0..halvings {
        sum = (&sum * &sum).with_precision(work).value();
    }
    Ok(sum.with_precision(prec).value())
}

/// Arbitrary-precision natural logarithm ln(x) via Newton iteration on exp(y) = x.
pub fn dec_ln(x: &Dec, prec: usize) -> MathResult<Dec> {
    if *x <= Dec::ZERO {
        return Err(MathError::Domain("Real ln(x) requires x > 0.".into()));
    }
    let work = prec + 24;
    let xw = x.clone().with_precision(work).value();
    // Range reduction: bring x into [0.5, 2.0] via repeated sqrt
    let mut v = xw;
    let mut sqrts = 0u32;
    let hi = dec_from_str_prec("1.5", work)?;
    let lo = dec_from_str_prec("0.65", work)?;
    while (v > hi || v < lo) && sqrts < 40 {
        v = dec_sqrt(&v, work)?;
        sqrts += 1;
    }
    // Use atanh series: ln(v) = 2 * (u + u^3/3 + u^5/5 + ...) where u = (v-1)/(v+1)
    let one = dec_from_i64(1, work);
    let u = ((&v - &one) / (&v + &one)).with_precision(work).value();
    let u2 = (&u * &u).with_precision(work).value();
    let mut pow_u = u.clone();
    let mut sum = u;
    for k in 1..=(work * 5 + 30) {
        pow_u = (&pow_u * &u2).with_precision(work).value();
        let term = (&pow_u / dec_from_i64((2 * k + 1) as i64, work))
            .with_precision(work)
            .value();
        let next = (&sum + &term).with_precision(work).value();
        if next == sum {
            break;
        }
        sum = next;
    }
    let factor = UBig::from(2u32).pow((sqrts + 1) as usize);
    let factor_dec = Dec::from(IBig::from(factor)).with_precision(work).value();
    Ok((sum * factor_dec).with_precision(prec).value())
}

/// Arbitrary-precision sin(x) and cos(x) via range reduction mod 2*pi + Taylor series.
pub fn dec_sin_cos(x: &Dec, prec: usize) -> MathResult<(Dec, Dec)> {
    let work = prec + 24;
    let pi = compute_pi(work)?;
    let two_pi = (&pi * dec_from_i64(2, work)).with_precision(work).value();
    // Reduce x mod 2*pi
    let q = (x / &two_pi).round();
    let mut r = (x - &q * &two_pi).with_precision(work).value();
    // Repeatedly divide by 3 until |r| < 0.1, then triple-angle reconstruct
    let third = dec_from_i64(1, work) / dec_from_i64(3, work);
    let bound = dec_from_str_prec("0.1", work)?;
    let mut divs = 0u32;
    while r.clone().abs() > bound && divs < 20 {
        r = (&r * &third).with_precision(work).value();
        divs += 1;
    }
    let r2 = (&r * &r).with_precision(work).value();
    let mut s = r.clone();
    let mut term = r;
    for k in 1..=(work * 3 + 20) {
        let denom = dec_from_i64(((2 * k) * (2 * k + 1)) as i64, work);
        term = (-&term * &r2 / denom).with_precision(work).value();
        let next = (&s + &term).with_precision(work).value();
        if next == s {
            break;
        }
        s = next;
    }
    let mut c = dec_sqrt(&(dec_from_i64(1, work) - &s * &s), work)?;
    let three = dec_from_i64(3, work);
    let four = dec_from_i64(4, work);
    for _ in 0..divs {
        // sin(3t) = 3*sin(t) - 4*sin(t)^3, cos(3t) = 4*cos(t)^3 - 3*cos(t)
        let s3 = (&three * &s - &four * &s * &s * &s).with_precision(work).value();
        let c3 = (&four * &c * &c * &c - &three * &c).with_precision(work).value();
        s = s3;
        c = c3;
    }
    Ok((s.with_precision(prec).value(), c.with_precision(prec).value()))
}

/// Arbitrary-precision Euler's number e = exp(1), reusing a thread-safe cached value.
pub fn compute_e(digits: usize) -> MathResult<Dec> {
    let digits = validate_precision(digits)?;
    let target_prec = digits + 8;
    {
        let guard = E_CACHE.read();
        if let Some((cached_prec, ref val)) = *guard
            && cached_prec >= target_prec
        {
            return Ok(val.clone().with_precision(digits).value());
        }
    }
    let e_cached = dec_exp(&dec_from_i64(1, target_prec + 16), target_prec)?;
    let result = e_cached.clone().with_precision(digits).value();

    let mut guard = E_CACHE.write();
    if guard.as_ref().is_none_or(|(p, _)| *p < target_prec) {
        *guard = Some((target_prec, e_cached));
    }
    Ok(result)
}

/// Arbitrary-precision Golden Ratio phi = (1 + sqrt(5)) / 2.
pub fn compute_phi(digits: usize) -> MathResult<Dec> {
    let digits = validate_precision(digits)?;
    let work = digits + 12;
    let s5 = dec_sqrt(&dec_from_i64(5, work), work)?;
    Ok(((dec_from_i64(1, work) + s5) / dec_from_i64(2, work))
        .with_precision(digits)
        .value())
}

/// Evaluate a symbolic expression to arbitrary decimal precision `digits`!
pub fn eval_expr_arbitrary_precision(expr: &Expr, digits: usize) -> MathResult<Dec> {
    let digits = validate_precision(digits)?;
    let work = digits + 20;
    let val = eval_dec_rec(expr, work)?;
    Ok(val.with_precision(digits).value())
}

fn eval_dec_rec(expr: &Expr, prec: usize) -> MathResult<Dec> {
    match expr {
        Expr::Rat(r) => {
            let num = Dec::from_str(&r.numer().to_string())
                .map_err(|e| MathError::Eval(e.to_string()))?
                .with_precision(prec)
                .value();
            let den = Dec::from_str(&r.denom().to_string())
                .map_err(|e| MathError::Eval(e.to_string()))?
                .with_precision(prec)
                .value();
            Ok((num / den).with_precision(prec).value())
        }
        Expr::Float(f) => dec_from_str_prec(&format!("{:.17e}", f.val()), prec),
        Expr::Const(c) => match c {
            MathConst::Pi => compute_pi(prec),
            MathConst::E => compute_e(prec),
            MathConst::GoldenRatio => compute_phi(prec),
            MathConst::EulerGamma => dec_from_str_prec(
                "0.5772156649015328606065120900824024310421593359399235988057672348848677267776646709369470632917467495",
                prec,
            ),
            MathConst::Catalan => dec_from_str_prec(
                "0.9159655941772190150546035149323841107741493742816721342664981196217630197762547694793565129261151062",
                prec,
            ),
            _ => Err(MathError::Domain(format!(
                "Constant {c:?} cannot be evaluated as a real arbitrary-precision decimal."
            ))),
        },
        Expr::Sym(s) => Err(MathError::Eval(format!(
            "Unbound symbol '{s}' cannot be numerically evaluated."
        ))),
        Expr::Add(ts) => {
            let mut acc = dec_from_i64(0, prec);
            for t in ts {
                acc = (&acc + eval_dec_rec(t, prec)?).with_precision(prec).value();
            }
            Ok(acc)
        }
        Expr::Mul(fs) => {
            let mut acc = dec_from_i64(1, prec);
            for f in fs {
                acc = (&acc * eval_dec_rec(f, prec)?).with_precision(prec).value();
            }
            Ok(acc)
        }
        Expr::Pow(b, e) => {
            if matches!(b.as_ref(), Expr::Const(MathConst::E)) {
                return dec_exp(&eval_dec_rec(e, prec)?, prec);
            }
            let bv = eval_dec_rec(b, prec)?;
            if let Some(n) = e.as_i64() {
                return dec_powi(&bv, n, prec);
            }
            if let Some(r) = e.as_rational()
                && *r == num_rational::BigRational::new(1.into(), 2.into())
            {
                return dec_sqrt(&bv, prec);
            }
            let ev = eval_dec_rec(e, prec)?;
            let lnb = dec_ln(&bv, prec)?;
            dec_exp(&(&ev * &lnb).with_precision(prec).value(), prec)
        }
        Expr::Call(name, args) => {
            let a0 = || -> MathResult<Dec> {
                args.first()
                    .ok_or_else(|| MathError::Eval(format!("Missing arg for '{name}'")))
                    .and_then(|e| eval_dec_rec(e, prec))
            };
            match name.as_str() {
                "sqrt" => dec_sqrt(&a0()?, prec),
                "exp" => dec_exp(&a0()?, prec),
                "ln" => dec_ln(&a0()?, prec),
                "log" => {
                    if args.len() == 2 {
                        let x = eval_dec_rec(&args[0], prec)?;
                        let b = eval_dec_rec(&args[1], prec)?;
                        Ok((dec_ln(&x, prec)? / dec_ln(&b, prec)?).with_precision(prec).value())
                    } else {
                        dec_ln(&a0()?, prec)
                    }
                }
                "log10" => Ok((dec_ln(&a0()?, prec)? / dec_ln(&dec_from_i64(10, prec), prec)?)
                    .with_precision(prec)
                    .value()),
                "log2" => Ok((dec_ln(&a0()?, prec)? / dec_ln(&dec_from_i64(2, prec), prec)?)
                    .with_precision(prec)
                    .value()),
                "sin" => Ok(dec_sin_cos(&a0()?, prec)?.0),
                "cos" => Ok(dec_sin_cos(&a0()?, prec)?.1),
                "tan" => {
                    let (s, c) = dec_sin_cos(&a0()?, prec)?;
                    Ok((s / c).with_precision(prec).value())
                }
                "sinh" => {
                    let x = a0()?;
                    let ex = dec_exp(&x, prec)?;
                    let emx = (dec_from_i64(1, prec) / &ex).with_precision(prec).value();
                    Ok(((ex - emx) / dec_from_i64(2, prec)).with_precision(prec).value())
                }
                "cosh" => {
                    let x = a0()?;
                    let ex = dec_exp(&x, prec)?;
                    let emx = (dec_from_i64(1, prec) / &ex).with_precision(prec).value();
                    Ok(((ex + emx) / dec_from_i64(2, prec)).with_precision(prec).value())
                }
                "tanh" => {
                    let x = a0()?;
                    let e2x = dec_exp(&(&x * dec_from_i64(2, prec)), prec)?;
                    let one = dec_from_i64(1, prec);
                    Ok(((&e2x - &one) / (&e2x + &one)).with_precision(prec).value())
                }
                "abs" => Ok(a0()?.abs()),
                _ => {
                    // Fallback to f64 precision for advanced special functions
                    let v = expr.eval_f64(&HashMap::new())?;
                    dec_from_str_prec(&format!("{v:.16e}"), prec)
                }
            }
        }
        _ => Err(MathError::Eval(format!(
            "Cannot evaluate '{}' to arbitrary precision decimal.",
            to_pretty(expr)
        ))),
    }
}

fn dec_powi(base: &Dec, exp: i64, prec: usize) -> MathResult<Dec> {
    if exp == 0 {
        return Ok(dec_from_i64(1, prec));
    }
    let work = prec + 12;
    let mut b = base.clone().with_precision(work).value();
    let mut e = exp.unsigned_abs();
    let mut acc = dec_from_i64(1, work);
    while e > 0 {
        if e & 1 == 1 {
            acc = (&acc * &b).with_precision(work).value();
        }
        b = (&b * &b).with_precision(work).value();
        e >>= 1;
    }
    if exp < 0 {
        acc = (dec_from_i64(1, work) / &acc).with_precision(work).value();
    }
    Ok(acc.with_precision(prec).value())
}

/// Named mathematical constant lookup to arbitrary precision.
pub fn math_constant(name: &str, digits: usize) -> MathResult<Value> {
    let digits = validate_precision(digits)?;
    let lower = name.to_lowercase();
    let (symbol, desc, val_str) = match lower.as_str() {
        "pi" => ("pi", "Archimedes' constant (ratio of circumference to diameter)", format_dec_digits(&compute_pi(digits)?, digits)),
        "e" => ("e", "Euler's number (base of natural logarithm)", format_dec_digits(&compute_e(digits)?, digits)),
        "phi" | "goldenratio" | "golden_ratio" => ("GoldenRatio", "(1 + sqrt(5)) / 2", format_dec_digits(&compute_phi(digits)?, digits)),
        "sqrt2" | "pythagoras" => ("sqrt(2)", "Square root of 2", format_dec_digits(&dec_sqrt(&dec_from_i64(2, digits + 12), digits)?, digits)),
        "ln2" => ("ln(2)", "Natural logarithm of 2", format_dec_digits(&dec_ln(&dec_from_i64(2, digits + 12), digits)?, digits)),
        "ln10" => ("ln(10)", "Natural logarithm of 10", format_dec_digits(&dec_ln(&dec_from_i64(10, digits + 12), digits)?, digits)),
        "gamma" | "eulergamma" | "euler_gamma" => (
            "EulerGamma",
            "Euler-Mascheroni constant lim(H_n - ln(n))",
            "0.5772156649015328606065120900824024310421593359399235988057672348848677267776646709369470632917467495"
                .chars()
                .take(digits + 2)
                .collect(),
        ),
        "catalan" => (
            "Catalan",
            "Catalan's constant sum (-1)^k / (2k+1)^2",
            "0.9159655941772190150546035149323841107741493742816721342664981196217630197762547694793565129261151062"
                .chars()
                .take(digits + 2)
                .collect(),
        ),
        "apery" | "zeta3" => (
            "Zeta[3]",
            "Apéry's constant zeta(3) = sum 1/n^3",
            "1.2020569031595942853997381615114499907649862923404988817922715553418382057863130901864558736093352581"
                .chars()
                .take(digits + 2)
                .collect(),
        ),
        "khinchin" => (
            "Khinchin",
            "Khinchin's constant (geometric mean of continued fraction terms)",
            "2.6854520010653064453097148354817956938203822939944629530511523455572188595371520028011411749318476980"
                .chars()
                .take(digits + 2)
                .collect(),
        ),
        "glaisher" => (
            "Glaisher",
            "Glaisher-Kinkelin constant A",
            "1.2824271291006226368753425688697917277676889273250011920637400217404063088588264611297364919582023744"
                .chars()
                .take(digits + 2)
                .collect(),
        ),
        _ => {
            return Err(MathError::Unsupported(format!(
                "Unknown constant '{name}'. Supported: pi, e, phi/golden_ratio, sqrt2, ln2, ln10, euler_gamma, catalan, apery/zeta3, khinchin, glaisher."
            )));
        }
    };
    Ok(json!({
        "name": symbol,
        "description": desc,
        "digits": digits,
        "value": val_str
    }))
}

/// Continued fraction expansion [a_0; a_1, a_2, ...] and rational convergents of x.
pub fn continued_fraction(x: f64, max_terms: usize) -> MathResult<Value> {
    if !x.is_finite() {
        return Err(MathError::Domain("Continued fraction requires finite real number.".into()));
    }
    let limit = max_terms.clamp(1, 60);
    let mut terms: Vec<i64> = Vec::new();
    let mut cur = x;
    for _ in 0..limit {
        let a = cur.floor() as i64;
        terms.push(a);
        let frac = cur - (a as f64);
        if frac.abs() < 1e-11 {
            break;
        }
        cur = 1.0 / frac;
        if cur.abs() > 1e12 {
            break;
        }
    }
    // Compute rational convergents p_k / q_k
    let mut convergents = Vec::new();
    let (mut p_prev2, mut p_prev1) = (0i128, 1i128);
    let (mut q_prev2, mut q_prev1) = (1i128, 0i128);
    for &a in &terms {
        let ai = a as i128;
        let p = ai.saturating_mul(p_prev1).saturating_add(p_prev2);
        let q = ai.saturating_mul(q_prev1).saturating_add(q_prev2);
        if q > 0 {
            let approx = (p as f64) / (q as f64);
            convergents.push(json!({
                "fraction": format!("{p}/{q}"),
                "decimal": approx,
                "error": (approx - x).abs(),
            }));
        }
        p_prev2 = p_prev1;
        p_prev1 = p;
        q_prev2 = q_prev1;
        q_prev1 = q;
    }
    Ok(json!({
        "input": x,
        "terms": terms,
        "convergents": convergents,
    }))
}

/// Closed-form constant identification (Wolfram `RootApproximant` / `mpmath.identify` inspired!).
pub fn identify_constant(x: f64, tol: f64) -> Value {
    let mut matches: Vec<(f64, String, String)> = Vec::new();
    let eps = tol.clamp(1e-13, 1e-3);

    // 1. Exact rational approximation via continued fractions
    if let Ok(cf) = continued_fraction(x, 15)
        && let Some(convs) = cf["convergents"].as_array()
    {
        for c in convs {
            if let (Some(frac), Some(err)) = (c["fraction"].as_str(), c["error"].as_f64())
                && err < eps
            {
                matches.push((err, frac.to_string(), "rational".into()));
                break;
            }
        }
    }

    // 2. Simple rational multiples & powers of famous constants
    let basis: [(&str, f64); 12] = [
        ("pi", std::f64::consts::PI),
        ("pi^2", std::f64::consts::PI.powi(2)),
        ("sqrt(pi)", std::f64::consts::PI.sqrt()),
        ("e", std::f64::consts::E),
        ("sqrt(2)", std::f64::consts::SQRT_2),
        ("sqrt(3)", 3.0_f64.sqrt()),
        ("sqrt(5)", 5.0_f64.sqrt()),
        ("sqrt(7)", 7.0_f64.sqrt()),
        ("ln(2)", std::f64::consts::LN_2),
        ("ln(3)", 3.0_f64.ln()),
        ("GoldenRatio", std::f64::consts::GOLDEN_RATIO),
        ("EulerGamma", std::f64::consts::EULER_GAMMA),
    ];

    for (name, cval) in basis {
        // Test x / cval = p / q for small integers
        let ratio = x / cval;
        if let Some((p, q, err)) = best_small_rational(ratio, 36, eps / cval.abs().max(1.0)) {
            let expr_s = if p == 1 && q == 1 {
                name.to_string()
            } else if p == -1 && q == 1 {
                format!("-{name}")
            } else if q == 1 {
                format!("{p}*{name}")
            } else if p == 1 {
                format!("{name}/{q}")
            } else {
                format!("({p}/{q})*{name}")
            };
            matches.push((err * cval.abs(), expr_s, "constant_multiple".into()));
        }
        // Test (p + q*cval)/r for small integers
        for r in 1..=6 {
            for q in -4..=4 {
                if q == 0 {
                    continue;
                }
                let p_est = (x * (r as f64)) - (q as f64) * cval;
                let p = p_est.round() as i64;
                if p.abs() <= 12 && p != 0 {
                    let val = ((p as f64) + (q as f64) * cval) / (r as f64);
                    let err = (val - x).abs();
                    if err < eps {
                        let q_s = if q == 1 {
                            format!("+ {name}")
                        } else if q == -1 {
                            format!("- {name}")
                        } else if q > 0 {
                            format!("+ {q}*{name}")
                        } else {
                            format!("- {}*{name}", -q)
                        };
                        let form = if r == 1 {
                            format!("{p} {q_s}")
                        } else {
                            format!("({p} {q_s})/{r}")
                        };
                        matches.push((err, form, "affine_constant".into()));
                    }
                }
            }
        }
    }

    // 3. Quadratic irrational root of a*x^2 + b*x + c = 0
    for a in 1..=8i64 {
        for b in -12..=12i64 {
            let c_est = -((a as f64) * x * x + (b as f64) * x);
            let c = c_est.round() as i64;
            if c.abs() <= 20 && (a != 0 || b != 0) {
                let disc = b * b - 4 * a * c;
                if disc > 0 {
                    let r1 = (-(b as f64) + (disc as f64).sqrt()) / (2.0 * (a as f64));
                    let r2 = (-(b as f64) - (disc as f64).sqrt()) / (2.0 * (a as f64));
                    if (r1 - x).abs() < eps {
                        matches.push(((r1 - x).abs(), format!("({} + sqrt({disc}))/{}", -b, 2 * a), "quadratic_algebraic".into()));
                    } else if (r2 - x).abs() < eps {
                        matches.push(((r2 - x).abs(), format!("({} - sqrt({disc}))/{}", -b, 2 * a), "quadratic_algebraic".into()));
                    }
                }
            }
        }
    }

    matches.sort_by(|a, b| a.0.total_cmp(&b.0));
    matches.dedup_by(|a, b| a.1 == b.1);
    matches.truncate(8);

    json!({
        "input": x,
        "tolerance": eps,
        "best_match": matches.first().map(|m| m.1.clone()),
        "candidates": matches.into_iter().map(|(err, form, kind)| json!({
            "form": form,
            "kind": kind,
            "error": err,
        })).collect::<Vec<_>>()
    })
}

fn best_small_rational(val: f64, max_q: i64, tol: f64) -> Option<(i64, i64, f64)> {
    if !val.is_finite() {
        return None;
    }
    let mut best: Option<(i64, i64, f64)> = None;
    for q in 1..=max_q {
        let p = (val * (q as f64)).round() as i64;
        if p == 0 {
            continue;
        }
        let err = (val - (p as f64) / (q as f64)).abs();
        if err < tol && best.is_none_or(|b| err < b.2 - 1e-15) {
            best = Some((p, q, err));
        }
    }
    best
}

/// Evaluate special mathematical functions (Gamma, Beta, Zeta, PolyLog, Bessel, Orthogonal Polys, Elliptic, Airy, LambertW, Hypergeometric 2F1).
pub fn eval_special_func(name: &str, args: &[f64]) -> MathResult<Value> {
    let get = |i: usize| -> MathResult<f64> {
        args.get(i)
            .copied()
            .ok_or_else(|| MathError::Parse(format!("Special function '{name}' requires argument #{}.", i + 1)))
    };

    let lower = name.to_lowercase();
    let val: f64 = match lower.as_str() {
        "gamma" => statrs_gamma(get(0)?),
        "lgamma" | "lngamma" => statrs_ln_gamma(get(0)?),
        "beta" => statrs_beta(get(0)?, get(1)?),
        "erf" => statrs_erf(get(0)?),
        "erfc" => statrs_erfc(get(0)?),
        "zeta" => riemann_zeta_f64(get(0)?),
        "lambertw" | "productlog" => lambert_w0(get(0)?)?,
        "besselj" => bessel_j_f64(get(0)?, get(1)?),
        "besseli" => bessel_i_f64(get(0)?, get(1)?),
        "legendrep" => legendre_p(get(0)?.round() as usize, get(1)?),
        "hermiteh" => hermite_h(get(0)?.round() as usize, get(1)?),
        "laguerrel" => laguerre_l(get(0)?.round() as usize, get(1)?),
        "chebyshevt" => chebyshev_t(get(0)?.round() as usize, get(1)?),
        "chebyshevu" => chebyshev_u(get(0)?.round() as usize, get(1)?),
        "elliptick" => elliptic_k(get(0)?)?,
        "elliptice" => elliptic_e(get(0)?)?,
        "polylog" => polylog_f64(get(0)?, get(1)?)?,
        "airyai" => airy_ai(get(0)?),
        "hypergeometric2f1" | "hyp2f1" => hyp2f1(get(0)?, get(1)?, get(2)?, get(3)?)?,
        "zeta_zero" => {
            let n = get(0)?.round() as usize;
            let zeros = [
                14.134725141734693, 21.022039638771555, 25.010_857_580_145_69, 30.424876125859513,
                32.935_061_587_739_19, 37.586_178_158_825_67, 40.918_719_012_147_5, 43.327_073_280_915,
                48.005_150_881_167_16, 49.773_832_477_672_3, 52.970321477714461, 56.446_247_697_063_39,
                59.347_044_002_602_35, 60.831_778_524_609_81, 65.112_544_048_081_6, 67.079_810_529_494_17,
                69.546_401_711_173_98, 72.067_157_674_481_9, 75.704_690_699_083_93, 77.144_840_068_874_8,
            ];
            if n == 0 || n > zeros.len() {
                return Err(MathError::Domain(format!("zeta_zero supports n in 1..={}.", zeros.len())));
            }
            return Ok(json!({
                "n": n,
                "zero": format!("1/2 + {}*I", zeros[n - 1]),
                "imaginary_part": zeros[n - 1],
            }));
        }
        _ => {
            return Err(MathError::Unsupported(format!(
                "Unknown special function '{name}'. Supported: gamma, lgamma, beta, erf, erfc, zeta, zeta_zero, lambertw, besselj, besseli, legendrep, hermiteh, laguerrel, chebyshevt, chebyshevu, elliptick, elliptice, polylog, airyai, hyp2f1."
            )));
        }
    };

    Ok(json!({
        "function": name,
        "args": args,
        "value": val,
        "formatted": format_f64_clean(val),
    }))
}

fn bessel_i_f64(nu: f64, x: f64) -> f64 {
    let half_x = 0.5 * x;
    let mut term = half_x.powf(nu) / statrs_gamma(nu + 1.0);
    let mut sum = term;
    let x2 = half_x * half_x;
    for k in 1..120 {
        let kf = k as f64;
        term *= x2 / (kf * (nu + kf));
        sum += term;
        if term.abs() <= 1e-16 * sum.abs() {
            break;
        }
    }
    sum
}

fn legendre_p(n: usize, x: f64) -> f64 {
    if n == 0 { return 1.0; }
    if n == 1 { return x; }
    let (mut p0, mut p1) = (1.0, x);
    for k in 2..=n {
        let kf = k as f64;
        let p2 = ((2.0 * kf - 1.0) * x * p1 - (kf - 1.0) * p0) / kf;
        p0 = p1;
        p1 = p2;
    }
    p1
}

fn hermite_h(n: usize, x: f64) -> f64 {
    if n == 0 { return 1.0; }
    if n == 1 { return 2.0 * x; }
    let (mut h0, mut h1) = (1.0, 2.0 * x);
    for k in 2..=n {
        let h2 = 2.0 * x * h1 - 2.0 * ((k - 1) as f64) * h0;
        h0 = h1;
        h1 = h2;
    }
    h1
}

fn laguerre_l(n: usize, x: f64) -> f64 {
    if n == 0 { return 1.0; }
    if n == 1 { return 1.0 - x; }
    let (mut l0, mut l1) = (1.0, 1.0 - x);
    for k in 2..=n {
        let kf = k as f64;
        let l2 = ((2.0 * kf - 1.0 - x) * l1 - (kf - 1.0) * l0) / kf;
        l0 = l1;
        l1 = l2;
    }
    l1
}

fn chebyshev_t(n: usize, x: f64) -> f64 {
    if n == 0 { return 1.0; }
    if n == 1 { return x; }
    let (mut t0, mut t1) = (1.0, x);
    for _ in 2..=n {
        let t2 = 2.0 * x * t1 - t0;
        t0 = t1;
        t1 = t2;
    }
    t1
}

fn chebyshev_u(n: usize, x: f64) -> f64 {
    if n == 0 { return 1.0; }
    if n == 1 { return 2.0 * x; }
    let (mut u0, mut u1) = (1.0, 2.0 * x);
    for _ in 2..=n {
        let u2 = 2.0 * x * u1 - u0;
        u0 = u1;
        u1 = u2;
    }
    u1
}

/// Complete elliptic integral of first kind K(m) where m = k^2 < 1 via Arithmetic-Geometric Mean (AGM).
fn elliptic_k(m: f64) -> MathResult<f64> {
    if m >= 1.0 {
        return Err(MathError::Domain("EllipticK(m) requires parameter m < 1.".into()));
    }
    let mut a = 1.0_f64;
    let mut b = (1.0 - m).sqrt();
    for _ in 0..50 {
        let an = 0.5 * (a + b);
        let bn = (a * b).sqrt();
        if (an - bn).abs() < 1e-15 {
            return Ok(std::f64::consts::FRAC_PI_2 / an);
        }
        a = an;
        b = bn;
    }
    Ok(std::f64::consts::FRAC_PI_2 / a)
}

/// Complete elliptic integral of second kind E(m) where m = k^2 <= 1 via AGM.
fn elliptic_e(m: f64) -> MathResult<f64> {
    if m > 1.0 {
        return Err(MathError::Domain("EllipticE(m) requires parameter m <= 1.".into()));
    }
    if (m - 1.0).abs() < 1e-15 {
        return Ok(1.0);
    }
    let mut a = 1.0_f64;
    let mut b = (1.0 - m).sqrt();
    let mut sum_c2 = 0.5 * m;
    let mut pow2 = 1.0_f64;
    for _ in 0..50 {
        let c = 0.5 * (a - b);
        let an = 0.5 * (a + b);
        let bn = (a * b).sqrt();
        pow2 *= 2.0;
        sum_c2 += pow2 * c * c;
        if c.abs() < 1e-15 {
            break;
        }
        a = an;
        b = bn;
    }
    Ok((std::f64::consts::FRAC_PI_2 / a) * (1.0 - sum_c2))
}

fn polylog_f64(s: f64, z: f64) -> MathResult<f64> {
    if z.abs() > 1.0 {
        return Err(MathError::Domain("Real PolyLog(s, z) power series requires |z| <= 1.".into()));
    }
    let mut sum = 0.0;
    let mut zk = z;
    for k in 1..2000 {
        let term = zk / (k as f64).powf(s);
        sum += term;
        if term.abs() < 1e-15 * (1.0 + sum.abs()) {
            break;
        }
        zk *= z;
    }
    Ok(sum)
}

fn airy_ai(x: f64) -> f64 {
    let c1 = 0.355_028_053_887_817_2; // 1 / (3^(2/3) * Gamma(2/3))
    let c2 = 0.2588194037928068;  // 1 / (3^(1/3) * Gamma(1/3))
    let x3 = x * x * x;
    let mut f = 1.0;
    let mut tf = 1.0;
    let mut g = x;
    let mut tg = x;
    for k in 1..60 {
        let kf = k as f64;
        tf *= x3 / ((3.0 * kf) * (3.0 * kf - 1.0));
        tg *= x3 / ((3.0 * kf + 1.0) * (3.0 * kf));
        f += tf;
        g += tg;
        if tf.abs() + tg.abs() < 1e-16 {
            break;
        }
    }
    c1 * f - c2 * g
}

fn hyp2f1(a: f64, b: f64, c: f64, z: f64) -> MathResult<f64> {
    if z.abs() >= 1.0 {
        return Err(MathError::Domain("Hypergeometric 2F1 series requires |z| < 1.".into()));
    }
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 0..1000 {
        let kf = k as f64;
        term *= (a + kf) * (b + kf) / ((c + kf) * (kf + 1.0)) * z;
        sum += term;
        if term.abs() < 1e-15 * (1.0 + sum.abs()) {
            break;
        }
    }
    Ok(sum)
}

/// Complex residue via Cauchy integral theorem: Res(f, z0) = (1 / 2*pi*i) * oint_{|z-z0|=r} f(z) dz.
pub fn complex_residue(expr: &Expr, var: &str, z0: Complex64, radius: f64) -> MathResult<Value> {
    let r = if radius <= 0.0 { 1e-3 } else { radius };
    let n = 256usize;
    let mut sum = Complex64::new(0.0, 0.0);
    let mut env = HashMap::new();
    for k in 0..n {
        let theta = 2.0 * std::f64::consts::PI * (k as f64) / (n as f64);
        let ei = Complex64::from_polar(1.0, theta);
        let z = z0 + r * ei;
        env.insert(var.to_string(), z);
        let fz = expr.eval_complex(&env)?;
        // dz / (2*pi*i) = (r * i * e^{i theta} dtheta) / (2*pi*i) = r * e^{i theta} / N
        sum += fz * (r * ei);
    }
    let res = sum / (n as f64);
    Ok(json!({
        "point": format!("{} + {}*I", z0.re, z0.im),
        "radius": r,
        "residue": {
            "real": if res.re.abs() < 1e-11 { 0.0 } else { res.re },
            "imag": if res.im.abs() < 1e-11 { 0.0 } else { res.im },
            "formatted": format!("{} {} {}*I", format_f64_clean(res.re), if res.im >= 0.0 { "+" } else { "-" }, format_f64_clean(res.im.abs())),
        }
    }))
}

#[allow(dead_code)]
type _Mode = HalfEven;
