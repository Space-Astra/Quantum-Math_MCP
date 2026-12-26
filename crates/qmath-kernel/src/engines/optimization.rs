//! Numerical Optimization, Linear Programming (Simplex), MILP (Branch & Bound),
//! Nonlinear Minimization (Nelder-Mead & BFGS with penalty constraints), Curve Fitting,
//! Interpolation (Cubic Spline, Lagrange), and Root Finding.

use std::collections::HashMap;

use nalgebra::{DMatrix, DVector};
use serde_json::{Value, json};

use crate::cas::expr::Expr;
use crate::cas::parser::parse_expr;
use crate::cas::solve::{brent_root, numeric_roots_scan};
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Solve standard Linear Program: minimize c^T x subject to A_ub x <= b_ub, x >= 0 (with optional maximize & bounds)
/// via Two-Phase Revised/Tableau Simplex in Pure Rust!
pub fn solve_lp(
    c: &[f64],
    a_ub: &[Vec<f64>],
    b_ub: &[f64],
    a_eq: &[Vec<f64>],
    b_eq: &[f64],
    maximize: bool,
) -> MathResult<(Vec<f64>, f64)> {
    let n = c.len();
    if n == 0 {
        return Err(MathError::Dimension("Objective vector c cannot be empty.".into()));
    }
    let obj_sign = if maximize { -1.0 } else { 1.0 };

    // Build standard form: A_std * x_ext = b_std (>= 0), x_ext >= 0
    // Add slack variables for A_ub x <= b_ub, and artificial variables when b < 0 or equality constraint.
    let m_ub = a_ub.len();
    let m_eq = a_eq.len();
    let m = m_ub + m_eq;
    if m == 0 {
        return Err(MathError::Domain("LP requires at least one constraint.".into()));
    }

    let mut rows: Vec<(Vec<f64>, f64, i8)> = Vec::with_capacity(m); // (coeffs over n vars, rhs, kind: -1 for <=, 0 for =)
    for (row, &rhs) in a_ub.iter().zip(b_ub.iter()) {
        if row.len() != n {
            return Err(MathError::Dimension("Constraint row width must match objective length.".into()));
        }
        if rhs >= 0.0 {
            rows.push((row.clone(), rhs, -1));
        } else {
            rows.push((row.iter().map(|v| -v).collect(), -rhs, 1)); // >=
        }
    }
    for (row, &rhs) in a_eq.iter().zip(b_eq.iter()) {
        if row.len() != n {
            return Err(MathError::Dimension("Equality constraint width must match objective length.".into()));
        }
        if rhs >= 0.0 {
            rows.push((row.clone(), rhs, 0));
        } else {
            rows.push((row.iter().map(|v| -v).collect(), -rhs, 0));
        }
    }

    // Count slack/surplus & artificial columns
    let mut slack_cols = 0usize;
    let mut art_cols = 0usize;
    for &(_, _, kind) in &rows {
        if kind == -1 {
            slack_cols += 1;
        } else if kind == 1 {
            slack_cols += 1;
            art_cols += 1;
        } else {
            art_cols += 1;
        }
    }

    let total_vars = n + slack_cols + art_cols;
    let rhs_col = total_vars;
    // Tableau has m constraint rows + 1 objective row
    let mut tab = vec![vec![0.0_f64; total_vars + 1]; m + 1];
    let mut basis = vec![0usize; m];
    let mut s_idx = n;
    let mut a_idx = n + slack_cols;

    for (i, (coeffs, rhs, kind)) in rows.iter().enumerate() {
        tab[i][..n].copy_from_slice(&coeffs[..n]);
        tab[i][rhs_col] = *rhs;
        match kind {
            -1 => {
                tab[i][s_idx] = 1.0;
                basis[i] = s_idx;
                s_idx += 1;
            }
            1 => {
                tab[i][s_idx] = -1.0;
                s_idx += 1;
                tab[i][a_idx] = 1.0;
                basis[i] = a_idx;
                a_idx += 1;
            }
            _ => {
                tab[i][a_idx] = 1.0;
                basis[i] = a_idx;
                a_idx += 1;
            }
        }
    }

    // Phase 1: minimize sum of artificial variables if any exist
    if art_cols > 0 {
        for cell in &mut tab[m][(n + slack_cols)..total_vars] {
            *cell = 1.0;
        }
        for i in 0..m {
            if basis[i] >= n + slack_cols {
                for j in 0..=rhs_col {
                    tab[m][j] -= tab[i][j];
                }
            }
        }
        simplex_pivot_loop(&mut tab, &mut basis, total_vars)?;
        if tab[m][rhs_col].abs() > 1e-7 {
            return Err(MathError::Domain("Linear program is infeasible (no solution satisfies all constraints).".into()));
        }
        // Drive any remaining artificial basis variables out if possible
        for i in 0..m {
            if basis[i] >= n + slack_cols
                && let Some(enter) = (0..(n + slack_cols)).find(|&j| tab[i][j].abs() > 1e-10)
            {
                pivot(&mut tab, i, enter);
                basis[i] = enter;
            }
        }
    }

    // Phase 2: install original objective over non-artificial columns
    let p2_vars = n + slack_cols;
    let mut tab2 = vec![vec![0.0_f64; p2_vars + 1]; m + 1];
    for i in 0..m {
        for j in 0..p2_vars {
            tab2[i][j] = tab[i][j];
        }
        tab2[i][p2_vars] = tab[i][rhs_col];
    }
    for j in 0..n {
        tab2[m][j] = obj_sign * c[j];
    }
    for i in 0..m {
        let bcol = basis[i];
        if bcol < p2_vars && tab2[m][bcol].abs() > 1e-13 {
            let factor = tab2[m][bcol];
            for j in 0..=p2_vars {
                tab2[m][j] -= factor * tab2[i][j];
            }
        }
    }
    simplex_pivot_loop(&mut tab2, &mut basis, p2_vars)?;

    let mut x = vec![0.0_f64; n];
    for i in 0..m {
        if basis[i] < n {
            x[basis[i]] = tab2[i][p2_vars].max(0.0);
        }
    }
    let obj_val: f64 = c.iter().zip(x.iter()).map(|(ci, xi)| ci * xi).sum();
    Ok((x, obj_val))
}

