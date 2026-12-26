//! Partial Differential Equations (PDEs) & Nonlinear Dynamical Systems / Chaos Engine (Pure Rust).
//!
//! Operations:
//! - `heat_1d`: Crank-Nicolson 1D heat equation u_t = α u_xx (O(N) Thomas tridiagonal solver)
//! - `wave_1d`: 1D wave equation u_tt = c² u_xx (explicit leapfrog with CFL stability enforcement)
//! - `poisson_2d`: 2D Poisson / Laplace equation u_xx + u_yy = f(x, y) via optimal-ω SOR
//! - `dynamical_system`: Fixed-point Jacobian stability, 2D phase portrait classification & maximal Lyapunov exponent
//! - `discrete_map`: 1D map orbit, exact Lyapunov exponent (symbolic f'), period detection & bifurcation sweep

use std::collections::HashMap;
use std::f64::consts::PI;

use nalgebra::DMatrix;
use serde_json::{Value, json};

use crate::cas::calculus::{differentiate, jacobian};
use crate::cas::expr::Expr;
use crate::cas::format::to_pretty;
use crate::cas::parser::parse_expr;
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `pde_dynamical`.
pub fn dispatch_pde_dynamical(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "heat_1d" => op_heat_1d(params),
        "wave_1d" => op_wave_1d(params),
        "poisson_2d" => op_poisson_2d(params),
        "dynamical_system" => op_dynamical_system(params),
        "discrete_map" => op_discrete_map(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown pde_dynamical operation '{op}'. Supported: heat_1d, wave_1d, poisson_2d, dynamical_system, discrete_map."
        ))),
    }
}

/// O(N) Thomas algorithm for tridiagonal system a[i]*x[i-1] + b[i]*x[i] + c[i]*x[i+1] = d[i].
fn thomas_solve(a: &[f64], b: &[f64], c: &[f64], d: &[f64]) -> Vec<f64> {
    let n = b.len();
    let mut c_prime = vec![0.0; n];
    let mut d_prime = vec![0.0; n];
    c_prime[0] = c[0] / b[0];
    d_prime[0] = d[0] / b[0];
    for i in 1..n {
        let m = 1.0 / (b[i] - a[i] * c_prime[i - 1]);
        if i + 1 < n {
            c_prime[i] = c[i] * m;
        }
        d_prime[i] = (d[i] - a[i] * d_prime[i - 1]) * m;
    }
    let mut x = vec![0.0; n];
    x[n - 1] = d_prime[n - 1];
    for i in (0..(n - 1)).rev() {
        x[i] = d_prime[i] - c_prime[i] * x[i + 1];
    }
    x
}

fn trapz(x: &[f64], y: &[f64]) -> f64 {
    let mut s = 0.0;
    for i in 0..(x.len() - 1) {
        s += 0.5 * (y[i] + y[i + 1]) * (x[i + 1] - x[i]);
    }
    s
}

// ============================================================
// 1. 1D Heat Equation (Crank-Nicolson)
// ============================================================

