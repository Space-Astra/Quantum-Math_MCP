//! Exact Equality with Uninterpreted Functions (`QF_EUF`) via Congruence Closure.
//!
//! Pure-Rust decision procedure for ground equational reasoning:
//! - Hash-consed term DAG supporting arbitrary nested function applications `f(g(a), b)`
//! - Union-Find with signature table and fixed-point congruence propagation
//! - Auditable merge trace (`direct_equality` vs `congruence`)
//! - Sound entailment proving (`PROVED`) and finite-model counterexample reporting (`REFUTED` / `SAT` / `UNSAT`)

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use crate::safety::{MathError, MathResult};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct EufNode {
    sym: String,
    args: Vec<usize>,
}

#[derive(Debug, Clone)]
enum EufLit {
    Eq(usize, usize),
    Ne(usize, usize),
}

struct EufGraph {
    nodes: Vec<EufNode>,
    intern: HashMap<EufNode, usize>,
    parent: Vec<usize>,
    rank: Vec<u8>,
    trace: Vec<Value>,
}

impl EufGraph {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            intern: HashMap::new(),
            parent: Vec::new(),
            rank: Vec::new(),
            trace: Vec::new(),
        }
    }

    fn intern_term(&mut self, sym: String, args: Vec<usize>) -> usize {
        let key = EufNode { sym, args };
        if let Some(&id) = self.intern.get(&key) {
            return id;
        }
        let id = self.nodes.len();
        self.nodes.push(key.clone());
        self.intern.insert(key, id);
        self.parent.push(id);
        self.rank.push(0);
        id
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            let p = self.parent[x];
            self.parent[x] = self.parent[p];
            x = p;
        }
        x
    }

    fn find_ro(&self, mut x: usize) -> usize {
        while self.parent[x] != x {
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize, reason: &str) -> bool {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return false;
        }
        let ta = self.format_node(a);
        let tb = self.format_node(b);
        match self.rank[ra].cmp(&self.rank[rb]) {
            std::cmp::Ordering::Less => self.parent[ra] = rb,
            std::cmp::Ordering::Greater => self.parent[rb] = ra,
            std::cmp::Ordering::Equal => {
                self.parent[rb] = ra;
                self.rank[ra] += 1;
            }
        }
        self.trace.push(json!({
            "merged": [ta, tb],
            "reason": reason,
        }));
        true
    }

    fn close_congruences(&mut self) {
        loop {
            let mut sig_table: HashMap<(String, Vec<usize>), usize> = HashMap::new();
            let mut to_merge: Vec<(usize, usize, String)> = Vec::new();
            let n = self.nodes.len();
            for id in 0..n {
                if self.nodes[id].args.is_empty() {
                    continue;
                }
                let sym = self.nodes[id].sym.clone();
                let raw_args = self.nodes[id].args.clone();
                let arg_reps: Vec<usize> = raw_args.into_iter().map(|a| self.find(a)).collect();
                let sig = (sym.clone(), arg_reps);
                if let Some(&other) = sig_table.get(&sig) {
                    if self.find(id) != self.find(other) {
                        to_merge.push((id, other, format!("congruence({sym})")));
                    }
                } else {
                    sig_table.insert(sig, id);
                }
            }
            if to_merge.is_empty() {
                break;
            }
            let mut changed = false;
            for (a, b, reason) in to_merge {
                if self.union(a, b, &reason) {
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn format_node(&self, id: usize) -> String {
        let node = &self.nodes[id];
        if node.args.is_empty() {
            node.sym.clone()
        } else {
            let args_s: Vec<String> = node.args.iter().map(|&a| self.format_node(a)).collect();
            format!("{}({})", node.sym, args_s.join(", "))
        }
    }

    fn equivalence_classes(&self) -> Vec<Vec<String>> {
        let mut groups: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for id in 0..self.nodes.len() {
            let r = self.find_ro(id);
            groups.entry(r).or_default().push(self.format_node(id));
        }
        groups.into_values().collect()
    }
}

fn parse_euf_term(raw: &str, g: &mut EufGraph) -> MathResult<usize> {
    let cs: Vec<char> = raw.chars().collect();
    let mut pos = 0;
    let id = parse_term_rec(&cs, &mut pos, g)?;
    skip_ws(&cs, &mut pos);
    if pos != cs.len() {
        return Err(MathError::Parse(format!("Unexpected trailing text in EUF term '{raw}'.")));
    }
    Ok(id)
}

fn skip_ws(cs: &[char], pos: &mut usize) {
    while *pos < cs.len() && cs[*pos].is_whitespace() {
        *pos += 1;
    }
}

fn parse_term_rec(cs: &[char], pos: &mut usize, g: &mut EufGraph) -> MathResult<usize> {
    skip_ws(cs, pos);
    let st = *pos;
    while *pos < cs.len() && (cs[*pos].is_alphanumeric() || cs[*pos] == '_' || cs[*pos] == '.' || cs[*pos] == '\'') {
        *pos += 1;
    }
    if *pos == st {
        return Err(MathError::Parse("Expected identifier or function symbol in EUF term.".into()));
    }
    let sym: String = cs[st..*pos].iter().collect();
    skip_ws(cs, pos);
    let mut args = Vec::new();
    if *pos < cs.len() && cs[*pos] == '(' {
        *pos += 1;
        skip_ws(cs, pos);
        if *pos < cs.len() && cs[*pos] != ')' {
            args.push(parse_term_rec(cs, pos, g)?);
            loop {
                skip_ws(cs, pos);
                if *pos < cs.len() && cs[*pos] == ',' {
                    *pos += 1;
                    args.push(parse_term_rec(cs, pos, g)?);
                } else {
                    break;
                }
            }
        }
        skip_ws(cs, pos);
        if *pos >= cs.len() || cs[*pos] != ')' {
            return Err(MathError::Parse(format!("Unclosed '(' in EUF function application '{sym}'.")));
        }
        *pos += 1;
    }
    Ok(g.intern_term(sym, args))
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        let len = t.len();
        for (i, ch) in t.char_indices() {
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
                if depth == 0 && i + ch.len_utf8() < len {
                    wraps_all = false;
                    break;
                }
            }
        }
        if wraps_all && depth == 0 {
            s = &t[1..len - 1];
        } else {
            return t;
        }
    }
}

fn parse_euf_lit(raw: &str, g: &mut EufGraph) -> MathResult<EufLit> {
    let s = strip_outer_parens(raw);
    if let Some((a, b)) = s.split_once("!=").or_else(|| s.split_once('≠')) {
        let la = parse_euf_term(a.trim(), g)?;
        let lb = parse_euf_term(b.trim(), g)?;
        return Ok(EufLit::Ne(la, lb));
    }
    if let Some((a, b)) = s.split_once("==").or_else(|| s.split_once('=')) {
        let la = parse_euf_term(a.trim(), g)?;
        let lb = parse_euf_term(b.trim(), g)?;
        return Ok(EufLit::Eq(la, lb));
    }
    Err(MathError::Parse(format!("Expected EUF equality or disequality (`=` / `==` / `!=`), got '{raw}'.")))
}

fn split_conj(s: &str) -> Vec<String> {
    let normalized = s.replace("&&", "&").replace('∧', "&");
    normalized
        .split('&')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect()
}

/// Prove whether `assumptions => theorem` holds under `QF_EUF` congruence closure.
pub fn prove_euf_entailment(assumptions: &[String], theorem: &str) -> MathResult<Value> {
    let mut g = EufGraph::new();
    let mut pos_eqs = Vec::new();
    let mut neg_eqs = Vec::new();

    for a in assumptions {
        for part in split_conj(a) {
            match parse_euf_lit(&part, &mut g)? {
                EufLit::Eq(x, y) => pos_eqs.push((x, y, part)),
                EufLit::Ne(x, y) => neg_eqs.push((x, y)),
            }
        }
    }

    let goal_lits = split_conj(theorem);
    if goal_lits.is_empty() {
        return Err(MathError::Parse("Provide a non-empty EUF theorem.".into()));
    }
    // Parse and intern ALL goal terms BEFORE running congruence closure so newly
    // introduced subterms (e.g. f(a), g(f(a)), g(c)) participate in the closure!
    let mut parsed_goals = Vec::with_capacity(goal_lits.len());
    for gl in &goal_lits {
        parsed_goals.push((gl.clone(), parse_euf_lit(gl, &mut g)?));
    }

    for (x, y, lit_s) in pos_eqs {
        g.union(x, y, &format!("direct_equality({lit_s})"));
    }
    g.close_congruences();

    // Check if assumptions themselves are inconsistent (ex falso)
    for (x, y) in &neg_eqs {
        if g.find(*x) == g.find(*y) {
            return Ok(json!({
                "status": "PROVED",
                "valid": true,
                "method": "congruence_closure_vacuous_unsat_assumptions",
                "conflict": format!("{} = {}", g.format_node(*x), g.format_node(*y)),
                "congruence_trace": g.trace,
                "equivalence_classes": g.equivalence_classes(),
            }));
        }
    }

    for (gl, parsed_gl) in &parsed_goals {
        match *parsed_gl {
            EufLit::Eq(x, y) => {
                if g.find(x) != g.find(y) {
                    return Ok(json!({
                        "status": "REFUTED",
                        "valid": false,
                        "method": "congruence_closure_finite_model",
                        "unproved_goal": gl,
                        "counterexample_model": {
                            "equivalence_classes": g.equivalence_classes(),
                            "distinct_representatives": [g.format_node(x), g.format_node(y)],
                        },
                        "congruence_trace": g.trace,
                    }));
                }
            }
            EufLit::Ne(x, y) => {
                // To prove x != y, check whether assumptions + (x = y) contradict a premise disequality.
                let mut g2 = EufGraph::new();
                for a in assumptions {
                    for part in split_conj(a) {
                        if let EufLit::Eq(u, v) = parse_euf_lit(&part, &mut g2)? {
                            g2.union(u, v, "premise");
                        }
                    }
                }
                let gx = parse_euf_term(&g.format_node(x), &mut g2)?;
                let gy = parse_euf_term(&g.format_node(y), &mut g2)?;
                g2.union(gx, gy, "negated_goal");
                g2.close_congruences();
                let mut refuted_by_unsat = false;
                for a in assumptions {
                    for part in split_conj(a) {
                        if let EufLit::Ne(u, v) = parse_euf_lit(&part, &mut g2)?
                            && g2.find(u) == g2.find(v)
                        {
                            refuted_by_unsat = true;
                            break;
                        }
                    }
                }
                if !refuted_by_unsat {
                    return Ok(json!({
                        "status": "REFUTED",
                        "valid": false,
                        "method": "congruence_closure_finite_model",
                        "unproved_goal": gl,
                        "counterexample_model": {
                            "equivalence_classes": g2.equivalence_classes(),
                        },
                        "congruence_trace": g.trace,
                    }));
                }
            }
        }
    }

    Ok(json!({
        "status": "PROVED",
        "valid": true,
        "method": "congruence_closure",
        "congruence_trace": g.trace,
        "equivalence_classes": g.equivalence_classes(),
    }))
}

pub fn run_smt_euf(params: &Value) -> MathResult<Value> {
    let prove = params["prove"].as_bool().unwrap_or(true);
    let mut assumptions: Vec<String> = params["assumptions"]
        .as_array()
        .or_else(|| params["constraints"].as_array())
        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_default();

    let theorem_opt = params["theorem"].as_str().map(String::from);
    if theorem_opt.is_none()
        && let Some(formula) = params["formula"].as_str()
    {
        if prove
            && let Some((lhs, rhs)) = formula.split_once("=>").or_else(|| formula.split_once("->")).or_else(|| formula.split_once('→'))
        {
            assumptions.push(lhs.trim().to_string());
            return prove_euf_entailment(&assumptions, rhs.trim());
        }
        assumptions.push(formula.to_string());
    }

    if let Some(thm) = theorem_opt {
        return prove_euf_entailment(&assumptions, &thm);
    }

    // Pure satisfiability check mode (QF_EUF conjunction of `=` and `!=`)
    let mut g = EufGraph::new();
    let mut ne_lits = Vec::new();
    for a in &assumptions {
        for part in split_conj(a) {
            match parse_euf_lit(&part, &mut g)? {
                EufLit::Eq(x, y) => {
                    g.union(x, y, &format!("direct_equality({part})"));
                }
                EufLit::Ne(x, y) => ne_lits.push((x, y, part)),
            }
        }
    }
    g.close_congruences();
    for (x, y, raw) in ne_lits {
        if g.find(x) == g.find(y) {
            return Ok(json!({
                "status": "UNSAT",
                "satisfiable": false,
                "method": "congruence_closure",
                "conflict_disequality": raw,
                "congruence_trace": g.trace,
                "equivalence_classes": g.equivalence_classes(),
            }));
        }
    }
    Ok(json!({
        "status": "SAT",
        "satisfiable": true,
        "method": "congruence_closure",
        "equivalence_classes": g.equivalence_classes(),
        "congruence_trace": g.trace,
    }))
}
