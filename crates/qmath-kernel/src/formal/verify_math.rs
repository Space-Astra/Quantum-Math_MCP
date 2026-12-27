//! Dedicated Mathematical Claim & Derivation Verification Engine (`verify_math`).
//!
//! Provides rigorous multi-stage verification for AI-generated mathematical results:
//! 1. `verify_equivalence`: Exact CAS / Trig / Log / Power proof + deterministic domain falsification
//! 2. `verify_integral`: Exact differentiation check (indefinite) & symbolic+quadrature cross-check (definite)
//! 3. `verify_ode`: Symbolic substitution of `y`, `y'`, `y''` into ODE + initial condition audit
//! 4. `verify_eigen`: Exact symbolic/rational check of `A*v = λ*v` with non-zero eigenvector guard

use std::collections::{BTreeSet, HashMap};

use serde_json::{Value, json};

use crate::cas::calculus::{definite_integrate, differentiate};
use crate::cas::expr::Expr;
use crate::cas::format::to_pretty;
use crate::cas::parser::parse_expr;
use crate::cas::simplify::{
    cancel, expand, full_simplify, log_combine, power_expand, simplify, trig_expand, trig_simplify,
};
use crate::engines::calculus_num;
use crate::safety::{MathError, MathResult};

fn exact_zero_check(diff: &Expr) -> Option<&'static str> {
    let s1 = cancel(&expand(&simplify(diff)), None);
    if s1.is_zero() {
        return Some("exact_cancel_expand");
    }
    let s2 = full_simplify(diff);
    if s2.is_zero() {
        return Some("exact_full_simplify");
    }
    let s3 = simplify(&trig_simplify(&s2));
    if s3.is_zero() {
        return Some("exact_trig_simplify");
    }
    let s4 = cancel(&expand(&simplify(&trig_expand(diff))), None);
    if s4.is_zero() {
        return Some("exact_trig_expand");
    }
    let s5 = simplify(&log_combine(&power_expand(diff)));
    if s5.is_zero() {
        return Some("exact_log_power_combine");
    }
    None
}

fn collect_vars(e: &Expr, out: &mut BTreeSet<String>) {
    match e {
        Expr::Sym(s) => {
            if !matches!(s.as_str(), "pi" | "e" | "i" | "inf" | "oo" | "Infinity" | "C" | "C1" | "C2") {
                out.insert(s.clone());
            }
        }
        Expr::Add(xs) | Expr::Mul(xs) | Expr::List(xs) => {
            for x in xs {
                collect_vars(x, out);
            }
        }
        Expr::Pow(a, b) => {
            collect_vars(a, out);
            collect_vars(b, out);
        }
        Expr::Call(_, args) => {
            for a in args {
                collect_vars(a, out);
            }
        }
        _ => {}
    }
}

fn domain_samples(domain: &str) -> &'static [f64] {
    match domain {
        "positive" => &[0.37, 0.73, 1.19, 1.83, 2.61, 3.47, 5.13],
        "integer" => &[-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0],
        _ => &[-2.37, -1.19, -0.43, 0.37, 0.89, 1.43, 2.71],
    }
}

fn build_probe_points(vars: &[String], domain: &str, max_points: usize) -> Vec<HashMap<String, f64>> {
    let vals = domain_samples(domain);
    if vars.is_empty() {
        return vec![HashMap::new()];
    }
    if vars.len() == 1 {
        return vals
            .iter()
            .take(max_points)
            .map(|&v| {
                let mut m = HashMap::new();
                m.insert(vars[0].clone(), v);
                m
            })
            .collect();
    }
    let mut pts = Vec::new();
    for k in 0..max_points.min(18) {
        let mut m = HashMap::new();
        for (i, v) in vars.iter().enumerate() {
            let idx = (k * 3 + i * 2 + 1) % vals.len();
            m.insert(v.clone(), vals[idx]);
        }
        pts.push(m);
    }
    pts
}