fn op_heat_1d(params: &Value) -> MathResult<Value> {
    let alpha = params["alpha"].as_f64().unwrap_or(1.0);
    if !alpha.is_finite() || alpha <= 0.0 {
        return Err(MathError::Domain("Thermal diffusivity alpha must be > 0.".into()));
    }
    let x_min = params["x_min"].as_f64().unwrap_or(0.0);
    let x_max = params["x_max"].as_f64().unwrap_or(1.0);
    if x_max <= x_min {
        return Err(MathError::Domain("x_max must be > x_min.".into()));
    }
    let t_final = params["t_final"].as_f64().unwrap_or(0.1);
    if t_final <= 0.0 {
        return Err(MathError::Domain("t_final must be > 0.".into()));
    }
    let nx = params["nx"].as_u64().unwrap_or(51).clamp(5, 400) as usize;
    let nt = params["nt"].as_u64().unwrap_or(100).clamp(1, 5000) as usize;
    let bc_left = params["bc_left"].as_f64().unwrap_or(0.0);
    let bc_right = params["bc_right"].as_f64().unwrap_or(0.0);
    let init_s = params["initial_expr"]
        .as_str()
        .ok_or_else(|| MathError::Parse("Provide 'initial_expr' u(x,0) e.g. 'sin(pi*x)'.".into()))?;
    let init_expr = parse_expr(init_s)?;
    let var = params["variable"].as_str().unwrap_or("x");

    let dx = (x_max - x_min) / ((nx - 1) as f64);
    let dt = t_final / (nt as f64);
    let r = alpha * dt / (dx * dx);
    let x: Vec<f64> = (0..nx).map(|i| x_min + (i as f64) * dx).collect();
    let mut u: Vec<f64> = x
        .iter()
        .map(|&xi| init_expr.eval_at(var, xi))
        .collect::<MathResult<_>>()?;
    u[0] = bc_left;
    u[nx - 1] = bc_right;

    let m = nx - 2;
    let a = vec![-0.5 * r; m];
    let b = vec![1.0 + r; m];
    let c = vec![-0.5 * r; m];
    let mut rhs = vec![0.0; m];
    let mut snapshots = Vec::new();
    let snap_stride = (nt / 4).max(1);

    for step in 1..=nt {
        for (i, slot) in rhs.iter_mut().enumerate().take(m) {
            let idx = i + 1;
            *slot = 0.5 * r * u[idx - 1] + (1.0 - r) * u[idx] + 0.5 * r * u[idx + 1];
        }
        rhs[0] += 0.5 * r * bc_left;
        rhs[m - 1] += 0.5 * r * bc_right;
        let inner = thomas_solve(&a, &b, &c, &rhs);
        u[1..(nx - 1)].copy_from_slice(&inner);
        u[0] = bc_left;
        u[nx - 1] = bc_right;

        if step % snap_stride == 0 || step == nt {
            snapshots.push(json!({ "t": (step as f64) * dt, "u": u }));
        }
    }

    let min_v = u.iter().copied().fold(f64::INFINITY, f64::min);
    let max_v = u.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let energy = trapz(&x, &u);

    Ok(json!({
        "scheme": "Crank-Nicolson",
        "alpha": alpha,
        "dx": dx,
        "dt": dt,
        "fourier_number": r,
        "x": x,
        "u": u,
        "snapshots": snapshots,
        "min_val": min_v,
        "max_val": max_v,
        "thermal_energy": energy,
    }))
}

// ============================================================
// 2. 1D Wave Equation (Explicit Leapfrog with CFL Check)
// ============================================================

