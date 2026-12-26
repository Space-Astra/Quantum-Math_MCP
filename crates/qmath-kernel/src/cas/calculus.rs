//! Symbolic Calculus Engine:
//! - Exact symbolic differentiation (with step-by-step rules, partial, n-th, implicit)
//! - Vector calculus (gradient, Jacobian, Hessian, divergence, curl, Laplacian, directional derivative)
//! - Symbolic integration (linearity, power, rational partial fractions, u-substitution, IBP, trig/exp/log table, definite FTC)
//! - Taylor / Maclaurin series expansion
//! - Symbolic limits (direct, algebraic cancellation, iterated L'Hôpital, infinity asymptotics)
//! - Symbolic sums & products (Faulhaber, geometric, p-series, direct finite)
//! - Symbolic 1st- & 2nd-order ODE solver (separable, linear 1st order, constant-coeff 2nd order + ICs)

use std::collections::HashMap;

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, Zero};

use crate::cas::expr::{Expr, MathConst};
use crate::cas::format::to_pretty;
use crate::cas::simplify::{Poly, apart, cancel, expand, simplify};
use crate::safety::{MAX_SERIES_ORDER, MathError, MathResult};

/// Symbolic derivative d(expr)/d(var).
pub fn differentiate(expr: &Expr, var: &str) -> MathResult<Expr> {
    let (d, _) = differentiate_impl(&simplify(expr), var, false)?;
    Ok(simplify(&d))
}

/// Symbolic n-th derivative.
pub fn differentiate_n(expr: &Expr, var: &str, order: usize) -> MathResult<Expr> {
    if order > 20 {
        return Err(MathError::Safety("Symbolic derivative order capped at 20.".into()));
    }
    let mut cur = simplify(expr);
    for _ in 0..order {
        cur = differentiate(&cur, var)?;
    }
    Ok(cur)
}

/// Symbolic differentiation with human-readable rule steps.
pub fn differentiate_with_steps(expr: &Expr, var: &str) -> MathResult<(Expr, Vec<String>)> {
    let s = simplify(expr);
    let (raw_d, mut steps) = differentiate_impl(&s, var, true)?;
    let final_d = simplify(&raw_d);
    steps.push(format!("Simplified derivative: d/d{var}({}) = {}", to_pretty(&s), to_pretty(&final_d)));
    Ok((final_d, steps))
}

fn differentiate_impl(expr: &Expr, var: &str, trace: bool) -> MathResult<(Expr, Vec<String>)> {
    let mut steps = Vec::new();
    if !expr.contains_var(var) {
        if trace {
            steps.push(format!("Constant rule: d/d{var}({}) = 0", to_pretty(expr)));
        }
        return Ok((Expr::zero(), steps));
    }

    match expr {
        Expr::Sym(s) if s == var => {
            if trace {
                steps.push(format!("Identity rule: d/d{var}({var}) = 1"));
            }
            Ok((Expr::one(), steps))
        }
        Expr::Add(terms) => {
            if trace {
                steps.push(format!("Sum rule across {} terms", terms.len()));
            }
            let mut dterms = Vec::with_capacity(terms.len());
            for t in terms {
                let (dt, ts) = differentiate_impl(t, var, trace)?;
                if trace {
                    steps.extend(ts);
                }
                dterms.push(dt);
            }
            Ok((simplify(&Expr::Add(dterms)), steps))
        }
        Expr::Mul(factors) => {
            if factors.is_empty() {
                return Ok((Expr::zero(), steps));
            }
            // Pull out constant factors cleanly
            let (consts, vars): (Vec<Expr>, Vec<Expr>) =
                factors.iter().cloned().partition(|f| !f.contains_var(var));
            if vars.len() == 1 {
                let (dv, vs) = differentiate_impl(&vars[0], var, trace)?;
                if trace {
                    steps.push(format!("Constant multiple rule with factor {}", to_pretty(&simplify(&Expr::Mul(consts.clone())))));
                    steps.extend(vs);
                }
                let mut res = consts;
                res.push(dv);
                return Ok((simplify(&Expr::Mul(res)), steps));
            }
            // Product rule: sum_i (f_i' * prod_{j!=i} f_j)
            if trace {
                steps.push(format!("Product rule across {} variable factors", vars.len()));
            }
            let mut sum_terms = Vec::new();
            for i in 0..vars.len() {
                let (dfi, fs) = differentiate_impl(&vars[i], var, trace)?;
                if trace {
                    steps.extend(fs);
                }
                let mut prod = consts.clone();
                prod.push(dfi);
                for (j, vj) in vars.iter().enumerate() {
                    if j != i {
                        prod.push(vj.clone());
                    }
                }
                sum_terms.push(simplify(&Expr::Mul(prod)));
            }
            Ok((simplify(&Expr::Add(sum_terms)), steps))
        }
        Expr::Pow(base, exp) => {
            let b_has = base.contains_var(var);
            let e_has = exp.contains_var(var);
            if b_has && !e_has {
                // Power + chain rule: n * u^(n-1) * u'
                let (du, us) = differentiate_impl(base, var, trace)?;
                if trace {
                    steps.push(format!("Power & chain rule on ({})^({})", to_pretty(base), to_pretty(exp)));
                    steps.extend(us);
                }
                let res = Expr::Mul(vec![
                    (**exp).clone(),
                    Expr::pow((**base).clone(), simplify(&Expr::sub((**exp).clone(), Expr::one()))),
                    du,
                ]);
                Ok((simplify(&res), steps))
            } else if !b_has && e_has {
                // Exponential rule: a^v * ln(a) * v'
                let (dv, vs) = differentiate_impl(exp, var, trace)?;
                if trace {
                    steps.push(format!("Exponential rule on ({})^({})", to_pretty(base), to_pretty(exp)));
                    steps.extend(vs);
                }
                let ln_b = if matches!(base.as_ref(), Expr::Const(MathConst::E)) {
                    Expr::one()
                } else {
                    Expr::call("ln", vec![(**base).clone()])
                };
                let res = Expr::Mul(vec![expr.clone(), ln_b, dv]);
                Ok((simplify(&res), steps))
            } else {
                // Generalized logarithmic differentiation: f^g * (g' * ln(f) + g * f' / f)
                let (df, dfs) = differentiate_impl(base, var, trace)?;
                let (dg, dgs) = differentiate_impl(exp, var, trace)?;
                if trace {
                    steps.push("Logarithmic differentiation rule for f(x)^g(x)".into());
                    steps.extend(dfs);
                    steps.extend(dgs);
                }
                let inner = Expr::add(
                    Expr::mul(dg, Expr::call("ln", vec![(**base).clone()])),
                    Expr::div(Expr::mul((**exp).clone(), df), (**base).clone()),
                );
                Ok((simplify(&Expr::mul(expr.clone(), inner)), steps))
            }
        }
        Expr::Call(name, args) if args.len() == 1 => {
            let u = &args[0];
            let (du, us) = differentiate_impl(u, var, trace)?;
            let outer = match name.as_str() {
                "sin" => Expr::call("cos", vec![u.clone()]),
                "cos" => Expr::neg(Expr::call("sin", vec![u.clone()])),
                "tan" => Expr::pow(Expr::call("cos", vec![u.clone()]), Expr::int(-2)),
                "cot" => Expr::neg(Expr::pow(Expr::call("sin", vec![u.clone()]), Expr::int(-2))),
                "sec" => Expr::mul(Expr::call("sec", vec![u.clone()]), Expr::call("tan", vec![u.clone()])),
                "csc" => Expr::neg(Expr::mul(
                    Expr::call("csc", vec![u.clone()]),
                    Expr::call("cot", vec![u.clone()]),
                )),
                "asin" => Expr::pow(
                    Expr::sub(Expr::one(), Expr::pow(u.clone(), Expr::int(2))),
                    Expr::rat(-1, 2),
                ),
                "acos" => Expr::neg(Expr::pow(
                    Expr::sub(Expr::one(), Expr::pow(u.clone(), Expr::int(2))),
                    Expr::rat(-1, 2),
                )),
                "atan" => Expr::pow(Expr::add(Expr::one(), Expr::pow(u.clone(), Expr::int(2))), Expr::int(-1)),
                "sinh" => Expr::call("cosh", vec![u.clone()]),
                "cosh" => Expr::call("sinh", vec![u.clone()]),
                "tanh" => Expr::pow(Expr::call("cosh", vec![u.clone()]), Expr::int(-2)),
                "asinh" => Expr::pow(
                    Expr::add(Expr::pow(u.clone(), Expr::int(2)), Expr::one()),
                    Expr::rat(-1, 2),
                ),
                "acosh" => Expr::pow(
                    Expr::sub(Expr::pow(u.clone(), Expr::int(2)), Expr::one()),
                    Expr::rat(-1, 2),
                ),
                "atanh" => Expr::pow(
                    Expr::sub(Expr::one(), Expr::pow(u.clone(), Expr::int(2))),
                    Expr::int(-1),
                ),
                "exp" => Expr::pow(Expr::Const(MathConst::E), u.clone()),
                "ln" | "log" => Expr::pow(u.clone(), Expr::int(-1)),
                "log10" => Expr::div(Expr::one(), Expr::mul(u.clone(), Expr::call("ln", vec![Expr::int(10)]))),
                "log2" => Expr::div(Expr::one(), Expr::mul(u.clone(), Expr::call("ln", vec![Expr::int(2)]))),
                "sqrt" => Expr::mul(Expr::rat(1, 2), Expr::pow(u.clone(), Expr::rat(-1, 2))),
                "abs" => Expr::div(u.clone(), Expr::call("abs", vec![u.clone()])),
                "erf" => Expr::mul(
                    Expr::div(Expr::int(2), Expr::sqrt(Expr::Const(MathConst::Pi))),
                    Expr::pow(Expr::Const(MathConst::E), Expr::neg(Expr::pow(u.clone(), Expr::int(2)))),
                ),
                "erfc" => Expr::neg(Expr::mul(
                    Expr::div(Expr::int(2), Expr::sqrt(Expr::Const(MathConst::Pi))),
                    Expr::pow(Expr::Const(MathConst::E), Expr::neg(Expr::pow(u.clone(), Expr::int(2)))),
                )),
                "lambertw" => {
                    // dW/du = W(u) / (u * (1 + W(u)))
                    let w = Expr::call("lambertw", vec![u.clone()]);
                    Expr::div(w.clone(), Expr::mul(u.clone(), Expr::add(Expr::one(), w)))
                }
                other => {
                    return Err(MathError::Unsupported(format!(
                        "Symbolic derivative not implemented for function '{other}'."
                    )));
                }
            };
            if trace {
                steps.push(format!("Chain rule on {name}({})", to_pretty(u)));
                steps.extend(us);
            }
            Ok((simplify(&Expr::mul(outer, du)), steps))
        }
        _ => Err(MathError::Unsupported(format!(
            "Cannot differentiate expression: {}",
            to_pretty(expr)
        ))),
    }
}

