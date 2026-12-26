//! Exact Fixed-Width Bit-Vector SMT Solver (`QF_BV`) via Hash-Consed DAG Bit-Blasting + CDCL SAT.
//!
//! Uses structural hashing (AIG/XOR canonicalization + constant folding) to emit compact linear CNF
//! in $O(w)$ gates, then solves with Pure-Rust CDCL (`2-Watched Literals`, `1-UIP`, `VSIDS`, Luby
//! restarts) under a cooperative deadline and conflict budget.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::engines::logic::{SatOutcomeRaw, solve_cnf_cdcl};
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

/// Bit-vector represented as `width` LSB-first signed CNF literals (`TRUE = 1`, `FALSE = -1`).
type Bits = Vec<i32>;

const LIT_TRUE: i32 = 1;
const LIT_FALSE: i32 = -1;

/// Hash-consed DAG circuit builder emitting compact canonical Tseitin CNF.
struct BitCircuit {
    next_var: i32,
    clauses: Vec<Vec<i32>>,
    var_bits: HashMap<String, Bits>,
    vars: Vec<String>,
    /// Canonical cache: `(kind, a, b)` -> literal, where `kind = 0` is AND and `kind = 1` is XOR.
    gate_cache: HashMap<(u8, i32, i32), i32>,
}

impl BitCircuit {
    fn new() -> Self {
        Self {
            next_var: 2,
            clauses: vec![vec![LIT_TRUE]],
            var_bits: HashMap::new(),
            vars: Vec::new(),
            gate_cache: HashMap::new(),
        }
    }

    fn fresh(&mut self) -> i32 {
        let v = self.next_var;
        self.next_var += 1;
        v
    }

    fn num_vars(&self) -> usize {
        (self.next_var - 1) as usize
    }

    fn bv_var(&mut self, name: &str, width: usize) -> Bits {
        if let Some(bits) = self.var_bits.get(name) {
            return bits.clone();
        }
        let bits: Bits = (0..width).map(|_| self.fresh()).collect();
        self.vars.push(name.to_string());
        self.var_bits.insert(name.to_string(), bits.clone());
        bits
    }

    fn and(&mut self, a: i32, b: i32) -> i32 {
        if a == LIT_FALSE || b == LIT_FALSE {
            return LIT_FALSE;
        }
        if a == LIT_TRUE {
            return b;
        }
        if b == LIT_TRUE {
            return a;
        }
        if a == b {
            return a;
        }
        if a == -b {
            return LIT_FALSE;
        }
        let (x, y) = if a < b { (a, b) } else { (b, a) };
        if let Some(&cached) = self.gate_cache.get(&(0, x, y)) {
            return cached;
        }
        let v = self.fresh();
        self.clauses.push(vec![-v, x]);
        self.clauses.push(vec![-v, y]);
        self.clauses.push(vec![v, -x, -y]);
        self.gate_cache.insert((0, x, y), v);
        v
    }

    fn xor(&mut self, a: i32, b: i32) -> i32 {
        if a == LIT_FALSE {
            return b;
        }
        if b == LIT_FALSE {
            return a;
        }
        if a == LIT_TRUE {
            return -b;
        }
        if b == LIT_TRUE {
            return -a;
        }
        if a == b {
            return LIT_FALSE;
        }
        if a == -b {
            return LIT_TRUE;
        }
        let neg = (a < 0) ^ (b < 0);
        let (mut x, mut y) = (a.abs(), b.abs());
        if x > y {
            std::mem::swap(&mut x, &mut y);
        }
        let v = if let Some(&cached) = self.gate_cache.get(&(1, x, y)) {
            cached
        } else {
            let v = self.fresh();
            self.clauses.push(vec![-v, x, y]);
            self.clauses.push(vec![-v, -x, -y]);
            self.clauses.push(vec![v, -x, y]);
            self.clauses.push(vec![v, x, -y]);
            self.gate_cache.insert((1, x, y), v);
            v
        };
        if neg { -v } else { v }
    }

    #[inline]
    fn or(&mut self, a: i32, b: i32) -> i32 {
        -self.and(-a, -b)
    }

    #[inline]
    fn iff(&mut self, a: i32, b: i32) -> i32 {
        -self.xor(a, b)
    }

    #[inline]
    fn implies(&mut self, a: i32, b: i32) -> i32 {
        self.or(-a, b)
    }

    fn bv_const(&self, val: u64, width: usize) -> Bits {
        (0..width)
            .map(|i| if ((val >> i) & 1) == 1 { LIT_TRUE } else { LIT_FALSE })
            .collect()
    }

    fn bv_not(&self, a: &Bits) -> Bits {
        a.iter().map(|&b| -b).collect()
    }

