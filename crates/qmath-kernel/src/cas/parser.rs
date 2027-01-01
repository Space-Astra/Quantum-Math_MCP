//! Recursive-descent Pratt parser supporting Standard Math, Implicit Multiplication,
//! Unicode operators/Greek symbols, Matrix literals, and LaTeX math preprocessing.

use num_bigint::BigInt;
use num_rational::BigRational;

use crate::cas::expr::{Expr, MathConst, RelOp};
use crate::safety::{MAX_EXPONENT_ABS, MathError, MathResult, validate_input_text};

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Int(String),
    Float(String),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Bang,
    Pipe,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Eof,
}

/// Normalize Unicode math symbols and translate LaTeX math constructs into standard math syntax.
pub fn preprocess_math_input(raw: &str) -> String {
    let mut s = raw.trim().to_string();

    // Strip wrapping $...$ or \[ ... \]
    if let Some(inner) = s.strip_prefix("$$").and_then(|x| x.strip_suffix("$$")) {
        s = inner.trim().to_string();
    } else if let Some(inner) = s.strip_prefix('$').and_then(|x| x.strip_suffix('$')) {
        s = inner.trim().to_string();
    } else if let Some(inner) = s.strip_prefix(r"\[").and_then(|x| x.strip_suffix(r"\]")) {
        s = inner.trim().to_string();
    }

    // Unicode replacements
    let replacements = [
        ("×", "*"),
        ("·", "*"),
        ("⋅", "*"),
        ("÷", "/"),
        ("−", "-"),
        ("–", "-"),
        ("—", "-"),
        ("≤", "<="),
        ("≥", ">="),
        ("≠", "!="),
        ("∞", "oo"),
        ("π", "pi"),
        ("√", "sqrt"),
        ("²", "^2"),
        ("³", "^3"),
        ("⁴", "^4"),
        ("α", "alpha"),
        ("β", "beta"),
        ("γ", "gamma"),
        ("δ", "delta"),
        ("ε", "epsilon"),
        ("θ", "theta"),
        ("λ", "lambda"),
        ("μ", "mu"),
        ("σ", "sigma"),
        ("τ", "tau"),
        ("φ", "phi"),
        ("ϕ", "phi"),
        ("ψ", "psi"),
        ("ω", "omega"),
        ("Ω", "Omega"),
        ("Δ", "Delta"),
        ("Φ", "Phi"),
        ("Ψ", "Psi"),
        ("Γ", "Gamma"),
        ("Λ", "Lambda"),
        ("Σ", "Sigma"),
    ];
    for (from, to) in replacements {
        s = s.replace(from, to);
    }

    if s.contains('\\') {
        s = latex_to_standard(&s);
    }

    s
}