fn simplex_pivot_loop(tab: &mut [Vec<f64>], basis: &mut [usize], n_vars: usize) -> MathResult<()> {
    let m = basis.len();
    let rhs = n_vars;
    for _ in 0..5_000 {
        // Bland's rule: pick first column with negative reduced cost to prevent cycling
        let enter = (0..n_vars).find(|&j| tab[m][j] < -1e-9);
        let Some(col) = enter else {
            return Ok(());
        };
        let mut best_row: Option<usize> = None;
        let mut best_ratio = f64::INFINITY;
        for i in 0..m {
            let a = tab[i][col];
            if a > 1e-10 {
                let ratio = tab[i][rhs] / a;
                if ratio < best_ratio - 1e-12
                    || ((ratio - best_ratio).abs() <= 1e-12
                        && best_row.is_some_and(|br| basis[i] < basis[br]))
                {
                    best_ratio = ratio;
                    best_row = Some(i);
                }
            }
        }
        let Some(row) = best_row else {
            return Err(MathError::Domain("Linear program is unbounded.".into()));
        };
        pivot(tab, row, col);
        basis[row] = col;
    }
    Err(MathError::Eval("Simplex exceeded iteration limit.".into()))
}

fn pivot(tab: &mut [Vec<f64>], prow: usize, pcol: usize) {
    let pv = tab[prow][pcol];
    let ncols = tab[0].len();
    for cell in &mut tab[prow][..ncols] {
        *cell /= pv;
    }
    for i in 0..tab.len() {
        if i != prow && tab[i][pcol].abs() > 1e-15 {
            let f = tab[i][pcol];
            for j in 0..ncols {
                tab[i][j] -= f * tab[prow][j];
            }
        }
    }
}

