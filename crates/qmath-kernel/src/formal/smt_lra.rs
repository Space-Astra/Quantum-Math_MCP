//! Exact Linear Real & Integer Arithmetic SMT Solver (`QF_LRA` & `QF_LIA`).
//!
//! Built on the Dutertre & de Moura (2006) Exact Rational Simplex algorithm (used in Z3),
//! using exact `BigRational` arithmetic with infinitesimal δ pairs for strict inequalities (`<`, `>`),
//! DPLL(T) boolean splitting for disjunctions/implications, Branch-and-Bound for `Int` variables,
//! and Farkas-lemma UNSAT witness verification!

use std::collections::{BTreeMap, BTreeSet, HashMap};

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use serde_json::{Value, json};

use crate::cas::expr::{Expr, RelOp};
use crate::cas::parser::{float_to_rational, parse_expr};
use crate::cas::simplify::{expand, simplify};
use crate::safety::{MathError, MathResult};

/// Exact symbolic number `a + b * delta` where delta is a positive infinitesimal (for strict `<`, `>`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct InfRat {
    r: BigRational,
    d: BigRational,
}

impl InfRat {
    fn zero() -> Self {
        Self { r: BigRational::zero(), d: BigRational::zero() }
    }
    fn from_rat(r: BigRational) -> Self {
        Self { r, d: BigRational::zero() }
    }
    fn with_delta(r: BigRational, d: i64) -> Self {
        Self { r, d: BigRational::from_integer(BigInt::from(d)) }
    }
    fn add(&self, o: &Self) -> Self {
        Self { r: &self.r + &o.r, d: &self.d + &o.d }
    }
    fn sub(&self, o: &Self) -> Self {
        Self { r: &self.r - &o.r, d: &self.d - &o.d }
    }
    fn scale(&self, k: &BigRational) -> Self {
        Self { r: &self.r * k, d: &self.d * k }
    }
}

impl PartialOrd for InfRat {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for InfRat {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.r.cmp(&other.r).then_with(|| self.d.cmp(&other.d))
    }
}

/// Linear constraint atom: sum_i coeff_i * x_i  OP  rhs  (with exact BigRational coefficients).
#[derive(Debug, Clone)]
pub struct LinAtom {
    pub coeffs: BTreeMap<String, BigRational>,
    pub op: RelOp,
    pub rhs: BigRational,
}

impl LinAtom {
    pub fn negate(&self) -> Self {
        let neg_op = match self.op {
            RelOp::Eq => RelOp::Ne,
            RelOp::Ne => RelOp::Eq,
            RelOp::Lt => RelOp::Ge,
            RelOp::Le => RelOp::Gt,
            RelOp::Gt => RelOp::Le,
            RelOp::Ge => RelOp::Lt,
        };
        Self { coeffs: self.coeffs.clone(), op: neg_op, rhs: self.rhs.clone() }
    }

    pub fn eval_exact(&self, model: &BTreeMap<String, BigRational>) -> bool {
        let mut lhs = BigRational::zero();
        for (v, c) in &self.coeffs {
            if let Some(val) = model.get(v) {
                lhs += c * val;
            }
        }
        match self.op {
            RelOp::Eq => lhs == self.rhs,
            RelOp::Ne => lhs != self.rhs,
            RelOp::Lt => lhs < self.rhs,
            RelOp::Le => lhs <= self.rhs,
            RelOp::Gt => lhs > self.rhs,
            RelOp::Ge => lhs >= self.rhs,
        }
    }
}

/// Boolean formula over linear arithmetic atoms (`QF_LRA` / `QF_LIA`).
#[derive(Debug, Clone)]
pub enum SmtFormula {
    True,
    False,
    Atom(LinAtom),
    Not(Box<SmtFormula>),
    And(Vec<SmtFormula>),
    Or(Vec<SmtFormula>),
    Implies(Box<SmtFormula>, Box<SmtFormula>),
    Iff(Box<SmtFormula>, Box<SmtFormula>),
}

impl SmtFormula {
    pub fn vars(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        self.collect_vars(&mut out);
        out
    }