/// Convert LaTeX math syntax into clean standard math expressions.
pub fn latex_to_standard(input: &str) -> String {
    let mut s = input.to_string();

    // Remove display/sizing noise
    for noise in [
        r"\left", r"\right", r"\big", r"\Big", r"\bigg", r"\Bigg", r"\,", r"\;", r"\:", r"\!",
        r"\quad", r"\qquad", r"\displaystyle", r"\textstyle",
    ] {
        s = s.replace(noise, " ");
    }

    // Matrix environments: \begin{pmatrix} a & b \\ c & d \end{pmatrix} -> [[a, b], [c, d]]
    for env in ["pmatrix", "bmatrix", "vmatrix", "matrix", "Bmatrix"] {
        let start_tag = format!(r"\begin{{{env}}}");
        let end_tag = format!(r"\end{{{env}}}");
        while let Some(st) = s.find(&start_tag) {
            if let Some(rel_end) = s[st + start_tag.len()..].find(&end_tag) {
                let body = &s[st + start_tag.len()..st + start_tag.len() + rel_end];
                let rows: Vec<String> = body
                    .split(r"\\")
                    .map(|row| {
                        let cols: Vec<String> = row.split('&').map(|c| c.trim().to_string()).collect();
                        format!("[{}]", cols.join(", "))
                    })
                    .collect();
                let mat = format!("[{}]", rows.join(", "));
                let total_end = st + start_tag.len() + rel_end + end_tag.len();
                s.replace_range(st..total_end, &mat);
            } else {
                break;
            }
        }
    }

    // \operatorname{foo} -> foo
    s = replace_unary_macro(&s, r"\operatorname", |arg| arg.to_string());
    s = replace_unary_macro(&s, r"\mathrm", |arg| arg.to_string());
    s = replace_unary_macro(&s, r"\text", |arg| arg.to_string());

    // \frac{a}{b}, \dfrac{a}{b}, \tfrac{a}{b}
    for macro_name in [r"\dfrac", r"\tfrac", r"\frac"] {
        s = replace_binary_macro(&s, macro_name, |a, b| format!("(({a})/({b}))"));
    }

    // \binom{n}{k}
    s = replace_binary_macro(&s, r"\binom", |a, b| format!("binomial({a}, {b})"));

    // \sqrt[n]{x} and \sqrt{x}
    s = replace_sqrt_macro(&s);

    // \sin^2(x) -> (sin(x))^2 pattern handling for common functions
    for func in ["sin", "cos", "tan", "cot", "sec", "csc", "sinh", "cosh", "tanh", "ln", "log"] {
        let pat = format!(r"\{func}^");
        while let Some(idx) = s.find(&pat) {
            let after_caret = idx + pat.len();
            if let Some((exp_str, rest_pos)) = read_latex_atom(&s, after_caret) {
                let rest_trimmed = s[rest_pos..].trim_start();
                let ws_skip = s[rest_pos..].len() - rest_trimmed.len();
                let arg_start = rest_pos + ws_skip;
                if let Some((arg_str, end_pos)) = read_latex_arg_or_paren(&s, arg_start) {
                    let repl = format!("({func}({arg_str}))^({exp_str})");
                    s.replace_range(idx..end_pos, &repl);
                    continue;
                }
            }
            break;
        }
    }

    // Named LaTeX macros
    let macros = [
        (r"\arcsin", "asin"),
        (r"\arccos", "acos"),
        (r"\arctan", "atan"),
        (r"\arcsinh", "asinh"),
        (r"\arccosh", "acosh"),
        (r"\arctanh", "atanh"),
        (r"\sinh", "sinh"),
        (r"\cosh", "cosh"),
        (r"\tanh", "tanh"),
        (r"\sin", "sin"),
        (r"\cos", "cos"),
        (r"\tan", "tan"),
        (r"\cot", "cot"),
        (r"\sec", "sec"),
        (r"\csc", "csc"),
        (r"\exp", "exp"),
        (r"\ln", "ln"),
        (r"\log", "log"),
        (r"\cdot", "*"),
        (r"\times", "*"),
        (r"\div", "/"),
        (r"\infty", "oo"),
        (r"\pi", "pi"),
        (r"\alpha", "alpha"),
        (r"\beta", "beta"),
        (r"\gamma", "gamma"),
        (r"\delta", "delta"),
        (r"\epsilon", "epsilon"),
        (r"\varepsilon", "epsilon"),
        (r"\theta", "theta"),
        (r"\lambda", "lambda"),
        (r"\mu", "mu"),
        (r"\sigma", "sigma"),
        (r"\tau", "tau"),
        (r"\phi", "phi"),
        (r"\varphi", "phi"),
        (r"\psi", "psi"),
        (r"\omega", "omega"),
        (r"\Gamma", "gamma"),
        (r"\zeta", "zeta"),
        (r"\neq", "!="),
        (r"\ne", "!="),
        (r"\leq", "<="),
        (r"\le", "<="),
        (r"\geq", ">="),
        (r"\ge", ">="),
        (r"\lfloor", "floor("),
        (r"\rfloor", ")"),
        (r"\lceil", "ceil("),
        (r"\rceil", ")"),
        (r"\{", "("),
        (r"\}", ")"),
    ];
    for (from, to) in macros {
        s = s.replace(from, &format!(" {to} "));
    }

    // Replace remaining grouping braces `{...}` with `(...)`
    s = s.replace('{', "(").replace('}', ")");
    s
}

