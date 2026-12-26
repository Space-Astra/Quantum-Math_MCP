//! Stochastic Processes, Queueing Theory, CTMC, Gambler's Ruin & Hidden Markov Models (Pure Rust).
//!
//! Operations:
//! - `sde_simulate`: Euler-Maruyama / Milstein Monte Carlo for GBM, OU, CIR & custom SDEs
//! - `queueing_theory`: Exact M/M/1, M/M/c (Erlang-C), M/M/c/K, M/M/c/c (Erlang-B) & M/G/1 (Pollaczek-Khinchine)
//! - `ctmc_analyze`: Continuous-time Markov chain stationary πQ=0, transient exp(Qt) & absorption times
//! - `random_walk_gambler`: Exact Gambler's Ruin probabilities/expected duration & Poisson process metrics
//! - `hmm_inference`: Scaled Forward-Backward log-likelihood/posteriors & log-space Viterbi decoding

use std::collections::HashMap;
use std::f64::consts::PI;

use nalgebra::{DMatrix, DVector};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{Value, json};
use statrs::distribution::{Discrete, DiscreteCDF, Poisson};

use crate::cas::parser::parse_expr;
use crate::engines::linalg::{matrix_exp_f64, parse_f64_matrix};
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `stochastic_processes`.
pub fn dispatch_stochastic(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "sde_simulate" => op_sde(params),
        "queueing_theory" => op_queueing(params),
        "ctmc_analyze" => op_ctmc(params),
        "random_walk_gambler" => op_random_walk(params),
        "hmm_inference" => op_hmm(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown stochastic_processes operation '{op}'. Supported: sde_simulate, queueing_theory, ctmc_analyze, random_walk_gambler, hmm_inference."
        ))),
    }
}

