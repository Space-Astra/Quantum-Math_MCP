//! Wolfram Language Evaluator (60+ Built-ins) + Wolfram|Alpha Auto-Pods Generator.

use std::collections::HashMap;
use std::time::Instant;

use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive};
use serde_json::{Value, json};

use crate::cas::calculus::{
    curl, definite_integrate, differentiate, differentiate_n, divergence, gradient, integrate,
    laplacian, limit, symbolic_product, symbolic_sum, taylor_series,
};
use crate::cas::expr::{Expr, MathConst, format_f64_clean};
use crate::cas::format::{to_latex, to_pretty, to_wolfram};
use crate::cas::parser::parse_expr;
use crate::cas::simplify::{
    Poly, apart, cancel, collect, expand, factor, full_simplify, log_combine, power_expand,
    simplify, together, trig_expand, trig_reduce, trig_simplify,
};
use crate::cas::solve::{solve_equation, solve_inequality};
use crate::engines::{
    abstract_algebra, bio_chem_math, calculus_num, crypto_lattice, financial_actuarial,
    game_information, linalg, number_theory, operations_research, physics_engineering, precision,
    signal_control, stats,
};
use crate::response::{KernelResponse, Pod};
use crate::safety::{MathError, MathResult};
use crate::session::{MathSession, UserFunction};
use crate::wolfram::parser::{WExpr, parse_wolfram};

/// Evaluate a Wolfram Language, standard math, or LaTeX query in the given session and return Wolfram|Alpha-style Pods.
pub fn eval_wolfram_query(
    input: &str,
    session: &mut MathSession,
    include_pods: bool,
    digits: usize,
) -> KernelResponse {
    let start = Instant::now();
    let trimmed = input.trim();

    // If input contains LaTeX backslashes, route through LaTeX-aware CAS parser first!
    if trimmed.contains('\\') {
        match parse_expr(trimmed) {
            Ok(parsed) => {
                let resolved = session.apply_env(&parsed);
                let simplified = simplify(&resolved);
                let sref = session.record("wolfram_eval", trimmed, to_pretty(&simplified), Some(simplified.clone()));
                return build_expr_response(trimmed, &simplified, include_pods, digits, sref, start);
            }
            Err(e) => {
                return KernelResponse::err("wolfram", "eval", e.to_string())
                    .with_input(trimmed)
                    .with_elapsed(start);
            }
        }
    }

    let w_ast = match parse_wolfram(trimmed) {
        Ok(ast) => ast,
        Err(w_err) => {
            // Fallback to standard math parser (e.g. `[[1,2],[3,4]]` or `|x|`)
            match parse_expr(trimmed) {
                Ok(parsed) => {
                    let resolved = session.apply_env(&parsed);
                    let simplified = simplify(&resolved);
                    let sref = session.record("wolfram_eval", trimmed, to_pretty(&simplified), Some(simplified.clone()));
                    return build_expr_response(trimmed, &simplified, include_pods, digits, sref, start);
                }
                Err(_) => {
                    return KernelResponse::err("wolfram", "eval", w_err.to_string())
                        .with_input(trimmed)
                        .with_hint("Use Wolfram syntax like Integrate[Sin[x]^2, {x, 0, Pi}], Solve[x^2-5x+6==0, x], N[Pi, 50], or standard/LaTeX math.")
                        .with_elapsed(start);
                }
            }
        }
    };

    match eval_wexpr(&w_ast, session, digits) {
        Ok(EvalResult::Symbolic(expr)) => {
            let sref = session.record("wolfram_eval", trimmed, to_pretty(&expr), Some(expr.clone()));
            build_expr_response(trimmed, &expr, include_pods, digits, sref, start)
        }
        Ok(EvalResult::Structured { summary, data, pods, latex, wolfram }) => {
            let sref = session.record("wolfram_eval", trimmed, &summary, None);
            let mut resp = KernelResponse::ok("wolfram", "eval", data)
                .with_input(trimmed)
                .with_exact(summary)
                .with_session_ref(sref)
                .with_pods(pods)
                .with_elapsed(start);
            if let Some(l) = latex { resp = resp.with_latex(l); }
            if let Some(w) = wolfram { resp = resp.with_wolfram(w); }
            resp
        }
        Err(e) => KernelResponse::err("wolfram", "eval", e.to_string())
            .with_input(trimmed)
            .with_elapsed(start),
    }
}

enum EvalResult {
    Symbolic(Expr),
    Structured {
        summary: String,
        data: Value,
        pods: Vec<Pod>,
        latex: Option<String>,
        wolfram: Option<String>,
    },
}

fn wexpr_to_cas(w: &WExpr, session: &MathSession) -> MathResult<Expr> {
    let raw = match w {
        WExpr::Int(s) => {
            let bi = s.parse::<BigInt>().map_err(|_| MathError::Parse(format!("Invalid integer '{s}'.")))?;
            Expr::bigint(bi)
        }
        WExpr::Float(s) => {
            let v = s.parse::<f64>().map_err(|_| MathError::Parse(format!("Invalid float '{s}'.")))?;
            Expr::float(v)
        }
        WExpr::OutRef(tok) => session.resolve_output_ref(tok)?,
        WExpr::Sym(name) => match name.as_str() {
            "Pi" | "pi" => Expr::Const(MathConst::Pi),
            "E" | "e" => Expr::Const(MathConst::E),
            "I" => Expr::Const(MathConst::I),
            "Infinity" | "oo" | "inf" => Expr::Const(MathConst::Infinity),
            "GoldenRatio" => Expr::Const(MathConst::GoldenRatio),
            "EulerGamma" => Expr::Const(MathConst::EulerGamma),
            "Catalan" => Expr::Const(MathConst::Catalan),
            "Degree" => simplify(&Expr::div(Expr::Const(MathConst::Pi), Expr::int(180))),
            other => Expr::Sym(other.to_string()),
        },
        WExpr::Str(s) => Expr::Sym(s.clone()),
        WExpr::Neg(a) => Expr::neg(wexpr_to_cas(a, session)?),
        WExpr::Add(ts) => Expr::Add(ts.iter().map(|t| wexpr_to_cas(t, session)).collect::<MathResult<_>>()?),
        WExpr::Mul(fs) => Expr::Mul(fs.iter().map(|f| wexpr_to_cas(f, session)).collect::<MathResult<_>>()?),
        WExpr::Div(a, b) => Expr::div(wexpr_to_cas(a, session)?, wexpr_to_cas(b, session)?),
        WExpr::Pow(a, b) => Expr::pow(wexpr_to_cas(a, session)?, wexpr_to_cas(b, session)?),
        WExpr::Rel(op, a, b) => Expr::Rel(*op, Box::new(wexpr_to_cas(a, session)?), Box::new(wexpr_to_cas(b, session)?)),
        WExpr::Factorial(a) => Expr::call("factorial", vec![wexpr_to_cas(a, session)?]),
        WExpr::List(items) => {
            let cas_items: Vec<Expr> = items.iter().map(|it| wexpr_to_cas(it, session)).collect::<MathResult<_>>()?;
            if !cas_items.is_empty() && cas_items.iter().all(|it| matches!(it, Expr::List(_))) {
                let rows: Vec<Vec<Expr>> = cas_items
                    .into_iter()
                    .map(|it| match it { Expr::List(v) => v, _ => unreachable!() })
                    .collect();
                let cols = rows[0].len();
                if cols > 0 && rows.iter().all(|r| r.len() == cols) {
                    return Ok(Expr::Matrix(rows));
                }
                return Ok(Expr::List(rows.into_iter().map(Expr::List).collect()));
            }
            Expr::List(cas_items)
        }
        WExpr::Call(head, args) => {
            let cas_args: Vec<Expr> = args.iter().map(|a| wexpr_to_cas(a, session)).collect::<MathResult<_>>()?;
            let mapped = match head.as_str() {
                "Sin" | "sin" => "sin",
                "Cos" | "cos" => "cos",
                "Tan" | "tan" => "tan",
                "Cot" | "cot" => "cot",
                "Sec" | "sec" => "sec",
                "Csc" | "csc" => "csc",
                "ArcSin" | "asin" | "arcsin" => "asin",
                "ArcCos" | "acos" | "arccos" => "acos",
                "ArcTan" | "atan" | "arctan" => "atan",
                "Sinh" | "sinh" => "sinh",
                "Cosh" | "cosh" => "cosh",
                "Tanh" | "tanh" => "tanh",
                "ArcSinh" | "asinh" => "asinh",
                "ArcCosh" | "acosh" => "acosh",
                "ArcTanh" | "atanh" => "atanh",
                "Exp" | "exp" => "exp",
                "Log" | "ln" | "log" => {
                    if cas_args.len() == 2 {
                        // Wolfram Log[base, x] -> log(x, base)
                        return Ok(simplify(&Expr::div(
                            Expr::call("ln", vec![cas_args[1].clone()]),
                            Expr::call("ln", vec![cas_args[0].clone()]),
                        )));
                    }
                    "ln"
                }
                "Log10" | "log10" => "log10",
                "Log2" | "log2" => "log2",
                "Sqrt" | "sqrt" => "sqrt",
                "Abs" | "abs" => "abs",
                "Sign" | "sign" => "sign",
                "Re" => "re",
                "Im" => "im",
                "Conjugate" => "conj",
                "Arg" => "arg",
                "Floor" | "floor" => "floor",
                "Ceiling" | "ceil" => "ceil",
                "Round" | "round" => "round",
                "Factorial" | "factorial" => "factorial",
                "Gamma" | "gamma" => "gamma",
                "Beta" | "beta" => "beta",
                "Zeta" | "zeta" => "zeta",
                "Erf" | "erf" => "erf",
                "Erfc" | "erfc" => "erfc",
                "BesselJ" | "besselj" => "besselj",
                "ProductLog" | "LambertW" | "lambertw" => "lambertw",
                "Binomial" | "binomial" => "binomial",
                "Min" | "min" => "min",
                "Max" | "max" => "max",
                "Mod" | "mod" => "mod",
                other => other,
            };
            Expr::call(mapped, cas_args)
        }
        WExpr::ReplaceAll(target, rule_spec) => {
            let base = wexpr_to_cas(target, session)?;
            let mut map = HashMap::new();
            collect_rules(rule_spec, session, &mut map)?;
            base.substitute(&map)
        }
        _ => return Err(MathError::Parse("Expression cannot be directly converted to scalar CAS AST.".into())),
    };
    Ok(session.apply_env(&raw))
}

