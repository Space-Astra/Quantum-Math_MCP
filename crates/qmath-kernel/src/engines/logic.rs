//! Formal Logic, Boolean Algebra, DPLL SAT Solver, Truth Tables, Quine-McCluskey Minimization,
//! Entailment Prover, and Multi-Layered Mathematical Identity / Step-by-Step Verification.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use num_complex::Complex64;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{Value, json};

use crate::cas::expr::Expr;
use crate::cas::format::to_pretty;
use crate::cas::parser::parse_expr;
use crate::cas::simplify::{cancel, expand, simplify};
use crate::safety::{MathError, MathResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoolExpr {
    Const(bool),
    Var(String),
    Not(Box<BoolExpr>),
    And(Box<BoolExpr>, Box<BoolExpr>),
    Or(Box<BoolExpr>, Box<BoolExpr>),
    Xor(Box<BoolExpr>, Box<BoolExpr>),
    Implies(Box<BoolExpr>, Box<BoolExpr>),
    Iff(Box<BoolExpr>, Box<BoolExpr>),
}

impl BoolExpr {
    pub fn vars(&self) -> BTreeSet<String> {
        let mut s = BTreeSet::new();
        self.collect_vars(&mut s);
        s
    }

    fn collect_vars(&self, out: &mut BTreeSet<String>) {
        match self {
            BoolExpr::Const(_) => {}
            BoolExpr::Var(v) => { out.insert(v.clone()); }
            BoolExpr::Not(a) => a.collect_vars(out),
            BoolExpr::And(a, b)
            | BoolExpr::Or(a, b)
            | BoolExpr::Xor(a, b)
            | BoolExpr::Implies(a, b)
            | BoolExpr::Iff(a, b) => {
                a.collect_vars(out);
                b.collect_vars(out);
            }
        }
    }

    pub fn eval(&self, env: &HashMap<String, bool>) -> bool {
        match self {
            BoolExpr::Const(b) => *b,
            BoolExpr::Var(v) => *env.get(v).unwrap_or(&false),
            BoolExpr::Not(a) => !a.eval(env),
            BoolExpr::And(a, b) => a.eval(env) && b.eval(env),
            BoolExpr::Or(a, b) => a.eval(env) || b.eval(env),
            BoolExpr::Xor(a, b) => a.eval(env) ^ b.eval(env),
            BoolExpr::Implies(a, b) => !a.eval(env) || b.eval(env),
            BoolExpr::Iff(a, b) => a.eval(env) == b.eval(env),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BTok {
    Ident(String),
    True,
    False,
    Not,
    And,
    Or,
    Xor,
    Imp,
    Iff,
    LParen,
    RParen,
    Eof,
}

fn tokenize_bool(input: &str) -> MathResult<Vec<BTok>> {
    let s = input
        .replace("&&", "&")
        .replace("||", "|")
        .replace("<=>", "<->")
        .replace("=>", "->")
        .replace('¬', "~")
        .replace('∧', "&")
        .replace('∨', "|")
        .replace('⊕', "^")
        .replace('→', "->")
        .replace('↔', "<->");
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            match word.to_lowercase().as_str() {
                "true" | "t" => out.push(BTok::True),
                "false" | "f" => out.push(BTok::False),
                "not" => out.push(BTok::Not),
                "and" => out.push(BTok::And),
                "or" => out.push(BTok::Or),
                "xor" => out.push(BTok::Xor),
                "implies" => out.push(BTok::Imp),
                "iff" | "equivalent" => out.push(BTok::Iff),
                _ => out.push(BTok::Ident(word)),
            }
            continue;
        }
        match ch {
            '~' | '!' => { out.push(BTok::Not); i += 1; }
            '&' => { out.push(BTok::And); i += 1; }
            '|' => { out.push(BTok::Or); i += 1; }
            '^' => { out.push(BTok::Xor); i += 1; }
            '(' => { out.push(BTok::LParen); i += 1; }
            ')' => { out.push(BTok::RParen); i += 1; }
            '-' if i + 1 < chars.len() && chars[i + 1] == '>' => { out.push(BTok::Imp); i += 2; }
            '<' if i + 2 < chars.len() && chars[i + 1] == '-' && chars[i + 2] == '>' => { out.push(BTok::Iff); i += 3; }
            '1' => { out.push(BTok::True); i += 1; }
            '0' => { out.push(BTok::False); i += 1; }
            other => return Err(MathError::Parse(format!("Unexpected boolean token '{other}'."))),
        }
    }
    out.push(BTok::Eof);
    Ok(out)
}

struct BoolParser {
    toks: Vec<BTok>,
    pos: usize,
}

impl BoolParser {
    fn peek(&self) -> &BTok { self.toks.get(self.pos).unwrap_or(&BTok::Eof) }
    fn next(&mut self) -> BTok {
        let t = self.peek().clone();
        if self.pos < self.toks.len() { self.pos += 1; }
        t
    }
    fn parse_iff(&mut self) -> MathResult<BoolExpr> {
        let mut lhs = self.parse_imp()?;
        while matches!(self.peek(), BTok::Iff) {
            self.next();
            lhs = BoolExpr::Iff(Box::new(lhs), Box::new(self.parse_imp()?));
        }
        Ok(lhs)
    }
    fn parse_imp(&mut self) -> MathResult<BoolExpr> {
        let lhs = self.parse_or()?;
        if matches!(self.peek(), BTok::Imp) {
            self.next();
            let rhs = self.parse_imp()?;
            Ok(BoolExpr::Implies(Box::new(lhs), Box::new(rhs)))
        } else {
            Ok(lhs)
        }
    }
    fn parse_or(&mut self) -> MathResult<BoolExpr> {
        let mut lhs = self.parse_xor()?;
        while matches!(self.peek(), BTok::Or) {
            self.next();
            lhs = BoolExpr::Or(Box::new(lhs), Box::new(self.parse_xor()?));
        }
        Ok(lhs)
    }
    fn parse_xor(&mut self) -> MathResult<BoolExpr> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek(), BTok::Xor) {
            self.next();
            lhs = BoolExpr::Xor(Box::new(lhs), Box::new(self.parse_and()?));
        }
        Ok(lhs)
    }
    fn parse_and(&mut self) -> MathResult<BoolExpr> {
        let mut lhs = self.parse_not()?;
        while matches!(self.peek(), BTok::And) {
            self.next();
            lhs = BoolExpr::And(Box::new(lhs), Box::new(self.parse_not()?));
        }
        Ok(lhs)
    }
    fn parse_not(&mut self) -> MathResult<BoolExpr> {
        if matches!(self.peek(), BTok::Not) {
            self.next();
            Ok(BoolExpr::Not(Box::new(self.parse_not()?)))
        } else {
            self.parse_atom()
        }
    }
    fn parse_atom(&mut self) -> MathResult<BoolExpr> {
        match self.next() {
            BTok::True => Ok(BoolExpr::Const(true)),
            BTok::False => Ok(BoolExpr::Const(false)),
            BTok::Ident(s) => Ok(BoolExpr::Var(s)),
            BTok::LParen => {
                let inner = self.parse_iff()?;
                if !matches!(self.next(), BTok::RParen) {
                    return Err(MathError::Parse("Unclosed '(' in boolean expression.".into()));
                }
                Ok(inner)
            }
            other => Err(MathError::Parse(format!("Unexpected token {other:?} in boolean expression."))),
        }
    }
}