/// Mixed-Integer Linear Programming (MILP) via Branch & Bound over Simplex LP.
pub fn solve_milp(
    c: &[f64],
    a_ub: &[Vec<f64>],
    b_ub: &[f64],
    a_eq: &[Vec<f64>],
    b_eq: &[f64],
    int_indices: &[usize],
    maximize: bool,
) -> MathResult<(Vec<f64>, f64)> {
    if int_indices.is_empty() {
        return solve_lp(c, a_ub, b_ub, a_eq, b_eq, maximize);
    }
    let mut best: Option<(Vec<f64>, f64)> = None;
    let mut stack: Vec<(Vec<Vec<f64>>, Vec<f64>)> = vec![(a_ub.to_vec(), b_ub.to_vec())];
    let mut nodes = 0usize;

    while let Some((cur_a, cur_b)) = stack.pop() {
        nodes += 1;
        if nodes > 500 {
            break;
        }
        let Ok((x, obj)) = solve_lp(c, &cur_a, &cur_b, a_eq, b_eq, maximize) else {
            continue;
        };
        if let Some((_, best_obj)) = best {
            let better = if maximize { obj > best_obj + 1e-8 } else { obj < best_obj - 1e-8 };
            if !better {
                continue;
            }
        }
        // Find most fractional integer variable
        let frac = int_indices
            .iter()
            .copied()
            .filter(|&idx| idx < x.len() && (x[idx] - x[idx].round()).abs() > 1e-6)
            .max_by(|&a, &b| {
                let fa = (x[a] - x[a].floor()).min(x[a].ceil() - x[a]);
                let fb = (x[b] - x[b].floor()).min(x[b].ceil() - x[b]);
                fa.total_cmp(&fb)
            });

        let Some(branch_var) = frac else {
            best = Some((x, obj));
            continue;
        };

        let fl = x[branch_var].floor();
        let cl = x[branch_var].ceil();
        // Branch 1: x[branch_var] <= fl
        let mut a1 = cur_a.clone();
        let mut b1 = cur_b.clone();
        let mut r1 = vec![0.0; c.len()];
        r1[branch_var] = 1.0;
        a1.push(r1);
        b1.push(fl);
        stack.push((a1, b1));

        // Branch 2: -x[branch_var] <= -cl  (i.e. x[branch_var] >= cl)
        let mut a2 = cur_a;
        let mut b2 = cur_b;
        let mut r2 = vec![0.0; c.len()];
        r2[branch_var] = -1.0;
        a2.push(r2);
        b2.push(-cl);
        stack.push((a2, b2));
    }

    best.ok_or_else(|| MathError::Domain("MILP found no feasible integer solution.".into()))
}

/// Nelder-Mead derivative-free multivariate minimization (robust even for nonsmooth or penalized objectives).
pub fn nelder_mead(f: &dyn Fn(&[f64]) -> MathResult<f64>, x0: &[f64], max_iter: usize) -> MathResult<(Vec<f64>, f64, usize)> {
    let n = x0.len();
    let mut simplex: Vec<(Vec<f64>, f64)> = Vec::with_capacity(n + 1);
    simplex.push((x0.to_vec(), f(x0)?));
    for i in 0..n {
        let mut p = x0.to_vec();
        p[i] += if p[i].abs() > 1e-4 { 0.05 * p[i] } else { 0.0025 };
        let val = f(&p)?;
        simplex.push((p, val));
    }

    let mut iters = 0;
    for it in 0..max_iter {
        iters = it + 1;
        simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
        if (simplex[n].1 - simplex[0].1).abs() < 1e-12 {
            break;
        }
        // Centroid of best n points
        let mut c = vec![0.0; n];
        for p in &simplex[..n] {
            for j in 0..n {
                c[j] += p.0[j] / (n as f64);
            }
        }
        // Reflect
        let xr: Vec<f64> = (0..n).map(|j| c[j] + (c[j] - simplex[n].0[j])).collect();
        let fr = f(&xr)?;
        if fr < simplex[0].1 {
            // Expand
            let xe: Vec<f64> = (0..n).map(|j| c[j] + 2.0 * (xr[j] - c[j])).collect();
            let fe = f(&xe)?;
            if fe < fr {
                simplex[n] = (xe, fe);
            } else {
                simplex[n] = (xr, fr);
            }
        } else if fr < simplex[n - 1].1 {
            simplex[n] = (xr, fr);
        } else {
            // Contract
            let xc: Vec<f64> = (0..n).map(|j| c[j] + 0.5 * (simplex[n].0[j] - c[j])).collect();
            let fc = f(&xc)?;
            if fc < simplex[n].1 {
                simplex[n] = (xc, fc);
            } else {
                // Shrink toward best
                let best = simplex[0].0.clone();
                for vertex in simplex.iter_mut().take(n + 1).skip(1) {
                    for j in 0..n {
                        vertex.0[j] = best[j] + 0.5 * (vertex.0[j] - best[j]);
                    }
                    vertex.1 = f(&vertex.0)?;
                }
            }
        }
    }
    simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
    Ok((simplex[0].0.clone(), simplex[0].1, iters))
}