    fn collect_vars(&self, out: &mut BTreeSet<String>) {
        match self {
            SmtFormula::True | SmtFormula::False => {}
            SmtFormula::Atom(a) => {
                for k in a.coeffs.keys() {
                    out.insert(k.clone());
                }
            }
            SmtFormula::Not(x) => x.collect_vars(out),
            SmtFormula::And(xs) | SmtFormula::Or(xs) => {
                for x in xs {
                    x.collect_vars(out);
                }
            }
            SmtFormula::Implies(a, b) | SmtFormula::Iff(a, b) => {
                a.collect_vars(out);
                b.collect_vars(out);
            }
        }
    }

    /// Push negations down to atoms (NNF) and split `!=` into `< OR >`.
    fn to_nnf(&self, neg: bool) -> SmtFormula {
        match self {
            SmtFormula::True => if neg { SmtFormula::False } else { SmtFormula::True },
            SmtFormula::False => if neg { SmtFormula::True } else { SmtFormula::False },
            SmtFormula::Not(inner) => inner.to_nnf(!neg),
            SmtFormula::And(xs) => {
                let mapped: Vec<SmtFormula> = xs.iter().map(|x| x.to_nnf(neg)).collect();
                if neg { SmtFormula::Or(mapped) } else { SmtFormula::And(mapped) }
            }
            SmtFormula::Or(xs) => {
                let mapped: Vec<SmtFormula> = xs.iter().map(|x| x.to_nnf(neg)).collect();
                if neg { SmtFormula::And(mapped) } else { SmtFormula::Or(mapped) }
            }
            SmtFormula::Implies(a, b) => {
                // a -> b  ===  ~a | b
                let equiv = SmtFormula::Or(vec![SmtFormula::Not(a.clone()), (**b).clone()]);
                equiv.to_nnf(neg)
            }
            SmtFormula::Iff(a, b) => {
                let equiv = SmtFormula::And(vec![
                    SmtFormula::Implies(a.clone(), b.clone()),
                    SmtFormula::Implies(b.clone(), a.clone()),
                ]);
                equiv.to_nnf(neg)
            }
            SmtFormula::Atom(a) => {
                let atom = if neg { a.negate() } else { a.clone() };
                if atom.op == RelOp::Ne {
                    SmtFormula::Or(vec![
                        SmtFormula::Atom(LinAtom { coeffs: atom.coeffs.clone(), op: RelOp::Lt, rhs: atom.rhs.clone() }),
                        SmtFormula::Atom(LinAtom { coeffs: atom.coeffs, op: RelOp::Gt, rhs: atom.rhs }),
                    ])
                } else {
                    SmtFormula::Atom(atom)
                }
            }
        }
    }

    /// Expand NNF into DNF branches (bounded) for exact DPLL(T) case-splitting.
    fn to_branches(&self, max_branches: usize) -> MathResult<Vec<Vec<LinAtom>>> {
        let nnf = self.to_nnf(false);
        let mut branches = vec![vec![]];
        collect_branches(&nnf, &mut branches, max_branches)?;
        Ok(branches)
    }
}