pub fn parse_bool(input: &str) -> MathResult<BoolExpr> {
    let toks = tokenize_bool(input)?;
    let mut p = BoolParser { toks, pos: 0 };
    let expr = p.parse_iff()?;
    if !matches!(p.peek(), BTok::Eof) {
        return Err(MathError::Parse(format!("Trailing token {:?} in boolean expression.", p.peek())));
    }
    Ok(expr)
}

// ============================================================================
// Tseitin CNF + DPLL SAT Solver (scales to hundreds of variables!)
// ============================================================================

struct TseitinBuilder {
    var_to_id: HashMap<String, i32>,
    next_id: i32,
    clauses: Vec<Vec<i32>>,
}

impl TseitinBuilder {
    fn new() -> Self {
        Self { var_to_id: HashMap::new(), next_id: 1, clauses: Vec::new() }
    }
    fn fresh(&mut self) -> i32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    fn var_id(&mut self, name: &str) -> i32 {
        if let Some(&id) = self.var_to_id.get(name) {
            id
        } else {
            let id = self.fresh();
            self.var_to_id.insert(name.to_string(), id);
            id
        }
    }
    fn encode(&mut self, e: &BoolExpr) -> i32 {
        match e {
            BoolExpr::Const(true) => {
                let v = self.fresh();
                self.clauses.push(vec![v]);
                v
            }
            BoolExpr::Const(false) => {
                let v = self.fresh();
                self.clauses.push(vec![-v]);
                v
            }
            BoolExpr::Var(s) => self.var_id(s),
            BoolExpr::Not(a) => -self.encode(a),
            BoolExpr::And(a, b) => {
                let la = self.encode(a);
                let lb = self.encode(b);
                let v = self.fresh();
                // v <-> (la & lb)
                self.clauses.push(vec![-v, la]);
                self.clauses.push(vec![-v, lb]);
                self.clauses.push(vec![v, -la, -lb]);
                v
            }
            BoolExpr::Or(a, b) => {
                let la = self.encode(a);
                let lb = self.encode(b);
                let v = self.fresh();
                self.clauses.push(vec![v, -la]);
                self.clauses.push(vec![v, -lb]);
                self.clauses.push(vec![-v, la, lb]);
                v
            }
            BoolExpr::Implies(a, b) => {
                let la = self.encode(a);
                let lb = self.encode(b);
                let v = self.fresh();
                self.clauses.push(vec![v, la]);
                self.clauses.push(vec![v, -lb]);
                self.clauses.push(vec![-v, -la, lb]);
                v
            }
            BoolExpr::Iff(a, b) => {
                let la = self.encode(a);
                let lb = self.encode(b);
                let v = self.fresh();
                self.clauses.push(vec![-v, -la, lb]);
                self.clauses.push(vec![-v, la, -lb]);
                self.clauses.push(vec![v, -la, -lb]);
                self.clauses.push(vec![v, la, lb]);
                v
            }
            BoolExpr::Xor(a, b) => {
                let la = self.encode(a);
                let lb = self.encode(b);
                let v = self.fresh();
                self.clauses.push(vec![-v, la, lb]);
                self.clauses.push(vec![-v, -la, -lb]);
                self.clauses.push(vec![v, -la, lb]);
                self.clauses.push(vec![v, la, -lb]);
                v
            }
        }
    }
}