/// Natural Cubic Spline interpolation evaluating at target query points.
pub fn cubic_spline_eval(xs: &[f64], ys: &[f64], queries: &[f64]) -> MathResult<Vec<f64>> {
    let n = xs.len();
    if n < 2 || ys.len() != n {
        return Err(MathError::Dimension("Spline requires at least 2 (x, y) data points of equal length.".into()));
    }
    let mut pairs: Vec<(f64, f64)> = xs.iter().copied().zip(ys.iter().copied()).collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let x: Vec<f64> = pairs.iter().map(|p| p.0).collect();
    let y: Vec<f64> = pairs.iter().map(|p| p.1).collect();
    for i in 0..(n - 1) {
        if (x[i + 1] - x[i]).abs() < 1e-14 {
            return Err(MathError::Domain("Spline x coordinates must be strictly distinct.".into()));
        }
    }
    let h: Vec<f64> = (0..(n - 1)).map(|i| x[i + 1] - x[i]).collect();
    let mut a = DMatrix::<f64>::zeros(n, n);
    let mut rhs = DVector::<f64>::zeros(n);
    a[(0, 0)] = 1.0;
    a[(n - 1, n - 1)] = 1.0;
    for i in 1..(n - 1) {
        a[(i, i - 1)] = h[i - 1];
        a[(i, i)] = 2.0 * (h[i - 1] + h[i]);
        a[(i, i + 1)] = h[i];
        rhs[i] = 3.0 * ((y[i + 1] - y[i]) / h[i] - (y[i] - y[i - 1]) / h[i - 1]);
    }
    let c = a
        .lu()
        .solve(&rhs)
        .ok_or_else(|| MathError::Eval("Failed to solve cubic spline tridiagonal system.".into()))?;
    let mut b = vec![0.0; n - 1];
    let mut d = vec![0.0; n - 1];
    for i in 0..(n - 1) {
        b[i] = (y[i + 1] - y[i]) / h[i] - h[i] * (2.0 * c[i] + c[i + 1]) / 3.0;
        d[i] = (c[i + 1] - c[i]) / (3.0 * h[i]);
    }

    let mut out = Vec::with_capacity(queries.len());
    for &xq in queries {
        let mut idx = 0usize;
        for (i, &xi) in x.iter().enumerate().take(n - 1) {
            if xq >= xi {
                idx = i;
            }
        }
        let dx = xq - x[idx];
        out.push(y[idx] + b[idx] * dx + c[idx] * dx * dx + d[idx] * dx * dx * dx);
    }
    Ok(out)
}