fn collect_rules(w: &WExpr, session: &MathSession, map: &mut HashMap<String, Expr>) -> MathResult<()> {
    match w {
        WExpr::Rule(lhs, rhs) => {
            let WExpr::Sym(var) = lhs.as_ref() else {
                return Err(MathError::Parse("Replacement rule LHS must be a symbol (e.g. x -> 2).".into()));
            };
            map.insert(var.clone(), simplify(&wexpr_to_cas(rhs, session)?));
            Ok(())
        }
        WExpr::List(items) => {
            for it in items {
                collect_rules(it, session, map)?;
            }
            Ok(())
        }
        _ => Err(MathError::Parse("Expected rule `x -> val` or list of rules `{x -> 1, y -> 2}`.".into())),
    }
}

fn wexpr_to_json_matrix(w: &WExpr, session: &MathSession) -> MathResult<Value> {
    let cas = simplify(&wexpr_to_cas(w, session)?);
    match cas {
        Expr::Matrix(rows) => Ok(Value::Array(
            rows.iter()
                .map(|r| Value::Array(r.iter().map(|c| json!(to_pretty(c))).collect()))
                .collect(),
        )),
        _ => Err(MathError::Parse("Expected matrix like {{1, 2}, {3, 4}}.".into())),
    }
}

fn extract_sym(w: &WExpr) -> MathResult<String> {
    match w {
        WExpr::Sym(s) => Ok(s.trim_end_matches('_').to_string()),
        _ => Err(MathError::Parse("Expected variable symbol.".into())),
    }
}

fn eval_wexpr(w: &WExpr, session: &mut MathSession, default_digits: usize) -> MathResult<EvalResult> {
    match w {
        WExpr::Compound(stmts) => {
            let mut last = EvalResult::Symbolic(Expr::zero());
            for s in stmts {
                last = eval_wexpr(s, session, default_digits)?;
            }
            Ok(last)
        }
        // Variable assignment: x = expr
        WExpr::Set(lhs, rhs) => {
            if let WExpr::Sym(name) = lhs.as_ref() {
                let val = match eval_wexpr(rhs, session, default_digits)? {
                    EvalResult::Symbolic(e) => e,
                    EvalResult::Structured { summary, .. } => parse_expr(&summary)?,
                };
                session.variables.insert(name.clone(), val.clone());
                return Ok(EvalResult::Symbolic(val));
            }
            if let WExpr::Call(fname, params) = lhs.as_ref() {
                let pnames: Vec<String> = params.iter().map(extract_sym).collect::<MathResult<_>>()?;
                let body = simplify(&wexpr_to_cas(rhs, session)?);
                session.functions.insert(fname.clone(), UserFunction { params: pnames, body: body.clone() });
                return Ok(EvalResult::Symbolic(body));
            }
            Err(MathError::Parse("Invalid assignment LHS; use `x = expr` or `f[x_] := expr`.".into()))
        }
        // Delayed function definition: f[x_] := expr
        WExpr::SetDelayed(lhs, rhs) => {
            if let WExpr::Call(fname, params) = lhs.as_ref() {
                let pnames: Vec<String> = params.iter().map(extract_sym).collect::<MathResult<_>>()?;
                let body = wexpr_to_cas(rhs, session)?;
                session.functions.insert(fname.clone(), UserFunction { params: pnames.clone(), body: body.clone() });
                return Ok(EvalResult::Structured {
                    summary: format!("{fname}({}) := {}", pnames.join(", "), to_pretty(&body)),
                    data: json!({ "defined_function": fname, "params": pnames, "body": to_pretty(&body) }),
                    pods: vec![Pod::new("Function Defined", format!("{fname}({}) := {}", pnames.join(", "), to_pretty(&body))).with_latex(to_latex(&body))],
                    latex: Some(to_latex(&body)),
                    wolfram: Some(format!("{fname}[{}] := {}", pnames.iter().map(|p| format!("{p}_")).collect::<Vec<_>>().join(", "), to_wolfram(&body))),
                });
            }
            Err(MathError::Parse("SetDelayed `:=` requires function pattern `f[x_] := body`.".into()))
        }
        WExpr::Call(head, args) => eval_wolfram_call(head, args, session, default_digits),
        _ => {
            let cas = simplify(&wexpr_to_cas(w, session)?);
            Ok(EvalResult::Symbolic(cas))
        }
    }
}

