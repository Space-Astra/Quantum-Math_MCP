//! Formatters for symbolic expressions: Pretty math, LaTeX, Wolfram Language, and multi-language codegen.

use num_traits::{One, Signed, Zero};

use crate::cas::expr::{Expr, MathConst, format_f64_clean};

/// Human-readable canonical mathematical notation.
pub fn to_pretty(expr: &Expr) -> String {
    pretty_prec(expr, 0)
}

fn pretty_prec(expr: &Expr, parent_prec: u8) -> String {
    match expr {
        Expr::Rat(r) => {
            if r.is_integer() {
                r.numer().to_string()
            } else {
                let s = format!("{}/{}", r.numer(), r.denom());
                if parent_prec >= 30 {
                    format!("({s})")
                } else {
                    s
                }
            }
        }
        Expr::Float(f) => format_f64_clean(f.val()),
        Expr::Const(c) => match c {
            MathConst::Pi => "pi".into(),
            MathConst::E => "e".into(),
            MathConst::I => "I".into(),
            MathConst::Infinity => "oo".into(),
            MathConst::NegInfinity => "-oo".into(),
            MathConst::ComplexInfinity => "zoo".into(),
            MathConst::EulerGamma => "EulerGamma".into(),
            MathConst::GoldenRatio => "GoldenRatio".into(),
            MathConst::Catalan => "Catalan".into(),
            MathConst::NaN => "NaN".into(),
        },
        Expr::Sym(s) => s.clone(),
        Expr::Add(terms) => {
            if terms.is_empty() {
                return "0".into();
            }
            let mut out = String::new();
            for (i, t) in terms.iter().enumerate() {
                let (neg, body) = split_sign(t);
                if i == 0 {
                    if neg {
                        out.push('-');
                    }
                    out.push_str(&pretty_prec(&body, 10));
                } else if neg {
                    out.push_str(" - ");
                    out.push_str(&pretty_prec(&body, 11));
                } else {
                    out.push_str(" + ");
                    out.push_str(&pretty_prec(&body, 10));
                }
            }
            if parent_prec > 10 {
                format!("({out})")
            } else {
                out
            }
        }
        Expr::Mul(factors) => {
            if factors.is_empty() {
                return "1".into();
            }
            let (sign_neg, num_factors, den_factors) = split_mul_fraction(factors);
            let num_str = if num_factors.is_empty() {
                "1".to_string()
            } else {
                num_factors
                    .iter()
                    .map(|f| pretty_prec(f, 20))
                    .collect::<Vec<_>>()
                    .join("*")
            };
            let core = if den_factors.is_empty() {
                num_str
            } else {
                let den_str = if den_factors.len() == 1 {
                    pretty_prec(&den_factors[0], 25)
                } else {
                    format!(
                        "({})",
                        den_factors
                            .iter()
                            .map(|f| pretty_prec(f, 20))
                            .collect::<Vec<_>>()
                            .join("*")
                    )
                };
                format!("{num_str}/{den_str}")
            };
            let signed = if sign_neg { format!("-{core}") } else { core };
            if parent_prec > 20 {
                format!("({signed})")
            } else {
                signed
            }
        }
        Expr::Pow(base, exp) => {
            if let Expr::Rat(r) = exp.as_ref()
                && *r == num_rational::BigRational::new(1.into(), 2.into())
            {
                return format!("sqrt({})", to_pretty(base));
            }
            let b = pretty_prec(base, 31);
            let e = pretty_prec(exp, 30);
            let s = format!("{b}^{e}");
            if parent_prec > 30 {
                format!("({s})")
            } else {
                s
            }
        }
        Expr::Call(name, args) => {
            let arg_s: Vec<String> = args.iter().map(to_pretty).collect();
            format!("{name}({})", arg_s.join(", "))
        }
        Expr::Rel(op, l, r) => format!("{} {} {}", to_pretty(l), op.symbol(), to_pretty(r)),
        Expr::List(items) => {
            let inner: Vec<String> = items.iter().map(to_pretty).collect();
            format!("[{}]", inner.join(", "))
        }
        Expr::Matrix(rows) => {
            let row_s: Vec<String> = rows
                .iter()
                .map(|r| {
                    format!(
                        "[{}]",
                        r.iter().map(to_pretty).collect::<Vec<_>>().join(", ")
                    )
                })
                .collect();
            format!("[{}]", row_s.join(", "))
        }
    }
}

