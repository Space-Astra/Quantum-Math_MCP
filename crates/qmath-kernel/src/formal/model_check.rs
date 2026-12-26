//! Finite-State Kripke Structure & Full CTL (Computation Tree Logic) Formal Model Checker.
//!
//! Computes exact least/greatest fixed points for:
//! `p` (atomic), `~`, `&`, `|`, `->`, `<->`, `EX`, `AX`, `EF`, `AF`, `EG`, `AG`, `E[p U q]`, `A[p U q]`,
//! checks all initial states, detects deadlocks, and constructs minimal BFS counterexample traces
//! for violated safety invariants (`AG p`) and witness traces for reachability (`EF p`).

use std::collections::{BTreeSet, HashMap, VecDeque};

use serde_json::{Value, json};

use crate::safety::{MathError, MathResult};

#[derive(Debug, Clone)]
enum Ctl {
    True,
    False,
    Atom(String),
    Not(Box<Ctl>),
    And(Box<Ctl>, Box<Ctl>),
    Or(Box<Ctl>, Box<Ctl>),
    Implies(Box<Ctl>, Box<Ctl>),
    Iff(Box<Ctl>, Box<Ctl>),
    EX(Box<Ctl>),
    AX(Box<Ctl>),
    EF(Box<Ctl>),
    AF(Box<Ctl>),
    EG(Box<Ctl>),
    AG(Box<Ctl>),
    EU(Box<Ctl>, Box<Ctl>),
    AU(Box<Ctl>, Box<Ctl>),
}

#[derive(Debug, Clone, PartialEq)]
enum CTok {
    Ident(String),
    True, False, Not, And, Or, Imp, Iff,
    EX, AX, EF, AF, EG, AG, E, A, U,
    LParen, RParen, LBracket, RBracket, Eof,
}

fn lex_ctl(input: &str) -> MathResult<Vec<CTok>> {
    let s = input
        .replace("&&", "&")
        .replace("||", "|")
        .replace("<=>", "<->")
        .replace("=>", "->")
        .replace('¬', "~")
        .replace('∧', "&")
        .replace('∨', "|")
        .replace('→', "->")
        .replace('↔', "<->");
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < cs.len() {
        let ch = cs[i];
        if ch.is_whitespace() { i += 1; continue; }
        if ch.is_alphabetic() || ch == '_' {
            let st = i;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') { i += 1; }
            let w: String = cs[st..i].iter().collect();
            match w.as_str() {
                "true" | "True" | "TRUE" => out.push(CTok::True),
                "false" | "False" | "FALSE" => out.push(CTok::False),
                "EX" => out.push(CTok::EX),
                "AX" => out.push(CTok::AX),
                "EF" => out.push(CTok::EF),
                "AF" => out.push(CTok::AF),
                "EG" => out.push(CTok::EG),
                "AG" => out.push(CTok::AG),
                "E" => out.push(CTok::E),
                "A" => out.push(CTok::A),
                "U" => out.push(CTok::U),
                _ => out.push(CTok::Ident(w)),
            }
            continue;
        }
        match ch {
            '~' | '!' => { out.push(CTok::Not); i += 1; }
            '&' => { out.push(CTok::And); i += 1; }
            '|' => { out.push(CTok::Or); i += 1; }
            '(' => { out.push(CTok::LParen); i += 1; }
            ')' => { out.push(CTok::RParen); i += 1; }
            '[' => { out.push(CTok::LBracket); i += 1; }
            ']' => { out.push(CTok::RBracket); i += 1; }
            '-' if i + 1 < cs.len() && cs[i + 1] == '>' => { out.push(CTok::Imp); i += 2; }
            '<' if i + 2 < cs.len() && cs[i + 1] == '-' && cs[i + 2] == '>' => { out.push(CTok::Iff); i += 3; }
            other => return Err(MathError::Parse(format!("Unexpected CTL character '{other}'."))),
        }
    }
    out.push(CTok::Eof);
    Ok(out)
}

struct CtlParser { toks: Vec<CTok>, pos: usize }

