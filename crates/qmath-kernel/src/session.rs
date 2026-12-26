//! Mathematica-style stateful Notebook/Kernel session manager.
//!
//! Supports named sessions, persistent symbolic variables, user-defined functions `f(x) := ...`,
//! symbolic assumptions (`x: real, positive`), and `In[k]`/`Out[k]`/`%`/`%k` history.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use chrono::Utc;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cas::expr::Expr;
use crate::cas::format::{to_latex, to_pretty, to_wolfram};
use crate::safety::{MAX_AST_NODES, MathError, MathResult};

pub const VALID_ASSUMPTIONS: &[&str] = &[
    "real",
    "complex",
    "integer",
    "rational",
    "positive",
    "negative",
    "nonnegative",
    "nonpositive",
    "nonzero",
    "even",
    "odd",
    "prime",
    "finite",
];

#[derive(Debug, Clone)]
pub struct UserFunction {
    pub params: Vec<String>,
    pub body: Expr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub index: usize,
    pub timestamp: String,
    pub tool: String,
    pub input: String,
    pub output: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latex: Option<String>,
    #[serde(skip)]
    pub expr: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct MathSession {
    pub name: String,
    pub variables: BTreeMap<String, Expr>,
    pub functions: BTreeMap<String, UserFunction>,
    pub assumptions: BTreeMap<String, BTreeMap<String, bool>>,
    pub history: Vec<HistoryEntry>,
    pub created_at: String,
}

impl MathSession {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            variables: BTreeMap::new(),
            functions: BTreeMap::new(),
            assumptions: BTreeMap::new(),
            history: Vec::new(),
            created_at: Utc::now().to_rfc3339(),
        }
    }

    pub fn record(
        &mut self,
        tool: impl Into<String>,
        input: impl Into<String>,
        output: impl Into<String>,
        expr: Option<Expr>,
    ) -> String {
        let index = self.history.len() + 1;
        let latex = expr.as_ref().map(to_latex);
        self.history.push(HistoryEntry {
            index,
            timestamp: Utc::now().to_rfc3339(),
            tool: tool.into(),
            input: input.into(),
            output: output.into(),
            latex,
            expr,
        });
        format!("Out[{index}]")
    }

    pub fn resolve_output_ref(&self, token: &str) -> MathResult<Expr> {
        let t = token.trim();
        if self.history.is_empty() {
            return Err(MathError::Session(
                "Session history is empty; '%' has no previous result.".into(),
            ));
        }
        let idx = if t == "%" {
            self.history.len()
        } else if t == "%%" {
            if self.history.len() < 2 {
                return Err(MathError::Session("Need at least 2 history items for '%%'.".into()));
            }
            self.history.len() - 1
        } else if let Some(rest) = t.strip_prefix('%') {
            rest.parse::<usize>()
                .map_err(|_| MathError::Session(format!("Invalid output ref '{t}'.")))?
        } else if let Some(inner) = t.strip_prefix("Out[").and_then(|s| s.strip_suffix(']')) {
            inner
                .parse::<usize>()
                .map_err(|_| MathError::Session(format!("Invalid output ref '{t}'.")))?
        } else {
            return Err(MathError::Session(format!("Unknown output reference '{t}'.")));
        };

        if idx == 0 || idx > self.history.len() {
            return Err(MathError::Session(format!(
                "Output index {idx} out of range (1..={}).",
                self.history.len()
            )));
        }
        let entry = &self.history[idx - 1];
        if let Some(ref e) = entry.expr {
            Ok(e.clone())
        } else {
            crate::cas::parser::parse_expr(&entry.output)
        }
    }

    /// Expand session variables and user-defined functions inside an expression (with recursion & blowup guards).
    pub fn apply_env(&self, expr: &Expr) -> Expr {
        let mut current = expr.clone();
        for _ in 0..8 {
            let next = self.apply_env_once(&current);
            if next == current || next.node_count() > MAX_AST_NODES {
                break;
            }
            current = next;
        }
        current
    }

    fn apply_env_once(&self, expr: &Expr) -> Expr {
        match expr {
            Expr::Sym(name) => {
                if let Some(val) = self.variables.get(name) {
                    val.clone()
                } else {
                    expr.clone()
                }
            }
            Expr::Add(terms) => Expr::Add(terms.iter().map(|t| self.apply_env_once(t)).collect()),
            Expr::Mul(factors) => {
                Expr::Mul(factors.iter().map(|f| self.apply_env_once(f)).collect())
            }
            Expr::Pow(b, e) => {
                Expr::Pow(Box::new(self.apply_env_once(b)), Box::new(self.apply_env_once(e)))
            }
            Expr::Call(name, args) => {
                let eval_args: Vec<Expr> = args.iter().map(|a| self.apply_env_once(a)).collect();
                if let Some(uf) = self.functions.get(name)
                    && uf.params.len() == eval_args.len()
                {
                    let mut map = HashMap::new();
                    for (p, a) in uf.params.iter().zip(eval_args.iter()) {
                        map.insert(p.clone(), a.clone());
                    }
                    return uf.body.substitute(&map);
                }
                Expr::Call(name.clone(), eval_args)
            }
            Expr::Rel(op, l, r) => Expr::Rel(
                *op,
                Box::new(self.apply_env_once(l)),
                Box::new(self.apply_env_once(r)),
            ),
            Expr::List(items) => {
                Expr::List(items.iter().map(|i| self.apply_env_once(i)).collect())
            }
            Expr::Matrix(rows) => Expr::Matrix(
                rows.iter()
                    .map(|r| r.iter().map(|c| self.apply_env_once(c)).collect())
                    .collect(),
            ),
            _ => expr.clone(),
        }
    }

    pub fn is_positive(&self, sym: &str) -> bool {
        self.assumptions
            .get(sym)
            .and_then(|m| m.get("positive"))
            .copied()
            .unwrap_or(false)
    }

    pub fn is_real(&self, sym: &str) -> bool {
        self.assumptions
            .get(sym)
            .map(|m| {
                m.get("real").copied().unwrap_or(false)
                    || m.get("positive").copied().unwrap_or(false)
                    || m.get("negative").copied().unwrap_or(false)
                    || m.get("integer").copied().unwrap_or(false)
                    || m.get("rational").copied().unwrap_or(false)
            })
            .unwrap_or(false)
    }

    pub fn inspect_json(&self) -> Value {
        let vars: BTreeMap<String, Value> = self
            .variables
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    serde_json::json!({
                        "expr": to_pretty(v),
                        "latex": to_latex(v),
                        "wolfram": to_wolfram(v),
                    }),
                )
            })
            .collect();
        let funcs: BTreeMap<String, Value> = self
            .functions
            .iter()
            .map(|(k, uf)| {
                (
                    k.clone(),
                    serde_json::json!({
                        "signature": format!("{}({})", k, uf.params.join(", ")),
                        "body": to_pretty(&uf.body),
                        "latex": to_latex(&uf.body),
                    }),
                )
            })
            .collect();
        serde_json::json!({
            "session": self.name,
            "created_at": self.created_at,
            "variables": vars,
            "functions": funcs,
            "assumptions": self.assumptions,
            "history_count": self.history.len(),
            "last_ref": if self.history.is_empty() { Value::Null } else { Value::String(format!("Out[{}]", self.history.len())) },
        })
    }

    pub fn export_notebook_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("# QuantumMath Rust Kernel Notebook — `{}`\n\n", self.name));
        if !self.assumptions.is_empty() {
            out.push_str("## Assumptions\n");
            for (sym, props) in &self.assumptions {
                let ps: Vec<String> = props.iter().map(|(k, v)| format!("{k}={v}")).collect();
                out.push_str(&format!("- `{sym}`: {}\n", ps.join(", ")));
            }
            out.push('\n');
        }
        if !self.variables.is_empty() {
            out.push_str("## Variables\n");
            for (k, v) in &self.variables {
                out.push_str(&format!("- `{k} = {}`\n", to_pretty(v)));
            }
            out.push('\n');
        }
        if !self.functions.is_empty() {
            out.push_str("## Functions\n");
            for (k, uf) in &self.functions {
                out.push_str(&format!(
                    "- `{}({}) := {}`\n",
                    k,
                    uf.params.join(", "),
                    to_pretty(&uf.body)
                ));
            }
            out.push('\n');
        }
        out.push_str("## Transcript\n\n");
        for entry in &self.history {
            out.push_str(&format!("### In[{}] (`{}`)\n", entry.index, entry.tool));
            out.push_str(&format!("```\n{}\n```\n", entry.input));
            out.push_str(&format!("**Out[{}]** = `{}`\n", entry.index, entry.output));
            if let Some(ref ltx) = entry.latex {
                out.push_str(&format!("$$\n{ltx}\n$$\n"));
            }
            out.push('\n');
        }
        out
    }
}

