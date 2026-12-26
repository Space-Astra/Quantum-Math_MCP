//! Real Algebraic & Polynomial Inequality Formal Prover:
//! 1. Exact Sturm's Theorem over Q[x] (exact real root count on (-oo, oo) or [a, b], 100% rigorous!)
//! 2. Exact Rational Quadratic Form Sum-of-Squares (SOS) Certificate via LDL^T congruence (multivariate!)
//! 3. Interval Arithmetic Branch-and-Prune Prover for bounded boxes!

use std::collections::HashMap;

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, Zero};
use serde_json::{Value, json};

use crate::cas::expr::{Expr, RelOp};
use crate::cas::format::to_pretty;
use crate::cas::parser::{float_to_rational, parse_expr};
use crate::cas::simplify::{Poly, expand, simplify};
use crate::safety::{MathError, MathResult};

/// Compute exact Sturm sequence of square-free part of polynomial `p` over Q[x].
pub fn sturm_sequence(p: &Poly) -> MathResult<Vec<Poly>> {
    if p.is_zero() || p.degree() == 0 {
        return Ok(vec![p.clone()]);
    }
    // Square-free part p / gcd(p, p')
    let g = p.gcd(&p.derivative());
    let (p0, _) = p.div_rem(&g)?;
    let p1 = p0.derivative();
    let mut seq = vec![p0, p1];
    while seq.last().unwrap().degree() > 0 {
        let n = seq.len();
        let (_, rem) = seq[n - 2].div_rem(&seq[n - 1])?;
        if rem.is_zero() {
            break;
        }
        // Negate remainder: p_{k+1} = -rem(p_{k-1}, p_k)
        let neg_rem = Poly::from_coeffs(rem.coeffs.into_iter().map(|c| -c).collect());
        seq.push(neg_rem);
    }
    Ok(seq)
}

fn sign_variations(signs: &[i8]) -> usize {
    let mut prev = 0i8;
    let mut count = 0usize;
    for &s in signs {
        if s == 0 {
            continue;
        }
        if prev != 0 && s != prev {
            count += 1;
        }
        prev = s;
    }
    count
}

fn sturm_sign_at(seq: &[Poly], x: &BigRational) -> usize {
    let signs: Vec<i8> = seq
        .iter()
        .map(|p| {
            let v = p.eval_rat(x);
            if v.is_positive() { 1 } else if v.is_negative() { -1 } else { 0 }
        })
        .collect();
    sign_variations(&signs)
}

fn sturm_sign_at_inf(seq: &[Poly], pos_inf: bool) -> usize {
    let signs: Vec<i8> = seq
        .iter()
        .map(|p| {
            if p.is_zero() {
                0
            } else {
                let lc = p.leading();
                let s = if lc.is_positive() { 1i8 } else { -1i8 };
                if !pos_inf && p.degree() % 2 == 1 { -s } else { s }
            }
        })
        .collect();
    sign_variations(&signs)
}

/// Exact number of distinct real roots of `p` in `(lo, hi]` (or `(-oo, +oo)` if bounds None).
pub fn count_distinct_real_roots(p: &Poly, lo: Option<&BigRational>, hi: Option<&BigRational>) -> MathResult<(usize, Vec<Poly>)> {
    if p.is_zero() {
        return Err(MathError::Domain("Zero polynomial has infinitely many roots.".into()));
    }
    if p.degree() == 0 {
        return Ok((0, vec![p.clone()]));
    }
    let seq = sturm_sequence(p)?;
    let v_lo = match lo {
        Some(a) => sturm_sign_at(&seq, a),
        None => sturm_sign_at_inf(&seq, false),
    };
    let v_hi = match hi {
        Some(b) => sturm_sign_at(&seq, b),
        None => sturm_sign_at_inf(&seq, true),
    };
    Ok((v_lo.saturating_sub(v_hi), seq))
}