fn op_wave_1d(params: &Value) -> MathResult<Value> {
    let c = params["c"].as_f64().unwrap_or(1.0);
    if !c.is_finite() || c <= 0.0 {
        return Err(MathError::Domain("Wave speed c must be > 0.".into()));
    }
    let x_min = params["x_min"].as_f64().unwrap_or(0.0);
    let x_max = params["x_max"].as_f64().unwrap_or(1.0);
    if x_max <= x_min {
        return Err(MathError::Domain("x_max must be > x_min.".into()));
    }
    let t_final = params["t_final"].as_f64().unwrap_or(1.0);
    if t_final <= 0.0 {
        return Err(MathError::Domain("t_final must be > 0.".into()));
    }
    let nx = params["nx"].as_u64().unwrap_or(61).clamp(5, 400) as usize;
    let dx = (x_max - x_min) / ((nx - 1) as f64);

    let nt = if let Some(user_nt) = params["nt"].as_u64() {
        let nt_u = user_nt.clamp(1, 20_000) as usize;
        let dt = t_final / (nt_u as f64);
        let cfl = c * dt / dx;
        if cfl > 1.0 {
            return Err(MathError::Domain(format!(
                "CFL condition violated: r = c*dt/dx = {cfl:.4} > 1.0 (increase 'nt' >= {}).",
                (c * t_final / dx).ceil() as usize
            )));
        }
        nt_u
    } else {
        ((c * t_final / (0.85 * dx)).ceil() as usize).clamp(4, 20_000)
    };
    let dt = t_final / (nt as f64);
    let r = c * dt / dx;
    let r2 = r * r;

    let bc_left = params["bc_left"].as_f64().unwrap_or(0.0);
    let bc_right = params["bc_right"].as_f64().unwrap_or(0.0);
    let u0_expr = parse_expr(
        params["initial_u"]
            .as_str()
            .ok_or_else(|| MathError::Parse("Provide 'initial_u' expression u(x,0).".into()))?,
    )?;
    let v0_expr = parse_expr(params["initial_v"].as_str().unwrap_or("0"))?;
    let var = params["variable"].as_str().unwrap_or("x");

    let x: Vec<f64> = (0..nx).map(|i| x_min + (i as f64) * dx).collect();
    let mut u_prev: Vec<f64> = x
        .iter()
        .map(|&xi| u0_expr.eval_at(var, xi))
        .collect::<MathResult<_>>()?;
    let v0: Vec<f64> = x
        .iter()
        .map(|&xi| v0_expr.eval_at(var, xi))
        .collect::<MathResult<_>>()?;
    u_prev[0] = bc_left;
    u_prev[nx - 1] = bc_right;

    // 2nd-order Taylor starter step
    let mut u_cur = vec![0.0; nx];
    u_cur[0] = bc_left;
    u_cur[nx - 1] = bc_right;
    for i in 1..(nx - 1) {
        u_cur[i] = u_prev[i] + dt * v0[i] + 0.5 * r2 * (u_prev[i + 1] - 2.0 * u_prev[i] + u_prev[i - 1]);
    }

    let mut u_next = vec![0.0; nx];
    let mut snapshots = Vec::new();
    let snap_stride = (nt / 4).max(1);
    if nt == 1 {
        snapshots.push(json!({ "t": dt, "u": u_cur }));
    }

    for step in 2..=nt {
        u_next[0] = bc_left;
        u_next[nx - 1] = bc_right;
        for i in 1..(nx - 1) {
            u_next[i] = 2.0 * u_cur[i] - u_prev[i] + r2 * (u_cur[i + 1] - 2.0 * u_cur[i] + u_cur[i - 1]);
        }
        std::mem::swap(&mut u_prev, &mut u_cur);
        std::mem::swap(&mut u_cur, &mut u_next);
        if step % snap_stride == 0 || step == nt {
            snapshots.push(json!({ "t": (step as f64) * dt, "u": u_cur }));
        }
    }

    // Discrete wave energy E = 1/2 integral [((du/dt)^2) + c^2 (du/dx)^2] dx
    let mut energy = 0.0;
    for i in 1..(nx - 1) {
        let ut = (u_cur[i] - u_prev[i]) / dt;
        let ux = (u_cur[i + 1] - u_cur[i - 1]) / (2.0 * dx);
        energy += 0.5 * (ut * ut + c * c * ux * ux) * dx;
    }

    Ok(json!({
        "scheme": "Leapfrog",
        "c": c,
        "dx": dx,
        "dt": dt,
        "cfl_number": r,
        "nt": nt,
        "x": x,
        "u": u_cur,
        "snapshots": snapshots,
        "wave_energy": energy,
    }))
}

// ============================================================
// 3. 2D Poisson / Laplace Equation (Optimal-ω SOR)
// ============================================================