/// Reason why the CDCL SAT solver stopped without deciding SAT/UNSAT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SatStopReason {
    Timeout,
    ConflictLimit,
}

/// Raw outcome of the Pure-Rust CDCL SAT solver.
#[derive(Debug, Clone)]
pub enum SatOutcomeRaw {
    Sat(Vec<bool>),
    Unsat,
    Unknown { reason: SatStopReason, conflicts: u64 },
}

/// Indexed binary max-heap ordered by VSIDS variable activity.
struct VarHeap {
    heap: Vec<usize>,
    pos: Vec<usize>, // usize::MAX if not in heap
}

impl VarHeap {
    fn new(n: usize) -> Self {
        let mut heap = Vec::with_capacity(n);
        let mut pos = Vec::with_capacity(n);
        for v in 0..n {
            heap.push(v);
            pos.push(v);
        }
        Self { heap, pos }
    }
    fn contains(&self, v: usize) -> bool {
        self.pos[v] != usize::MAX
    }
    fn insert(&mut self, v: usize, act: &[f64]) {
        if self.contains(v) {
            return;
        }
        let idx = self.heap.len();
        self.heap.push(v);
        self.pos[v] = idx;
        self.sift_up(idx, act);
    }
    fn update_up(&mut self, v: usize, act: &[f64]) {
        let idx = self.pos[v];
        if idx != usize::MAX {
            self.sift_up(idx, act);
        }
    }
    fn pop_max(&mut self, act: &[f64]) -> Option<usize> {
        let top = *self.heap.first()?;
        let last = self.heap.pop().unwrap();
        self.pos[top] = usize::MAX;
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.pos[last] = 0;
            self.sift_down(0, act);
        }
        Some(top)
    }
    fn sift_up(&mut self, mut i: usize, act: &[f64]) {
        let v = self.heap[i];
        let av = act[v];
        while i > 0 {
            let p = (i - 1) >> 1;
            let pv = self.heap[p];
            if act[pv] >= av {
                break;
            }
            self.heap[i] = pv;
            self.pos[pv] = i;
            i = p;
        }
        self.heap[i] = v;
        self.pos[v] = i;
    }
    fn sift_down(&mut self, mut i: usize, act: &[f64]) {
        let n = self.heap.len();
        let v = self.heap[i];
        let av = act[v];
        loop {
            let l = (i << 1) + 1;
            if l >= n {
                break;
            }
            let r = l + 1;
            let best = if r < n && act[self.heap[r]] > act[self.heap[l]] { r } else { l };
            let bv = self.heap[best];
            if act[bv] <= av {
                break;
            }
            self.heap[i] = bv;
            self.pos[bv] = i;
            i = best;
        }
        self.heap[i] = v;
        self.pos[v] = i;
    }
}

#[derive(Clone, Copy)]
struct Watch {
    cid: usize,
    blocker: u32,
}

struct CdclSolver {
    clauses: Vec<Vec<u32>>,
    watches: Vec<Vec<Watch>>,
    assign: Vec<i8>,       // 0 unassigned, 1 true, -1 false
    saved_phase: Vec<i8>,  // 1 true, -1 false
    level: Vec<u32>,
    reason: Vec<usize>,    // usize::MAX for decision / level-0 unit
    trail: Vec<u32>,
    trail_lim: Vec<usize>,
    qhead: usize,
    seen: Vec<bool>,
    activity: Vec<f64>,
    var_inc: f64,
    heap: VarHeap,
}

#[inline]
fn lit_neg(l: u32) -> u32 {
    l ^ 1
}

#[inline]
fn pack_lit(dimacs: i32) -> u32 {
    let v = (dimacs.unsigned_abs() - 1) as usize;
    ((v as u32) << 1) | ((dimacs < 0) as u32)
}

fn luby(i: u32) -> u64 {
    // 1-indexed Luby sequence: 1, 1, 2, 1, 1, 2, 4, ...
    let mut size = 1u64;
    let mut seq = 0u32;
    while size < (i as u64) + 1 {
        seq += 1;
        size = 2 * size + 1;
    }
    let mut k = i as u64;
    while size - 1 != k {
        size = (size - 1) >> 1;
        seq -= 1;
        k %= size;
    }
    1u64 << seq
}

impl CdclSolver {
    fn new(num_vars: usize) -> Self {
        let activity: Vec<f64> = (0..num_vars)
            .map(|v| ((num_vars - v) as f64) * 1e-6)
            .collect();
        Self {
            clauses: Vec::new(),
            watches: vec![Vec::new(); num_vars * 2],
            assign: vec![0; num_vars],
            saved_phase: vec![-1; num_vars],
            level: vec![0; num_vars],
            reason: vec![usize::MAX; num_vars],
            trail: Vec::with_capacity(num_vars),
            trail_lim: Vec::new(),
            qhead: 0,
            seen: vec![false; num_vars],
            activity,
            var_inc: 1.0,
            heap: VarHeap::new(num_vars),
        }
    }