pub fn run_verify_equivalence(params: &Value) -> MathResult<Value> {
    let lhs_s = params["lhs"].as_str().ok_or_else(|| MathError::Parse("Provide 'lhs' expression.".into()))?;
    let rhs_s = params["rhs"].as_str().ok_or_else(|| MathError::Parse("Provide 'rhs' expression.".into()))?;
    let domain = params["domain"].as_str().unwrap_or("real").to_lowercase();

    let lhs = parse_expr(lhs_s)?;
    let rhs = parse_expr(rhs_s)?;
    let diff = Expr::sub(lhs.clone(), rhs.clone());

    if let Some(method) = exact_zero_check(&diff) {
        return Ok(json!({
            "status": "PROVED_EQUIVALENT",
            "valid": true,
            "is_exact": true,
            "method": method,
            "lhs": to_pretty(&lhs),
            "rhs": to_pretty(&rhs),
            "residual": "0",
        }));
    }

    // Stage 2: Deterministic numeric falsification over domain
    let vars: Vec<String> = if let Some(arr) = params["variables"].as_array() {
        arr.iter().filter_map(Value::as_str).map(String::from).collect()
    } else {
        let mut vs = BTreeSet::new();
        collect_vars(&lhs, &mut vs);
        collect_vars(&rhs, &mut vs);
        vs.into_iter().collect()
    };

    let probes = build_probe_points(&vars, &domain, 16);
    let mut matched = 0usize;
    for env in probes {
        if let (Ok(lv), Ok(rv)) = (lhs.eval_f64(&env), rhs.eval_f64(&env))
            && lv.is_finite()
            && rv.is_finite()
        {
            let adiff = (lv - rv).abs();
            let tol = 1e-7 * (1.0 + lv.abs() + rv.abs());
            if adiff > tol {
                return Ok(json!({
                    "status": "REFUTED",
                    "valid": false,
                    "is_exact": true,
                    "method": "concrete_counterexample",
                    "domain": domain,
                    "counterexample": {
                        "point": env,
                        "lhs_value": lv,
                        "rhs_value": rv,
                        "abs_diff": adiff,
                    },
                }));
            }
            matched += 1;
        }
    }

    let residual = full_simplify(&diff);
    Ok(json!({
        "status": "NUMERICALLY_CONSISTENT_UNPROVED",
        "valid": null,
        "is_exact": false,
        "method": "numeric_probe_only",
        "domain": domain,
        "probes_matched": matched,
        "residual": to_pretty(&residual),
    }))
}

pub fn run_verify_integral(params: &Value) -> MathResult<Value> {
    let integrand_s = params["integrand"].as_str().ok_or_else(|| MathError::Parse("Provide 'integrand' expression.".into()))?;
    let var = params["variable"].as_str().unwrap_or("x");
    let integrand = parse_expr(integrand_s)?;

    // Definite integral verification when bounds + claimed_value are provided
    if params.get("lower").is_some() && params.get("upper").is_some() && params.get("claimed_value").is_some() {
        let lower_s = val_to_str(&params["lower"])?;
        let upper_s = val_to_str(&params["upper"])?;
        let claimed_s = val_to_str(&params["claimed_value"])?;
        let claimed_e = parse_expr(&claimed_s)?;

        let sym_res = definite_integrate(&integrand, var, &parse_expr(&lower_s)?, &parse_expr(&upper_s)?);
        let sym_match = sym_res.as_ref().ok().and_then(|val| {
            let d = Expr::sub(val.clone(), claimed_e.clone());
            exact_zero_check(&d).map(|m| (val.clone(), m))
        });

        let a_f = parse_expr(&lower_s)?.eval_f64(&HashMap::new());
        let b_f = parse_expr(&upper_s)?.eval_f64(&HashMap::new());
        let c_f = claimed_e.eval_f64(&HashMap::new());
        let num_val = if let (Ok(a), Ok(b)) = (a_f, b_f)
            && a.is_finite()
            && b.is_finite()
        {
            calculus_num::quad_adaptive(
                &|xv: f64| {
                    let mut env = HashMap::new();
                    env.insert(var.to_string(), xv);
                    integrand.eval_f64(&env)
                },
                a,
                b,
                1e-10,
            )
            .ok()
            .map(|(v, _)| v)
        } else {
            None
        };

        if let Some((sym_val, method)) = sym_match {
            return Ok(json!({
                "status": "PROVED",
                "valid": true,
                "is_exact": true,
                "kind": "definite",
                "method": method,
                "symbolic_value": to_pretty(&sym_val),
                "numeric_quad": num_val,
                "claimed_value": to_pretty(&claimed_e),
            }));
        }

        if let (Some(nv), Ok(cv)) = (num_val, c_f)
            && nv.is_finite()
            && cv.is_finite()
        {
            let err = (nv - cv).abs();
            let tol = 1e-6 * (1.0 + nv.abs() + cv.abs());
            if err > tol {
                return Ok(json!({
                    "status": "REFUTED",
                    "valid": false,
                    "is_exact": false,
                    "kind": "definite",
                    "method": "numeric_quadrature_discrepancy",
                    "numeric_quad": nv,
                    "claimed_numeric": cv,
                    "abs_diff": err,
                }));
            }
            return Ok(json!({
                "status": "NUMERICALLY_VERIFIED",
                "valid": null,
                "is_exact": false,
                "kind": "definite",
                "method": "numeric_quadrature",
                "numeric_quad": nv,
                "claimed_numeric": cv,
                "abs_diff": err,
            }));
        }
        return Err(MathError::Eval("Could not verify definite integral symbolically or numerically.".into()));
    }

    // Indefinite integral verification: d/dx(antiderivative) == integrand
    let anti_s = params["antiderivative"].as_str().ok_or_else(|| MathError::Parse("Provide 'antiderivative' for indefinite integral verification (or 'lower'/'upper'/'claimed_value' for definite).".into()))?;
    let anti = parse_expr(anti_s)?;
    let deriv = simplify(&differentiate(&anti, var)?);
    let eq_res = run_verify_equivalence(&json!({
        "lhs": to_pretty(&deriv),
        "rhs": to_pretty(&integrand),
        "variables": [var],
        "domain": params["domain"].as_str().unwrap_or("positive"),
    }))?;
    let status = match eq_res["status"].as_str() {
        Some("PROVED_EQUIVALENT") => "PROVED",
        Some("REFUTED") => "REFUTED",
        _ => "NUMERICALLY_CONSISTENT_UNPROVED",
    };
    Ok(json!({
        "status": status,
        "valid": eq_res["valid"],
        "is_exact": eq_res["is_exact"],
        "kind": "indefinite",
        "method": eq_res["method"],
        "derivative_computed": to_pretty(&deriv),
        "integrand": to_pretty(&integrand),
        "residual": eq_res["residual"],
        "counterexample": eq_res["counterexample"],
    }))
}

