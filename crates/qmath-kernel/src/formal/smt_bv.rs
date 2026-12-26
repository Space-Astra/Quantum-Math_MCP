//! Exact Fixed-Width Bit-Vector SMT Solver (`QF_BV`) via Bit-Blasting into Tseitin CNF + DPLL.
//!
//! Formally proves or finds exact bit-level counterexamples for bitwise identities,
//! modular wrap-around arithmetic, unsigned/signed overflow checks, and hardware logic!

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use crate::engines::logic::{BoolExpr, sat_solve};
use crate::safety::{MathError, MathResult};

#[derive(Debug, Clone)]
enum BvExpr {
    Const(u64),
    Var(String),
    Not(Box<BvExpr>),
    Neg(Box<BvExpr>),
    Add(Box<BvExpr>, Box<BvExpr>),
    Sub(Box<BvExpr>, Box<BvExpr>),
    And(Box<BvExpr>, Box<BvExpr>),
    Or(Box<BvExpr>, Box<BvExpr>),
    Xor(Box<BvExpr>, Box<BvExpr>),
    Shl(Box<BvExpr>, usize),
    Shr(Box<BvExpr>, usize),
}

#[derive(Debug, Clone)]
enum BvPred {
    Eq(BvExpr, BvExpr),
    Ne(BvExpr, BvExpr),
    Ult(BvExpr, BvExpr),
    Ule(BvExpr, BvExpr),
    Ugt(BvExpr, BvExpr),
    Uge(BvExpr, BvExpr),
    And(Box<BvPred>, Box<BvPred>),
    Or(Box<BvPred>, Box<BvPred>),
    Not(Box<BvPred>),
    Implies(Box<BvPred>, Box<BvPred>),
}

/// Bit-vector represented as `width` LSB-first boolean formulas.
type Bits = Vec<BoolExpr>;

fn bv_const(val: u64, width: usize) -> Bits {
    (0..width).map(|i| BoolExpr::Const(((val >> i) & 1) == 1)).collect()
}

fn bv_var(name: &str, width: usize) -> Bits {
    (0..width).map(|i| BoolExpr::Var(format!("{name}__b{i}"))).collect()
}

fn bv_not(a: &Bits) -> Bits {
    a.iter().map(|b| BoolExpr::Not(Box::new(b.clone()))).collect()
}

fn bv_bin(a: &Bits, b: &Bits, f: fn(Box<BoolExpr>, Box<BoolExpr>) -> BoolExpr) -> Bits {
    a.iter().zip(b.iter()).map(|(x, y)| f(Box::new(x.clone()), Box::new(y.clone()))).collect()
}

fn bv_add(a: &Bits, b: &Bits) -> Bits {
    let mut out = Vec::with_capacity(a.len());
    let mut carry = BoolExpr::Const(false);
    for (ai, bi) in a.iter().zip(b.iter()) {
        let axorb = BoolExpr::Xor(Box::new(ai.clone()), Box::new(bi.clone()));
        let sum = BoolExpr::Xor(Box::new(axorb.clone()), Box::new(carry.clone()));
        let c1 = BoolExpr::And(Box::new(ai.clone()), Box::new(bi.clone()));
        let c2 = BoolExpr::And(Box::new(axorb), Box::new(carry));
        carry = BoolExpr::Or(Box::new(c1), Box::new(c2));
        out.push(sum);
    }
    out
}

fn bv_neg(a: &Bits) -> Bits {
    let inv = bv_not(a);
    let one = bv_const(1, a.len());
    bv_add(&inv, &one)
}

fn bv_sub(a: &Bits, b: &Bits) -> Bits {
    bv_add(a, &bv_neg(b))
}

fn bv_shl(a: &Bits, shift: usize) -> Bits {
    let w = a.len();
    (0..w)
        .map(|i| if i < shift { BoolExpr::Const(false) } else { a[i - shift].clone() })
        .collect()
}

fn bv_shr(a: &Bits, shift: usize) -> Bits {
    let w = a.len();
    (0..w)
        .map(|i| if i + shift >= w { BoolExpr::Const(false) } else { a[i + shift].clone() })
        .collect()
}