fn op_poisson_2d(params: &Value) -> MathResult<Value> {
    let x_min = params["x_min"].as_f64().unwrap_or(0.0);
    let x_max = params["x_max"].as_f64().unwrap_or(1.0);
    let y_min = params["y_min"].as_f64().unwrap_or(0.0);
    let y_max = params["y_max"].as_f64().unwrap_or(1.0);
    if x_max <= x_min || y_max <= y_min {
        return Err(MathError::Domain("Invalid 2D domain bounds.".into()));
    }
    let nx = params["nx"].as_u64().unwrap_or(25).clamp(5, 100) as usize;
    let ny = params["ny"].as_u64().unwrap_or(25).clamp(5, 100) as usize;
    let tol = params["tolerance"].as_f64().unwrap_or(1e-6).max(1e-12);
    let max_iters = params["max_iters"].as_u64().unwrap_or(5000).clamp(10, 50_000) as usize;

    let rhs_expr = parse_expr(params["rhs_expr"].as_str().unwrap_or("0"))?;
    let bc_expr_opt = params["bc_expr"].as_str().map(parse_expr).transpose()?;
    let bc_left = params["bc_left"].as_f64().unwrap_or(0.0);
    let bc_right = params["bc_right"].as_f64().unwrap_or(0.0);
    let bc_bottom = params["bc_bottom"].as_f64().unwrap_or(0.0);
    let bc_top = params["bc_top"].as_f64().unwrap_or(0.0);

    let dx = (x_max - x_min) / ((nx - 1) as f64);
    let dy = (y_max - y_min) / ((ny - 1) as f64);
    let dx2 = dx * dx;
    let dy2 = dy * dy;
    let denom = 2.0 * (1.0 / dx2 + 1.0 / dy2);
    let x_grid: Vec<f64> = (0..nx).map(|i| x_min + (i as f64) * dx).collect();
    let y_grid: Vec<f64> = (0..ny).map(|j| y_min + (j as f64) * dy).collect();

    let mut f_grid = vec![vec![0.0; nx]; ny];
    let mut env = HashMap::with_capacity(2);
    for (j, &yj) in y_grid.iter().enumerate() {
        for (i, &xi) in x_grid.iter().enumerate() {
            env.insert("x".into(), xi);
            env.insert("y".into(), yj);
            f_grid[j][i] = rhs_expr.eval_f64(&env)?;
        }
    }

    let mut u = vec![vec![0.0; nx]; ny];
    for (j, &yj) in y_grid.iter().enumerate() {
        for (i, &xi) in x_grid.iter().enumerate() {
            if i == 0 || i == nx - 1 || j == 0 || j == ny - 1 {
                u[j][i] = if let Some(ref bce) = bc_expr_opt {
                    env.insert("x".into(), xi);
                    env.insert("y".into(), yj);
                    bce.eval_f64(&env)?
                } else if j == 0 {
                    bc_bottom
                } else if j == ny - 1 {
                    bc_top
                } else if i == 0 {
                    bc_left
                } else {
                    bc_right
                };
            }
        }
    }

    let omega = 2.0 / (1.0 + (PI / (nx.max(ny) as f64)).sin());
    let mut converged = false;
    let mut iters = 0usize;
    let mut max_res = f64::INFINITY;

    for it in 1..=max_iters {
        iters = it;
        let mut max_diff = 0.0_f64;
        for j in 1..(ny - 1) {
            for i in 1..(nx - 1) {
                let gs = ((u[j][i - 1] + u[j][i + 1]) / dx2 + (u[j - 1][i] + u[j + 1][i]) / dy2 - f_grid[j][i]) / denom;
                let updated = u[j][i] + omega * (gs - u[j][i]);
                max_diff = max_diff.max((updated - u[j][i]).abs());
                u[j][i] = updated;
            }
        }
        if max_diff < tol {
            converged = true;
            max_res = max_diff;
            break;
        }
        max_res = max_diff;
    }

    let min_v = u.iter().flatten().copied().fold(f64::INFINITY, f64::min);
    let max_v = u.iter().flatten().copied().fold(f64::NEG_INFINITY, f64::max);
    Ok(json!({
        "scheme": "SOR",
        "omega": omega,
        "converged": converged,
        "iterations": iters,
        "max_residual": max_res,
        "center_value": u[ny / 2][nx / 2],
        "min_val": min_v,
        "max_val": max_v,
        "x_grid": x_grid,
        "y_grid": y_grid,
        "u_grid": u,
    }))
}

// ============================================================
// 4. Autonomous Dynamical Systems (Stability & Lyapunov)
// ============================================================

fn eval_vec_expr(exprs: &[Expr], vars: &[String], state: &[f64]) -> MathResult<Vec<f64>> {
    let mut env = HashMap::with_capacity(vars.len());
    for (v, &x) in vars.iter().zip(state.iter()) {
        env.insert(v.clone(), x);
    }
    exprs.iter().map(|e| e.eval_f64(&env)).collect()
}

fn eval_jac(jac: &[Vec<Expr>], vars: &[String], state: &[f64]) -> MathResult<DMatrix<f64>> {
    let n = vars.len();
    let mut env = HashMap::with_capacity(n);
    for (v, &x) in vars.iter().zip(state.iter()) {
        env.insert(v.clone(), x);
    }
    let mut mat = DMatrix::<f64>::zeros(n, n);
    for i in 0..n {
        for j in 0..n {
            mat[(i, j)] = jac[i][j].eval_f64(&env)?;
        }
    }
    Ok(mat)
}