    #[inline]
    fn decision_level(&self) -> u32 {
        self.trail_lim.len() as u32
    }

    #[inline]
    fn lit_val(&self, l: u32) -> i8 {
        let a = self.assign[(l >> 1) as usize];
        if (l & 1) == 0 { a } else { -a }
    }

    fn enqueue(&mut self, l: u32, reason: usize) -> bool {
        let cur = self.lit_val(l);
        if cur != 0 {
            return cur > 0;
        }
        let v = (l >> 1) as usize;
        self.assign[v] = if (l & 1) == 0 { 1 } else { -1 };
        self.level[v] = self.decision_level();
        self.reason[v] = reason;
        self.trail.push(l);
        true
    }

    fn bump_var(&mut self, v: usize) {
        self.activity[v] += self.var_inc;
        if self.activity[v] > 1e100 {
            for a in &mut self.activity {
                *a *= 1e-100;
            }
            self.var_inc *= 1e-100;
        }
        self.heap.update_up(v, &self.activity);
    }

    fn decay_vars(&mut self) {
        self.var_inc /= 0.95;
    }

    fn add_clause_raw(&mut self, mut cl: Vec<u32>) -> bool {
        // Deduplicate & eliminate tautologies
        cl.sort_unstable();
        cl.dedup();
        for w in cl.windows(2) {
            if w[0] == lit_neg(w[1]) {
                return true; // Tautology
            }
        }
        match cl.len() {
            0 => false,
            1 => self.enqueue(cl[0], usize::MAX),
            _ => {
                let cid = self.clauses.len();
                let l0 = cl[0];
                let l1 = cl[1];
                self.watches[l0 as usize].push(Watch { cid, blocker: l1 });
                self.watches[l1 as usize].push(Watch { cid, blocker: l0 });
                self.clauses.push(cl);
                true
            }
        }
    }

    fn propagate(&mut self) -> Option<usize> {
        while self.qhead < self.trail.len() {
            let p = self.trail[self.qhead];
            self.qhead += 1;
            let false_lit = lit_neg(p);
            let mut ws = std::mem::take(&mut self.watches[false_lit as usize]);
            let mut i = 0usize;
            let mut j = 0usize;
            let mut conflict = None;

            while i < ws.len() {
                let w = ws[i];
                if self.lit_val(w.blocker) == 1 {
                    ws[j] = w;
                    j += 1;
                    i += 1;
                    continue;
                }
                let cid = w.cid;
                if self.clauses[cid][0] == false_lit {
                    self.clauses[cid].swap(0, 1);
                }
                let first = self.clauses[cid][0];
                let new_w = Watch { cid, blocker: first };
                if self.lit_val(first) == 1 {
                    ws[j] = new_w;
                    j += 1;
                    i += 1;
                    continue;
                }
                let mut found = false;
                let cl_len = self.clauses[cid].len();
                for k in 2..cl_len {
                    let l = self.clauses[cid][k];
                    if self.lit_val(l) != -1 {
                        self.clauses[cid].swap(1, k);
                        self.watches[l as usize].push(Watch { cid, blocker: first });
                        found = true;
                        break;
                    }
                }
                if found {
                    i += 1;
                    continue;
                }
                ws[j] = new_w;
                j += 1;
                i += 1;
                if self.lit_val(first) == -1 {
                    conflict = Some(cid);
                    // Preserve all remaining unprocessed watches so none are ever lost!
                    while i < ws.len() {
                        ws[j] = ws[i];
                        j += 1;
                        i += 1;
                    }
                    break;
                } else {
                    self.enqueue(first, cid);
                }
            }
            ws.truncate(j);
            self.watches[false_lit as usize] = ws;
            if conflict.is_some() {
                return conflict;
            }
        }
        None
    }

    fn backtrack(&mut self, target_level: u32) {
        if self.decision_level() <= target_level {
            return;
        }
        let lim = self.trail_lim[target_level as usize];
        for i in (lim..self.trail.len()).rev() {
            let l = self.trail[i];
            let v = (l >> 1) as usize;
            self.saved_phase[v] = self.assign[v];
            self.assign[v] = 0;
            self.reason[v] = usize::MAX;
            self.heap.insert(v, &self.activity);
        }
        self.trail.truncate(lim);
        self.trail_lim.truncate(target_level as usize);
        self.qhead = self.qhead.min(self.trail.len());
    }

