//! Symbolic Equation, System, Inequality, Diophantine, and Modular Equation Solver.

use std::collections::HashMap;

use num_bigint::BigInt;
use num_complex::Complex64;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};

use crate::cas::calculus::{as_linear, differentiate};
use crate::cas::expr::{Expr, MathConst, RelOp};
use crate::cas::format::to_pretty;
use crate::cas::simplify::{Poly, as_num_den, expand, simplify, solve_rat_linear_unique};
use crate::safety::{MathError, MathResult};

/// Solve an equation (lhs = rhs or expr = 0) symbolically for `var`, returning all found roots + steps.
pub fn solve_equation(expr: &Expr, var: &str) -> MathResult<(Vec<Expr>, Vec<String>)> {
    let target = match expr {
        Expr::Rel(RelOp::Eq, l, r) => simplify(&Expr::sub((**l).clone(), (**r).clone())),
        Expr::Rel(_, _, _) => {
            return Err(MathError::Domain(
                "Use inequality operation for '<', '<=', '>', '>=' relations.".into(),
            ));
        }
        other => simplify(other),
    };

    let mut steps = vec![format!("Rewrite equation in standard form: {} = 0", to_pretty(&target))];

    // Handle fractions: solve numerator = 0, exclude denominator = 0
    let (num, den) = as_num_den(&target);
    let mut raw_sols = solve_expr_zero(&num, var, &mut steps)?;

    // Filter out extraneous roots where denominator vanishes
    if !den.is_one() {
        let before = raw_sols.len();
        raw_sols.retain(|r| !simplify(&den.subs_one(var, r)).is_zero());
        if raw_sols.len() < before {
            steps.push("Removed extraneous roots that make the denominator zero.".into());
        }
    }

    // Deduplicate
    let mut unique = Vec::new();
    for s in raw_sols {
        let ss = simplify(&s);
        if !unique.contains(&ss) {
            unique.push(ss);
        }
    }

    Ok((unique, steps))
}

fn solve_expr_zero(expr: &Expr, var: &str, steps: &mut Vec<String>) -> MathResult<Vec<Expr>> {
    let e = simplify(expr);
    if !e.contains_var(var) {
        if e.is_zero() {
            steps.push("Identity 0 = 0 holds for all values of the variable.".into());
            return Ok(vec![Expr::sym("AllReals")]);
        }
        steps.push(format!("Contradiction {} = 0 has no solutions.", to_pretty(&e)));
        return Ok(vec![]);
    }

    // 1. Factored product: A * B = 0 => A = 0 or B = 0
    if let Expr::Mul(factors) = &e {
        let mut all = Vec::new();
        for f in factors {
            if f.contains_var(var) {
                all.extend(solve_expr_zero(f, var, steps)?);
            }
        }
        return Ok(all);
    }

    // 2. Power: u^n = 0 (n > 0) => u = 0
    if let Expr::Pow(base, exp) = &e
        && !exp.contains_var(var)
        && exp.as_rational().is_some_and(Signed::is_positive)
    {
        return solve_expr_zero(base, var, steps);
    }

    // 3. Exact rational polynomial in var
    if let Some(poly) = Poly::from_expr(&e, var) {
        return solve_polynomial(&poly, var, steps);
    }

    // 4. Symbolic linear in var (with symbolic parameters like a*x + b = 0)
    if let Some((a, b)) = as_linear(&e, var) {
        let root = simplify(&Expr::neg(Expr::div(b.clone(), a.clone())));
        steps.push(format!(
            "Linear equation ({})*{var} + ({}) = 0 => {var} = {}",
            to_pretty(&a),
            to_pretty(&b),
            to_pretty(&root)
        ));
        return Ok(vec![root]);
    }

    // 5. Symbolic quadratic with parameters: a*x^2 + b*x + c = 0
    if let Some((a, b, c)) = extract_symbolic_quadratic(&e, var) {
        return solve_symbolic_quadratic(&a, &b, &c, var, steps);
    }

    // 6. Elementary function isolation: c1 * f(u(x)) + c2 = 0
    if let Some(sols) = try_isolate_elementary(&e, var, steps)? {
        return Ok(sols);
    }

    // 7. Numeric root fallback if univariate with no other symbols
    if e.free_symbols().len() == 1 {
        let roots = numeric_roots_scan(&e, var, -100.0, 100.0, 2000);
        if !roots.is_empty() {
            steps.push(format!(
                "No elementary algebraic isolation found; located {} numerical real root(s) in [-100, 100].",
                roots.len()
            ));
            return Ok(roots.into_iter().map(Expr::float).collect());
        }
    }

    Err(MathError::Unsupported(format!(
        "Could not symbolically solve {} = 0 for '{}'. Try equation_solve operation='nsolve' with an initial guess.",
        to_pretty(&e),
        var
    )))
}