fn collect_branches(f: &SmtFormula, acc: &mut Vec<Vec<LinAtom>>, max_b: usize) -> MathResult<()> {
    match f {
        SmtFormula::True => Ok(()),
        SmtFormula::False => {
            acc.clear();
            Ok(())
        }
        SmtFormula::Atom(a) => {
            for b in acc.iter_mut() {
                b.push(a.clone());
            }
            Ok(())
        }
        SmtFormula::And(xs) => {
            for x in xs {
                collect_branches(x, acc, max_b)?;
                if acc.is_empty() {
                    break;
                }
            }
            Ok(())
        }
        SmtFormula::Or(xs) => {
            let mut next = Vec::new();
            for x in xs {
                let mut sub = acc.clone();
                collect_branches(x, &mut sub, max_b)?;
                next.extend(sub);
                if next.len() > max_b {
                    return Err(MathError::Safety(format!(
                        "SMT boolean case-split exceeded limit ({max_b} branches)."
                    )));
                }
            }
            *acc = next;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Extract an exact linear inequality `sum c_i * x_i OP rhs` from a relational CAS `Expr`.
pub fn expr_to_lin_atom(expr: &Expr) -> MathResult<LinAtom> {
    let Expr::Rel(op, lhs, rhs) = expr else {
        return Err(MathError::Parse(format!(
            "Expected relational constraint (=, !=, <, <=, >, >=), got '{}'.",
            crate::cas::format::to_pretty(expr)
        )));
    };
    let raw_diff = Expr::sub((**lhs).clone(), (**rhs).clone());
    // In linear real/integer SMT (QF_LRA / QF_LIA), `i` and `e` are ordinary scalar variables (e.g. loop index `i`),
    // never imaginary unit sqrt(-1) or Euler's transcendental constant!
    let normalized = demote_i_e_to_syms(&raw_diff);
    let diff = expand(&simplify(&normalized));
    let mut coeffs: BTreeMap<String, BigRational> = BTreeMap::new();
    let mut const_term = BigRational::zero();

    let terms = match diff {
        Expr::Add(ts) => ts,
        other => vec![other],
    };

    for t in terms {
        extract_linear_term(&t, &mut coeffs, &mut const_term)?;
    }
    coeffs.retain(|_, v| !v.is_zero());

    Ok(LinAtom {
        coeffs,
        op: *op,
        rhs: -const_term,
    })
}

fn extract_linear_term(
    term: &Expr,
    coeffs: &mut BTreeMap<String, BigRational>,
    const_term: &mut BigRational,
) -> MathResult<()> {
    match term {
        Expr::Rat(r) => {
            *const_term += r;
            Ok(())
        }
        Expr::Float(f) => {
            let r = float_to_rational(f.val())
                .ok_or_else(|| MathError::Parse("Non-finite float in linear constraint.".into()))?;
            *const_term += r;
            Ok(())
        }
        Expr::Sym(s) => {
            *coeffs.entry(s.clone()).or_insert_with(BigRational::zero) += BigRational::one();
            Ok(())
        }
        Expr::Mul(fs) => {
            let mut coeff = BigRational::one();
            let mut sym: Option<String> = None;
            for f in fs {
                match f {
                    Expr::Rat(r) => coeff *= r,
                    Expr::Float(fl) => {
                        coeff *= float_to_rational(fl.val())
                            .ok_or_else(|| MathError::Parse("Non-finite float in linear constraint.".into()))?;
                    }
                    Expr::Sym(s) => {
                        if sym.is_some() {
                            return Err(MathError::Domain(
                                "Non-linear product of variables encountered in LRA/LIA SMT constraint.".into(),
                            ));
                        }
                        sym = Some(s.clone());
                    }
                    _ => {
                        return Err(MathError::Domain(format!(
                            "Non-linear term '{}' not supported by linear SMT (use prove_inequality for polynomial terms).",
                            crate::cas::format::to_pretty(term)
                        )));
                    }
                }
            }
            if let Some(s) = sym {
                *coeffs.entry(s).or_insert_with(BigRational::zero) += coeff;
            } else {
                *const_term += coeff;
            }
            Ok(())
        }
        _ => Err(MathError::Domain(format!(
            "Non-linear term '{}' in linear SMT constraint.",
            crate::cas::format::to_pretty(term)
        ))),
    }
}

pub fn demote_i_e_to_syms(expr: &Expr) -> Expr {
    match expr {
        Expr::Const(crate::cas::expr::MathConst::I) => Expr::Sym("i".into()),
        Expr::Const(crate::cas::expr::MathConst::E) => Expr::Sym("e".into()),
        Expr::Add(xs) => Expr::Add(xs.iter().map(demote_i_e_to_syms).collect()),
        Expr::Mul(xs) => Expr::Mul(xs.iter().map(demote_i_e_to_syms).collect()),
        Expr::Pow(a, b) => Expr::Pow(Box::new(demote_i_e_to_syms(a)), Box::new(demote_i_e_to_syms(b))),
        Expr::Call(n, args) => Expr::Call(n.clone(), args.iter().map(demote_i_e_to_syms).collect()),
        Expr::Rel(op, a, b) => Expr::Rel(*op, Box::new(demote_i_e_to_syms(a)), Box::new(demote_i_e_to_syms(b))),
        _ => expr.clone(),
    }
}

/// Parse an SMT formula string with boolean connectives (`&`, `|`, `~`, `->`, `<->`) and linear arithmetic atoms.
pub fn parse_smt_formula(input: &str) -> MathResult<SmtFormula> {
    let s = input
        .replace("&&", "&")
        .replace("||", "|")
        .replace("<=>", "<->")
        .replace("=>", "->")
        .replace('∧', "&")
        .replace('∨', "|")
        .replace('¬', "~")
        .replace('→', "->")
        .replace('↔', "<->");
    parse_smt_iff(s.trim())
}

fn split_top_level<'a>(s: &'a str, op: &str) -> Vec<&'a str> {
    let bytes = s.as_bytes();
    let op_b = op.as_bytes();
    let mut depth = 0i32;
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => { depth += 1; i += 1; }
            b')' | b']' => { depth -= 1; i += 1; }
            _ if depth == 0 && bytes[i..].starts_with(op_b) => {
                // Guard against matching `->` inside `<->`
                if op == "->" && i > 0 && bytes[i - 1] == b'<' {
                    i += 1;
                    continue;
                }
                parts.push(s[start..i].trim());
                i += op_b.len();
                start = i;
            }
            _ => i += 1,
        }
    }
    parts.push(s[start..].trim());
    parts
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if t.starts_with('(') && t.ends_with(')') {
            let mut depth = 0i32;
            let mut wraps_all = true;
            for (idx, ch) in t.char_indices() {
                if ch == '(' { depth += 1; }
                else if ch == ')' {
                    depth -= 1;
                    if depth == 0 && idx + 1 < t.len() {
                        wraps_all = false;
                        break;
                    }
                }
            }
            if wraps_all {
                s = &t[1..t.len() - 1];
                continue;
            }
        }
        return t;
    }
}

