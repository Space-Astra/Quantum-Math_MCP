//! QuantumMath Pure-Rust Mathematical Computation Kernel (`qmath-kernel`).
//!
//! Exposes a single thread-safe [`QuantumMathKernel`] facade that powers the native Rust MCP
//! server (`qmath-mcp`), CLI evaluator, and any downstream Rust embedding.

pub mod cas;
pub mod engines;
pub mod formal;
pub mod lean;
pub mod response;
pub mod safety;
pub mod session;
pub mod wolfram;

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use num_complex::Complex64;
use serde_json::{Value, json};

use crate::cas::calculus::{
    curl, definite_integrate, differentiate, differentiate_n, differentiate_with_steps, divergence,
    gradient, hessian, implicit_diff, integrate, jacobian, laplacian, limit,
    solve_ode_euler_cauchy, solve_ode_first_order_linear, solve_ode_second_order_const,
    solve_ode_separable, symbolic_product, symbolic_sum, taylor_series,
};
use crate::cas::expr::{Expr, format_f64_clean};
use crate::cas::format::{to_code, to_latex, to_pretty, to_wolfram};
use crate::cas::parser::parse_expr;
use crate::cas::simplify::{
    Poly, apart, cancel, collect, complete_square, expand, factor, full_simplify, log_combine,
    power_expand, simplify, step_by_step_simplify, together, trig_expand, trig_reduce,
    trig_simplify,
};
use crate::cas::solve::{
    numeric_roots_scan, solve_equation, solve_inequality, solve_linear_congruence,
    solve_linear_diophantine, solve_system,
};
use crate::engines::{
    abstract_algebra, bayesian_causal, bio_chem_math, calculus_num, computational_geometry,
    crypto_lattice, deep_learning, financial_actuarial, game_information, geometry, graphs, linalg,
    logic, ml_math, nn_verify, number_theory, operations_research, optimization, pde_dynamical,
    physics_engineering, plotting, precision, quantum, rl_ai, signal_control, stats,
    stochastic_processes, tensor_diffgeom, units,
};
use crate::response::KernelResponse;
use crate::safety::{MathError, MathResult};
use crate::session::{SessionManager, UserFunction, VALID_ASSUMPTIONS};
use crate::wolfram::eval::eval_wolfram_query;

pub const KERNEL_VERSION: &str = env!("CARGO_PKG_VERSION");

static DEFAULT_TOOL_TIMEOUT_MS: OnceLock<u64> = OnceLock::new();

/// Central thread-safe Rust Mathematical Computation Kernel.
pub struct QuantumMathKernel {
    pub sessions: SessionManager,
    pub lean: lean::LeanProverManager,
}

impl Default for QuantumMathKernel {
    fn default() -> Self {
        Self::new()
    }
}

impl QuantumMathKernel {
    pub fn new() -> Self {
        Self {
            sessions: SessionManager::new(),
            lean: lean::LeanProverManager::new(),
        }
    }

    fn parse_with_session(&self, raw: &str, session_name: Option<&str>) -> MathResult<Expr> {
        let parsed = parse_expr(raw)?;
        Ok(self.sessions.with_session(session_name, |s| s.apply_env(&parsed)))
    }

    /// Unified tool dispatcher: routes all 40 QuantumMath MCP tools to the Rust kernel!
    pub fn dispatch(&self, tool: &str, args: &Value) -> KernelResponse {
        let start = Instant::now();
        let default_timeout_ms = *DEFAULT_TOOL_TIMEOUT_MS.get_or_init(|| {
            std::env::var("QMATH_TOOL_TIMEOUT_MS")
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(15_000)
                .clamp(10, 120_000)
        });
        let timeout_ms = args["timeout_ms"]
            .as_u64()
            .unwrap_or(default_timeout_ms)
            .clamp(10, 120_000);
        let _deadline_guard = crate::safety::enter_deadline(Duration::from_millis(timeout_ms));
        let res = match tool {
            "wolfram_eval" => {
                let expr = match args["expression"].as_str() {
                    Some(s) => s,
                    None => return KernelResponse::err("wolfram", "eval", "Missing required string parameter 'expression'."),
                };
                let sname = args["session"].as_str();
                let include_pods = args["include_pods"].as_bool().unwrap_or(true);
                let digits = args["digits"].as_u64().unwrap_or(30) as usize;
                return self.sessions.with_session_mut(sname, |s| {
                    eval_wolfram_query(expr, s, include_pods, digits)
                });
            }
            "session_manage" => self.tool_session(args, start),
            "algebra_transform" => self.tool_algebra(args, start),
            "equation_solve" => self.tool_equations(args, start),
            "calculus_diff" => self.tool_diff(args, start),
            "calculus_integrate" => self.tool_integrate(args, start),
            "calculus_limits_series" => self.tool_limits_series(args, start),
            "diff_equations" => self.tool_diff_equations(args, start),
            "linear_algebra" => self.wrap_engine("linear_algebra", args, start, linalg::dispatch_linalg),
            "precision_special" => self.tool_precision(args, start),
            "number_theory" => self.wrap_engine("number_theory", args, start, number_theory::dispatch_number_theory),
            "discrete_graph" => self.wrap_engine("discrete_graph", args, start, graphs::dispatch_graph),
            "probability_stats" => self.wrap_engine("probability_stats", args, start, stats::dispatch_stats),
            "optimization_numeric" => self.wrap_engine("optimization_numeric", args, start, optimization::dispatch_optimization),
            "logic_theorem_prover" => self.wrap_engine("logic_theorem_prover", args, start, logic::dispatch_logic),
            "quantum_math" => self.wrap_engine("quantum_math", args, start, quantum::dispatch_quantum),
            "geometry_coords" => self.wrap_engine("geometry_coords", args, start, geometry::dispatch_geometry),
            "units_constants" => self.wrap_engine("units_constants", args, start, units::dispatch_units),
            "math_plot" => self.tool_plot(args, start),
            "formula_convert" => self.tool_converter(args, start),
            "formal_verify" => self.wrap_engine("formal_verify", args, start, formal::dispatch_formal),
            "math_verify" => self.wrap_engine("math_verify", args, start, |op, p| {
                match op.to_lowercase().as_str() {
                    "verify_equivalence" | "equiv" => formal::verify_math::run_verify_equivalence(p),
                    "verify_integral" | "integral" => formal::verify_math::run_verify_integral(p),
                    "verify_ode" | "ode" => formal::verify_math::run_verify_ode(p),
                    "verify_eigen" | "eigen" => formal::verify_math::run_verify_eigen(p),
                    "verify_calc_chain" | "calc" | "chain" => formal::proof_checker::check_calc_proof(p),
                    "smt_euf" | "euf" | "congruence_closure" => formal::smt_euf::run_smt_euf(p),
                    "lean_auto_prove" | "auto_prove" => self.lean.dispatch("auto_prove", p),
                    other => Err(MathError::Unsupported(format!(
                        "Unknown math_verify operation '{other}'. Supported: verify_equivalence, verify_integral, verify_ode, verify_eigen, verify_calc_chain, smt_euf, lean_auto_prove."
                    ))),
                }
            }),
            "lean_prove" => self.wrap_engine("lean_prove", args, start, |op, p| self.lean.dispatch(op, p)),
            "abstract_algebra" => self.wrap_engine("abstract_algebra", args, start, abstract_algebra::dispatch_abstract_algebra),
            "tensor_diffgeom" => self.wrap_engine("tensor_diffgeom", args, start, tensor_diffgeom::dispatch_tensor_diffgeom),
            "game_information" => self.wrap_engine("game_information", args, start, game_information::dispatch_game_info),
            "signal_control" => self.wrap_engine("signal_control", args, start, signal_control::dispatch_signal_control),
            "pde_dynamical" => self.wrap_engine("pde_dynamical", args, start, pde_dynamical::dispatch_pde_dynamical),
            "financial_actuarial" => self.wrap_engine("financial_actuarial", args, start, financial_actuarial::dispatch_financial),
            "crypto_lattice" => self.wrap_engine("crypto_lattice", args, start, crypto_lattice::dispatch_crypto),
            "stochastic_processes" => self.wrap_engine("stochastic_processes", args, start, stochastic_processes::dispatch_stochastic),
            "ml_math" => self.wrap_engine("ml_math", args, start, ml_math::dispatch_ml_math),
            "operations_research" => self.wrap_engine("operations_research", args, start, operations_research::dispatch_or),
            "computational_geometry" => self.wrap_engine("computational_geometry", args, start, computational_geometry::dispatch_comp_geom),
            "physics_engineering" => self.wrap_engine("physics_engineering", args, start, physics_engineering::dispatch_physics_eng),
            "bio_chem_math" => self.wrap_engine("bio_chem_math", args, start, bio_chem_math::dispatch_bio_chem),
            "deep_learning_math" => self.wrap_engine("deep_learning_math", args, start, deep_learning::dispatch_deep_learning),
            "rl_control_ai" => self.wrap_engine("rl_control_ai", args, start, rl_ai::dispatch_rl_ai),
            "bayesian_causal_ai" => self.wrap_engine("bayesian_causal_ai", args, start, bayesian_causal::dispatch_bayesian_causal),
            "nn_verify" => self.wrap_engine("nn_verify", args, start, nn_verify::dispatch_nn_verify),
            other => Err(MathError::Unsupported(format!("Unknown tool '{other}'."))),
        };

        match res {
            Ok(resp) => resp.with_elapsed(start),
            Err(e) => KernelResponse::err(tool, args["operation"].as_str().unwrap_or("unknown"), e.to_string())
                .with_elapsed(start),
        }
    }