fn solve_polynomial(poly: &Poly, var: &str, steps: &mut Vec<String>) -> MathResult<Vec<Expr>> {
    let deg = poly.degree();
    match deg {
        0 => Ok(vec![]),
        1 => {
            let r = -&poly.coeffs[0] / &poly.coeffs[1];
            steps.push(format!("Linear polynomial: {var} = {r}"));
            Ok(vec![Expr::Rat(r)])
        }
        2 => {
            let c = Expr::Rat(poly.coeffs[0].clone());
            let b = Expr::Rat(poly.coeffs[1].clone());
            let a = Expr::Rat(poly.coeffs[2].clone());
            solve_symbolic_quadratic(&a, &b, &c, var, steps)
        }
        _ => {
            let (_, factors) = poly.factor_over_q();
            steps.push(format!(
                "Factored degree-{deg} polynomial over Q[{var}] into {} factor(s).",
                factors.len()
            ));
            let mut roots = Vec::new();
            for (fp, _mult) in factors {
                match fp.degree() {
                    1 => {
                        let r = -&fp.coeffs[0] / &fp.coeffs[1];
                        roots.push(Expr::Rat(r));
                    }
                    2 => {
                        let c = Expr::Rat(fp.coeffs[0].clone());
                        let b = Expr::Rat(fp.coeffs[1].clone());
                        let a = Expr::Rat(fp.coeffs[2].clone());
                        roots.extend(solve_symbolic_quadratic(&a, &b, &c, var, steps)?);
                    }
                    3 => {
                        roots.extend(solve_cubic_exact(&fp, var, steps)?);
                    }
                    _ => {
                        // Irreducible degree >= 4 over Q: find all complex roots via Durand-Kerner!
                        steps.push(format!(
                            "Solving irreducible degree-{} factor numerically via Durand-Kerner all-roots algorithm (approximate, is_exact = false).",
                            fp.degree()
                        ));
                        for z in poly_complex_roots_durand_kerner(&fp) {
                            roots.push(complex_to_expr(z));
                        }
                    }
                }
            }
            Ok(roots)
        }
    }
}

fn extract_symbolic_quadratic(expr: &Expr, var: &str) -> Option<(Expr, Expr, Expr)> {
    let e = expand(expr);
    let d1 = differentiate(&e, var).ok()?;
    let d2 = differentiate(&d1, var).ok()?;
    if d2.is_zero() || d2.contains_var(var) {
        return None;
    }
    let a = simplify(&Expr::mul(Expr::rat(1, 2), d2));
    let b = simplify(&d1.subs_one(var, &Expr::zero()));
    let c = simplify(&e.subs_one(var, &Expr::zero()));
    // Verify exact match
    let reconstructed = expand(&Expr::Add(vec![
        Expr::mul(a.clone(), Expr::pow(Expr::sym(var), Expr::int(2))),
        Expr::mul(b.clone(), Expr::sym(var)),
        c.clone(),
    ]));
    if simplify(&Expr::sub(e, reconstructed)).is_zero() {
        Some((a, b, c))
    } else {
        None
    }
}

fn solve_symbolic_quadratic(
    a: &Expr,
    b: &Expr,
    c: &Expr,
    var: &str,
    steps: &mut Vec<String>,
) -> MathResult<Vec<Expr>> {
    let disc = simplify(&Expr::sub(
        Expr::pow(b.clone(), Expr::int(2)),
        Expr::Mul(vec![Expr::int(4), a.clone(), c.clone()]),
    ));
    let two_a = simplify(&Expr::mul(Expr::int(2), a.clone()));
    steps.push(format!(
        "Quadratic formula for ({})*{var}^2 + ({})*{var} + ({}) = 0: discriminant Δ = {}",
        to_pretty(a),
        to_pretty(b),
        to_pretty(c),
        to_pretty(&disc)
    ));
    if disc.is_zero() {
        let r = simplify(&Expr::neg(Expr::div(b.clone(), two_a)));
        steps.push(format!("Double root: {var} = {}", to_pretty(&r)));
        return Ok(vec![r]);
    }
    let sqrt_d = simplify(&Expr::sqrt(disc));
    let r1 = simplify(&Expr::div(
        Expr::add(Expr::neg(b.clone()), sqrt_d.clone()),
        two_a.clone(),
    ));
    let r2 = simplify(&Expr::div(
        Expr::sub(Expr::neg(b.clone()), sqrt_d),
        two_a,
    ));
    steps.push(format!("Roots: {var} = {} and {var} = {}", to_pretty(&r1), to_pretty(&r2)));
    Ok(vec![r1, r2])
}