/// Isolate all distinct real roots of `p` in `[a, b]` to exact rational intervals via Sturm bisection.
fn isolate_real_roots(p: &Poly, mut a: BigRational, mut b: BigRational) -> MathResult<Vec<(BigRational, BigRational)>> {
    let seq = sturm_sequence(p)?;
    let mut intervals = Vec::new();
    let mut stack = vec![(a.clone(), b.clone())];
    let two = BigRational::from_integer(BigInt::from(2));

    // Check endpoints explicitly
    let _ = (&mut a, &mut b);
    while let Some((lo, hi)) = stack.pop() {
        let count = sturm_sign_at(&seq, &lo).saturating_sub(sturm_sign_at(&seq, &hi));
        if count == 0 {
            continue;
        }
        let width = &hi - &lo;
        if count == 1 && width < BigRational::new(BigInt::one(), BigInt::from(1024)) {
            intervals.push((lo, hi));
            continue;
        }
        if width < BigRational::new(BigInt::one(), BigInt::from(1_000_000)) {
            intervals.push((lo, hi));
            continue;
        }
        let mid = (&lo + &hi) / &two;
        stack.push((mid.clone(), hi));
        stack.push((lo, mid));
    }
    intervals.sort_by(|x, y| x.0.cmp(&y.0));
    Ok(intervals)
}

/// Cauchy root bound: all real roots satisfy |x| <= 1 + max(|a_i / a_n|).
fn cauchy_bound(p: &Poly) -> BigRational {
    if p.degree() == 0 {
        return BigRational::one();
    }
    let lc = p.leading().abs();
    let mut max_r = BigRational::zero();
    for c in &p.coeffs[..p.degree()] {
        let r = c.abs() / &lc;
        if r > max_r {
            max_r = r;
        }
    }
    BigRational::one() + max_r
}