fn split_sign(expr: &Expr) -> (bool, Expr) {
    match expr {
        Expr::Rat(r) if r.is_negative() => (true, Expr::Rat(-r)),
        Expr::Float(f) if f.val() < 0.0 => (true, Expr::float(-f.val())),
        Expr::Const(MathConst::NegInfinity) => (true, Expr::Const(MathConst::Infinity)),
        Expr::Mul(factors) if !factors.is_empty() => {
            if let Some(first) = factors.first() {
                match first {
                    Expr::Rat(r) if r.is_negative() => {
                        let pos = -r;
                        let mut rest = Vec::new();
                        if !pos.is_one() {
                            rest.push(Expr::Rat(pos));
                        }
                        rest.extend(factors[1..].iter().cloned());
                        let body = if rest.is_empty() {
                            Expr::one()
                        } else if rest.len() == 1 {
                            rest.into_iter().next().unwrap()
                        } else {
                            Expr::Mul(rest)
                        };
                        return (true, body);
                    }
                    Expr::Float(f) if f.val() < 0.0 => {
                        let pos = -f.val();
                        let mut rest = Vec::new();
                        if (pos - 1.0).abs() > 1e-15 {
                            rest.push(Expr::float(pos));
                        }
                        rest.extend(factors[1..].iter().cloned());
                        let body = if rest.is_empty() {
                            Expr::one()
                        } else if rest.len() == 1 {
                            rest.into_iter().next().unwrap()
                        } else {
                            Expr::Mul(rest)
                        };
                        return (true, body);
                    }
                    _ => {}
                }
            }
            (false, expr.clone())
        }
        _ => (false, expr.clone()),
    }
}

fn split_mul_fraction(factors: &[Expr]) -> (bool, Vec<Expr>, Vec<Expr>) {
    let mut neg = false;
    let mut nums = Vec::new();
    let mut dens = Vec::new();

    for f in factors {
        match f {
            Expr::Rat(r) => {
                let mut r_abs = r.clone();
                if r_abs.is_negative() {
                    neg = !neg;
                    r_abs = -r_abs;
                }
                if !r_abs.numer().is_one() {
                    nums.push(Expr::bigint(r_abs.numer().clone()));
                }
                if !r_abs.denom().is_one() {
                    dens.push(Expr::bigint(r_abs.denom().clone()));
                }
            }
            Expr::Float(fl) => {
                let mut v = fl.val();
                if v < 0.0 {
                    neg = !neg;
                    v = -v;
                }
                if (v - 1.0).abs() > 1e-15 {
                    nums.push(Expr::float(v));
                }
            }
            Expr::Pow(base, exp) => match exp.as_ref() {
                Expr::Rat(r) if r.is_negative() => {
                    let pos = -r;
                    if pos.is_one() {
                        dens.push((**base).clone());
                    } else {
                        dens.push(Expr::pow((**base).clone(), Expr::Rat(pos)));
                    }
                }
                _ => nums.push(f.clone()),
            },
            _ => nums.push(f.clone()),
        }
    }
    (neg, nums, dens)
}

/// Publication-grade LaTeX output.
pub fn to_latex(expr: &Expr) -> String {
    latex_prec(expr, 0)
}