fn try_isolate_elementary(expr: &Expr, var: &str, steps: &mut Vec<String>) -> MathResult<Option<Vec<Expr>>> {
    // Pattern: term_with_var + const_part = 0 => term_with_var = -const_part
    let (var_part, const_part) = match expr {
        Expr::Add(terms) => {
            let (vs, cs): (Vec<Expr>, Vec<Expr>) = terms.iter().cloned().partition(|t| t.contains_var(var));
            if vs.len() == 1 {
                (vs.into_iter().next().unwrap(), simplify(&Expr::Add(cs)))
            } else {
                return Ok(None);
            }
        }
        other => (other.clone(), Expr::zero()),
    };

    // Strip leading constant multiplier k * f(u) = rhs => f(u) = rhs / k
    let rhs = simplify(&Expr::neg(const_part));
    let (core, target_val) = match &var_part {
        Expr::Mul(fs) => {
            let (vs, cs): (Vec<Expr>, Vec<Expr>) = fs.iter().cloned().partition(|f| f.contains_var(var));
            if vs.len() == 1 {
                let k = simplify(&Expr::Mul(cs));
                (vs.into_iter().next().unwrap(), simplify(&Expr::div(rhs, k)))
            } else {
                return Ok(None);
            }
        }
        other => (other.clone(), rhs),
    };

    // Pow: base^exp = target_val
    if let Expr::Pow(base, exp) = &core {
        // a^u(x) = target => u(x) = ln(target)/ln(a)
        if !base.contains_var(var) && exp.contains_var(var) {
            let rhs_u = if matches!(base.as_ref(), Expr::Const(MathConst::E)) {
                simplify(&Expr::call("ln", vec![target_val]))
            } else {
                simplify(&Expr::div(
                    Expr::call("ln", vec![target_val]),
                    Expr::call("ln", vec![(**base).clone()]),
                ))
            };
            steps.push(format!("Take logarithm: {} = {}", to_pretty(exp), to_pretty(&rhs_u)));
            return Ok(Some(solve_expr_zero(&Expr::sub((**exp).clone(), rhs_u), var, steps)?));
        }
        // u(x)^n = target => u(x) = ± target^(1/n)
        if base.contains_var(var)
            && !exp.contains_var(var)
            && let Some(r) = exp.as_rational()
        {
            let inv = r.recip();
            let root_pos = simplify(&Expr::pow(target_val.clone(), Expr::Rat(inv)));
            let mut sols = solve_expr_zero(&Expr::sub((**base).clone(), root_pos.clone()), var, steps)?;
            if r.is_integer() && r.numer().is_even() && !target_val.is_zero() {
                let root_neg = simplify(&Expr::neg(root_pos));
                sols.extend(solve_expr_zero(&Expr::sub((**base).clone(), root_neg), var, steps)?);
            }
            return Ok(Some(sols));
        }
    }

    // Call: f(u(x)) = target_val
    if let Expr::Call(name, args) = &core
        && args.len() == 1
    {
        let u = &args[0];
        let inv_target = match name.as_str() {
            "ln" | "log" => Some(simplify(&Expr::pow(Expr::Const(MathConst::E), target_val))),
            "log10" => Some(simplify(&Expr::pow(Expr::int(10), target_val))),
            "log2" => Some(simplify(&Expr::pow(Expr::int(2), target_val))),
            "sin" => Some(simplify(&Expr::call("asin", vec![target_val]))),
            "cos" => Some(simplify(&Expr::call("acos", vec![target_val]))),
            "tan" => Some(simplify(&Expr::call("atan", vec![target_val]))),
            "sinh" => Some(simplify(&Expr::call("asinh", vec![target_val]))),
            "cosh" => Some(simplify(&Expr::call("acosh", vec![target_val]))),
            "tanh" => Some(simplify(&Expr::call("atanh", vec![target_val]))),
            "asin" => Some(simplify(&Expr::call("sin", vec![target_val]))),
            "acos" => Some(simplify(&Expr::call("cos", vec![target_val]))),
            "atan" => Some(simplify(&Expr::call("tan", vec![target_val]))),
            _ => None,
        };
        if let Some(t) = inv_target {
            steps.push(format!("Apply inverse of {name}: {} = {}", to_pretty(u), to_pretty(&t)));
            return Ok(Some(solve_expr_zero(&Expr::sub(u.clone(), t), var, steps)?));
        }
    }

    Ok(None)
}