/// Implicit differentiation dy/dx for F(x, y) = 0 -> - (dF/dx) / (dF/dy).
pub fn implicit_diff(equation: &Expr, x: &str, y: &str) -> MathResult<Expr> {
    let f = match equation {
        Expr::Rel(_, l, r) => simplify(&Expr::sub((**l).clone(), (**r).clone())),
        other => simplify(other),
    };
    let df_dx = differentiate(&f, x)?;
    let df_dy = differentiate(&f, y)?;
    if df_dy.is_zero() {
        return Err(MathError::Domain(format!("dF/d{y} is identically zero; cannot solve implicitly.")));
    }
    Ok(cancel(&simplify(&Expr::neg(Expr::div(df_dx, df_dy))), None))
}

/// Gradient vector [df/dx_1, ..., df/dx_n].
pub fn gradient(expr: &Expr, vars: &[String]) -> MathResult<Vec<Expr>> {
    vars.iter().map(|v| differentiate(expr, v)).collect()
}

/// Jacobian matrix J_{i,j} = d(f_i)/d(x_j).
pub fn jacobian(funcs: &[Expr], vars: &[String]) -> MathResult<Vec<Vec<Expr>>> {
    let mut rows = Vec::with_capacity(funcs.len());
    for f in funcs {
        let mut row = Vec::with_capacity(vars.len());
        for v in vars {
            row.push(differentiate(f, v)?);
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Hessian matrix H_{i,j} = d^2(f)/(dx_i dx_j).
pub fn hessian(expr: &Expr, vars: &[String]) -> MathResult<Vec<Vec<Expr>>> {
    let grad = gradient(expr, vars)?;
    jacobian(&grad, vars)
}

/// Divergence div(F) = sum d(F_i)/d(x_i).
pub fn divergence(field: &[Expr], vars: &[String]) -> MathResult<Expr> {
    if field.len() != vars.len() {
        return Err(MathError::Dimension("Vector field and variable list must have same length.".into()));
    }
    let mut terms = Vec::new();
    for (f, v) in field.iter().zip(vars.iter()) {
        terms.push(differentiate(f, v)?);
    }
    Ok(simplify(&Expr::Add(terms)))
}

/// 3D Curl of vector field [Fx, Fy, Fz] w.r.t [x, y, z].
pub fn curl(field: &[Expr], vars: &[String]) -> MathResult<Vec<Expr>> {
    if field.len() != 3 || vars.len() != 3 {
        return Err(MathError::Dimension("Curl requires a 3D vector field and 3 variables.".into()));
    }
    let cx = simplify(&Expr::sub(
        differentiate(&field[2], &vars[1])?,
        differentiate(&field[1], &vars[2])?,
    ));
    let cy = simplify(&Expr::sub(
        differentiate(&field[0], &vars[2])?,
        differentiate(&field[2], &vars[0])?,
    ));
    let cz = simplify(&Expr::sub(
        differentiate(&field[1], &vars[0])?,
        differentiate(&field[0], &vars[1])?,
    ));
    Ok(vec![cx, cy, cz])
}

/// Laplacian sum d^2(f)/d(x_i)^2.
pub fn laplacian(expr: &Expr, vars: &[String]) -> MathResult<Expr> {
    let mut terms = Vec::new();
    for v in vars {
        terms.push(differentiate_n(expr, v, 2)?);
    }
    Ok(simplify(&Expr::Add(terms)))
}

// ============================================================================
// Symbolic Integration Engine
// ============================================================================

/// Symbolic indefinite integral ∫ expr d(var) (without + C).
pub fn integrate(expr: &Expr, var: &str) -> MathResult<Expr> {
    let s = simplify(expr);
    if let Some(res) = integrate_try(&s, var, 0) {
        return Ok(simplify(&res));
    }
    // Try expanding polynomial/trig products first
    let exp = expand(&s);
    if exp != s
        && let Some(res) = integrate_try(&exp, var, 0)
    {
        return Ok(simplify(&res));
    }
    // Try partial fraction decomposition for rational functions
    if let Ok(pf) = apart(&s, var)
        && pf != s
        && let Some(res) = integrate_try(&pf, var, 0)
    {
        return Ok(simplify(&res));
    }
    Err(MathError::Unsupported(format!(
        "No elementary closed-form antiderivative found for '{}' w.r.t. '{}'. Use numerical integration (calculus_integrate operation='numeric') for high-precision definite value.",
        to_pretty(&s),
        var
    )))
}

fn integrate_try(expr: &Expr, var: &str, depth: usize) -> Option<Expr> {
    if depth > 4 {
        return None;
    }
    let e = simplify(expr);

    // 1. Constant w.r.t var
    if !e.contains_var(var) {
        return Some(simplify(&Expr::mul(e, Expr::sym(var))));
    }

    // 2. Linearity over sums
    if let Expr::Add(terms) = &e {
        let mut integrated = Vec::with_capacity(terms.len());
        for t in terms {
            integrated.push(integrate_try(t, var, depth + 1)?);
        }
        return Some(simplify(&Expr::Add(integrated)));
    }

    // 3. Pull out constant factors
    if let Expr::Mul(factors) = &e {
        let (consts, vars): (Vec<Expr>, Vec<Expr>) =
            factors.iter().cloned().partition(|f| !f.contains_var(var));
        if !consts.is_empty() {
            let v_expr = if vars.len() == 1 {
                vars.into_iter().next().unwrap()
            } else {
                simplify(&Expr::Mul(vars))
            };
            let iv = integrate_try(&v_expr, var, depth + 1)?;
            let mut out = consts;
            out.push(iv);
            return Some(simplify(&Expr::Mul(out)));
        }
    }

    // 4. Direct variable x -> x^2 / 2
    if matches!(&e, Expr::Sym(s) if s == var) {
        return Some(simplify(&Expr::mul(Expr::rat(1, 2), Expr::pow(Expr::sym(var), Expr::int(2)))));
    }

    // 5. Powers of linear expressions & exponentials
    if let Expr::Pow(base, exp) = &e {
        // (a*x + b)^n where n is constant
        if !exp.contains_var(var)
            && let Some((a, _b)) = as_linear(base, var)
        {
            if exp.is_neg_one() {
                return Some(simplify(&Expr::div(
                    Expr::call("ln", vec![Expr::call("abs", vec![(**base).clone()])]),
                    a,
                )));
            }
            let np1 = simplify(&Expr::add((**exp).clone(), Expr::one()));
            if !np1.is_zero() {
                return Some(simplify(&Expr::div(
                    Expr::pow((**base).clone(), np1.clone()),
                    Expr::mul(a, np1),
                )));
            }
        }
        // c^(a*x + b)
        if !base.contains_var(var)
            && let Some((a, _b)) = as_linear(exp, var)
        {
            let ln_c = if matches!(base.as_ref(), Expr::Const(MathConst::E)) {
                Expr::one()
            } else {
                Expr::call("ln", vec![(**base).clone()])
            };
            return Some(simplify(&Expr::div(e.clone(), Expr::mul(a, ln_c))));
        }
        // 1 / (a*x^2 + b*x + c) -> arctan or partial fractions
        if exp.is_neg_one()
            && let Some(res) = integrate_inv_quadratic(base, var)
        {
            return Some(res);
        }
        // 1 / sqrt(a^2 - x^2) -> asin(x/a), 1/sqrt(x^2 + a^2) -> asinh(x/a)
        if *exp == Box::new(Expr::rat(-1, 2))
            && let Some(res) = integrate_inv_sqrt_quad(base, var)
        {
            return Some(res);
        }
        // sin(a*x+b)^2 or cos(a*x+b)^2
        if exp.as_i64() == Some(2)
            && let Expr::Call(fname, args) = base.as_ref()
            && args.len() == 1
            && let Some((a, _)) = as_linear(&args[0], var)
        {
            let u = &args[0];
            if fname == "sin" {
                // (u/2 - sin(2u)/4) / a
                let two_u = simplify(&Expr::mul(Expr::int(2), u.clone()));
                return Some(simplify(&Expr::div(
                    Expr::sub(
                        Expr::mul(Expr::rat(1, 2), u.clone()),
                        Expr::mul(Expr::rat(1, 4), Expr::call("sin", vec![two_u])),
                    ),
                    a,
                )));
            }
            if fname == "cos" {
                let two_u = simplify(&Expr::mul(Expr::int(2), u.clone()));
                return Some(simplify(&Expr::div(
                    Expr::add(
                        Expr::mul(Expr::rat(1, 2), u.clone()),
                        Expr::mul(Expr::rat(1, 4), Expr::call("sin", vec![two_u])),
                    ),
                    a,
                )));
            }
        }
        // sec^2(a*x+b) = cos(u)^(-2) -> tan(u)/a, sin(u)^(-2) -> -cot(u)/a
        if exp.as_i64() == Some(-2)
            && let Expr::Call(fname, args) = base.as_ref()
            && args.len() == 1
            && let Some((a, _)) = as_linear(&args[0], var)
        {
            if fname == "cos" {
                return Some(simplify(&Expr::div(Expr::call("tan", args.clone()), a)));
            }
            if fname == "sin" {
                return Some(simplify(&Expr::neg(Expr::div(Expr::call("cot", args.clone()), a))));
            }
            if fname == "cosh" {
                return Some(simplify(&Expr::div(Expr::call("tanh", args.clone()), a)));
            }
        }
    }

    // 6. Standard elementary functions of linear argument u = a*x + b
    if let Expr::Call(name, args) = &e
        && args.len() == 1
        && let Some((a, _)) = as_linear(&args[0], var)
    {
        let u = &args[0];
        let prim = match name.as_str() {
            "sin" => Some(Expr::neg(Expr::call("cos", vec![u.clone()]))),
            "cos" => Some(Expr::call("sin", vec![u.clone()])),
            "tan" => Some(Expr::neg(Expr::call("ln", vec![Expr::call("abs", vec![Expr::call("cos", vec![u.clone()])])]))),
            "cot" => Some(Expr::call("ln", vec![Expr::call("abs", vec![Expr::call("sin", vec![u.clone()])])])),
            "sec" => Some(Expr::call(
                "ln",
                vec![Expr::call("abs", vec![Expr::add(
                    Expr::call("sec", vec![u.clone()]),
                    Expr::call("tan", vec![u.clone()]),
                )])],
            )),
            "sinh" => Some(Expr::call("cosh", vec![u.clone()])),
            "cosh" => Some(Expr::call("sinh", vec![u.clone()])),
            "tanh" => Some(Expr::call("ln", vec![Expr::call("cosh", vec![u.clone()])])),
            "ln" | "log" => Some(Expr::sub(Expr::mul(u.clone(), Expr::call("ln", vec![u.clone()])), u.clone())),
            "atan" => Some(Expr::sub(
                Expr::mul(u.clone(), Expr::call("atan", vec![u.clone()])),
                Expr::mul(Expr::rat(1, 2), Expr::call("ln", vec![Expr::add(Expr::one(), Expr::pow(u.clone(), Expr::int(2)))])),
            )),
            "asin" => Some(Expr::add(
                Expr::mul(u.clone(), Expr::call("asin", vec![u.clone()])),
                Expr::sqrt(Expr::sub(Expr::one(), Expr::pow(u.clone(), Expr::int(2)))),
            )),
            "acos" => Some(Expr::sub(
                Expr::mul(u.clone(), Expr::call("acos", vec![u.clone()])),
                Expr::sqrt(Expr::sub(Expr::one(), Expr::pow(u.clone(), Expr::int(2)))),
            )),
            _ => None,
        };
        if let Some(p) = prim {
            return Some(simplify(&Expr::div(p, a)));
        }
    }

    // 7. Integration by parts for polynomial * exp/sin/cos/ln and exp * sin/cos
    if let Some(ibp) = integrate_by_parts(&e, var, depth) {
        return Some(ibp);
    }

    // 8. Automatic u-substitution over candidate subexpressions
    if let Some(usub) = integrate_u_sub(&e, var, depth) {
        return Some(usub);
    }

    // 9. Rational functions P(x)/Q(x) via partial fractions
    if let Ok(pf) = apart(&e, var)
        && pf != e
    {
        return integrate_try(&pf, var, depth + 1);
    }

    None
}

/// Check if expr = a*var + b (with a != 0, a and b free of var).
pub fn as_linear(expr: &Expr, var: &str) -> Option<(Expr, Expr)> {
    let e = expand(expr);
    let d1 = differentiate(&e, var).ok()?;
    if d1.is_zero() || d1.contains_var(var) {
        return None;
    }
    let b = simplify(&e.subs_one(var, &Expr::zero()));
    Some((d1, b))
}

fn integrate_inv_quadratic(denom: &Expr, var: &str) -> Option<Expr> {
    let poly = Poly::from_expr(denom, var)?;
    if poly.degree() != 2 {
        return None;
    }
    let c = poly.coeffs[0].clone();
    let b = poly.coeffs[1].clone();
    let a = poly.coeffs[2].clone();
    let four = BigRational::from_integer(4.into());
    let two = BigRational::from_integer(2.into());
    let disc = &b * &b - &four * &a * &c; // b^2 - 4ac
    if disc.is_negative() {
        // Irreducible quadratic: 1/(a*((x + b/2a)^2 + k^2)) = 1/(a*k) * atan((x + b/2a)/k)
        // where k = sqrt(4ac - b^2) / (2|a|)
        let pos_d = -disc;
        let sqrt_d = simplify(&Expr::sqrt(Expr::Rat(pos_d)));
        let num_arg = simplify(&Expr::add(
            Expr::mul(Expr::Rat(&two * &a), Expr::sym(var)),
            Expr::Rat(b),
        ));
        let atan_term = Expr::call("atan", vec![simplify(&Expr::div(num_arg, sqrt_d.clone()))]);
        return Some(simplify(&Expr::div(
            Expr::mul(Expr::int(2), atan_term),
            sqrt_d,
        )));
    }
    None
}

fn integrate_inv_sqrt_quad(inner: &Expr, var: &str) -> Option<Expr> {
    let poly = Poly::from_expr(inner, var)?;
    if poly.degree() != 2 || !poly.coeffs[1].is_zero() {
        return None;
    }
    let c = &poly.coeffs[0];
    let a = &poly.coeffs[2];
    if a.is_negative() && c.is_positive() {
        // 1 / sqrt(c - |a|*x^2) = 1/sqrt(|a|) * asin(sqrt(|a|/c) * x)
        let abs_a = -a;
        let sqrt_a = simplify(&Expr::sqrt(Expr::Rat(abs_a.clone())));
        let sqrt_c = simplify(&Expr::sqrt(Expr::Rat(c.clone())));
        return Some(simplify(&Expr::div(
            Expr::call("asin", vec![simplify(&Expr::div(Expr::mul(sqrt_a.clone(), Expr::sym(var)), sqrt_c))]),
            sqrt_a,
        )));
    }
    if a.is_positive() && c.is_positive() {
        let sqrt_a = simplify(&Expr::sqrt(Expr::Rat(a.clone())));
        let sqrt_c = simplify(&Expr::sqrt(Expr::Rat(c.clone())));
        return Some(simplify(&Expr::div(
            Expr::call("asinh", vec![simplify(&Expr::div(Expr::mul(sqrt_a.clone(), Expr::sym(var)), sqrt_c))]),
            sqrt_a,
        )));
    }
    None
}

fn integrate_by_parts(expr: &Expr, var: &str, depth: usize) -> Option<Expr> {
    let Expr::Mul(factors) = expr else {
        return None;
    };
    if factors.len() < 2 {
        return None;
    }
    // Case A: e^(a*x+b) * sin(c*x+d) or cos(c*x+d)
    if factors.len() == 2 {
        let try_exp_trig = |f1: &Expr, f2: &Expr| -> Option<Expr> {
            if let Expr::Pow(base, exp_arg) = f1
                && matches!(base.as_ref(), Expr::Const(MathConst::E))
                && let Some((a, _)) = as_linear(exp_arg, var)
                && let Expr::Call(tname, targs) = f2
                && targs.len() == 1
                && (tname == "sin" || tname == "cos")
                && let Some((c, _)) = as_linear(&targs[0], var)
            {
                let u = &targs[0];
                let denom = simplify(&Expr::add(
                    Expr::pow(a.clone(), Expr::int(2)),
                    Expr::pow(c.clone(), Expr::int(2)),
                ));
                let comb = if tname == "sin" {
                    Expr::sub(
                        Expr::mul(a, Expr::call("sin", vec![u.clone()])),
                        Expr::mul(c, Expr::call("cos", vec![u.clone()])),
                    )
                } else {
                    Expr::add(
                        Expr::mul(a, Expr::call("cos", vec![u.clone()])),
                        Expr::mul(c, Expr::call("sin", vec![u.clone()])),
                    )
                };
                return Some(simplify(&Expr::div(Expr::mul(f1.clone(), comb), denom)));
            }
            None
        };
        if let Some(r) = try_exp_trig(&factors[0], &factors[1]) {
            return Some(r);
        }
        if let Some(r) = try_exp_trig(&factors[1], &factors[0]) {
            return Some(r);
        }
    }

    // Case B: x^n * ln(x)
    if factors.len() == 2 {
        let try_x_ln = |f1: &Expr, f2: &Expr| -> Option<Expr> {
            if let Expr::Call(name, args) = f2
                && (name == "ln" || name == "log")
                && args.len() == 1
                && args[0] == Expr::sym(var)
            {
                let n = if f1 == &Expr::sym(var) {
                    Some(BigRational::one())
                } else if let Expr::Pow(b, e) = f1
                    && b.as_ref() == &Expr::sym(var)
                {
                    e.as_rational().cloned()
                } else {
                    None
                }?;
                if n != BigRational::from_integer((-1).into()) {
                    let np1 = &n + BigRational::one();
                    let x_np1 = Expr::pow(Expr::sym(var), Expr::Rat(np1.clone()));
                    return Some(simplify(&Expr::mul(
                        x_np1,
                        Expr::sub(
                            Expr::div(Expr::call("ln", vec![Expr::sym(var)]), Expr::Rat(np1.clone())),
                            Expr::Rat((&np1 * &np1).recip()),
                        ),
                    )));
                }
            }
            None
        };
        if let Some(r) = try_x_ln(&factors[0], &factors[1]) {
            return Some(r);
        }
        if let Some(r) = try_x_ln(&factors[1], &factors[0]) {
            return Some(r);
        }
    }

    // Case C: polynomial(x) * dv where dv is integrable (e.g. x^n * exp(a*x), x^n * sin(a*x), x^n * cos(a*x))
    let (polys, others): (Vec<Expr>, Vec<Expr>) = factors
        .iter()
        .cloned()
        .partition(|f| Poly::from_expr(f, var).is_some_and(|p| p.degree() >= 1 && p.degree() <= 6));
    if !polys.is_empty() && !others.is_empty() {
        let u = simplify(&Expr::Mul(polys));
        let dv = simplify(&Expr::Mul(others));
        // Only apply tabular IBP when dv is a simple elementary function (exp/sin/cos/sinh/cosh)
        let dv_ok = matches!(
            &dv,
            Expr::Pow(b, _) if matches!(b.as_ref(), Expr::Const(MathConst::E))
        ) || matches!(&dv, Expr::Call(n, _) if matches!(n.as_str(), "sin" | "cos" | "sinh" | "cosh"));
        if dv_ok {
            let v = integrate_try(&dv, var, depth + 1)?;
            let du = differentiate(&u, var).ok()?;
            let rem = simplify(&Expr::mul(v.clone(), du));
            let int_rem = integrate_try(&rem, var, depth + 1)?;
            return Some(simplify(&Expr::sub(Expr::mul(u, v), int_rem)));
        }
    }
    None
}

fn integrate_u_sub(expr: &Expr, var: &str, depth: usize) -> Option<Expr> {
    if depth >= 2 {
        return None;
    }
    let mut candidates = Vec::new();
    collect_sub_candidates(expr, var, &mut candidates);
    let u_sym = "__u_sub__";

    for cand in candidates {
        if cand == Expr::sym(var) || !cand.contains_var(var) {
            continue;
        }
        let Ok(du) = differentiate(&cand, var) else {
            continue;
        };
        if du.is_zero() {
            continue;
        }
        // Check if expr / du rewritten in terms of u = cand has no remaining `var`
        let quotient = cancel(&simplify(&Expr::div(expr.clone(), du)), Some(var));
        let replaced = replace_subexpr(&quotient, &cand, &Expr::sym(u_sym));
        let simplified = simplify(&replaced);
        if !simplified.contains_var(var)
            && let Some(antideriv_u) = integrate_try(&simplified, u_sym, depth + 1)
        {
            return Some(simplify(&antideriv_u.subs_one(u_sym, &cand)));
        }
    }
    None
}

fn collect_sub_candidates(expr: &Expr, var: &str, out: &mut Vec<Expr>) {
    match expr {
        Expr::Call(_, args) => {
            for a in args {
                if a.contains_var(var) && !out.contains(a) {
                    out.push(a.clone());
                }
                collect_sub_candidates(a, var, out);
            }
            if !out.contains(expr) {
                out.push(expr.clone());
            }
        }
        Expr::Pow(b, e) => {
            if b.contains_var(var) && !out.contains(b.as_ref()) {
                out.push((**b).clone());
            }
            if e.contains_var(var) && !out.contains(e.as_ref()) {
                out.push((**e).clone());
            }
            collect_sub_candidates(b, var, out);
            collect_sub_candidates(e, var, out);
        }
        Expr::Mul(fs) | Expr::Add(fs) => {
            for f in fs {
                collect_sub_candidates(f, var, out);
            }
        }
        _ => {}
    }
}

fn replace_subexpr(expr: &Expr, target: &Expr, repl: &Expr) -> Expr {
    if expr == target {
        return repl.clone();
    }
    match expr {
        Expr::Add(xs) => Expr::Add(xs.iter().map(|x| replace_subexpr(x, target, repl)).collect()),
        Expr::Mul(xs) => Expr::Mul(xs.iter().map(|x| replace_subexpr(x, target, repl)).collect()),
        Expr::Pow(b, e) => Expr::Pow(
            Box::new(replace_subexpr(b, target, repl)),
            Box::new(replace_subexpr(e, target, repl)),
        ),
        Expr::Call(n, args) => Expr::Call(
            n.clone(),
            args.iter().map(|a| replace_subexpr(a, target, repl)).collect(),
        ),
        _ => expr.clone(),
    }
}

/// Definite integral ∫_a^b f(x) dx: checks famous improper integrals, then FTC via symbolic antiderivative,
/// and falls back cleanly if needed.
pub fn definite_integrate(expr: &Expr, var: &str, lower: &Expr, upper: &Expr) -> MathResult<Expr> {
    let s = simplify(expr);
    let lo = simplify(lower);
    let hi = simplify(upper);

    // Famous exact improper integrals (Wolfram-style!)
    if let Some(special) = match_famous_definite(&s, var, &lo, &hi) {
        return Ok(simplify(&special));
    }

    // Standard FTC: F(hi) - F(lo) using limits for infinite/singular endpoints
    let anti = integrate(&s, var)?;
    let f_hi = eval_endpoint(&anti, var, &hi, -1)?;
    let f_lo = eval_endpoint(&anti, var, &lo, 1)?;
    Ok(simplify(&Expr::sub(f_hi, f_lo)))
}

fn eval_endpoint(expr: &Expr, var: &str, pt: &Expr, dir: i8) -> MathResult<Expr> {
    if matches!(pt, Expr::Const(MathConst::Infinity) | Expr::Const(MathConst::NegInfinity)) {
        return limit(expr, var, pt, dir);
    }
    let sub = simplify(&expr.subs_one(var, pt));
    // Check if substitution produced indeterminate/division by zero
    if sub.try_approx_string().is_none() && sub.is_constant() {
        return limit(expr, var, pt, dir);
    }
    Ok(sub)
}

fn match_famous_definite(expr: &Expr, var: &str, lo: &Expr, hi: &Expr) -> Option<Expr> {
    let is_neg_oo = matches!(lo, Expr::Const(MathConst::NegInfinity));
    let is_pos_oo = matches!(hi, Expr::Const(MathConst::Infinity));
    let is_zero_lo = lo.is_zero();

    // Gaussian integral: e^(-a*x^2) on (-oo, oo) = sqrt(pi/a), on (0, oo) = sqrt(pi/a)/2
    if let Expr::Pow(base, exp) = expr
        && matches!(base.as_ref(), Expr::Const(MathConst::E))
        && let Some(a) = extract_neg_quad_coeff(exp, var)
    {
        let full = Expr::sqrt(Expr::div(Expr::Const(MathConst::Pi), a));
        if is_neg_oo && is_pos_oo {
            return Some(full);
        }
        if is_zero_lo && is_pos_oo {
            return Some(Expr::div(full, Expr::int(2)));
        }
    }

    // Gamma-type integral: x^n * e^(-a*x) on (0, oo) = n! / a^(n+1)
    if is_zero_lo && is_pos_oo
        && let Expr::Mul(fs) = expr
        && fs.len() == 2
    {
        let check = |p_part: &Expr, e_part: &Expr| -> Option<Expr> {
            if let Expr::Pow(base, exp_e) = e_part
                && matches!(base.as_ref(), Expr::Const(MathConst::E))
                && let Some((neg_a, b)) = as_linear(exp_e, var)
                && b.is_zero()
            {
                let a = simplify(&Expr::neg(neg_a));
                let n_opt = if p_part == &Expr::sym(var) {
                    Some(1i64)
                } else if let Expr::Pow(pb, pe) = p_part
                    && pb.as_ref() == &Expr::sym(var)
                {
                    pe.as_i64()
                } else {
                    None
                };
                if let Some(n) = n_opt
                    && (0..=50).contains(&n)
                {
                    return Some(Expr::div(
                        Expr::call("factorial", vec![Expr::int(n)]),
                        Expr::pow(a, Expr::int(n + 1)),
                    ));
                }
            }
            None
        };
        if let Some(r) = check(&fs[0], &fs[1]) {
            return Some(r);
        }
        if let Some(r) = check(&fs[1], &fs[0]) {
            return Some(r);
        }
    }

    // Dirichlet integral: sin(x)/x on (0, oo) = pi/2, on (-oo, oo) = pi
    if let Expr::Mul(fs) = expr
        && fs.len() == 2
    {
        let is_sinx = |e: &Expr| matches!(e, Expr::Call(n, a) if n == "sin" && a.len() == 1 && a[0] == Expr::sym(var));
        let is_invx = |e: &Expr| matches!(e, Expr::Pow(b, p) if b.as_ref() == &Expr::sym(var) && p.is_neg_one());
        if (is_sinx(&fs[0]) && is_invx(&fs[1])) || (is_sinx(&fs[1]) && is_invx(&fs[0])) {
            if is_zero_lo && is_pos_oo {
                return Some(Expr::div(Expr::Const(MathConst::Pi), Expr::int(2)));
            }
            if is_neg_oo && is_pos_oo {
                return Some(Expr::Const(MathConst::Pi));
            }
        }
    }
    None
}

fn extract_neg_quad_coeff(exp: &Expr, var: &str) -> Option<Expr> {
    // Check if exp == -a * var^2 where a does not depend on var and is positive
    let d1 = differentiate(exp, var).ok()?;
    let d2 = differentiate(&d1, var).ok()?;
    if d2.contains_var(var) {
        return None;
    }
    // Check exp(0) == 0 and d1(0) == 0
    if !simplify(&exp.subs_one(var, &Expr::zero())).is_zero() {
        return None;
    }
    if !simplify(&d1.subs_one(var, &Expr::zero())).is_zero() {
        return None;
    }
    let a = simplify(&Expr::mul(Expr::rat(-1, 2), d2));
    // Verify a > 0 if numeric
    if let Some(val) = a.eval_f64(&HashMap::new()).ok()
        && val > 0.0
    {
        return Some(a);
    }
    None
}

// ============================================================================
// Taylor / Maclaurin Series
// ============================================================================

/// Compute exact Taylor series of `expr` around `point` up to `(var - point)^order`.
pub fn taylor_series(expr: &Expr, var: &str, point: &Expr, order: usize) -> MathResult<Expr> {
    if order > MAX_SERIES_ORDER {
        return Err(MathError::Safety(format!(
            "Series order ({order}) exceeds limit ({MAX_SERIES_ORDER})."
        )));
    }
    let mut deriv = simplify(expr);
    let x0 = simplify(point);
    let mut terms = Vec::new();
    let mut fact = BigInt::one();

    for k in 0..=order {
        if k > 0 {
            fact *= k as u64;
            deriv = differentiate(&deriv, var)?;
        }
        let coeff_val = simplify(&deriv.subs_one(var, &x0));
        if !coeff_val.is_zero() {
            let scaled = simplify(&Expr::mul(
                coeff_val,
                Expr::Rat(BigRational::new(BigInt::one(), fact.clone())),
            ));
            let term = match k {
                0 => scaled,
                1 => simplify(&Expr::mul(scaled, simplify(&Expr::sub(Expr::sym(var), x0.clone())))),
                _ => simplify(&Expr::mul(
                    scaled,
                    Expr::pow(simplify(&Expr::sub(Expr::sym(var), x0.clone())), Expr::int(k as i64)),
                )),
            };
            terms.push(term);
        }
    }

    if terms.is_empty() {
        Ok(Expr::zero())
    } else {
        Ok(simplify(&Expr::Add(terms)))
    }
}

// ============================================================================
// Symbolic Limits
// ============================================================================

/// Symbolic limit lim_{var -> point} expr (dir: 0 = two-sided, 1 = right '+', -1 = left '-').
pub fn limit(expr: &Expr, var: &str, point: &Expr, dir: i8) -> MathResult<Expr> {
    let s = simplify(expr);
    let pt = simplify(point);

    // 1. Constant expression
    if !s.contains_var(var) {
        return Ok(s);
    }

    // 2. Limit at infinity
    if matches!(pt, Expr::Const(MathConst::Infinity) | Expr::Const(MathConst::NegInfinity)) {
        let sign = if matches!(pt, Expr::Const(MathConst::Infinity)) { 1 } else { -1 };
        return limit_at_infinity(&s, var, sign);
    }

    // 3. Direct substitution if finite and non-singular
    let direct = simplify(&s.subs_one(var, &pt));
    if is_well_defined_finite(&direct) {
        return Ok(direct);
    }

    // 4. Cancel common polynomial factors first
    let cancelled = cancel(&s, Some(var));
    if cancelled != s {
        let sub2 = simplify(&cancelled.subs_one(var, &pt));
        if is_well_defined_finite(&sub2) {
            return Ok(sub2);
        }
    }

    // 5. Iterated L'Hôpital's rule for 0/0 or oo/oo quotients
    let (mut num, mut den) = crate::cas::simplify::as_num_den(&s);
    for _ in 0..8 {
        let nv = simplify(&num.subs_one(var, &pt));
        let dv = simplify(&den.subs_one(var, &pt));
        if !dv.is_zero() && is_well_defined_finite(&nv) && is_well_defined_finite(&dv) {
            return Ok(simplify(&Expr::div(nv, dv)));
        }
        if nv.is_zero() && dv.is_zero() {
            num = differentiate(&num, var)?;
            den = differentiate(&den, var)?;
            continue;
        }
        // Check pole: nonzero / 0
        if !nv.is_zero()
            && dv.is_zero()
            && let Ok(x0) = pt.eval_f64(&HashMap::new())
        {
            let eps = 1e-7;
            let r_val = s.eval_at(var, x0 + eps).ok();
            let l_val = s.eval_at(var, x0 - eps).ok();
            if dir > 0
                && let Some(rv) = r_val
            {
                return Ok(if rv >= 0.0 {
                    Expr::Const(MathConst::Infinity)
                } else {
                    Expr::Const(MathConst::NegInfinity)
                });
            }
            if dir < 0
                && let Some(lv) = l_val
            {
                return Ok(if lv >= 0.0 {
                    Expr::Const(MathConst::Infinity)
                } else {
                    Expr::Const(MathConst::NegInfinity)
                });
            }
            if let (Some(rv), Some(lv)) = (r_val, l_val) {
                if rv > 0.0 && lv > 0.0 {
                    return Ok(Expr::Const(MathConst::Infinity));
                }
                if rv < 0.0 && lv < 0.0 {
                    return Ok(Expr::Const(MathConst::NegInfinity));
                }
                return Ok(Expr::Const(MathConst::ComplexInfinity));
            }
        }
        break;
    }

    // 6. Numerical Richardson probe as final fallback
    if let Ok(x0) = pt.eval_f64(&HashMap::new()) {
        let probe_dir = if dir < 0 { -1.0 } else { 1.0 };
        let v1 = s.eval_at(var, x0 + probe_dir * 1e-5);
        let v2 = s.eval_at(var, x0 + probe_dir * 1e-7);
        if let (Ok(a), Ok(b)) = (v1, v2)
            && a.is_finite()
            && b.is_finite()
            && (a - b).abs() < 1e-4 * (1.0 + b.abs())
        {
            return Ok(Expr::float(b));
        }
    }

    Err(MathError::Eval(format!(
        "Could not determine symbolic limit of {} as {} -> {}.",
        to_pretty(&s),
        var,
        to_pretty(&pt)
    )))
}

fn is_well_defined_finite(e: &Expr) -> bool {
    if contains_indeterminate(e) {
        return false;
    }
    if e.is_constant() {
        if let Ok(c) = e.eval_complex(&HashMap::new()) {
            return c.re.is_finite() && c.im.is_finite();
        }
        return false;
    }
    // Symbolic constant expressions without division by zero
    !has_zero_denom(e)
}

fn contains_indeterminate(e: &Expr) -> bool {
    match e {
        Expr::Const(MathConst::NaN | MathConst::ComplexInfinity) => true,
        Expr::Float(f) => !f.val().is_finite(),
        Expr::Add(xs) | Expr::Mul(xs) | Expr::List(xs) => xs.iter().any(contains_indeterminate),
        Expr::Pow(a, b) => contains_indeterminate(a) || contains_indeterminate(b),
        Expr::Call(_, args) => args.iter().any(contains_indeterminate),
        _ => false,
    }
}

fn has_zero_denom(e: &Expr) -> bool {
    match e {
        Expr::Pow(b, exp) if exp.is_negative_number() && b.is_zero() => true,
        Expr::Add(xs) | Expr::Mul(xs) => xs.iter().any(has_zero_denom),
        Expr::Pow(a, b) => has_zero_denom(a) || has_zero_denom(b),
        Expr::Call(name, args) => {
            (name == "ln" || name == "log") && args.first().is_some_and(Expr::is_zero)
                || args.iter().any(has_zero_denom)
        }
        _ => false,
    }
}

fn limit_at_infinity(expr: &Expr, var: &str, sign: i8) -> MathResult<Expr> {
    // Handle rational functions P(x)/Q(x) exactly
    let (num, den) = crate::cas::simplify::as_num_den(expr);
    if let (Some(pn), Some(pd)) = (Poly::from_expr(&num, var), Poly::from_expr(&den, var)) {
        if pd.is_zero() {
            return Err(MathError::Domain("Zero denominator in limit.".into()));
        }
        if pn.is_zero() {
            return Ok(Expr::zero());
        }
        let dn = pn.degree();
        let dd = pd.degree();
        if dn < dd {
            return Ok(Expr::zero());
        }
        if dn == dd {
            return Ok(Expr::Rat(pn.leading() / pd.leading()));
        }
        let ratio = pn.leading() / pd.leading();
        let odd_neg = sign < 0 && (dn - dd) % 2 == 1;
        let pos = ratio.is_positive() ^ odd_neg;
        return Ok(if pos {
            Expr::Const(MathConst::Infinity)
        } else {
            Expr::Const(MathConst::NegInfinity)
        });
    }

    // Handle (1 + a/x)^(b*x) -> exp(a*b) via substitution t = 1/x -> limit as t -> 0+
    let t_var = "__t_inf__";
    let repl = if sign > 0 {
        Expr::pow(Expr::sym(t_var), Expr::int(-1))
    } else {
        Expr::neg(Expr::pow(Expr::sym(t_var), Expr::int(-1)))
    };
    let transformed = simplify(&expr.subs_one(var, &repl));

    // Check exponential form f(x)^g(x) -> exp(lim g(x)*ln(f(x)))
    if let Expr::Pow(base, exp) = expr {
        if matches!(base.as_ref(), Expr::Const(MathConst::E)) {
            let lim_e = limit_at_infinity(exp, var, sign)?;
            return Ok(match lim_e {
                Expr::Const(MathConst::NegInfinity) => Expr::zero(),
                Expr::Const(MathConst::Infinity) => Expr::Const(MathConst::Infinity),
                other => simplify(&Expr::pow(Expr::Const(MathConst::E), other)),
            });
        }
        // Try lim(exp * ln(base))
        let prod = simplify(&Expr::mul((**exp).clone(), Expr::call("ln", vec![(**base).clone()])));
        if let Ok(lim_p) = limit_at_infinity(&prod, var, sign) {
            return Ok(match lim_p {
                Expr::Const(MathConst::NegInfinity) => Expr::zero(),
                Expr::Const(MathConst::Infinity) => Expr::Const(MathConst::Infinity),
                other => simplify(&Expr::pow(Expr::Const(MathConst::E), other)),
            });
        }
    }

    // Try L'Hôpital on transformed expression at t -> 0+
    if let Ok(r) = limit(&transformed, t_var, &Expr::zero(), 1) {
        return Ok(r);
    }

    // Asymptotic numeric probe
    let s = sign as f64;
    let v1 = expr.eval_at(var, s * 1e5);
    let v2 = expr.eval_at(var, s * 1e7);
    if let (Ok(a), Ok(b)) = (v1, v2) {
        if b.abs() < 1e-10 && a.abs() < 1e-5 {
            return Ok(Expr::zero());
        }
        if a.is_finite() && b.is_finite() && (a - b).abs() < 1e-4 * (1.0 + b.abs()) {
            return Ok(Expr::float(b));
        }
        if b.abs() > 1e12 && b.abs() > a.abs() * 10.0 {
            return Ok(if b > 0.0 {
                Expr::Const(MathConst::Infinity)
            } else {
                Expr::Const(MathConst::NegInfinity)
            });
        }
    }

    Err(MathError::Eval(format!(
        "Could not evaluate limit of {} as {} -> {}oo.",
        to_pretty(expr),
        var,
        if sign > 0 { "" } else { "-" }
    )))
}

// ============================================================================
// Symbolic Sums & Products
// ============================================================================

/// Symbolic & exact finite/infinite summation.
pub fn symbolic_sum(expr: &Expr, var: &str, lower: &Expr, upper: &Expr) -> MathResult<Expr> {
    let s = simplify(expr);
    let lo = simplify(lower);
    let hi = simplify(upper);

    // 1. Finite integer bounds -> exact rational/symbolic sum
    if let (Some(a), Some(b)) = (lo.as_i64(), hi.as_i64()) {
        if b < a {
            return Ok(Expr::zero());
        }
        if b - a <= 5_000 {
            let mut acc = Expr::zero();
            for k in a..=b {
                let term = simplify(&s.subs_one(var, &Expr::int(k)));
                acc = simplify(&Expr::add(acc, term));
            }
            return Ok(acc);
        }
    }

    // 2. Infinite series upper = oo
    if matches!(hi, Expr::Const(MathConst::Infinity))
        && let Some(a) = lo.as_i64()
    {
        // Geometric series: c * r^k
        if let Some((c, r)) = match_geometric(&s, var) {
            if let Ok(rv) = r.eval_f64(&HashMap::new())
                && rv.abs() >= 1.0
            {
                return Ok(Expr::Const(MathConst::Infinity));
            }
            let first = simplify(&Expr::mul(c, Expr::pow(r.clone(), Expr::int(a))));
            return Ok(simplify(&Expr::div(first, Expr::sub(Expr::one(), r))));
        }
        // p-series: 1/k^p starting at k=1
        if a == 1
            && let Expr::Pow(b, p) = &s
            && b.as_ref() == &Expr::sym(var)
            && let Some(neg_p) = p.as_i64()
        {
            match -neg_p {
                2 => return Ok(simplify(&Expr::div(Expr::pow(Expr::Const(MathConst::Pi), Expr::int(2)), Expr::int(6)))),
                4 => return Ok(simplify(&Expr::div(Expr::pow(Expr::Const(MathConst::Pi), Expr::int(4)), Expr::int(90)))),
                6 => return Ok(simplify(&Expr::div(Expr::pow(Expr::Const(MathConst::Pi), Expr::int(6)), Expr::int(945)))),
                p_val if p_val > 1 => return Ok(Expr::call("zeta", vec![Expr::int(p_val)])),
                _ => return Ok(Expr::Const(MathConst::Infinity)),
            }
        }
        // Exponential series x^k / k! from k=0 -> e^x
        if a == 0
            && let Some(base) = match_exp_series(&s, var)
        {
            return Ok(simplify(&Expr::pow(Expr::Const(MathConst::E), base)));
        }
    }

    // 3. Closed-form polynomial sum (Faulhaber's formula for sum_{k=1}^n k^p)
    if lo.is_one()
        && let Some(poly) = Poly::from_expr(&s, var)
        && poly.degree() <= 5
    {
        let n = hi;
        let mut total = Expr::zero();
        for (p, coeff) in poly.coeffs.iter().enumerate() {
            if coeff.is_zero() {
                continue;
            }
            let faulhaber = match p {
                0 => n.clone(),
                1 => Expr::div(Expr::mul(n.clone(), Expr::add(n.clone(), Expr::one())), Expr::int(2)),
                2 => Expr::div(
                    Expr::Mul(vec![
                        n.clone(),
                        Expr::add(n.clone(), Expr::one()),
                        Expr::add(Expr::mul(Expr::int(2), n.clone()), Expr::one()),
                    ]),
                    Expr::int(6),
                ),
                3 => Expr::pow(
                    Expr::div(Expr::mul(n.clone(), Expr::add(n.clone(), Expr::one())), Expr::int(2)),
                    Expr::int(2),
                ),
                4 => Expr::div(
                    Expr::Mul(vec![
                        n.clone(),
                        Expr::add(n.clone(), Expr::one()),
                        Expr::add(Expr::mul(Expr::int(2), n.clone()), Expr::one()),
                        Expr::sub(
                            Expr::add(
                                Expr::mul(Expr::int(3), Expr::pow(n.clone(), Expr::int(2))),
                                Expr::mul(Expr::int(3), n.clone()),
                            ),
                            Expr::one(),
                        ),
                    ]),
                    Expr::int(30),
                ),
                5 => Expr::div(
                    Expr::Mul(vec![
                        Expr::pow(n.clone(), Expr::int(2)),
                        Expr::pow(Expr::add(n.clone(), Expr::one()), Expr::int(2)),
                        Expr::sub(
                            Expr::add(
                                Expr::mul(Expr::int(2), Expr::pow(n.clone(), Expr::int(2))),
                                Expr::mul(Expr::int(2), n.clone()),
                            ),
                            Expr::one(),
                        ),
                    ]),
                    Expr::int(12),
                ),
                _ => unreachable!(),
            };
            total = simplify(&Expr::add(total, Expr::mul(Expr::Rat(coeff.clone()), faulhaber)));
        }
        return Ok(total);
    }

    Err(MathError::Unsupported(format!(
        "No closed-form symbolic sum found for sum({}, {}={}..{}).",
        to_pretty(&s),
        var,
        to_pretty(&lo),
        to_pretty(&hi)
    )))
}

fn match_geometric(expr: &Expr, var: &str) -> Option<(Expr, Expr)> {
    match expr {
        Expr::Pow(r, k) if !r.contains_var(var) && k.as_ref() == &Expr::sym(var) => {
            Some((Expr::one(), (**r).clone()))
        }
        Expr::Mul(fs) => {
            let mut c = Vec::new();
            let mut r = None;
            for f in fs {
                if let Expr::Pow(base, k) = f
                    && !base.contains_var(var)
                    && k.as_ref() == &Expr::sym(var)
                    && r.is_none()
                {
                    r = Some((**base).clone());
                } else if !f.contains_var(var) {
                    c.push(f.clone());
                } else {
                    return None;
                }
            }
            let r_val = r?;
            let c_val = if c.is_empty() { Expr::one() } else { simplify(&Expr::Mul(c)) };
            Some((c_val, r_val))
        }
        _ => None,
    }
}

fn match_exp_series(expr: &Expr, var: &str) -> Option<Expr> {
    // 1 / k! -> e^1, x^k / k! -> e^x
    let (num, den) = crate::cas::simplify::as_num_den(expr);
    if let Expr::Call(name, args) = den
        && name == "factorial"
        && args.len() == 1
        && args[0] == Expr::sym(var)
    {
        if num.is_one() {
            return Some(Expr::one());
        }
        if let Expr::Pow(base, exp) = num
            && !base.contains_var(var)
            && exp.as_ref() == &Expr::sym(var)
        {
            return Some(*base);
        }
    }
    None
}

/// Exact finite product ∏_{var=lower}^{upper} expr.
pub fn symbolic_product(expr: &Expr, var: &str, lower: &Expr, upper: &Expr) -> MathResult<Expr> {
    let s = simplify(expr);
    let lo = simplify(lower);
    let hi = simplify(upper);
    if let (Some(a), Some(b)) = (lo.as_i64(), hi.as_i64()) {
        if b < a {
            return Ok(Expr::one());
        }
        if b - a <= 2_000 {
            let mut acc = Expr::one();
            for k in a..=b {
                let term = simplify(&s.subs_one(var, &Expr::int(k)));
                acc = simplify(&Expr::mul(acc, term));
            }
            return Ok(acc);
        }
    }
    Err(MathError::Unsupported(
        "Symbolic product currently supports finite integer bounds (span <= 2000).".into(),
    ))
}

// ============================================================================
// Symbolic ODE Solver (1st-order & 2nd-order constant-coefficient)
// ============================================================================

/// Solve 1st-order linear ODE: y' + P(x)*y = Q(x), with optional IC y(x0) = y0.
pub fn solve_ode_first_order_linear(
    p_expr: &Expr,
    q_expr: &Expr,
    var: &str,
    ic: Option<(&Expr, &Expr)>,
) -> MathResult<(Expr, Vec<String>)> {
    let mut steps = vec![format!(
        "1st-order linear ODE: y' + ({})*y = {}",
        to_pretty(p_expr),
        to_pretty(q_expr)
    )];
    let int_p = integrate(p_expr, var)?;
    let mu = simplify(&Expr::pow(Expr::Const(MathConst::E), int_p));
    steps.push(format!("Integrating factor mu({var}) = exp(∫ P d{var}) = {}", to_pretty(&mu)));
    let rhs_integrand = simplify(&Expr::mul(mu.clone(), q_expr.clone()));
    let int_rhs = integrate(&rhs_integrand, var)?;
    steps.push(format!("Integrate mu * Q: ∫ ({}) d{var} = {} + C1", to_pretty(&rhs_integrand), to_pretty(&int_rhs)));

    let general = simplify(&Expr::div(
        Expr::add(int_rhs.clone(), Expr::sym("C1")),
        mu.clone(),
    ));
    steps.push(format!("General solution: y({var}) = {}", to_pretty(&general)));

    if let Some((x0, y0)) = ic {
        // Solve general(x0) = y0 for C1: C1 = y0 * mu(x0) - int_rhs(x0)
        let mu0 = simplify(&mu.subs_one(var, x0));
        let ir0 = simplify(&int_rhs.subs_one(var, x0));
        let c1_val = simplify(&Expr::sub(Expr::mul(y0.clone(), mu0), ir0));
        let particular = simplify(&general.subs_one("C1", &c1_val));
        steps.push(format!("Apply IC y({}) = {} => C1 = {}", to_pretty(x0), to_pretty(y0), to_pretty(&c1_val)));
        steps.push(format!("Particular solution: y({var}) = {}", to_pretty(&particular)));
        return Ok((particular, steps));
    }
    Ok((general, steps))
}

/// Solve 2nd-order constant-coefficient linear ODE: a*y'' + b*y' + c*y = g(x) (g=0 homogeneous or simple forcing).
pub fn solve_ode_second_order_const(
    a: &Expr,
    b: &Expr,
    c: &Expr,
    forcing: Option<&Expr>,
    var: &str,
    ic: Option<(&Expr, &Expr, &Expr)>, // (x0, y0, dy0)
) -> MathResult<(Expr, Vec<String>)> {
    let mut steps = vec![format!(
        "Characteristic equation: ({})*r^2 + ({})*r + ({}) = 0",
        to_pretty(a),
        to_pretty(b),
        to_pretty(c)
    )];
    let disc = simplify(&Expr::sub(
        Expr::pow(b.clone(), Expr::int(2)),
        Expr::Mul(vec![Expr::int(4), a.clone(), c.clone()]),
    ));
    let two_a = simplify(&Expr::mul(Expr::int(2), a.clone()));
    let x = Expr::sym(var);
    let c1 = Expr::sym("C1");
    let c2 = Expr::sym("C2");

    let disc_num = disc.eval_f64(&HashMap::new()).ok();
    let yh = if disc.is_zero() || disc_num.is_some_and(|d| d.abs() < 1e-13) {
        let r = simplify(&Expr::neg(Expr::div(b.clone(), two_a)));
        steps.push(format!("Repeated real root: r = {}", to_pretty(&r)));
        simplify(&Expr::mul(
            Expr::add(c1, Expr::mul(c2, x.clone())),
            Expr::pow(Expr::Const(MathConst::E), Expr::mul(r, x.clone())),
        ))
    } else if disc_num.is_some_and(|d| d < 0.0) {
        let alpha = simplify(&Expr::neg(Expr::div(b.clone(), two_a.clone())));
        let beta = simplify(&Expr::div(Expr::sqrt(simplify(&Expr::neg(disc.clone()))), two_a));
        steps.push(format!("Complex conjugate roots: r = {} ± {}*i", to_pretty(&alpha), to_pretty(&beta)));
        let osc = Expr::add(
            Expr::mul(c1, Expr::call("cos", vec![simplify(&Expr::mul(beta.clone(), x.clone()))])),
            Expr::mul(c2, Expr::call("sin", vec![simplify(&Expr::mul(beta, x.clone()))])),
        );
        if alpha.is_zero() {
            simplify(&osc)
        } else {
            simplify(&Expr::mul(
                Expr::pow(Expr::Const(MathConst::E), simplify(&Expr::mul(alpha, x.clone()))),
                osc,
            ))
        }
    } else {
        let sqrt_d = simplify(&Expr::sqrt(disc));
        let r1 = simplify(&Expr::div(Expr::add(Expr::neg(b.clone()), sqrt_d.clone()), two_a.clone()));
        let r2 = simplify(&Expr::div(Expr::sub(Expr::neg(b.clone()), sqrt_d), two_a));
        steps.push(format!("Distinct real roots: r1 = {}, r2 = {}", to_pretty(&r1), to_pretty(&r2)));
        simplify(&Expr::add(
            Expr::mul(c1, Expr::pow(Expr::Const(MathConst::E), simplify(&Expr::mul(r1, x.clone())))),
            Expr::mul(c2, Expr::pow(Expr::Const(MathConst::E), simplify(&Expr::mul(r2, x.clone())))),
        ))
    };

    // Simple undetermined coefficients particular solution for forcing g(x)
    let mut y_general = yh;
    if let Some(g) = forcing {
        let gs = simplify(g);
        if !gs.is_zero() {
            if !gs.contains_var(var) && !c.is_zero() {
                let yp = simplify(&Expr::div(gs, c.clone()));
                steps.push(format!("Constant particular solution: y_p = {}", to_pretty(&yp)));
                y_general = simplify(&Expr::add(y_general, yp));
            } else if let Some(yp) = particular_solution_2nd_order(a, b, c, &gs, var) {
                steps.push(format!("Undetermined coefficients particular solution: y_p = {}", to_pretty(&yp)));
                y_general = simplify(&Expr::add(y_general, yp));
            } else {
                steps.push("Note: non-standard forcing term; use numerical ODE solver (ode_numeric) for arbitrary forcing.".into());
            }
        }
    }

    steps.push(format!("General solution: y({var}) = {}", to_pretty(&y_general)));

    if let Some((x0, y0, dy0)) = ic {
        let dy_gen = differentiate(&y_general, var)?;
        let eq1 = simplify(&Expr::sub(y_general.subs_one(var, x0), y0.clone()));
        let eq2 = simplify(&Expr::sub(dy_gen.subs_one(var, x0), dy0.clone()));
        if let Ok(sols) = crate::cas::solve::solve_linear_system_2x2(&eq1, &eq2, "C1", "C2") {
            let particular = simplify(&y_general.substitute(&sols));
            steps.push(format!(
                "Applied ICs y({})={}, y'({})={} => C1={}, C2={}",
                to_pretty(x0),
                to_pretty(y0),
                to_pretty(x0),
                to_pretty(dy0),
                to_pretty(&sols["C1"]),
                to_pretty(&sols["C2"])
            ));
            steps.push(format!("Particular solution: y({var}) = {}", to_pretty(&particular)));
            return Ok((particular, steps));
        }
    }
    Ok((y_general, steps))
}

fn eval_char_poly(a: &Expr, b: &Expr, c: &Expr, r: &Expr) -> Expr {
    simplify(&Expr::Add(vec![
        Expr::mul(a.clone(), Expr::pow(r.clone(), Expr::int(2))),
        Expr::mul(b.clone(), r.clone()),
        c.clone(),
    ]))
}

fn particular_solution_2nd_order(a: &Expr, b: &Expr, c: &Expr, g: &Expr, var: &str) -> Option<Expr> {
    let x = Expr::sym(var);
    // 1. k * exp(m * x)
    if let Some((k, exp_arg)) = extract_coeff_exp(g, var)
        && let Some((m, off)) = as_linear(&exp_arg, var)
        && off.is_zero()
    {
        let p_m = eval_char_poly(a, b, c, &m);
        if !p_m.is_zero() {
            return Some(simplify(&Expr::mul(Expr::div(k, p_m), Expr::call("exp", vec![exp_arg]))));
        }
        // Resonance: check P'(m) = 2*a*m + b
        let dp_m = simplify(&Expr::add(Expr::mul(Expr::int(2), Expr::mul(a.clone(), m.clone())), b.clone()));
        if !dp_m.is_zero() {
            return Some(simplify(&Expr::Mul(vec![Expr::div(k, dp_m), x, Expr::call("exp", vec![exp_arg])])));
        }
        let ddp_m = simplify(&Expr::mul(Expr::int(2), a.clone()));
        if !ddp_m.is_zero() {
            return Some(simplify(&Expr::Mul(vec![Expr::div(k, ddp_m), Expr::pow(x, Expr::int(2)), Expr::call("exp", vec![exp_arg])])));
        }
    }
    // 2. k * sin(w * x) or k * cos(w * x)
    if let Some((k, is_sin, trig_arg)) = extract_coeff_trig(g, var)
        && let Some((w, off)) = as_linear(&trig_arg, var)
        && off.is_zero()
    {
        let w2 = simplify(&Expr::pow(w.clone(), Expr::int(2)));
        let alpha = simplify(&Expr::sub(c.clone(), Expr::mul(a.clone(), w2)));
        let beta = simplify(&Expr::mul(b.clone(), w));
        let denom = simplify(&Expr::add(Expr::pow(alpha.clone(), Expr::int(2)), Expr::pow(beta.clone(), Expr::int(2))));
        if !denom.is_zero() {
            let s = Expr::call("sin", vec![trig_arg.clone()]);
            let cs = Expr::call("cos", vec![trig_arg]);
            let num = if is_sin {
                Expr::sub(Expr::mul(alpha, s), Expr::mul(beta, cs))
            } else {
                Expr::add(Expr::mul(alpha, cs), Expr::mul(beta, s))
            };
            return Some(simplify(&Expr::mul(Expr::div(k, denom), num)));
        }
    }
    // 3. Linear forcing p*x + q (when c != 0)
    if !c.is_zero()
        && let Some((p, q)) = as_linear(g, var)
    {
        let c1 = simplify(&Expr::div(p.clone(), c.clone()));
        let c0 = simplify(&Expr::div(Expr::sub(q, Expr::mul(b.clone(), c1.clone())), c.clone()));
        return Some(simplify(&Expr::add(Expr::mul(c1, x), c0)));
    }
    None
}

fn extract_coeff_exp(e: &Expr, var: &str) -> Option<(Expr, Expr)> {
    match e {
        Expr::Call(n, args) if n == "exp" && args.len() == 1 => Some((Expr::one(), args[0].clone())),
        Expr::Pow(b, ex) if matches!(b.as_ref(), Expr::Const(MathConst::E)) => Some((Expr::one(), (**ex).clone())),
        Expr::Mul(fs) => {
            let mut coeff = Vec::new();
            let mut exp_arg = None;
            for f in fs {
                if exp_arg.is_none()
                    && let Expr::Call(n, args) = f
                    && n == "exp"
                    && args.len() == 1
                {
                    exp_arg = Some(args[0].clone());
                } else if exp_arg.is_none()
                    && let Expr::Pow(b, ex) = f
                    && matches!(b.as_ref(), Expr::Const(MathConst::E))
                {
                    exp_arg = Some((**ex).clone());
                } else if !f.contains_var(var) {
                    coeff.push(f.clone());
                } else {
                    return None;
                }
            }
            Some((simplify(&if coeff.is_empty() { Expr::one() } else { Expr::Mul(coeff) }), exp_arg?))
        }
        _ => None,
    }
}

fn extract_coeff_trig(e: &Expr, var: &str) -> Option<(Expr, bool, Expr)> {
    match e {
        Expr::Call(n, args) if (n == "sin" || n == "cos") && args.len() == 1 => {
            Some((Expr::one(), n == "sin", args[0].clone()))
        }
        Expr::Mul(fs) => {
            let mut coeff = Vec::new();
            let mut trig: Option<(bool, Expr)> = None;
            for f in fs {
                if trig.is_none()
                    && let Expr::Call(n, args) = f
                    && (n == "sin" || n == "cos")
                    && args.len() == 1
                {
                    trig = Some((n == "sin", args[0].clone()));
                } else if !f.contains_var(var) {
                    coeff.push(f.clone());
                } else {
                    return None;
                }
            }
            let (is_sin, arg) = trig?;
            Some((simplify(&if coeff.is_empty() { Expr::one() } else { Expr::Mul(coeff) }), is_sin, arg))
        }
        _ => None,
    }
}

/// Solve separable 1st-order ODE: dy/dx = f(x) * g(y), returning implicit relation ∫ dy/g(y) = ∫ f(x) dx + C1.
pub fn solve_ode_separable(
    f_x: &Expr,
    g_y: &Expr,
    x_var: &str,
    y_var: &str,
    ic: Option<(&Expr, &Expr)>,
) -> MathResult<(Expr, Vec<String>)> {
    if f_x.contains_var(y_var) {
        return Err(MathError::Domain(format!("f({x_var}) must not depend on '{y_var}'.")));
    }
    if g_y.contains_var(x_var) {
        return Err(MathError::Domain(format!("g({y_var}) must not depend on '{x_var}'.")));
    }
    let inv_g = simplify(&Expr::div(Expr::one(), g_y.clone()));
    let lhs = integrate(&inv_g, y_var)?;
    let rhs_base = integrate(f_x, x_var)?;
    let mut steps = vec![
        format!("Separable ODE: d{y_var}/d{x_var} = ({}) * ({})", to_pretty(f_x), to_pretty(g_y)),
        format!("Integrate LHS: ∫ 1/({}) d{y_var} = {}", to_pretty(g_y), to_pretty(&lhs)),
        format!("Integrate RHS: ∫ ({}) d{x_var} = {} + C1", to_pretty(f_x), to_pretty(&rhs_base)),
    ];
    let (rhs, c_note) = if let Some((x0, y0)) = ic {
        let lhs0 = simplify(&lhs.subs_one(y_var, y0));
        let rhs0 = simplify(&rhs_base.subs_one(x_var, x0));
        let c1 = simplify(&Expr::sub(lhs0, rhs0));
        steps.push(format!("Apply IC {y_var}({}) = {} => C1 = {}", to_pretty(x0), to_pretty(y0), to_pretty(&c1)));
        (simplify(&Expr::add(rhs_base, c1)), "particular")
    } else {
        (simplify(&Expr::add(rhs_base, Expr::sym("C1"))), "general")
    };
    let rel = Expr::Rel(crate::cas::expr::RelOp::Eq, Box::new(lhs), Box::new(rhs));
    steps.push(format!("Implicit {c_note} solution: {}", to_pretty(&rel)));
    Ok((rel, steps))
}

/// Solve homogeneous 2nd-order Euler-Cauchy ODE: a*x^2*y'' + b*x*y' + c*y = 0.
pub fn solve_ode_euler_cauchy(a: &Expr, b: &Expr, c: &Expr, var: &str) -> MathResult<(Expr, Vec<String>)> {
    if a.is_zero() {
        return Err(MathError::Domain("Leading coefficient 'a' must be non-zero.".into()));
    }
    // Indicial equation: a*m^2 + (b - a)*m + c = 0
    let bm = simplify(&Expr::sub(b.clone(), a.clone()));
    let mut steps = vec![format!(
        "Euler-Cauchy indicial equation: ({})*m^2 + ({})*m + ({}) = 0",
        to_pretty(a),
        to_pretty(&bm),
        to_pretty(c)
    )];
    let disc = simplify(&Expr::sub(
        Expr::pow(bm.clone(), Expr::int(2)),
        Expr::Mul(vec![Expr::int(4), a.clone(), c.clone()]),
    ));
    let two_a = simplify(&Expr::mul(Expr::int(2), a.clone()));
    let x = Expr::sym(var);
    let c1 = Expr::sym("C1");
    let c2 = Expr::sym("C2");
    let lnx = Expr::call("ln", vec![Expr::call("abs", vec![x.clone()])]);
    let disc_num = disc.eval_f64(&HashMap::new()).ok();

    let sol = if disc.is_zero() || disc_num.is_some_and(|d| d.abs() < 1e-13) {
        let m = simplify(&Expr::neg(Expr::div(bm, two_a)));
        steps.push(format!("Repeated indicial root: m = {}", to_pretty(&m)));
        simplify(&Expr::mul(Expr::add(c1, Expr::mul(c2, lnx)), Expr::pow(x, m)))
    } else if disc_num.is_some_and(|d| d < 0.0) {
        let alpha = simplify(&Expr::neg(Expr::div(bm, two_a.clone())));
        let beta = simplify(&Expr::div(Expr::sqrt(simplify(&Expr::neg(disc))), two_a));
        steps.push(format!("Complex indicial roots: m = {} ± {}*i", to_pretty(&alpha), to_pretty(&beta)));
        let osc = Expr::add(
            Expr::mul(c1, Expr::call("cos", vec![simplify(&Expr::mul(beta.clone(), lnx.clone()))])),
            Expr::mul(c2, Expr::call("sin", vec![simplify(&Expr::mul(beta, lnx))])),
        );
        if alpha.is_zero() {
            simplify(&osc)
        } else {
            simplify(&Expr::mul(Expr::pow(x, alpha), osc))
        }
    } else {
        let sd = simplify(&Expr::sqrt(disc));
        let m1 = simplify(&Expr::div(Expr::add(Expr::neg(bm.clone()), sd.clone()), two_a.clone()));
        let m2 = simplify(&Expr::div(Expr::sub(Expr::neg(bm), sd), two_a));
        steps.push(format!("Distinct real indicial roots: m1 = {}, m2 = {}", to_pretty(&m1), to_pretty(&m2)));
        simplify(&Expr::add(
            Expr::mul(c1, Expr::pow(x.clone(), m1)),
            Expr::mul(c2, Expr::pow(x, m2)),
        ))
    };
    steps.push(format!("General solution (x > 0): y({var}) = {}", to_pretty(&sol)));
    Ok((sol, steps))
}