fn latex_prec(expr: &Expr, parent_prec: u8) -> String {
    match expr {
        Expr::Rat(r) => {
            if r.is_integer() {
                r.numer().to_string()
            } else if r.is_negative() {
                let pos = -r;
                let s = format!(r"-\frac{{{}}}{{{}}}", pos.numer(), pos.denom());
                if parent_prec >= 30 {
                    format!(r"\left({s}\right)")
                } else {
                    s
                }
            } else {
                let s = format!(r"\frac{{{}}}{{{}}}", r.numer(), r.denom());
                if parent_prec >= 30 {
                    format!(r"\left({s}\right)")
                } else {
                    s
                }
            }
        }
        Expr::Float(f) => format_f64_clean(f.val()),
        Expr::Const(c) => match c {
            MathConst::Pi => r"\pi".into(),
            MathConst::E => "e".into(),
            MathConst::I => "i".into(),
            MathConst::Infinity => r"\infty".into(),
            MathConst::NegInfinity => r"-\infty".into(),
            MathConst::ComplexInfinity => r"\tilde{\infty}".into(),
            MathConst::EulerGamma => r"\gamma".into(),
            MathConst::GoldenRatio => r"\varphi".into(),
            MathConst::Catalan => "G".into(),
            MathConst::NaN => r"\text{NaN}".into(),
        },
        Expr::Sym(s) => symbol_to_latex(s),
        Expr::Add(terms) => {
            if terms.is_empty() {
                return "0".into();
            }
            let mut out = String::new();
            for (i, t) in terms.iter().enumerate() {
                let (neg, body) = split_sign(t);
                if i == 0 {
                    if neg {
                        out.push('-');
                    }
                    out.push_str(&latex_prec(&body, 10));
                } else if neg {
                    out.push_str(" - ");
                    out.push_str(&latex_prec(&body, 11));
                } else {
                    out.push_str(" + ");
                    out.push_str(&latex_prec(&body, 10));
                }
            }
            if parent_prec > 10 {
                format!(r"\left({out}\right)")
            } else {
                out
            }
        }
        Expr::Mul(factors) => {
            if factors.is_empty() {
                return "1".into();
            }
            let (neg, nums, dens) = split_mul_fraction(factors);
            let join_mul = |fs: &[Expr]| -> String {
                if fs.is_empty() {
                    return "1".into();
                }
                let mut out = String::new();
                for (i, f) in fs.iter().enumerate() {
                    let s = latex_prec(f, 20);
                    if i > 0 {
                        let prev = &fs[i - 1];
                        let needs_dot = matches!(f, Expr::Rat(_) | Expr::Float(_))
                            || (matches!(prev, Expr::Rat(_) | Expr::Float(_))
                                && matches!(f, Expr::Pow(b, _) if matches!(b.as_ref(), Expr::Rat(_) | Expr::Float(_))));
                        if needs_dot {
                            out.push_str(r" \cdot ");
                        } else {
                            out.push(' ');
                        }
                    }
                    out.push_str(&s);
                }
                out
            };
            let core = if dens.is_empty() {
                join_mul(&nums)
            } else {
                format!(r"\frac{{{}}}{{{}}}", join_mul(&nums), join_mul(&dens))
            };
            let signed = if neg { format!("-{core}") } else { core };
            if parent_prec > 20 && dens.is_empty() {
                format!(r"\left({signed}\right)")
            } else {
                signed
            }
        }
        Expr::Pow(base, exp) => {
            if let Expr::Rat(r) = exp.as_ref()
                && *r == num_rational::BigRational::new(1.into(), 2.into())
            {
                return format!(r"\sqrt{{{}}}", to_latex(base));
            }
            let b = latex_prec(base, 31);
            let e = to_latex(exp);
            format!("{b}^{{{e}}}")
        }
        Expr::Call(name, args) => {
            let a0 = || args.first().map(to_latex).unwrap_or_default();
            match name.as_str() {
                "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "sinh" | "cosh" | "tanh"
                | "ln" | "log" | "exp" => {
                    if name == "exp" {
                        format!(r"e^{{{}}}", a0())
                    } else if name == "log" && args.len() == 2 {
                        format!(r"\log_{{{}}}\left({}\right)", to_latex(&args[1]), a0())
                    } else {
                        format!(r"\{name}\left({}\right)", a0())
                    }
                }
                "asin" | "arcsin" => format!(r"\arcsin\left({}\right)", a0()),
                "acos" | "arccos" => format!(r"\arccos\left({}\right)", a0()),
                "atan" | "arctan" => format!(r"\arctan\left({}\right)", a0()),
                "sqrt" => format!(r"\sqrt{{{}}}", a0()),
                "abs" => format!(r"\left|{}\right|", a0()),
                "floor" => format!(r"\lfloor {} \rfloor", a0()),
                "ceil" => format!(r"\lceil {} \rceil", a0()),
                "factorial" => format!(r"{}!", latex_prec(&args[0], 31)),
                "gamma" => format!(r"\Gamma\left({}\right)", a0()),
                "zeta" => format!(r"\zeta\left({}\right)", a0()),
                "erf" => format!(r"\operatorname{{erf}}\left({}\right)", a0()),
                "binomial" if args.len() == 2 => {
                    format!(r"\binom{{{}}}{{{}}}", to_latex(&args[0]), to_latex(&args[1]))
                }
                "conj" => format!(r"\overline{{{}}}", a0()),
                _ => {
                    let arg_s: Vec<String> = args.iter().map(to_latex).collect();
                    format!(r"\operatorname{{{name}}}\left({}\right)", arg_s.join(", "))
                }
            }
        }
        Expr::Rel(op, l, r) => format!("{} {} {}", to_latex(l), op.latex(), to_latex(r)),
        Expr::List(items) => {
            let inner: Vec<String> = items.iter().map(to_latex).collect();
            format!(r"\left[{}\right]", inner.join(", "))
        }
        Expr::Matrix(rows) => {
            let body = rows
                .iter()
                .map(|r| r.iter().map(to_latex).collect::<Vec<_>>().join(" & "))
                .collect::<Vec<_>>()
                .join(r" \\ ");
            format!(r"\begin{{pmatrix}} {body} \end{{pmatrix}}")
        }
    }
}