pub fn run_verify_ode(params: &Value) -> MathResult<Value> {
    let var = params["variable"].as_str().unwrap_or("x");
    let func = params["function"].as_str().unwrap_or("y");
    let sol_s = params["solution"].as_str().ok_or_else(|| MathError::Parse("Provide candidate 'solution' expression for y(x).".into()))?;
    let sol = parse_expr(sol_s)?;
    let yp = simplify(&differentiate(&sol, var)?);
    let ypp = simplify(&differentiate(&yp, var)?);

    let (ode_lhs_s, ode_rhs_s) = if let Some(ode) = params["ode"].as_str() {
        if let Some((l, r)) = ode.split_once("==").or_else(|| ode.split_once('=')) {
            (l.trim().to_string(), r.trim().to_string())
        } else {
            (ode.trim().to_string(), "0".to_string())
        }
    } else if let (Some(l), Some(r)) = (params["lhs"].as_str(), params["rhs"].as_str()) {
        (l.to_string(), r.to_string())
    } else {
        return Err(MathError::Parse("Provide 'ode' equation (e.g. \"y'' + y == 0\") or 'lhs'/'rhs'.".into()));
    };

    // Replace derivative markers with fresh placeholder symbols before CAS parsing
    let fp2 = format!("{func}__pp__");
    let fp1 = format!("{func}__p__");
    let pre = |s: &str| {
        s.replace(&format!("{func}''"), &fp2)
            .replace(&format!("{func}'"), &fp1)
    };
    let ode_expr = Expr::sub(parse_expr(&pre(&ode_lhs_s))?, parse_expr(&pre(&ode_rhs_s))?);
    let subbed = ode_expr
        .subs_one(&fp2, &ypp)
        .subs_one(&fp1, &yp)
        .subs_one(func, &sol);

    let eq_res = run_verify_equivalence(&json!({
        "lhs": to_pretty(&subbed),
        "rhs": "0",
        "domain": params["domain"].as_str().unwrap_or("real"),
    }))?;

    let mut ic_results = Vec::new();
    let mut all_ic_ok = true;
    if let Some(ics) = params["initial_conditions"].as_array() {
        for ic in ics {
            let x_val = ic["x"].as_f64().ok_or_else(|| MathError::Parse("Initial condition needs numeric 'x'.".into()))?;
            let mut env = HashMap::new();
            env.insert(var.to_string(), x_val);
            if let Some(y_target) = ic["y"].as_f64() {
                let got = sol.eval_f64(&env).unwrap_or(f64::NAN);
                let ok = (got - y_target).abs() <= 1e-7 * (1.0 + y_target.abs());
                if !ok {
                    all_ic_ok = false;
                }
                ic_results.push(json!({ "kind": format!("{func}({x_val})"), "expected": y_target, "actual": got, "ok": ok }));
            }
            if let Some(yp_target) = ic["yp"].as_f64() {
                let got = yp.eval_f64(&env).unwrap_or(f64::NAN);
                let ok = (got - yp_target).abs() <= 1e-7 * (1.0 + yp_target.abs());
                if !ok {
                    all_ic_ok = false;
                }
                ic_results.push(json!({ "kind": format!("{func}'({x_val})"), "expected": yp_target, "actual": got, "ok": ok }));
            }
        }
    }

    let ode_valid = eq_res["valid"].as_bool();
    let status = match (ode_valid, all_ic_ok) {
        (Some(true), true) => "PROVED",
        (Some(false), _) | (_, false) => "REFUTED",
        _ => "NUMERICALLY_CONSISTENT_UNPROVED",
    };
    let valid = match (ode_valid, all_ic_ok) {
        (Some(true), true) => Value::Bool(true),
        (Some(false), _) | (_, false) => Value::Bool(false),
        _ => Value::Null,
    };

    Ok(json!({
        "status": status,
        "valid": valid,
        "is_exact": eq_res["is_exact"],
        "method": eq_res["method"],
        "y_prime": to_pretty(&yp),
        "y_double_prime": to_pretty(&ypp),
        "ode_residual": eq_res["residual"],
        "initial_conditions_ok": all_ic_ok,
        "ic_results": ic_results,
    }))
}