/// Find ALL complex roots of a rational polynomial using Durand-Kerner iteration.
pub fn poly_complex_roots_durand_kerner(poly: &Poly) -> Vec<Complex64> {
    let n = poly.degree();
    if n == 0 {
        return vec![];
    }
    let monic = poly.monic();
    let coeffs: Vec<Complex64> = monic
        .coeffs
        .iter()
        .map(|c| Complex64::new(c.to_f64().unwrap_or(0.0), 0.0))
        .collect();

    // Initial asymmetric guesses on a circle
    let radius = 1.0
        + coeffs[..n]
            .iter()
            .map(|c| c.norm())
            .fold(0.0_f64, f64::max);
    let mut roots: Vec<Complex64> = (0..n)
        .map(|k| {
            let angle = 2.0 * std::f64::consts::PI * (k as f64) / (n as f64) + 0.123456;
            Complex64::from_polar(radius * 0.6 + 0.4, angle)
        })
        .collect();

    let eval_p = |z: Complex64| -> Complex64 {
        let mut acc = Complex64::new(0.0, 0.0);
        for &c in coeffs.iter().rev() {
            acc = acc * z + c;
        }
        acc
    };

    for _ in 0..300 {
        let mut max_delta = 0.0_f64;
        for i in 0..n {
            let zi = roots[i];
            let mut denom = Complex64::new(1.0, 0.0);
            for (j, &zj) in roots.iter().enumerate() {
                if i != j {
                    denom *= zi - zj;
                }
            }
            if denom.norm() < 1e-30 {
                continue;
            }
            let delta = eval_p(zi) / denom;
            roots[i] -= delta;
            max_delta = max_delta.max(delta.norm());
        }
        if max_delta < 1e-13 {
            break;
        }
    }
    roots
}

fn real_cbrt(expr: Expr, is_negative: bool) -> Expr {
    if expr.is_zero() {
        return Expr::zero();
    }
    if is_negative {
        let pos = simplify(&Expr::neg(expr));
        simplify(&Expr::neg(Expr::pow(pos, Expr::rat(1, 3))))
    } else {
        simplify(&Expr::pow(expr, Expr::rat(1, 3)))
    }
}

/// Exact symbolic closed-form solver for rational cubic polynomials (Cardano & Viète).
fn solve_cubic_exact(fp: &Poly, var: &str, steps: &mut Vec<String>) -> MathResult<Vec<Expr>> {
    let d = &fp.coeffs[0];
    let c = &fp.coeffs[1];
    let b = &fp.coeffs[2];
    let a = &fp.coeffs[3];
    let two = BigRational::from_integer(BigInt::from(2));
    let three = BigRational::from_integer(BigInt::from(3));
    let nine = BigRational::from_integer(BigInt::from(9));
    let twenty_seven = BigRational::from_integer(BigInt::from(27));

    // Depressed cubic: x = t + shift, t^3 + p*t + q = 0
    let shift = -b / (&three * a);
    let p = (&three * a * c - b * b) / (&three * a * a);
    let q = (&two * b * b * b - &nine * a * b * c + &twenty_seven * a * a * d)
        / (&twenty_seven * a * a * a);
    let half_q = &q / &two;
    let p_over_3 = &p / &three;
    let disc = &half_q * &half_q + &p_over_3 * &p_over_3 * &p_over_3;

    let shift_e = Expr::Rat(shift.clone());
    if p.is_zero() {
        steps.push(format!("Solved cubic in {var} exactly (pure cube form)."));
        let neg_q = -q;
        let r = real_cbrt(Expr::Rat(neg_q.clone()), neg_q.is_negative());
        let r1 = simplify(&Expr::add(r.clone(), shift_e.clone()));
        let re_p = simplify(&Expr::mul(Expr::rat(-1, 2), r.clone()));
        let im_p = simplify(&Expr::Mul(vec![
            Expr::rat(1, 2),
            Expr::sqrt(Expr::int(3)),
            r,
            Expr::Const(MathConst::I),
        ]));
        let r2 = simplify(&Expr::Add(vec![re_p.clone(), im_p.clone(), shift_e.clone()]));
        let r3 = simplify(&Expr::Add(vec![re_p, Expr::neg(im_p), shift_e]));
        return Ok(vec![r1, r2, r3]);
    }

    if disc.is_positive() {
        steps.push(format!(
            "Solved cubic in {var} exactly via Cardano's formula (1 real, 2 complex conjugate roots)."
        ));
        let sqrt_d = simplify(&Expr::sqrt(Expr::Rat(disc)));
        let neg_half_q = -half_q;
        let u_neg = neg_half_q.is_negative() && p_over_3.is_negative();
        let v_neg = !neg_half_q.is_positive() || p_over_3.is_positive();
        let u = real_cbrt(
            simplify(&Expr::add(Expr::Rat(neg_half_q.clone()), sqrt_d.clone())),
            u_neg,
        );
        let v = real_cbrt(
            simplify(&Expr::sub(Expr::Rat(neg_half_q), sqrt_d)),
            v_neg,
        );
        let t1 = simplify(&Expr::add(u.clone(), v.clone()));
        let re_p = simplify(&Expr::mul(Expr::rat(-1, 2), t1.clone()));
        let im_p = simplify(&Expr::Mul(vec![
            Expr::rat(1, 2),
            Expr::sqrt(Expr::int(3)),
            Expr::sub(u, v),
            Expr::Const(MathConst::I),
        ]));
        let r1 = simplify(&Expr::add(t1, shift_e.clone()));
        let r2 = simplify(&Expr::Add(vec![re_p.clone(), im_p.clone(), shift_e.clone()]));
        let r3 = simplify(&Expr::Add(vec![re_p, Expr::neg(im_p), shift_e]));
        return Ok(vec![r1, r2, r3]);
    }

    if disc.is_negative() {
        steps.push(format!(
            "Solved casus irreducibilis cubic in {var} exactly via Viète's trigonometric formula (3 real roots)."
        ));
        let neg_p_over_3 = -p_over_3;
        let amp = simplify(&Expr::mul(
            Expr::int(2),
            Expr::sqrt(Expr::Rat(neg_p_over_3.clone())),
        ));
        let cos_coeff = (&q * &three) / (&p * &two);
        let cos_arg = simplify(&Expr::mul(
            Expr::Rat(cos_coeff),
            Expr::sqrt(Expr::Rat(neg_p_over_3.recip())),
        ));
        let theta = Expr::call("acos", vec![cos_arg]);
        let mut roots = Vec::with_capacity(3);
        for k in [0i64, 1, 2] {
            let angle = if k == 0 {
                Expr::div(theta.clone(), Expr::int(3))
            } else {
                Expr::div(
                    Expr::sub(
                        theta.clone(),
                        Expr::mul(Expr::int(2 * k), Expr::Const(MathConst::Pi)),
                    ),
                    Expr::int(3),
                )
            };
            roots.push(simplify(&Expr::add(
                Expr::mul(amp.clone(), Expr::call("cos", vec![angle])),
                shift_e.clone(),
            )));
        }
        return Ok(roots);
    }

    // disc == 0 (defensive fallback for multiple roots)
    steps.push(format!("Solved degenerate cubic in {var} exactly (discriminant = 0)."));
    let t1 = (&three * &q) / &p;
    let t2 = (-&three * &q) / (&two * &p);
    Ok(vec![
        simplify(&Expr::add(Expr::Rat(t1), shift_e.clone())),
        simplify(&Expr::add(Expr::Rat(t2), shift_e)),
    ])
}