    fn analyze(&mut self, mut cid: usize) -> (Vec<u32>, u32) {
        let cur_level = self.decision_level();
        let mut learnt = vec![0u32]; // slot 0 reserved for 1-UIP asserting literal
        let mut path_c = 0usize;
        let mut p = u32::MAX;
        let mut index = self.trail.len();
        let mut touched = Vec::new();

        loop {
            let start = usize::from(p != u32::MAX);
            let cl_len = self.clauses[cid].len();
            for k in start..cl_len {
                let q = self.clauses[cid][k];
                let v = (q >> 1) as usize;
                if !self.seen[v] && self.level[v] > 0 {
                    self.seen[v] = true;
                    touched.push(v);
                    self.bump_var(v);
                    if self.level[v] >= cur_level {
                        path_c += 1;
                    } else {
                        learnt.push(q);
                    }
                }
            }
            loop {
                index -= 1;
                p = self.trail[index];
                if self.seen[(p >> 1) as usize] {
                    break;
                }
            }
            let pv = (p >> 1) as usize;
            cid = self.reason[pv];
            self.seen[pv] = false;
            path_c -= 1;
            if path_c == 0 {
                break;
            }
        }
        learnt[0] = lit_neg(p);

        // Local 1-UIP clause minimization: drop any literal whose reason is subsumed by `learnt` or level 0
        if learnt.len() > 2 {
            let mut write = 1usize;
            for read in 1..learnt.len() {
                let q = learnt[read];
                let r_cid = self.reason[(q >> 1) as usize];
                let redundant = if r_cid == usize::MAX {
                    false
                } else {
                    self.clauses[r_cid][1..].iter().all(|&r| {
                        let rv = (r >> 1) as usize;
                        self.level[rv] == 0 || self.seen[rv]
                    })
                };
                if !redundant {
                    learnt[write] = q;
                    write += 1;
                }
            }
            learnt.truncate(write);
        }

        for v in touched {
            self.seen[v] = false;
        }

        let bt_level = if learnt.len() == 1 {
            0
        } else {
            let mut max_i = 1;
            let mut max_lvl = self.level[(learnt[1] >> 1) as usize];
            for (k, &lk) in learnt.iter().enumerate().skip(2) {
                let lv = self.level[(lk >> 1) as usize];
                if lv > max_lvl {
                    max_lvl = lv;
                    max_i = k;
                }
            }
            learnt.swap(1, max_i);
            max_lvl
        };
        (learnt, bt_level)
    }

    fn pick_branch_lit(&mut self) -> Option<u32> {
        while let Some(v) = self.heap.pop_max(&self.activity) {
            if self.assign[v] == 0 {
                let neg = u32::from(self.saved_phase[v] < 0);
                return Some(((v as u32) << 1) | neg);
            }
        }
        None
    }

    fn solve(
        &mut self,
        orig_clauses: &[Vec<i32>],
        deadline: Option<std::time::Instant>,
        max_conflicts: u64,
    ) -> SatOutcomeRaw {
        // Initial BCP at level 0
        if self.propagate().is_some() {
            return SatOutcomeRaw::Unsat;
        }

        let mut conflicts: u64 = 0;
        let mut conflicts_since_restart: u64 = 0;
        let mut restart_idx: u32 = 1;
        let mut restart_limit: u64 = 100 * luby(restart_idx);

        loop {
            if let Some(cid) = self.propagate() {
                conflicts += 1;
                conflicts_since_restart += 1;
                if self.decision_level() == 0 {
                    return SatOutcomeRaw::Unsat;
                }
                if conflicts >= max_conflicts {
                    return SatOutcomeRaw::Unknown {
                        reason: SatStopReason::ConflictLimit,
                        conflicts,
                    };
                }
                if conflicts & 15 == 0 && deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                    return SatOutcomeRaw::Unknown {
                        reason: SatStopReason::Timeout,
                        conflicts,
                    };
                }
                let (learnt, bt_level) = self.analyze(cid);
                self.backtrack(bt_level);
                if learnt.len() == 1 {
                    let ok = self.enqueue(learnt[0], usize::MAX);
                    debug_assert!(ok);
                } else {
                    let new_cid = self.clauses.len();
                    let l0 = learnt[0];
                    let l1 = learnt[1];
                    self.watches[l0 as usize].push(Watch { cid: new_cid, blocker: l1 });
                    self.watches[l1 as usize].push(Watch { cid: new_cid, blocker: l0 });
                    self.clauses.push(learnt);
                    let ok = self.enqueue(l0, new_cid);
                    debug_assert!(ok);
                }
                self.decay_vars();
            } else {
                if conflicts_since_restart >= restart_limit {
                    self.backtrack(0);
                    conflicts_since_restart = 0;
                    restart_idx = restart_idx.saturating_add(1);
                    restart_limit = 100 * luby(restart_idx);
                    continue;
                }
                let Some(branch) = self.pick_branch_lit() else {
                    // Verify every original clause for soundness before reporting SAT
                    let model: Vec<bool> = self.assign.iter().map(|&a| a >= 0).collect();
                    let verified = orig_clauses.iter().all(|cl| {
                        cl.iter().any(|&lit| {
                            let v = (lit.unsigned_abs() - 1) as usize;
                            let val = model[v];
                            if lit > 0 { val } else { !val }
                        })
                    });
                    debug_assert!(verified, "CDCL returned invalid model!");
                    return SatOutcomeRaw::Sat(model);
                };
                self.trail_lim.push(self.trail.len());
                self.enqueue(branch, usize::MAX);
            }
        }
    }
}

/// Solve a raw DIMACS-style CNF instance (1-indexed signed literals) with Pure-Rust CDCL.
pub fn solve_cnf_cdcl(
    num_vars: usize,
    clauses: &[Vec<i32>],
    deadline: Option<std::time::Instant>,
    max_conflicts: u64,
) -> SatOutcomeRaw {
    if num_vars == 0 {
        return if clauses.iter().any(Vec::is_empty) {
            SatOutcomeRaw::Unsat
        } else {
            SatOutcomeRaw::Sat(Vec::new())
        };
    }
    let mut solver = CdclSolver::new(num_vars);
    for cl in clauses {
        let packed: Vec<u32> = cl.iter().map(|&l| pack_lit(l)).collect();
        if !solver.add_clause_raw(packed) {
            return SatOutcomeRaw::Unsat;
        }
    }
    solver.solve(clauses, deadline, max_conflicts)
}

