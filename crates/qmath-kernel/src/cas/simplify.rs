//! Canonical algebraic simplification, expansion, exact Q[x] polynomial arithmetic,
//! factorization, cancellation, partial fractions, and step-by-step simplification.

use std::collections::BTreeMap;

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};

use crate::cas::expr::{Expr, MathConst};
use crate::cas::format::to_pretty;
use crate::safety::{MAX_EXPONENT_ABS, MathError, MathResult};

/// Canonical simplification fixpoint.
pub fn simplify(expr: &Expr) -> Expr {
    let mut cur = expr.clone();
    for _ in 0..8 {
        let next = simplify_once(&cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

fn simplify_once(expr: &Expr) -> Expr {
    match expr {
        Expr::Rat(_) | Expr::Float(_) | Expr::Const(_) | Expr::Sym(_) => expr.clone(),
        Expr::Rel(op, l, r) => Expr::Rel(*op, Box::new(simplify_once(l)), Box::new(simplify_once(r))),
        Expr::List(xs) => Expr::List(xs.iter().map(simplify_once).collect()),
        Expr::Matrix(rows) => Expr::Matrix(
            rows.iter()
                .map(|r| r.iter().map(simplify_once).collect())
                .collect(),
        ),
        Expr::Add(terms) => simplify_add(terms),
        Expr::Mul(factors) => simplify_mul(factors),
        Expr::Pow(base, exp) => simplify_pow(&simplify_once(base), &simplify_once(exp)),
        Expr::Call(name, args) => {
            let sargs: Vec<Expr> = args.iter().map(simplify_once).collect();
            simplify_call(name, sargs)
        }
    }
}

fn split_numeric_coeff(expr: &Expr) -> (BigRational, Option<f64>, Expr) {
    match expr {
        Expr::Rat(r) => (r.clone(), None, Expr::one()),
        Expr::Float(f) => (BigRational::one(), Some(f.val()), Expr::one()),
        Expr::Mul(fs) => {
            let mut rat = BigRational::one();
            let mut flt: Option<f64> = None;
            let mut rest = Vec::new();
            for f in fs {
                match f {
                    Expr::Rat(r) => rat *= r,
                    Expr::Float(fl) => flt = Some(flt.unwrap_or(1.0) * fl.val()),
                    other => rest.push(other.clone()),
                }
            }
            let base = if rest.is_empty() {
                Expr::one()
            } else if rest.len() == 1 {
                rest.into_iter().next().unwrap()
            } else {
                Expr::Mul(rest)
            };
            (rat, flt, base)
        }
        _ => (BigRational::one(), None, expr.clone()),
    }
}

fn simplify_add(terms: &[Expr]) -> Expr {
    let mut flat = Vec::new();
    for t in terms {
        let st = simplify_once(t);
        match st {
            Expr::Add(inner) => flat.extend(inner),
            other => flat.push(other),
        }
    }

    let mut rat_const = BigRational::zero();
    let mut float_const = 0.0_f64;
    let mut has_float_const = false;
    let mut grouped_rat: BTreeMap<Expr, BigRational> = BTreeMap::new();
    let mut grouped_flt: BTreeMap<Expr, f64> = BTreeMap::new();

    for t in flat {
        if t.is_zero() {
            continue;
        }
        let (rc, fc, base) = split_numeric_coeff(&t);
        if base.is_one() {
            if let Some(fv) = fc {
                has_float_const = true;
                float_const += fv * rc.to_f64().unwrap_or(0.0);
            } else {
                rat_const += rc;
            }
        } else if let Some(fv) = fc {
            let total = fv * rc.to_f64().unwrap_or(1.0);
            *grouped_flt.entry(base).or_insert(0.0) += total;
        } else {
            *grouped_rat.entry(base).or_insert_with(BigRational::zero) += rc;
        }
    }

    // Pythagorean identities: c*sin(u)^2 + c*cos(u)^2 -> c, and c*cosh(u)^2 - c*sinh(u)^2 -> c
    let mut trig_removals: Vec<(Expr, Expr, BigRational)> = Vec::new();
    let keys: Vec<Expr> = grouped_rat.keys().cloned().collect();
    for k in &keys {
        if let Expr::Pow(base, exp) = k
            && exp.as_i64() == Some(2)
            && let Expr::Call(fname, args) = base.as_ref()
            && fname == "sin"
            && args.len() == 1
        {
            let cos2 = Expr::pow(Expr::call("cos", args.clone()), Expr::int(2));
            if let (Some(c1), Some(c2)) = (grouped_rat.get(k), grouped_rat.get(&cos2))
                && c1 == c2
                && !c1.is_zero()
            {
                trig_removals.push((k.clone(), cos2, c1.clone()));
            }
        }
    }
    for (k1, k2, c) in trig_removals {
        grouped_rat.remove(&k1);
        grouped_rat.remove(&k2);
        rat_const += c;
    }

    // Hyperbolic identity: c*cosh(u)^2 - c*sinh(u)^2 -> c
    let mut hyp_removals: Vec<(Expr, Expr, BigRational)> = Vec::new();
    let keys2: Vec<Expr> = grouped_rat.keys().cloned().collect();
    for k in &keys2 {
        if let Expr::Pow(base, exp) = k
            && exp.as_i64() == Some(2)
            && let Expr::Call(fname, args) = base.as_ref()
            && fname == "cosh"
            && args.len() == 1
        {
            let sinh2 = Expr::pow(Expr::call("sinh", args.clone()), Expr::int(2));
            if let (Some(c1), Some(c2)) = (grouped_rat.get(k), grouped_rat.get(&sinh2))
                && *c1 == -c2
                && !c1.is_zero()
            {
                hyp_removals.push((k.clone(), sinh2, c1.clone()));
            }
        }
    }
    for (k1, k2, c) in hyp_removals {
        grouped_rat.remove(&k1);
        grouped_rat.remove(&k2);
        rat_const += c;
    }

    let mut out = Vec::new();
    for (base, coeff) in grouped_rat {
        if coeff.is_zero() {
            continue;
        }
        if coeff.is_one() {
            out.push(base);
        } else {
            out.push(simplify_mul(&[Expr::Rat(coeff), base]));
        }
    }
    for (base, coeff) in grouped_flt {
        if coeff.abs() == 0.0 {
            continue;
        }
        if (coeff - 1.0).abs() == 0.0 {
            out.push(base);
        } else {
            out.push(simplify_mul(&[Expr::float(coeff), base]));
        }
    }

    if has_float_const {
        let total = float_const + rat_const.to_f64().unwrap_or(0.0);
        if total != 0.0 || out.is_empty() {
            out.push(Expr::float(total));
        }
    } else if !rat_const.is_zero() || out.is_empty() {
        out.push(Expr::Rat(rat_const));
    }

    // Sort nicely: higher-degree/symbolic terms first, constant last
    out.sort_by_key(term_order);

    if out.is_empty() {
        Expr::zero()
    } else if out.len() == 1 {
        out.into_iter().next().unwrap()
    } else {
        Expr::Add(out)
    }
}

fn term_order(e: &Expr) -> (u8, std::cmp::Reverse<i64>, Expr) {
    match e {
        Expr::Rat(_) | Expr::Float(_) => (2, std::cmp::Reverse(0), e.clone()),
        Expr::Pow(_, exp) => (0, std::cmp::Reverse(exp.as_i64().unwrap_or(1)), e.clone()),
        Expr::Mul(fs) => {
            let max_deg = fs
                .iter()
                .map(|f| match f {
                    Expr::Pow(_, exp) => exp.as_i64().unwrap_or(1),
                    Expr::Sym(_) => 1,
                    _ => 0,
                })
                .max()
                .unwrap_or(0);
            (0, std::cmp::Reverse(max_deg), e.clone())
        }
        Expr::Sym(_) => (0, std::cmp::Reverse(1), e.clone()),
        _ => (1, std::cmp::Reverse(0), e.clone()),
    }
}

fn simplify_mul(factors: &[Expr]) -> Expr {
    let mut flat = Vec::new();
    for f in factors {
        let sf = simplify_once(f);
        match sf {
            Expr::Mul(inner) => flat.extend(inner),
            other => flat.push(other),
        }
    }

    let mut rat_coeff = BigRational::one();
    let mut float_coeff: Option<f64> = None;
    let mut powers: BTreeMap<Expr, Expr> = BTreeMap::new();
    let mut has_zero = false;
    let mut has_inf_or_nan = false;

    for f in flat {
        match f {
            Expr::Const(MathConst::NaN) => return Expr::Const(MathConst::NaN),
            Expr::Const(MathConst::Infinity | MathConst::NegInfinity | MathConst::ComplexInfinity) => {
                has_inf_or_nan = true;
                let entry = powers.entry(f).or_insert_with(Expr::zero);
                *entry = simplify_once(&Expr::add(entry.clone(), Expr::one()));
            }
            Expr::Rat(r) => {
                if r.is_zero() {
                    has_zero = true;
                } else {
                    rat_coeff *= r;
                }
            }
            Expr::Float(fl) => {
                let v = fl.val();
                if v.is_nan() {
                    return Expr::Const(MathConst::NaN);
                }
                if v.is_infinite() {
                    has_inf_or_nan = true;
                }
                if v == 0.0 {
                    has_zero = true;
                } else {
                    float_coeff = Some(float_coeff.unwrap_or(1.0) * v);
                }
            }
            Expr::Pow(b, e) => {
                let entry = powers.entry((*b).clone()).or_insert_with(Expr::zero);
                *entry = simplify_once(&Expr::add(entry.clone(), (*e).clone()));
            }
            other => {
                let entry = powers.entry(other).or_insert_with(Expr::zero);
                *entry = simplify_once(&Expr::add(entry.clone(), Expr::one()));
            }
        }
    }

    if has_zero {
        return if has_inf_or_nan {
            Expr::Const(MathConst::NaN)
        } else {
            Expr::zero()
        };
    }

    let mut out = Vec::new();
    // Apply numeric coeff first
    let mut extra_rat = BigRational::one();
    let mut sym_factors = Vec::new();

    for (base, exp) in powers {
        let p = simplify_pow(&base, &exp);
        match p {
            Expr::Rat(r) => {
                if r.is_zero() {
                    return Expr::zero();
                }
                extra_rat *= r;
            }
            Expr::Float(fl) => {
                if fl.val() == 0.0 {
                    return Expr::zero();
                }
                float_coeff = Some(float_coeff.unwrap_or(1.0) * fl.val());
            }
            Expr::Mul(inner) => {
                for item in inner {
                    match item {
                        Expr::Rat(r) => extra_rat *= r,
                        Expr::Float(fl) => float_coeff = Some(float_coeff.unwrap_or(1.0) * fl.val()),
                        other => sym_factors.push(other),
                    }
                }
            }
            other => sym_factors.push(other),
        }
    }

    rat_coeff *= extra_rat;
    if rat_coeff.is_zero() {
        return Expr::zero();
    }

    // Fold sign into +/-Infinity cleanly: (-c) * Infinity -> NegInfinity, (-c) * NegInfinity -> Infinity
    if sym_factors.len() == 1
        && matches!(
            sym_factors[0],
            Expr::Const(MathConst::Infinity) | Expr::Const(MathConst::NegInfinity)
        )
    {
        let coeff_neg = float_coeff
            .map(|fv| fv * rat_coeff.to_f64().unwrap_or(1.0) < 0.0)
            .unwrap_or_else(|| rat_coeff.is_negative());
        return match (&sym_factors[0], coeff_neg) {
            (Expr::Const(MathConst::Infinity), true) | (Expr::Const(MathConst::NegInfinity), false) => {
                Expr::Const(MathConst::NegInfinity)
            }
            _ => Expr::Const(MathConst::Infinity),
        };
    }

    if let Some(fv) = float_coeff {
        let total = fv * rat_coeff.to_f64().unwrap_or(1.0);
        if total == 0.0 {
            return Expr::zero();
        }
        if (total - 1.0).abs() > 1e-15 || sym_factors.is_empty() {
            out.push(Expr::float(total));
        }
    } else if !rat_coeff.is_one() || sym_factors.is_empty() {
        out.push(Expr::Rat(rat_coeff));
    }

    out.extend(sym_factors);

    // Distribute scalar over Add if single scalar * Add? Keep factored unless -1 * Add or needed
    if out.len() == 1 {
        out.into_iter().next().unwrap()
    } else {
        Expr::Mul(out)
    }
}

fn simplify_pow(base: &Expr, exp: &Expr) -> Expr {
    if exp.is_zero() {
        return Expr::one();
    }
    if exp.is_one() {
        return base.clone();
    }
    // Rationalize quadratic surd denominators: 1 / (a + b*sqrt(d)) -> (a - b*sqrt(d)) / (a^2 - b^2*d)
    if exp.is_neg_one()
        && let Some(rat) = rationalize_surd_denom(base)
    {
        return rat;
    }
    if base.is_one() {
        return Expr::one();
    }
    if base.is_zero() {
        if let Some(r) = exp.as_rational() {
            if r.is_positive() {
                return Expr::zero();
            }
            if r.is_negative() {
                return Expr::Const(MathConst::ComplexInfinity);
            }
        }
        if let Expr::Float(f) = exp {
            if f.val() > 0.0 {
                return Expr::zero();
            }
            if f.val() < 0.0 {
                return Expr::Const(MathConst::ComplexInfinity);
            }
        }
    }

    // Powers of imaginary unit I
    if matches!(base, Expr::Const(MathConst::I))
        && let Some(n) = exp.as_i64()
    {
        return match n.rem_euclid(4) {
            0 => Expr::one(),
            1 => Expr::Const(MathConst::I),
            2 => Expr::int(-1),
            3 => Expr::Mul(vec![Expr::int(-1), Expr::Const(MathConst::I)]),
            _ => unreachable!(),
        };
    }

    // e^(ln(x)) -> x, e^(i*pi) -> -1, e^(i*pi/2) -> I, e^(2*i*pi) -> 1
    if matches!(base, Expr::Const(MathConst::E)) {
        if let Expr::Call(name, args) = exp
            && (name == "ln" || name == "log")
            && args.len() == 1
        {
            return args[0].clone();
        }
        if let Some(k) = extract_i_pi_multiple(exp) {
            // k in rational multiples of i*pi: e^(i*pi*k)
            let two = BigRational::from_integer(BigInt::from(2));
            let rem = &k - &two * BigRational::from_integer((&k / &two).floor().to_integer());
            if rem.is_zero() {
                return Expr::one();
            }
            if rem == BigRational::one() {
                return Expr::int(-1);
            }
            if rem == BigRational::new(1.into(), 2.into()) {
                return Expr::Const(MathConst::I);
            }
            if rem == BigRational::new(3.into(), 2.into()) {
                return Expr::Mul(vec![Expr::int(-1), Expr::Const(MathConst::I)]);
            }
        }
    }

    // Exact Rational ^ integer
    if let (Expr::Rat(r), Some(n)) = (base, exp.as_i64())
        && n.abs() <= MAX_EXPONENT_ABS
    {
        if n >= 0 {
            let pow_r = r.pow(n as i32);
            return Expr::Rat(pow_r);
        } else if !r.is_zero() {
            let pow_r = r.recip().pow((-n) as i32);
            return Expr::Rat(pow_r);
        }
    }

    // Exact sqrt of rational: sqrt(4)=2, sqrt(8)=2*sqrt(2), sqrt(-1)=I, sqrt(-4)=2*I
    if let (Expr::Rat(r), Expr::Rat(e)) = (base, exp)
        && *e == BigRational::new(1.into(), 2.into())
    {
        if r.is_negative() {
            let pos = -r;
            let inner = simplify_pow(&Expr::Rat(pos), exp);
            return simplify_mul(&[inner, Expr::Const(MathConst::I)]);
        }
        if let (Some(n), Some(d)) = (r.numer().to_i64(), r.denom().to_i64())
            && n >= 0
            && d > 0
            && n <= 1_000_000_000
            && d <= 1_000_000_000
        {
            let (out_n, rem_n) = extract_square_factor(n as u64);
            let (out_d, rem_d) = extract_square_factor(d as u64);
            // Rationalize denominator: sqrt(rem_n / rem_d) = sqrt(rem_n * rem_d) / rem_d
            let combined = rem_n.saturating_mul(rem_d);
            let (out_c, sqfree) = extract_square_factor(combined);
            let num_coeff = BigRational::new(
                BigInt::from(out_n) * BigInt::from(out_c),
                BigInt::from(out_d) * BigInt::from(rem_d),
            );
            if sqfree == 1 {
                return Expr::Rat(num_coeff);
            }
            let rad = Expr::Pow(
                Box::new(Expr::int(sqfree as i64)),
                Box::new(Expr::rat(1, 2)),
            );
            if num_coeff.is_one() {
                return rad;
            }
            return Expr::Mul(vec![Expr::Rat(num_coeff), rad]);
        }
    }

    // Float ^ numeric
    if let Expr::Float(bf) = base
        && let Some(ev) = match exp {
            Expr::Float(ef) => Some(ef.val()),
            Expr::Rat(r) => r.to_f64(),
            _ => None,
        }
    {
        let res = bf.val().powf(ev);
        if res.is_finite() {
            return Expr::float(res);
        }
    }

    // (x^a)^b -> x^(a*b) when b is integer (always valid) or when a is integer & a*b is integer
    if let Expr::Pow(inner_b, inner_e) = base
        && exp.as_i64().is_some()
    {
        let new_e = simplify_mul(&[(**inner_e).clone(), exp.clone()]);
        return simplify_pow(inner_b, &new_e);
    }

    // (a * b)^n -> a^n * b^n for integer n
    if let Expr::Mul(fs) = base
        && exp.as_i64().is_some()
    {
        let powered: Vec<Expr> = fs.iter().map(|f| simplify_pow(f, exp)).collect();
        return simplify_mul(&powered);
    }

    Expr::Pow(Box::new(base.clone()), Box::new(exp.clone()))
}

fn extract_square_factor(mut n: u64) -> (u64, u64) {
    if n <= 1 {
        return (1, n);
    }
    let mut outside = 1u64;
    let mut d = 2u64;
    while d * d <= n {
        while n.is_multiple_of(d * d) {
            n /= d * d;
            outside *= d;
        }
        d += if d == 2 { 1 } else { 2 };
        if d > 50_000 {
            break;
        }
    }
    (outside, n)
}

fn extract_i_pi_multiple(expr: &Expr) -> Option<BigRational> {
    match expr {
        Expr::Mul(fs) => {
            let mut has_i = false;
            let mut has_pi = false;
            let mut coeff = BigRational::one();
            for f in fs {
                match f {
                    Expr::Const(MathConst::I) => has_i = true,
                    Expr::Const(MathConst::Pi) => has_pi = true,
                    Expr::Rat(r) => coeff *= r,
                    _ => return None,
                }
            }
            if has_i && has_pi { Some(coeff) } else { None }
        }
        _ => None,
    }
}

fn extract_pi_multiple(expr: &Expr) -> Option<BigRational> {
    match expr {
        Expr::Rat(r) if r.is_zero() => Some(BigRational::zero()),
        Expr::Const(MathConst::Pi) => Some(BigRational::one()),
        Expr::Mul(fs) => {
            let mut has_pi = false;
            let mut coeff = BigRational::one();
            for f in fs {
                match f {
                    Expr::Const(MathConst::Pi) => has_pi = true,
                    Expr::Rat(r) => coeff *= r,
                    _ => return None,
                }
            }
            if has_pi { Some(coeff) } else { None }
        }
        _ => None,
    }
}

fn simplify_call(name: &str, args: Vec<Expr>) -> Expr {
    if args.is_empty() {
        return Expr::Call(name.to_string(), args);
    }
    match name {
        "exp" if args.len() == 1 => simplify_pow(&Expr::Const(MathConst::E), &args[0]),
        "sqrt" if args.len() == 1 => simplify_pow(&args[0], &Expr::rat(1, 2)),
        "ln" | "log" if args.len() == 1 => {
            let a = &args[0];
            if a.is_one() {
                return Expr::zero();
            }
            if matches!(a, Expr::Const(MathConst::E)) {
                return Expr::one();
            }
            if let Expr::Pow(b, e) = a
                && matches!(b.as_ref(), Expr::Const(MathConst::E))
            {
                return (**e).clone();
            }
            Expr::Call("ln".into(), args)
        }
        "log" if args.len() == 2 => {
            // log(x, b) -> ln(x)/ln(b) if both exact simplify
            let x = &args[0];
            let b = &args[1];
            if x == b {
                return Expr::one();
            }
            if x.is_one() {
                return Expr::zero();
            }
            Expr::Call("log".into(), args)
        }
        "sin" if args.len() == 1 => {
            if let Some(k) = extract_pi_multiple(&args[0])
                && let Some(val) = exact_sin_pi(&k)
            {
                return val;
            }
            if let Some(pos) = strip_leading_neg(&args[0]) {
                return simplify_mul(&[Expr::int(-1), Expr::call("sin", vec![pos])]);
            }
            Expr::Call("sin".into(), args)
        }
        "cos" if args.len() == 1 => {
            if let Some(k) = extract_pi_multiple(&args[0])
                && let Some(val) = exact_cos_pi(&k)
            {
                return val;
            }
            if let Some(pos) = strip_leading_neg(&args[0]) {
                return Expr::call("cos", vec![pos]);
            }
            Expr::Call("cos".into(), args)
        }
        "tan" if args.len() == 1 => {
            if let Some(k) = extract_pi_multiple(&args[0])
                && let (Some(s), Some(c)) = (exact_sin_pi(&k), exact_cos_pi(&k))
                && !c.is_zero()
            {
                return simplify(&Expr::div(s, c));
            }
            if let Some(pos) = strip_leading_neg(&args[0]) {
                return simplify_mul(&[Expr::int(-1), Expr::call("tan", vec![pos])]);
            }
            Expr::Call("tan".into(), args)
        }
        "sinh" if args.len() == 1 => {
            if args[0].is_zero() {
                return Expr::zero();
            }
            if let Some(pos) = strip_leading_neg(&args[0]) {
                return simplify_mul(&[Expr::int(-1), Expr::call("sinh", vec![pos])]);
            }
            Expr::Call("sinh".into(), args)
        }
        "cosh" if args.len() == 1 => {
            if args[0].is_zero() {
                return Expr::one();
            }
            if let Some(pos) = strip_leading_neg(&args[0]) {
                return Expr::call("cosh", vec![pos]);
            }
            Expr::Call("cosh".into(), args)
        }
        "tanh" if args.len() == 1 => {
            if args[0].is_zero() {
                return Expr::zero();
            }
            if let Some(pos) = strip_leading_neg(&args[0]) {
                return simplify_mul(&[Expr::int(-1), Expr::call("tanh", vec![pos])]);
            }
            Expr::Call("tanh".into(), args)
        }
        "abs" if args.len() == 1 => match &args[0] {
            Expr::Rat(r) => Expr::Rat(r.abs()),
            Expr::Float(f) => Expr::float(f.val().abs()),
            _ => Expr::Call("abs".into(), args),
        },
        "factorial" if args.len() == 1 => {
            if let Some(n) = args[0].as_i64()
                && (0..=200).contains(&n)
            {
                let mut acc = BigInt::one();
                for k in 2..=(n as u64) {
                    acc *= k;
                }
                return Expr::bigint(acc);
            }
            Expr::Call("factorial".into(), args)
        }
        "gamma" if args.len() == 1 => {
            if let Some(n) = args[0].as_i64()
                && (1..=200).contains(&n)
            {
                let mut acc = BigInt::one();
                for k in 2..=((n - 1) as u64) {
                    acc *= k;
                }
                return Expr::bigint(acc);
            }
            if let Expr::Rat(r) = &args[0]
                && *r == BigRational::new(1.into(), 2.into())
            {
                return Expr::sqrt(Expr::Const(MathConst::Pi));
            }
            Expr::Call("gamma".into(), args)
        }
        "binomial" if args.len() == 2 => {
            if let (Some(n), Some(k)) = (args[0].as_i64(), args[1].as_i64())
                && (0..=500).contains(&n)
            {
                if k < 0 || k > n {
                    return Expr::zero();
                }
                let k_eff = k.min(n - k) as u64;
                let mut res = BigInt::one();
                for i in 1..=k_eff {
                    res = (res * BigInt::from(n as u64 - k_eff + i)) / BigInt::from(i);
                }
                return Expr::bigint(res);
            }
            Expr::Call("binomial".into(), args)
        }
        "floor" if args.len() == 1 => match &args[0] {
            Expr::Rat(r) => Expr::bigint(r.floor().to_integer()),
            Expr::Float(f) => Expr::int(f.val().floor() as i64),
            _ => Expr::Call("floor".into(), args),
        },
        "ceil" if args.len() == 1 => match &args[0] {
            Expr::Rat(r) => Expr::bigint(r.ceil().to_integer()),
            Expr::Float(f) => Expr::int(f.val().ceil() as i64),
            _ => Expr::Call("ceil".into(), args),
        },
        _ => Expr::Call(name.to_string(), args),
    }
}

fn strip_leading_neg(expr: &Expr) -> Option<Expr> {
    match expr {
        Expr::Rat(r) if r.is_negative() => Some(Expr::Rat(-r)),
        Expr::Float(f) if f.val() < 0.0 => Some(Expr::float(-f.val())),
        Expr::Mul(fs) if !fs.is_empty() => match &fs[0] {
            Expr::Rat(r) if r.is_negative() => {
                let mut rest = Vec::new();
                let pos = -r;
                if !pos.is_one() {
                    rest.push(Expr::Rat(pos));
                }
                rest.extend(fs[1..].iter().cloned());
                Some(if rest.len() == 1 {
                    rest.into_iter().next().unwrap()
                } else {
                    Expr::Mul(rest)
                })
            }
            _ => None,
        },
        _ => None,
    }
}

fn exact_sin_pi(k: &BigRational) -> Option<Expr> {
    // Reduce k modulo 2 into [0, 2)
    let two = BigRational::from_integer(BigInt::from(2));
    let mut rem = k - &two * BigRational::from_integer((k / &two).floor().to_integer());
    if rem.is_negative() {
        rem += &two;
    }
    let sign = if rem > BigRational::one() {
        rem -= BigRational::one();
        -1
    } else {
        1
    };
    // Now rem in [0, 1]. Use sin(pi*(1-r)) = sin(pi*r) to map into [0, 1/2]
    let half = BigRational::new(1.into(), 2.into());
    if rem > half {
        rem = BigRational::one() - rem;
    }
    let val = if rem.is_zero() {
        Expr::zero()
    } else if rem == BigRational::new(1.into(), 6.into()) {
        Expr::rat(1, 2)
    } else if rem == BigRational::new(1.into(), 4.into()) {
        simplify(&Expr::div(Expr::sqrt(Expr::int(2)), Expr::int(2)))
    } else if rem == BigRational::new(1.into(), 3.into()) {
        simplify(&Expr::div(Expr::sqrt(Expr::int(3)), Expr::int(2)))
    } else if rem == half {
        Expr::one()
    } else {
        return None;
    };
    if sign < 0 && !val.is_zero() {
        Some(simplify_mul(&[Expr::int(-1), val]))
    } else {
        Some(val)
    }
}

fn exact_cos_pi(k: &BigRational) -> Option<Expr> {
    let shifted = BigRational::new(1.into(), 2.into()) - k;
    exact_sin_pi(&shifted)
}

/// Full algebraic expansion: distributes multiplication over sums and expands integer powers (fixpoint).
pub fn expand(expr: &Expr) -> Expr {
    let mut cur = simplify(expr);
    for _ in 0..6 {
        let next = simplify(&expand_rec(&cur));
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

fn expand_rec(expr: &Expr) -> Expr {
    match expr {
        Expr::Add(terms) => simplify(&Expr::Add(terms.iter().map(expand_rec).collect())),
        Expr::Mul(factors) => {
            let expanded: Vec<Expr> = factors.iter().map(expand_rec).collect();
            let mut acc = vec![Expr::one()];
            for f in expanded {
                let f_terms = match f {
                    Expr::Add(ts) => ts,
                    other => vec![other],
                };
                if acc.len() * f_terms.len() > 2000 {
                    // Guard against combinatorial blowup
                    return Expr::Mul(vec![
                        simplify(&Expr::Add(acc)),
                        simplify(&Expr::Add(f_terms)),
                    ]);
                }
                let mut next = Vec::with_capacity(acc.len() * f_terms.len());
                for a in &acc {
                    for b in &f_terms {
                        next.push(simplify_mul(&[a.clone(), b.clone()]));
                    }
                }
                acc = next;
            }
            simplify(&Expr::Add(acc))
        }
        Expr::Pow(base, exp) => {
            let eb = expand_rec(base);
            let ee = expand_rec(exp);
            if let Some(n) = ee.as_i64()
                && (2..=20).contains(&n)
                && matches!(eb, Expr::Add(_))
            {
                let mut acc = eb.clone();
                for _ in 1..n {
                    acc = expand_rec(&Expr::Mul(vec![acc, eb.clone()]));
                }
                return acc;
            }
            simplify_pow(&eb, &ee)
        }
        Expr::Call(name, args) => {
            Expr::Call(name.clone(), args.iter().map(expand_rec).collect())
        }
        Expr::Rel(op, l, r) => Expr::Rel(*op, Box::new(expand_rec(l)), Box::new(expand_rec(r))),
        _ => expr.clone(),
    }
}

/// Trigonometric expansion (angle sum and double angle).
pub fn trig_expand(expr: &Expr) -> Expr {
    let e = simplify(expr);
    let expanded = trig_expand_rec(&e);
    simplify(&expanded)
}

fn trig_expand_rec(expr: &Expr) -> Expr {
    match expr {
        Expr::Call(name, args) if args.len() == 1 => {
            let arg = trig_expand_rec(&args[0]);
            if name == "sin" || name == "cos" {
                // sin(a + b), cos(a + b)
                if let Expr::Add(ref terms) = arg
                    && terms.len() >= 2
                {
                    let a = terms[0].clone();
                    let b = if terms.len() == 2 {
                        terms[1].clone()
                    } else {
                        Expr::Add(terms[1..].to_vec())
                    };
                    let sa = trig_expand_rec(&Expr::call("sin", vec![a.clone()]));
                    let ca = trig_expand_rec(&Expr::call("cos", vec![a]));
                    let sb = trig_expand_rec(&Expr::call("sin", vec![b.clone()]));
                    let cb = trig_expand_rec(&Expr::call("cos", vec![b]));
                    return if name == "sin" {
                        simplify(&Expr::add(Expr::mul(sa, cb), Expr::mul(ca, sb)))
                    } else {
                        simplify(&Expr::sub(Expr::mul(ca, cb), Expr::mul(sa, sb)))
                    };
                }
                // sin(2*u) = 2*sin(u)*cos(u), cos(2*u) = cos(u)^2 - sin(u)^2
                if let Expr::Mul(ref fs) = arg
                    && let Some(Expr::Rat(r)) = fs.first()
                    && *r == BigRational::from_integer(2.into())
                {
                    let u = if fs.len() == 2 {
                        fs[1].clone()
                    } else {
                        Expr::Mul(fs[1..].to_vec())
                    };
                    let su = Expr::call("sin", vec![u.clone()]);
                    let cu = Expr::call("cos", vec![u]);
                    return if name == "sin" {
                        simplify(&Expr::Mul(vec![Expr::int(2), su, cu]))
                    } else {
                        simplify(&Expr::sub(Expr::pow(cu, Expr::int(2)), Expr::pow(su, Expr::int(2))))
                    };
                }
            }
            Expr::Call(name.clone(), vec![arg])
        }
        Expr::Add(ts) => Expr::Add(ts.iter().map(trig_expand_rec).collect()),
        Expr::Mul(fs) => Expr::Mul(fs.iter().map(trig_expand_rec).collect()),
        Expr::Pow(b, e) => Expr::Pow(Box::new(trig_expand_rec(b)), Box::new(trig_expand_rec(e))),
        _ => expr.clone(),
    }
}

// ============================================================================
// Exact Univariate Polynomial Ring Q[x]
// ============================================================================

/// Dense univariate polynomial over exact BigRational: coeffs[i] is coefficient of x^i.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Poly {
    pub coeffs: Vec<BigRational>,
}

impl Poly {
    pub fn zero() -> Self {
        Self { coeffs: vec![] }
    }

    pub fn constant(c: BigRational) -> Self {
        if c.is_zero() {
            Self::zero()
        } else {
            Self { coeffs: vec![c] }
        }
    }

    pub fn from_coeffs(mut coeffs: Vec<BigRational>) -> Self {
        while coeffs.last().is_some_and(Zero::is_zero) {
            coeffs.pop();
        }
        Self { coeffs }
    }

    pub fn is_zero(&self) -> bool {
        self.coeffs.is_empty()
    }

    pub fn degree(&self) -> usize {
        if self.coeffs.is_empty() {
            0
        } else {
            self.coeffs.len() - 1
        }
    }

    pub fn leading(&self) -> BigRational {
        self.coeffs.last().cloned().unwrap_or_else(BigRational::zero)
    }

    pub fn monic(&self) -> Self {
        if self.is_zero() {
            return Self::zero();
        }
        let lc = self.leading();
        Self::from_coeffs(self.coeffs.iter().map(|c| c / &lc).collect())
    }

    pub fn add(&self, other: &Self) -> Self {
        let n = self.coeffs.len().max(other.coeffs.len());
        let mut res = vec![BigRational::zero(); n];
        for (i, c) in self.coeffs.iter().enumerate() {
            res[i] += c;
        }
        for (i, c) in other.coeffs.iter().enumerate() {
            res[i] += c;
        }
        Self::from_coeffs(res)
    }

    pub fn sub(&self, other: &Self) -> Self {
        let n = self.coeffs.len().max(other.coeffs.len());
        let mut res = vec![BigRational::zero(); n];
        for (i, c) in self.coeffs.iter().enumerate() {
            res[i] += c;
        }
        for (i, c) in other.coeffs.iter().enumerate() {
            res[i] -= c;
        }
        Self::from_coeffs(res)
    }

    pub fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        let mut res = vec![BigRational::zero(); self.coeffs.len() + other.coeffs.len() - 1];
        for (i, a) in self.coeffs.iter().enumerate() {
            for (j, b) in other.coeffs.iter().enumerate() {
                res[i + j] += a * b;
            }
        }
        Self::from_coeffs(res)
    }

    pub fn scale(&self, s: &BigRational) -> Self {
        if s.is_zero() {
            return Self::zero();
        }
        Self::from_coeffs(self.coeffs.iter().map(|c| c * s).collect())
    }

    pub fn div_rem(&self, divisor: &Self) -> MathResult<(Self, Self)> {
        if divisor.is_zero() {
            return Err(MathError::Domain("Polynomial division by zero.".into()));
        }
        let mut rem = self.clone();
        let d_deg = divisor.degree();
        let d_lc = divisor.leading();
        if rem.is_zero() || rem.degree() < d_deg {
            return Ok((Self::zero(), rem));
        }
        let mut q = vec![BigRational::zero(); rem.degree() - d_deg + 1];
        while !rem.is_zero() && rem.degree() >= d_deg {
            let shift = rem.degree() - d_deg;
            let coeff = rem.leading() / &d_lc;
            q[shift] = coeff.clone();
            for (i, dc) in divisor.coeffs.iter().enumerate() {
                rem.coeffs[i + shift] -= &coeff * dc;
            }
            while rem.coeffs.last().is_some_and(Zero::is_zero) {
                rem.coeffs.pop();
            }
        }
        Ok((Self::from_coeffs(q), rem))
    }

    pub fn gcd(&self, other: &Self) -> Self {
        let mut a = self.clone();
        let mut b = other.clone();
        while !b.is_zero() {
            let Ok((_, r)) = a.div_rem(&b) else {
                break;
            };
            a = b;
            b = r;
        }
        a.monic()
    }

    pub fn derivative(&self) -> Self {
        if self.coeffs.len() <= 1 {
            return Self::zero();
        }
        let mut res = Vec::with_capacity(self.coeffs.len() - 1);
        for (i, c) in self.coeffs.iter().enumerate().skip(1) {
            res.push(c * BigRational::from_integer(BigInt::from(i)));
        }
        Self::from_coeffs(res)
    }

    pub fn eval_rat(&self, x: &BigRational) -> BigRational {
        let mut acc = BigRational::zero();
        for c in self.coeffs.iter().rev() {
            acc = acc * x + c;
        }
        acc
    }

    /// Extract exact univariate rational polynomial from an Expr.
    pub fn from_expr(expr: &Expr, var: &str) -> Option<Self> {
        let e = expand(expr);
        Self::from_expanded(&e, var)
    }

    fn from_expanded(expr: &Expr, var: &str) -> Option<Self> {
        match expr {
            Expr::Rat(r) => Some(Self::constant(r.clone())),
            Expr::Sym(s) if s == var => {
                Some(Self::from_coeffs(vec![BigRational::zero(), BigRational::one()]))
            }
            Expr::Add(terms) => {
                let mut acc = Self::zero();
                for t in terms {
                    acc = acc.add(&Self::from_expanded(t, var)?);
                }
                Some(acc)
            }
            Expr::Mul(factors) => {
                let mut acc = Self::constant(BigRational::one());
                for f in factors {
                    acc = acc.mul(&Self::from_expanded(f, var)?);
                }
                Some(acc)
            }
            Expr::Pow(base, exp) => {
                let n = exp.as_i64()?;
                if !(0..=60).contains(&n) {
                    return None;
                }
                let bp = Self::from_expanded(base, var)?;
                let mut acc = Self::constant(BigRational::one());
                for _ in 0..n {
                    acc = acc.mul(&bp);
                }
                Some(acc)
            }
            _ => None,
        }
    }

    pub fn to_expr(&self, var: &str) -> Expr {
        if self.is_zero() {
            return Expr::zero();
        }
        let mut terms = Vec::new();
        for (deg, c) in self.coeffs.iter().enumerate().rev() {
            if c.is_zero() {
                continue;
            }
            let term = match deg {
                0 => Expr::Rat(c.clone()),
                1 => {
                    if c.is_one() {
                        Expr::sym(var)
                    } else {
                        Expr::Mul(vec![Expr::Rat(c.clone()), Expr::sym(var)])
                    }
                }
                d => {
                    let xp = Expr::pow(Expr::sym(var), Expr::int(d as i64));
                    if c.is_one() {
                        xp
                    } else {
                        Expr::Mul(vec![Expr::Rat(c.clone()), xp])
                    }
                }
            };
            terms.push(term);
        }
        if terms.len() == 1 {
            terms.into_iter().next().unwrap()
        } else {
            Expr::Add(terms)
        }
    }

    /// Factor polynomial over Q[x] into (leading_coeff, Vec<(monic_irreducible_or_residual_factor, multiplicity)>).
    pub fn factor_over_q(&self) -> (BigRational, Vec<(Poly, usize)>) {
        if self.is_zero() {
            return (BigRational::zero(), vec![]);
        }
        if self.degree() == 0 {
            return (self.leading(), vec![]);
        }
        let lc = self.leading();
        let mut cur = self.monic();
        let mut factors: BTreeMap<Vec<BigRational>, usize> = BTreeMap::new();

        // 1. Pull out powers of x (root 0)
        let mut x_pow = 0usize;
        while !cur.is_zero() && cur.coeffs[0].is_zero() {
            x_pow += 1;
            cur.coeffs.remove(0);
        }
        if x_pow > 0 {
            factors.insert(vec![BigRational::zero(), BigRational::one()], x_pow);
        }

        // 2. Rational Root Theorem loop
        loop {
            if cur.degree() == 0 {
                break;
            }
            if cur.degree() == 1 {
                *factors.entry(cur.monic().coeffs).or_insert(0) += 1;
                cur = Poly::constant(BigRational::one());
                break;
            }
            if let Some(root) = find_rational_root(&cur) {
                let lin = Poly::from_coeffs(vec![-root.clone(), BigRational::one()]);
                if let Ok((q, r)) = cur.div_rem(&lin)
                    && r.is_zero()
                {
                    *factors.entry(lin.coeffs).or_insert(0) += 1;
                    cur = q.monic();
                    continue;
                }
            }
            break;
        }

        // 3. Check biquadratic x^4 + b*x^2 + c -> (x^2 - r1)(x^2 - r2)
        if cur.degree() == 4
            && cur.coeffs[1].is_zero()
            && cur.coeffs[3].is_zero()
        {
            let quad = Poly::from_coeffs(vec![
                cur.coeffs[0].clone(),
                cur.coeffs[2].clone(),
                cur.coeffs[4].clone(),
            ]);
            if let Some(r1) = find_rational_root(&quad) {
                let f1 = Poly::from_coeffs(vec![-r1.clone(), BigRational::zero(), BigRational::one()]);
                if let Ok((q, rem)) = cur.div_rem(&f1)
                    && rem.is_zero()
                {
                    *factors.entry(f1.coeffs).or_insert(0) += 1;
                    *factors.entry(q.monic().coeffs).or_insert(0) += 1;
                    cur = Poly::constant(BigRational::one());
                }
            }
        }

        // 4. Square-free decomposition for remaining irreducible / repeated nonlinear factors
        if cur.degree() >= 2 {
            let mut rem_sq = cur.clone();
            let g = rem_sq.gcd(&rem_sq.derivative());
            if g.degree() >= 1
                && g.degree() < rem_sq.degree()
                && let Ok((q, r)) = rem_sq.div_rem(&g)
                && r.is_zero()
            {
                let (_, f1) = q.factor_over_q();
                let (_, f2) = g.factor_over_q();
                for (p, m) in f1.into_iter().chain(f2) {
                    *factors.entry(p.monic().coeffs).or_insert(0) += m;
                }
                rem_sq = Poly::constant(BigRational::one());
            }
            if rem_sq.degree() >= 1 {
                *factors.entry(rem_sq.monic().coeffs).or_insert(0) += 1;
            }
        }

        let mut list: Vec<(Poly, usize)> = factors
            .into_iter()
            .map(|(cs, m)| (Poly::from_coeffs(cs), m))
            .collect();
        list.sort_by_key(|(p, _)| (p.degree(), p.coeffs.clone()));
        (lc, list)
    }
}

fn find_rational_root(p: &Poly) -> Option<BigRational> {
    if p.is_zero() || p.degree() == 0 {
        return None;
    }
    if p.coeffs[0].is_zero() {
        return Some(BigRational::zero());
    }
    // Clear denominators to get integer polynomial
    let mut lcm_den = BigInt::one();
    for c in &p.coeffs {
        lcm_den = lcm_den.lcm(c.denom());
    }
    let int_coeffs: Vec<BigInt> = p
        .coeffs
        .iter()
        .map(|c| (c * BigRational::from_integer(lcm_den.clone())).to_integer())
        .collect();
    let a0 = int_coeffs.first()?.abs().to_u64()?;
    let an = int_coeffs.last()?.abs().to_u64()?;
    if a0 == 0 {
        return Some(BigRational::zero());
    }
    if a0 > 10_000_000 || an > 10_000_000 {
        return None;
    }
    let p_divs = small_divisors(a0);
    let q_divs = small_divisors(an);
    for &num in &p_divs {
        for &den in &q_divs {
            if num.gcd(&den) != 1 {
                continue;
            }
            let cand_pos = BigRational::new(BigInt::from(num), BigInt::from(den));
            if p.eval_rat(&cand_pos).is_zero() {
                return Some(cand_pos);
            }
            let cand_neg = -cand_pos;
            if p.eval_rat(&cand_neg).is_zero() {
                return Some(cand_neg);
            }
        }
    }
    None
}

fn small_divisors(n: u64) -> Vec<u64> {
    let mut small = Vec::new();
    let mut large = Vec::new();
    let mut d = 1u64;
    while d * d <= n {
        if n.is_multiple_of(d) {
            small.push(d);
            if d * d != n {
                large.push(n / d);
            }
        }
        d += 1;
        if small.len() > 256 {
            break;
        }
    }
    small.extend(large.into_iter().rev());
    small
}

/// Factor an expression symbolically (univariate Q[x] polynomial factoring + algebraic patterns).
pub fn factor(expr: &Expr, var_hint: Option<&str>) -> Expr {
    let e = simplify(expr);
    let vars = e.free_symbols();
    let target_var = var_hint
        .map(String::from)
        .or_else(|| if vars.len() == 1 { vars.into_iter().next() } else { None });

    if let Some(ref var) = target_var
        && let Some(poly) = Poly::from_expr(&e, var)
        && poly.degree() >= 1
    {
        let (lc, factors) = poly.factor_over_q();
        let mut parts = Vec::new();
        if !lc.is_one() {
            parts.push(Expr::Rat(lc));
        }
        for (fp, mult) in factors {
            let fe = fp.to_expr(var);
            if mult == 1 {
                parts.push(fe);
            } else {
                parts.push(Expr::pow(fe, Expr::int(mult as i64)));
            }
        }
        return if parts.is_empty() {
            Expr::one()
        } else if parts.len() == 1 {
            parts.into_iter().next().unwrap()
        } else {
            Expr::Mul(parts)
        };
    }

    // Difference of squares pattern: a^2 - b^2 -> (a - b)*(a + b)
    if let Expr::Add(ref terms) = e
        && terms.len() == 2
    {
        if let (Some(a), Some(b)) = (extract_square_root_term(&terms[0]), extract_neg_square_root_term(&terms[1])) {
            return Expr::Mul(vec![simplify(&Expr::sub(a.clone(), b.clone())), simplify(&Expr::add(a, b))]);
        }
        if let (Some(a), Some(b)) = (extract_square_root_term(&terms[1]), extract_neg_square_root_term(&terms[0])) {
            return Expr::Mul(vec![simplify(&Expr::sub(a.clone(), b.clone())), simplify(&Expr::add(a, b))]);
        }
    }

    e
}

fn extract_square_root_term(expr: &Expr) -> Option<Expr> {
    match expr {
        Expr::Pow(b, e) if e.as_i64() == Some(2) => Some((**b).clone()),
        Expr::Rat(r) if r.is_positive() => {
            let sq = simplify_pow(expr, &Expr::rat(1, 2));
            if matches!(sq, Expr::Rat(_)) { Some(sq) } else { None }
        }
        _ => None,
    }
}

fn extract_neg_square_root_term(expr: &Expr) -> Option<Expr> {
    let pos = strip_leading_neg(expr)?;
    extract_square_root_term(&pos)
}

/// Split an expression into numerator and denominator `(num, den)`.
pub fn as_num_den(expr: &Expr) -> (Expr, Expr) {
    let e = simplify(expr);
    match e {
        Expr::Rat(r) => (Expr::bigint(r.numer().clone()), Expr::bigint(r.denom().clone())),
        Expr::Pow(b, exp) => {
            if let Expr::Rat(r) = exp.as_ref()
                && r.is_negative()
            {
                let pos = -r;
                return (
                    Expr::one(),
                    if pos.is_one() {
                        (*b).clone()
                    } else {
                        Expr::pow(*b, Expr::Rat(pos))
                    },
                );
            }
            (Expr::Pow(b, exp), Expr::one())
        }
        Expr::Mul(fs) => {
            let mut nums = Vec::new();
            let mut dens = Vec::new();
            for f in fs {
                let (n, d) = as_num_den(&f);
                if !n.is_one() {
                    nums.push(n);
                }
                if !d.is_one() {
                    dens.push(d);
                }
            }
            let num = if nums.is_empty() {
                Expr::one()
            } else {
                simplify(&Expr::Mul(nums))
            };
            let den = if dens.is_empty() {
                Expr::one()
            } else {
                simplify(&Expr::Mul(dens))
            };
            (num, den)
        }
        Expr::Add(terms) => {
            // Put sum of fractions over common denominator
            let mut cur_n = Expr::zero();
            let mut cur_d = Expr::one();
            for t in terms {
                let (tn, td) = as_num_den(&t);
                if td == cur_d {
                    cur_n = simplify(&Expr::add(cur_n, tn));
                } else {
                    cur_n = simplify(&Expr::add(
                        Expr::mul(cur_n, td.clone()),
                        Expr::mul(tn, cur_d.clone()),
                    ));
                    cur_d = simplify(&Expr::mul(cur_d, td));
                }
            }
            (cur_n, cur_d)
        }
        other => (other, Expr::one()),
    }
}

/// Put sums of fractions over a common denominator.
pub fn together(expr: &Expr) -> Expr {
    let (n, d) = as_num_den(expr);
    simplify(&Expr::div(n, d))
}

/// Cancel common polynomial factors between numerator and denominator.
pub fn cancel(expr: &Expr, var_hint: Option<&str>) -> Expr {
    let (n, d) = as_num_den(expr);
    let vars = expr.free_symbols();
    let target = var_hint
        .map(String::from)
        .or_else(|| if vars.len() == 1 { vars.into_iter().next() } else { None });
    if let Some(var) = target
        && let (Some(pn), Some(pd)) = (Poly::from_expr(&n, &var), Poly::from_expr(&d, &var))
        && !pd.is_zero()
    {
        let g = pn.gcd(&pd);
        if g.degree() >= 1
            && let (Ok((qn, _)), Ok((qd, _))) = (pn.div_rem(&g), pd.div_rem(&g))
        {
            return simplify(&Expr::div(qn.to_expr(&var), qd.to_expr(&var)));
        }
    }
    simplify(&Expr::div(n, d))
}

/// Partial fraction decomposition over Q(x) for rational functions P(x)/Q(x).
pub fn apart(expr: &Expr, var: &str) -> MathResult<Expr> {
    let (n_expr, d_expr) = as_num_den(expr);
    let pn = Poly::from_expr(&n_expr, var)
        .ok_or_else(|| MathError::Eval(format!("Numerator is not a rational polynomial in '{var}'.")))?;
    let pd = Poly::from_expr(&d_expr, var)
        .ok_or_else(|| MathError::Eval(format!("Denominator is not a rational polynomial in '{var}'.")))?;
    if pd.is_zero() {
        return Err(MathError::Domain("Division by zero in partial fraction decomposition.".into()));
    }
    let (quot, rem) = pn.div_rem(&pd)?;
    if rem.is_zero() {
        return Ok(quot.to_expr(var));
    }

    let (lc, factors) = pd.factor_over_q();
    let rem_scaled = rem.scale(&lc.recip());

    // Build unknown partial fraction terms: for each factor f^m of degree d, add (c_{0} + ... + c_{d-1} x^{d-1}) / f^k for k=1..=m
    let mut basis_polys: Vec<(Poly, usize, usize)> = Vec::new(); // (factor_poly, power_k, term_deg)
    let mut prod_all = Poly::constant(BigRational::one());
    for (fp, mult) in &factors {
        for _ in 0..*mult {
            prod_all = prod_all.mul(fp);
        }
    }

    for (fp, mult) in &factors {
        let d = fp.degree();
        for k in 1..=*mult {
            for j in 0..d {
                basis_polys.push((fp.clone(), k, j));
            }
        }
    }

    let num_vars = basis_polys.len();
    let deg_den = prod_all.degree();
    if num_vars == 0 || num_vars != deg_den {
        return Ok(simplify(expr));
    }

    // Build exact linear system A * c = rem_scaled
    let mut mat = vec![vec![BigRational::zero(); num_vars + 1]; deg_den];
    for (col, (fp, k, j)) in basis_polys.iter().enumerate() {
        let mut fp_k = Poly::constant(BigRational::one());
        for _ in 0..*k {
            fp_k = fp_k.mul(fp);
        }
        let (cofactor, _) = prod_all.div_rem(&fp_k)?;
        let mut xj = vec![BigRational::zero(); *j + 1];
        xj[*j] = BigRational::one();
        let col_poly = cofactor.mul(&Poly::from_coeffs(xj));
        for row in 0..deg_den {
            if row < col_poly.coeffs.len() {
                mat[row][col] = col_poly.coeffs[row].clone();
            }
        }
    }
    for row in 0..deg_den {
        if row < rem_scaled.coeffs.len() {
            mat[row][num_vars] = rem_scaled.coeffs[row].clone();
        }
    }

    let coeffs = solve_rat_linear_unique(&mut mat)?;

    // Assemble resulting partial fraction sum
    let mut result_terms = Vec::new();
    if !quot.is_zero() {
        result_terms.push(quot.to_expr(var));
    }

    let mut idx = 0usize;
    for (fp, mult) in &factors {
        let d = fp.degree();
        for k in 1..=*mult {
            let slice = coeffs[idx..idx + d].to_vec();
            idx += d;
            let num_p = Poly::from_coeffs(slice);
            if num_p.is_zero() {
                continue;
            }
            let num_e = num_p.to_expr(var);
            let den_base = fp.to_expr(var);
            let den_e = if k == 1 {
                den_base
            } else {
                Expr::pow(den_base, Expr::int(k as i64))
            };
            result_terms.push(simplify(&Expr::div(num_e, den_e)));
        }
    }

    if result_terms.is_empty() {
        Ok(Expr::zero())
    } else if result_terms.len() == 1 {
        Ok(result_terms.into_iter().next().unwrap())
    } else {
        Ok(Expr::Add(result_terms))
    }
}

/// Exact Gaussian elimination for n x (n+1) BigRational augmented matrix.
pub fn solve_rat_linear_unique(aug: &mut [Vec<BigRational>]) -> MathResult<Vec<BigRational>> {
    let n = aug.len();
    for col in 0..n {
        let pivot = (col..n).find(|&r| !aug[r][col].is_zero());
        let Some(p_row) = pivot else {
            return Err(MathError::Eval("Singular linear system encountered.".into()));
        };
        aug.swap(col, p_row);
        let pv = aug[col][col].clone();
        for cell in &mut aug[col][col..=n] {
            *cell = &*cell / &pv;
        }
        for r in 0..n {
            if r != col && !aug[r][col].is_zero() {
                let factor = aug[r][col].clone();
                for c in col..=n {
                    let sub = &factor * &aug[col][c];
                    aug[r][c] -= sub;
                }
            }
        }
    }
    Ok((0..n).map(|r| aug[r][n].clone()).collect())
}

/// Complete the square for a quadratic polynomial a*x^2 + b*x + c -> a*(x + b/(2a))^2 + (c - b^2/(4a)).
pub fn complete_square(expr: &Expr, var: &str) -> MathResult<(Expr, Vec<String>)> {
    let poly = Poly::from_expr(expr, var)
        .ok_or_else(|| MathError::Eval(format!("Expression is not a polynomial in '{var}'.")))?;
    if poly.degree() != 2 {
        return Err(MathError::Domain(format!(
            "complete_square requires degree 2 polynomial in '{var}', got degree {}.",
            poly.degree()
        )));
    }
    let c = poly.coeffs[0].clone();
    let b = poly.coeffs[1].clone();
    let a = poly.coeffs[2].clone();
    let two = BigRational::from_integer(2.into());
    let four = BigRational::from_integer(4.into());
    let h = &b / (&two * &a);
    let k = &c - (&b * &b) / (&four * &a);

    let shifted = simplify(&Expr::add(Expr::sym(var), Expr::Rat(h.clone())));
    let sq_term = if a.is_one() {
        Expr::pow(shifted, Expr::int(2))
    } else {
        Expr::Mul(vec![Expr::Rat(a.clone()), Expr::pow(shifted, Expr::int(2))])
    };
    let res = if k.is_zero() {
        sq_term
    } else {
        Expr::Add(vec![sq_term, Expr::Rat(k.clone())])
    };
    let steps = vec![
        format!("Identify quadratic coefficients: a = {a}, b = {b}, c = {c}"),
        format!("Compute vertex shift h = b/(2a) = {h}"),
        format!("Compute constant offset k = c - b^2/(4a) = {k}"),
        format!("Completed square form: {}", to_pretty(&res)),
    ];
    Ok((res, steps))
}

/// Collect terms by powers of `var`.
pub fn collect(expr: &Expr, var: &str) -> Expr {
    if let Some(p) = Poly::from_expr(expr, var) {
        return p.to_expr(var);
    }
    expand(expr)
}

/// Step-by-step algebraic simplification walkthrough.
pub fn step_by_step_simplify(expr: &Expr) -> (Expr, Vec<String>) {
    let mut steps = vec![format!("Original expression: {}", to_pretty(expr))];
    let s1 = simplify(expr);
    if to_pretty(&s1) != to_pretty(expr) {
        steps.push(format!("Combine like terms, exact rationals, and identities: {}", to_pretty(&s1)));
    }
    let exp = expand(&s1);
    let best = if exp.node_count() < s1.node_count() {
        steps.push(format!("Expand and cancel terms: {}", to_pretty(&exp)));
        exp
    } else {
        s1
    };
    let canc = cancel(&best, None);
    let final_expr = if canc.node_count() < best.node_count() {
        steps.push(format!("Cancel common rational/polynomial factors: {}", to_pretty(&canc)));
        canc
    } else {
        best
    };
    if steps.len() == 1 {
        steps.push("Expression is already in canonical simplified form.".into());
    }
    (final_expr, steps)
}

/// Extract `(a, b, d)` from `a + b*sqrt(d)` where `a, b, d` are exact rationals (`b != 0`, `d > 0`).
fn parse_surd_binomial(e: &Expr) -> Option<(BigRational, BigRational, BigRational)> {
    let Expr::Add(terms) = e else {
        // Pure b*sqrt(d) case
        if let Some((b, d)) = parse_surd_term(e) {
            return Some((BigRational::zero(), b, d));
        }
        return None;
    };
    if terms.len() != 2 {
        return None;
    }
    if let (Some(a), Some((b, d))) = (terms[0].as_rational(), parse_surd_term(&terms[1])) {
        return Some((a.clone(), b, d));
    }
    if let (Some(a), Some((b, d))) = (terms[1].as_rational(), parse_surd_term(&terms[0])) {
        return Some((a.clone(), b, d));
    }
    None
}

fn parse_surd_term(e: &Expr) -> Option<(BigRational, BigRational)> {
    if let Expr::Pow(b, ex) = e
        && *ex.as_ref() == Expr::rat(1, 2)
        && let Some(d) = b.as_rational()
        && d.is_positive()
    {
        return Some((BigRational::one(), d.clone()));
    }
    if let Expr::Mul(fs) = e
        && fs.len() == 2
    {
        if let (Some(c), Expr::Pow(b, ex)) = (fs[0].as_rational(), &fs[1])
            && *ex.as_ref() == Expr::rat(1, 2)
            && let Some(d) = b.as_rational()
            && d.is_positive()
        {
            return Some((c.clone(), d.clone()));
        }
        if let (Some(c), Expr::Pow(b, ex)) = (fs[1].as_rational(), &fs[0])
            && *ex.as_ref() == Expr::rat(1, 2)
            && let Some(d) = b.as_rational()
            && d.is_positive()
        {
            return Some((c.clone(), d.clone()));
        }
    }
    None
}

fn rationalize_surd_denom(denom: &Expr) -> Option<Expr> {
    let (a, b, d) = parse_surd_binomial(denom)?;
    let norm = &a * &a - &b * &b * &d;
    if norm.is_zero() {
        return None;
    }
    let rad = Expr::Pow(Box::new(Expr::Rat(d)), Box::new(Expr::rat(1, 2)));
    let c1 = a / &norm;
    let c2 = -b / &norm;
    if c1.is_zero() {
        return Some(simplify_mul(&[Expr::Rat(c2), rad]));
    }
    Some(simplify_add(&[Expr::Rat(c1), simplify_mul(&[Expr::Rat(c2), rad])]))
}

/// Structural AST complexity score used by `full_simplify` and `trig_simplify`.
pub fn ast_complexity(e: &Expr) -> usize {
    match e {
        Expr::Rat(r) => 1 + usize::from(!r.is_integer()),
        Expr::Float(_) | Expr::Const(_) | Expr::Sym(_) => 1,
        Expr::Add(ts) => 1 + ts.iter().map(ast_complexity).sum::<usize>(),
        Expr::Mul(fs) => 1 + fs.iter().map(ast_complexity).sum::<usize>(),
        Expr::Pow(b, ex) => 2 + ast_complexity(b) + ast_complexity(ex),
        Expr::Call(_, args) => 3 + args.iter().map(ast_complexity).sum::<usize>(),
        Expr::Rel(_, l, r) => 2 + ast_complexity(l) + ast_complexity(r),
        Expr::List(xs) => 1 + xs.iter().map(ast_complexity).sum::<usize>(),
        Expr::Matrix(rows) => 2 + rows.iter().flatten().map(ast_complexity).sum::<usize>(),
    }
}

fn trig_to_sin_cos(e: &Expr) -> Expr {
    match e {
        Expr::Call(name, args) if args.len() == 1 => {
            let u = trig_to_sin_cos(&args[0]);
            match name.as_str() {
                "tan" => Expr::div(Expr::call("sin", vec![u.clone()]), Expr::call("cos", vec![u])),
                "cot" => Expr::div(Expr::call("cos", vec![u.clone()]), Expr::call("sin", vec![u])),
                "sec" => Expr::div(Expr::one(), Expr::call("cos", vec![u])),
                "csc" => Expr::div(Expr::one(), Expr::call("sin", vec![u])),
                _ => Expr::Call(name.clone(), vec![u]),
            }
        }
        Expr::Add(ts) => Expr::Add(ts.iter().map(trig_to_sin_cos).collect()),
        Expr::Mul(fs) => Expr::Mul(fs.iter().map(trig_to_sin_cos).collect()),
        Expr::Pow(b, ex) => Expr::Pow(Box::new(trig_to_sin_cos(b)), Box::new(trig_to_sin_cos(ex))),
        Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(trig_to_sin_cos).collect()),
        _ => e.clone(),
    }
}

fn trig_local_rules(e: &Expr) -> Expr {
    match e {
        Expr::Add(ts) => {
            let sts: Vec<Expr> = ts.iter().map(trig_local_rules).collect();
            let s = simplify(&Expr::Add(sts));
            if let Expr::Add(ref items) = s {
                // 1 - sin(u)^2 -> cos(u)^2, 1 - cos(u)^2 -> sin(u)^2
                // 1 + sinh(u)^2 -> cosh(u)^2, cosh(u)^2 - 1 -> sinh(u)^2
                // cos(u)^2 - sin(u)^2 -> cos(2u)
                if items.len() == 2 {
                    let (a, b) = (&items[0], &items[1]);
                    if let Some(u) = match_trig_sq_coeff(a, b, "sin", 1, -1) {
                        return simplify(&Expr::pow(Expr::call("cos", vec![u]), Expr::int(2)));
                    }
                    if let Some(u) = match_trig_sq_coeff(a, b, "cos", 1, -1) {
                        return simplify(&Expr::pow(Expr::call("sin", vec![u]), Expr::int(2)));
                    }
                    if let Some(u) = match_trig_sq_coeff(a, b, "sinh", 1, 1) {
                        return simplify(&Expr::pow(Expr::call("cosh", vec![u]), Expr::int(2)));
                    }
                    if let Some(u) = match_trig_sq_coeff(a, b, "cosh", -1, 1) {
                        return simplify(&Expr::pow(Expr::call("sinh", vec![u]), Expr::int(2)));
                    }
                    if let Some(u) = match_trig_sq_pair(a, b, "cos", "sin", 1, -1) {
                        return simplify(&Expr::call("cos", vec![simplify(&Expr::mul(Expr::int(2), u))]));
                    }
                    if let Some(u) = match_trig_sq_pair(a, b, "sin", "cos", -1, 1) {
                        return simplify(&Expr::call("cos", vec![simplify(&Expr::mul(Expr::int(2), u))]));
                    }
                    if let Some(u) = match_trig_sq_pair(a, b, "sec", "tan", 1, -1) {
                        let _ = u;
                        return Expr::one();
                    }
                    if let Some(u) = match_trig_sq_pair(a, b, "csc", "cot", 1, -1) {
                        let _ = u;
                        return Expr::one();
                    }
                }
            }
            s
        }
        Expr::Mul(fs) => {
            let sfs: Vec<Expr> = fs.iter().map(trig_local_rules).collect();
            let s = simplify(&Expr::Mul(sfs));
            // 2*sin(u)*cos(u) -> sin(2*u)
            if let Expr::Mul(ref items) = s {
                let mut coeff = BigRational::one();
                let mut sin_u: Option<Expr> = None;
                let mut cos_u: Option<Expr> = None;
                let mut rest = Vec::new();
                for it in items {
                    if let Some(r) = it.as_rational() {
                        coeff *= r;
                    } else if sin_u.is_none()
                        && let Expr::Call(n, a) = it
                        && n == "sin"
                        && a.len() == 1
                    {
                        sin_u = Some(a[0].clone());
                    } else if cos_u.is_none()
                        && let Expr::Call(n, a) = it
                        && n == "cos"
                        && a.len() == 1
                    {
                        cos_u = Some(a[0].clone());
                    } else {
                        rest.push(it.clone());
                    }
                }
                if let (Some(su), Some(cu)) = (sin_u, cos_u)
                    && su == cu
                {
                    let half = coeff / BigRational::from_integer(BigInt::from(2));
                    let mut out = Vec::new();
                    if !half.is_one() {
                        out.push(Expr::Rat(half));
                    }
                    out.push(Expr::call("sin", vec![simplify(&Expr::mul(Expr::int(2), su))]));
                    out.extend(rest);
                    return simplify(&if out.len() == 1 { out.pop().unwrap() } else { Expr::Mul(out) });
                }
            }
            s
        }
        Expr::Pow(b, ex) => simplify(&Expr::Pow(Box::new(trig_local_rules(b)), Box::new(trig_local_rules(ex)))),
        Expr::Call(n, args) => simplify(&Expr::Call(n.clone(), args.iter().map(trig_local_rules).collect())),
        _ => e.clone(),
    }
}

fn match_trig_sq_coeff(a: &Expr, b: &Expr, fname: &str, c_const: i64, c_trig: i64) -> Option<Expr> {
    let check = |c: &Expr, t: &Expr| -> Option<Expr> {
        if c.as_i64() != Some(c_const) {
            return None;
        }
        let (rc, fc, base) = split_numeric_coeff(t);
        if fc.is_some() || rc != BigRational::from_integer(BigInt::from(c_trig)) {
            return None;
        }
        if let Expr::Pow(pb, pe) = base
            && pe.as_i64() == Some(2)
            && let Expr::Call(n, args) = pb.as_ref()
            && n == fname
            && args.len() == 1
        {
            return Some(args[0].clone());
        }
        None
    };
    check(a, b).or_else(|| check(b, a))
}

fn match_trig_sq_pair(a: &Expr, b: &Expr, f1: &str, f2: &str, c1: i64, c2: i64) -> Option<Expr> {
    let extract = |t: &Expr, fname: &str, coeff: i64| -> Option<Expr> {
        let (rc, fc, base) = split_numeric_coeff(t);
        if fc.is_some() || rc != BigRational::from_integer(BigInt::from(coeff)) {
            return None;
        }
        if let Expr::Pow(pb, pe) = base
            && pe.as_i64() == Some(2)
            && let Expr::Call(n, args) = pb.as_ref()
            && n == fname
            && args.len() == 1
        {
            return Some(args[0].clone());
        }
        None
    };
    if let (Some(u1), Some(u2)) = (extract(a, f1, c1), extract(b, f2, c2))
        && u1 == u2
    {
        return Some(u1);
    }
    if let (Some(u1), Some(u2)) = (extract(b, f1, c1), extract(a, f2, c2))
        && u1 == u2
    {
        return Some(u1);
    }
    None
}

/// Trigonometric & hyperbolic simplification (Pythagorean, double-angle, tan/sec/csc/cot ratios).
pub fn trig_simplify(expr: &Expr) -> Expr {
    let base = simplify(expr);
    let mut best = trig_local_rules(&base);
    let sc_raw = trig_to_sin_cos(&base);
    let sc = cancel(&together(&trig_local_rules(&simplify(&sc_raw))), None);
    let sc2 = trig_local_rules(&simplify(&expand(&sc)));
    for cand in [sc, sc2] {
        if ast_complexity(&cand) < ast_complexity(&best) {
            best = cand;
        }
    }
    best
}

/// Trigonometric power reduction and product-to-sum identities.
pub fn trig_reduce(expr: &Expr) -> Expr {
    let e = simplify(expr);
    match e {
        Expr::Pow(b, ex) if ex.as_i64() == Some(2) => {
            if let Expr::Call(n, args) = b.as_ref()
                && args.len() == 1
            {
                let two_u = simplify(&Expr::mul(Expr::int(2), args[0].clone()));
                if n == "sin" {
                    return simplify(&Expr::div(Expr::sub(Expr::one(), Expr::call("cos", vec![two_u])), Expr::int(2)));
                }
                if n == "cos" {
                    return simplify(&Expr::div(Expr::add(Expr::one(), Expr::call("cos", vec![two_u])), Expr::int(2)));
                }
            }
            Expr::Pow(b, ex)
        }
        Expr::Mul(fs) => {
            let mut trig_idx: Vec<(usize, String, Expr)> = Vec::new();
            for (i, f) in fs.iter().enumerate() {
                if let Expr::Call(n, args) = f
                    && args.len() == 1
                    && (n == "sin" || n == "cos")
                {
                    trig_idx.push((i, n.clone(), args[0].clone()));
                }
            }
            if trig_idx.len() >= 2 {
                let (i1, ref n1, ref u) = trig_idx[0];
                let (i2, ref n2, ref v) = trig_idx[1];
                let sum_uv = simplify(&Expr::add(u.clone(), v.clone()));
                let dif_uv = simplify(&Expr::sub(u.clone(), v.clone()));
                let prod_sum = match (n1.as_str(), n2.as_str()) {
                    ("sin", "cos") => Expr::div(
                        Expr::add(Expr::call("sin", vec![sum_uv]), Expr::call("sin", vec![dif_uv])),
                        Expr::int(2),
                    ),
                    ("cos", "sin") => Expr::div(
                        Expr::sub(Expr::call("sin", vec![sum_uv]), Expr::call("sin", vec![dif_uv])),
                        Expr::int(2),
                    ),
                    ("cos", "cos") => Expr::div(
                        Expr::add(Expr::call("cos", vec![dif_uv]), Expr::call("cos", vec![sum_uv])),
                        Expr::int(2),
                    ),
                    ("sin", "sin") => Expr::div(
                        Expr::sub(Expr::call("cos", vec![dif_uv]), Expr::call("cos", vec![sum_uv])),
                        Expr::int(2),
                    ),
                    _ => return Expr::Mul(fs),
                };
                let mut rest: Vec<Expr> = fs
                    .iter()
                    .enumerate()
                    .filter(|(idx, _)| *idx != i1 && *idx != i2)
                    .map(|(_, x)| trig_reduce(x))
                    .collect();
                rest.push(simplify(&prod_sum));
                return simplify(&expand(&Expr::Mul(rest)));
            }
            simplify(&Expr::Mul(fs.into_iter().map(|f| trig_reduce(&f)).collect()))
        }
        Expr::Add(ts) => simplify(&Expr::Add(ts.into_iter().map(|t| trig_reduce(&t)).collect())),
        Expr::Call(n, args) => simplify(&Expr::Call(n, args.into_iter().map(|a| trig_reduce(&a)).collect())),
        other => other,
    }
}

/// Combine logarithmic sums (`a*ln(x) + b*ln(y) -> ln(x^a * y^b)`) and exponential products (`exp(a)*exp(b) -> exp(a+b)`).
pub fn log_combine(expr: &Expr) -> Expr {
    let e = simplify(expr);
    match e {
        Expr::Add(ts) => {
            let mut log_factors = Vec::new();
            let mut other_terms = Vec::new();
            for t in ts {
                let lt = log_combine(&t);
                let (rc, fc, base) = split_numeric_coeff(&lt);
                if fc.is_none()
                    && let Expr::Call(ref n, ref args) = base
                    && (n == "ln" || n == "log")
                    && args.len() == 1
                {
                    let powered = if rc.is_one() {
                        args[0].clone()
                    } else {
                        simplify(&Expr::pow(args[0].clone(), Expr::Rat(rc)))
                    };
                    log_factors.push(powered);
                } else {
                    other_terms.push(lt);
                }
            }
            if log_factors.len() >= 2 {
                let arg = simplify(&Expr::Mul(log_factors));
                other_terms.push(Expr::call("ln", vec![arg]));
            } else if let Some(single) = log_factors.pop() {
                other_terms.push(Expr::call("ln", vec![single]));
            }
            simplify(&if other_terms.len() == 1 {
                other_terms.pop().unwrap()
            } else {
                Expr::Add(other_terms)
            })
        }
        Expr::Mul(fs) => {
            let mut exp_args = Vec::new();
            let mut other_fs = Vec::new();
            for f in fs {
                let lf = log_combine(&f);
                if let Expr::Call(ref n, ref args) = lf
                    && n == "exp"
                    && args.len() == 1
                {
                    exp_args.push(args[0].clone());
                } else {
                    other_fs.push(lf);
                }
            }
            if exp_args.len() >= 2 {
                other_fs.push(Expr::call("exp", vec![simplify(&Expr::Add(exp_args))]));
            } else if let Some(single) = exp_args.pop() {
                other_fs.push(Expr::call("exp", vec![single]));
            }
            simplify(&if other_fs.len() == 1 {
                other_fs.pop().unwrap()
            } else {
                Expr::Mul(other_fs)
            })
        }
        Expr::Pow(b, ex) => simplify(&Expr::Pow(Box::new(log_combine(&b)), Box::new(log_combine(&ex)))),
        Expr::Call(n, args) => simplify(&Expr::Call(n, args.into_iter().map(|a| log_combine(&a)).collect())),
        other => other,
    }
}

/// Expand powers and logarithms (`(a*b)^k -> a^k * b^k`, `(a^m)^n -> a^(m*n)`, `ln(a*b) -> ln(a)+ln(b)`, `ln(a^k) -> k*ln(a)`).
pub fn power_expand(expr: &Expr) -> Expr {
    let e = simplify(expr);
    match e {
        Expr::Call(ref n, ref args) if (n == "ln" || n == "log") && args.len() == 1 => {
            let inner = power_expand(&args[0]);
            match inner {
                Expr::Mul(fs) => {
                    simplify(&Expr::Add(fs.into_iter().map(|f| power_expand(&Expr::call("ln", vec![f]))).collect()))
                }
                Expr::Pow(b, ex) => simplify(&Expr::mul(power_expand(&ex), power_expand(&Expr::call("ln", vec![*b])))),
                other => Expr::call("ln", vec![other]),
            }
        }
        Expr::Pow(b, ex) => {
            let pb = power_expand(&b);
            let pe = power_expand(&ex);
            match pb {
                Expr::Mul(fs) => {
                    simplify(&Expr::Mul(fs.into_iter().map(|f| power_expand(&Expr::pow(f, pe.clone()))).collect()))
                }
                Expr::Pow(ib, ie) => simplify(&Expr::pow(*ib, simplify(&Expr::mul(*ie, pe)))),
                other => simplify(&Expr::pow(other, pe)),
            }
        }
        Expr::Add(ts) => simplify(&Expr::Add(ts.into_iter().map(|t| power_expand(&t)).collect())),
        Expr::Mul(fs) => simplify(&Expr::Mul(fs.into_iter().map(|f| power_expand(&f)).collect())),
        Expr::Call(n, args) => simplify(&Expr::Call(n, args.into_iter().map(|a| power_expand(&a)).collect())),
        other => other,
    }
}

/// Multi-pass complexity-guided simplification (`FullSimplify`-style).
pub fn full_simplify(expr: &Expr) -> Expr {
    let mut best = simplify(expr);
    let mut best_cost = ast_complexity(&best);

    for _ in 0..4 {
        let candidates = [
            cancel(&best, None),
            together(&best),
            trig_simplify(&best),
            log_combine(&best),
            power_expand(&best),
            factor(&best, None),
            cancel(&expand(&best), None),
        ];
        let mut improved = false;
        for cand in candidates {
            let c = ast_complexity(&cand);
            if c < best_cost {
                best = cand;
                best_cost = c;
                improved = true;
            }
        }
        if !improved {
            break;
        }
    }
    best
}