fn complex_to_expr(z: Complex64) -> Expr {
    if z.im.abs() < 1e-10 * (1.0 + z.re.abs()) {
        Expr::float(z.re)
    } else if z.re.abs() < 1e-10 * z.im.abs() {
        simplify(&Expr::mul(Expr::float(z.im), Expr::Const(MathConst::I)))
    } else {
        simplify(&Expr::add(
            Expr::float(z.re),
            Expr::mul(Expr::float(z.im), Expr::Const(MathConst::I)),
        ))
    }
}

/// Exact 2x2 symbolic linear system solver (used by ODE IC matching and systems).
pub fn solve_linear_system_2x2(
    eq1: &Expr,
    eq2: &Expr,
    v1: &str,
    v2: &str,
) -> MathResult<HashMap<String, Expr>> {
    let a11 = differentiate(eq1, v1)?;
    let a12 = differentiate(eq1, v2)?;
    let b1 = simplify(&Expr::neg(eq1.subs_one(v1, &Expr::zero()).subs_one(v2, &Expr::zero())));
    let a21 = differentiate(eq2, v1)?;
    let a22 = differentiate(eq2, v2)?;
    let b2 = simplify(&Expr::neg(eq2.subs_one(v1, &Expr::zero()).subs_one(v2, &Expr::zero())));

    let det = simplify(&Expr::sub(Expr::mul(a11.clone(), a22.clone()), Expr::mul(a12.clone(), a21.clone())));
    if det.is_zero() {
        return Err(MathError::Domain("2x2 system is singular (determinant = 0).".into()));
    }
    let x1 = simplify(&Expr::div(
        Expr::sub(Expr::mul(b1.clone(), a22), Expr::mul(a12, b2.clone())),
        det.clone(),
    ));
    let x2 = simplify(&Expr::div(
        Expr::sub(Expr::mul(a11, b2), Expr::mul(b1, a21)),
        det,
    ));
    let mut map = HashMap::new();
    map.insert(v1.to_string(), x1);
    map.insert(v2.to_string(), x2);
    Ok(map)
}