/// Fast CDCL SAT solver respecting the active cooperative deadline and conflict cap.
pub fn sat_solve_checked(expr: &BoolExpr) -> MathResult<Option<BTreeMap<String, bool>>> {
    let mut tb = TseitinBuilder::new();
    let root = tb.encode(expr);
    tb.clauses.push(vec![root]);
    let num_vars = (tb.next_id - 1) as usize;
    match solve_cnf_cdcl(num_vars, &tb.clauses, crate::safety::current_deadline(), 250_000) {
        SatOutcomeRaw::Sat(vals) => {
            let mut model = BTreeMap::new();
            for (name, id) in tb.var_to_id {
                model.insert(name, vals[(id - 1) as usize]);
            }
            Ok(Some(model))
        }
        SatOutcomeRaw::Unsat => Ok(None),
        SatOutcomeRaw::Unknown { reason, conflicts } => {
            let msg = match reason {
                SatStopReason::Timeout => format!("SAT solver timed out after {conflicts} conflicts."),
                SatStopReason::ConflictLimit => format!("SAT solver hit conflict limit ({conflicts} conflicts)."),
            };
            Err(MathError::Safety(msg))
        }
    }
}

/// Fast CDCL SAT solver backed by 2-Watched Literals, 1-UIP learning, VSIDS, and Luby restarts.
pub fn sat_solve(expr: &BoolExpr) -> Option<BTreeMap<String, bool>> {
    let mut tb = TseitinBuilder::new();
    let root = tb.encode(expr);
    tb.clauses.push(vec![root]);
    let num_vars = (tb.next_id - 1) as usize;
    match solve_cnf_cdcl(num_vars, &tb.clauses, None, u64::MAX) {
        SatOutcomeRaw::Sat(vals) => {
            let mut model = BTreeMap::new();
            for (name, id) in tb.var_to_id {
                model.insert(name, vals[(id - 1) as usize]);
            }
            Some(model)
        }
        SatOutcomeRaw::Unsat | SatOutcomeRaw::Unknown { .. } => None,
    }
}

/// Quine-McCluskey minimization for <= 8 variables, returning minimal SOP string + CNF string.
fn minimize_sop_and_cnf(expr: &BoolExpr, vars: &[String]) -> (String, String) {
    let n = vars.len();
    let total = 1usize << n;
    let mut minterms: Vec<usize> = Vec::new();
    let mut maxterms: Vec<usize> = Vec::new();
    for mask in 0..total {
        let mut env = HashMap::with_capacity(n);
        for (i, v) in vars.iter().enumerate() {
            env.insert(v.clone(), ((mask >> (n - 1 - i)) & 1) == 1);
        }
        if expr.eval(&env) {
            minterms.push(mask);
        } else {
            maxterms.push(mask);
        }
    }

    let cnf = if maxterms.is_empty() {
        "True".to_string()
    } else if minterms.is_empty() {
        "False".to_string()
    } else {
        maxterms
            .iter()
            .take(32)
            .map(|&mask| {
                let lits: Vec<String> = vars
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        if ((mask >> (n - 1 - i)) & 1) == 1 {
                            format!("~{v}")
                        } else {
                            v.clone()
                        }
                    })
                    .collect();
                format!("({})", lits.join(" | "))
            })
            .collect::<Vec<_>>()
            .join(" & ")
    };

    if minterms.is_empty() {
        return ("False".to_string(), cnf);
    }
    if minterms.len() == total {
        return ("True".to_string(), cnf);
    }

    // Quine-McCluskey prime implicants: (value_bits, dash_mask)
    let mut current: BTreeSet<(usize, usize)> = minterms.iter().map(|&m| (m, 0usize)).collect();
    let mut primes: BTreeSet<(usize, usize)> = BTreeSet::new();

    while !current.is_empty() {
        let mut next: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut combined: BTreeSet<(usize, usize)> = BTreeSet::new();
        let items: Vec<(usize, usize)> = current.iter().copied().collect();
        for i in 0..items.len() {
            for j in (i + 1)..items.len() {
                let (v1, d1) = items[i];
                let (v2, d2) = items[j];
                if d1 == d2 {
                    let diff = v1 ^ v2;
                    if diff.count_ones() == 1 {
                        next.insert((v1 & !diff, d1 | diff));
                        combined.insert(items[i]);
                        combined.insert(items[j]);
                    }
                }
            }
        }
        for item in current {
            if !combined.contains(&item) {
                primes.insert(item);
            }
        }
        current = next;
    }

    // Greedy cover of minterms by prime implicants
    let mut uncovered: BTreeSet<usize> = minterms.into_iter().collect();
    let mut chosen: Vec<(usize, usize)> = Vec::new();
    let prime_vec: Vec<(usize, usize)> = primes.into_iter().collect();
    while !uncovered.is_empty() {
        let best = prime_vec
            .iter()
            .copied()
            .max_by_key(|&(v, d)| {
                let cov = uncovered.iter().filter(|&&m| (m & !d) == (v & !d)).count();
                (cov, d.count_ones())
            });
        let Some(p) = best else { break };
        chosen.push(p);
        uncovered.retain(|&m| (m & !p.1) != (p.0 & !p.1));
    }

    let sop = chosen
        .into_iter()
        .map(|(v, d)| {
            let mut lits = Vec::new();
            for (i, name) in vars.iter().enumerate() {
                let bit = 1usize << (n - 1 - i);
                if d & bit == 0 {
                    if v & bit != 0 {
                        lits.push(name.clone());
                    } else {
                        lits.push(format!("~{name}"));
                    }
                }
            }
            if lits.is_empty() {
                "True".to_string()
            } else if lits.len() == 1 {
                lits[0].clone()
            } else {
                format!("({})", lits.join(" & "))
            }
        })
        .collect::<Vec<_>>()
        .join(" | ");

    (sop, cnf)
}