    fn bv_add(&mut self, a: &Bits, b: &Bits) -> Bits {
        let mut out = Vec::with_capacity(a.len());
        let mut carry = LIT_FALSE;
        for (&ai, &bi) in a.iter().zip(b.iter()) {
            let axorb = self.xor(ai, bi);
            let sum = self.xor(axorb, carry);
            let c1 = self.and(ai, bi);
            let c2 = self.and(axorb, carry);
            carry = self.or(c1, c2);
            out.push(sum);
        }
        out
    }

    fn bv_neg(&mut self, a: &Bits) -> Bits {
        let inv = self.bv_not(a);
        let one = self.bv_const(1, a.len());
        self.bv_add(&inv, &one)
    }

    fn bv_sub(&mut self, a: &Bits, b: &Bits) -> Bits {
        let nb = self.bv_neg(b);
        self.bv_add(a, &nb)
    }

    fn bv_shl(&self, a: &Bits, shift: usize) -> Bits {
        let w = a.len();
        (0..w).map(|i| if i < shift { LIT_FALSE } else { a[i - shift] }).collect()
    }

    fn bv_shr(&self, a: &Bits, shift: usize) -> Bits {
        let w = a.len();
        (0..w).map(|i| if i + shift >= w { LIT_FALSE } else { a[i + shift] }).collect()
    }

    fn bv_eq(&mut self, a: &Bits, b: &Bits) -> i32 {
        let mut acc = LIT_TRUE;
        for (&ai, &bi) in a.iter().zip(b.iter()) {
            let eq = self.iff(ai, bi);
            acc = self.and(acc, eq);
            if acc == LIT_FALSE {
                return LIT_FALSE;
            }
        }
        acc
    }

    fn bv_ult(&mut self, a: &Bits, b: &Bits) -> i32 {
        let mut lt = LIT_FALSE;
        for (&ai, &bi) in a.iter().zip(b.iter()) {
            let ai_lt_bi = self.and(-ai, bi);
            let eq = self.iff(ai, bi);
            let eq_and_lt = self.and(eq, lt);
            lt = self.or(ai_lt_bi, eq_and_lt);
        }
        lt
    }

    fn blast_expr(&mut self, e: &BvExpr, w: usize) -> Bits {
        match e {
            BvExpr::Const(v) => self.bv_const(*v, w),
            BvExpr::Var(s) => self.bv_var(s, w),
            BvExpr::Not(a) => {
                let ab = self.blast_expr(a, w);
                self.bv_not(&ab)
            }
            BvExpr::Neg(a) => {
                let ab = self.blast_expr(a, w);
                self.bv_neg(&ab)
            }
            BvExpr::Add(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                self.bv_add(&ab, &bb)
            }
            BvExpr::Sub(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                self.bv_sub(&ab, &bb)
            }
            BvExpr::And(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                ab.iter().zip(&bb).map(|(&x, &y)| self.and(x, y)).collect()
            }
            BvExpr::Or(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                ab.iter().zip(&bb).map(|(&x, &y)| self.or(x, y)).collect()
            }
            BvExpr::Xor(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                ab.iter().zip(&bb).map(|(&x, &y)| self.xor(x, y)).collect()
            }
            BvExpr::Shl(a, s) => {
                let ab = self.blast_expr(a, w);
                self.bv_shl(&ab, *s)
            }
            BvExpr::Shr(a, s) => {
                let ab = self.blast_expr(a, w);
                self.bv_shr(&ab, *s)
            }
        }
    }