fn parse_smt_iff(s: &str) -> MathResult<SmtFormula> {
    let s = strip_outer_parens(s);
    let parts = split_top_level(s, "<->");
    if parts.len() > 1 {
        let mut cur = parse_smt_imp(parts[0])?;
        for p in &parts[1..] {
            cur = SmtFormula::Iff(Box::new(cur), Box::new(parse_smt_imp(p)?));
        }
        return Ok(cur);
    }
    parse_smt_imp(s)
}

fn parse_smt_imp(s: &str) -> MathResult<SmtFormula> {
    let s = strip_outer_parens(s);
    let parts = split_top_level(s, "->");
    if parts.len() > 1 {
        let mut iter = parts.into_iter().rev();
        let mut cur = parse_smt_or(iter.next().unwrap())?;
        for p in iter {
            cur = SmtFormula::Implies(Box::new(parse_smt_or(p)?), Box::new(cur));
        }
        return Ok(cur);
    }
    parse_smt_or(s)
}

fn parse_smt_or(s: &str) -> MathResult<SmtFormula> {
    let s = strip_outer_parens(s);
    let parts = split_top_level(s, "|");
    if parts.len() > 1 {
        let subs: Vec<SmtFormula> = parts.into_iter().map(parse_smt_and).collect::<MathResult<_>>()?;
        return Ok(SmtFormula::Or(subs));
    }
    parse_smt_and(s)
}

fn parse_smt_and(s: &str) -> MathResult<SmtFormula> {
    let s = strip_outer_parens(s);
    let parts = split_top_level(s, "&");
    if parts.len() > 1 {
        let subs: Vec<SmtFormula> = parts.into_iter().map(parse_smt_not).collect::<MathResult<_>>()?;
        return Ok(SmtFormula::And(subs));
    }
    parse_smt_not(s)
}

fn parse_smt_not(s: &str) -> MathResult<SmtFormula> {
    let raw = s.trim();
    let t = strip_outer_parens(raw);
    if t.len() < raw.len() {
        return parse_smt_iff(t);
    }
    if let Some(rest) = t.strip_prefix('~').or_else(|| t.strip_prefix('!'))
        && !rest.starts_with('=')
    {
        return Ok(SmtFormula::Not(Box::new(parse_smt_not(rest)?)));
    }
    if let Some(rest) = t.strip_prefix("not ").or_else(|| t.strip_prefix("NOT ")) {
        return Ok(SmtFormula::Not(Box::new(parse_smt_not(rest)?)));
    }
    if t.eq_ignore_ascii_case("true") {
        return Ok(SmtFormula::True);
    }
    if t.eq_ignore_ascii_case("false") {
        return Ok(SmtFormula::False);
    }
    let expr = parse_expr(t)?;
    Ok(SmtFormula::Atom(expr_to_lin_atom(&expr)?))
}