fn bv_eq(a: &Bits, b: &Bits) -> BoolExpr {
    let mut acc = BoolExpr::Const(true);
    for (ai, bi) in a.iter().zip(b.iter()) {
        let eq = BoolExpr::Iff(Box::new(ai.clone()), Box::new(bi.clone()));
        acc = BoolExpr::And(Box::new(acc), Box::new(eq));
    }
    acc
}

fn bv_ult(a: &Bits, b: &Bits) -> BoolExpr {
    // Unsigned a < b: compare MSB down to LSB
    let mut lt = BoolExpr::Const(false);
    for (ai, bi) in a.iter().zip(b.iter()) {
        let ai_lt_bi = BoolExpr::And(Box::new(BoolExpr::Not(Box::new(ai.clone()))), Box::new(bi.clone()));
        let eq = BoolExpr::Iff(Box::new(ai.clone()), Box::new(bi.clone()));
        lt = BoolExpr::Or(Box::new(ai_lt_bi), Box::new(BoolExpr::And(Box::new(eq), Box::new(lt))));
    }
    lt
}

fn blast_expr(e: &BvExpr, w: usize, vars: &mut Vec<String>) -> Bits {
    match e {
        BvExpr::Const(v) => bv_const(*v, w),
        BvExpr::Var(s) => {
            if !vars.contains(s) { vars.push(s.clone()); }
            bv_var(s, w)
        }
        BvExpr::Not(a) => bv_not(&blast_expr(a, w, vars)),
        BvExpr::Neg(a) => bv_neg(&blast_expr(a, w, vars)),
        BvExpr::Add(a, b) => bv_add(&blast_expr(a, w, vars), &blast_expr(b, w, vars)),
        BvExpr::Sub(a, b) => bv_sub(&blast_expr(a, w, vars), &blast_expr(b, w, vars)),
        BvExpr::And(a, b) => bv_bin(&blast_expr(a, w, vars), &blast_expr(b, w, vars), BoolExpr::And),
        BvExpr::Or(a, b) => bv_bin(&blast_expr(a, w, vars), &blast_expr(b, w, vars), BoolExpr::Or),
        BvExpr::Xor(a, b) => bv_bin(&blast_expr(a, w, vars), &blast_expr(b, w, vars), BoolExpr::Xor),
        BvExpr::Shl(a, s) => bv_shl(&blast_expr(a, w, vars), *s),
        BvExpr::Shr(a, s) => bv_shr(&blast_expr(a, w, vars), *s),
    }
}

fn blast_pred(p: &BvPred, w: usize, vars: &mut Vec<String>) -> BoolExpr {
    match p {
        BvPred::Eq(a, b) => bv_eq(&blast_expr(a, w, vars), &blast_expr(b, w, vars)),
        BvPred::Ne(a, b) => BoolExpr::Not(Box::new(bv_eq(&blast_expr(a, w, vars), &blast_expr(b, w, vars)))),
        BvPred::Ult(a, b) => bv_ult(&blast_expr(a, w, vars), &blast_expr(b, w, vars)),
        BvPred::Ugt(a, b) => bv_ult(&blast_expr(b, w, vars), &blast_expr(a, w, vars)),
        BvPred::Ule(a, b) => BoolExpr::Not(Box::new(bv_ult(&blast_expr(b, w, vars), &blast_expr(a, w, vars)))),
        BvPred::Uge(a, b) => BoolExpr::Not(Box::new(bv_ult(&blast_expr(a, w, vars), &blast_expr(b, w, vars)))),
        BvPred::And(a, b) => BoolExpr::And(Box::new(blast_pred(a, w, vars)), Box::new(blast_pred(b, w, vars))),
        BvPred::Or(a, b) => BoolExpr::Or(Box::new(blast_pred(a, w, vars)), Box::new(blast_pred(b, w, vars))),
        BvPred::Not(a) => BoolExpr::Not(Box::new(blast_pred(a, w, vars))),
        BvPred::Implies(a, b) => BoolExpr::Implies(Box::new(blast_pred(a, w, vars)), Box::new(blast_pred(b, w, vars))),
    }
}