/// Global thread-safe registry of Mathematica-style sessions with per-session locking.
pub struct SessionManager {
    sessions: RwLock<HashMap<String, Arc<RwLock<MathSession>>>>,
}

impl Default for SessionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionManager {
    pub fn new() -> Self {
        let mut map = HashMap::new();
        map.insert(
            "default".to_string(),
            Arc::new(RwLock::new(MathSession::new("default"))),
        );
        Self {
            sessions: RwLock::new(map),
        }
    }

    fn normalize_name(name: Option<&str>) -> String {
        let s = name.unwrap_or("default").trim();
        if s.is_empty() {
            "default".to_string()
        } else {
            s.to_string()
        }
    }

    fn get_or_create(&self, name: Option<&str>) -> Arc<RwLock<MathSession>> {
        let key = Self::normalize_name(name);
        {
            let guard = self.sessions.read();
            if let Some(s) = guard.get(&key) {
                return Arc::clone(s);
            }
        }
        let mut guard = self.sessions.write();
        Arc::clone(
            guard
                .entry(key.clone())
                .or_insert_with(|| Arc::new(RwLock::new(MathSession::new(key)))),
        )
    }

    pub fn with_session<R>(&self, name: Option<&str>, f: impl FnOnce(&MathSession) -> R) -> R {
        let session = self.get_or_create(name);
        let guard = session.read();
        f(&guard)
    }

    pub fn with_session_mut<R>(
        &self,
        name: Option<&str>,
        f: impl FnOnce(&mut MathSession) -> R,
    ) -> R {
        let session = self.get_or_create(name);
        let mut guard = session.write();
        f(&mut guard)
    }

    pub fn clear(&self, name: Option<&str>) {
        let key = Self::normalize_name(name);
        let session = self.get_or_create(Some(&key));
        let mut guard = session.write();
        *guard = MathSession::new(key);
    }

    pub fn list_sessions(&self) -> Vec<Value> {
        let entries: Vec<(String, Arc<RwLock<MathSession>>)> = {
            let guard = self.sessions.read();
            let mut list: Vec<(String, Arc<RwLock<MathSession>>)> = guard
                .iter()
                .map(|(k, v)| (k.clone(), Arc::clone(v)))
                .collect();
            list.sort_by(|a, b| a.0.cmp(&b.0));
            list
        };
        entries
            .into_iter()
            .map(|(_, arc)| {
                let s = arc.read();
                serde_json::json!({
                    "name": s.name,
                    "variables": s.variables.len(),
                    "functions": s.functions.len(),
                    "assumptions": s.assumptions.len(),
                    "history_count": s.history.len(),
                })
            })
            .collect()
    }
}