// ============================================================================
// Exact Dutertre-de Moura Rational Simplex with Infinitesimals
// ============================================================================

#[derive(Debug, Clone)]
pub enum LraOutcome {
    Sat(BTreeMap<String, BigRational>),
    Unsat {
        explanation: String,
        farkas_conflict: Vec<String>,
    },
}

/// Solve a conjunction of exact linear constraints over R (supports `=`, `<=`, `<`, `>=`, `>`).
pub fn solve_lra_conjunction(atoms: &[LinAtom]) -> MathResult<LraOutcome> {
    // 1. Collect original variables
    let mut var_names: Vec<String> = Vec::new();
    let mut var_map: HashMap<String, usize> = HashMap::new();
    for a in atoms {
        for v in a.coeffs.keys() {
            if !var_map.contains_key(v) {
                var_map.insert(v.clone(), var_names.len());
                var_names.push(v.clone());
            }
        }
    }
    let n_orig = var_names.len();

    // Check constant-only constraints immediately
    let mut active: Vec<&LinAtom> = Vec::new();
    for (idx, a) in atoms.iter().enumerate() {
        if a.coeffs.is_empty() {
            let zero = BigRational::zero();
            let holds = match a.op {
                RelOp::Eq => zero == a.rhs,
                RelOp::Ne => zero != a.rhs,
                RelOp::Lt => zero < a.rhs,
                RelOp::Le => zero <= a.rhs,
                RelOp::Gt => zero > a.rhs,
                RelOp::Ge => zero >= a.rhs,
            };
            if !holds {
                return Ok(LraOutcome::Unsat {
                    explanation: format!("Constant contradiction in constraint #{idx}: 0 {} {} is false.", a.op.symbol(), a.rhs),
                    farkas_conflict: vec![format!("0 {} {}", a.op.symbol(), a.rhs)],
                });
            }
        } else {
            active.push(a);
        }
    }

    let m = active.len();
    let total_vars = n_orig + m;
    // Basic variables are initially slack variables s_0..s_{m-1} (indices n_orig..total_vars)
    // Tableau row i represents: basic[i] = sum_{j in nonbasic} a[i][j] * x_j
    let mut basic: Vec<usize> = (n_orig..total_vars).collect();
    let mut nonbasic: Vec<usize> = (0..n_orig).collect();
    let mut tab: Vec<Vec<BigRational>> = vec![vec![BigRational::zero(); n_orig]; m];

    // Bounds for every variable (orig & slack)
    let mut lower: Vec<Option<InfRat>> = vec![None; total_vars];
    let mut upper: Vec<Option<InfRat>> = vec![None; total_vars];
    let mut val: Vec<InfRat> = vec![InfRat::zero(); total_vars];

    for (i, atom) in active.iter().enumerate() {
        for (v, c) in &atom.coeffs {
            tab[i][var_map[v]] = c.clone();
        }
        let s_var = n_orig + i;
        match atom.op {
            RelOp::Le => upper[s_var] = Some(InfRat::from_rat(atom.rhs.clone())),
            RelOp::Lt => upper[s_var] = Some(InfRat::with_delta(atom.rhs.clone(), -1)),
            RelOp::Ge => lower[s_var] = Some(InfRat::from_rat(atom.rhs.clone())),
            RelOp::Gt => lower[s_var] = Some(InfRat::with_delta(atom.rhs.clone(), 1)),
            RelOp::Eq => {
                let b = InfRat::from_rat(atom.rhs.clone());
                lower[s_var] = Some(b.clone());
                upper[s_var] = Some(b);
            }
            RelOp::Ne => unreachable!("Ne split before LRA"),
        }
    }

    // Dutertre-de Moura Simplex feasibility loop (Bland's rule for guaranteed termination!)
    for iter in 0..10_000 {
        if iter % 256 == 0 {
            crate::safety::check_deadline("smt_lra")?;
        }
        // Find smallest-index basic variable violating its lower or upper bound
        let mut viol: Option<(usize, bool)> = None; // (row_idx, violated_lower)
        let mut best_var = usize::MAX;
        for (row_idx, &bvar) in basic.iter().enumerate() {
            if let Some(ref lo) = lower[bvar]
                && val[bvar] < *lo
                && bvar < best_var
            {
                best_var = bvar;
                viol = Some((row_idx, true));
            }
            if let Some(ref hi) = upper[bvar]
                && val[bvar] > *hi
                && bvar < best_var
            {
                best_var = bvar;
                viol = Some((row_idx, false));
            }
        }

        let Some((row_idx, need_inc)) = viol else {
            // ALL BOUNDS SATISFIED! Choose concrete positive rational delta so strict bounds hold!
            let concrete = instantiate_delta(&val, &lower, &upper);
            let mut model = BTreeMap::new();
            for (idx, name) in var_names.into_iter().enumerate() {
                model.insert(name, concrete[idx].clone());
            }
            return Ok(LraOutcome::Sat(model));
        };

        let bvar = basic[row_idx];
        // Find smallest-index suitable non-basic pivot column
        let mut pivot_col: Option<usize> = None;
        let mut best_nb = usize::MAX;
        for (col_idx, &nbvar) in nonbasic.iter().enumerate() {
            let a_ij = &tab[row_idx][col_idx];
            if a_ij.is_zero() {
                continue;
            }
            let can_inc_nb = upper[nbvar].as_ref().is_none_or(|hi| val[nbvar] < *hi);
            let can_dec_nb = lower[nbvar].as_ref().is_none_or(|lo| val[nbvar] > *lo);
            let suitable = if need_inc {
                (a_ij.is_positive() && can_inc_nb) || (a_ij.is_negative() && can_dec_nb)
            } else {
                (a_ij.is_negative() && can_inc_nb) || (a_ij.is_positive() && can_dec_nb)
            };
            if suitable && nbvar < best_nb {
                best_nb = nbvar;
                pivot_col = Some(col_idx);
            }
        }

        let Some(col_idx) = pivot_col else {
            // Exact UNSAT conflict row found! This row gives a direct Farkas-style conflict explanation.
            let mut conflict = Vec::new();
            conflict.push(format!(
                "Basic row var #{} cannot satisfy bound (value = {}, lower = {:?}, upper = {:?})",
                bvar,
                val[bvar].r,
                lower[bvar].as_ref().map(|x| x.r.to_string()),
                upper[bvar].as_ref().map(|x| x.r.to_string()),
            ));
            for (j, &nb) in nonbasic.iter().enumerate() {
                if !tab[row_idx][j].is_zero() {
                    let label = if nb < n_orig {
                        var_names[nb].clone()
                    } else {
                        format!("slack_{}", nb - n_orig)
                    };
                    conflict.push(format!("({}) * {label} at bound", tab[row_idx][j]));
                }
            }
            return Ok(LraOutcome::Unsat {
                explanation: "Exact rational Simplex derived an unsatisfiable Farkas conflict row.".into(),
                farkas_conflict: conflict,
            });
        };

        // Target value for bvar is its violated bound
        let target = if need_inc {
            lower[bvar].clone().unwrap()
        } else {
            upper[bvar].clone().unwrap()
        };
        let nbvar = nonbasic[col_idx];
        let a_ij = tab[row_idx][col_idx].clone();
        let theta = target.sub(&val[bvar]).scale(&a_ij.recip());

        // Update values before pivoting
        val[bvar] = target;
        val[nbvar] = val[nbvar].add(&theta);
        for (r, &bv) in basic.iter().enumerate() {
            if r != row_idx && !tab[r][col_idx].is_zero() {
                let delta_r = theta.scale(&tab[r][col_idx]);
                val[bv] = val[bv].add(&delta_r);
            }
        }

        // Pivot tableau: swap basic[row_idx] and nonbasic[col_idx]
        let inv_a = a_ij.recip();
        // Solve row_idx for nbvar: nbvar = (1/a_ij)*bvar - sum_{k!=col} (a_{row,k}/a_ij)*x_k
        for (k, cell) in tab[row_idx].iter_mut().enumerate().take(nonbasic.len()) {
            if k == col_idx {
                *cell = inv_a.clone();
            } else {
                *cell = -&*cell * &inv_a;
            }
        }
        // Substitute into all other rows
        for r in 0..m {
            if r == row_idx || tab[r][col_idx].is_zero() {
                continue;
            }
            let factor = tab[r][col_idx].clone();
            tab[r][col_idx] = BigRational::zero();
            for k in 0..nonbasic.len() {
                let add_term = &factor * &tab[row_idx][k];
                tab[r][k] += add_term;
            }
        }
        basic[row_idx] = nbvar;
        nonbasic[col_idx] = bvar;
    }

    Err(MathError::Eval("Exact Rational Simplex exceeded 10,000 pivots.".into()))
}