// ============================================================================
// Recursive-Descent Bit-Vector Formula Parser
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(u64),
    Ident(String),
    Plus, Minus, BitAnd, BitOr, BitXor, BitNot, Shl, Shr,
    Eq, Ne, Lt, Le, Gt, Ge,
    LAnd, LOr, LNot, Imp,
    LParen, RParen, Eof,
}

fn lex_bv(input: &str) -> MathResult<Vec<Tok>> {
    let cs: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < cs.len() {
        let ch = cs[i];
        if ch.is_whitespace() { i += 1; continue; }
        if ch.is_ascii_digit() {
            let st = i;
            if ch == '0' && i + 1 < cs.len() && (cs[i + 1] == 'x' || cs[i + 1] == 'X') {
                i += 2;
                let hst = i;
                while i < cs.len() && cs[i].is_ascii_hexdigit() { i += 1; }
                let hs: String = cs[hst..i].iter().collect();
                let v = u64::from_str_radix(&hs, 16).map_err(|_| MathError::Parse(format!("Bad hex 0x{hs}")))?;
                out.push(Tok::Num(v));
            } else {
                while i < cs.len() && cs[i].is_ascii_digit() { i += 1; }
                let ns: String = cs[st..i].iter().collect();
                let v = ns.parse::<u64>().map_err(|_| MathError::Parse(format!("Bad int {ns}")))?;
                out.push(Tok::Num(v));
            }
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let st = i;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') { i += 1; }
            out.push(Tok::Ident(cs[st..i].iter().collect()));
            continue;
        }
        let nxt = cs.get(i + 1).copied();
        match (ch, nxt) {
            ('&', Some('&')) => { out.push(Tok::LAnd); i += 2; }
            ('|', Some('|')) => { out.push(Tok::LOr); i += 2; }
            ('-', Some('>')) | ('=', Some('>')) => { out.push(Tok::Imp); i += 2; }
            ('=', Some('=')) => { out.push(Tok::Eq); i += 2; }
            ('!', Some('=')) => { out.push(Tok::Ne); i += 2; }
            ('<', Some('=')) => { out.push(Tok::Le); i += 2; }
            ('>', Some('=')) => { out.push(Tok::Ge); i += 2; }
            ('<', Some('<')) => { out.push(Tok::Shl); i += 2; }
            ('>', Some('>')) => { out.push(Tok::Shr); i += 2; }
            ('=', _) => { out.push(Tok::Eq); i += 1; }
            ('<', _) => { out.push(Tok::Lt); i += 1; }
            ('>', _) => { out.push(Tok::Gt); i += 1; }
            ('+', _) => { out.push(Tok::Plus); i += 1; }
            ('-', _) => { out.push(Tok::Minus); i += 1; }
            ('&', _) => { out.push(Tok::BitAnd); i += 1; }
            ('|', _) => { out.push(Tok::BitOr); i += 1; }
            ('^', _) => { out.push(Tok::BitXor); i += 1; }
            ('~', _) => { out.push(Tok::BitNot); i += 1; }
            ('!', _) => { out.push(Tok::LNot); i += 1; }
            ('(', _) => { out.push(Tok::LParen); i += 1; }
            (')', _) => { out.push(Tok::RParen); i += 1; }
            _ => return Err(MathError::Parse(format!("Unexpected BV char '{ch}'."))),
        }
    }
    out.push(Tok::Eof);
    Ok(out)
}

struct BvParser { toks: Vec<Tok>, pos: usize }

