//! Canonical symbolic expression AST with exact BigRational, Complex64 evaluation, and substitution.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use num_bigint::BigInt;
use num_complex::Complex64;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use statrs::function::beta::beta as statrs_beta;
use statrs::function::erf::{erf as statrs_erf, erfc as statrs_erfc};
use statrs::function::gamma::{gamma as statrs_gamma, ln_gamma as statrs_ln_gamma};

use crate::safety::{MAX_AST_DEPTH, MAX_AST_NODES, MAX_FACTORIAL_N, MathError, MathResult};

/// Total-ordered f64 wrapper for use in canonical symbolic trees.
#[derive(Debug, Clone, Copy)]
pub struct OrderedF64(pub f64);

impl OrderedF64 {
    pub fn new(v: f64) -> Self {
        Self(if v == 0.0 { 0.0 } else { v })
    }
    pub fn val(self) -> f64 {
        self.0
    }
}

impl PartialEq for OrderedF64 {
    fn eq(&self, other: &Self) -> bool {
        self.0.total_cmp(&other.0) == Ordering::Equal
    }
}
impl Eq for OrderedF64 {}

impl PartialOrd for OrderedF64 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for OrderedF64 {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl Hash for OrderedF64 {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MathConst {
    Pi,
    E,
    I,
    Infinity,
    NegInfinity,
    ComplexInfinity,
    EulerGamma,
    GoldenRatio,
    Catalan,
    NaN,
}

impl MathConst {
    pub fn as_complex(self) -> Complex64 {
        match self {
            MathConst::Pi => Complex64::new(std::f64::consts::PI, 0.0),
            MathConst::E => Complex64::new(std::f64::consts::E, 0.0),
            MathConst::I => Complex64::new(0.0, 1.0),
            MathConst::Infinity => Complex64::new(f64::INFINITY, 0.0),
            MathConst::NegInfinity => Complex64::new(f64::NEG_INFINITY, 0.0),
            MathConst::ComplexInfinity => Complex64::new(f64::INFINITY, f64::INFINITY),
            MathConst::EulerGamma => Complex64::new(std::f64::consts::EULER_GAMMA, 0.0),
            MathConst::GoldenRatio => Complex64::new(std::f64::consts::GOLDEN_RATIO, 0.0),
            MathConst::Catalan => Complex64::new(0.915965594177219, 0.0),
            MathConst::NaN => Complex64::new(f64::NAN, 0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RelOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl RelOp {
    pub fn symbol(self) -> &'static str {
        match self {
            RelOp::Eq => "=",
            RelOp::Ne => "!=",
            RelOp::Lt => "<",
            RelOp::Le => "<=",
            RelOp::Gt => ">",
            RelOp::Ge => ">=",
        }
    }

    pub fn latex(self) -> &'static str {
        match self {
            RelOp::Eq => "=",
            RelOp::Ne => r"\neq",
            RelOp::Lt => "<",
            RelOp::Le => r"\le",
            RelOp::Gt => ">",
            RelOp::Ge => r"\ge",
        }
    }

    pub fn wolfram(self) -> &'static str {
        match self {
            RelOp::Eq => "==",
            RelOp::Ne => "!=",
            RelOp::Lt => "<",
            RelOp::Le => "<=",
            RelOp::Gt => ">",
            RelOp::Ge => ">=",
        }
    }
}

/// Core symbolic expression tree.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Expr {
    Rat(BigRational),
    Float(OrderedF64),
    Const(MathConst),
    Sym(String),
    Add(Vec<Expr>),
    Mul(Vec<Expr>),
    Pow(Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Rel(RelOp, Box<Expr>, Box<Expr>),
    List(Vec<Expr>),
    Matrix(Vec<Vec<Expr>>),
}

impl Expr {
    pub fn int(n: i64) -> Self {
        Expr::Rat(BigRational::from_integer(BigInt::from(n)))
    }

    pub fn bigint(n: BigInt) -> Self {
        Expr::Rat(BigRational::from_integer(n))
    }

    pub fn rat(num: i64, den: i64) -> Self {
        Expr::Rat(BigRational::new(BigInt::from(num), BigInt::from(den)))
    }