fn op_dynamical_system(params: &Value) -> MathResult<Value> {
    let rhs_s = params["rhs"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'rhs' array of dx_i/dt expressions.".into()))?;
    let vars_s = params["state_vars"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'state_vars' string array.".into()))?;
    let n = rhs_s.len();
    if n == 0 || vars_s.len() != n {
        return Err(MathError::Dimension("rhs and state_vars must be non-empty and equal length.".into()));
    }
    let vars: Vec<String> = vars_s
        .iter()
        .map(|v| v.as_str().map(String::from).ok_or_else(|| MathError::Parse("state_vars must be strings.".into())))
        .collect::<MathResult<_>>()?;
    let rhs: Vec<Expr> = rhs_s
        .iter()
        .map(|v| parse_expr(v.as_str().ok_or_else(|| MathError::Parse("rhs entries must be strings.".into()))?))
        .collect::<MathResult<_>>()?;
    let jac = jacobian(&rhs, &vars)?;
    let sub_op = params["sub_op"].as_str().unwrap_or("stability").to_lowercase();

    match sub_op.as_str() {
        "stability" => {
            let pt: Vec<f64> = params["fixed_point"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'fixed_point' numeric array.".into()))?
                .iter()
                .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("fixed_point entries must be numeric.".into())))
                .collect::<MathResult<_>>()?;
            if pt.len() != n {
                return Err(MathError::Dimension("fixed_point length must match state_vars.".into()));
            }
            let f_val = eval_vec_expr(&rhs, &vars, &pt)?;
            let residual = f_val.iter().map(|x| x * x).sum::<f64>().sqrt();
            let j_num = eval_jac(&jac, &vars, &pt)?;
            let eigs = j_num.complex_eigenvalues();
            let max_re = eigs.iter().map(|z| z.re).fold(f64::NEG_INFINITY, f64::max);
            let min_re = eigs.iter().map(|z| z.re).fold(f64::INFINITY, f64::min);
            let has_imag = eigs.iter().any(|z| z.im.abs() > 1e-10);

            let classification = if n == 2 {
                if max_re < -1e-10 {
                    if has_imag { "stable_spiral" } else { "stable_node" }
                } else if min_re > 1e-10 {
                    if has_imag { "unstable_spiral" } else { "unstable_node" }
                } else if min_re < -1e-10 && max_re > 1e-10 {
                    "saddle"
                } else if has_imag {
                    "center"
                } else {
                    "non_hyperbolic"
                }
            } else if max_re < -1e-10 {
                "asymptotically_stable"
            } else if min_re > 1e-10 {
                "unstable_repeller"
            } else if min_re < -1e-10 && max_re > 1e-10 {
                "saddle"
            } else {
                "non_hyperbolic"
            };

            Ok(json!({
                "fixed_point": pt,
                "is_fixed_point": residual < 1e-6,
                "residual_norm": residual,
                "jacobian_symbolic": jac.iter().map(|r| r.iter().map(to_pretty).collect::<Vec<_>>()).collect::<Vec<_>>(),
                "jacobian_numeric": (0..n).map(|i| (0..n).map(|j| j_num[(i, j)]).collect::<Vec<_>>()).collect::<Vec<_>>(),
                "eigenvalues": eigs.iter().map(|z| json!({ "re": z.re, "im": z.im })).collect::<Vec<_>>(),
                "classification": classification,
            }))
        }
        "lyapunov" => {
            let mut x: Vec<f64> = params["initial_state"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'initial_state'.".into()))?
                .iter()
                .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("initial_state must be numeric.".into())))
                .collect::<MathResult<_>>()?;
            if x.len() != n {
                return Err(MathError::Dimension("initial_state length must match state_vars.".into()));
            }
            let dt = params["dt"].as_f64().unwrap_or(0.01).clamp(1e-5, 0.2);
            let t_total = params["t_total"].as_f64().unwrap_or(40.0).max(dt);
            let transient = params["transient"].as_f64().unwrap_or(10.0).max(0.0);
            let total_steps = ((t_total + transient) / dt).ceil() as usize;
            if total_steps > 50_000 {
                return Err(MathError::Safety(format!(
                    "Lyapunov integration requires {total_steps} steps (limit 50,000); increase dt or shorten t_total."
                )));
            }
            let trans_steps = (transient / dt).ceil() as usize;

            let mut v = vec![0.0; n];
            v[0] = 1.0;
            let mut lyap_sum = 0.0;
            let mut meas_time = 0.0;

            let rk4_step = |state: &[f64], tang: &[f64]| -> MathResult<(Vec<f64>, Vec<f64>)> {
                let eval_pair = |sx: &[f64], sv: &[f64]| -> MathResult<(Vec<f64>, Vec<f64>)> {
                    let fx = eval_vec_expr(&rhs, &vars, sx)?;
                    let j = eval_jac(&jac, &vars, sx)?;
                    let mut jv = vec![0.0; n];
                    for i in 0..n {
                        jv[i] = (0..n).map(|k| j[(i, k)] * sv[k]).sum();
                    }
                    Ok((fx, jv))
                };
                let (k1x, k1v) = eval_pair(state, tang)?;
                let x2: Vec<f64> = state.iter().zip(&k1x).map(|(a, b)| a + 0.5 * dt * b).collect();
                let v2: Vec<f64> = tang.iter().zip(&k1v).map(|(a, b)| a + 0.5 * dt * b).collect();
                let (k2x, k2v) = eval_pair(&x2, &v2)?;
                let x3: Vec<f64> = state.iter().zip(&k2x).map(|(a, b)| a + 0.5 * dt * b).collect();
                let v3: Vec<f64> = tang.iter().zip(&k2v).map(|(a, b)| a + 0.5 * dt * b).collect();
                let (k3x, k3v) = eval_pair(&x3, &v3)?;
                let x4: Vec<f64> = state.iter().zip(&k3x).map(|(a, b)| a + dt * b).collect();
                let v4: Vec<f64> = tang.iter().zip(&k3v).map(|(a, b)| a + dt * b).collect();
                let (k4x, k4v) = eval_pair(&x4, &v4)?;
                let nx_v: Vec<f64> = (0..n)
                    .map(|i| state[i] + dt * (k1x[i] + 2.0 * k2x[i] + 2.0 * k3x[i] + k4x[i]) / 6.0)
                    .collect();
                let nv_v: Vec<f64> = (0..n)
                    .map(|i| tang[i] + dt * (k1v[i] + 2.0 * k2v[i] + 2.0 * k3v[i] + k4v[i]) / 6.0)
                    .collect();
                Ok((nx_v, nv_v))
            };

            for step in 0..total_steps {
                let (nx_v, nv_v) = rk4_step(&x, &v)?;
                let norm: f64 = nv_v.iter().map(|t| t * t).sum::<f64>().sqrt();
                if !norm.is_finite() || norm < 1e-30 {
                    return Err(MathError::Domain("Trajectory or tangent vector diverged/collapsed during Lyapunov integration.".into()));
                }
                if step >= trans_steps {
                    lyap_sum += norm.ln();
                    meas_time += dt;
                }
                x = nx_v;
                v = nv_v.into_iter().map(|t| t / norm).collect();
            }

            let l1 = if meas_time > 0.0 { lyap_sum / meas_time } else { 0.0 };
            Ok(json!({
                "max_lyapunov_exponent": f64_to_json(l1),
                "is_chaotic": l1 > 0.05,
                "measured_time": meas_time,
                "dt": dt,
                "final_state": x,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown dynamical_system sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 5. 1D Discrete Map (Lyapunov, Period Detection, Bifurcation)
// ============================================================

fn op_discrete_map(params: &Value) -> MathResult<Value> {
    let expr_s = params["expression"]
        .as_str()
        .ok_or_else(|| MathError::Parse("Provide 'expression' for x_{n+1} = f(x_n).".into()))?;
    let var = params["variable"].as_str().unwrap_or("x");
    let f_expr = parse_expr(expr_s)?;
    let df_expr = differentiate(&f_expr, var).ok();
    let x0 = params["x0"].as_f64().unwrap_or(0.2);
    let steps = params["steps"].as_u64().unwrap_or(200).clamp(10, 20_000) as usize;
    let transient = params["transient"]
        .as_u64()
        .or_else(|| {
            params["transient"]
                .as_f64()
                .filter(|&v| v.is_finite() && v >= 0.0)
                .map(|v| v as u64)
        })
        .unwrap_or(100)
        .min(10_000) as usize;

    let eval_f = |x: f64, env: &mut HashMap<String, f64>| -> MathResult<f64> {
        env.insert(var.into(), x);
        f_expr.eval_f64(env)
    };
    let eval_df = |x: f64, env: &mut HashMap<String, f64>| -> f64 {
        env.insert(var.into(), x);
        if let Some(ref df) = df_expr
            && let Ok(v) = df.eval_f64(env)
            && v.is_finite()
        {
            return v;
        }
        let h = 1e-7;
        env.insert(var.into(), x + h);
        let fp = f_expr.eval_f64(env).unwrap_or(f64::NAN);
        env.insert(var.into(), x - h);
        let fm = f_expr.eval_f64(env).unwrap_or(f64::NAN);
        (fp - fm) / (2.0 * h)
    };

    let mut env = HashMap::new();
    let mut x = x0;
    for _ in 0..transient {
        x = eval_f(x, &mut env)?;
        if !x.is_finite() || x.abs() > 1e12 {
            break;
        }
    }

    let mut orbit = Vec::with_capacity(steps);
    let mut lyap_sum = 0.0;
    let mut valid_n = 0usize;
    for _ in 0..steps {
        let d = eval_df(x, &mut env).abs();
        if d > 1e-18 && d.is_finite() {
            lyap_sum += d.ln();
            valid_n += 1;
        }
        x = eval_f(x, &mut env)?;
        orbit.push(x);
        if !x.is_finite() || x.abs() > 1e12 {
            break;
        }
    }
    let lyapunov = if valid_n > 0 { lyap_sum / (valid_n as f64) } else { f64::NAN };

    // Detect asymptotic period 1..=32 from tail of orbit
    let mut period: Option<usize> = None;
    if orbit.len() >= 64 {
        let last = *orbit.last().unwrap();
        for p in 1..=32 {
            let matches = (0..3).all(|k| {
                let idx = orbit.len() - 1 - k * p;
                idx >= p && (orbit[idx] - last).abs() < 1e-6 && (orbit[idx - p] - orbit[idx]).abs() < 1e-6
            });
            if matches {
                period = Some(p);
                break;
            }
        }
    }

    let tail_start = orbit.len().saturating_sub(32);
    let mut out = json!({
        "expression": expr_s,
        "x0": x0,
        "lyapunov_exponent": f64_to_json(lyapunov),
        "is_chaotic": lyapunov.is_finite() && lyapunov > 1e-3,
        "period": period.map(|p| json!(p)).unwrap_or_else(|| json!("aperiodic_or_high_period")),
        "orbit_tail": orbit[tail_start..].iter().copied().map(f64_to_json).collect::<Vec<_>>(),
    });

    if let Some(bif) = params.get("bifurcation").and_then(Value::as_object)
        && let (Some(p_name), Some(p_start), Some(p_end)) = (
            bif.get("param").and_then(Value::as_str),
            bif.get("start").and_then(Value::as_f64),
            bif.get("end").and_then(Value::as_f64),
        )
    {
        let samples = bif.get("samples").and_then(Value::as_u64).unwrap_or(20).clamp(2, 100) as usize;
        let mut sweep = Vec::with_capacity(samples);
        for i in 0..samples {
            let pv = p_start + (p_end - p_start) * (i as f64) / ((samples - 1) as f64);
            let mut benv = HashMap::new();
            benv.insert(p_name.to_string(), pv);
            let mut bx = x0;
            for _ in 0..transient {
                benv.insert(var.into(), bx);
                bx = f_expr.eval_f64(&benv).unwrap_or(f64::NAN);
                if !bx.is_finite() {
                    break;
                }
            }
            let mut pts = Vec::with_capacity(8);
            for _ in 0..8 {
                benv.insert(var.into(), bx);
                bx = f_expr.eval_f64(&benv).unwrap_or(f64::NAN);
                pts.push(f64_to_json(bx));
            }
            sweep.push(json!({ "param": pv, "attractor_points": pts }));
        }
        out["bifurcation"] = json!(sweep);
    }

    Ok(out)
}