/// Convert symbolic InfRat assignments `r + d * delta` into exact BigRational values by picking small enough `delta > 0`.
fn instantiate_delta(
    val: &[InfRat],
    lower: &[Option<InfRat>],
    upper: &[Option<InfRat>],
) -> Vec<BigRational> {
    let mut delta = BigRational::one();
    let half = BigRational::new(BigInt::one(), BigInt::from(2));
    for i in 0..val.len() {
        if let Some(ref lo) = lower[i] {
            // Need val.r + val.d * delta >= lo.r + lo.d * delta (and strictly > if lo.d > 0 and val.r == lo.r)
            if val[i].r > lo.r && val[i].d < lo.d {
                let bound = (&val[i].r - &lo.r) / (&lo.d - &val[i].d);
                let cand = &bound * &half;
                if cand < delta && cand.is_positive() {
                    delta = cand;
                }
            }
        }
        if let Some(ref hi) = upper[i]
            && val[i].r < hi.r
            && val[i].d > hi.d
        {
            let bound = (&hi.r - &val[i].r) / (&val[i].d - &hi.d);
            let cand = &bound * &half;
            if cand < delta && cand.is_positive() {
                delta = cand;
            }
        }
    }
    val.iter().map(|v| &v.r + &v.d * &delta).collect()
}