impl BvParser {
    fn peek(&self) -> &Tok { self.toks.get(self.pos).unwrap_or(&Tok::Eof) }
    fn next(&mut self) -> Tok {
        let t = self.peek().clone();
        if self.pos < self.toks.len() { self.pos += 1; }
        t
    }
    fn parse_imp(&mut self) -> MathResult<BvPred> {
        let l = self.parse_lor()?;
        if matches!(self.peek(), Tok::Imp) {
            self.next();
            Ok(BvPred::Implies(Box::new(l), Box::new(self.parse_imp()?)))
        } else {
            Ok(l)
        }
    }
    fn parse_lor(&mut self) -> MathResult<BvPred> {
        let mut l = self.parse_land()?;
        while matches!(self.peek(), Tok::LOr) {
            self.next();
            l = BvPred::Or(Box::new(l), Box::new(self.parse_land()?));
        }
        Ok(l)
    }
    fn parse_land(&mut self) -> MathResult<BvPred> {
        let mut l = self.parse_lnot()?;
        while matches!(self.peek(), Tok::LAnd) {
            self.next();
            l = BvPred::And(Box::new(l), Box::new(self.parse_lnot()?));
        }
        Ok(l)
    }
    fn parse_lnot(&mut self) -> MathResult<BvPred> {
        if matches!(self.peek(), Tok::LNot) {
            self.next();
            return Ok(BvPred::Not(Box::new(self.parse_lnot()?)));
        }
        // Check if parenthesized predicate vs parenthesized arithmetic expression
        let save = self.pos;
        if matches!(self.peek(), Tok::LParen) {
            self.next();
            if let Ok(p) = self.parse_imp()
                && matches!(self.peek(), Tok::RParen)
            {
                self.next();
                return Ok(p);
            }
            self.pos = save;
        }
        self.parse_cmp()
    }
    fn parse_cmp(&mut self) -> MathResult<BvPred> {
        let l = self.parse_bitor()?;
        match self.next() {
            Tok::Eq => Ok(BvPred::Eq(l, self.parse_bitor()?)),
            Tok::Ne => Ok(BvPred::Ne(l, self.parse_bitor()?)),
            Tok::Lt => Ok(BvPred::Ult(l, self.parse_bitor()?)),
            Tok::Le => Ok(BvPred::Ule(l, self.parse_bitor()?)),
            Tok::Gt => Ok(BvPred::Ugt(l, self.parse_bitor()?)),
            Tok::Ge => Ok(BvPred::Uge(l, self.parse_bitor()?)),
            other => Err(MathError::Parse(format!("Expected BV comparison operator, got {other:?}."))),
        }
    }
    fn parse_bitor(&mut self) -> MathResult<BvExpr> {
        let mut l = self.parse_bitxor()?;
        while matches!(self.peek(), Tok::BitOr) { self.next(); l = BvExpr::Or(Box::new(l), Box::new(self.parse_bitxor()?)); }
        Ok(l)
    }
    fn parse_bitxor(&mut self) -> MathResult<BvExpr> {
        let mut l = self.parse_bitand()?;
        while matches!(self.peek(), Tok::BitXor) { self.next(); l = BvExpr::Xor(Box::new(l), Box::new(self.parse_bitand()?)); }
        Ok(l)
    }
    fn parse_bitand(&mut self) -> MathResult<BvExpr> {
        let mut l = self.parse_shift()?;
        while matches!(self.peek(), Tok::BitAnd) { self.next(); l = BvExpr::And(Box::new(l), Box::new(self.parse_shift()?)); }
        Ok(l)
    }
    fn parse_shift(&mut self) -> MathResult<BvExpr> {
        let mut l = self.parse_add()?;
        loop {
            match self.peek() {
                Tok::Shl => {
                    self.next();
                    let Tok::Num(k) = self.next() else { return Err(MathError::Parse("Shift amount must be constant integer.".into())); };
                    l = BvExpr::Shl(Box::new(l), k as usize);
                }
                Tok::Shr => {
                    self.next();
                    let Tok::Num(k) = self.next() else { return Err(MathError::Parse("Shift amount must be constant integer.".into())); };
                    l = BvExpr::Shr(Box::new(l), k as usize);
                }
                _ => break,
            }
        }
        Ok(l)
    }
    fn parse_add(&mut self) -> MathResult<BvExpr> {
        let mut l = self.parse_unary()?;
        loop {
            match self.peek() {
                Tok::Plus => { self.next(); l = BvExpr::Add(Box::new(l), Box::new(self.parse_unary()?)); }
                Tok::Minus => { self.next(); l = BvExpr::Sub(Box::new(l), Box::new(self.parse_unary()?)); }
                _ => break,
            }
        }
        Ok(l)
    }
    fn parse_unary(&mut self) -> MathResult<BvExpr> {
        match self.peek() {
            Tok::BitNot => { self.next(); Ok(BvExpr::Not(Box::new(self.parse_unary()?))) }
            Tok::Minus => { self.next(); Ok(BvExpr::Neg(Box::new(self.parse_unary()?))) }
            _ => self.parse_atom(),
        }
    }
    fn parse_atom(&mut self) -> MathResult<BvExpr> {
        match self.next() {
            Tok::Num(v) => Ok(BvExpr::Const(v)),
            Tok::Ident(s) => Ok(BvExpr::Var(s)),
            Tok::LParen => {
                let e = self.parse_bitor()?;
                if !matches!(self.next(), Tok::RParen) { return Err(MathError::Parse("Unclosed '(' in BV expr.".into())); }
                Ok(e)
            }
            other => Err(MathError::Parse(format!("Unexpected BV atom {other:?}."))),
        }
    }
}