/// Multi-layered Mathematical Identity Verifier (Symbolic CAS + Randomized Complex Numerical Probing).
pub fn verify_math_identity(lhs: &Expr, rhs: &Expr) -> MathResult<Value> {
    let diff = simplify(&Expr::sub(lhs.clone(), rhs.clone()));
    if diff.is_zero() {
        return Ok(json!({
            "equivalent": true,
            "method": "exact_symbolic_simplification",
            "difference": "0",
        }));
    }
    let exp_diff = cancel(&expand(&diff), None);
    if exp_diff.is_zero() {
        return Ok(json!({
            "equivalent": true,
            "method": "exact_symbolic_expansion_cancellation",
            "difference": "0",
        }));
    }

    // Randomized numerical verification across 24 test points (positive reals & complex probes)
    let vars: Vec<String> = diff.free_symbols().into_iter().collect();
    let mut rng = StdRng::seed_from_u64(0x2026_CAFE_BEEF);
    let mut tested = 0usize;
    let mut max_err = 0.0_f64;
    let mut counterexample: Option<Value> = None;

    for trial in 0..24 {
        let mut env = HashMap::new();
        for v in &vars {
            let val = if trial < 16 {
                Complex64::new(rng.gen_range(0.3..4.7), 0.0)
            } else {
                Complex64::new(rng.gen_range(-3.0..3.0), rng.gen_range(0.2..2.5))
            };
            env.insert(v.clone(), val);
        }
        if let (Ok(lv), Ok(rv)) = (lhs.eval_complex(&env), rhs.eval_complex(&env))
            && lv.re.is_finite()
            && lv.im.is_finite()
            && rv.re.is_finite()
            && rv.im.is_finite()
        {
            tested += 1;
            let err = (lv - rv).norm() / (1.0 + lv.norm().max(rv.norm()));
            max_err = max_err.max(err);
            if err > 1e-7 && counterexample.is_none() {
                let pt: BTreeMap<String, String> = env
                    .iter()
                    .map(|(k, c)| {
                        if c.im == 0.0 {
                            (k.clone(), format!("{:.6}", c.re))
                        } else {
                            (k.clone(), format!("{:.4}+{:.4}i", c.re, c.im))
                        }
                    })
                    .collect();
                counterexample = Some(json!({
                    "point": pt,
                    "lhs_val": format!("{:.8}+{:.8}i", lv.re, lv.im),
                    "rhs_val": format!("{:.8}+{:.8}i", rv.re, rv.im),
                    "relative_error": err,
                }));
                break;
            }
        }
    }

    if let Some(cex) = counterexample {
        return Ok(json!({
            "equivalent": false,
            "method": "counterexample_found",
            "difference": to_pretty(&exp_diff),
            "counterexample": cex,
        }));
    }

    if tested >= 8 && max_err < 1e-9 {
        return Ok(json!({
            "equivalent": true,
            "method": "numerical_multi_point_verification",
            "probes_passed": tested,
            "max_relative_error": max_err,
            "symbolic_difference": to_pretty(&exp_diff),
        }));
    }

    Ok(json!({
        "equivalent": false,
        "method": "inconclusive",
        "probes_tested": tested,
        "max_relative_error": max_err,
        "symbolic_difference": to_pretty(&exp_diff),
    }))
}

/// Verify a multi-step sequence of algebraic expressions `[step_0, step_1, ..., step_k]`.
pub fn verify_algebra_steps(step_strs: &[String]) -> MathResult<Value> {
    if step_strs.len() < 2 {
        return Err(MathError::Parse("Provide at least 2 steps to verify transitions.".into()));
    }
    let exprs: Vec<Expr> = step_strs.iter().map(|s| parse_expr(s)).collect::<MathResult<_>>()?;
    let mut checks = Vec::new();
    let mut all_valid = true;
    let mut first_error_step: Option<usize> = None;

    for i in 0..(exprs.len() - 1) {
        let res = verify_math_identity(&exprs[i], &exprs[i + 1])?;
        let ok = res["equivalent"].as_bool().unwrap_or(false);
        if !ok {
            all_valid = false;
            if first_error_step.is_none() {
                first_error_step = Some(i + 1);
            }
        }
        checks.push(json!({
            "transition": format!("Step {} -> Step {}", i, i + 1),
            "from": step_strs[i],
            "to": step_strs[i + 1],
            "valid": ok,
            "detail": res,
        }));
    }

    Ok(json!({
        "all_steps_valid": all_valid,
        "first_invalid_step": first_error_step,
        "transitions": checks,
    }))
}