fn read_braced(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    let mut i = start;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'{' {
        return None;
    }
    let mut depth = 0usize;
    let content_start = i + 1;
    for (offset, &b) in bytes[i..].iter().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    let end = i + offset;
                    return Some((s[content_start..end].to_string(), end + 1));
                }
            }
            _ => {}
        }
    }
    None
}

fn read_latex_atom(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    let mut i = start;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    if bytes[i] == b'{' {
        return read_braced(s, i);
    }
    let ch = s[i..].chars().next()?;
    Some((ch.to_string(), i + ch.len_utf8()))
}

fn read_latex_arg_or_paren(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    if start >= bytes.len() {
        return None;
    }
    if bytes[start] == b'(' {
        let mut depth = 0usize;
        for (offset, &b) in bytes[start..].iter().enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((s[start + 1..start + offset].to_string(), start + offset + 1));
                    }
                }
                _ => {}
            }
        }
        return None;
    }
    if bytes[start] == b'{' {
        return read_braced(s, start);
    }
    // Read single identifier or number token
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
        end += 1;
    }
    if end > start {
        Some((s[start..end].to_string(), end))
    } else {
        None
    }
}

fn replace_unary_macro(input: &str, macro_name: &str, f: impl Fn(&str) -> String) -> String {
    let mut s = input.to_string();
    let mut guard = 0;
    while let Some(idx) = s.find(macro_name) {
        guard += 1;
        if guard > 200 {
            break;
        }
        if let Some((arg, end)) = read_braced(&s, idx + macro_name.len()) {
            let repl = f(&arg);
            s.replace_range(idx..end, &repl);
        } else {
            break;
        }
    }
    s
}

fn replace_binary_macro(input: &str, macro_name: &str, f: impl Fn(&str, &str) -> String) -> String {
    let mut s = input.to_string();
    let mut guard = 0;
    while let Some(idx) = s.find(macro_name) {
        guard += 1;
        if guard > 200 {
            break;
        }
        if let Some((a, next)) = read_braced(&s, idx + macro_name.len())
            && let Some((b, end)) = read_braced(&s, next)
        {
            let repl = f(&a, &b);
            s.replace_range(idx..end, &repl);
            continue;
        }
        break;
    }
    s
}

fn replace_sqrt_macro(input: &str) -> String {
    let mut s = input.to_string();
    let mut guard = 0;
    while let Some(idx) = s.find(r"\sqrt") {
        guard += 1;
        if guard > 200 {
            break;
        }
        let after = idx + 5;
        let trimmed = s[after..].trim_start();
        let ws = s[after..].len() - trimmed.len();
        let pos = after + ws;
        if s[pos..].starts_with('[')
            && let Some(close_b) = s[pos..].find(']')
        {
            let root_n = s[pos + 1..pos + close_b].to_string();
            if let Some((arg, end)) = read_braced(&s, pos + close_b + 1) {
                let repl = format!("(({arg})^(1/({root_n})))");
                s.replace_range(idx..end, &repl);
                continue;
            }
        }
        if let Some((arg, end)) = read_braced(&s, pos) {
            let repl = format!("sqrt({arg})");
            s.replace_range(idx..end, &repl);
        } else {
            break;
        }
    }
    s
}