/// Solve system of n equations in n variables: exact BigRational linear solver, falling back to damped Newton-Raphson.
pub fn solve_system(
    equations: &[Expr],
    vars: &[String],
    initial_guess: Option<&[f64]>,
) -> MathResult<(HashMap<String, Expr>, Vec<String>)> {
    let n = vars.len();
    if equations.len() != n {
        return Err(MathError::Dimension(format!(
            "Expected {n} equations for {n} variables, got {}.",
            equations.len()
        )));
    }
    let funcs: Vec<Expr> = equations
        .iter()
        .map(|eq| match eq {
            Expr::Rel(_, l, r) => simplify(&Expr::sub((**l).clone(), (**r).clone())),
            other => simplify(other),
        })
        .collect();

    // Check if linear system with rational coefficients
    let mut is_rat_linear = true;
    let mut aug = vec![vec![BigRational::zero(); n + 1]; n];
    'outer: for (i, f) in funcs.iter().enumerate() {
        let mut zero_map = HashMap::new();
        for v in vars {
            zero_map.insert(v.clone(), Expr::zero());
        }
        let c0 = simplify(&f.substitute(&zero_map));
        let Some(r0) = c0.as_rational() else {
            is_rat_linear = false;
            break;
        };
        aug[i][n] = -r0;
        let mut reconstructed = c0;
        for (j, v) in vars.iter().enumerate() {
            let Ok(df) = differentiate(f, v) else {
                is_rat_linear = false;
                break 'outer;
            };
            let Some(rij) = df.as_rational() else {
                is_rat_linear = false;
                break 'outer;
            };
            aug[i][j] = rij.clone();
            reconstructed = simplify(&Expr::add(reconstructed, Expr::mul(df, Expr::sym(v))));
        }
        if !expand(&Expr::sub(f.clone(), reconstructed)).is_zero() {
            is_rat_linear = false;
            break;
        }
    }

    if is_rat_linear {
        let sol_vec = solve_rat_linear_unique(&mut aug)?;
        let mut map = HashMap::new();
        for (v, val) in vars.iter().zip(sol_vec) {
            map.insert(v.clone(), Expr::Rat(val));
        }
        return Ok((map, vec!["Solved linear system exactly via BigRational Gaussian elimination.".into()]));
    }

    // Nonlinear multivariate Newton-Raphson
    let jac = crate::cas::calculus::jacobian(&funcs, vars)?;
    let mut x = initial_guess
        .map(|g| g.to_vec())
        .unwrap_or_else(|| vec![1.0; n]);
    if x.len() != n {
        x.resize(n, 1.0);
    }

    for iter in 0..100 {
        let env: HashMap<String, f64> = vars.iter().cloned().zip(x.iter().copied()).collect();
        let mut fv = Vec::with_capacity(n);
        let mut max_res = 0.0_f64;
        for f in &funcs {
            let val = f.eval_f64(&env)?;
            max_res = max_res.max(val.abs());
            fv.push(val);
        }
        if max_res < 1e-12 {
            let mut map = HashMap::new();
            for (v, &val) in vars.iter().zip(x.iter()) {
                map.insert(v.clone(), Expr::float(val));
            }
            return Ok((
                map,
                vec![format!(
                    "Solved nonlinear system numerically via Newton-Raphson in {iter} iterations (residual {max_res:.2e})."
                )],
            ));
        }
        let mut jmat = nalgebra::DMatrix::zeros(n, n);
        for i in 0..n {
            for j in 0..n {
                jmat[(i, j)] = jac[i][j].eval_f64(&env)?;
            }
        }
        let bvec = nalgebra::DVector::from_iterator(n, fv.iter().map(|v| -v));
        let Some(dx) = jmat.lu().solve(&bvec) else {
            return Err(MathError::Eval("Jacobian became singular during Newton-Raphson.".into()));
        };
        for i in 0..n {
            x[i] += dx[i];
        }
    }
    Err(MathError::Eval("Nonlinear system solver did not converge within 100 iterations; try providing an initial_guess.".into()))
}

/// Numeric root finder: Newton/Brent single root or multi-root interval scan.
pub fn numeric_roots_scan(expr: &Expr, var: &str, lo: f64, hi: f64, samples: usize) -> Vec<f64> {
    let steps = samples.clamp(50, 20_000);
    let dx = (hi - lo) / (steps as f64);
    let mut roots: Vec<f64> = Vec::new();
    let mut prev_x = lo;
    let mut prev_y = expr.eval_at(var, prev_x).ok();

    for i in 1..=steps {
        let cur_x = lo + (i as f64) * dx;
        let cur_y = expr.eval_at(var, cur_x).ok();
        if let (Some(py), Some(cy)) = (prev_y, cur_y)
            && py.is_finite()
            && cy.is_finite()
        {
            if py.abs() < 1e-12 {
                push_unique_root(&mut roots, prev_x);
            } else if py * cy < 0.0
                && let Some(r) = brent_root(expr, var, prev_x, cur_x)
            {
                push_unique_root(&mut roots, r);
            }
        }
        prev_x = cur_x;
        prev_y = cur_y;
    }
    roots
}