/// Master dispatcher for `logic_theorem_prover` tool.
pub fn dispatch_logic(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "sat" | "satisfiable" | "boolean_analyze" => {
            let s = params["expression"]
                .as_str()
                .ok_or_else(|| MathError::Parse("Provide boolean 'expression'.".into()))?;
            let expr = parse_bool(s)?;
            let vars: Vec<String> = expr.vars().into_iter().collect();
            let model = sat_solve_checked(&expr)?;
            let neg_model = sat_solve_checked(&BoolExpr::Not(Box::new(expr.clone())))?;
            let is_sat = model.is_some();
            let is_tautology = neg_model.is_none();
            let is_contradiction = !is_sat;

            let (min_sop, cnf) = if vars.len() <= 7 {
                let (sop, c) = minimize_sop_and_cnf(&expr, &vars);
                (Some(sop), Some(c))
            } else {
                (None, None)
            };

            Ok(json!({
                "variables": vars,
                "satisfiable": is_sat,
                "tautology": is_tautology,
                "contradiction": is_contradiction,
                "satisfying_model": model,
                "counterexample_to_tautology": neg_model,
                "minimized_sop": min_sop,
                "canonical_cnf": cnf,
            }))
        }
        "truth_table" => {
            let s = params["expression"]
                .as_str()
                .ok_or_else(|| MathError::Parse("Provide boolean 'expression'.".into()))?;
            let expr = parse_bool(s)?;
            let vars: Vec<String> = expr.vars().into_iter().collect();
            if vars.len() > 10 {
                return Err(MathError::Safety("Truth table capped at 10 variables (1024 rows). Use 'sat' for larger formulas.".into()));
            }
            let n = vars.len();
            let mut rows = Vec::with_capacity(1 << n);
            let mut true_count = 0usize;
            for mask in 0..(1usize << n) {
                let mut env = HashMap::with_capacity(n);
                let mut row_vals = Vec::with_capacity(n + 1);
                for (i, v) in vars.iter().enumerate() {
                    let b = ((mask >> (n - 1 - i)) & 1) == 1;
                    env.insert(v.clone(), b);
                    row_vals.push(b);
                }
                let res = expr.eval(&env);
                if res { true_count += 1; }
                row_vals.push(res);
                rows.push(row_vals);
            }
            let mut headers = vars;
            headers.push("Result".to_string());
            Ok(json!({
                "headers": headers,
                "row_count": rows.len(),
                "true_count": true_count,
                "tautology": true_count == rows.len(),
                "contradiction": true_count == 0,
                "rows": rows,
            }))
        }
        "prove_entailment" | "entails" => {
            let premises: Vec<BoolExpr> = params["premises"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'premises' array of boolean formulas.".into()))?
                .iter()
                .map(|v| parse_bool(v.as_str().unwrap_or("")))
                .collect::<MathResult<_>>()?;
            let concl_s = params["conclusion"]
                .as_str()
                .ok_or_else(|| MathError::Parse("Provide 'conclusion' boolean formula.".into()))?;
            let concl = parse_bool(concl_s)?;
            // Entailment holds iff (P1 & P2 & ... & ~Conclusion) is UNSAT!
            let mut combined = BoolExpr::Not(Box::new(concl));
            for p in premises.into_iter().rev() {
                combined = BoolExpr::And(Box::new(p), Box::new(combined));
            }
            let cex = sat_solve_checked(&combined)?;
            Ok(json!({
                "valid_entailment": cex.is_none(),
                "counterexample": cex,
            }))
        }
        "boolean_equivalent" => {
            let a = parse_bool(params["lhs"].as_str().ok_or_else(|| MathError::Parse("Provide 'lhs'.".into()))?)?;
            let b = parse_bool(params["rhs"].as_str().ok_or_else(|| MathError::Parse("Provide 'rhs'.".into()))?)?;
            let cex = sat_solve_checked(&BoolExpr::Xor(Box::new(a), Box::new(b)))?;
            Ok(json!({
                "equivalent": cex.is_none(),
                "counterexample": cex,
            }))
        }
        "verify_identity" => {
            let lhs = parse_expr(params["lhs"].as_str().ok_or_else(|| MathError::Parse("Provide 'lhs'.".into()))?)?;
            let rhs = parse_expr(params["rhs"].as_str().ok_or_else(|| MathError::Parse("Provide 'rhs'.".into()))?)?;
            verify_math_identity(&lhs, &rhs)
        }
        "verify_steps" => {
            let steps: Vec<String> = params["steps"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'steps' string array.".into()))?
                .iter()
                .map(|v| v.as_str().map(String::from).ok_or_else(|| MathError::Parse("Step must be string.".into())))
                .collect::<MathResult<_>>()?;
            verify_algebra_steps(&steps)
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown logic_theorem_prover operation '{op}'. Supported: sat, boolean_analyze, truth_table, prove_entailment, boolean_equivalent, verify_identity, verify_steps."
        ))),
    }
}