fn eval_wolfram_call(
    head: &str,
    args: &[WExpr],
    session: &mut MathSession,
    default_digits: usize,
) -> MathResult<EvalResult> {
    let need = |k: usize| -> MathResult<&WExpr> {
        args.get(k).ok_or_else(|| MathError::Parse(format!("{head} missing argument #{}.", k + 1)))
    };

    match head {
        // ---- Algebra ----
        "Simplify" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let s = cancel(&simplify(&e), None);
            Ok(EvalResult::Symbolic(s))
        }
        "Expand" => Ok(EvalResult::Symbolic(expand(&wexpr_to_cas(need(0)?, session)?))),
        "Factor" => Ok(EvalResult::Symbolic(factor(&wexpr_to_cas(need(0)?, session)?, None))),
        "Cancel" => Ok(EvalResult::Symbolic(cancel(&wexpr_to_cas(need(0)?, session)?, None))),
        "Together" => Ok(EvalResult::Symbolic(together(&wexpr_to_cas(need(0)?, session)?))),
        "Apart" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let var = args.get(1).and_then(|w| extract_sym(w).ok()).or_else(|| e.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
            Ok(EvalResult::Symbolic(apart(&e, &var)?))
        }
        "Collect" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let var = extract_sym(need(1)?)?;
            Ok(EvalResult::Symbolic(collect(&e, &var)))
        }
        "TrigExpand" => Ok(EvalResult::Symbolic(trig_expand(&wexpr_to_cas(need(0)?, session)?))),
        "Solve" | "NSolve" => {
            let eq = wexpr_to_cas(need(0)?, session)?;
            let var = args
                .get(1)
                .and_then(|w| extract_sym(w).ok())
                .or_else(|| eq.free_symbols().into_iter().next())
                .unwrap_or_else(|| "x".into());
            let (sols, steps) = solve_equation(&eq, &var)?;
            let all_exact = sols.iter().all(Expr::is_exact);
            let sol_json: Vec<Value> = sols
                .iter()
                .map(|s| {
                    let exact_flag = s.is_exact();
                    let pretty = to_pretty(s);
                    json!({
                        "is_exact": exact_flag,
                        "exact": if exact_flag { json!(pretty) } else { Value::Null },
                        "approx": if exact_flag { json!(s.try_approx_string()) } else { json!(pretty) },
                        "latex": to_latex(s),
                        "wolfram": format!("{var} -> {}", to_wolfram(s)),
                    })
                })
                .collect();
            let wf = format!(
                "{{{}}}",
                sols.iter().map(|s| format!("{{{var} -> {}}}", to_wolfram(s))).collect::<Vec<_>>().join(", ")
            );
            let ltx = sols.iter().map(|s| format!("{var} = {}", to_latex(s))).collect::<Vec<_>>().join(r",\; ");
            Ok(EvalResult::Structured {
                summary: sols.iter().map(|s| format!("{var} = {}", to_pretty(s))).collect::<Vec<_>>().join(", "),
                data: json!({ "variable": var, "all_exact": all_exact, "solutions": sol_json, "steps": steps }),
                pods: vec![
                    Pod::new("Solutions", sol_json).with_latex(ltx.clone()).with_wolfram(wf.clone()),
                    Pod::new("Steps", steps),
                ],
                latex: Some(ltx),
                wolfram: Some(wf),
            })
        }
        "Reduce" => {
            let rel = wexpr_to_cas(need(0)?, session)?;
            let var = args.get(1).and_then(|w| extract_sym(w).ok()).or_else(|| rel.free_symbols().into_iter().next()).unwrap_or_else(|| "x".into());
            let (interval, steps) = solve_inequality(&rel, &var)?;
            Ok(EvalResult::Structured {
                summary: interval.clone(),
                data: json!({ "variable": var, "solution_set": interval, "steps": steps }),
                pods: vec![Pod::new("Solution Set", interval), Pod::new("Steps", steps)],
                latex: None,
                wolfram: None,
            })
        }

        // ---- Calculus ----
        "D" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let spec = need(1)?;
            let res = match spec {
                WExpr::List(pair) if pair.len() == 2 => {
                    let var = extract_sym(&pair[0])?;
                    let ord = wexpr_to_cas(&pair[1], session)?.as_i64().unwrap_or(1) as usize;
                    differentiate_n(&e, &var, ord)?
                }
                _ => {
                    let var = extract_sym(spec)?;
                    differentiate(&e, &var)?
                }
            };
            Ok(EvalResult::Symbolic(res))
        }
        "Integrate" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let spec = need(1)?;
            let res = match spec {
                WExpr::List(triple) if triple.len() == 3 => {
                    let var = extract_sym(&triple[0])?;
                    let lo = wexpr_to_cas(&triple[1], session)?;
                    let hi = wexpr_to_cas(&triple[2], session)?;
                    definite_integrate(&e, &var, &lo, &hi)?
                }
                _ => {
                    let var = extract_sym(spec)?;
                    integrate(&e, &var)?
                }
            };
            Ok(EvalResult::Symbolic(res))
        }
        "NIntegrate" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let WExpr::List(triple) = need(1)? else {
                return Err(MathError::Parse("NIntegrate requires {var, a, b}.".into()));
            };
            if triple.len() != 3 {
                return Err(MathError::Parse("NIntegrate bounds must be {var, a, b}.".into()));
            }
            let var = extract_sym(&triple[0])?;
            let lo = wexpr_to_cas(&triple[1], session)?.eval_f64(&HashMap::new())?;
            let hi = wexpr_to_cas(&triple[2], session)?.eval_f64(&HashMap::new())?;
            let f = |x: f64| e.eval_at(&var, x);
            let (val, err) = calculus_num::quad_adaptive(&f, lo, hi, 1e-11)?;
            Ok(EvalResult::Structured {
                summary: format_f64_clean(val),
                data: json!({ "value": val, "error_estimate": err }),
                pods: vec![Pod::new("Numerical Integral", json!({ "value": val, "error_estimate": err }))],
                latex: None,
                wolfram: Some(format_f64_clean(val)),
            })
        }
        "Limit" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let WExpr::Rule(v_w, pt_w) = need(1)? else {
                return Err(MathError::Parse("Limit requires `x -> a` rule.".into()));
            };
            let var = extract_sym(v_w)?;
            let pt = wexpr_to_cas(pt_w, session)?;
            let dir = if let Some(WExpr::Rule(k, v)) = args.get(2)
                && matches!(k.as_ref(), WExpr::Sym(s) if s == "Direction")
            {
                let dv = wexpr_to_cas(v, session)?.as_i64().unwrap_or(0);
                // Wolfram convention: Direction -> -1 means from above (+), Direction -> 1 means from below (-)
                if dv < 0 { 1 } else if dv > 0 { -1 } else { 0 }
            } else {
                0
            };
            Ok(EvalResult::Symbolic(limit(&e, &var, &pt, dir)?))
        }
        "Series" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let WExpr::List(triple) = need(1)? else {
                return Err(MathError::Parse("Series requires {x, x0, order}.".into()));
            };
            let var = extract_sym(&triple[0])?;
            let pt = wexpr_to_cas(&triple[1], session)?;
            let ord = wexpr_to_cas(&triple[2], session)?.as_i64().unwrap_or(5) as usize;
            Ok(EvalResult::Symbolic(taylor_series(&e, &var, &pt, ord)?))
        }
        "Sum" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let WExpr::List(triple) = need(1)? else {
                return Err(MathError::Parse("Sum requires {k, a, b}.".into()));
            };
            let var = extract_sym(&triple[0])?;
            let lo = wexpr_to_cas(&triple[1], session)?;
            let hi = wexpr_to_cas(&triple[2], session)?;
            Ok(EvalResult::Symbolic(symbolic_sum(&e, &var, &lo, &hi)?))
        }
        "Product" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let WExpr::List(triple) = need(1)? else {
                return Err(MathError::Parse("Product requires {k, a, b}.".into()));
            };
            let var = extract_sym(&triple[0])?;
            let lo = wexpr_to_cas(&triple[1], session)?;
            let hi = wexpr_to_cas(&triple[2], session)?;
            Ok(EvalResult::Symbolic(symbolic_product(&e, &var, &lo, &hi)?))
        }
        "LaplaceTransform" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            let t = extract_sym(need(1)?)?;
            let s = extract_sym(need(2)?)?;
            let val = calculus_num::symbolic_laplace(&e, &t, &s)?;
            Ok(EvalResult::Structured {
                summary: val["transform"].as_str().unwrap_or("").to_string(),
                data: val.clone(),
                pods: vec![Pod::new("Laplace Transform", val["transform"].clone()).with_latex(val["latex"].as_str().unwrap_or(""))],
                latex: val["latex"].as_str().map(String::from),
                wolfram: val["wolfram"].as_str().map(String::from),
            })
        }
        "Grad" | "Div" | "Curl" | "Laplacian" => {
            let WExpr::List(v_ws) = need(1)? else {
                return Err(MathError::Parse(format!("{head} requires variable list {{x, y, ...}}.")));
            };
            let vars: Vec<String> = v_ws.iter().map(extract_sym).collect::<MathResult<_>>()?;
            match head {
                "Grad" => Ok(EvalResult::Symbolic(Expr::List(gradient(&wexpr_to_cas(need(0)?, session)?, &vars)?))),
                "Laplacian" => Ok(EvalResult::Symbolic(laplacian(&wexpr_to_cas(need(0)?, session)?, &vars)?)),
                "Div" => {
                    let WExpr::List(f_ws) = need(0)? else { return Err(MathError::Parse("Div requires vector field list.".into())); };
                    let fs: Vec<Expr> = f_ws.iter().map(|x| wexpr_to_cas(x, session)).collect::<MathResult<_>>()?;
                    Ok(EvalResult::Symbolic(divergence(&fs, &vars)?))
                }
                "Curl" => {
                    let WExpr::List(f_ws) = need(0)? else { return Err(MathError::Parse("Curl requires 3D vector field list.".into())); };
                    let fs: Vec<Expr> = f_ws.iter().map(|x| wexpr_to_cas(x, session)).collect::<MathResult<_>>()?;
                    Ok(EvalResult::Symbolic(Expr::List(curl(&fs, &vars)?)))
                }
                _ => unreachable!(),
            }
        }

        // ---- Arbitrary Precision ----
        "N" => {
            let e = simplify(&wexpr_to_cas(need(0)?, session)?);
            let d = args
                .get(1)
                .and_then(|w| wexpr_to_cas(w, session).ok())
                .and_then(|x| x.as_i64())
                .map(|x| x as usize)
                .unwrap_or(default_digits.max(30));
            let val = precision::eval_expr_arbitrary_precision(&e, d)?;
            let s = val.to_string();
            Ok(EvalResult::Structured {
                summary: s.clone(),
                data: json!({ "digits": d, "value": s }),
                pods: vec![Pod::new(format!("Decimal Approximation ({d} digits)"), s.clone())],
                latex: Some(s.clone()),
                wolfram: Some(s),
            })
        }
        "ContinuedFraction" => {
            let x = wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?;
            let n = args.get(1).and_then(|w| wexpr_to_cas(w, session).ok()).and_then(|v| v.as_i64()).unwrap_or(15) as usize;
            let cf = precision::continued_fraction(x, n)?;
            Ok(EvalResult::Structured {
                summary: cf["terms"].to_string(),
                data: cf.clone(),
                pods: vec![Pod::new("Continued Fraction", cf)],
                latex: None,
                wolfram: None,
            })
        }
        "RootApproximant" | "Identify" => {
            let x = wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?;
            let res = precision::identify_constant(x, 1e-8);
            Ok(EvalResult::Structured {
                summary: res["best_match"].as_str().unwrap_or("No match").to_string(),
                data: res.clone(),
                pods: vec![Pod::new("Closed-Form Candidates", res)],
                latex: None,
                wolfram: None,
            })
        }

        // ---- Linear Algebra ----
        "Det" | "Tr" | "Inverse" | "Transpose" | "RowReduce" | "MatrixRank" | "NullSpace"
        | "Eigenvalues" | "Eigensystem" | "CharacteristicPolynomial" | "MatrixExp" => {
            let mat_val = wexpr_to_json_matrix(need(0)?, session)?;
            let op_name = match head {
                "Det" => "det",
                "Tr" => "trace",
                "Inverse" => "inverse",
                "Transpose" => "transpose",
                "RowReduce" => "rref",
                "MatrixRank" => "rank",
                "NullSpace" => "nullspace",
                "Eigenvalues" | "Eigensystem" => "eigen",
                "CharacteristicPolynomial" => "charpoly",
                "MatrixExp" => "matrix_exp",
                _ => unreachable!(),
            };
            let var = args.get(1).and_then(|w| extract_sym(w).ok()).unwrap_or_else(|| "lambda".into());
            let res = linalg::dispatch_linalg(op_name, &json!({ "matrix": mat_val, "variable": var }))?;
            Ok(EvalResult::Structured {
                summary: res.to_string(),
                data: res.clone(),
                pods: vec![Pod::new(head, res)],
                latex: None,
                wolfram: None,
            })
        }
        "MatrixPower" => {
            let mat_val = wexpr_to_json_matrix(need(0)?, session)?;
            let p = wexpr_to_cas(need(1)?, session)?.as_i64().ok_or_else(|| MathError::Parse("MatrixPower expects integer exponent.".into()))?;
            let res = linalg::dispatch_linalg("matrix_power", &json!({ "matrix": mat_val, "power": p }))?;
            Ok(EvalResult::Structured {
                summary: res.to_string(),
                data: res.clone(),
                pods: vec![Pod::new("MatrixPower", res)],
                latex: None,
                wolfram: None,
            })
        }
        "KroneckerProduct" => {
            let m1 = wexpr_to_json_matrix(need(0)?, session)?;
            let m2 = wexpr_to_json_matrix(need(1)?, session)?;
            let res = linalg::dispatch_linalg("kronecker", &json!({ "matrix": m1, "matrix_b": m2 }))?;
            Ok(EvalResult::Structured {
                summary: res["result"].to_string(),
                data: res.clone(),
                pods: vec![Pod::new("KroneckerProduct", res)],
                latex: None,
                wolfram: None,
            })
        }

        // ---- Number Theory & Combinatorics ----
        "PrimeQ" => {
            let n = wexpr_to_cas(need(0)?, session)?;
            let res = number_theory::dispatch_number_theory("is_prime", &json!({ "n": to_pretty(&n) }))?;
            let b = res["is_prime"].as_bool().unwrap_or(false);
            Ok(EvalResult::Structured {
                summary: if b { "True".into() } else { "False".into() },
                data: res.clone(),
                pods: vec![Pod::new("Primality", res)],
                latex: None,
                wolfram: Some(if b { "True".into() } else { "False".into() }),
            })
        }
        "FactorInteger" => {
            let n = wexpr_to_cas(need(0)?, session)?;
            let res = number_theory::dispatch_number_theory("factor_int", &json!({ "n": to_pretty(&n) }))?;
            Ok(EvalResult::Structured {
                summary: res["pretty"].as_str().unwrap_or("").to_string(),
                data: res.clone(),
                pods: vec![Pod::new("Prime Factorization", res)],
                latex: None,
                wolfram: None,
            })
        }
        "Divisors" | "EulerPhi" | "MoebiusMu" | "NextPrime" | "PrimePi" | "Prime" => {
            let n = wexpr_to_cas(need(0)?, session)?;
            let op_n = match head {
                "Divisors" => "divisors",
                "EulerPhi" => "totient",
                "MoebiusMu" => "mobius",
                "NextPrime" => "next_prime",
                "PrimePi" => "prime_pi",
                "Prime" => "nth_prime",
                _ => unreachable!(),
            };
            let n_val = if let Some(u) = n.as_i64() { json!(u) } else { json!(to_pretty(&n)) };
            let res = number_theory::dispatch_number_theory(op_n, &json!({ "n": n_val }))?;
            Ok(EvalResult::Structured {
                summary: res.to_string(),
                data: res.clone(),
                pods: vec![Pod::new(head, res)],
                latex: None,
                wolfram: None,
            })
        }
        "GCD" | "LCM" | "ExtendedGCD" => {
            let a = to_pretty(&wexpr_to_cas(need(0)?, session)?);
            let b = to_pretty(&wexpr_to_cas(need(1)?, session)?);
            let res = number_theory::dispatch_number_theory("extended_gcd", &json!({ "a": a, "b": b }))?;
            let sum = match head {
                "GCD" => res["gcd"].as_str().unwrap_or("").to_string(),
                "LCM" => res["lcm"].as_str().unwrap_or("").to_string(),
                _ => res.to_string(),
            };
            Ok(EvalResult::Structured {
                summary: sum,
                data: res.clone(),
                pods: vec![Pod::new(head, res)],
                latex: None,
                wolfram: None,
            })
        }
        "PowerMod" => {
            let a = to_pretty(&wexpr_to_cas(need(0)?, session)?);
            let e = to_pretty(&wexpr_to_cas(need(1)?, session)?);
            let m = to_pretty(&wexpr_to_cas(need(2)?, session)?);
            let res = number_theory::dispatch_number_theory("mod_pow", &json!({ "a": a, "exp": e, "modulus": m }))?;
            Ok(EvalResult::Structured {
                summary: res["result"].as_str().unwrap_or("").to_string(),
                data: res.clone(),
                pods: vec![Pod::new("PowerMod", res)],
                latex: None,
                wolfram: None,
            })
        }
        "Fibonacci" | "CatalanNumber" | "PartitionsP" | "BellB" => {
            let n = wexpr_to_cas(need(0)?, session)?.as_i64().ok_or_else(|| MathError::Parse("Expected non-negative integer.".into()))?;
            let kind = match head {
                "Fibonacci" => "fibonacci",
                "CatalanNumber" => "catalan",
                "PartitionsP" => "partitions",
                "BellB" => "bell",
                _ => unreachable!(),
            };
            let res = number_theory::dispatch_number_theory("combinatorics", &json!({ "kind": kind, "n": n }))?;
            Ok(EvalResult::Structured {
                summary: res["value"].as_str().unwrap_or("").to_string(),
                data: res.clone(),
                pods: vec![Pod::new(head, res)],
                latex: None,
                wolfram: None,
            })
        }

        // ---- Statistics on Wolfram Lists ----
        "Mean" | "Median" | "Variance" | "StandardDeviation" | "Total" => {
            let WExpr::List(items) = need(0)? else {
                return Err(MathError::Parse(format!("{head} expects a list {{...}}.")));
            };
            let data: Vec<f64> = items
                .iter()
                .map(|w| wexpr_to_cas(w, session)?.eval_f64(&HashMap::new()))
                .collect::<MathResult<_>>()?;
            let desc = stats::descriptive_stats(&data)?;
            let key = match head {
                "Mean" => "mean",
                "Median" => "median",
                "Variance" => "variance_sample",
                "StandardDeviation" => "std_sample",
                "Total" => "sum",
                _ => unreachable!(),
            };
            Ok(EvalResult::Structured {
                summary: desc[key].to_string(),
                data: json!({ key: desc[key], "full_stats": desc }),
                pods: vec![Pod::new(head, desc[key].clone())],
                latex: None,
                wolfram: None,
            })
        }

        // ---- Formal Verification Shortcuts ----
        "ProveInequality" => {
            let rel = wexpr_to_cas(need(0)?, session)?;
            let res = crate::formal::real_alg::run_prove_inequality(&json!({ "inequality": to_pretty(&rel) }))?;
            Ok(EvalResult::Structured {
                summary: res["status"].as_str().unwrap_or("").to_string(),
                data: res.clone(),
                pods: vec![Pod::new("Formal Inequality Proof", res)],
                latex: None,
                wolfram: None,
            })
        }
        "SMTProve" => {
            let goal_s = match need(0)? {
                WExpr::Str(s) => s.clone(),
                other => to_pretty(&wexpr_to_cas(other, session)?),
            };
            let res = crate::formal::smt_lra::run_smt_lra_lia(&json!({ "theorem": goal_s }), true)?;
            Ok(EvalResult::Structured {
                summary: res["status"].as_str().unwrap_or("").to_string(),
                data: res.clone(),
                pods: vec![Pod::new("Exact SMT Formal Proof", res)],
                latex: None,
                wolfram: None,
            })
        }

        // ---- Expanded Tool Shortcuts: Information Theory, DSP/Control, Abstract Algebra ----
        "Entropy" => {
            let (base, list_w) = if args.len() >= 2 {
                let b = wexpr_to_cas(&args[0], session)?.eval_f64(&HashMap::new())?;
                (b, &args[1])
            } else {
                (2.0, need(0)?)
            };
            let WExpr::List(items) = list_w else {
                return Err(MathError::Parse("Entropy expects a probability list {p1, p2, ...}.".into()));
            };
            let probs: Vec<f64> = items
                .iter()
                .map(|w| wexpr_to_cas(w, session)?.eval_f64(&HashMap::new()))
                .collect::<MathResult<_>>()?;
            let res = game_information::dispatch_game_info("entropy", &json!({ "probs": probs, "base": base }))?;
            Ok(EvalResult::Structured {
                summary: res["shannon_entropy"].to_string(),
                data: res.clone(),
                pods: vec![Pod::new("Shannon Entropy", res)],
                latex: None,
                wolfram: None,
            })
        }
        "Convolve" => {
            let (WExpr::List(xs), WExpr::List(ys)) = (need(0)?, need(1)?) else {
                return Err(MathError::Parse("Convolve expects two lists {x...}, {y...}.".into()));
            };
            let x: Vec<f64> = xs.iter().map(|w| wexpr_to_cas(w, session)?.eval_f64(&HashMap::new())).collect::<MathResult<_>>()?;
            let y: Vec<f64> = ys.iter().map(|w| wexpr_to_cas(w, session)?.eval_f64(&HashMap::new())).collect::<MathResult<_>>()?;
            let res = signal_control::dispatch_signal_control("convolution", &json!({ "x": x, "y": y, "mode": "full" }))?;
            Ok(EvalResult::Structured {
                summary: res["result"].to_string(),
                data: res.clone(),
                pods: vec![Pod::new("Convolution", res)],
                latex: None,
                wolfram: None,
            })
        }
        "RouthHurwitz" => {
            let WExpr::List(cs) = need(0)? else {
                return Err(MathError::Parse("RouthHurwitz expects polynomial coefficient list {a_n, ..., a_0}.".into()));
            };
            let den: Vec<String> = cs.iter().map(|w| Ok(to_pretty(&wexpr_to_cas(w, session)?))).collect::<MathResult<_>>()?;
            let res = signal_control::dispatch_signal_control("control_system", &json!({ "sub_op": "routh_hurwitz", "den": den }))?;
            Ok(EvalResult::Structured {
                summary: res["is_hurwitz_stable"].to_string(),
                data: res.clone(),
                pods: vec![Pod::new("Routh-Hurwitz Stability", res)],
                latex: None,
                wolfram: None,
            })
        }
        "PermutationOrder" | "PermutationCycles" => {
            let WExpr::List(ps) = need(0)? else {
                return Err(MathError::Parse(format!("{head} expects a 1-based permutation list {{...}}.")));
            };
            let perm: Vec<i64> = ps
                .iter()
                .map(|w| wexpr_to_cas(w, session)?.as_i64().ok_or_else(|| MathError::Parse("Expected integer entries.".into())))
                .collect::<MathResult<_>>()?;
            let res = abstract_algebra::dispatch_abstract_algebra("permutation_ops", &json!({ "perm": perm, "sub_op": "analyze" }))?;
            let sum = if head == "PermutationOrder" {
                res["order"].to_string()
            } else {
                res["cycle_notation"].as_str().unwrap_or("()").to_string()
            };
            Ok(EvalResult::Structured {
                summary: sum,
                data: res.clone(),
                pods: vec![Pod::new(head, res)],
                latex: None,
                wolfram: None,
            })
        }

        // ---- Cross-Domain Shortcuts: Finance, Chemistry, Crypto/Lattice, OR, Physics ----
        "BlackScholes" => {
            let s = wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?;
            let k = wexpr_to_cas(need(1)?, session)?.eval_f64(&HashMap::new())?;
            let t = wexpr_to_cas(need(2)?, session)?.eval_f64(&HashMap::new())?;
            let r = wexpr_to_cas(need(3)?, session)?.eval_f64(&HashMap::new())?;
            let sigma = wexpr_to_cas(need(4)?, session)?.eval_f64(&HashMap::new())?;
            let q = args
                .get(5)
                .map(|w| wexpr_to_cas(w, session).and_then(|e| e.eval_f64(&HashMap::new())))
                .transpose()?
                .unwrap_or(0.0);
            let res = financial_actuarial::dispatch_financial(
                "option_pricing",
                &json!({ "spot": s, "strike": k, "time": t, "rate": r, "volatility": sigma, "dividend": q }),
            )?;
            let summary = format!(
                "Call = {}, Put = {}",
                res["call"].as_f64().map(format_f64_clean).unwrap_or_default(),
                res["put"].as_f64().map(format_f64_clean).unwrap_or_default()
            );
            Ok(EvalResult::Structured {
                summary,
                data: res.clone(),
                pods: vec![Pod::new("Black-Scholes-Merton Pricing", res)],
                latex: None,
                wolfram: None,
            })
        }
        "BalanceEquation" => {
            let eq = match need(0)? {
                WExpr::Str(s) => s.clone(),
                other => to_pretty(&wexpr_to_cas(other, session)?),
            };
            let res = bio_chem_math::dispatch_bio_chem("stoichiometry_balance", &json!({ "equation": eq }))?;
            Ok(EvalResult::Structured {
                summary: res["balanced_equation"].as_str().unwrap_or("").to_string(),
                data: res.clone(),
                pods: vec![Pod::new("Balanced Chemical Equation", res)],
                latex: None,
                wolfram: None,
            })
        }
        "LLLReduce" => {
            let basis = wexpr_to_json_matrix(need(0)?, session)?;
            let delta = args
                .get(1)
                .map(|w| wexpr_to_cas(w, session).and_then(|e| e.eval_f64(&HashMap::new())))
                .transpose()?
                .unwrap_or(0.75);
            let res = crypto_lattice::dispatch_crypto("lattice_lll", &json!({ "basis": basis, "delta": delta }))?;
            Ok(EvalResult::Structured {
                summary: res["reduced_basis"].to_string(),
                data: res.clone(),
                pods: vec![Pod::new("LLL Reduced Lattice Basis", res)],
                latex: None,
                wolfram: None,
            })
        }
        "HungarianAssignment" => {
            let cost = wexpr_to_json_matrix(need(0)?, session)?;
            let res = operations_research::dispatch_or("assignment_hungarian", &json!({ "cost_matrix": cost }))?;
            Ok(EvalResult::Structured {
                summary: res["total_cost"].to_string(),
                data: res.clone(),
                pods: vec![Pod::new("Hungarian Optimal Assignment", res)],
                latex: None,
                wolfram: None,
            })
        }
        "LorentzFactor" => {
            let v = wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?;
            let payload = if v.abs() < 1.0 {
                json!({ "beta": v })
            } else {
                json!({ "velocity_mps": v })
            };
            let res = physics_engineering::dispatch_physics_eng("special_relativity", &payload)?;
            Ok(EvalResult::Structured {
                summary: res["gamma"].as_f64().map(format_f64_clean).unwrap_or_default(),
                data: res.clone(),
                pods: vec![Pod::new("Lorentz Factor & Special Relativity", res)],
                latex: None,
                wolfram: None,
            })
        }

        // ---- AI / Deep Learning / RL / Optimal Transport Shortcuts ----
        "Softmax" => {
            let WExpr::List(items) = need(0)? else {
                return Err(MathError::Parse("Softmax expects a list {z1, z2, ...}.".into()));
            };
            let xs: Vec<f64> = items
                .iter()
                .map(|w| wexpr_to_cas(w, session)?.eval_f64(&HashMap::new()))
                .collect::<MathResult<_>>()?;
            let probs = crate::engines::deep_learning::softmax_slice(&xs);
            let res = json!({ "activation": "softmax", "output": probs });
            Ok(EvalResult::Structured {
                summary: format!("{:?}", res["output"]),
                data: res.clone(),
                pods: vec![Pod::new("Softmax", res)],
                latex: None,
                wolfram: None,
            })
        }
        "GELU" => {
            let x = wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?;
            Ok(EvalResult::Symbolic(Expr::float(crate::engines::deep_learning::gelu_exact(x))))
        }
        "SiLU" | "Swish" => {
            let x = wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?;
            Ok(EvalResult::Symbolic(Expr::float(crate::engines::deep_learning::silu_val(x))))
        }
        "PassAtK" => {
            let n = wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?.round() as u64;
            let c = wexpr_to_cas(need(1)?, session)?.eval_f64(&HashMap::new())?.round() as u64;
            let k = wexpr_to_cas(need(2)?, session)?.eval_f64(&HashMap::new())?.round() as u64;
            Ok(EvalResult::Symbolic(Expr::float(crate::engines::rl_ai::pass_at_k_exact(n, c.min(n), k))))
        }
        "ChinchillaLoss" => {
            let n = wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?;
            let d = wexpr_to_cas(need(1)?, session)?.eval_f64(&HashMap::new())?;
            let res = crate::engines::deep_learning::dispatch_deep_learning(
                "llm_scaling_memory",
                &json!({ "sub_op": "chinchilla", "params": n, "tokens": d }),
            )?;
            let loss = res["predicted_loss"].as_f64().unwrap_or(f64::NAN);
            Ok(EvalResult::Symbolic(Expr::float(loss)))
        }
        "Wasserstein1D" => {
            let (WExpr::List(u_items), WExpr::List(v_items)) = (need(0)?, need(1)?) else {
                return Err(MathError::Parse("Wasserstein1D expects two lists {u...}, {v...}.".into()));
            };
            let u: Vec<f64> = u_items
                .iter()
                .map(|w| wexpr_to_cas(w, session)?.eval_f64(&HashMap::new()))
                .collect::<MathResult<_>>()?;
            let v: Vec<f64> = v_items
                .iter()
                .map(|w| wexpr_to_cas(w, session)?.eval_f64(&HashMap::new()))
                .collect::<MathResult<_>>()?;
            let (w1, w2) = crate::engines::bayesian_causal::wasserstein_1d_exact(&u, &v, None, None)?;
            let res = json!({ "wasserstein_1": w1, "wasserstein_2": w2 });
            Ok(EvalResult::Structured {
                summary: format_f64_clean(w1),
                data: res.clone(),
                pods: vec![Pod::new("1D Wasserstein Distance", res)],
                latex: None,
                wolfram: None,
            })
        }

        // ---- Deeper CAS & Functional Wolfram Built-ins ----
        "FullSimplify" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            Ok(EvalResult::Symbolic(full_simplify(&e)))
        }
        "TrigSimplify" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            Ok(EvalResult::Symbolic(trig_simplify(&e)))
        }
        "TrigReduce" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            Ok(EvalResult::Symbolic(trig_reduce(&e)))
        }
        "PowerExpand" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            Ok(EvalResult::Symbolic(power_expand(&e)))
        }
        "LogCombine" => {
            let e = wexpr_to_cas(need(0)?, session)?;
            Ok(EvalResult::Symbolic(log_combine(&e)))
        }
        "Range" => {
            let (start, end, step) = match args.len() {
                1 => (1.0, wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?, 1.0),
                2 => (
                    wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?,
                    wexpr_to_cas(need(1)?, session)?.eval_f64(&HashMap::new())?,
                    1.0,
                ),
                _ => (
                    wexpr_to_cas(need(0)?, session)?.eval_f64(&HashMap::new())?,
                    wexpr_to_cas(need(1)?, session)?.eval_f64(&HashMap::new())?,
                    wexpr_to_cas(need(2)?, session)?.eval_f64(&HashMap::new())?,
                ),
            };
            if step == 0.0 {
                return Err(MathError::Domain("Range step cannot be 0.".into()));
            }
            let mut items = Vec::new();
            let mut cur = start;
            while (step > 0.0 && cur <= end + 1e-12) || (step < 0.0 && cur >= end - 1e-12) {
                if items.len() >= 1000 {
                    return Err(MathError::Safety("Range capped at 1000 elements.".into()));
                }
                if (cur - cur.round()).abs() < 1e-12 {
                    items.push(Expr::int(cur.round() as i64));
                } else {
                    items.push(Expr::float(cur));
                }
                cur += step;
            }
            Ok(EvalResult::Symbolic(Expr::List(items)))
        }
        "Table" => {
            let body_w = need(0)?;
            let WExpr::List(spec) = need(1)? else {
                return Err(MathError::Parse("Table requires iterator spec {i, n} or {i, a, b}.".into()));
            };
            let (var, start, end, step) = match spec.len() {
                2 => (
                    extract_sym(&spec[0])?,
                    1.0,
                    wexpr_to_cas(&spec[1], session)?.eval_f64(&HashMap::new())?,
                    1.0,
                ),
                3 => (
                    extract_sym(&spec[0])?,
                    wexpr_to_cas(&spec[1], session)?.eval_f64(&HashMap::new())?,
                    wexpr_to_cas(&spec[2], session)?.eval_f64(&HashMap::new())?,
                    1.0,
                ),
                4 => (
                    extract_sym(&spec[0])?,
                    wexpr_to_cas(&spec[1], session)?.eval_f64(&HashMap::new())?,
                    wexpr_to_cas(&spec[2], session)?.eval_f64(&HashMap::new())?,
                    wexpr_to_cas(&spec[3], session)?.eval_f64(&HashMap::new())?,
                ),
                _ => return Err(MathError::Parse("Table spec must be {i, n}, {i, a, b}, or {i, a, b, step}.".into())),
            };
            if step == 0.0 {
                return Err(MathError::Domain("Table step cannot be 0.".into()));
            }
            let body = wexpr_to_cas(body_w, session)?;
            let mut items = Vec::new();
            let mut cur = start;
            while (step > 0.0 && cur <= end + 1e-12) || (step < 0.0 && cur >= end - 1e-12) {
                if items.len() >= 1000 {
                    return Err(MathError::Safety("Table capped at 1000 elements.".into()));
                }
                let val_e = if (cur - cur.round()).abs() < 1e-12 {
                    Expr::int(cur.round() as i64)
                } else {
                    Expr::float(cur)
                };
                items.push(simplify(&body.subs_one(&var, &val_e)));
                cur += step;
            }
            Ok(EvalResult::Symbolic(Expr::List(items)))
        }
        "Map" => {
            let fn_w = need(0)?;
            let list_res = eval_wexpr(need(1)?, session, default_digits)?;
            let EvalResult::Symbolic(Expr::List(items)) = list_res else {
                return Err(MathError::Parse("Map expects a list as second argument.".into()));
            };
            let head_name = extract_sym(fn_w)?;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let item_w = match item {
                    Expr::Rat(r) if r.is_integer() => WExpr::Int(r.numer().to_string()),
                    other => WExpr::Sym(to_wolfram(&other)),
                };
                match eval_wolfram_call(&head_name, &[item_w], session, default_digits)? {
                    EvalResult::Symbolic(e) => out.push(e),
                    EvalResult::Structured { summary, .. } => {
                        out.push(parse_expr(&summary).unwrap_or(Expr::Sym(summary)));
                    }
                }
            }
            Ok(EvalResult::Symbolic(Expr::List(out)))
        }
        "Length" => {
            let EvalResult::Symbolic(Expr::List(items)) = eval_wexpr(need(0)?, session, default_digits)? else {
                return Err(MathError::Parse("Length expects a list.".into()));
            };
            Ok(EvalResult::Symbolic(Expr::int(items.len() as i64)))
        }
        "First" => {
            let EvalResult::Symbolic(Expr::List(items)) = eval_wexpr(need(0)?, session, default_digits)? else {
                return Err(MathError::Parse("First expects a list.".into()));
            };
            items.into_iter().next().map(EvalResult::Symbolic).ok_or_else(|| MathError::Domain("Empty list.".into()))
        }
        "Last" => {
            let EvalResult::Symbolic(Expr::List(items)) = eval_wexpr(need(0)?, session, default_digits)? else {
                return Err(MathError::Parse("Last expects a list.".into()));
            };
            items.into_iter().last().map(EvalResult::Symbolic).ok_or_else(|| MathError::Domain("Empty list.".into()))
        }
        "Reverse" => {
            let EvalResult::Symbolic(Expr::List(mut items)) = eval_wexpr(need(0)?, session, default_digits)? else {
                return Err(MathError::Parse("Reverse expects a list.".into()));
            };
            items.reverse();
            Ok(EvalResult::Symbolic(Expr::List(items)))
        }
        "Sort" => {
            let EvalResult::Symbolic(Expr::List(mut items)) = eval_wexpr(need(0)?, session, default_digits)? else {
                return Err(MathError::Parse("Sort expects a list.".into()));
            };
            items.sort_by(|a, b| {
                let fa = a.eval_f64(&HashMap::new()).unwrap_or(f64::NAN);
                let fb = b.eval_f64(&HashMap::new()).unwrap_or(f64::NAN);
                if fa.is_finite() && fb.is_finite() {
                    fa.total_cmp(&fb)
                } else {
                    to_pretty(a).cmp(&to_pretty(b))
                }
            });
            Ok(EvalResult::Symbolic(Expr::List(items)))
        }
        "Flatten" => {
            fn flat_into(e: Expr, out: &mut Vec<Expr>) {
                match e {
                    Expr::List(xs) => { for x in xs { flat_into(x, out); } }
                    Expr::Matrix(rs) => { for r in rs { for x in r { flat_into(x, out); } } }
                    other => out.push(other),
                }
            }
            let EvalResult::Symbolic(e) = eval_wexpr(need(0)?, session, default_digits)? else {
                return Err(MathError::Parse("Flatten expects a list or matrix.".into()));
            };
            let mut out = Vec::new();
            flat_into(e, &mut out);
            Ok(EvalResult::Symbolic(Expr::List(out)))
        }
        "Take" => {
            let EvalResult::Symbolic(Expr::List(items)) = eval_wexpr(need(0)?, session, default_digits)? else {
                return Err(MathError::Parse("Take expects a list.".into()));
            };
            let n = wexpr_to_cas(need(1)?, session)?.as_i64().ok_or_else(|| MathError::Parse("Take expects integer count.".into()))?;
            let out = if n >= 0 {
                items.into_iter().take(n as usize).collect()
            } else {
                let k = (-n) as usize;
                let start = items.len().saturating_sub(k);
                items.into_iter().skip(start).collect()
            };
            Ok(EvalResult::Symbolic(Expr::List(out)))
        }
        "Drop" => {
            let EvalResult::Symbolic(Expr::List(items)) = eval_wexpr(need(0)?, session, default_digits)? else {
                return Err(MathError::Parse("Drop expects a list.".into()));
            };
            let n = wexpr_to_cas(need(1)?, session)?.as_i64().ok_or_else(|| MathError::Parse("Drop expects integer count.".into()))?;
            let out = if n >= 0 {
                items.into_iter().skip(n as usize).collect()
            } else {
                let k = (-n) as usize;
                let keep = items.len().saturating_sub(k);
                items.into_iter().take(keep).collect()
            };
            Ok(EvalResult::Symbolic(Expr::List(out)))
        }
        "Dot" => {
            let a = simplify(&wexpr_to_cas(need(0)?, session)?);
            let b = simplify(&wexpr_to_cas(need(1)?, session)?);
            match (a, b) {
                (Expr::List(va), Expr::List(vb)) => {
                    if va.len() != vb.len() {
                        return Err(MathError::Dimension("Vector lengths must match for Dot product.".into()));
                    }
                    let sum = Expr::Add(va.into_iter().zip(vb).map(|(x, y)| Expr::mul(x, y)).collect());
                    Ok(EvalResult::Symbolic(simplify(&sum)))
                }
                (Expr::Matrix(ma), Expr::Matrix(mb)) => {
                    let ja: Value = Value::Array(ma.iter().map(|r| Value::Array(r.iter().map(|c| json!(to_pretty(c))).collect())).collect());
                    let jb: Value = Value::Array(mb.iter().map(|r| Value::Array(r.iter().map(|c| json!(to_pretty(c))).collect())).collect());
                    let res = linalg::dispatch_linalg("multiply", &json!({ "matrix": ja, "matrix_b": jb }))?;
                    Ok(EvalResult::Structured {
                        summary: res.to_string(),
                        data: res.clone(),
                        pods: vec![Pod::new("Dot Product (Matrix)", res)],
                        latex: None,
                        wolfram: None,
                    })
                }
                _ => Err(MathError::Dimension("Dot expects two vectors or two matrices.".into())),
            }
        }
        "Binomial" => {
            let n = wexpr_to_cas(need(0)?, session)?.as_i64().ok_or_else(|| MathError::Parse("Binomial expects integer n.".into()))?;
            let k = wexpr_to_cas(need(1)?, session)?.as_i64().ok_or_else(|| MathError::Parse("Binomial expects integer k.".into()))?;
            let res = number_theory::dispatch_number_theory("combinatorics", &json!({ "kind": "binomial", "n": n, "k": k }))?;
            let bi = res["value"].as_str().unwrap_or("0").parse::<BigInt>().unwrap_or_default();
            Ok(EvalResult::Symbolic(Expr::bigint(bi)))
        }
        "Factorial" => {
            let n = wexpr_to_cas(need(0)?, session)?.as_i64().ok_or_else(|| MathError::Parse("Factorial expects non-negative integer.".into()))?;
            if !(0..=2000).contains(&n) {
                return Err(MathError::Safety("Factorial n must be in 0..=2000.".into()));
            }
            let mut acc = BigInt::from(1u8);
            for i in 2..=(n as u64) {
                acc *= i;
            }
            Ok(EvalResult::Symbolic(Expr::bigint(acc)))
        }
        "PolynomialQuotient" | "PolynomialRemainder" | "PolynomialGCD" => {
            let p1e = wexpr_to_cas(need(0)?, session)?;
            let p2e = wexpr_to_cas(need(1)?, session)?;
            let var = args.get(2).and_then(|w| extract_sym(w).ok()).unwrap_or_else(|| "x".into());
            let p1 = Poly::from_expr(&p1e, &var).ok_or_else(|| MathError::Domain("First arg is not a rational polynomial.".into()))?;
            let p2 = Poly::from_expr(&p2e, &var).ok_or_else(|| MathError::Domain("Second arg is not a rational polynomial.".into()))?;
            if head == "PolynomialGCD" {
                Ok(EvalResult::Symbolic(p1.gcd(&p2).to_expr(&var)))
            } else {
                let (q, r) = p1.div_rem(&p2)?;
                Ok(EvalResult::Symbolic(if head == "PolynomialQuotient" { q.to_expr(&var) } else { r.to_expr(&var) }))
            }
        }
        "Coefficient" => {
            let p_e = wexpr_to_cas(need(0)?, session)?;
            let var = extract_sym(need(1)?)?;
            let deg = args.get(2).and_then(|w| wexpr_to_cas(w, session).ok()).and_then(|e| e.as_i64()).unwrap_or(1) as usize;
            let p = Poly::from_expr(&p_e, &var).ok_or_else(|| MathError::Domain("Expression is not a rational polynomial.".into()))?;
            let c = p.coeffs.get(deg).cloned().unwrap_or_else(|| num_rational::BigRational::from_integer(BigInt::from(0)));
            Ok(EvalResult::Symbolic(Expr::Rat(c)))
        }
        "Exponent" => {
            let p_e = wexpr_to_cas(need(0)?, session)?;
            let var = extract_sym(need(1)?)?;
            let p = Poly::from_expr(&p_e, &var).ok_or_else(|| MathError::Domain("Expression is not a rational polynomial.".into()))?;
            Ok(EvalResult::Symbolic(Expr::int(p.degree() as i64)))
        }
        "DSolve" => {
            // Simple textual adapter for DSolve[a*y'' + b*y' + c*y == g, y, x] or DSolve[y' + p*y == q, y, x]
            let ode_w = need(0)?;
            let var = args.get(2).and_then(|w| extract_sym(w).ok()).unwrap_or_else(|| "x".into());
            let ode_s = match ode_w {
                WExpr::Str(s) => s.clone(),
                other => to_pretty(&wexpr_to_cas(other, session)?),
            };
            let normalized = ode_s.replace(' ', "").replace("[x]", "").replace("[t]", "");
            let (lhs_s, rhs_s) = normalized
                .split_once("==")
                .or_else(|| normalized.split_once('='))
                .ok_or_else(|| MathError::Parse("DSolve expects an ODE equation like y'' + y == 0.".into()))?;
            if lhs_s.contains("y''") {
                // Extract coeffs of y'', y', y via polynomial in placeholder symbols
                let sub_s = lhs_s.replace("y''", "__Y2").replace("y'", "__Y1").replace('y', "__Y0");
                let lhs_e = expand(&parse_expr(&sub_s)?);
                let rhs_e = parse_expr(rhs_s)?;
                let a = Poly::from_expr(&lhs_e, "__Y2").and_then(|p| p.coeffs.get(1).cloned()).map(Expr::Rat).unwrap_or_else(Expr::zero);
                let b = Poly::from_expr(&lhs_e, "__Y1").and_then(|p| p.coeffs.get(1).cloned()).map(Expr::Rat).unwrap_or_else(Expr::zero);
                let c = Poly::from_expr(&lhs_e, "__Y0").and_then(|p| p.coeffs.get(1).cloned()).map(Expr::Rat).unwrap_or_else(Expr::zero);
                let (sol, steps) = crate::cas::calculus::solve_ode_second_order_const(&a, &b, &c, Some(&rhs_e), &var, None)?;
                Ok(EvalResult::Structured {
                    summary: to_pretty(&sol),
                    data: json!({ "solution": to_pretty(&sol), "steps": steps }),
                    pods: vec![Pod::new("ODE Solution", to_pretty(&sol)).with_latex(to_latex(&sol))],
                    latex: Some(to_latex(&sol)),
                    wolfram: Some(to_wolfram(&sol)),
                })
            } else if lhs_s.contains("y'") {
                let sub_s = lhs_s.replace("y'", "__Y1").replace('y', "__Y0");
                let lhs_e = expand(&parse_expr(&sub_s)?);
                let rhs_e = parse_expr(rhs_s)?;
                let p_e = simplify(&lhs_e.subs_one("__Y1", &Expr::zero()).subs_one("__Y0", &Expr::one()));
                let (sol, steps) = crate::cas::calculus::solve_ode_first_order_linear(&p_e, &rhs_e, &var, None)?;
                Ok(EvalResult::Structured {
                    summary: to_pretty(&sol),
                    data: json!({ "solution": to_pretty(&sol), "steps": steps }),
                    pods: vec![Pod::new("ODE Solution", to_pretty(&sol)).with_latex(to_latex(&sol))],
                    latex: Some(to_latex(&sol)),
                    wolfram: Some(to_wolfram(&sol)),
                })
            } else {
                Err(MathError::Parse("DSolve expects y' or y'' in LHS equation; for separable/Euler-Cauchy use diff_equations.".into()))
            }
        }

        // ---- Default: treat as symbolic math function or user-defined function ----
        _ => {
            let cas = simplify(&wexpr_to_cas(&WExpr::Call(head.to_string(), args.to_vec()), session)?);
            Ok(EvalResult::Symbolic(cas))
        }
    }
}