fn push_unique_root(roots: &mut Vec<f64>, r: f64) {
    let clean = if r.abs() < 1e-12 { 0.0 } else { r };
    if !roots.iter().any(|&ex| (ex - clean).abs() < 1e-7) {
        roots.push(clean);
    }
}

/// Brent's bracketed root-finding algorithm (superlinear, guaranteed convergence).
pub fn brent_root(expr: &Expr, var: &str, mut a: f64, mut b: f64) -> Option<f64> {
    let mut fa = expr.eval_at(var, a).ok()?;
    let mut fb = expr.eval_at(var, b).ok()?;
    if !fa.is_finite() || !fb.is_finite() || fa * fb > 0.0 {
        return None;
    }
    let mut c = a;
    let mut fc = fa;
    let mut d = b - a;
    let mut e = d;
    for _ in 0..100 {
        if fb * fc > 0.0 {
            c = a;
            fc = fa;
            d = b - a;
            e = d;
        }
        if fc.abs() < fb.abs() {
            a = b;
            b = c;
            c = a;
            fa = fb;
            fb = fc;
            fc = fa;
        }
        let tol = 2.0 * f64::EPSILON * b.abs() + 1e-13;
        let m = 0.5 * (c - b);
        if m.abs() <= tol || fb == 0.0 {
            return Some(b);
        }
        if e.abs() >= tol && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (p, q) = if (a - c).abs() < 1e-15 {
                (2.0 * m * s, 1.0 - s)
            } else {
                let q1 = fa / fc;
                let r1 = fb / fc;
                (
                    s * (2.0 * m * q1 * (q1 - r1) - (b - a) * (r1 - 1.0)),
                    (q1 - 1.0) * (r1 - 1.0) * (s - 1.0),
                )
            };
            let (p, q) = if p > 0.0 { (p, -q) } else { (-p, q) };
            if 2.0 * p < (3.0 * m * q - (tol * q).abs()).min((e * q).abs()) {
                e = d;
                d = p / q;
            } else {
                d = m;
                e = m;
            }
        } else {
            d = m;
            e = m;
        }
        a = b;
        fa = fb;
        b += if d.abs() > tol { d } else if m > 0.0 { tol } else { -tol };
        fb = expr.eval_at(var, b).ok()?;
    }
    Some(b)
}