impl CtlParser {
    fn peek(&self) -> &CTok { self.toks.get(self.pos).unwrap_or(&CTok::Eof) }
    fn next(&mut self) -> CTok {
        let t = self.peek().clone();
        if self.pos < self.toks.len() { self.pos += 1; }
        t
    }
    fn parse_iff(&mut self) -> MathResult<Ctl> {
        let mut l = self.parse_imp()?;
        while matches!(self.peek(), CTok::Iff) { self.next(); l = Ctl::Iff(Box::new(l), Box::new(self.parse_imp()?)); }
        Ok(l)
    }
    fn parse_imp(&mut self) -> MathResult<Ctl> {
        let l = self.parse_or()?;
        if matches!(self.peek(), CTok::Imp) { self.next(); Ok(Ctl::Implies(Box::new(l), Box::new(self.parse_imp()?))) } else { Ok(l) }
    }
    fn parse_or(&mut self) -> MathResult<Ctl> {
        let mut l = self.parse_and()?;
        while matches!(self.peek(), CTok::Or) { self.next(); l = Ctl::Or(Box::new(l), Box::new(self.parse_and()?)); }
        Ok(l)
    }
    fn parse_and(&mut self) -> MathResult<Ctl> {
        let mut l = self.parse_unary()?;
        while matches!(self.peek(), CTok::And) { self.next(); l = Ctl::And(Box::new(l), Box::new(self.parse_unary()?)); }
        Ok(l)
    }
    fn parse_unary(&mut self) -> MathResult<Ctl> {
        match self.peek() {
            CTok::Not => { self.next(); Ok(Ctl::Not(Box::new(self.parse_unary()?))) }
            CTok::EX => { self.next(); Ok(Ctl::EX(Box::new(self.parse_unary()?))) }
            CTok::AX => { self.next(); Ok(Ctl::AX(Box::new(self.parse_unary()?))) }
            CTok::EF => { self.next(); Ok(Ctl::EF(Box::new(self.parse_unary()?))) }
            CTok::AF => { self.next(); Ok(Ctl::AF(Box::new(self.parse_unary()?))) }
            CTok::EG => { self.next(); Ok(Ctl::EG(Box::new(self.parse_unary()?))) }
            CTok::AG => { self.next(); Ok(Ctl::AG(Box::new(self.parse_unary()?))) }
            CTok::E | CTok::A => {
                let is_e = matches!(self.next(), CTok::E);
                if !matches!(self.next(), CTok::LBracket) {
                    return Err(MathError::Parse("Expected '[' after E/A in Until formula E[p U q] or A[p U q].".into()));
                }
                let p = self.parse_iff()?;
                if !matches!(self.next(), CTok::U) {
                    return Err(MathError::Parse("Expected 'U' inside Until formula.".into()));
                }
                let q = self.parse_iff()?;
                if !matches!(self.next(), CTok::RBracket) {
                    return Err(MathError::Parse("Expected ']' closing Until formula.".into()));
                }
                Ok(if is_e { Ctl::EU(Box::new(p), Box::new(q)) } else { Ctl::AU(Box::new(p), Box::new(q)) })
            }
            _ => self.parse_atom(),
        }
    }
    fn parse_atom(&mut self) -> MathResult<Ctl> {
        match self.next() {
            CTok::True => Ok(Ctl::True),
            CTok::False => Ok(Ctl::False),
            CTok::Ident(s) => Ok(Ctl::Atom(s)),
            CTok::LParen => {
                let inner = self.parse_iff()?;
                if !matches!(self.next(), CTok::RParen) {
                    return Err(MathError::Parse("Unclosed '(' in CTL formula.".into()));
                }
                Ok(inner)
            }
            other => Err(MathError::Parse(format!("Unexpected CTL atom {other:?}."))),
        }
    }
}

struct Kripke {
    states: Vec<String>,
    initial: Vec<usize>,
    adj: Vec<Vec<usize>>,
    labels: Vec<BTreeSet<String>>,
}

impl Kripke {
    fn all_states(&self) -> BTreeSet<usize> {
        (0..self.states.len()).collect()
    }

    fn pre_exists(&self, target: &BTreeSet<usize>) -> BTreeSet<usize> {
        (0..self.states.len())
            .filter(|&s| self.adj[s].iter().any(|next| target.contains(next)))
            .collect()
    }

    fn pre_forall(&self, target: &BTreeSet<usize>) -> BTreeSet<usize> {
        (0..self.states.len())
            .filter(|&s| !self.adj[s].is_empty() && self.adj[s].iter().all(|next| target.contains(next)))
            .collect()
    }

