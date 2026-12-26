//! Recursive-descent Wolfram Language Parser.
//!
//! Parses Wolfram syntax: `Head[arg1, arg2]`, Lists `{a, b}`, Rules `x -> 0`,
//! ReplaceAll `expr /. rule`, Assignments `x = 5`, Function Definitions `f[x_] := x^2`,
//! Equations `==`, Comments `(* ... *)`, and Session Output Refs `%`, `%%`, `%k`.

use crate::cas::expr::RelOp;
use crate::safety::{MathError, MathResult, validate_input_text};

#[derive(Debug, Clone, PartialEq)]
pub enum WExpr {
    Int(String),
    Float(String),
    Sym(String),
    Str(String),
    OutRef(String),
    Call(String, Vec<WExpr>),
    List(Vec<WExpr>),
    Rule(Box<WExpr>, Box<WExpr>),
    ReplaceAll(Box<WExpr>, Box<WExpr>),
    Set(Box<WExpr>, Box<WExpr>),
    SetDelayed(Box<WExpr>, Box<WExpr>),
    Add(Vec<WExpr>),
    Mul(Vec<WExpr>),
    Neg(Box<WExpr>),
    Div(Box<WExpr>, Box<WExpr>),
    Pow(Box<WExpr>, Box<WExpr>),
    Rel(RelOp, Box<WExpr>, Box<WExpr>),
    Factorial(Box<WExpr>),
    Compound(Vec<WExpr>),
}

#[derive(Debug, Clone, PartialEq)]
enum WTok {
    Int(String),
    Float(String),
    Ident(String),
    Str(String),
    OutRef(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Bang,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Arrow,       // ->
    ReplaceAll,  // /.
    Postfix,     // //
    MapOp,       // /@
    At,          // @
    Dot,         // .
    Set,         // =
    SetDelayed,  // :=
    Eq,          // ==
    Ne,          // !=
    Lt,
    Le,
    Gt,
    Ge,
    Semicolon,
    Eof,
}

fn strip_wolfram_comments(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut depth = 0usize;
    while i < chars.len() {
        if i + 1 < chars.len() && chars[i] == '(' && chars[i + 1] == '*' {
            depth += 1;
            i += 2;
        } else if depth > 0 && i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == ')' {
            depth -= 1;
            i += 2;
        } else if depth == 0 {
            out.push(chars[i]);
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

fn tokenize_wolfram(input: &str) -> MathResult<Vec<WTok>> {
    let cleaned = strip_wolfram_comments(input);
    let chars: Vec<char> = cleaned.chars().collect();
    let mut i = 0;
    let mut toks = Vec::new();

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '"' {
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 1;
                }
                s.push(chars[i]);
                i += 1;
            }
            if i < chars.len() { i += 1; }
            toks.push(WTok::Str(s));
            continue;
        }
        if ch == '%' {
            let start = i;
            i += 1;
            if i < chars.len() && chars[i] == '%' {
                i += 1;
            } else {
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            toks.push(WTok::OutRef(chars[start..i].iter().collect()));
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) {
            let start = i;
            let mut is_flt = false;
            while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            if i < chars.len() && chars[i] == '.' {
                is_flt = true;
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') && i + 1 < chars.len()
                && ((chars[i + 1] == '+' || chars[i + 1] == '-') && i + 2 < chars.len() && chars[i + 2].is_ascii_digit()
                    || (is_flt && chars[i + 1].is_ascii_digit()))
            {
                is_flt = true;
                i += 1;
                if chars[i] == '+' || chars[i] == '-' { i += 1; }
                while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            }
            let num: String = chars[start..i].iter().collect();
            if is_flt { toks.push(WTok::Float(num)); } else { toks.push(WTok::Int(num)); }
            continue;
        }
        if ch.is_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            toks.push(WTok::Ident(chars[start..i].iter().collect()));
            continue;
        }
        match ch {
            '+' => { toks.push(WTok::Plus); i += 1; }
            '-' => {
                if i + 1 < chars.len() && chars[i + 1] == '>' {
                    toks.push(WTok::Arrow); i += 2;
                } else {
                    toks.push(WTok::Minus); i += 1;
                }
            }
            '*' => {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    toks.push(WTok::Caret); i += 2;
                } else {
                    toks.push(WTok::Star); i += 1;
                }
            }
            '/' => {
                if i + 1 < chars.len() && chars[i + 1] == '.' {
                    toks.push(WTok::ReplaceAll); i += 2;
                } else if i + 1 < chars.len() && chars[i + 1] == '/' {
                    toks.push(WTok::Postfix); i += 2;
                } else if i + 1 < chars.len() && chars[i + 1] == '@' {
                    toks.push(WTok::MapOp); i += 2;
                } else {
                    toks.push(WTok::Slash); i += 1;
                }
            }
            '@' => { toks.push(WTok::At); i += 1; }
            '.' => { toks.push(WTok::Dot); i += 1; }
            '^' => { toks.push(WTok::Caret); i += 1; }
            '!' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    toks.push(WTok::Ne); i += 2;
                } else {
                    toks.push(WTok::Bang); i += 1;
                }
            }
            ':' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    toks.push(WTok::SetDelayed); i += 2;
                } else {
                    return Err(MathError::Parse("Unexpected ':' (did you mean ':='?).".into()));
                }
            }
            '=' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    toks.push(WTok::Eq); i += 2;
                } else {
                    toks.push(WTok::Set); i += 1;
                }
            }
            '<' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    toks.push(WTok::Le); i += 2;
                } else {
                    toks.push(WTok::Lt); i += 1;
                }
            }
            '>' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    toks.push(WTok::Ge); i += 2;
                } else {
                    toks.push(WTok::Gt); i += 1;
                }
            }
            '(' => { toks.push(WTok::LParen); i += 1; }
            ')' => { toks.push(WTok::RParen); i += 1; }
            '[' => { toks.push(WTok::LBracket); i += 1; }
            ']' => { toks.push(WTok::RBracket); i += 1; }
            '{' => { toks.push(WTok::LBrace); i += 1; }
            '}' => { toks.push(WTok::RBrace); i += 1; }
            ',' => { toks.push(WTok::Comma); i += 1; }
            ';' => { toks.push(WTok::Semicolon); i += 1; }
            other => return Err(MathError::Parse(format!("Unexpected Wolfram token '{other}'."))),
        }
    }
    toks.push(WTok::Eof);
    Ok(toks)
}