/// Solve univariate algebraic/rational inequality (e.g. `x^2 - 4 < 0`) returning exact interval notation.
pub fn solve_inequality(expr: &Expr, var: &str) -> MathResult<(String, Vec<String>)> {
    let Expr::Rel(op, lhs, rhs) = expr else {
        return Err(MathError::Parse("Expected an inequality using <, <=, >, or >=.".into()));
    };
    let diff = simplify(&Expr::sub((**lhs).clone(), (**rhs).clone()));
    let (num, den) = as_num_den(&diff);

    // Collect real critical points from num=0 and den=0
    let mut crit: Vec<(f64, bool)> = Vec::new(); // (val, is_pole)
    if let Ok((n_roots, _)) = solve_equation(&num, var) {
        for r in n_roots {
            if let Ok(v) = r.eval_f64(&HashMap::new())
                && v.is_finite()
            {
                crit.push((v, false));
            }
        }
    }
    if !den.is_one()
        && let Ok((d_roots, _)) = solve_equation(&den, var)
    {
        for r in d_roots {
            if let Ok(v) = r.eval_f64(&HashMap::new())
                && v.is_finite()
            {
                crit.push((v, true));
            }
        }
    }
    crit.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut uniq_crit: Vec<(f64, bool)> = Vec::new();
    for (v, is_pole) in crit {
        if let Some(last) = uniq_crit.last_mut()
            && (last.0 - v).abs() < 1e-9
        {
            last.1 |= is_pole;
        } else {
            uniq_crit.push((v, is_pole));
        }
    }

    let inclusive = matches!(op, RelOp::Le | RelOp::Ge);
    let want_gt = matches!(op, RelOp::Gt | RelOp::Ge);

    // Build test intervals
    let mut bounds = vec![f64::NEG_INFINITY];
    for (v, _) in &uniq_crit {
        bounds.push(*v);
    }
    bounds.push(f64::INFINITY);

    let mut intervals: Vec<String> = Vec::new();
    for w in bounds.windows(2) {
        let (l, r) = (w[0], w[1]);
        let test_x = if l.is_infinite() && r.is_infinite() {
            0.0
        } else if l.is_infinite() {
            r - 1.0
        } else if r.is_infinite() {
            l + 1.0
        } else {
            0.5 * (l + r)
        };
        if let Ok(val) = diff.eval_at(var, test_x) {
            let holds = if want_gt { val > 0.0 } else { val < 0.0 };
            if holds {
                let l_pole = uniq_crit.iter().any(|&(v, p)| (v - l).abs() < 1e-9 && p);
                let r_pole = uniq_crit.iter().any(|&(v, p)| (v - r).abs() < 1e-9 && p);
                let lb = if l.is_infinite() || !inclusive || l_pole { "(" } else { "[" };
                let rb = if r.is_infinite() || !inclusive || r_pole { ")" } else { "]" };
                let ls = if l.is_infinite() { "-oo".to_string() } else { crate::cas::expr::format_f64_clean(l) };
                let rs = if r.is_infinite() { "oo".to_string() } else { crate::cas::expr::format_f64_clean(r) };
                intervals.push(format!("{lb}{ls}, {rs}{rb}"));
            }
        }
    }

    // Check isolated boundary points for <= / >=
    if inclusive {
        for &(v, is_pole) in &uniq_crit {
            if !is_pole {
                let vs = crate::cas::expr::format_f64_clean(v);
                if !intervals.iter().any(|iv| iv.contains(&format!("[{vs},")) || iv.contains(&format!(", {vs}]"))) {
                    intervals.push(format!("{{{vs}}}"));
                }
            }
        }
    }

    let notation = if intervals.is_empty() {
        "EmptySet".to_string()
    } else {
        intervals.join(" U ")
    };
    let steps = vec![
        format!("Move all terms to LHS: {} {} 0", to_pretty(&diff), op.symbol()),
        format!("Critical points (roots & poles): {:?}", uniq_crit.iter().map(|(v, _)| *v).collect::<Vec<_>>()),
        format!("Sign-chart solution set: {notation}"),
    ];
    Ok((notation, steps))
}

/// Linear Diophantine equation a*x + b*y = c over Z.
pub fn solve_linear_diophantine(a: &BigInt, b: &BigInt, c: &BigInt) -> MathResult<serde_json::Value> {
    let egcd = a.extended_gcd(b);
    let g = egcd.gcd;
    if g.is_zero() {
        return Ok(serde_json::json!({
            "solvable": c.is_zero(),
            "general_solution": if c.is_zero() { "All integers (x, y) in Z^2" } else { "No integer solutions" }
        }));
    }
    if !(c % &g).is_zero() {
        return Ok(serde_json::json!({
            "solvable": false,
            "gcd": g.to_string(),
            "reason": format!("gcd({a}, {b}) = {g} does not divide {c}.")
        }));
    }
    let scale = c / &g;
    let x0 = egcd.x * &scale;
    let y0 = egcd.y * &scale;
    let step_x = b / &g;
    let step_y = -(a / &g);
    Ok(serde_json::json!({
        "solvable": true,
        "gcd": g.to_string(),
        "particular_solution": {"x0": x0.to_string(), "y0": y0.to_string()},
        "general_solution": {
            "x": format!("{x0} + ({step_x})*t"),
            "y": format!("{y0} + ({step_y})*t"),
            "parameter": "t in Z"
        }
    }))
}

/// Linear congruence a*x ≡ b (mod m).
pub fn solve_linear_congruence(a: &BigInt, b: &BigInt, m: &BigInt) -> MathResult<serde_json::Value> {
    if !m.is_positive() {
        return Err(MathError::Domain("Modulus m must be positive.".into()));
    }
    let egcd = a.extended_gcd(m);
    let g = egcd.gcd;
    if !(b % &g).is_zero() {
        return Ok(serde_json::json!({
            "solvable": false,
            "gcd": g.to_string(),
            "reason": format!("gcd({a}, {m}) = {g} does not divide {b}.")
        }));
    }
    let m_red = m / &g;
    let x0 = ((egcd.x * (b / &g)) % &m_red + &m_red) % &m_red;
    let g_u = g.to_usize().unwrap_or(100).min(100);
    let all_mod_m: Vec<String> = (0..g_u)
        .map(|k| (&x0 + BigInt::from(k) * &m_red).to_string())
        .collect();
    Ok(serde_json::json!({
        "solvable": true,
        "solution_count_mod_m": g.to_string(),
        "base_solution": format!("x ≡ {x0} (mod {m_red})"),
        "solutions_mod_m": all_mod_m,
    }))
}