    fn sat(&self, phi: &Ctl) -> BTreeSet<usize> {
        match phi {
            Ctl::True => self.all_states(),
            Ctl::False => BTreeSet::new(),
            Ctl::Atom(p) => (0..self.states.len()).filter(|&s| self.labels[s].contains(p)).collect(),
            Ctl::Not(a) => {
                let sa = self.sat(a);
                (0..self.states.len()).filter(|s| !sa.contains(s)).collect()
            }
            Ctl::And(a, b) => self.sat(a).intersection(&self.sat(b)).copied().collect(),
            Ctl::Or(a, b) => self.sat(a).union(&self.sat(b)).copied().collect(),
            Ctl::Implies(a, b) => {
                let sa = self.sat(a);
                let sb = self.sat(b);
                (0..self.states.len()).filter(|s| !sa.contains(s) || sb.contains(s)).collect()
            }
            Ctl::Iff(a, b) => {
                let sa = self.sat(a);
                let sb = self.sat(b);
                (0..self.states.len()).filter(|s| sa.contains(s) == sb.contains(s)).collect()
            }
            Ctl::EX(a) => self.pre_exists(&self.sat(a)),
            Ctl::AX(a) => self.pre_forall(&self.sat(a)),
            // EF p = E[true U p] (least fixpoint)
            Ctl::EF(a) => self.sat(&Ctl::EU(Box::new(Ctl::True), a.clone())),
            // AF p = A[true U p] (least fixpoint)
            Ctl::AF(a) => self.sat(&Ctl::AU(Box::new(Ctl::True), a.clone())),
            // EG p (greatest fixpoint): Z = Sat(p) ∩ PreE(Z)
            Ctl::EG(a) => {
                let sp = self.sat(a);
                let mut z = sp.clone();
                loop {
                    let pre = self.pre_exists(&z);
                    let next: BTreeSet<usize> = sp.intersection(&pre).copied().collect();
                    if next == z { break; }
                    z = next;
                }
                z
            }
            // AG p (greatest fixpoint): Z = Sat(p) ∩ PreA(Z) (or ~EF ~p)
            Ctl::AG(a) => {
                let sp = self.sat(a);
                let mut z = sp.clone();
                loop {
                    let pre = self.pre_forall(&z);
                    let next: BTreeSet<usize> = sp.intersection(&pre).copied().collect();
                    if next == z { break; }
                    z = next;
                }
                z
            }
            // E[p U q] (least fixpoint): Z = Sat(q) ∪ (Sat(p) ∩ PreE(Z))
            Ctl::EU(p, q) => {
                let sp = self.sat(p);
                let sq = self.sat(q);
                let mut z = sq.clone();
                loop {
                    let pre = self.pre_exists(&z);
                    let add: BTreeSet<usize> = sp.intersection(&pre).copied().collect();
                    let next: BTreeSet<usize> = z.union(&add).copied().collect();
                    if next == z { break; }
                    z = next;
                }
                z
            }
            // A[p U q] (least fixpoint): Z = Sat(q) ∪ (Sat(p) ∩ PreA(Z))
            Ctl::AU(p, q) => {
                let sp = self.sat(p);
                let sq = self.sat(q);
                let mut z = sq.clone();
                loop {
                    let pre = self.pre_forall(&z);
                    let add: BTreeSet<usize> = sp.intersection(&pre).copied().collect();
                    let next: BTreeSet<usize> = z.union(&add).copied().collect();
                    if next == z { break; }
                    z = next;
                }
                z
            }
        }
    }

    /// Shortest BFS trace from any state in `starts` to any state in `targets`.
    fn shortest_trace(&self, starts: &[usize], targets: &BTreeSet<usize>) -> Option<Vec<String>> {
        let mut q = VecDeque::new();
        let mut parent: HashMap<usize, Option<usize>> = HashMap::new();
        for &s in starts {
            if targets.contains(&s) {
                return Some(vec![self.states[s].clone()]);
            }
            q.push_back(s);
            parent.insert(s, None);
        }
        while let Some(u) = q.pop_front() {
            for &v in &self.adj[u] {
                if let std::collections::hash_map::Entry::Vacant(e) = parent.entry(v) {
                    e.insert(Some(u));
                    if targets.contains(&v) {
                        let mut path = Vec::new();
                        let mut cur = Some(v);
                        while let Some(c) = cur {
                            path.push(self.states[c].clone());
                            cur = parent.get(&c).copied().flatten();
                        }
                        path.reverse();
                        return Some(path);
                    }
                    q.push_back(v);
                }
            }
        }
        None
    }
}