pub fn run_verify_eigen(params: &Value) -> MathResult<Value> {
    let mat_arr = params["matrix"].as_array().ok_or_else(|| MathError::Parse("Provide 2D 'matrix' array.".into()))?;
    let vec_arr = params["eigenvector"].as_array().ok_or_else(|| MathError::Parse("Provide 1D 'eigenvector' array.".into()))?;
    let lam_s = val_to_str(&params["eigenvalue"])?;
    let lam = parse_expr(&lam_s)?;

    let n = mat_arr.len();
    if n == 0 || vec_arr.len() != n {
        return Err(MathError::Parse("Matrix row count must match eigenvector length.".into()));
    }

    let mut mat = Vec::with_capacity(n);
    for row in mat_arr {
        let ra = row.as_array().ok_or_else(|| MathError::Parse("Each matrix row must be an array.".into()))?;
        if ra.len() != n {
            return Err(MathError::Parse("Matrix must be square for eigenpair verification.".into()));
        }
        let mut parsed_row = Vec::with_capacity(n);
        for item in ra {
            parsed_row.push(parse_expr(&val_to_str(item)?)?);
        }
        mat.push(parsed_row);
    }

    let mut v = Vec::with_capacity(n);
    let mut all_zero_v = true;
    for item in vec_arr {
        let e = simplify(&parse_expr(&val_to_str(item)?)?);
        if !e.is_zero() {
            all_zero_v = false;
        }
        v.push(e);
    }
    if all_zero_v {
        return Ok(json!({
            "status": "REFUTED",
            "valid": false,
            "is_exact": true,
            "reason": "Eigenvector must be non-zero.",
        }));
    }

    let mut av_out = Vec::with_capacity(n);
    let mut lv_out = Vec::with_capacity(n);
    let mut res_out = Vec::with_capacity(n);
    let mut all_exact_zero = true;

    for (i, row) in mat.iter().enumerate() {
        let mut sum = Expr::int(0);
        for (j, entry) in row.iter().enumerate() {
            sum = Expr::add(sum, Expr::mul(entry.clone(), v[j].clone()));
        }
        let av_i = full_simplify(&sum);
        let lv_i = full_simplify(&Expr::mul(lam.clone(), v[i].clone()));
        let diff_i = Expr::sub(av_i.clone(), lv_i.clone());
        let ok_i = exact_zero_check(&diff_i).is_some();
        if !ok_i {
            all_exact_zero = false;
        }
        av_out.push(to_pretty(&av_i));
        lv_out.push(to_pretty(&lv_i));
        res_out.push(to_pretty(&full_simplify(&diff_i)));
    }

    Ok(json!({
        "status": if all_exact_zero { "PROVED" } else { "REFUTED" },
        "valid": all_exact_zero,
        "is_exact": true,
        "method": "exact_symbolic_eigenpair_check",
        "Av": av_out,
        "lambda_v": lv_out,
        "residual": res_out,
    }))
}

fn val_to_str(v: &Value) -> MathResult<String> {
    if let Some(s) = v.as_str() {
        Ok(s.to_string())
    } else if v.is_number() {
        Ok(v.to_string())
    } else {
        Err(MathError::Parse("Expected string or numeric value.".into()))
    }
}