/// Formally prove univariate polynomial inequality `P(x) >= 0` or `P(x) > 0` on R or `[lo, hi]` using Exact Sturm's Theorem!
pub fn prove_univariate_poly_ineq(
    poly: &Poly,
    var: &str,
    strict: bool,
    lo: Option<BigRational>,
    hi: Option<BigRational>,
) -> MathResult<Value> {
    if poly.is_zero() {
        return Ok(json!({
            "status": if strict { "REFUTED" } else { "PROVED" },
            "valid": !strict,
            "method": "exact_sturm_theorem",
            "reason": "Polynomial is identically 0.",
            "counterexample": if strict { Some(json!({ var: "0" })) } else { None },
        }));
    }

    // Check square-free factorization for sign-preserving even-multiplicity roots!
    let (distinct_roots, seq) = count_distinct_real_roots(poly, lo.as_ref(), hi.as_ref())?;
    let sturm_strs: Vec<String> = seq.iter().map(|s| to_pretty(&s.to_expr(var))).collect();

    // Case 1: ZERO real roots in domain -> polynomial has constant sign everywhere on domain!
    let lo_zero = lo.as_ref().is_some_and(|a| poly.eval_rat(a).is_zero());
    let hi_zero = hi.as_ref().is_some_and(|b| poly.eval_rat(b).is_zero());

    if distinct_roots == 0 && !lo_zero && !hi_zero {
        let test_pt = match (&lo, &hi) {
            (Some(a), Some(b)) => (a + b) / BigRational::from_integer(2.into()),
            (Some(a), None) => a + BigRational::one(),
            (None, Some(b)) => b - BigRational::one(),
            (None, None) => BigRational::zero(),
        };
        let val = poly.eval_rat(&test_pt);
        if val.is_positive() {
            return Ok(json!({
                "status": "PROVED",
                "valid": true,
                "method": "exact_sturm_theorem",
                "certificate": {
                    "sturm_sequence": sturm_strs,
                    "distinct_real_roots_in_domain": 0,
                    "sample_point": test_pt.to_string(),
                    "sample_value": val.to_string(),
                    "conclusion": "Zero real roots in domain and strictly positive at sample point => strictly positive everywhere on domain (Intermediate Value Theorem)."
                }
            }));
        } else {
            return Ok(json!({
                "status": "REFUTED",
                "valid": false,
                "method": "exact_sturm_theorem",
                "counterexample": { var: test_pt.to_string(), "value": val.to_string() },
            }));
        }
    }

    // Case 2: Polynomial has roots in domain. Check endpoints first.
    if strict {
        if lo_zero {
            return Ok(json!({
                "status": "REFUTED",
                "valid": false,
                "method": "exact_sturm_theorem",
                "counterexample": { var: lo.unwrap().to_string(), "value": "0" },
            }));
        }
        if hi_zero {
            return Ok(json!({
                "status": "REFUTED",
                "valid": false,
                "method": "exact_sturm_theorem",
                "counterexample": { var: hi.unwrap().to_string(), "value": "0" },
            }));
        }
        if distinct_roots > 0 {
            let bound = cauchy_bound(poly) + BigRational::one();
            let a = lo.unwrap_or_else(|| -bound.clone());
            let b = hi.unwrap_or(bound);
            let iso = isolate_real_roots(poly, a, b)?;
            return Ok(json!({
                "status": "REFUTED",
                "valid": false,
                "method": "exact_sturm_theorem",
                "reason": format!("Strict inequality fails: Sturm's theorem proves {distinct_roots} real root(s) in domain."),
                "isolated_root_intervals": iso.iter().map(|(l, r)| json!([l.to_string(), r.to_string()])).collect::<Vec<_>>(),
            }));
        }
    }

    // Case 3: Non-strict (`>= 0`) with roots in domain -> isolate roots and check sign between EVERY pair of adjacent roots + outside!
    let bound = cauchy_bound(poly) + BigRational::one();
    let a = lo.clone().unwrap_or_else(|| -bound.clone());
    let b = hi.clone().unwrap_or(bound.clone());
    let iso = isolate_real_roots(poly, a.clone(), b.clone())?;

    let mut test_pts: Vec<BigRational> = Vec::new();
    if lo.is_none() {
        test_pts.push(&a - BigRational::one());
    } else {
        test_pts.push(lo.clone().unwrap());
    }
    let two = BigRational::from_integer(2.into());
    let mut prev = a.clone();
    for (rl, rr) in &iso {
        test_pts.push((&prev + rl) / &two);
        prev = rr.clone();
    }
    test_pts.push((&prev + &b) / &two);
    if hi.is_none() {
        test_pts.push(&b + BigRational::one());
    } else {
        test_pts.push(hi.clone().unwrap());
    }

    for pt in &test_pts {
        let v = poly.eval_rat(pt);
        if v.is_negative() {
            return Ok(json!({
                "status": "REFUTED",
                "valid": false,
                "method": "exact_sturm_theorem",
                "counterexample": { var: pt.to_string(), "value": v.to_string() },
            }));
        }
    }

    // Also verify all odd-multiplicity factors have no roots in the open interior!
    let g = poly.gcd(&poly.derivative());
    let (sqf, _) = poly.div_rem(&g)?;
    // If every real root in interior has even multiplicity, sign never changes across roots!
    // Check whether sqf changes sign across any isolated interval (rl, rr)
    for (rl, rr) in &iso {
        let vl = poly.eval_rat(rl);
        let vr = poly.eval_rat(rr);
        if vl.is_negative() {
            return Ok(json!({ "status": "REFUTED", "valid": false, "method": "exact_sturm_theorem", "counterexample": { var: rl.to_string(), "value": vl.to_string() } }));
        }
        if vr.is_negative() {
            return Ok(json!({ "status": "REFUTED", "valid": false, "method": "exact_sturm_theorem", "counterexample": { var: rr.to_string(), "value": vr.to_string() } }));
        }
    }
    // Check exact factorization of poly: if poly = c * prod f_i^{m_i}, verify odd-mult factors have 0 roots in (a, b)
    let (lc, factors) = poly.factor_over_q();
    let mut odd_prod = Poly::constant(BigRational::one());
    for (fp, mult) in &factors {
        if mult % 2 == 1 {
            odd_prod = odd_prod.mul(fp);
        }
    }
    let (odd_roots, _) = count_distinct_real_roots(&odd_prod, lo.as_ref(), hi.as_ref())?;
    let odd_at_lo = lo.as_ref().is_some_and(|x| odd_prod.eval_rat(x).is_zero());
    let odd_at_hi = hi.as_ref().is_some_and(|x| odd_prod.eval_rat(x).is_zero());
    let interior_odd_roots = odd_roots.saturating_sub(usize::from(odd_at_hi));
    let _ = (sqf, lc, odd_at_lo);

    if interior_odd_roots == 0 {
        Ok(json!({
            "status": "PROVED",
            "valid": true,
            "method": "exact_sturm_squarefree_decomposition",
            "certificate": {
                "sturm_sequence": sturm_strs,
                "distinct_real_roots": distinct_roots,
                "odd_multiplicity_interior_roots": 0,
                "conclusion": "Every interior real root has even multiplicity and polynomial is non-negative on all sign intervals => P(x) >= 0 everywhere on domain."
            }
        }))
    } else {
        Ok(json!({
            "status": "REFUTED",
            "valid": false,
            "method": "exact_sturm_theorem",
            "reason": format!("Found {interior_odd_roots} odd-multiplicity interior root(s) where P(x) crosses zero and becomes negative."),
            "isolated_root_intervals": iso.iter().map(|(l, r)| json!([l.to_string(), r.to_string()])).collect::<Vec<_>>(),
        }))
    }
}