fn symbol_to_latex(s: &str) -> String {
    match s {
        "alpha" | "beta" | "gamma" | "delta" | "epsilon" | "zeta" | "eta" | "theta" | "iota"
        | "kappa" | "lambda" | "mu" | "nu" | "xi" | "rho" | "sigma" | "tau" | "upsilon"
        | "phi" | "chi" | "psi" | "omega" | "Gamma" | "Delta" | "Theta" | "Lambda" | "Xi"
        | "Pi" | "Sigma" | "Phi" | "Psi" | "Omega" => format!(r"\{s}"),
        _ => {
            if let Some((base, sub)) = s.split_once('_') {
                format!("{}_{{{sub}}}", symbol_to_latex(base))
            } else {
                s.to_string()
            }
        }
    }
}

/// Wolfram Language notation emitter.
pub fn to_wolfram(expr: &Expr) -> String {
    wolfram_prec(expr, 0)
}

fn wolfram_prec(expr: &Expr, parent_prec: u8) -> String {
    match expr {
        Expr::Rat(r) => {
            if r.is_integer() {
                r.numer().to_string()
            } else {
                let s = format!("{}/{}", r.numer(), r.denom());
                if parent_prec >= 30 {
                    format!("({s})")
                } else {
                    s
                }
            }
        }
        Expr::Float(f) => format_f64_clean(f.val()),
        Expr::Const(c) => match c {
            MathConst::Pi => "Pi".into(),
            MathConst::E => "E".into(),
            MathConst::I => "I".into(),
            MathConst::Infinity => "Infinity".into(),
            MathConst::NegInfinity => "-Infinity".into(),
            MathConst::ComplexInfinity => "ComplexInfinity".into(),
            MathConst::EulerGamma => "EulerGamma".into(),
            MathConst::GoldenRatio => "GoldenRatio".into(),
            MathConst::Catalan => "Catalan".into(),
            MathConst::NaN => "Indeterminate".into(),
        },
        Expr::Sym(s) => s.clone(),
        Expr::Add(terms) => {
            if terms.is_empty() {
                return "0".into();
            }
            let mut out = String::new();
            for (i, t) in terms.iter().enumerate() {
                let (neg, body) = split_sign(t);
                if i == 0 {
                    if neg {
                        out.push('-');
                    }
                    out.push_str(&wolfram_prec(&body, 10));
                } else if neg {
                    out.push_str(" - ");
                    out.push_str(&wolfram_prec(&body, 11));
                } else {
                    out.push_str(" + ");
                    out.push_str(&wolfram_prec(&body, 10));
                }
            }
            if parent_prec > 10 {
                format!("({out})")
            } else {
                out
            }
        }
        Expr::Mul(factors) => {
            if factors.is_empty() {
                return "1".into();
            }
            let (neg, nums, dens) = split_mul_fraction(factors);
            let num_s = if nums.is_empty() {
                "1".into()
            } else {
                nums.iter()
                    .map(|f| wolfram_prec(f, 20))
                    .collect::<Vec<_>>()
                    .join("*")
            };
            let core = if dens.is_empty() {
                num_s
            } else if dens.len() == 1 {
                format!("{num_s}/{}", wolfram_prec(&dens[0], 25))
            } else {
                format!(
                    "{num_s}/({})",
                    dens.iter()
                        .map(|f| wolfram_prec(f, 20))
                        .collect::<Vec<_>>()
                        .join("*")
                )
            };
            let signed = if neg { format!("-{core}") } else { core };
            if parent_prec > 20 {
                format!("({signed})")
            } else {
                signed
            }
        }
        Expr::Pow(base, exp) => {
            if let Expr::Rat(r) = exp.as_ref()
                && *r == num_rational::BigRational::new(1.into(), 2.into())
            {
                return format!("Sqrt[{}]", to_wolfram(base));
            }
            format!("{}^{}", wolfram_prec(base, 31), wolfram_prec(exp, 30))
        }
        Expr::Call(name, args) => {
            let wf_name = match name.as_str() {
                "sin" => "Sin",
                "cos" => "Cos",
                "tan" => "Tan",
                "cot" => "Cot",
                "sec" => "Sec",
                "csc" => "Csc",
                "asin" | "arcsin" => "ArcSin",
                "acos" | "arccos" => "ArcCos",
                "atan" | "arctan" => "ArcTan",
                "sinh" => "Sinh",
                "cosh" => "Cosh",
                "tanh" => "Tanh",
                "asinh" => "ArcSinh",
                "acosh" => "ArcCosh",
                "atanh" => "ArcTanh",
                "exp" => "Exp",
                "ln" | "log" => "Log",
                "log10" => "Log10",
                "log2" => "Log2",
                "sqrt" => "Sqrt",
                "abs" => "Abs",
                "sign" => "Sign",
                "re" => "Re",
                "im" => "Im",
                "conj" => "Conjugate",
                "arg" => "Arg",
                "floor" => "Floor",
                "ceil" => "Ceiling",
                "round" => "Round",
                "factorial" => "Factorial",
                "gamma" => "Gamma",
                "beta" => "Beta",
                "zeta" => "Zeta",
                "erf" => "Erf",
                "erfc" => "Erfc",
                "besselj" => "BesselJ",
                "lambertw" => "ProductLog",
                "binomial" => "Binomial",
                other => other,
            };
            let a_s: Vec<String> = args.iter().map(to_wolfram).collect();
            format!("{wf_name}[{}]", a_s.join(", "))
        }
        Expr::Rel(op, l, r) => format!("{} {} {}", to_wolfram(l), op.wolfram(), to_wolfram(r)),
        Expr::List(items) => {
            format!(
                "{{{}}}",
                items.iter().map(to_wolfram).collect::<Vec<_>>().join(", ")
            )
        }
        Expr::Matrix(rows) => {
            let rs: Vec<String> = rows
                .iter()
                .map(|r| {
                    format!(
                        "{{{}}}",
                        r.iter().map(to_wolfram).collect::<Vec<_>>().join(", ")
                    )
                })
                .collect();
            format!("{{{}}}", rs.join(", "))
        }
    }
}