    fn wrap_engine(
        &self,
        engine: &str,
        args: &Value,
        start: Instant,
        f: impl FnOnce(&str, &Value) -> MathResult<Value>,
    ) -> MathResult<KernelResponse> {
        let op = args["operation"]
            .as_str()
            .ok_or_else(|| MathError::Parse(format!("Missing required parameter 'operation' for {engine}.")))?;
        let data = f(op, args)?;
        Ok(KernelResponse::ok(engine, op, data).with_elapsed(start))
    }

    fn tool_session(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().unwrap_or("inspect");
        let sname = args["session"].as_str();
        match op {
            "define_var" => {
                let name = args["name"].as_str().ok_or_else(|| MathError::Parse("Provide 'name'.".into()))?;
                let val_s = args["value"].as_str().ok_or_else(|| MathError::Parse("Provide 'value' expression.".into()))?;
                let expr = simplify(&self.parse_with_session(val_s, sname)?);
                let out = self.sessions.with_session_mut(sname, |s| {
                    s.variables.insert(name.to_string(), expr.clone());
                    s.record("session_manage", format!("{name} = {val_s}"), to_pretty(&expr), Some(expr.clone()))
                });
                Ok(KernelResponse::ok("session", op, json!({ "variable": name, "value": to_pretty(&expr), "latex": to_latex(&expr) }))
                    .with_session_ref(out)
                    .with_elapsed(start))
            }
            "define_func" => {
                let name = args["name"].as_str().ok_or_else(|| MathError::Parse("Provide function 'name'.".into()))?;
                let params: Vec<String> = args["params"]
                    .as_array()
                    .ok_or_else(|| MathError::Parse("Provide 'params' array e.g. [\"x\"].".into()))?
                    .iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect();
                let body_s = args["body"].as_str().ok_or_else(|| MathError::Parse("Provide 'body' expression.".into()))?;
                let body = parse_expr(body_s)?;
                self.sessions.with_session_mut(sname, |s| {
                    s.functions.insert(name.to_string(), UserFunction { params: params.clone(), body: body.clone() });
                });
                Ok(KernelResponse::ok("session", op, json!({
                    "defined": format!("{name}({}) := {}", params.join(", "), to_pretty(&body)),
                    "latex": to_latex(&body),
                })).with_elapsed(start))
            }
            "set_assumptions" => {
                let sym = args["symbol"].as_str().ok_or_else(|| MathError::Parse("Provide 'symbol'.".into()))?;
                let props = args["assumptions"]
                    .as_object()
                    .ok_or_else(|| MathError::Parse("Provide 'assumptions' object e.g. {\"real\": true, \"positive\": true}.".into()))?;
                let mut valid_map = std::collections::BTreeMap::new();
                for (k, v) in props {
                    if !VALID_ASSUMPTIONS.contains(&k.as_str()) {
                        return Err(MathError::Parse(format!("Invalid assumption '{k}'. Valid: {VALID_ASSUMPTIONS:?}")));
                    }
                    valid_map.insert(k.clone(), v.as_bool().unwrap_or(true));
                }
                self.sessions.with_session_mut(sname, |s| {
                    s.assumptions.entry(sym.to_string()).or_default().extend(valid_map.clone());
                });
                Ok(KernelResponse::ok("session", op, json!({ "symbol": sym, "assumptions": valid_map })).with_elapsed(start))
            }
            "inspect" => {
                let info = self.sessions.with_session(sname, |s| s.inspect_json());
                Ok(KernelResponse::ok("session", op, info).with_elapsed(start))
            }
            "history" => {
                let limit = args["limit"].as_u64().unwrap_or(20) as usize;
                let hist = self.sessions.with_session(sname, |s| {
                    let start_i = s.history.len().saturating_sub(limit);
                    s.history[start_i..].to_vec()
                });
                Ok(KernelResponse::ok("session", op, json!({ "entries": hist })).with_elapsed(start))
            }
            "clear" => {
                self.sessions.clear(sname);
                Ok(KernelResponse::ok("session", op, json!({ "cleared": sname.unwrap_or("default") })).with_elapsed(start))
            }
            "delete_var" => {
                let name = args["name"].as_str().ok_or_else(|| MathError::Parse("Provide 'name'.".into()))?;
                let removed = self.sessions.with_session_mut(sname, |s| {
                    s.variables.remove(name).is_some() || s.functions.remove(name).is_some()
                });
                Ok(KernelResponse::ok("session", op, json!({ "deleted": name, "existed": removed })).with_elapsed(start))
            }
            "list_sessions" => {
                Ok(KernelResponse::ok("session", op, json!({ "sessions": self.sessions.list_sessions() })).with_elapsed(start))
            }
            "export_notebook" => {
                let md = self.sessions.with_session(sname, |s| s.export_notebook_markdown());
                Ok(KernelResponse::ok("session", op, json!({ "markdown": md })).with_elapsed(start))
            }
            _ => Err(MathError::Unsupported(format!("Unknown session_manage operation '{op}'."))),
        }
    }