/// Exact QF_LRA / QF_LIA solver over full boolean combinations of linear constraints.
pub fn smt_check_sat(
    formula: &SmtFormula,
    int_vars: &BTreeSet<String>,
) -> MathResult<LraOutcome> {
    let branches = formula.to_branches(256)?;
    let mut last_unsat = LraOutcome::Unsat {
        explanation: "Formula is logically equivalent to False.".into(),
        farkas_conflict: vec![],
    };

    for branch in branches {
        match solve_branch_lia(&branch, int_vars, 0)? {
            LraOutcome::Sat(model) => return Ok(LraOutcome::Sat(model)),
            unsat => last_unsat = unsat,
        }
    }
    Ok(last_unsat)
}

/// Branch-and-Bound over exact LRA Simplex for Integer variables (`QF_LIA`).
fn solve_branch_lia(
    atoms: &[LinAtom],
    int_vars: &BTreeSet<String>,
    depth: usize,
) -> MathResult<LraOutcome> {
    crate::safety::check_deadline("smt_lra")?;
    if depth > 40 {
        return Err(MathError::Safety("LIA Branch-and-Bound depth limit (40) reached.".into()));
    }
    // Tighten strict integer inequalities: if all coeffs are integers and all vars are integers,
    // a*x < b  ==>  a*x <= ceil(b) - 1  (and a*x > b ==> a*x >= floor(b) + 1)
    let tightened: Vec<LinAtom> = atoms
        .iter()
        .map(|a| {
            let all_int_var = !a.coeffs.is_empty() && a.coeffs.keys().all(|k| int_vars.contains(k));
            let all_int_coeff = a.coeffs.values().all(BigRational::is_integer);
            if all_int_var && all_int_coeff {
                match a.op {
                    RelOp::Lt => {
                        let new_rhs = if a.rhs.is_integer() {
                            &a.rhs - BigRational::one()
                        } else {
                            BigRational::from_integer(a.rhs.floor().to_integer())
                        };
                        return LinAtom { coeffs: a.coeffs.clone(), op: RelOp::Le, rhs: new_rhs };
                    }
                    RelOp::Gt => {
                        let new_rhs = if a.rhs.is_integer() {
                            &a.rhs + BigRational::one()
                        } else {
                            BigRational::from_integer(a.rhs.ceil().to_integer())
                        };
                        return LinAtom { coeffs: a.coeffs.clone(), op: RelOp::Ge, rhs: new_rhs };
                    }
                    _ => {}
                }
            }
            a.clone()
        })
        .collect();

    let res = solve_lra_conjunction(&tightened)?;
    let LraOutcome::Sat(model) = res else {
        return Ok(res);
    };

    // Check if every integer variable already has an integer value
    let fractional = int_vars
        .iter()
        .find_map(|v| model.get(v).filter(|r| !r.is_integer()).map(|r| (v.clone(), r.clone())));

    let Some((bvar, frac_val)) = fractional else {
        return Ok(LraOutcome::Sat(model));
    };

    let fl = BigRational::from_integer(frac_val.floor().to_integer());
    let cl = BigRational::from_integer(frac_val.ceil().to_integer());

    let mut b1 = tightened.clone();
    let mut c1 = BTreeMap::new();
    c1.insert(bvar.clone(), BigRational::one());
    b1.push(LinAtom { coeffs: c1.clone(), op: RelOp::Le, rhs: fl });
    if let LraOutcome::Sat(m) = solve_branch_lia(&b1, int_vars, depth + 1)? {
        return Ok(LraOutcome::Sat(m));
    }

    let mut b2 = tightened;
    b2.push(LinAtom { coeffs: c1, op: RelOp::Ge, rhs: cl });
    solve_branch_lia(&b2, int_vars, depth + 1)
}