/// Code generation into target programming languages (python, rust, c, julia, matlab, js).
pub fn to_code(expr: &Expr, lang: &str) -> String {
    match lang.to_lowercase().as_str() {
        "python" | "py" | "numpy" => code_python(expr),
        "rust" | "rs" => code_rust(expr),
        "c" | "cpp" | "c++" => code_c(expr),
        "julia" | "jl" => code_julia(expr),
        "matlab" | "octave" => code_matlab(expr),
        "js" | "javascript" | "ts" | "typescript" => code_js(expr),
        _ => to_pretty(expr),
    }
}

fn code_python(expr: &Expr) -> String {
    match expr {
        Expr::Rat(r) if r.is_integer() => r.numer().to_string(),
        Expr::Rat(r) => format!("({}/{})", r.numer(), r.denom()),
        Expr::Float(f) => format_f64_clean(f.val()),
        Expr::Const(c) => match c {
            MathConst::Pi => "np.pi".into(),
            MathConst::E => "np.e".into(),
            MathConst::I => "1j".into(),
            MathConst::Infinity => "np.inf".into(),
            MathConst::NegInfinity => "-np.inf".into(),
            _ => format!("{:?}", c),
        },
        Expr::Sym(s) => s.clone(),
        Expr::Add(xs) => format!("({})", xs.iter().map(code_python).collect::<Vec<_>>().join(" + ")),
        Expr::Mul(xs) => format!("({})", xs.iter().map(code_python).collect::<Vec<_>>().join(" * ")),
        Expr::Pow(a, b) => format!("({} ** {})", code_python(a), code_python(b)),
        Expr::Call(name, args) => {
            let a = args.iter().map(code_python).collect::<Vec<_>>().join(", ");
            let fn_name = match name.as_str() {
                "ln" => "np.log".into(),
                "asin" => "np.arcsin".into(),
                "acos" => "np.arccos".into(),
                "atan" => "np.arctan".into(),
                "abs" => "np.abs".into(),
                _ => format!("np.{name}"),
            };
            format!("{fn_name}({a})")
        }
        _ => to_pretty(expr),
    }
}