    fn blast_pred(&mut self, p: &BvPred, w: usize) -> i32 {
        match p {
            BvPred::Eq(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                self.bv_eq(&ab, &bb)
            }
            BvPred::Ne(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                -self.bv_eq(&ab, &bb)
            }
            BvPred::Ult(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                self.bv_ult(&ab, &bb)
            }
            BvPred::Ugt(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                self.bv_ult(&bb, &ab)
            }
            BvPred::Ule(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                -self.bv_ult(&bb, &ab)
            }
            BvPred::Uge(a, b) => {
                let ab = self.blast_expr(a, w);
                let bb = self.blast_expr(b, w);
                -self.bv_ult(&ab, &bb)
            }
            BvPred::And(a, b) => {
                let ap = self.blast_pred(a, w);
                let bp = self.blast_pred(b, w);
                self.and(ap, bp)
            }
            BvPred::Or(a, b) => {
                let ap = self.blast_pred(a, w);
                let bp = self.blast_pred(b, w);
                self.or(ap, bp)
            }
            BvPred::Not(a) => -self.blast_pred(a, w),
            BvPred::Implies(a, b) => {
                let ap = self.blast_pred(a, w);
                let bp = self.blast_pred(b, w);
                self.implies(ap, bp)
            }
        }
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

fn decode_bv_model(sat_vals: &[bool], var_bits: &HashMap<String, Bits>, vars: &[String], width: usize) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    let hex_w = width.div_ceil(4);
    for v in vars {
        let mut acc = 0u64;
        if let Some(bits) = var_bits.get(v) {
            for (i, &lit) in bits.iter().enumerate() {
                let idx = (lit.unsigned_abs() - 1) as usize;
                let bit_val = sat_vals.get(idx).copied().unwrap_or(false);
                if bit_val {
                    acc |= 1u64 << i;
                }
            }
        }
        out.insert(v.clone(), json!({
            "unsigned": acc,
            "hex": format!("0x{acc:0hex_w$X}"),
            "binary": format!("0b{acc:0width$b}"),
        }));
    }
    out
}

/// Prove a bit-vector theorem (all-quantified over w-bit unsigned integers) or find an exact bit-level counterexample!
pub fn run_smt_bv(params: &Value) -> MathResult<Value> {
    let width = params["bit_width"].as_u64().unwrap_or(8) as usize;
    if width == 0 || width > 64 {
        return Err(MathError::Safety(
            "Pure-Rust DAG+CDCL QF_BV supports bit_width in 1..=64 (e.g. 4, 8, 16, 32, 64).".into(),
        ));
    }
    let formula_s = params["theorem"]
        .as_str()
        .or_else(|| params["formula"].as_str())
        .ok_or_else(|| MathError::Parse("Provide 'theorem' (or 'formula') e.g. '(x & y) + (x | y) == x + y'.".into()))?;
    let prove = params["prove"].as_bool().unwrap_or(true);
    let timeout_ms = params["timeout_ms"].as_u64().unwrap_or(5_000).clamp(1, 60_000);
    let max_conflicts = params["max_conflicts"].as_u64().unwrap_or(250_000).max(1);

    let call_dl = Instant::now() + Duration::from_millis(timeout_ms);
    let deadline = match crate::safety::current_deadline() {
        Some(d) if d < call_dl => d,
        _ => call_dl,
    };

    let toks = lex_bv(formula_s)?;
    let mut p = BvParser { toks, pos: 0 };
    let pred = p.parse_imp()?;
    let mut circuit = BitCircuit::new();
    let blasted = circuit.blast_pred(&pred, width);

    let query = if prove { -blasted } else { blasted };
    let outcome = if query == LIT_FALSE {
        SatOutcomeRaw::Unsat
    } else if query == LIT_TRUE {
        // Satisfied trivially by any assignment (all-false variables)
        SatOutcomeRaw::Sat(vec![true; circuit.num_vars()])
    } else {
        circuit.clauses.push(vec![query]);
        solve_cnf_cdcl(circuit.num_vars(), &circuit.clauses, Some(deadline), max_conflicts)
    };

    let cnf_vars = circuit.num_vars();
    let cnf_clauses = circuit.clauses.len();

    match outcome {
        SatOutcomeRaw::Timeout { conflicts } => Ok(json!({
            "status": "UNKNOWN",
            "valid": Value::Null,
            "satisfiable": Value::Null,
            "reason": "timeout",
            "solver": "CDCL+DAG-AIG",
            "bit_width": width,
            "timeout_ms": timeout_ms,
            "conflicts": conflicts,
            "cnf_vars": cnf_vars,
            "cnf_clauses": cnf_clauses,
        })),
        SatOutcomeRaw::Unsat if prove => Ok(json!({
            "status": "PROVED",
            "valid": true,
            "solver": "CDCL+DAG-AIG",
            "logic": format!("QF_BV (bit-width = {width}, DAG hash-consed bit-blasted CDCL)"),
            "variables": circuit.vars,
            "cnf_vars": cnf_vars,
            "cnf_clauses": cnf_clauses,
            "certificate": format!("Verified across all 2^{} bit-vector assignments (negation is UNSAT).", width * circuit.vars.len()),
        })),
        SatOutcomeRaw::Sat(vals) if prove => Ok(json!({
            "status": "REFUTED",
            "valid": false,
            "solver": "CDCL+DAG-AIG",
            "logic": format!("QF_BV (bit-width = {width})"),
            "cnf_vars": cnf_vars,
            "cnf_clauses": cnf_clauses,
            "counterexample": decode_bv_model(&vals, &circuit.var_bits, &circuit.vars, width),
        })),
        SatOutcomeRaw::Sat(vals) => Ok(json!({
            "status": "SAT",
            "satisfiable": true,
            "solver": "CDCL+DAG-AIG",
            "bit_width": width,
            "cnf_vars": cnf_vars,
            "cnf_clauses": cnf_clauses,
            "model": decode_bv_model(&vals, &circuit.var_bits, &circuit.vars, width),
        })),
        SatOutcomeRaw::Unsat => Ok(json!({
            "status": "UNSAT",
            "satisfiable": false,
            "solver": "CDCL+DAG-AIG",
            "bit_width": width,
            "cnf_vars": cnf_vars,
            "cnf_clauses": cnf_clauses,
        })),
    }
}