struct WParser {
    toks: Vec<WTok>,
    pos: usize,
    depth: usize,
}

impl WParser {
    fn peek(&self) -> &WTok { self.toks.get(self.pos).unwrap_or(&WTok::Eof) }
    fn next(&mut self) -> WTok {
        let t = self.peek().clone();
        if self.pos < self.toks.len() { self.pos += 1; }
        t
    }
    fn enter(&mut self) -> MathResult<()> {
        self.depth += 1;
        if self.depth > 128 { return Err(MathError::Safety("Wolfram AST depth exceeded limit.".into())); }
        Ok(())
    }
    fn leave(&mut self) { self.depth = self.depth.saturating_sub(1); }

    fn parse_stmt(&mut self) -> MathResult<WExpr> {
        let mut stmts = vec![self.parse_assign()?];
        while matches!(self.peek(), WTok::Semicolon) {
            self.next();
            if matches!(self.peek(), WTok::Eof) {
                break;
            }
            stmts.push(self.parse_assign()?);
        }
        Ok(if stmts.len() == 1 {
            stmts.pop().unwrap()
        } else {
            WExpr::Compound(stmts)
        })
    }

    fn parse_assign(&mut self) -> MathResult<WExpr> {
        self.enter()?;
        let res = (|| {
            let lhs = self.parse_postfix_apply()?;
            match self.peek() {
                WTok::Set => {
                    self.next();
                    Ok(WExpr::Set(Box::new(lhs), Box::new(self.parse_assign()?)))
                }
                WTok::SetDelayed => {
                    self.next();
                    Ok(WExpr::SetDelayed(Box::new(lhs), Box::new(self.parse_assign()?)))
                }
                _ => Ok(lhs),
            }
        })();
        self.leave();
        res
    }