fn code_rust(expr: &Expr) -> String {
    match expr {
        Expr::Rat(r) if r.is_integer() => format!("{}_f64", r.numer()),
        Expr::Rat(r) => format!("({}_f64 / {}_f64)", r.numer(), r.denom()),
        Expr::Float(f) => {
            let s = format_f64_clean(f.val());
            if s.contains('.') || s.contains('e') { s } else { format!("{s}.0") }
        }
        Expr::Const(c) => match c {
            MathConst::Pi => "std::f64::consts::PI".into(),
            MathConst::E => "std::f64::consts::E".into(),
            MathConst::Infinity => "f64::INFINITY".into(),
            MathConst::NegInfinity => "f64::NEG_INFINITY".into(),
            _ => "f64::NAN".into(),
        },
        Expr::Sym(s) => s.clone(),
        Expr::Add(xs) => format!("({})", xs.iter().map(code_rust).collect::<Vec<_>>().join(" + ")),
        Expr::Mul(xs) => format!("({})", xs.iter().map(code_rust).collect::<Vec<_>>().join(" * ")),
        Expr::Pow(a, b) => {
            if let Some(ei) = b.as_i64()
                && ei.abs() < 100
            {
                format!("({}).powi({ei})", code_rust(a))
            } else {
                format!("({}).powf({})", code_rust(a), code_rust(b))
            }
        }
        Expr::Call(name, args) if args.len() == 1 => {
            let a0 = code_rust(&args[0]);
            let m = match name.as_str() {
                "ln" | "log" => "ln",
                "log10" => "log10",
                "log2" => "log2",
                other => other,
            };
            format!("({a0}).{m}()")
        }
        _ => to_pretty(expr),
    }
}

fn code_c(expr: &Expr) -> String {
    match expr {
        Expr::Rat(r) if r.is_integer() => format!("{}.0", r.numer()),
        Expr::Rat(r) => format!("({}.0 / {}.0)", r.numer(), r.denom()),
        Expr::Float(f) => format_f64_clean(f.val()),
        Expr::Const(MathConst::Pi) => "M_PI".into(),
        Expr::Const(MathConst::E) => "M_E".into(),
        Expr::Sym(s) => s.clone(),
        Expr::Add(xs) => format!("({})", xs.iter().map(code_c).collect::<Vec<_>>().join(" + ")),
        Expr::Mul(xs) => format!("({})", xs.iter().map(code_c).collect::<Vec<_>>().join(" * ")),
        Expr::Pow(a, b) => format!("pow({}, {})", code_c(a), code_c(b)),
        Expr::Call(name, args) => {
            let a = args.iter().map(code_c).collect::<Vec<_>>().join(", ");
            let f = match name.as_str() {
                "ln" => "log",
                "abs" => "fabs",
                other => other,
            };
            format!("{f}({a})")
        }
        _ => to_pretty(expr),
    }
}

fn code_julia(expr: &Expr) -> String {
    to_pretty(expr).replace("ln(", "log(").replace("oo", "Inf")
}

fn code_matlab(expr: &Expr) -> String {
    to_pretty(expr).replace("ln(", "log(").replace("oo", "Inf")
}

fn code_js(expr: &Expr) -> String {
    match expr {
        Expr::Rat(r) if r.is_integer() => r.numer().to_string(),
        Expr::Rat(r) => format!("({}/{})", r.numer(), r.denom()),
        Expr::Float(f) => format_f64_clean(f.val()),
        Expr::Const(MathConst::Pi) => "Math.PI".into(),
        Expr::Const(MathConst::E) => "Math.E".into(),
        Expr::Sym(s) => s.clone(),
        Expr::Add(xs) => format!("({})", xs.iter().map(code_js).collect::<Vec<_>>().join(" + ")),
        Expr::Mul(xs) => format!("({})", xs.iter().map(code_js).collect::<Vec<_>>().join(" * ")),
        Expr::Pow(a, b) => format!("Math.pow({}, {})", code_js(a), code_js(b)),
        Expr::Call(name, args) => {
            let a = args.iter().map(code_js).collect::<Vec<_>>().join(", ");
            let f = match name.as_str() {
                "ln" => "Math.log".into(),
                other => format!("Math.{other}"),
            };
            format!("{f}({a})")
        }
        _ => to_pretty(expr),
    }
}

/// Ensure zero check import isn't flagged unused.
#[allow(dead_code)]
fn _check_zero(e: &Expr) -> bool {
    matches!(e, Expr::Rat(r) if r.is_zero())
}