/// Run CTL Model Checking over a finite Kripke state machine.
pub fn run_model_check(params: &Value) -> MathResult<Value> {
    let states_arr = params["states"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'states' array of state names.".into()))?;
    let states: Vec<String> = states_arr
        .iter()
        .map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))
        .collect();
    if states.is_empty() || states.len() > 2_000 {
        return Err(MathError::Safety("State count must be in 1..=2,000.".into()));
    }
    let state_idx: HashMap<String, usize> = states.iter().enumerate().map(|(i, s)| (s.clone(), i)).collect();

    let init_arr = params["initial_states"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'initial_states' array.".into()))?;
    let mut initial = Vec::new();
    for v in init_arr {
        let name = v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
        let &idx = state_idx.get(&name).ok_or_else(|| MathError::Parse(format!("Unknown initial state '{name}'.")))?;
        initial.push(idx);
    }

    let mut adj = vec![Vec::new(); states.len()];
    if let Some(trans) = params["transitions"].as_array() {
        for t in trans {
            let arr = t.as_array().ok_or_else(|| MathError::Parse("Each transition must be [from, to].".into()))?;
            if arr.len() < 2 { return Err(MathError::Parse("Transition needs [from, to].".into())); }
            let u_s = arr[0].as_str().map(String::from).unwrap_or_else(|| arr[0].to_string());
            let v_s = arr[1].as_str().map(String::from).unwrap_or_else(|| arr[1].to_string());
            let &u = state_idx.get(&u_s).ok_or_else(|| MathError::Parse(format!("Unknown state '{u_s}'.")))?;
            let &v = state_idx.get(&v_s).ok_or_else(|| MathError::Parse(format!("Unknown state '{v_s}'.")))?;
            adj[u].push(v);
        }
    }

    let mut labels = vec![BTreeSet::new(); states.len()];
    if let Some(lbl_obj) = params["labels"].as_object() {
        for (st_name, props_val) in lbl_obj {
            if let Some(&idx) = state_idx.get(st_name)
                && let Some(parr) = props_val.as_array()
            {
                for p in parr {
                    if let Some(ps) = p.as_str() {
                        labels[idx].insert(ps.to_string());
                    }
                }
            }
        }
    }

    let kripke = Kripke { states, initial, adj, labels };
    let deadlocks: Vec<String> = (0..kripke.states.len())
        .filter(|&i| kripke.adj[i].is_empty())
        .map(|i| kripke.states[i].clone())
        .collect();

    let formula_s = params["property"]
        .as_str()
        .or_else(|| params["formula"].as_str())
        .ok_or_else(|| MathError::Parse("Provide CTL 'property' e.g. 'AG ~(crit1 & crit2)' or 'AG (req -> AF ack)'.".into()))?;
    let toks = lex_ctl(formula_s)?;
    let mut parser = CtlParser { toks, pos: 0 };
    let ctl = parser.parse_iff()?;
    if !matches!(parser.peek(), CTok::Eof) {
        return Err(MathError::Parse(format!("Trailing CTL token {:?}.", parser.peek())));
    }

    let sat_set = kripke.sat(&ctl);
    let holds = kripke.initial.iter().all(|s| sat_set.contains(s));
    let sat_names: Vec<String> = sat_set.iter().map(|&i| kripke.states[i].clone()).collect();
    let failing_inits: Vec<String> = kripke.initial.iter().filter(|s| !sat_set.contains(s)).map(|&i| kripke.states[i].clone()).collect();

    // Generate shortest counterexample trace for violated AG(p) or witness trace for satisfied EF(p)
    let mut trace: Option<Vec<String>> = None;
    let mut trace_kind: Option<&str> = None;
    if !holds {
        if let Ctl::AG(inner) = &ctl {
            let bad = kripke.sat(&Ctl::Not(inner.clone()));
            trace = kripke.shortest_trace(&kripke.initial, &bad);
            trace_kind = Some("shortest_safety_counterexample");
        }
    } else if let Ctl::EF(inner) = &ctl {
        let good = kripke.sat(inner);
        trace = kripke.shortest_trace(&kripke.initial, &good);
        trace_kind = Some("shortest_reachability_witness");
    }

    Ok(json!({
        "status": if holds { "SATISFIED" } else { "VIOLATED" },
        "valid": holds,
        "method": "ctl_fixed_point_model_checking",
        "property": formula_s,
        "satisfying_states": sat_names,
        "failing_initial_states": failing_inits,
        "deadlock_states": deadlocks,
        "trace_kind": trace_kind,
        "trace": trace,
    }))
}