    fn tool_algebra(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().ok_or_else(|| MathError::Parse("Missing 'operation'.".into()))?;
        let sname = args["session"].as_str();
        let expr_s = args["expression"].as_str().ok_or_else(|| MathError::Parse("Missing 'expression'.".into()))?;
        let expr = self.parse_with_session(expr_s, sname)?;
        let var_hint = args["variable"].as_str();

        let (res_expr, steps) = match op.to_lowercase().as_str() {
            "simplify" => (cancel(&simplify(&expr), var_hint), vec![]),
            "full_simplify" => (full_simplify(&expr), vec![]),
            "step_by_step_simplify" => step_by_step_simplify(&expr),
            "expand" => (expand(&expr), vec![]),
            "trig_expand" => (trig_expand(&expr), vec![]),
            "trig_simplify" => (trig_simplify(&expr), vec![]),
            "trig_reduce" => (trig_reduce(&expr), vec![]),
            "log_combine" => (log_combine(&expr), vec![]),
            "power_expand" => (power_expand(&expr), vec![]),
            "factor" => (factor(&expr, var_hint), vec![]),
            "cancel" => (cancel(&expr, var_hint), vec![]),
            "together" => (together(&expr), vec![]),
            "apart" => {
                let var = var_hint.map(String::from).or_else(|| expr.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                (apart(&expr, &var)?, vec![])
            }
            "collect" => {
                let var = var_hint.map(String::from).or_else(|| expr.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                (collect(&expr, &var), vec![])
            }
            "complete_square" => {
                let var = var_hint.map(String::from).or_else(|| expr.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                complete_square(&expr, &var)?
            }
            "substitute" => {
                let subs_obj = args["substitutions"]
                    .as_object()
                    .ok_or_else(|| MathError::Parse("Provide 'substitutions' object e.g. {\"x\": \"2\"}.".into()))?;
                let mut map = HashMap::new();
                for (k, v) in subs_obj {
                    let vs = v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
                    map.insert(k.clone(), self.parse_with_session(&vs, sname)?);
                }
                (simplify(&expr.substitute(&map)), vec![])
            }
            "polynomial_div" => {
                let div_s = args["divisor"].as_str().ok_or_else(|| MathError::Parse("Provide 'divisor'.".into()))?;
                let div_e = self.parse_with_session(div_s, sname)?;
                let var = var_hint.map(String::from).or_else(|| expr.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                let p1 = Poly::from_expr(&expr, &var).ok_or_else(|| MathError::Domain("Dividend is not a rational polynomial.".into()))?;
                let p2 = Poly::from_expr(&div_e, &var).ok_or_else(|| MathError::Domain("Divisor is not a rational polynomial.".into()))?;
                let (q, r) = p1.div_rem(&p2)?;
                let qe = q.to_expr(&var);
                let re = r.to_expr(&var);
                return Ok(KernelResponse::ok("algebra", op, json!({
                    "quotient": to_pretty(&qe),
                    "remainder": to_pretty(&re),
                    "quotient_latex": to_latex(&qe),
                    "remainder_latex": to_latex(&re),
                })).with_input(expr_s).with_elapsed(start));
            }
            "polynomial_gcd" => {
                let b_s = args["other"].as_str().ok_or_else(|| MathError::Parse("Provide 'other' polynomial.".into()))?;
                let b_e = self.parse_with_session(b_s, sname)?;
                let var = var_hint.map(String::from).or_else(|| expr.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                let p1 = Poly::from_expr(&expr, &var).ok_or_else(|| MathError::Domain("First arg is not a rational polynomial.".into()))?;
                let p2 = Poly::from_expr(&b_e, &var).ok_or_else(|| MathError::Domain("Second arg is not a rational polynomial.".into()))?;
                (p1.gcd(&p2).to_expr(&var), vec![])
            }
            _ => return Err(MathError::Unsupported(format!("Unknown algebra_transform operation '{op}'."))),
        };

        let pretty = to_pretty(&res_expr);
        let mut resp = KernelResponse::ok("algebra", op, pretty.as_str())
            .with_input(expr_s)
            .with_exact(pretty.as_str())
            .with_latex(to_latex(&res_expr))
            .with_wolfram(to_wolfram(&res_expr))
            .with_steps(steps)
            .with_elapsed(start);
        if let Some(a) = res_expr.try_approx_string() {
            resp = resp.with_approx(a);
        }
        Ok(resp)
    }

    fn tool_equations(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().unwrap_or("solve");
        let sname = args["session"].as_str();
        match op.to_lowercase().as_str() {
            "solve" | "step_by_step_solve" => {
                let eq_s = args["equation"].as_str().or_else(|| args["expression"].as_str()).ok_or_else(|| MathError::Parse("Provide 'equation'.".into()))?;
                let eq = self.parse_with_session(eq_s, sname)?;
                let var = args["variable"].as_str().map(String::from).or_else(|| eq.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                let (sols, steps) = solve_equation(&eq, &var)?;
                let all_exact = sols.iter().all(Expr::is_exact);
                let list: Vec<Value> = sols.iter().map(|s| {
                    let exact_flag = s.is_exact();
                    let pretty = to_pretty(s);
                    json!({
                        "is_exact": exact_flag,
                        "exact": if exact_flag { json!(pretty) } else { Value::Null },
                        "approx": if exact_flag { json!(s.try_approx_string()) } else { json!(pretty) },
                        "latex": to_latex(s),
                        "wolfram": to_wolfram(s),
                    })
                }).collect();
                let mut resp = KernelResponse::ok("equations", op, json!({ "variable": var, "all_exact": all_exact, "solutions": list }))
                    .with_input(eq_s)
                    .with_steps(steps)
                    .with_elapsed(start);
                if !all_exact {
                    resp = resp.with_warning("Contains numerical root approximations (exact = null, is_exact = false).");
                }
                Ok(resp)
            }
            "solve_system" => {
                let eq_arr = args["equations"].as_array().ok_or_else(|| MathError::Parse("Provide 'equations' string array.".into()))?;
                let eqs: Vec<Expr> = eq_arr.iter().map(|v| self.parse_with_session(v.as_str().unwrap_or(""), sname)).collect::<MathResult<_>>()?;
                let vars: Vec<String> = args["variables"]
                    .as_array()
                    .ok_or_else(|| MathError::Parse("Provide 'variables' string array.".into()))?
                    .iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect();
                let guess: Option<Vec<f64>> = args["initial_guess"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_f64).collect());
                let (sols, steps) = solve_system(&eqs, &vars, guess.as_deref())?;
                let all_exact = sols.values().all(Expr::is_exact);
                let formatted: HashMap<String, Value> = sols.into_iter().map(|(k, v)| {
                    let exact_flag = v.is_exact();
                    let pretty = to_pretty(&v);
                    (k, json!({
                        "is_exact": exact_flag,
                        "exact": if exact_flag { json!(pretty) } else { Value::Null },
                        "approx": if exact_flag { json!(v.try_approx_string()) } else { json!(pretty) },
                        "latex": to_latex(&v),
                    }))
                }).collect();
                let mut resp = KernelResponse::ok("equations", op, json!({ "all_exact": all_exact, "solution": formatted }))
                    .with_steps(steps)
                    .with_elapsed(start);
                if !all_exact {
                    resp = resp.with_warning("Contains numerical root approximations (exact = null, is_exact = false).");
                }
                Ok(resp)
            }
            "nsolve" => {
                let eq_s = args["equation"].as_str().or_else(|| args["expression"].as_str()).ok_or_else(|| MathError::Parse("Provide 'equation'.".into()))?;
                let raw = self.parse_with_session(eq_s, sname)?;
                let expr = match raw { Expr::Rel(_, l, r) => simplify(&Expr::sub(*l, *r)), other => other };
                let var = args["variable"].as_str().map(String::from).or_else(|| expr.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                let lo = args["lower"].as_f64().unwrap_or(-100.0);
                let hi = args["upper"].as_f64().unwrap_or(100.0);
                let roots = numeric_roots_scan(&expr, &var, lo, hi, 4000);
                Ok(KernelResponse::ok("equations", op, json!({ "variable": var, "interval": [lo, hi], "roots": roots })).with_input(eq_s).with_elapsed(start))
            }
            "inequality" => {
                let eq_s = args["equation"].as_str().or_else(|| args["expression"].as_str()).ok_or_else(|| MathError::Parse("Provide inequality 'expression'.".into()))?;
                let rel = self.parse_with_session(eq_s, sname)?;
                let var = args["variable"].as_str().map(String::from).or_else(|| rel.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                let (interval, steps) = solve_inequality(&rel, &var)?;
                Ok(KernelResponse::ok("equations", op, json!({ "variable": var, "solution_set": interval })).with_input(eq_s).with_steps(steps).with_elapsed(start))
            }
            "diophantine" => {
                let a = number_theory::parse_bigint(&args["a"])?;
                let b = number_theory::parse_bigint(&args["b"])?;
                let c = number_theory::parse_bigint(&args["c"])?;
                Ok(KernelResponse::ok("equations", op, solve_linear_diophantine(&a, &b, &c)?).with_elapsed(start))
            }
            "modular_solve" => {
                let a = number_theory::parse_bigint(&args["a"])?;
                let b = number_theory::parse_bigint(&args["b"])?;
                let m = number_theory::parse_bigint(&args["modulus"])?;
                Ok(KernelResponse::ok("equations", op, solve_linear_congruence(&a, &b, &m)?).with_elapsed(start))
            }
            _ => Err(MathError::Unsupported(format!("Unknown equation_solve operation '{op}'."))),
        }
    }

    fn tool_diff(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().unwrap_or("derivative");
        let sname = args["session"].as_str();
        match op.to_lowercase().as_str() {
            "derivative" => {
                let expr_s = args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?;
                let e = self.parse_with_session(expr_s, sname)?;
                let var = args["variable"].as_str().map(String::from).or_else(|| e.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                let order = args["order"].as_u64().unwrap_or(1) as usize;
                let (d, steps) = if order == 1 && args["show_steps"].as_bool().unwrap_or(true) {
                    differentiate_with_steps(&e, &var)?
                } else {
                    (differentiate_n(&e, &var, order)?, vec![])
                };
                let mut resp = KernelResponse::ok("calculus_diff", op, to_pretty(&d))
                    .with_input(expr_s)
                    .with_exact(to_pretty(&d))
                    .with_latex(to_latex(&d))
                    .with_wolfram(to_wolfram(&d))
                    .with_steps(steps)
                    .with_elapsed(start);
                if let Some(at_v) = args["evaluate_at"].as_f64()
                    && let Ok(val) = d.eval_at(&var, at_v)
                {
                    resp = resp.with_extra("evaluated_at", json!({ "point": at_v, "value": val }));
                }
                Ok(resp)
            }
            "implicit_diff" => {
                let eq_s = args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide implicit equation 'expression'.".into()))?;
                let eq = self.parse_with_session(eq_s, sname)?;
                let x = args["x_var"].as_str().unwrap_or("x");
                let y = args["y_var"].as_str().unwrap_or("y");
                let dydx = implicit_diff(&eq, x, y)?;
                Ok(KernelResponse::ok("calculus_diff", op, to_pretty(&dydx))
                    .with_latex(to_latex(&dydx))
                    .with_wolfram(to_wolfram(&dydx))
                    .with_elapsed(start))
            }
            "gradient" | "hessian" | "laplacian" => {
                let expr_s = args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?;
                let e = self.parse_with_session(expr_s, sname)?;
                let vars: Vec<String> = args["variables"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                    .unwrap_or_else(|| e.free_symbols().into_iter().collect());
                match op.to_lowercase().as_str() {
                    "gradient" => {
                        let g = gradient(&e, &vars)?;
                        let list = Expr::List(g);
                        Ok(KernelResponse::ok("calculus_diff", op, to_pretty(&list)).with_latex(to_latex(&list)).with_wolfram(to_wolfram(&list)).with_elapsed(start))
                    }
                    "hessian" => {
                        let h = hessian(&e, &vars)?;
                        let mat = Expr::Matrix(h);
                        Ok(KernelResponse::ok("calculus_diff", op, to_pretty(&mat)).with_latex(to_latex(&mat)).with_wolfram(to_wolfram(&mat)).with_elapsed(start))
                    }
                    _ => {
                        let lap = laplacian(&e, &vars)?;
                        Ok(KernelResponse::ok("calculus_diff", op, to_pretty(&lap)).with_latex(to_latex(&lap)).with_wolfram(to_wolfram(&lap)).with_elapsed(start))
                    }
                }
            }
            "jacobian" | "divergence" | "curl" => {
                let f_arr = args["expressions"].as_array().ok_or_else(|| MathError::Parse("Provide 'expressions' array.".into()))?;
                let fs: Vec<Expr> = f_arr.iter().map(|v| self.parse_with_session(v.as_str().unwrap_or(""), sname)).collect::<MathResult<_>>()?;
                let vars: Vec<String> = args["variables"]
                    .as_array()
                    .ok_or_else(|| MathError::Parse("Provide 'variables' array.".into()))?
                    .iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect();
                match op.to_lowercase().as_str() {
                    "jacobian" => {
                        let j = Expr::Matrix(jacobian(&fs, &vars)?);
                        Ok(KernelResponse::ok("calculus_diff", op, to_pretty(&j)).with_latex(to_latex(&j)).with_elapsed(start))
                    }
                    "divergence" => {
                        let d = divergence(&fs, &vars)?;
                        Ok(KernelResponse::ok("calculus_diff", op, to_pretty(&d)).with_latex(to_latex(&d)).with_elapsed(start))
                    }
                    _ => {
                        let c = Expr::List(curl(&fs, &vars)?);
                        Ok(KernelResponse::ok("calculus_diff", op, to_pretty(&c)).with_latex(to_latex(&c)).with_elapsed(start))
                    }
                }
            }
            "critical_points" => {
                let expr_s = args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?;
                let e = self.parse_with_session(expr_s, sname)?;
                let var = args["variable"].as_str().map(String::from).or_else(|| e.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
                let d1 = differentiate(&e, &var)?;
                let d2 = differentiate(&d1, &var)?;
                let (pts, _) = solve_equation(&d1, &var)?;
                let classified: Vec<Value> = pts.iter().map(|p| {
                    let yv = simplify(&e.subs_one(&var, p));
                    let d2v = simplify(&d2.subs_one(&var, p));
                    let kind = match d2v.eval_f64(&HashMap::new()) {
                        Ok(v) if v > 1e-12 => "local_minimum",
                        Ok(v) if v < -1e-12 => "local_maximum",
                        Ok(_) => "inflection_or_flat",
                        Err(_) => "symbolic_or_complex",
                    };
                    json!({ "point": to_pretty(p), "value": to_pretty(&yv), "second_derivative": to_pretty(&d2v), "classification": kind })
                }).collect();
                Ok(KernelResponse::ok("calculus_diff", op, json!({
                    "first_derivative": to_pretty(&d1),
                    "second_derivative": to_pretty(&d2),
                    "critical_points": classified,
                })).with_elapsed(start))
            }
            _ => Err(MathError::Unsupported(format!("Unknown calculus_diff operation '{op}'."))),
        }
    }

    fn tool_integrate(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().unwrap_or("indefinite");
        let sname = args["session"].as_str();
        let expr_s = args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?;
        let e = self.parse_with_session(expr_s, sname)?;
        let var = args["variable"].as_str().map(String::from).or_else(|| e.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());

        match op.to_lowercase().as_str() {
            "indefinite" => {
                let anti = integrate(&e, &var)?;
                Ok(KernelResponse::ok("calculus_integrate", op, format!("{} + C", to_pretty(&anti)))
                    .with_exact(to_pretty(&anti))
                    .with_latex(format!("{} + C", to_latex(&anti)))
                    .with_wolfram(to_wolfram(&anti))
                    .with_elapsed(start))
            }
            "definite" | "improper" => {
                let lo_s = args["lower"].as_str().map(String::from).unwrap_or_else(|| args["lower"].to_string());
                let hi_s = args["upper"].as_str().map(String::from).unwrap_or_else(|| args["upper"].to_string());
                let lo = self.parse_with_session(&lo_s, sname)?;
                let hi = self.parse_with_session(&hi_s, sname)?;
                match definite_integrate(&e, &var, &lo, &hi) {
                    Ok(val) => {
                        let mut resp = KernelResponse::ok("calculus_integrate", op, to_pretty(&val))
                            .with_exact(to_pretty(&val))
                            .with_latex(to_latex(&val))
                            .with_wolfram(to_wolfram(&val))
                            .with_elapsed(start);
                        if let Some(a) = val.try_approx_string() {
                            resp = resp.with_approx(a);
                        }
                        Ok(resp)
                    }
                    Err(_) => {
                        // Graceful numeric Gauss-Kronrod fallback!
                        let a = lo.eval_f64(&HashMap::new())?;
                        let b = hi.eval_f64(&HashMap::new())?;
                        let (v, err) = calculus_num::quad_adaptive(&|x| e.eval_at(&var, x), a, b, 1e-11)?;
                        Ok(KernelResponse::ok("calculus_integrate", op, json!({ "numeric_value": v, "error_estimate": err }))
                            .with_approx(format_f64_clean(v))
                            .with_warning("No closed-form antiderivative found; evaluated numerically via adaptive 15-point Gauss-Kronrod quadrature.")
                            .with_elapsed(start))
                    }
                }
            }
            "numeric" => {
                let lo_s = args["lower"].as_str().map(String::from).unwrap_or_else(|| args["lower"].to_string());
                let hi_s = args["upper"].as_str().map(String::from).unwrap_or_else(|| args["upper"].to_string());
                let a = self.parse_with_session(&lo_s, sname)?.eval_f64(&HashMap::new())?;
                let b = self.parse_with_session(&hi_s, sname)?.eval_f64(&HashMap::new())?;
                let tol = args["tolerance"].as_f64().unwrap_or(1e-11);
                let (v, err) = calculus_num::quad_adaptive(&|x| e.eval_at(&var, x), a, b, tol)?;
                Ok(KernelResponse::ok("calculus_integrate", op, json!({ "value": v, "formatted": format_f64_clean(v), "error_estimate": err })).with_elapsed(start))
            }
            "multiple_2d" => {
                let x_var = args["x_var"].as_str().unwrap_or("x");
                let y_var = args["y_var"].as_str().unwrap_or("y");
                let x_lo = args["x_lower"].as_f64().ok_or_else(|| MathError::Parse("Provide x_lower.".into()))?;
                let x_hi = args["x_upper"].as_f64().ok_or_else(|| MathError::Parse("Provide x_upper.".into()))?;
                let y_lo = args["y_lower"].as_f64().ok_or_else(|| MathError::Parse("Provide y_lower.".into()))?;
                let y_hi = args["y_upper"].as_f64().ok_or_else(|| MathError::Parse("Provide y_upper.".into()))?;
                let (v, err) = calculus_num::quad_2d(&e, x_var, (x_lo, x_hi), y_var, (y_lo, y_hi), 1e-8)?;
                Ok(KernelResponse::ok("calculus_integrate", op, json!({ "value": v, "error_estimate": err })).with_elapsed(start))
            }
            "monte_carlo" => {
                let b_arr = args["bounds"].as_array().ok_or_else(|| MathError::Parse("Provide 'bounds' as [[\"x\", 0, 1], ...].".into()))?;
                let mut bounds = Vec::new();
                for item in b_arr {
                    let arr = item.as_array().ok_or_else(|| MathError::Parse("Each bound must be [var, lo, hi].".into()))?;
                    if arr.len() < 3 {
                        return Err(MathError::Parse("Each bound must be [var, lo, hi].".into()));
                    }
                    let var_name = arr[0]
                        .as_str()
                        .ok_or_else(|| MathError::Parse("Bound variable name must be a string.".into()))?;
                    let lo = arr[1]
                        .as_f64()
                        .ok_or_else(|| MathError::Parse("Bound lower limit must be a number.".into()))?;
                    let hi = arr[2]
                        .as_f64()
                        .ok_or_else(|| MathError::Parse("Bound upper limit must be a number.".into()))?;
                    bounds.push((var_name.to_string(), lo, hi));
                }
                let samples = args["samples"].as_u64().unwrap_or(50_000) as usize;
                let seed = args["seed"].as_u64().unwrap_or(42);
                Ok(KernelResponse::ok("calculus_integrate", op, calculus_num::monte_carlo_integrate(&e, &bounds, samples, seed)?).with_elapsed(start))
            }
            _ => Err(MathError::Unsupported(format!("Unknown calculus_integrate operation '{op}'."))),
        }
    }

    fn tool_limits_series(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().ok_or_else(|| MathError::Parse("Provide 'operation'.".into()))?;
        let sname = args["session"].as_str();
        let expr_s = args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?;
        let e = self.parse_with_session(expr_s, sname)?;
        let var = args["variable"].as_str().map(String::from).or_else(|| e.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());

        let res = match op.to_lowercase().as_str() {
            "limit" => {
                let pt_s = args["point"].as_str().map(String::from).unwrap_or_else(|| args["point"].to_string());
                let pt = self.parse_with_session(&pt_s, sname)?;
                let dir = match args["direction"].as_str().unwrap_or("both") {
                    "+" | "right" | "above" => 1,
                    "-" | "left" | "below" => -1,
                    _ => 0,
                };
                limit(&e, &var, &pt, dir)?
            }
            "taylor_series" | "series" => {
                let pt_s = args["point"].as_str().map(String::from).unwrap_or_else(|| if args["point"].is_null() { "0".into() } else { args["point"].to_string() });
                let pt = self.parse_with_session(&pt_s, sname)?;
                let order = args["order"].as_u64().unwrap_or(6) as usize;
                taylor_series(&e, &var, &pt, order)?
            }
            "summation" | "sum" => {
                let lo_s = args["lower"].as_str().map(String::from).unwrap_or_else(|| args["lower"].to_string());
                let hi_s = args["upper"].as_str().map(String::from).unwrap_or_else(|| args["upper"].to_string());
                symbolic_sum(&e, &var, &self.parse_with_session(&lo_s, sname)?, &self.parse_with_session(&hi_s, sname)?)?
            }
            "product" => {
                let lo_s = args["lower"].as_str().map(String::from).unwrap_or_else(|| args["lower"].to_string());
                let hi_s = args["upper"].as_str().map(String::from).unwrap_or_else(|| args["upper"].to_string());
                symbolic_product(&e, &var, &self.parse_with_session(&lo_s, sname)?, &self.parse_with_session(&hi_s, sname)?)?
            }
            _ => return Err(MathError::Unsupported(format!("Unknown calculus_limits_series operation '{op}'."))),
        };
        let mut resp = KernelResponse::ok("calculus_limits_series", op, to_pretty(&res))
            .with_exact(to_pretty(&res))
            .with_latex(to_latex(&res))
            .with_wolfram(to_wolfram(&res))
            .with_elapsed(start);
        if let Some(a) = res.try_approx_string() {
            resp = resp.with_approx(a);
        }
        Ok(resp)
    }

    fn tool_diff_equations(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().ok_or_else(|| MathError::Parse("Provide 'operation'.".into()))?;
        let sname = args["session"].as_str();
        match op.to_lowercase().as_str() {
            "ode_first_order_linear" => {
                // y' + P(x)*y = Q(x)
                let p = self.parse_with_session(args["p_expr"].as_str().unwrap_or("0"), sname)?;
                let q = self.parse_with_session(args["q_expr"].as_str().unwrap_or("0"), sname)?;
                let var = args["variable"].as_str().unwrap_or("x");
                let ic_owned = if !args["x0"].is_null() && !args["y0"].is_null() {
                    let x0s = args["x0"].as_str().map(String::from).unwrap_or_else(|| args["x0"].to_string());
                    let y0s = args["y0"].as_str().map(String::from).unwrap_or_else(|| args["y0"].to_string());
                    Some((self.parse_with_session(&x0s, sname)?, self.parse_with_session(&y0s, sname)?))
                } else {
                    None
                };
                let ic_ref = ic_owned.as_ref().map(|(a, b)| (a, b));
                let (sol, steps) = solve_ode_first_order_linear(&p, &q, var, ic_ref)?;
                Ok(KernelResponse::ok("diff_equations", op, to_pretty(&sol))
                    .with_latex(to_latex(&sol))
                    .with_wolfram(to_wolfram(&sol))
                    .with_steps(steps)
                    .with_elapsed(start))
            }
            "ode_second_order_const" => {
                let a = self.parse_with_session(&args["a"].as_str().map(String::from).unwrap_or_else(|| args["a"].to_string()), sname)?;
                let b = self.parse_with_session(&args["b"].as_str().map(String::from).unwrap_or_else(|| args["b"].to_string()), sname)?;
                let c = self.parse_with_session(&args["c"].as_str().map(String::from).unwrap_or_else(|| args["c"].to_string()), sname)?;
                let g = args["forcing"].as_str().map(|s| self.parse_with_session(s, sname)).transpose()?;
                let var = args["variable"].as_str().unwrap_or("x");
                let ic_owned = if !args["x0"].is_null() && !args["y0"].is_null() && !args["dy0"].is_null() {
                    let x0 = self.parse_with_session(&args["x0"].as_str().map(String::from).unwrap_or_else(|| args["x0"].to_string()), sname)?;
                    let y0 = self.parse_with_session(&args["y0"].as_str().map(String::from).unwrap_or_else(|| args["y0"].to_string()), sname)?;
                    let dy0 = self.parse_with_session(&args["dy0"].as_str().map(String::from).unwrap_or_else(|| args["dy0"].to_string()), sname)?;
                    Some((x0, y0, dy0))
                } else {
                    None
                };
                let ic_ref = ic_owned.as_ref().map(|(x, y, dy)| (x, y, dy));
                let (sol, steps) = solve_ode_second_order_const(&a, &b, &c, g.as_ref(), var, ic_ref)?;
                Ok(KernelResponse::ok("diff_equations", op, to_pretty(&sol))
                    .with_latex(to_latex(&sol))
                    .with_wolfram(to_wolfram(&sol))
                    .with_steps(steps)
                    .with_elapsed(start))
            }
            "ode_separable" => {
                let f_x = self.parse_with_session(args["f_expr"].as_str().ok_or_else(|| MathError::Parse("Provide 'f_expr' for f(x).".into()))?, sname)?;
                let g_y = self.parse_with_session(args["g_expr"].as_str().ok_or_else(|| MathError::Parse("Provide 'g_expr' for g(y).".into()))?, sname)?;
                let x_var = args["x_var"].as_str().unwrap_or("x");
                let y_var = args["y_var"].as_str().unwrap_or("y");
                let ic_owned = if !args["x0"].is_null() && !args["y0"].is_null() {
                    let x0s = args["x0"].as_str().map(String::from).unwrap_or_else(|| args["x0"].to_string());
                    let y0s = args["y0"].as_str().map(String::from).unwrap_or_else(|| args["y0"].to_string());
                    Some((self.parse_with_session(&x0s, sname)?, self.parse_with_session(&y0s, sname)?))
                } else {
                    None
                };
                let ic_ref = ic_owned.as_ref().map(|(a, b)| (a, b));
                let (sol, steps) = solve_ode_separable(&f_x, &g_y, x_var, y_var, ic_ref)?;
                Ok(KernelResponse::ok("diff_equations", op, to_pretty(&sol))
                    .with_latex(to_latex(&sol))
                    .with_wolfram(to_wolfram(&sol))
                    .with_steps(steps)
                    .with_elapsed(start))
            }
            "ode_euler_cauchy" => {
                let a = self.parse_with_session(&args["a"].as_str().map(String::from).unwrap_or_else(|| args["a"].to_string()), sname)?;
                let b = self.parse_with_session(&args["b"].as_str().map(String::from).unwrap_or_else(|| args["b"].to_string()), sname)?;
                let c = self.parse_with_session(&args["c"].as_str().map(String::from).unwrap_or_else(|| args["c"].to_string()), sname)?;
                let var = args["variable"].as_str().unwrap_or("x");
                let (sol, steps) = solve_ode_euler_cauchy(&a, &b, &c, var)?;
                Ok(KernelResponse::ok("diff_equations", op, to_pretty(&sol))
                    .with_latex(to_latex(&sol))
                    .with_wolfram(to_wolfram(&sol))
                    .with_steps(steps)
                    .with_elapsed(start))
            }
            "ode_numeric" => {
                let rhs_arr = args["rhs"].as_array().ok_or_else(|| MathError::Parse("Provide 'rhs' array of dy_i/dt expressions.".into()))?;
                let rhs: Vec<Expr> = rhs_arr.iter().map(|v| self.parse_with_session(v.as_str().unwrap_or(""), sname)).collect::<MathResult<_>>()?;
                let t_var = args["t_var"].as_str().unwrap_or("t");
                let state_vars: Vec<String> = args["state_vars"]
                    .as_array()
                    .ok_or_else(|| MathError::Parse("Provide 'state_vars' e.g. [\"y\"] or [\"x\",\"v\"].".into()))?
                    .iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect();
                let t0 = args["t0"].as_f64().unwrap_or(0.0);
                let tf = args["tf"].as_f64().ok_or_else(|| MathError::Parse("Provide 'tf'.".into()))?;
                let y0: Vec<f64> = args["y0"].as_array().ok_or_else(|| MathError::Parse("Provide 'y0' array.".into()))?.iter().filter_map(Value::as_f64).collect();
                let tol = args["tolerance"].as_f64().unwrap_or(1e-8);
                let pts = args["max_points"].as_u64().unwrap_or(100) as usize;
                let res = calculus_num::solve_ode_rk45(&rhs, t_var, &state_vars, (t0, tf), &y0, tol, pts)?;
                Ok(KernelResponse::ok("diff_equations", op, res).with_elapsed(start))
            }
            "laplace_transform" => {
                let e = self.parse_with_session(args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?, sname)?;
                let t = args["t_var"].as_str().unwrap_or("t");
                let s = args["s_var"].as_str().unwrap_or("s");
                if let Some(s_val) = args["s_numeric"].as_f64() {
                    return Ok(KernelResponse::ok("diff_equations", op, calculus_num::numeric_laplace(&e, t, s_val)?).with_elapsed(start));
                }
                Ok(KernelResponse::ok("diff_equations", op, calculus_num::symbolic_laplace(&e, t, s)?).with_elapsed(start))
            }
            "fft" | "ifft" => {
                let sig: Vec<f64> = args["signal"]
                    .as_array()
                    .ok_or_else(|| MathError::Parse("Provide numeric 'signal' array.".into()))?
                    .iter()
                    .filter_map(Value::as_f64)
                    .collect();
                let sr = args["sample_rate"].as_f64();
                let inv = op.eq_ignore_ascii_case("ifft");
                Ok(KernelResponse::ok("diff_equations", op, calculus_num::compute_fft(&sig, inv, sr)?).with_elapsed(start))
            }
            _ => Err(MathError::Unsupported(format!("Unknown diff_equations operation '{op}'."))),
        }
    }

    fn tool_precision(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().unwrap_or("evaluate");
        let sname = args["session"].as_str();
        let digits = args["digits"].as_u64().unwrap_or(50) as usize;
        match op.to_lowercase().as_str() {
            "evaluate" => {
                let expr_s = args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?;
                let e = simplify(&self.parse_with_session(expr_s, sname)?);
                let val = precision::eval_expr_arbitrary_precision(&e, digits)?;
                Ok(KernelResponse::ok("precision_special", op, json!({
                    "digits": digits,
                    "value": val.to_string(),
                })).with_input(expr_s).with_elapsed(start))
            }
            "constant" => {
                let name = args["name"].as_str().ok_or_else(|| MathError::Parse("Provide constant 'name'.".into()))?;
                Ok(KernelResponse::ok("precision_special", op, precision::math_constant(name, digits)?).with_elapsed(start))
            }
            "identify" => {
                let x = args["value"].as_f64().ok_or_else(|| MathError::Parse("Provide numeric 'value'.".into()))?;
                let tol = args["tolerance"].as_f64().unwrap_or(1e-8);
                Ok(KernelResponse::ok("precision_special", op, precision::identify_constant(x, tol)).with_elapsed(start))
            }
            "continued_fraction" => {
                let x = args["value"].as_f64().ok_or_else(|| MathError::Parse("Provide numeric 'value'.".into()))?;
                let max_t = args["max_terms"].as_u64().unwrap_or(20) as usize;
                Ok(KernelResponse::ok("precision_special", op, precision::continued_fraction(x, max_t)?).with_elapsed(start))
            }
            "special_func" => {
                let name = args["name"].as_str().ok_or_else(|| MathError::Parse("Provide special function 'name'.".into()))?;
                let fargs: Vec<f64> = args["args"].as_array().ok_or_else(|| MathError::Parse("Provide numeric 'args' array.".into()))?.iter().filter_map(Value::as_f64).collect();
                Ok(KernelResponse::ok("precision_special", op, precision::eval_special_func(name, &fargs)?).with_elapsed(start))
            }
            "complex_residue" => {
                let e = self.parse_with_session(args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?, sname)?;
                let var = args["variable"].as_str().unwrap_or("z");
                let re = args["z0_re"].as_f64().unwrap_or(0.0);
                let im = args["z0_im"].as_f64().unwrap_or(0.0);
                let r = args["radius"].as_f64().unwrap_or(1e-3);
                Ok(KernelResponse::ok("precision_special", op, precision::complex_residue(&e, var, Complex64::new(re, im), r)?).with_elapsed(start))
            }
            _ => Err(MathError::Unsupported(format!("Unknown precision_special operation '{op}'."))),
        }
    }

    fn tool_plot(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().unwrap_or("plot_2d");
        let out = plotting::dispatch_plot(op, args)?;
        let mut resp = KernelResponse::ok("math_plot", op, out.metadata)
            .with_elapsed(start);
        resp.image_path = out.png_path;
        resp.svg_path = out.svg_path;
        resp.image_png_base64 = Some(out.png_base64);
        Ok(resp)
    }

    fn tool_converter(&self, args: &Value, start: Instant) -> MathResult<KernelResponse> {
        let op = args["operation"].as_str().unwrap_or("convert_all");
        let sname = args["session"].as_str();
        if op.eq_ignore_ascii_case("verify_steps") {
            return Ok(KernelResponse::ok("formula_convert", op, logic::dispatch_logic("verify_steps", args)?).with_elapsed(start));
        }
        let expr_s = args["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?;
        let expr = self.parse_with_session(expr_s, sname)?;
        let simp = simplify(&expr);
        match op.to_lowercase().as_str() {
            "convert_all" | "latex_to_expr" | "expr_to_latex" | "expr_to_wolfram" => {
                Ok(KernelResponse::ok("formula_convert", op, json!({
                    "parsed": to_pretty(&expr),
                    "simplified": to_pretty(&simp),
                    "latex": to_latex(&simp),
                    "wolfram": to_wolfram(&simp),
                    "approx": simp.try_approx_string(),
                    "free_symbols": simp.free_symbols().into_iter().collect::<Vec<_>>(),
                    "ast_depth": simp.depth(),
                    "ast_nodes": simp.node_count(),
                })).with_latex(to_latex(&simp)).with_wolfram(to_wolfram(&simp)).with_elapsed(start))
            }
            "expr_to_code" => {
                let lang = args["language"].as_str().unwrap_or("rust");
                Ok(KernelResponse::ok("formula_convert", op, json!({
                    "language": lang,
                    "code": to_code(&simp, lang),
                    "all_languages": {
                        "rust": to_code(&simp, "rust"),
                        "python_numpy": to_code(&simp, "python"),
                        "c": to_code(&simp, "c"),
                        "julia": to_code(&simp, "julia"),
                        "matlab": to_code(&simp, "matlab"),
                        "javascript": to_code(&simp, "js"),
                    }
                })).with_elapsed(start))
            }
            "parse_tree" => {
                Ok(KernelResponse::ok("formula_convert", op, json!({
                    "ast_debug": format!("{expr:#?}"),
                    "depth": expr.depth(),
                    "nodes": expr.node_count(),
                })).with_elapsed(start))
            }
            _ => Err(MathError::Unsupported(format!("Unknown formula_convert operation '{op}'."))),
        }
    }
}