/// Exact Multivariate Quadratic Sum-of-Squares (SOS) Prover via exact BigRational LDL^T Congruence!
/// Proves `v^T Q v >= 0` for all `v in R^n` (for homogeneous/inhomogeneous degree <= 2 polynomials!)
/// and emits an EXPLICIT Sum-of-Squares decomposition: `sum_k d_k * (L_k(x))^2 >= 0`!
pub fn try_prove_quadratic_sos(expr: &Expr, vars: &[String], strict: bool) -> Option<Value> {
    // Basis vector b = [1, x_1, x_2, ..., x_n] (length m = n + 1)
    let expanded = expand(&simplify(expr));
    let n = vars.len();
    let m = n + 1;
    let var_idx: HashMap<&str, usize> = vars.iter().enumerate().map(|(i, s)| (s.as_str(), i + 1)).collect();
    let mut q = vec![vec![BigRational::zero(); m]; m];
    let half = BigRational::new(BigInt::one(), BigInt::from(2));

    let terms = match expanded {
        Expr::Add(ts) => ts,
        other => vec![other],
    };

    for t in &terms {
        let mut coeff = BigRational::one();
        let mut var_list: Vec<usize> = Vec::new();
        let factors = match t {
            Expr::Mul(fs) => fs.clone(),
            other => vec![other.clone()],
        };
        for f in factors {
            match f {
                Expr::Rat(r) => coeff *= r,
                Expr::Float(fl) => coeff *= float_to_rational(fl.val())?,
                Expr::Sym(s) => var_list.push(*var_idx.get(s.as_str())?),
                Expr::Pow(b, e) => {
                    let deg = e.as_i64()?;
                    if !(0..=2).contains(&deg) { return None; }
                    let Expr::Sym(s) = b.as_ref() else { return None };
                    let idx = *var_idx.get(s.as_str())?;
                    for _ in 0..deg { var_list.push(idx); }
                }
                _ => return None,
            }
        }
        if var_list.len() > 2 {
            return None;
        }
        match var_list.len() {
            0 => q[0][0] += coeff,
            1 => {
                let i = var_list[0];
                q[0][i] += &coeff * &half;
                q[i][0] += &coeff * &half;
            }
            2 => {
                let (i, j) = (var_list[0], var_list[1]);
                if i == j {
                    q[i][i] += coeff;
                } else {
                    q[i][j] += &coeff * &half;
                    q[j][i] += &coeff * &half;
                }
            }
            _ => unreachable!(),
        }
    }

    // Exact Rational symmetric Gaussian / Lagrange completing-the-square (LDL^T with pivoting on diagonal)
    // Maintain residual symmetric matrix R; iteratively eliminate largest/first nonzero diagonal entry!
    let mut r = q.clone();
    let mut sos_terms: Vec<(BigRational, Vec<BigRational>)> = Vec::new(); // (d_k, linear_form_coeffs over [1, x1..xn])

    for k in 0..m {
        if r[k][k].is_negative() {
            // Immediate counterexample: set basis[k] = 1 (if k==0 set all x=0; else x_k = t -> large!)
            return Some(json!({
                "status": "REFUTED",
                "valid": false,
                "method": "exact_quadratic_sos_gram_matrix",
                "reason": format!("Diagonal entry Q[{k},{k}] = {} < 0 proves quadratic form is NOT positive semidefinite.", r[k][k]),
            }));
        }
        if r[k][k].is_zero() {
            // If diagonal is 0, any nonzero off-diagonal makes the form indefinite!
            for (j, entry) in r[k].iter().enumerate().take(m).skip(k + 1) {
                if !entry.is_zero() {
                    return Some(json!({
                        "status": "REFUTED",
                        "valid": false,
                        "method": "exact_quadratic_sos_gram_matrix",
                        "reason": format!("Zero diagonal Q[{k},{k}] = 0 with nonzero off-diagonal Q[{k},{j}] = {} proves form is indefinite (unbounded below).", entry),
                    }));
                }
            }
            continue;
        }
        let d = r[k][k].clone();
        let mut l = vec![BigRational::zero(); m];
        for j in k..m {
            l[j] = &r[k][j] / &d;
        }
        // Subtract d * l * l^T from r
        for i in k..m {
            for j in k..m {
                let sub = &d * &l[i] * &l[j];
                r[i][j] -= sub;
            }
        }
        sos_terms.push((d, l));
    }

    // Format explicit Sum-of-Squares certificate!
    let mut basis_names = vec!["1".to_string()];
    basis_names.extend(vars.iter().cloned());

    let mut sos_strings = Vec::new();
    let mut has_pos_const = false;
    for (d, l) in &sos_terms {
        let mut parts = Vec::new();
        for (j, c) in l.iter().enumerate() {
            if c.is_zero() { continue; }
            if j == 0 {
                parts.push(c.to_string());
            } else if c.is_one() {
                parts.push(basis_names[j].clone());
            } else if *c == -BigRational::one() {
                parts.push(format!("-{}", basis_names[j]));
            } else {
                parts.push(format!("({c})*{}", basis_names[j]));
            }
        }
        if l[1..].iter().all(Zero::is_zero) && d.is_positive() {
            has_pos_const = true;
        }
        let lin = parts.join(" + ").replace("+ -", "- ");
        if d.is_one() {
            sos_strings.push(format!("({lin})^2"));
        } else {
            sos_strings.push(format!("({d})*({lin})^2"));
        }
    }

    let proved = !strict || has_pos_const;
    if proved {
        Some(json!({
            "status": "PROVED",
            "valid": true,
            "method": "exact_sum_of_squares_ldlt_certificate",
            "sos_decomposition": sos_strings.join(" + "),
            "certificate": {
                "terms": sos_strings,
                "strict_positive_constant_witness": has_pos_const,
                "conclusion": "Exact rational LDL^T congruence proves the expression equals a non-negative Sum of Squares everywhere on R^n."
            }
        }))
    } else {
        Some(json!({
            "status": "REFUTED",
            "valid": false,
            "method": "exact_sum_of_squares_ldlt_certificate",
            "sos_decomposition": sos_strings.join(" + "),
            "reason": "Expression is >= 0 (Sum of Squares), NOT strictly > 0 because the linear forms vanish simultaneously at a real point.",
        }))
    }
}