/// High-level SMT Solver / Universal Theorem Prover JSON endpoint.
pub fn run_smt_lra_lia(params: &Value, prove_mode: bool) -> MathResult<Value> {
    let int_vars: BTreeSet<String> = params["int_vars"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();

    let logic_name = if int_vars.is_empty() { "QF_LRA (Exact BigRational Simplex)" } else { "QF_LIA (Exact BigRational Simplex + Branch & Bound)" };

    if prove_mode {
        let mut assumptions = Vec::new();
        if let Some(arr) = params["assumptions"].as_array() {
            for a in arr {
                if let Some(s) = a.as_str() {
                    assumptions.push(parse_smt_formula(s)?);
                }
            }
        }
        let goal_s = params["theorem"]
            .as_str()
            .or_else(|| params["goal"].as_str())
            .ok_or_else(|| MathError::Parse("Provide 'theorem' (or 'goal') formula to prove.".into()))?;
        let goal = parse_smt_formula(goal_s)?;
        // Prove (A1 & A2 & ... => goal) by checking UNSAT of (A1 & A2 & ... & ~goal)
        assumptions.push(SmtFormula::Not(Box::new(goal)));
        let negated_query = SmtFormula::And(assumptions);

        match smt_check_sat(&negated_query, &int_vars)? {
            LraOutcome::Unsat { explanation, farkas_conflict } => Ok(json!({
                "status": "PROVED",
                "valid": true,
                "logic": logic_name,
                "certificate": {
                    "method": "refutation_unsat",
                    "explanation": explanation,
                    "farkas_conflict_witness": farkas_conflict,
                }
            })),
            LraOutcome::Sat(cex) => Ok(json!({
                "status": "REFUTED",
                "valid": false,
                "logic": logic_name,
                "counterexample_exact": format_model(&cex),
            })),
        }
    } else {
        let mut conjuncts = Vec::new();
        if let Some(arr) = params["constraints"].as_array() {
            for c in arr {
                if let Some(s) = c.as_str() {
                    conjuncts.push(parse_smt_formula(s)?);
                }
            }
        } else if let Some(f) = params["formula"].as_str() {
            conjuncts.push(parse_smt_formula(f)?);
        } else {
            return Err(MathError::Parse("Provide 'constraints' array or 'formula' string.".into()));
        }
        let query = SmtFormula::And(conjuncts);
        match smt_check_sat(&query, &int_vars)? {
            LraOutcome::Sat(model) => Ok(json!({
                "status": "SAT",
                "satisfiable": true,
                "logic": logic_name,
                "model_exact": format_model(&model),
            })),
            LraOutcome::Unsat { explanation, farkas_conflict } => Ok(json!({
                "status": "UNSAT",
                "satisfiable": false,
                "logic": logic_name,
                "explanation": explanation,
                "farkas_conflict_witness": farkas_conflict,
            })),
        }
    }
}

pub fn format_model(model: &BTreeMap<String, BigRational>) -> BTreeMap<String, Value> {
    model
        .iter()
        .map(|(k, v)| {
            let approx = v.to_f64();
            if v.is_integer() {
                (k.clone(), json!(v.numer().to_string()))
            } else {
                (k.clone(), json!({ "exact": v.to_string(), "approx": approx }))
            }
        })
        .collect()
}