/// Build a rich Wolfram|Alpha-style response with automatic contextual Pods for any symbolic Expr.
fn build_expr_response(
    input: &str,
    expr: &Expr,
    include_pods: bool,
    digits: usize,
    sref: String,
    start: Instant,
) -> KernelResponse {
    let pretty = to_pretty(expr);
    let latex = to_latex(expr);
    let wolfram = to_wolfram(expr);
    let approx = expr.try_approx_string();

    let mut pods = Vec::new();
    pods.push(Pod::new("Result", pretty.as_str()).with_latex(&latex).with_wolfram(&wolfram));

    if include_pods {
        // 1. Constant numeric decimal pod
        if expr.is_constant() && !matches!(expr, Expr::List(_) | Expr::Matrix(_) | Expr::Rel(_, _, _)) {
            if let Ok(hp) = precision::eval_expr_arbitrary_precision(expr, digits.clamp(15, 50)) {
                let hps = hp.to_string();
                if hps != pretty {
                    pods.push(Pod::new(format!("Decimal Approximation ({} digits)", digits.clamp(15, 50)), hps));
                }
            } else if let Some(ref a) = approx
                && a != &pretty
            {
                pods.push(Pod::new("Decimal Approximation", a.as_str()));
            }
        }

        // 2. Integer properties pod (just like Wolfram|Alpha!)
        if let Expr::Rat(r) = expr
            && r.is_integer()
            && r.numer().is_positive()
            && let Some(n_u64) = r.numer().to_u64()
            && (2..=10_000_000_000_000).contains(&n_u64)
        {
            let bi = r.numer().clone();
            if let Ok(facs) = number_theory::factor_integer(&bi) {
                let fac_str = facs
                    .iter()
                    .map(|(p, &e)| if e == 1 { p.to_string() } else { format!("{p}^{e}") })
                    .collect::<Vec<_>>()
                    .join(" * ");
                let is_prime_val = facs.len() == 1 && facs.values().next() == Some(&1);
                let mut totient = BigInt::from(1u8);
                for (p, &e) in &facs {
                    let pe_minus_1 = p.pow(e.saturating_sub(1));
                    totient *= pe_minus_1 * (p - 1u32);
                }
                pods.push(Pod::new(
                    "Number Theory Properties",
                    json!({
                        "prime_factorization": fac_str,
                        "is_prime": is_prime_val,
                        "binary": format!("0b{:b}", n_u64),
                        "hexadecimal": format!("0x{:X}", n_u64),
                        "totient": totient.to_string(),
                    }),
                ));
            }
        }

        // 3. Single-variable symbolic expression pods: Factored, Expanded, Roots, Derivative, Integral!
        let vars = expr.free_symbols();
        if vars.len() == 1 && !matches!(expr, Expr::Rel(_, _, _) | Expr::List(_) | Expr::Matrix(_)) {
            let var = vars.into_iter().next().unwrap();
            let fac = factor(expr, Some(&var));
            let fac_s = to_pretty(&fac);
            if fac_s != pretty {
                pods.push(Pod::new("Factored Form", fac_s.as_str()).with_latex(to_latex(&fac)).with_wolfram(to_wolfram(&fac)));
            }
            let exp = expand(expr);
            let exp_s = to_pretty(&exp);
            if exp_s != pretty && exp_s != fac_s {
                pods.push(Pod::new("Expanded Form", exp_s.as_str()).with_latex(to_latex(&exp)));
            }
            if Poly::from_expr(expr, &var).is_some_and(|p| p.degree() >= 1 && p.degree() <= 6)
                && let Ok((roots, _)) = solve_equation(expr, &var)
            {
                pods.push(Pod::new(
                    "Roots",
                    roots.iter().map(|r| format!("{var} = {}", to_pretty(r))).collect::<Vec<_>>(),
                ));
            }
            if let Ok(d) = differentiate(expr, &var) {
                pods.push(Pod::new(format!("Derivative (d/d{var})"), to_pretty(&d)).with_latex(to_latex(&d)));
            }
            if let Ok(iv) = integrate(expr, &var) {
                let s = format!("{} + C", to_pretty(&iv));
                pods.push(Pod::new(format!("Indefinite Integral (∫ d{var})"), s).with_latex(format!("{} + C", to_latex(&iv))));
            }
        }

        // 4. Matrix auto-properties pod
        if let Expr::Matrix(rows) = expr {
            let mval = Value::Array(
                rows.iter()
                    .map(|r| Value::Array(r.iter().map(|c| json!(to_pretty(c))).collect()))
                    .collect(),
            );
            if let Ok(dmat) = linalg::parse_f64_matrix(&mval) {
                pods.push(Pod::new("Matrix Properties", linalg::matrix_properties(&dmat)));
            }
        }
    }

    let mut resp = KernelResponse::ok("wolfram", "eval", pretty.as_str())
        .with_input(input)
        .with_exact(pretty.as_str())
        .with_latex(latex)
        .with_wolfram(wolfram)
        .with_pods(pods)
        .with_session_ref(sref)
        .with_elapsed(start);
    if let Some(a) = approx {
        resp = resp.with_approx(a);
    }
    resp
}