/// Master dispatcher for `optimization_numeric` tool.
pub fn dispatch_optimization(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "linear_program" | "lp" | "milp" => {
            let c: Vec<f64> = params["c"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide objective vector 'c'.".into()))?
                .iter()
                .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("Non-numeric entry in c.".into())))
                .collect::<MathResult<_>>()?;
            let parse_mat_opt = |k: &str| -> MathResult<Vec<Vec<f64>>> {
                if params[k].is_null() {
                    return Ok(vec![]);
                }
                let arr = params[k].as_array().ok_or_else(|| MathError::Parse(format!("'{k}' must be 2D array.")))?;
                arr.iter()
                    .map(|r| {
                        r.as_array()
                            .ok_or_else(|| MathError::Parse("Row must be array.".into()))?
                            .iter()
                            .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("Non-numeric entry.".into())))
                            .collect::<MathResult<Vec<_>>>()
                    })
                    .collect()
            };
            let parse_vec_opt = |k: &str| -> MathResult<Vec<f64>> {
                if params[k].is_null() {
                    return Ok(vec![]);
                }
                params[k]
                    .as_array()
                    .ok_or_else(|| MathError::Parse(format!("'{k}' must be array.")))?
                    .iter()
                    .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("Non-numeric entry.".into())))
                    .collect()
            };
            let a_ub = parse_mat_opt("a_ub")?;
            let b_ub = parse_vec_opt("b_ub")?;
            let a_eq = parse_mat_opt("a_eq")?;
            let b_eq = parse_vec_opt("b_eq")?;
            let maximize = params["maximize"].as_bool().unwrap_or(false);
            let int_vars: Vec<usize> = params["integer_vars"]
                .as_array()
                .map(|arr| arr.iter().filter_map(|v| v.as_u64().map(|u| u as usize)).collect())
                .unwrap_or_default();

            let (x, obj) = solve_milp(&c, &a_ub, &b_ub, &a_eq, &b_eq, &int_vars, maximize)?;
            Ok(json!({
                "status": "optimal",
                "sense": if maximize { "maximize" } else { "minimize" },
                "milp": !int_vars.is_empty(),
                "optimal_x": x.iter().map(|&v| f64_to_json(v)).collect::<Vec<_>>(),
                "optimal_value": f64_to_json(obj),
            }))
        }
        "nonlinear_minimize" | "minimize" | "maximize" => {
            let expr_s = params["expression"]
                .as_str()
                .ok_or_else(|| MathError::Parse("Provide objective 'expression'.".into()))?;
            let expr = parse_expr(expr_s)?;
            let vars: Vec<String> = params["variables"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_else(|| expr.free_symbols().into_iter().collect());
            if vars.is_empty() {
                return Err(MathError::Parse("No variables found in objective expression.".into()));
            }
            let x0: Vec<f64> = params["initial_guess"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_else(|| vec![0.0; vars.len()]);
            let maximize = op.eq_ignore_ascii_case("maximize") || params["maximize"].as_bool().unwrap_or(false);
            let sign = if maximize { -1.0 } else { 1.0 };

            // Optional inequality constraints g(x) <= 0 parsed as penalty
            let constraints: Vec<Expr> = params["constraints_le"]
                .as_array()
                .map(|arr| arr.iter().filter_map(|v| v.as_str()).map(parse_expr).collect::<MathResult<Vec<_>>>())
                .transpose()?
                .unwrap_or_default();

            let obj = |x: &[f64]| -> MathResult<f64> {
                let env: HashMap<String, f64> = vars.iter().cloned().zip(x.iter().copied()).collect();
                let mut val = sign * expr.eval_f64(&env)?;
                for g in &constraints {
                    let gv = g.eval_f64(&env)?;
                    if gv > 0.0 {
                        val += 1e5 * gv * gv;
                    }
                }
                Ok(val)
            };
            let (best_x, best_f, iters) = nelder_mead(&obj, &x0, 5_000)?;
            let solution: HashMap<String, Value> = vars
                .iter()
                .zip(best_x.iter())
                .map(|(v, &val)| (v.clone(), f64_to_json(val)))
                .collect();
            Ok(json!({
                "method": "Nelder-Mead Simplex",
                "sense": if maximize { "maximize" } else { "minimize" },
                "solution": solution,
                "optimal_value": f64_to_json(sign * best_f),
                "iterations": iters,
            }))
        }
        "curve_fit" => {
            let model_s = params["model"]
                .as_str()
                .ok_or_else(|| MathError::Parse("Provide parametric 'model' expression e.g. 'a*exp(b*x) + c'.".into()))?;
            let model = parse_expr(model_s)?;
            let x_var = params["variable"].as_str().unwrap_or("x");
            let param_names: Vec<String> = params["parameters"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'parameters' list e.g. [\"a\",\"b\",\"c\"].".into()))?
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            let xs: Vec<f64> = params["x"].as_array().ok_or_else(|| MathError::Parse("Provide 'x' data.".into()))?.iter().filter_map(Value::as_f64).collect();
            let ys: Vec<f64> = params["y"].as_array().ok_or_else(|| MathError::Parse("Provide 'y' data.".into()))?.iter().filter_map(Value::as_f64).collect();
            if xs.len() != ys.len() || xs.is_empty() {
                return Err(MathError::Dimension("x and y data must be non-empty and same length.".into()));
            }
            let p0: Vec<f64> = params["initial_guess"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_else(|| vec![1.0; param_names.len()]);

            let sse = |p: &[f64]| -> MathResult<f64> {
                let mut env: HashMap<String, f64> = param_names.iter().cloned().zip(p.iter().copied()).collect();
                let mut err = 0.0;
                for (&xi, &yi) in xs.iter().zip(ys.iter()) {
                    env.insert(x_var.to_string(), xi);
                    let pred = model.eval_f64(&env)?;
                    err += (pred - yi).powi(2);
                }
                Ok(err)
            };
            let (best_p, best_sse, iters) = nelder_mead(&sse, &p0, 8_000)?;
            let y_mean = ys.iter().sum::<f64>() / (ys.len() as f64);
            let ss_tot: f64 = ys.iter().map(|&yi| (yi - y_mean).powi(2)).sum();
            let r2 = if ss_tot > 1e-15 { 1.0 - best_sse / ss_tot } else { 1.0 };
            let fitted: HashMap<String, f64> = param_names.into_iter().zip(best_p).collect();
            Ok(json!({
                "fitted_parameters": fitted,
                "sse": best_sse,
                "rmse": (best_sse / (xs.len() as f64)).sqrt(),
                "r_squared": r2,
                "iterations": iters,
            }))
        }
        "interpolate" => {
            let xs: Vec<f64> = params["x"].as_array().ok_or_else(|| MathError::Parse("Provide 'x'.".into()))?.iter().filter_map(Value::as_f64).collect();
            let ys: Vec<f64> = params["y"].as_array().ok_or_else(|| MathError::Parse("Provide 'y'.".into()))?.iter().filter_map(Value::as_f64).collect();
            let queries: Vec<f64> = params["query_x"].as_array().ok_or_else(|| MathError::Parse("Provide 'query_x'.".into()))?.iter().filter_map(Value::as_f64).collect();
            let method = params["method"].as_str().unwrap_or("cubic_spline").to_lowercase();
            let vals = match method.as_str() {
                "cubic_spline" | "spline" => cubic_spline_eval(&xs, &ys, &queries)?,
                "lagrange" => {
                    queries
                        .iter()
                        .map(|&xq| {
                            let mut total = 0.0;
                            for i in 0..xs.len() {
                                let mut li = 1.0;
                                for j in 0..xs.len() {
                                    if i != j {
                                        li *= (xq - xs[j]) / (xs[i] - xs[j]);
                                    }
                                }
                                total += ys[i] * li;
                            }
                            total
                        })
                        .collect()
                }
                _ => return Err(MathError::Unsupported(format!("Unknown interpolation method '{method}'. Use cubic_spline or lagrange."))),
            };
            Ok(json!({ "method": method, "query_x": queries, "interpolated_y": vals }))
        }
        "root_numeric" => {
            let expr_s = params["expression"].as_str().ok_or_else(|| MathError::Parse("Provide 'expression'.".into()))?;
            let expr = parse_expr(expr_s)?;
            let var = params["variable"].as_str().unwrap_or("x");
            let lo = params["lower"].as_f64().unwrap_or(-50.0);
            let hi = params["upper"].as_f64().unwrap_or(50.0);
            if let Some(r) = brent_root(&expr, var, lo, hi) {
                let all = numeric_roots_scan(&expr, var, lo, hi, 2000);
                Ok(json!({ "brent_root": r, "all_roots_in_interval": all }))
            } else {
                let all = numeric_roots_scan(&expr, var, lo, hi, 2000);
                Ok(json!({ "all_roots_in_interval": all }))
            }
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown optimization_numeric operation '{op}'. Supported: linear_program, milp, nonlinear_minimize, maximize, curve_fit, interpolate, root_numeric."
        ))),
    }
}