    fn parse_postfix_apply(&mut self) -> MathResult<WExpr> {
        let mut lhs = self.parse_replace()?;
        while matches!(self.peek(), WTok::Postfix) {
            self.next();
            let rhs = self.parse_replace()?;
            lhs = match rhs {
                WExpr::Sym(head) => WExpr::Call(head, vec![lhs]),
                other => WExpr::Call("Apply".into(), vec![other, lhs]),
            };
        }
        Ok(lhs)
    }

    fn parse_replace(&mut self) -> MathResult<WExpr> {
        let mut lhs = self.parse_rule()?;
        while matches!(self.peek(), WTok::ReplaceAll) {
            self.next();
            let rhs = self.parse_rule()?;
            lhs = WExpr::ReplaceAll(Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_rule(&mut self) -> MathResult<WExpr> {
        self.enter()?;
        let res = (|| {
            let lhs = self.parse_rel()?;
            if matches!(self.peek(), WTok::Arrow) {
                self.next();
                Ok(WExpr::Rule(Box::new(lhs), Box::new(self.parse_rule()?)))
            } else {
                Ok(lhs)
            }
        })();
        self.leave();
        res
    }

    fn parse_rel(&mut self) -> MathResult<WExpr> {
        let lhs = self.parse_add()?;
        let op = match self.peek() {
            WTok::Eq => Some(RelOp::Eq),
            WTok::Ne => Some(RelOp::Ne),
            WTok::Lt => Some(RelOp::Lt),
            WTok::Le => Some(RelOp::Le),
            WTok::Gt => Some(RelOp::Gt),
            WTok::Ge => Some(RelOp::Ge),
            _ => None,
        };
        if let Some(rel) = op {
            self.next();
            Ok(WExpr::Rel(rel, Box::new(lhs), Box::new(self.parse_add()?)))
        } else {
            Ok(lhs)
        }
    }

    fn parse_add(&mut self) -> MathResult<WExpr> {
        self.enter()?;
        let mut terms = vec![self.parse_dot()?];
        loop {
            match self.peek() {
                WTok::Plus => { self.next(); terms.push(self.parse_dot()?); }
                WTok::Minus => { self.next(); terms.push(WExpr::Neg(Box::new(self.parse_dot()?))); }
                _ => break,
            }
        }
        self.leave();
        Ok(if terms.len() == 1 { terms.into_iter().next().unwrap() } else { WExpr::Add(terms) })
    }

    fn parse_dot(&mut self) -> MathResult<WExpr> {
        let mut lhs = self.parse_mul()?;
        while matches!(self.peek(), WTok::Dot) {
            self.next();
            let rhs = self.parse_mul()?;
            lhs = WExpr::Call("Dot".into(), vec![lhs, rhs]);
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> MathResult<WExpr> {
        self.enter()?;
        let mut cur = self.parse_unary()?;
        loop {
            match self.peek() {
                WTok::Star => {
                    self.next();
                    let rhs = self.parse_unary()?;
                    cur = match cur {
                        WExpr::Mul(mut fs) => { fs.push(rhs); WExpr::Mul(fs) }
                        other => WExpr::Mul(vec![other, rhs]),
                    };
                }
                WTok::Slash => {
                    self.next();
                    let rhs = self.parse_unary()?;
                    cur = WExpr::Div(Box::new(cur), Box::new(rhs));
                }
                WTok::Ident(_) | WTok::LParen | WTok::OutRef(_) => {
                    // Implicit multiplication (e.g. `2 x`, `3 Sin[x]`, `(x+1)(x-1)`)
                    let rhs = self.parse_pow()?;
                    cur = match cur {
                        WExpr::Mul(mut fs) => { fs.push(rhs); WExpr::Mul(fs) }
                        other => WExpr::Mul(vec![other, rhs]),
                    };
                }
                _ => break,
            }
        }
        self.leave();
        Ok(cur)
    }

    fn parse_unary(&mut self) -> MathResult<WExpr> {
        self.enter()?;
        let res = match self.peek() {
            WTok::Plus => { self.next(); self.parse_unary() }
            WTok::Minus => { self.next(); self.parse_unary().map(|e| WExpr::Neg(Box::new(e))) }
            _ => self.parse_prefix_apply(),
        };
        self.leave();
        res
    }

    fn parse_prefix_apply(&mut self) -> MathResult<WExpr> {
        let lhs = self.parse_pow()?;
        match self.peek() {
            WTok::At => {
                self.next();
                let rhs = self.parse_unary()?;
                match lhs {
                    WExpr::Sym(head) => Ok(WExpr::Call(head, vec![rhs])),
                    other => Ok(WExpr::Call("Apply".into(), vec![other, rhs])),
                }
            }
            WTok::MapOp => {
                self.next();
                let rhs = self.parse_unary()?;
                Ok(WExpr::Call("Map".into(), vec![lhs, rhs]))
            }
            _ => Ok(lhs),
        }
    }

    fn parse_pow(&mut self) -> MathResult<WExpr> {
        self.enter()?;
        let base = self.parse_postfix()?;
        let res = if matches!(self.peek(), WTok::Caret) {
            self.next();
            WExpr::Pow(Box::new(base), Box::new(self.parse_unary()?))
        } else {
            base
        };
        self.leave();
        Ok(res)
    }

    fn parse_postfix(&mut self) -> MathResult<WExpr> {
        let mut e = self.parse_primary()?;
        while matches!(self.peek(), WTok::Bang) {
            self.next();
            e = WExpr::Factorial(Box::new(e));
        }
        Ok(e)
    }

    fn parse_primary(&mut self) -> MathResult<WExpr> {
        self.enter()?;
        let res = match self.next() {
            WTok::Int(s) => Ok(WExpr::Int(s)),
            WTok::Float(s) => Ok(WExpr::Float(s)),
            WTok::Str(s) => Ok(WExpr::Str(s)),
            WTok::OutRef(s) => Ok(WExpr::OutRef(s)),
            WTok::Ident(name) => {
                if matches!(self.peek(), WTok::LBracket) {
                    self.next();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), WTok::RBracket) {
                        loop {
                            args.push(self.parse_assign()?);
                            if matches!(self.peek(), WTok::Comma) { self.next(); } else { break; }
                        }
                    }
                    if !matches!(self.next(), WTok::RBracket) {
                        return Err(MathError::Parse(format!("Expected ']' closing {name}[...].")));
                    }
                    Ok(WExpr::Call(name, args))
                } else if matches!(self.peek(), WTok::LParen) {
                    // Also allow standard `sin(x)` inside Wolfram expressions!
                    self.next();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), WTok::RParen) {
                        loop {
                            args.push(self.parse_assign()?);
                            if matches!(self.peek(), WTok::Comma) { self.next(); } else { break; }
                        }
                    }
                    if !matches!(self.next(), WTok::RParen) {
                        return Err(MathError::Parse(format!("Expected ')' closing {name}(...).")));
                    }
                    Ok(WExpr::Call(name, args))
                } else {
                    Ok(WExpr::Sym(name))
                }
            }
            WTok::LParen => {
                let inner = self.parse_assign()?;
                if !matches!(self.next(), WTok::RParen) {
                    return Err(MathError::Parse("Unclosed '('.".into()));
                }
                Ok(inner)
            }
            WTok::LBrace => {
                let mut items = Vec::new();
                if !matches!(self.peek(), WTok::RBrace) {
                    loop {
                        items.push(self.parse_assign()?);
                        if matches!(self.peek(), WTok::Comma) { self.next(); } else { break; }
                    }
                }
                if !matches!(self.next(), WTok::RBrace) {
                    return Err(MathError::Parse("Unclosed '{' list.".into()));
                }
                Ok(WExpr::List(items))
            }
            other => Err(MathError::Parse(format!("Unexpected Wolfram token {other:?}."))),
        };
        self.leave();
        res
    }
}

pub fn parse_wolfram(input: &str) -> MathResult<WExpr> {
    let valid = validate_input_text(input)?;
    let toks = tokenize_wolfram(valid)?;
    let mut p = WParser { toks, pos: 0, depth: 0 };
    let expr = p.parse_stmt()?;
    if !matches!(p.peek(), WTok::Eof) {
        return Err(MathError::Parse(format!("Unexpected trailing token {:?} in Wolfram input.", p.peek())));
    }
    Ok(expr)
}