    pub fn float(v: f64) -> Self {
        Expr::Float(OrderedF64::new(v))
    }

    pub fn sym(s: impl Into<String>) -> Self {
        Expr::Sym(s.into())
    }

    pub fn zero() -> Self {
        Self::int(0)
    }

    pub fn one() -> Self {
        Self::int(1)
    }

    pub fn neg_one() -> Self {
        Self::int(-1)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn neg(e: Expr) -> Self {
        Expr::Mul(vec![Expr::int(-1), e])
    }

    #[allow(clippy::should_implement_trait)]
    pub fn add(a: Expr, b: Expr) -> Self {
        Expr::Add(vec![a, b])
    }

    #[allow(clippy::should_implement_trait)]
    pub fn sub(a: Expr, b: Expr) -> Self {
        Expr::Add(vec![a, Expr::neg(b)])
    }

    #[allow(clippy::should_implement_trait)]
    pub fn mul(a: Expr, b: Expr) -> Self {
        Expr::Mul(vec![a, b])
    }

    #[allow(clippy::should_implement_trait)]
    pub fn div(a: Expr, b: Expr) -> Self {
        Expr::Mul(vec![a, Expr::pow(b, Expr::int(-1))])
    }

    pub fn pow(base: Expr, exp: Expr) -> Self {
        Expr::Pow(Box::new(base), Box::new(exp))
    }

    pub fn call(name: impl Into<String>, args: Vec<Expr>) -> Self {
        Expr::Call(name.into(), args)
    }

    pub fn sqrt(e: Expr) -> Self {
        Expr::pow(e, Expr::rat(1, 2))
    }

    pub fn is_zero(&self) -> bool {
        match self {
            Expr::Rat(r) => r.is_zero(),
            Expr::Float(f) => f.val() == 0.0,
            _ => false,
        }
    }

    pub fn is_one(&self) -> bool {
        match self {
            Expr::Rat(r) => r.is_one(),
            Expr::Float(f) => (f.val() - 1.0).abs() == 0.0,
            _ => false,
        }
    }

    /// Returns true if the expression contains no floating-point approximations.
    pub fn is_exact(&self) -> bool {
        match self {
            Expr::Float(_) => false,
            Expr::Rat(_) | Expr::Const(_) | Expr::Sym(_) => true,
            Expr::Add(xs) | Expr::Mul(xs) | Expr::List(xs) => xs.iter().all(Expr::is_exact),
            Expr::Pow(a, b) | Expr::Rel(_, a, b) => a.is_exact() && b.is_exact(),
            Expr::Call(_, args) => args.iter().all(Expr::is_exact),
            Expr::Matrix(rows) => rows.iter().all(|r| r.iter().all(Expr::is_exact)),
        }
    }

    pub fn is_neg_one(&self) -> bool {
        match self {
            Expr::Rat(r) => r == &BigRational::from_integer(BigInt::from(-1)),
            Expr::Float(f) => f.val() == -1.0,
            _ => false,
        }
    }

    pub fn is_negative_number(&self) -> bool {
        match self {
            Expr::Rat(r) => r.is_negative(),
            Expr::Float(f) => f.val() < 0.0,
            _ => false,
        }
    }

    pub fn as_rational(&self) -> Option<&BigRational> {
        match self {
            Expr::Rat(r) => Some(r),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Expr::Rat(r) if r.is_integer() => r.numer().to_i64(),
            _ => None,
        }
    }

    pub fn is_constant(&self) -> bool {
        self.free_symbols().is_empty()
    }

    pub fn free_symbols(&self) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        self.collect_symbols(&mut set);
        set
    }

