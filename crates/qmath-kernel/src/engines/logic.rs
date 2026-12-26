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

/// Fast DPLL SAT solver with Vec-indexed trail, unit propagation, and shortest-clause branching heuristic.
pub fn sat_solve(expr: &BoolExpr) -> Option<BTreeMap<String, bool>> {
    let mut tb = TseitinBuilder::new();
    let root = tb.encode(expr);
    tb.clauses.push(vec![root]);
    let num_vars = (tb.next_id - 1) as usize;
    let mut assign = vec![0i8; num_vars + 1]; // 0 = unassigned, 1 = true, -1 = false
    if dpll_vec(&tb.clauses, &mut assign) {
        let mut model = BTreeMap::new();
        for (name, id) in tb.var_to_id {
            model.insert(name, assign[id as usize] > 0);
        }
        Some(model)
    } else {
        None
    }
}

fn dpll_vec(clauses: &[Vec<i32>], assign: &mut [i8]) -> bool {
    let mut trail: Vec<usize> = Vec::new();
    // Unit propagation loop
    loop {
        let mut propagated = false;
        for cl in clauses {
            let mut sat = false;
            let mut unassigned_lit = 0i32;
            let mut unassigned_cnt = 0usize;
            for &lit in cl {
                let v = lit.unsigned_abs() as usize;
                let val = assign[v];
                if val != 0 {
                    if (lit > 0 && val > 0) || (lit < 0 && val < 0) {
                        sat = true;
                        break;
                    }
                } else {
                    unassigned_lit = lit;
                    unassigned_cnt += 1;
                    if unassigned_cnt > 1 {
                        break;
                    }
                }
            }
            if sat {
                continue;
            }
            if unassigned_cnt == 0 {
                for v in trail { assign[v] = 0; }
                return false;
            }
            if unassigned_cnt == 1 {
                let v = unassigned_lit.unsigned_abs() as usize;
                assign[v] = if unassigned_lit > 0 { 1 } else { -1 };
                trail.push(v);
                propagated = true;
            }
        }
        if !propagated {
            break;
        }
    }

    // Pick variable from the shortest unsatisfied clause (MOM heuristic -> huge speedup on bit-blasted circuits!)
    let mut best_len = usize::MAX;
    let mut branch_lit = 0i32;
    for cl in clauses {
        let mut sat = false;
        let mut un_cnt = 0usize;
        let mut first_un = 0i32;
        for &lit in cl {
            let v = lit.unsigned_abs() as usize;
            let val = assign[v];
            if val != 0 {
                if (lit > 0 && val > 0) || (lit < 0 && val < 0) {
                    sat = true;
                    break;
                }
            } else {
                if un_cnt == 0 { first_un = lit; }
                un_cnt += 1;
            }
        }
        if !sat && un_cnt > 0 && un_cnt < best_len {
            best_len = un_cnt;
            branch_lit = first_un;
            if best_len == 2 {
                break;
            }
        }
    }

    if branch_lit == 0 {
        return true; // All clauses satisfied!
    }

    let bvar = branch_lit.unsigned_abs() as usize;
    let first_pol = if branch_lit > 0 { 1i8 } else { -1i8 };
    for pol in [first_pol, -first_pol] {
        assign[bvar] = pol;
        if dpll_vec(clauses, assign) {
            return true;
        }
        assign[bvar] = 0;
    }

    for v in trail { assign[v] = 0; }
    false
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
            let model = sat_solve(&expr);
            let neg_model = sat_solve(&BoolExpr::Not(Box::new(expr.clone())));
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
            let cex = sat_solve(&combined);
            Ok(json!({
                "valid_entailment": cex.is_none(),
                "counterexample": cex,
            }))
        }
        "boolean_equivalent" => {
            let a = parse_bool(params["lhs"].as_str().ok_or_else(|| MathError::Parse("Provide 'lhs'.".into()))?)?;
            let b = parse_bool(params["rhs"].as_str().ok_or_else(|| MathError::Parse("Provide 'rhs'.".into()))?)?;
            let cex = sat_solve(&BoolExpr::Xor(Box::new(a), Box::new(b)));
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