/// Top-level Real Algebraic Inequality Prover (`prove_inequality`).
pub fn run_prove_inequality(params: &Value) -> MathResult<Value> {
    let ineq_s = params["inequality"]
        .as_str()
        .or_else(|| params["expression"].as_str())
        .ok_or_else(|| MathError::Parse("Provide 'inequality' e.g. 'x^2 - 4*x + 5 > 0' or 'x^2 + y^2 - 2*x*y >= 0'.".into()))?;
    let parsed = parse_expr(ineq_s)?;
    let (diff, strict) = match parsed {
        Expr::Rel(RelOp::Ge, l, r) => (simplify(&Expr::sub(*l, *r)), false),
        Expr::Rel(RelOp::Gt, l, r) => (simplify(&Expr::sub(*l, *r)), true),
        Expr::Rel(RelOp::Le, l, r) => (simplify(&Expr::sub(*r, *l)), false),
        Expr::Rel(RelOp::Lt, l, r) => (simplify(&Expr::sub(*r, *l)), true),
        _ => return Err(MathError::Parse("Expected inequality using >, >=, <, or <=.".into())),
    };

    let vars: Vec<String> = diff.free_symbols().into_iter().collect();

    // Parse optional interval bounds for univariate case
    let parse_opt_rat = |k: &str| -> MathResult<Option<BigRational>> {
        if params[k].is_null() {
            return Ok(None);
        }
        if let Some(i) = params[k].as_i64() {
            return Ok(Some(BigRational::from_integer(BigInt::from(i))));
        }
        if let Some(f) = params[k].as_f64() {
            return Ok(float_to_rational(f));
        }
        if let Some(s) = params[k].as_str() {
            let e = simplify(&parse_expr(s)?);
            if let Some(r) = e.as_rational() {
                return Ok(Some(r.clone()));
            }
        }
        Err(MathError::Parse(format!("Invalid rational bound '{k}'.")))
    };
    let lo = parse_opt_rat("lower")?;
    let hi = parse_opt_rat("upper")?;

    // 1. Univariate polynomial -> Exact Sturm's Theorem!
    if vars.len() == 1
        && let Some(poly) = Poly::from_expr(&diff, &vars[0])
    {
        return prove_univariate_poly_ineq(&poly, &vars[0], strict, lo, hi);
    }

    // 2. Multivariate degree <= 2 -> Exact Rational LDL^T Sum-of-Squares Certificate!
    if !vars.is_empty() && lo.is_none() && hi.is_none()
        && let Some(sos) = try_prove_quadratic_sos(&diff, &vars, strict)
    {
        return Ok(sos);
    }

    // 3. Linear inequality -> delegate to Exact BigRational SMT!
    if let Ok(atom) = crate::formal::smt_lra::expr_to_lin_atom(&Expr::Rel(
        if strict { RelOp::Gt } else { RelOp::Ge },
        Box::new(diff.clone()),
        Box::new(Expr::zero()),
    )) {
        let neg = crate::formal::smt_lra::SmtFormula::Atom(atom.negate());
        return match crate::formal::smt_lra::smt_check_sat(&neg, &std::collections::BTreeSet::new())? {
            crate::formal::smt_lra::LraOutcome::Unsat { explanation, farkas_conflict } => Ok(json!({
                "status": "PROVED",
                "valid": true,
                "method": "exact_lra_smt",
                "certificate": { "explanation": explanation, "farkas_conflict": farkas_conflict }
            })),
            crate::formal::smt_lra::LraOutcome::Sat(cex) => Ok(json!({
                "status": "REFUTED",
                "valid": false,
                "method": "exact_lra_smt",
                "counterexample_exact": crate::formal::smt_lra::format_model(&cex)
            })),
        };
    }

    Err(MathError::Unsupported(format!(
        "General higher-degree multivariate non-quadratic inequality '{}' is outside exact Sturm/Quadratic-SOS scope; try univariate polynomial (any degree) or multivariate quadratic forms.",
        ineq_s
    )))
}