    fn collect_symbols(&self, out: &mut BTreeSet<String>) {
        match self {
            Expr::Sym(s) => {
                out.insert(s.clone());
            }
            Expr::Add(xs) | Expr::Mul(xs) | Expr::List(xs) => {
                for x in xs {
                    x.collect_symbols(out);
                }
            }
            Expr::Pow(a, b) | Expr::Rel(_, a, b) => {
                a.collect_symbols(out);
                b.collect_symbols(out);
            }
            Expr::Call(_, args) => {
                for a in args {
                    a.collect_symbols(out);
                }
            }
            Expr::Matrix(rows) => {
                for r in rows {
                    for c in r {
                        c.collect_symbols(out);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn contains_var(&self, var: &str) -> bool {
        match self {
            Expr::Sym(s) => s == var,
            Expr::Add(xs) | Expr::Mul(xs) | Expr::List(xs) => xs.iter().any(|x| x.contains_var(var)),
            Expr::Pow(a, b) | Expr::Rel(_, a, b) => a.contains_var(var) || b.contains_var(var),
            Expr::Call(_, args) => args.iter().any(|a| a.contains_var(var)),
            Expr::Matrix(rows) => rows.iter().any(|r| r.iter().any(|c| c.contains_var(var))),
            _ => false,
        }
    }

    pub fn depth(&self) -> usize {
        match self {
            Expr::Add(xs) | Expr::Mul(xs) | Expr::List(xs) => {
                1 + xs.iter().map(Expr::depth).max().unwrap_or(0)
            }
            Expr::Pow(a, b) | Expr::Rel(_, a, b) => 1 + a.depth().max(b.depth()),
            Expr::Call(_, args) => 1 + args.iter().map(Expr::depth).max().unwrap_or(0),
            Expr::Matrix(rows) => {
                1 + rows
                    .iter()
                    .flat_map(|r| r.iter().map(Expr::depth))
                    .max()
                    .unwrap_or(0)
            }
            _ => 1,
        }
    }

    pub fn node_count(&self) -> usize {
        match self {
            Expr::Add(xs) | Expr::Mul(xs) | Expr::List(xs) => {
                1 + xs.iter().map(Expr::node_count).sum::<usize>()
            }
            Expr::Pow(a, b) | Expr::Rel(_, a, b) => 1 + a.node_count() + b.node_count(),
            Expr::Call(_, args) => 1 + args.iter().map(Expr::node_count).sum::<usize>(),
            Expr::Matrix(rows) => {
                1 + rows
                    .iter()
                    .flat_map(|r| r.iter().map(Expr::node_count))
                    .sum::<usize>()
            }
            _ => 1,
        }
    }

    pub fn check_depth(&self) -> MathResult<()> {
        if self.depth() > MAX_AST_DEPTH {
            return Err(MathError::Safety(format!(
                "Expression nesting depth exceeds limit ({MAX_AST_DEPTH})."
            )));
        }
        if self.node_count() > MAX_AST_NODES {
            return Err(MathError::Safety(format!(
                "Expression node count exceeds limit ({MAX_AST_NODES})."
            )));
        }
        Ok(())
    }

    pub fn substitute(&self, map: &HashMap<String, Expr>) -> Expr {
        if map.is_empty() {
            return self.clone();
        }
        match self {
            Expr::Sym(s) => map.get(s).cloned().unwrap_or_else(|| self.clone()),
            Expr::Add(xs) => Expr::Add(xs.iter().map(|x| x.substitute(map)).collect()),
            Expr::Mul(xs) => Expr::Mul(xs.iter().map(|x| x.substitute(map)).collect()),
            Expr::Pow(a, b) => Expr::Pow(Box::new(a.substitute(map)), Box::new(b.substitute(map))),
            Expr::Call(n, args) => {
                Expr::Call(n.clone(), args.iter().map(|a| a.substitute(map)).collect())
            }
            Expr::Rel(op, a, b) => {
                Expr::Rel(*op, Box::new(a.substitute(map)), Box::new(b.substitute(map)))
            }
            Expr::List(xs) => Expr::List(xs.iter().map(|x| x.substitute(map)).collect()),
            Expr::Matrix(rows) => Expr::Matrix(
                rows.iter()
                    .map(|r| r.iter().map(|c| c.substitute(map)).collect())
                    .collect(),
            ),
            _ => self.clone(),
        }
    }

    pub fn subs_one(&self, var: &str, replacement: &Expr) -> Expr {
        let mut map = HashMap::new();
        map.insert(var.to_string(), replacement.clone());
        self.substitute(&map)
    }

    /// Evaluate expression numerically in Complex64 given variable bindings.
    pub fn eval_complex(&self, env: &HashMap<String, Complex64>) -> MathResult<Complex64> {
        match self {
            Expr::Rat(r) => {
                let v = r.to_f64().unwrap_or_else(|| {
                    let nf = r.numer().to_f64().unwrap_or(f64::NAN);
                    let df = r.denom().to_f64().unwrap_or(f64::NAN);
                    nf / df
                });
                Ok(Complex64::new(v, 0.0))
            }
            Expr::Float(f) => Ok(Complex64::new(f.val(), 0.0)),
            Expr::Const(c) => Ok(c.as_complex()),
            Expr::Sym(s) => env
                .get(s)
                .copied()
                .ok_or_else(|| MathError::Eval(format!("Unbound symbol '{s}' during numeric evaluation."))),
            Expr::Add(xs) => {
                let mut acc = Complex64::new(0.0, 0.0);
                for x in xs {
                    acc += x.eval_complex(env)?;
                }
                Ok(acc)
            }
            Expr::Mul(xs) => {
                let mut acc = Complex64::new(1.0, 0.0);
                for x in xs {
                    acc *= x.eval_complex(env)?;
                }
                Ok(acc)
            }
            Expr::Pow(a, b) => {
                let av = a.eval_complex(env)?;
                let bv = b.eval_complex(env)?;
                // Special fast real power when base < 0 and exponent is exact odd-denominator rational or integer
                if av.im == 0.0 && bv.im == 0.0 {
                    if let Expr::Rat(r) = b.as_ref()
                        && r.is_integer()
                        && let Some(ei) = r.numer().to_i32()
                    {
                        return Ok(Complex64::new(av.re.powi(ei), 0.0));
                    }
                    if av.re >= 0.0 {
                        return Ok(Complex64::new(av.re.powf(bv.re), 0.0));
                    }
                }
                if av.norm() == 0.0 && bv.re > 0.0 {
                    return Ok(Complex64::new(0.0, 0.0));
                }
                Ok(av.powc(bv))
            }
            Expr::Call(name, args) => eval_function_complex(name, args, env),
            Expr::Rel(_, _, _) => Err(MathError::Eval("Cannot numerically evaluate a relational equation directly.".into())),
            Expr::List(_) | Expr::Matrix(_) => Err(MathError::Eval("Cannot scalar-evaluate a List or Matrix.".into())),
        }
    }

    /// Evaluate expression to a real f64 given real variable bindings.
    pub fn eval_f64(&self, env: &HashMap<String, f64>) -> MathResult<f64> {
        let cenv: HashMap<String, Complex64> = env
            .iter()
            .map(|(k, &v)| (k.clone(), Complex64::new(v, 0.0)))
            .collect();
        let c = self.eval_complex(&cenv)?;
        if c.im.abs() > 1e-11 * (1.0 + c.re.abs()) {
            return Err(MathError::Domain(format!(
                "Expression evaluated to non-real complex value: {} + {}i",
                c.re, c.im
            )));
        }
        Ok(if c.re == 0.0 { 0.0 } else { c.re })
    }

    /// Evaluate a single-variable function at x: f64.
    pub fn eval_at(&self, var: &str, x: f64) -> MathResult<f64> {
        let mut env = HashMap::with_capacity(1);
        env.insert(var.to_string(), x);
        self.eval_f64(&env)
    }

    /// Format numeric approximation cleanly if expression has no free symbols.
    pub fn try_approx_string(&self) -> Option<String> {
        if !self.is_constant() {
            return None;
        }
        if matches!(self, Expr::List(_) | Expr::Matrix(_) | Expr::Rel(_, _, _)) {
            return None;
        }
        let env = HashMap::new();
        let c = self.eval_complex(&env).ok()?;
        if c.re.is_nan() || c.im.is_nan() {
            return None;
        }
        if c.im.abs() <= 1e-13 * (1.0 + c.re.abs()) {
            if c.re.is_infinite() {
                return Some(if c.re.is_sign_positive() {
                    "Infinity".to_string()
                } else {
                    "-Infinity".to_string()
                });
            }
            Some(format_f64_clean(c.re))
        } else {
            let re_s = format_f64_clean(c.re);
            let im_s = format_f64_clean(c.im.abs());
            if c.re.abs() <= 1e-13 * c.im.abs() {
                Some(if c.im < 0.0 {
                    format!("-{im_s}*I")
                } else {
                    format!("{im_s}*I")
                })
            } else if c.im < 0.0 {
                Some(format!("{re_s} - {im_s}*I"))
            } else {
                Some(format!("{re_s} + {im_s}*I"))
            }
        }
    }
}

pub fn format_f64_clean(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v.is_sign_positive() { "Infinity" } else { "-Infinity" }.to_string();
    }
    let abs = v.abs();
    if (1e-6..1e14).contains(&abs) {
        let s = format!("{v:.15}");
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" {
            "0".to_string()
        } else {
            trimmed.to_string()
        }
    } else {
        format!("{v:.12e}")
    }
}

fn eval_function_complex(
    name: &str,
    args: &[Expr],
    env: &HashMap<String, Complex64>,
) -> MathResult<Complex64> {
    let eval1 = |idx: usize| -> MathResult<Complex64> {
        args.get(idx)
            .ok_or_else(|| MathError::Eval(format!("Function '{name}' missing argument {}.", idx + 1)))?
            .eval_complex(env)
    };

    match name {
        "sin" => Ok(eval1(0)?.sin()),
        "cos" => Ok(eval1(0)?.cos()),
        "tan" => Ok(eval1(0)?.tan()),
        "cot" => Ok(Complex64::new(1.0, 0.0) / eval1(0)?.tan()),
        "sec" => Ok(Complex64::new(1.0, 0.0) / eval1(0)?.cos()),
        "csc" => Ok(Complex64::new(1.0, 0.0) / eval1(0)?.sin()),
        "asin" | "arcsin" => Ok(eval1(0)?.asin()),
        "acos" | "arccos" => Ok(eval1(0)?.acos()),
        "atan" | "arctan" => Ok(eval1(0)?.atan()),
        "atan2" => {
            let y = eval1(0)?.re;
            let x = eval1(1)?.re;
            Ok(Complex64::new(y.atan2(x), 0.0))
        }
        "sinh" => Ok(eval1(0)?.sinh()),
        "cosh" => Ok(eval1(0)?.cosh()),
        "tanh" => Ok(eval1(0)?.tanh()),
        "coth" => Ok(Complex64::new(1.0, 0.0) / eval1(0)?.tanh()),
        "sech" => Ok(Complex64::new(1.0, 0.0) / eval1(0)?.cosh()),
        "csch" => Ok(Complex64::new(1.0, 0.0) / eval1(0)?.sinh()),
        "asinh" | "arcsinh" => Ok(eval1(0)?.asinh()),
        "acosh" | "arccosh" => Ok(eval1(0)?.acosh()),
        "atanh" | "arctanh" => Ok(eval1(0)?.atanh()),
        "exp" => Ok(eval1(0)?.exp()),
        "ln" => Ok(eval1(0)?.ln()),
        "log" => {
            let x = eval1(0)?;
            if args.len() == 2 {
                let base = eval1(1)?;
                Ok(x.ln() / base.ln())
            } else {
                Ok(x.ln())
            }
        }
        "log10" => Ok(eval1(0)?.ln() / std::f64::consts::LN_10),
        "log2" => Ok(eval1(0)?.ln() / std::f64::consts::LN_2),
        "sqrt" => Ok(eval1(0)?.sqrt()),
        "cbrt" => {
            let x = eval1(0)?;
            if x.im == 0.0 {
                Ok(Complex64::new(x.re.cbrt(), 0.0))
            } else {
                Ok(x.powf(1.0 / 3.0))
            }
        }
        "abs" => Ok(Complex64::new(eval1(0)?.norm(), 0.0)),
        "sign" | "sgn" => {
            let x = eval1(0)?;
            if x.norm() == 0.0 {
                Ok(Complex64::new(0.0, 0.0))
            } else {
                Ok(x / x.norm())
            }
        }
        "re" | "real" => Ok(Complex64::new(eval1(0)?.re, 0.0)),
        "im" | "imag" => Ok(Complex64::new(eval1(0)?.im, 0.0)),
        "conj" | "conjugate" => Ok(eval1(0)?.conj()),
        "arg" => Ok(Complex64::new(eval1(0)?.arg(), 0.0)),
        "floor" => Ok(Complex64::new(eval1(0)?.re.floor(), 0.0)),
        "ceil" | "ceiling" => Ok(Complex64::new(eval1(0)?.re.ceil(), 0.0)),
        "round" => Ok(Complex64::new(eval1(0)?.re.round(), 0.0)),
        "factorial" => {
            let v = eval1(0)?.re;
            if v >= 0.0 && (v - v.round()).abs() < 1e-12 {
                let n = v.round() as u64;
                if n > MAX_FACTORIAL_N {
                    return Err(MathError::Safety(format!("Factorial argument {n} exceeds limit.")));
                }
                Ok(Complex64::new(statrs_gamma((n as f64) + 1.0), 0.0))
            } else {
                Ok(Complex64::new(statrs_gamma(v + 1.0), 0.0))
            }
        }
        "gamma" => Ok(Complex64::new(statrs_gamma(eval1(0)?.re), 0.0)),
        "lgamma" | "lngamma" => Ok(Complex64::new(statrs_ln_gamma(eval1(0)?.re), 0.0)),
        "beta" => Ok(Complex64::new(statrs_beta(eval1(0)?.re, eval1(1)?.re), 0.0)),
        "erf" => Ok(Complex64::new(statrs_erf(eval1(0)?.re), 0.0)),
        "erfc" => Ok(Complex64::new(statrs_erfc(eval1(0)?.re), 0.0)),
        "zeta" => {
            let s = eval1(0)?.re;
            Ok(Complex64::new(riemann_zeta_f64(s), 0.0))
        }
        "lambertw" | "productlog" => {
            let x = eval1(0)?.re;
            Ok(Complex64::new(lambert_w0(x)?, 0.0))
        }
        "besselj" => {
            let nu = eval1(0)?.re;
            let x = eval1(1)?.re;
            Ok(Complex64::new(bessel_j_f64(nu, x), 0.0))
        }
        "min" => {
            let mut m = f64::INFINITY;
            for i in 0..args.len() {
                m = m.min(eval1(i)?.re);
            }
            Ok(Complex64::new(m, 0.0))
        }
        "max" => {
            let mut m = f64::NEG_INFINITY;
            for i in 0..args.len() {
                m = m.max(eval1(i)?.re);
            }
            Ok(Complex64::new(m, 0.0))
        }
        "mod" => {
            let a = eval1(0)?.re;
            let b = eval1(1)?.re;
            if b == 0.0 {
                return Err(MathError::Domain("Modulo by zero.".into()));
            }
            Ok(Complex64::new(a.rem_euclid(b), 0.0))
        }
        "binomial" | "comb" => {
            let n = eval1(0)?.re;
            let k = eval1(1)?.re;
            let val = (statrs_ln_gamma(n + 1.0) - statrs_ln_gamma(k + 1.0) - statrs_ln_gamma(n - k + 1.0)).exp();
            Ok(Complex64::new(val, 0.0))
        }
        "heaviside" | "unitstep" => {
            let x = eval1(0)?.re;
            Ok(Complex64::new(if x < 0.0 { 0.0 } else if x > 0.0 { 1.0 } else { 0.5 }, 0.0))
        }
        "sinc" => {
            let x = eval1(0)?;
            if x.norm() < 1e-14 {
                Ok(Complex64::new(1.0, 0.0))
            } else {
                Ok(x.sin() / x)
            }
        }
        _ => Err(MathError::Eval(format!("Unknown function '{name}' during numeric evaluation."))),
    }
}

/// Fast accurate Riemann zeta function for real s via Borwein's alternating eta acceleration + reflection formula.
pub fn riemann_zeta_f64(s: f64) -> f64 {
    if (s - 1.0).abs() < 1e-14 {
        return f64::INFINITY;
    }
    if s == 0.0 {
        return -0.5;
    }
    if s < 0.0 {
        // Reflection formula: zeta(s) = 2^s * pi^(s-1) * sin(pi*s/2) * Gamma(1-s) * zeta(1-s)
        let sin_term = (std::f64::consts::PI * s / 2.0).sin();
        if sin_term.abs() < 1e-15 {
            return 0.0;
        }
        return 2.0_f64.powf(s)
            * std::f64::consts::PI.powf(s - 1.0)
            * sin_term
            * statrs_gamma(1.0 - s)
            * riemann_zeta_f64(1.0 - s);
    }
    // Borwein / Euler-Knopp acceleration for Dirichlet eta(s) = (1 - 2^(1-s)) * zeta(s)
    // Uses n = 25 terms giving ~15 digits of accuracy for all s > 0, s != 1.
    const N: usize = 25;
    static BORWEIN_D: std::sync::OnceLock<[f64; N + 1]> = std::sync::OnceLock::new();
    let d = BORWEIN_D.get_or_init(|| {
        // Exact Borwein d_k: d_k = n * sum_{i=0}^k ((n+i-1)! * 4^i) / ((n-i)! * (2i)!)
        // (common factor n cancels in (dn - d[k]) / dn).
        let mut table = [0.0_f64; N + 1];
        let mut c = 1.0_f64;
        let mut running = 0.0_f64;
        let nf = N as f64;
        for (k, slot) in table.iter_mut().enumerate() {
            if k > 0 {
                let kf = k as f64;
                c *= (nf + kf - 1.0) * (nf - kf + 1.0) * 4.0 / ((2.0 * kf - 1.0) * (2.0 * kf));
            }
            running += c;
            *slot = running;
        }
        table
    });
    let dn = d[N];
    let mut sum = 0.0_f64;
    for (k, &dk) in d.iter().enumerate().take(N) {
        let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
        sum += sign * (dn - dk) / ((k + 1) as f64).powf(s);
    }
    let eta = sum / dn;
    eta / (1.0 - 2.0_f64.powf(1.0 - s))
}

/// Principal branch Lambert W_0(x) via Halley's method for x >= -1/e.
pub fn lambert_w0(x: f64) -> MathResult<f64> {
    let min_x = -1.0 / std::f64::consts::E;
    if x < min_x - 1e-15 {
        return Err(MathError::Domain(format!(
            "LambertW principal real branch requires x >= -1/e (~{min_x:.6}), got {x}"
        )));
    }
    if x == 0.0 {
        return Ok(0.0);
    }
    if (x - min_x).abs() < 1e-14 {
        return Ok(-1.0);
    }
    let mut w = if x < 1.0 {
        x * (1.0 - x + 1.5 * x * x)
    } else {
        let l1 = x.ln();
        l1 - l1.ln() + l1.ln() / l1
    };
    for _ in 0..64 {
        let ew = w.exp();
        let wew = w * ew;
        let f = wew - x;
        let denom = ew * (w + 1.0) - (w + 2.0) * f / (2.0 * w + 2.0);
        if denom.abs() < 1e-30 {
            break;
        }
        let delta = f / denom;
        w -= delta;
        if delta.abs() <= 1e-15 * (1.0 + w.abs()) {
            break;
        }
    }
    Ok(w)
}

/// Bessel function of the first kind J_nu(x) via power series (and Hankel asymptotic for large |x|).
pub fn bessel_j_f64(nu: f64, x: f64) -> f64 {
    if x == 0.0 {
        return if nu == 0.0 { 1.0 } else { 0.0 };
    }
    if x.abs() > 30.0 && nu.abs() < 10.0 {
        // Leading Hankel asymptotic expansion
        let ax = x.abs();
        let phi = ax - 0.5 * nu * std::f64::consts::PI - std::f64::consts::FRAC_PI_4;
        let mu = 4.0 * nu * nu;
        let p = 1.0 - (mu - 1.0) * (mu - 9.0) / (2.0 * (8.0 * ax).powi(2));
        let q = (mu - 1.0) / (8.0 * ax)
            - (mu - 1.0) * (mu - 9.0) * (mu - 25.0) / (6.0 * (8.0 * ax).powi(3));
        let val = (2.0 / (std::f64::consts::PI * ax)).sqrt() * (p * phi.cos() - q * phi.sin());
        return if x < 0.0 && (nu - nu.round()).abs() < 1e-12 && (nu.round() as i64) % 2 != 0 {
            -val
        } else {
            val
        };
    }
    let half_x = 0.5 * x;
    let mut term = half_x.powf(nu) / statrs_gamma(nu + 1.0);
    let mut sum = term;
    let x2 = -half_x * half_x;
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