fn tokenize(input: &str) -> MathResult<Vec<Token>> {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut tokens = Vec::new();

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) {
            let start = i;
            let mut has_dot = false;
            let mut has_exp = false;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i < chars.len() && chars[i] == '.' {
                has_dot = true;
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            // Scientific notation e.g. 1.5e-3, but NOT 2e^x
            if i < chars.len()
                && (chars[i] == 'e' || chars[i] == 'E')
                && i + 1 < chars.len()
                && (chars[i + 1].is_ascii_digit()
                    || ((chars[i + 1] == '+' || chars[i + 1] == '-')
                        && i + 2 < chars.len()
                        && chars[i + 2].is_ascii_digit()))
            {
                // Only treat as scientific notation if previous number had a dot OR next char is +/-digit
                let is_signed_exp = chars[i + 1] == '+' || chars[i + 1] == '-';
                if has_dot || is_signed_exp {
                    has_exp = true;
                    i += 1;
                    if chars[i] == '+' || chars[i] == '-' {
                        i += 1;
                    }
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text: String = chars[start..i].iter().collect();
            if has_dot || has_exp {
                tokens.push(Token::Float(text));
            } else {
                tokens.push(Token::Int(text));
            }
            continue;
        }
        if ch.is_alphabetic() || ch == '_' || ch == '%' {
            let start = i;
            if ch == '%' {
                i += 1;
                if i < chars.len() && chars[i] == '%' {
                    i += 1;
                } else {
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            } else {
                i += 1;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
            }
            let ident: String = chars[start..i].iter().collect();
            tokens.push(Token::Ident(ident));
            continue;
        }
        match ch {
            '+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            '-' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            '*' => {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    tokens.push(Token::Caret);
                    i += 2;
                } else {
                    tokens.push(Token::Star);
                    i += 1;
                }
            }
            '/' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            '^' => {
                tokens.push(Token::Caret);
                i += 1;
            }
            '!' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    tokens.push(Token::Ne);
                    i += 2;
                } else {
                    tokens.push(Token::Bang);
                    i += 1;
                }
            }
            '|' => {
                tokens.push(Token::Pipe);
                i += 1;
            }
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            '[' => {
                tokens.push(Token::LBracket);
                i += 1;
            }
            ']' => {
                tokens.push(Token::RBracket);
                i += 1;
            }
            ',' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            '=' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    tokens.push(Token::Eq);
                    i += 2;
                } else {
                    tokens.push(Token::Eq);
                    i += 1;
                }
            }
            '<' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    tokens.push(Token::Le);
                    i += 2;
                } else {
                    tokens.push(Token::Lt);
                    i += 1;
                }
            }
            '>' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    tokens.push(Token::Ge);
                    i += 2;
                } else {
                    tokens.push(Token::Gt);
                    i += 1;
                }
            }
            other => {
                return Err(MathError::Parse(format!(
                    "Unexpected character '{other}' at position {i} in '{input}'."
                )));
            }
        }
    }
    tokens.push(Token::Eof);
    Ok(tokens)
}