fn rand_normal(rng: &mut StdRng) -> f64 {
    let u1: f64 = rng.r#gen::<f64>().max(1e-15);
    let u2: f64 = rng.r#gen::<f64>();
    (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()
}

// ============================================================
// 1. SDE Simulation (GBM, OU, CIR, Custom)
// ============================================================

fn op_sde(params: &Value) -> MathResult<Value> {
    let model = params["model"].as_str().unwrap_or("gbm").to_lowercase();
    let x0 = params["x0"].as_f64().unwrap_or(100.0);
    let t_final = params["t_final"].as_f64().unwrap_or(1.0);
    if t_final <= 0.0 {
        return Err(MathError::Domain("t_final must be > 0.".into()));
    }
    let steps = params["steps"].as_u64().unwrap_or(200).clamp(1, 2000) as usize;
    let paths = params["paths"].as_u64().unwrap_or(500).clamp(1, 5000) as usize;
    let seed = params["seed"].as_u64().unwrap_or(42);
    let scheme = params["scheme"].as_str().unwrap_or("milstein").to_lowercase();
    let dt = t_final / (steps as f64);
    let sqrt_dt = dt.sqrt();

    let mu = params["mu"].as_f64().unwrap_or(0.05);
    let sigma = params["sigma"].as_f64().unwrap_or(0.2);
    let theta = params["theta"].as_f64().unwrap_or(1.0);
    let custom_drift = if model == "custom" {
        Some(parse_expr(params["drift_expr"].as_str().ok_or_else(|| MathError::Parse("Provide 'drift_expr'.".into()))?)?)
    } else {
        None
    };
    let custom_diff = if model == "custom" {
        Some(parse_expr(params["diffusion_expr"].as_str().ok_or_else(|| MathError::Parse("Provide 'diffusion_expr'.".into()))?)?)
    } else {
        None
    };

    let mut rng = StdRng::seed_from_u64(seed);
    let mut terminals = Vec::with_capacity(paths);
    let mut sample_paths = Vec::new();
    let stride = (steps / 40).max(1);
    let mut env = HashMap::with_capacity(2);

    for p in 0..paths {
        let mut x = x0;
        let mut traj = if p < 3 { vec![x] } else { Vec::new() };
        for step in 1..=steps {
            let t = ((step - 1) as f64) * dt;
            let z = rand_normal(&mut rng);
            let dw = sqrt_dt * z;
            match model.as_str() {
                "gbm" => {
                    let mil = if scheme == "milstein" {
                        0.5 * sigma * sigma * x * (dw * dw - dt)
                    } else {
                        0.0
                    };
                    x += mu * x * dt + sigma * x * dw + mil;
                }
                "ou" => {
                    x += theta * (mu - x) * dt + sigma * dw;
                }
                "cir" => {
                    let x_pos = x.max(0.0);
                    let mil = if scheme == "milstein" {
                        0.25 * sigma * sigma * (dw * dw - dt)
                    } else {
                        0.0
                    };
                    x = (x + theta * (mu - x_pos) * dt + sigma * x_pos.sqrt() * dw + mil).max(0.0);
                }
                "custom" => {
                    env.insert("x".into(), x);
                    env.insert("t".into(), t);
                    let a = custom_drift.as_ref().unwrap().eval_f64(&env)?;
                    let b = custom_diff.as_ref().unwrap().eval_f64(&env)?;
                    x += a * dt + b * dw;
                }
                _ => return Err(MathError::Unsupported(format!("Unknown SDE model '{model}'."))),
            }
            if p < 3 && (step % stride == 0 || step == steps) {
                traj.push(x);
            }
        }
        terminals.push(x);
        if p < 3 {
            sample_paths.push(traj);
        }
    }

    let mean = terminals.iter().sum::<f64>() / (paths as f64);
    let var = terminals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (paths as f64);
    terminals.sort_by(f64::total_cmp);
    let q = |prob: f64| -> f64 {
        let idx = ((prob * ((terminals.len() - 1) as f64)).round() as usize).min(terminals.len() - 1);
        terminals[idx]
    };

    let (theo_mean, theo_std) = match model.as_str() {
        "gbm" => {
            let tm = x0 * (mu * t_final).exp();
            let tv = x0 * x0 * (2.0 * mu * t_final).exp() * ((sigma * sigma * t_final).exp() - 1.0);
            (Some(tm), Some(tv.max(0.0).sqrt()))
        }
        "ou" => {
            let tm = mu + (x0 - mu) * (-theta * t_final).exp();
            let tv = (sigma * sigma / (2.0 * theta)) * (1.0 - (-2.0 * theta * t_final).exp());
            (Some(tm), Some(tv.max(0.0).sqrt()))
        }
        _ => (None, None),
    };

    Ok(json!({
        "model": model,
        "scheme": scheme,
        "paths": paths,
        "steps": steps,
        "terminal_mean": mean,
        "terminal_std": var.sqrt(),
        "quantiles": {
            "p05": q(0.05), "p25": q(0.25), "p50": q(0.50), "p75": q(0.75), "p95": q(0.95),
        },
        "theoretical_mean": theo_mean,
        "theoretical_std": theo_std,
        "sample_paths": sample_paths,
    }))
}

// ============================================================
// 2. Queueing Theory (M/M/1, M/M/c, M/M/c/K, M/M/c/c, M/G/1)
// ============================================================

fn fact_f64(n: usize) -> f64 {
    (1..=n).fold(1.0, |acc, k| acc * (k as f64))
}

fn op_queueing(params: &Value) -> MathResult<Value> {
    let model = params["model"].as_str().unwrap_or("mm1").to_lowercase();
    let lam = params["lambda"].as_f64().ok_or_else(|| MathError::Parse("Provide arrival rate 'lambda'.".into()))?;
    let mu = params["mu"].as_f64().ok_or_else(|| MathError::Parse("Provide service rate 'mu'.".into()))?;
    if lam <= 0.0 || mu <= 0.0 {
        return Err(MathError::Domain("lambda and mu must be > 0.".into()));
    }
    let c = params["servers"].as_u64().unwrap_or(1).clamp(1, 100) as usize;
    let a = lam / mu;

    match model.as_str() {
        "mm1" => {
            let rho = a;
            if rho >= 1.0 {
                return Ok(json!({ "model": "M/M/1", "rho": rho, "stable": false }));
            }
            let l = rho / (1.0 - rho);
            let lq = rho * rho / (1.0 - rho);
            Ok(json!({
                "model": "M/M/1",
                "rho": rho,
                "stable": true,
                "P0": 1.0 - rho,
                "L": l,
                "Lq": lq,
                "W": l / lam,
                "Wq": lq / lam,
            }))
        }
        "mmc" => {
            let rho = a / (c as f64);
            if rho >= 1.0 {
                return Ok(json!({ "model": "M/M/c", "servers": c, "rho": rho, "stable": false }));
            }
            let s1: f64 = (0..c).map(|k| a.powi(k as i32) / fact_f64(k)).sum();
            let s2 = a.powi(c as i32) / (fact_f64(c) * (1.0 - rho));
            let p0 = 1.0 / (s1 + s2);
            let p_wait = s2 * p0;
            let lq = p_wait * rho / (1.0 - rho);
            let l = lq + a;
            Ok(json!({
                "model": "M/M/c",
                "servers": c,
                "rho": rho,
                "stable": true,
                "P0": p0,
                "erlang_c_wait_prob": p_wait,
                "L": l,
                "Lq": lq,
                "W": l / lam,
                "Wq": lq / lam,
            }))
        }
        "mmcc" | "erlang_b" => {
            let inv_b = (0..=c).map(|k| a.powi(k as i32) / fact_f64(k)).sum::<f64>();
            let p_block = (a.powi(c as i32) / fact_f64(c)) / inv_b;
            let lam_eff = lam * (1.0 - p_block);
            Ok(json!({
                "model": "M/M/c/c (Erlang-B)",
                "servers": c,
                "offered_traffic": a,
                "stable": true,
                "erlang_b_block_prob": p_block,
                "effective_arrival_rate": lam_eff,
                "L": lam_eff / mu,
                "W": 1.0 / mu,
            }))
        }
        "mmck" => {
            let k_cap = params["capacity"].as_u64().unwrap_or(c as u64 + 5).max(c as u64) as usize;
            let mut unnorm = Vec::with_capacity(k_cap + 1);
            for n in 0..=k_cap {
                let val = if n < c {
                    a.powi(n as i32) / fact_f64(n)
                } else {
                    a.powi(n as i32) / (fact_f64(c) * (c as f64).powi((n - c) as i32))
                };
                unnorm.push(val);
            }
            let z: f64 = unnorm.iter().sum();
            let probs: Vec<f64> = unnorm.into_iter().map(|v| v / z).collect();
            let p_block = probs[k_cap];
            let lam_eff = lam * (1.0 - p_block);
            let l: f64 = probs.iter().enumerate().map(|(n, &p)| (n as f64) * p).sum();
            let lq: f64 = probs.iter().enumerate().skip(c).map(|(n, &p)| ((n - c) as f64) * p).sum();
            Ok(json!({
                "model": "M/M/c/K",
                "servers": c,
                "capacity": k_cap,
                "stable": true,
                "P0": probs[0],
                "P_block": p_block,
                "effective_arrival_rate": lam_eff,
                "L": l,
                "Lq": lq,
                "W": l / lam_eff,
                "Wq": lq / lam_eff,
            }))
        }
        "mg1" => {
            let rho = a;
            if rho >= 1.0 {
                return Ok(json!({ "model": "M/G/1", "rho": rho, "stable": false }));
            }
            let var_s = params["service_var"].as_f64().unwrap_or(1.0 / (mu * mu));
            let es2 = var_s + 1.0 / (mu * mu);
            let lq = lam * lam * es2 / (2.0 * (1.0 - rho));
            let l = lq + rho;
            Ok(json!({
                "model": "M/G/1 (Pollaczek-Khinchine)",
                "rho": rho,
                "stable": true,
                "L": l,
                "Lq": lq,
                "W": l / lam,
                "Wq": lq / lam,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown queueing model '{model}'."))),
    }
}

// ============================================================
// 3. Continuous-Time Markov Chains (CTMC)
// ============================================================

fn op_ctmc(params: &Value) -> MathResult<Value> {
    let q = parse_f64_matrix(params.get("Q").ok_or_else(|| MathError::Parse("Provide generator matrix 'Q'.".into()))?)?;
    let n = q.nrows();
    if n == 0 || q.ncols() != n {
        return Err(MathError::Dimension("Generator matrix Q must be square.".into()));
    }
    let absorbing: Vec<usize> = (0..n).filter(|&i| q[(i, i)].abs() < 1e-12 && (0..n).all(|j| q[(i, j)].abs() < 1e-12)).collect();
    let transient: Vec<usize> = (0..n).filter(|i| !absorbing.contains(i)).collect();

    // Stationary distribution: solve Q^T * pi = 0, sum(pi) = 1
    let mut a = DMatrix::<f64>::zeros(n + 1, n);
    let qt = q.transpose();
    a.view_mut((0, 0), (n, n)).copy_from(&qt);
    for j in 0..n {
        a[(n, j)] = 1.0;
    }
    let mut b = DVector::<f64>::zeros(n + 1);
    b[n] = 1.0;
    let svd = a.svd(true, true);
    let pi_sol = svd.solve(&b, 1e-10).ok();
    let stationary: Option<Vec<f64>> = pi_sol.map(|v| {
        let s: f64 = v.iter().copied().sum();
        v.iter().map(|&x| if s.abs() > 1e-12 { x / s } else { x }).collect()
    });

    let mut out = json!({
        "states": n,
        "absorbing_states": absorbing,
        "stationary_distribution": stationary,
    });

    if !absorbing.is_empty() && !transient.is_empty() {
        let nt = transient.len();
        let mut q_tt = DMatrix::<f64>::zeros(nt, nt);
        for (i, &ri) in transient.iter().enumerate() {
            for (j, &cj) in transient.iter().enumerate() {
                q_tt[(i, j)] = -q[(ri, cj)];
            }
        }
        if let Some(inv) = q_tt.try_inverse() {
            let ones = DVector::from_element(nt, 1.0);
            let mean_t = inv * ones;
            out["mean_absorption_times"] = json!({
                "transient_states": transient,
                "expected_time": mean_t.iter().copied().collect::<Vec<_>>(),
            });
        }
    }

    if let Some(t) = params["t"].as_f64() {
        let pt = matrix_exp_f64(&(&q * t))?;
        let pt_json: Vec<Vec<Value>> = (0..n)
            .map(|i| (0..n).map(|j| f64_to_json(pt[(i, j)])).collect())
            .collect();
        out["transient_time"] = json!(t);
        out["transition_matrix_Pt"] = json!(pt_json);
        if let Some(pi0_arr) = params.get("initial_dist").and_then(Value::as_array)
            && pi0_arr.len() == n
        {
            let pi0 = DVector::from_vec(pi0_arr.iter().filter_map(Value::as_f64).collect());
            let dist = pi0.transpose() * pt;
            out["state_dist_at_t"] = json!(dist.iter().copied().collect::<Vec<_>>());
        }
    }

    Ok(out)
}

// ============================================================
// 4. Gambler's Ruin & Poisson Process
// ============================================================

fn op_random_walk(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("gambler").to_lowercase();
    if sub_op == "poisson_process" {
        let rate = params["rate"].as_f64().ok_or_else(|| MathError::Parse("Provide 'rate'.".into()))?;
        let t = params["time"].as_f64().unwrap_or(1.0);
        let k = params["k"].as_u64().unwrap_or(0);
        let pois = Poisson::new(rate * t).map_err(|e| MathError::Domain(e.to_string()))?;
        return Ok(json!({
            "rate": rate,
            "time": t,
            "expected_arrivals": rate * t,
            "variance": rate * t,
            "k": k,
            "pmf_k": pois.pmf(k),
            "cdf_k": pois.cdf(k),
            "kth_waiting_time_mean": (k as f64) / rate,
            "kth_waiting_time_var": (k as f64) / (rate * rate),
        }));
    }

    let k = params["start_wealth"].as_f64().ok_or_else(|| MathError::Parse("Provide 'start_wealth' k.".into()))?;
    let n = params["target_wealth"].as_f64().ok_or_else(|| MathError::Parse("Provide 'target_wealth' N.".into()))?;
    let p = params["win_prob"].as_f64().unwrap_or(0.5);
    if !(0.0..1.0).contains(&p) || p == 0.0 || k < 0.0 || k > n || n <= 0.0 {
        return Err(MathError::Domain("Requires 0 < p < 1 and 0 <= k <= N, N > 0.".into()));
    }
    let q = 1.0 - p;
    let (win_prob, exp_steps) = if (p - 0.5).abs() < 1e-12 {
        (k / n, k * (n - k))
    } else {
        let r = q / p;
        let wp = (1.0 - r.powf(k)) / (1.0 - r.powf(n));
        let es = (k - n * wp) / (q - p);
        (wp, es)
    };
    Ok(json!({
        "start_wealth": k,
        "target_wealth": n,
        "step_win_prob": p,
        "win_probability": win_prob,
        "ruin_probability": 1.0 - win_prob,
        "expected_duration": exp_steps,
    }))
}

// ============================================================
// 5. Hidden Markov Models (Scaled Forward-Backward + Viterbi)
// ============================================================

fn op_hmm(params: &Value) -> MathResult<Value> {
    let pi: Vec<f64> = params["initial"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'initial' distribution vector.".into()))?
        .iter()
        .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("initial must be numeric.".into())))
        .collect::<MathResult<_>>()?;
    let a_mat = parse_f64_matrix(params.get("transition").ok_or_else(|| MathError::Parse("Provide 'transition' matrix A.".into()))?)?;
    let b_mat = parse_f64_matrix(params.get("emission").ok_or_else(|| MathError::Parse("Provide 'emission' matrix B.".into()))?)?;
    let obs: Vec<usize> = params["observations"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'observations' integer index array.".into()))?
        .iter()
        .map(|v| v.as_u64().map(|u| u as usize).ok_or_else(|| MathError::Parse("observations must be integers.".into())))
        .collect::<MathResult<_>>()?;

    let n = pi.len();
    let m = b_mat.ncols();
    let t_len = obs.len();
    if n == 0 || t_len == 0 || a_mat.nrows() != n || a_mat.ncols() != n || b_mat.nrows() != n {
        return Err(MathError::Dimension("Incompatible HMM dimensions.".into()));
    }
    if obs.iter().any(|&o| o >= m) {
        return Err(MathError::Domain(format!("Observation index out of range 0..{m}.")));
    }

    // Scaled Forward
    let mut alpha = vec![vec![0.0; n]; t_len];
    let mut scales = vec![0.0; t_len];
    for i in 0..n {
        alpha[0][i] = pi[i] * b_mat[(i, obs[0])];
    }
    let s0: f64 = alpha[0].iter().sum();
    scales[0] = if s0 > 0.0 { 1.0 / s0 } else { 1.0 };
    for v in &mut alpha[0] {
        *v *= scales[0];
    }
    for t in 1..t_len {
        for j in 0..n {
            let sum: f64 = (0..n).map(|i| alpha[t - 1][i] * a_mat[(i, j)]).sum();
            alpha[t][j] = sum * b_mat[(j, obs[t])];
        }
        let st: f64 = alpha[t].iter().sum();
        scales[t] = if st > 0.0 { 1.0 / st } else { 1.0 };
        for v in &mut alpha[t] {
            *v *= scales[t];
        }
    }
    let log_lik: f64 = -scales.iter().map(|c| c.max(1e-300).ln()).sum::<f64>();

    // Scaled Backward
    let mut beta = vec![vec![0.0; n]; t_len];
    for v in &mut beta[t_len - 1] {
        *v = scales[t_len - 1];
    }
    for t in (0..(t_len - 1)).rev() {
        for i in 0..n {
            let sum: f64 = (0..n).map(|j| a_mat[(i, j)] * b_mat[(j, obs[t + 1])] * beta[t + 1][j]).sum();
            beta[t][i] = sum * scales[t];
        }
    }
    let gamma: Vec<Vec<f64>> = (0..t_len)
        .map(|t| {
            let raw: Vec<f64> = (0..n).map(|i| alpha[t][i] * beta[t][i]).collect();
            let s: f64 = raw.iter().sum();
            if s > 0.0 { raw.into_iter().map(|v| v / s).collect() } else { raw }
        })
        .collect();

    // Log-space Viterbi
    let lg = |x: f64| if x > 0.0 { x.ln() } else { -1e30 };
    let mut dp = vec![vec![-1e30; n]; t_len];
    let mut back = vec![vec![0usize; n]; t_len];
    for i in 0..n {
        dp[0][i] = lg(pi[i]) + lg(b_mat[(i, obs[0])]);
    }
    for t in 1..t_len {
        for j in 0..n {
            let mut best_v = -1e30;
            let mut best_i = 0usize;
            for i in 0..n {
                let cand = dp[t - 1][i] + lg(a_mat[(i, j)]);
                if cand > best_v {
                    best_v = cand;
                    best_i = i;
                }
            }
            dp[t][j] = best_v + lg(b_mat[(j, obs[t])]);
            back[t][j] = best_i;
        }
    }
    let (mut last_state, &viterbi_lp) = dp[t_len - 1]
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();
    let mut path = vec![0usize; t_len];
    path[t_len - 1] = last_state;
    for t in (1..t_len).rev() {
        last_state = back[t][last_state];
        path[t - 1] = last_state;
    }

    Ok(json!({
        "log_likelihood": log_lik,
        "viterbi_path": path,
        "viterbi_log_prob": viterbi_lp,
        "posterior_gamma": gamma,
    }))
}