fn decode_bv_model(sat_model: &BTreeMap<String, bool>, vars: &[String], width: usize) -> HashMap<String, Value> {
    let mut out = HashMap::new();
    for v in vars {
        let mut acc = 0u64;
        for i in 0..width {
            if *sat_model.get(&format!("{v}__b{i}")).unwrap_or(&false) {
                acc |= 1u64 << i;
            }
        }
        out.insert(v.clone(), json!({
            "unsigned": acc,
            "hex": format!("0x{:0w$X}", acc, w = width.div_ceil(4)),
            "binary": format!("0b{:0width$b}", acc),
        }));
    }
    out
}

/// Prove a bit-vector theorem (all-quantified over w-bit unsigned integers) or find an exact bit-level counterexample!
pub fn run_smt_bv(params: &Value) -> MathResult<Value> {
    let width = params["bit_width"].as_u64().unwrap_or(8) as usize;
    if width == 0 || width > 16 {
        return Err(MathError::Safety(
            "Pure-Rust bit-blasting QF_BV supports bit_width in 1..=16 (e.g. 4, 8, 16) for instant formal proofs.".into(),
        ));
    }
    let formula_s = params["theorem"]
        .as_str()
        .or_else(|| params["formula"].as_str())
        .ok_or_else(|| MathError::Parse("Provide 'theorem' (or 'formula') e.g. '(x & y) + (x | y) == x + y'.".into()))?;
    let prove = params["prove"].as_bool().unwrap_or(true);

    let toks = lex_bv(formula_s)?;
    let mut p = BvParser { toks, pos: 0 };
    let pred = p.parse_imp()?;
    let mut vars = Vec::new();
    let blasted = blast_pred(&pred, width, &mut vars);

    let query = if prove { BoolExpr::Not(Box::new(blasted)) } else { blasted };
    let sat = sat_solve(&query);

    if prove {
        match sat {
            None => Ok(json!({
                "status": "PROVED",
                "valid": true,
                "logic": format!("QF_BV (bit-width = {width}, exact bit-blasted DPLL)"),
                "variables": vars,
                "certificate": format!("Verified across all 2^{} bit-vector assignments (negation is UNSAT).", width * vars.len()),
            })),
            Some(model) => Ok(json!({
                "status": "REFUTED",
                "valid": false,
                "logic": format!("QF_BV (bit-width = {width})"),
                "counterexample": decode_bv_model(&model, &vars, width),
            })),
        }
    } else {
        match sat {
            Some(model) => Ok(json!({
                "status": "SAT",
                "satisfiable": true,
                "bit_width": width,
                "model": decode_bv_model(&model, &vars, width),
            })),
            None => Ok(json!({
                "status": "UNSAT",
                "satisfiable": false,
                "bit_width": width,
            })),
        }
    }
}