fn is_known_function(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "sin"
            | "cos"
            | "tan"
            | "cot"
            | "sec"
            | "csc"
            | "asin"
            | "arcsin"
            | "acos"
            | "arccos"
            | "atan"
            | "arctan"
            | "atan2"
            | "sinh"
            | "cosh"
            | "tanh"
            | "coth"
            | "sech"
            | "csch"
            | "asinh"
            | "arcsinh"
            | "acosh"
            | "arccosh"
            | "atanh"
            | "arctanh"
            | "exp"
            | "ln"
            | "log"
            | "log10"
            | "log2"
            | "sqrt"
            | "cbrt"
            | "abs"
            | "sign"
            | "sgn"
            | "re"
            | "real"
            | "im"
            | "imag"
            | "conj"
            | "conjugate"
            | "arg"
            | "floor"
            | "ceil"
            | "ceiling"
            | "round"
            | "factorial"
            | "gamma"
            | "lgamma"
            | "beta"
            | "zeta"
            | "erf"
            | "erfc"
            | "besselj"
            | "lambertw"
            | "productlog"
            | "min"
            | "max"
            | "mod"
            | "gcd"
            | "lcm"
            | "binomial"
            | "comb"
            | "sinc"
            | "heaviside"
            | "unitstep"
    )
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            pos: 0,
            depth: 0,
        }
    }

    fn peek(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or(&Token::Eof)
    }

    fn next(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn enter(&mut self) -> MathResult<()> {
        self.depth += 1;
        if self.depth > 128 {
            return Err(MathError::Safety("Expression nesting depth exceeded limit.".into()));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn parse_rel(&mut self) -> MathResult<Expr> {
        let lhs = self.parse_add()?;
        let op = match self.peek() {
            Token::Eq => Some(RelOp::Eq),
            Token::Ne => Some(RelOp::Ne),
            Token::Lt => Some(RelOp::Lt),
            Token::Le => Some(RelOp::Le),
            Token::Gt => Some(RelOp::Gt),
            Token::Ge => Some(RelOp::Ge),
            _ => None,
        };
        if let Some(rel) = op {
            self.next();
            let rhs = self.parse_add()?;
            Ok(Expr::Rel(rel, Box::new(lhs), Box::new(rhs)))
        } else {
            Ok(lhs)
        }
    }

    fn parse_add(&mut self) -> MathResult<Expr> {
        self.enter()?;
        let mut terms = vec![self.parse_mul()?];
        loop {
            match self.peek() {
                Token::Plus => {
                    self.next();
                    terms.push(self.parse_mul()?);
                }
                Token::Minus => {
                    self.next();
                    terms.push(Expr::neg(self.parse_mul()?));
                }
                _ => break,
            }
        }
        self.leave();
        if terms.len() == 1 {
            Ok(terms.into_iter().next().unwrap())
        } else {
            Ok(Expr::Add(terms))
        }
    }

    fn starts_implicit_mul(&self) -> bool {
        matches!(
            self.peek(),
            Token::Ident(_) | Token::LParen | Token::Int(_) | Token::Float(_)
        )
    }

    fn parse_mul(&mut self) -> MathResult<Expr> {
        self.enter()?;
        let mut factors = vec![self.parse_unary()?];
        loop {
            match self.peek() {
                Token::Star => {
                    self.next();
                    factors.push(self.parse_unary()?);
                }
                Token::Slash => {
                    self.next();
                    let denom = self.parse_unary()?;
                    factors.push(Expr::pow(denom, Expr::int(-1)));
                }
                _ if self.starts_implicit_mul() => {
                    factors.push(self.parse_pow()?);
                }
                _ => break,
            }
        }
        self.leave();
        if factors.len() == 1 {
            Ok(factors.into_iter().next().unwrap())
        } else {
            Ok(Expr::Mul(factors))
        }
    }

    fn parse_unary(&mut self) -> MathResult<Expr> {
        self.enter()?;
        let res = match self.peek() {
            Token::Plus => {
                self.next();
                self.parse_unary()
            }
            Token::Minus => {
                self.next();
                self.parse_unary().map(Expr::neg)
            }
            _ => self.parse_pow(),
        };
        self.leave();
        res
    }

    fn parse_pow(&mut self) -> MathResult<Expr> {
        self.enter()?;
        let base = self.parse_postfix()?;
        let res = if matches!(self.peek(), Token::Caret) {
            self.next();
            let exp = self.parse_unary()?;
            // Safety guard on huge numeric exponents
            if let (Some(b), Some(e)) = (base.as_i64(), exp.as_i64())
                && b.abs() > 1
                && e.abs() > MAX_EXPONENT_ABS
            {
                return Err(MathError::Safety(format!(
                    "Numeric exponent {e} exceeds safety limit ({MAX_EXPONENT_ABS})."
                )));
            }
            Expr::pow(base, exp)
        } else {
            base
        };
        self.leave();
        Ok(res)
    }

    fn parse_postfix(&mut self) -> MathResult<Expr> {
        let mut expr = self.parse_primary()?;
        while matches!(self.peek(), Token::Bang) {
            self.next();
            expr = Expr::call("factorial", vec![expr]);
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> MathResult<Expr> {
        self.enter()?;
        let res = match self.next() {
            Token::Int(s) => {
                let bi = s
                    .parse::<BigInt>()
                    .map_err(|_| MathError::Parse(format!("Invalid integer literal '{s}'.")))?;
                Ok(Expr::bigint(bi))
            }
            Token::Float(s) => {
                // Convert finite decimal strings without 'e' cleanly to exact rational if short?
                // Keep floats as Float so user writing 0.5 or 1.25 gets numeric behavior when expected,
                // or parse as exact f64.
                let v = s
                    .parse::<f64>()
                    .map_err(|_| MathError::Parse(format!("Invalid float literal '{s}'.")))?;
                Ok(Expr::float(v))
            }
            Token::Ident(name) => {
                let lower = name.to_lowercase();
                if matches!(self.peek(), Token::LParen) {
                    // Check if it's a known function OR any identifier followed by '('
                    // Note: handle implicit multiplication like `x(x+1)` ONLY if single letter not `f,g,h,u,v,y,p,q,F,G,H`?
                    // Actually, in math `f(x)` is function call, while `x(x+1)` could be user intent;
                    // let's treat known functions and multi-char or standard function names as Call,
                    // while `x(...)` if `x` is `x, y, z, t, a, b, c`? Wait: `y(x)` is super common in ODEs!
                    // So ALWAYS treat `ident(...)` as a function call `Call(name, args)`! (User can write `x*(x+1)`.)
                    self.next(); // consume '('
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Token::RParen) {
                        loop {
                            args.push(self.parse_rel()?);
                            if matches!(self.peek(), Token::Comma) {
                                self.next();
                            } else {
                                break;
                            }
                        }
                    }
                    if !matches!(self.next(), Token::RParen) {
                        return Err(MathError::Parse(format!("Expected ')' after arguments to '{name}'.")));
                    }
                    let canonical_fn = canonicalize_fn_name(&name);
                    Ok(Expr::call(canonical_fn, args))
                } else if is_known_function(&lower) && matches!(self.peek(), Token::LBracket) {
                    // Support Wolfram-style bracket function calls like `Sin[x]/x`, `Exp[-x^2]`, `Sqrt[x]`.
                    self.next(); // consume '['
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Token::RBracket) {
                        loop {
                            args.push(self.parse_rel()?);
                            if matches!(self.peek(), Token::Comma) {
                                self.next();
                            } else {
                                break;
                            }
                        }
                    }
                    if !matches!(self.next(), Token::RBracket) {
                        return Err(MathError::Parse(format!("Expected ']' after arguments to '{name}'.")));
                    }
                    let canonical_fn = canonicalize_fn_name(&name);
                    Ok(Expr::call(canonical_fn, args))
                } else if is_known_function(&lower) && matches!(self.peek(), Token::Ident(_) | Token::Int(_)) {
                    // Handle space-separated math like `sin x` or `ln 2` from LaTeX!
                    let arg = self.parse_pow()?;
                    let canonical_fn = canonicalize_fn_name(&name);
                    Ok(Expr::call(canonical_fn, vec![arg]))
                } else {
                    Ok(ident_to_expr(&name))
                }
            }
            Token::LParen => {
                let inner = self.parse_rel()?;
                if !matches!(self.next(), Token::RParen) {
                    return Err(MathError::Parse("Unclosed '(' parenthesis.".into()));
                }
                Ok(inner)
            }
            Token::Pipe => {
                let inner = self.parse_add()?;
                if !matches!(self.next(), Token::Pipe) {
                    return Err(MathError::Parse("Unclosed '|...|' absolute value delimiter.".into()));
                }
                Ok(Expr::call("abs", vec![inner]))
            }
            Token::LBracket => {
                let mut items = Vec::new();
                if !matches!(self.peek(), Token::RBracket) {
                    loop {
                        items.push(self.parse_rel()?);
                        if matches!(self.peek(), Token::Comma) {
                            self.next();
                        } else {
                            break;
                        }
                    }
                }
                if !matches!(self.next(), Token::RBracket) {
                    return Err(MathError::Parse("Unclosed '[' bracket.".into()));
                }
                // Detect rectangular matrix `[[...], [...]]`
                if !items.is_empty() && items.iter().all(|it| matches!(it, Expr::List(_))) {
                    let rows: Vec<Vec<Expr>> = items
                        .into_iter()
                        .map(|it| match it {
                            Expr::List(v) => v,
                            _ => unreachable!(),
                        })
                        .collect();
                    let cols = rows[0].len();
                    if cols > 0 && rows.iter().all(|r| r.len() == cols) {
                        return Ok(Expr::Matrix(rows));
                    }
                    return Ok(Expr::List(rows.into_iter().map(Expr::List).collect()));
                }
                Ok(Expr::List(items))
            }
            other => Err(MathError::Parse(format!(
                "Unexpected token {other:?} while parsing primary expression."
            ))),
        };
        self.leave();
        res
    }
}

fn canonicalize_fn_name(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "arcsin" => "asin".into(),
        "arccos" => "acos".into(),
        "arctan" => "atan".into(),
        "arcsinh" => "asinh".into(),
        "arccosh" => "acosh".into(),
        "arctanh" => "atanh".into(),
        "sgn" => "sign".into(),
        "conjugate" => "conj".into(),
        "ceiling" => "ceil".into(),
        "productlog" => "lambertw".into(),
        "real" => "re".into(),
        "imag" => "im".into(),
        "comb" => "binomial".into(),
        "unitstep" => "heaviside".into(),
        other if is_known_function(other) => other.to_string(),
        _ => name.to_string(),
    }
}

fn ident_to_expr(name: &str) -> Expr {
    match name {
        "pi" | "Pi" | "PI" => Expr::Const(MathConst::Pi),
        "e" | "E" => Expr::Const(MathConst::E),
        "I" => Expr::Const(MathConst::I),
        "i" => Expr::Const(MathConst::I),
        "oo" | "inf" | "Inf" | "Infinity" | "infinity" => Expr::Const(MathConst::Infinity),
        "zoo" | "ComplexInfinity" => Expr::Const(MathConst::ComplexInfinity),
        "EulerGamma" | "euler_gamma" => Expr::Const(MathConst::EulerGamma),
        "GoldenRatio" | "golden_ratio" => Expr::Const(MathConst::GoldenRatio),
        "Catalan" => Expr::Const(MathConst::Catalan),
        "NaN" | "Indeterminate" => Expr::Const(MathConst::NaN),
        _ => Expr::Sym(name.to_string()),
    }
}

/// Parse a mathematical expression (standard math, implicit multiplication, Unicode, or LaTeX).
pub fn parse_expr(input: &str) -> MathResult<Expr> {
    let validated = validate_input_text(input)?;
    let preprocessed = preprocess_math_input(validated);
    let tokens = tokenize(&preprocessed)?;
    let mut parser = Parser::new(tokens);
    let expr = parser.parse_rel()?;
    if !matches!(parser.peek(), Token::Eof) {
        return Err(MathError::Parse(format!(
            "Unexpected trailing token {:?} in '{}'.",
            parser.peek(),
            input
        )));
    }
    expr.check_depth()?;
    Ok(expr)
}

/// Convert a decimal literal Expr::Float into an exact BigRational when exact algebra is desired.
pub fn float_to_rational(v: f64) -> Option<BigRational> {
    if !v.is_finite() {
        return None;
    }
    let s = format!("{v}");
    if let Some((int_p, frac_p)) = s.split_once('.') {
        if frac_p.contains('e') || frac_p.contains('E') {
            return BigRational::from_float(v);
        }
        let den = BigInt::from(10u32).pow(frac_p.len() as u32);
        let combined = format!("{int_p}{frac_p}");
        let num = combined.parse::<BigInt>().ok()?;
        Some(BigRational::new(num, den))
    } else {
        BigRational::from_float(v)
    }
}
