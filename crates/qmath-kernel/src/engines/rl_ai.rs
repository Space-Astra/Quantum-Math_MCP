//! Reinforcement Learning, RLHF & AI Evaluation Mathematics Engine (Pure Rust).
//!
//! Operations:
//! - `mdp_solve`: Exact tabular Value Iteration & Policy Iteration (linear solve `(I - γ P^π) V = r^π`)
//! - `bandit_allocate`: UCB1, KL-UCB (Bernoulli KL binary search), Thompson Sampling, and EXP3
//! - `policy_gradient_rlhf`: Exact GAE(λ), PPO clipped surrogate, and GRPO (group-normalized + Schulman KL)
//! - `mcts_ucb`: UCT & AlphaZero PUCT scores, visit-count policy π(a) ∝ N(a)^(1/τ), entropy
//! - `calibration_eval_ai`: Exact unbiased Pass@k, ECE/MCE/Brier/NLL + Temperature Scaling T*,
//!   McNemar's exact binomial test + Wilson 95% CI, and Bradley-Terry / Chatbot Arena Elo MLE

use nalgebra::{DMatrix, DVector};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{Value, json};

use crate::engines::linalg::parse_f64_matrix;
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `rl_control_ai`.
pub fn dispatch_rl_ai(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "mdp_solve" => op_mdp_solve(params),
        "bandit_allocate" => op_bandit(params),
        "policy_gradient_rlhf" | "gae" | "ppo" | "grpo" => {
            let sub = params["sub_op"]
                .as_str()
                .map(str::to_lowercase)
                .unwrap_or_else(|| op.to_lowercase());
            match sub.as_str() {
                "gae" => op_gae(params),
                "ppo" => op_ppo(params),
                "grpo" => op_grpo(params),
                _ => Err(MathError::Parse("Specify sub_op: 'gae', 'ppo', or 'grpo'.".into())),
            }
        }
        "mcts_ucb" => op_mcts_ucb(params),
        "calibration_eval_ai" | "pass_at_k" | "calibration" | "significance" | "elo_bt" => {
            let sub = params["sub_op"]
                .as_str()
                .map(str::to_lowercase)
                .unwrap_or_else(|| op.to_lowercase());
            match sub.as_str() {
                "pass_at_k" => op_pass_at_k(params),
                "calibration" => op_calibration(params),
                "significance" => op_mcnemar(params),
                "elo_bt" | "elo" => op_elo_bt(params),
                _ => Err(MathError::Parse("Specify sub_op: 'pass_at_k', 'calibration', 'significance', or 'elo_bt'.".into())),
            }
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown rl_control_ai operation '{op}'. Supported: mdp_solve, bandit_allocate, policy_gradient_rlhf, mcts_ucb, calibration_eval_ai."
        ))),
    }
}

fn parse_vec(v: Option<&Value>, label: &str) -> MathResult<Vec<f64>> {
    let arr = v
        .and_then(Value::as_array)
        .ok_or_else(|| MathError::Parse(format!("Provide numeric array '{label}'.")))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(
            item.as_f64()
                .ok_or_else(|| MathError::Parse(format!("Element of '{label}' must be numeric.")))?,
        );
    }
    Ok(out)
}

// ============================================================
// 1. Exact Tabular MDP Solver (Value Iteration / Policy Iteration)
// ============================================================

fn op_mdp_solve(params: &Value) -> MathResult<Value> {
    let ns = params["n_states"].as_u64().ok_or_else(|| MathError::Parse("Provide 'n_states'.".into()))? as usize;
    let na = params["n_actions"].as_u64().ok_or_else(|| MathError::Parse("Provide 'n_actions'.".into()))? as usize;
    let gamma = params["gamma"].as_f64().unwrap_or(0.95);
    if ns == 0 || na == 0 || !(0.0..1.0).contains(&gamma) {
        return Err(MathError::Domain("Require n_states > 0, n_actions > 0, and 0 <= gamma < 1.".into()));
    }
    let t_arr = params["transitions"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 3D 'transitions' [S][A][S].".into()))?;
    if t_arr.len() != ns {
        return Err(MathError::Dimension("transitions outer len must equal n_states.".into()));
    }
    let mut trans = vec![vec![vec![0.0_f64; ns]; na]; ns];
    for s in 0..ns {
        let sa = t_arr[s].as_array().ok_or_else(|| MathError::Parse("Invalid transitions[s].".into()))?;
        if sa.len() != na {
            return Err(MathError::Dimension("transitions[s] len must equal n_actions.".into()));
        }
        for a in 0..na {
            let probs = parse_vec(Some(&sa[a]), "transitions[s][a]")?;
            if probs.len() != ns {
                return Err(MathError::Dimension("transitions[s][a] len must equal n_states.".into()));
            }
            trans[s][a] = probs;
        }
    }

    let r_arr = params["rewards"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'rewards' [S][A] or [S][A][S].".into()))?;
    let mut r_sa = vec![vec![0.0_f64; na]; ns];
    for s in 0..ns {
        let ra = r_arr[s].as_array().ok_or_else(|| MathError::Parse("Invalid rewards[s].".into()))?;
        for a in 0..na {
            if let Some(sub) = ra[a].as_array() {
                let mut er = 0.0;
                for sp in 0..ns {
                    er += trans[s][a][sp] * sub[sp].as_f64().unwrap_or(0.0);
                }
                r_sa[s][a] = er;
            } else {
                r_sa[s][a] = ra[a].as_f64().unwrap_or(0.0);
            }
        }
    }

    let method = params["method"].as_str().unwrap_or("policy_iteration").to_lowercase();
    let tol = params["tol"].as_f64().unwrap_or(1e-10);
    let max_iters = params["max_iters"].as_u64().unwrap_or(10_000) as usize;

    let mut v = vec![0.0_f64; ns];
    let mut policy = vec![0usize; ns];
    let mut iters = 0usize;

    if method == "value_iteration" {
        for it in 1..=max_iters {
            iters = it;
            let mut max_diff = 0.0_f64;
            let mut nv = vec![0.0_f64; ns];
            for s in 0..ns {
                let mut best_q = f64::NEG_INFINITY;
                let mut best_a = 0usize;
                for a in 0..na {
                    let q = r_sa[s][a] + gamma * (0..ns).map(|sp| trans[s][a][sp] * v[sp]).sum::<f64>();
                    if q > best_q {
                        best_q = q;
                        best_a = a;
                    }
                }
                nv[s] = best_q;
                policy[s] = best_a;
                max_diff = max_diff.max((nv[s] - v[s]).abs());
            }
            v = nv;
            if max_diff < tol {
                break;
            }
        }
    } else {
        for it in 1..=max_iters.min(500) {
            iters = it;
            // Exact policy evaluation: (I - gamma * P^pi) V = r^pi
            let mut mat = DMatrix::<f64>::identity(ns, ns);
            let mut rhs = DVector::<f64>::zeros(ns);
            for s in 0..ns {
                let a = policy[s];
                rhs[s] = r_sa[s][a];
                for sp in 0..ns {
                    mat[(s, sp)] -= gamma * trans[s][a][sp];
                }
            }
            if let Some(sol) = mat.lu().solve(&rhs) {
                for s in 0..ns {
                    v[s] = sol[s];
                }
            } else {
                return Err(MathError::Eval("Policy evaluation system is singular.".into()));
            }
            let mut stable = true;
            for s in 0..ns {
                let mut best_q = f64::NEG_INFINITY;
                let mut best_a = policy[s];
                for a in 0..na {
                    let q = r_sa[s][a] + gamma * (0..ns).map(|sp| trans[s][a][sp] * v[sp]).sum::<f64>();
                    if q > best_q + 1e-12 {
                        best_q = q;
                        best_a = a;
                    }
                }
                if best_a != policy[s] {
                    policy[s] = best_a;
                    stable = false;
                }
            }
            if stable {
                break;
            }
        }
    }

    let mut q_vals = vec![vec![0.0_f64; na]; ns];
    let mut adv = vec![vec![0.0_f64; na]; ns];
    let mut residual = 0.0_f64;
    for s in 0..ns {
        let mut max_q = f64::NEG_INFINITY;
        for a in 0..na {
            let q = r_sa[s][a] + gamma * (0..ns).map(|sp| trans[s][a][sp] * v[sp]).sum::<f64>();
            q_vals[s][a] = q;
            adv[s][a] = q - v[s];
            max_q = max_q.max(q);
        }
        residual = residual.max((max_q - v[s]).abs());
    }

    Ok(json!({
        "method": method,
        "gamma": gamma,
        "iterations": iters,
        "bellman_residual": residual,
        "values": v,
        "q_values": q_vals,
        "advantages": adv,
        "policy": policy,
    }))
}

// ============================================================
// 2. Multi-Armed Bandits (UCB1, KL-UCB, Thompson, EXP3)
// ============================================================

fn bernoulli_kl(p: f64, q: f64) -> f64 {
    let pc = p.clamp(1e-15, 1.0 - 1e-15);
    let qc = q.clamp(1e-15, 1.0 - 1e-15);
    let mut res = 0.0;
    if p > 0.0 { res += p * (pc / qc).ln(); }
    if p < 1.0 { res += (1.0 - p) * ((1.0 - pc) / (1.0 - qc)).ln(); }
    res
}

fn kl_ucb_upper(p: f64, rhs: f64) -> f64 {
    if p >= 1.0 - 1e-12 {
        return 1.0;
    }
    let mut lo = p.max(0.0);
    let mut hi = 1.0 - 1e-12;
    for _ in 0..48 {
        let mid = 0.5 * (lo + hi);
        if bernoulli_kl(p, mid) > rhs {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    0.5 * (lo + hi)
}

fn sample_gamma_marsaglia(alpha: f64, rng: &mut StdRng) -> f64 {
    if alpha < 1.0 {
        let u: f64 = rng.r#gen::<f64>().max(1e-30);
        return sample_gamma_marsaglia(alpha + 1.0, rng) * u.powf(1.0 / alpha);
    }
    let d = alpha - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    loop {
        let u1: f64 = rng.r#gen::<f64>().max(1e-30);
        let u2: f64 = rng.r#gen::<f64>();
        let z = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
        let v = (1.0 + c * z).powi(3);
        if v <= 0.0 {
            continue;
        }
        let u: f64 = rng.r#gen();
        if u < 1.0 - 0.0331 * z.powi(4) || u.ln() < 0.5 * z * z + d * (1.0 - v + v.ln()) {
            return d * v;
        }
    }
}

fn op_bandit(params: &Value) -> MathResult<Value> {
    let counts = parse_vec(params.get("counts"), "counts")?;
    let rewards = parse_vec(params.get("rewards").or_else(|| params.get("successes")), "rewards")?;
    if counts.is_empty() || counts.len() != rewards.len() {
        return Err(MathError::Dimension("counts and rewards must be non-empty and same length.".into()));
    }
    let k = counts.len();
    let total_t: f64 = counts.iter().sum::<f64>().max(1.0);
    let c = params["c"].as_f64().unwrap_or(2.0_f64.sqrt());
    let algo = params["algorithm"].as_str().unwrap_or("ucb1").to_lowercase();

    match algo.as_str() {
        "ucb1" => {
            let scores: Vec<f64> = (0..k)
                .map(|i| {
                    if counts[i] <= 0.0 {
                        f64::INFINITY
                    } else {
                        rewards[i] / counts[i] + c * (total_t.ln() / counts[i]).sqrt()
                    }
                })
                .collect();
            let best = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);
            Ok(json!({ "algorithm": "ucb1", "scores": scores.iter().map(|&x| f64_to_json(x)).collect::<Vec<_>>(), "selected_arm": best }))
        }
        "kl_ucb" => {
            let scores: Vec<f64> = (0..k)
                .map(|i| {
                    if counts[i] <= 0.0 {
                        1.0
                    } else {
                        let p = (rewards[i] / counts[i]).clamp(0.0, 1.0);
                        let rhs = (total_t.ln().max(0.0) + 3.0 * total_t.max(2.0).ln().max(1.0).ln().max(0.0)) / counts[i];
                        kl_ucb_upper(p, rhs)
                    }
                })
                .collect();
            let best = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);
            Ok(json!({ "algorithm": "kl_ucb", "scores": scores, "selected_arm": best }))
        }
        "thompson" => {
            let seed = params["seed"].as_u64().unwrap_or(42);
            let mc = params["samples"].as_u64().unwrap_or(2000).clamp(100, 20_000) as usize;
            let mut rng = StdRng::seed_from_u64(seed);
            let mut wins = vec![0usize; k];
            let alphas: Vec<f64> = (0..k).map(|i| 1.0 + rewards[i].max(0.0)).collect();
            let betas: Vec<f64> = (0..k).map(|i| 1.0 + (counts[i] - rewards[i]).max(0.0)).collect();
            let means: Vec<f64> = (0..k).map(|i| alphas[i] / (alphas[i] + betas[i])).collect();
            let vars: Vec<f64> = (0..k)
                .map(|i| {
                    let s = alphas[i] + betas[i];
                    (alphas[i] * betas[i]) / (s * s * (s + 1.0))
                })
                .collect();
            for _ in 0..mc {
                let mut best_i = 0;
                let mut best_x = f64::NEG_INFINITY;
                for i in 0..k {
                    let g1 = sample_gamma_marsaglia(alphas[i], &mut rng);
                    let g2 = sample_gamma_marsaglia(betas[i], &mut rng);
                    let x = g1 / (g1 + g2).max(1e-30);
                    if x > best_x {
                        best_x = x;
                        best_i = i;
                    }
                }
                wins[best_i] += 1;
            }
            let win_probs: Vec<f64> = wins.iter().map(|&w| (w as f64) / (mc as f64)).collect();
            let best = win_probs.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);
            Ok(json!({
                "algorithm": "thompson",
                "posterior_means": means,
                "posterior_variances": vars,
                "win_probabilities": win_probs,
                "selected_arm": best,
            }))
        }
        "exp3" => {
            let eta = params["eta"].as_f64().unwrap_or(0.1);
            let ws: Vec<f64> = rewards.iter().map(|&r| (eta * r).exp()).collect();
            let wsum: f64 = ws.iter().sum();
            let probs: Vec<f64> = ws.iter().map(|&w| (1.0 - eta) * (w / wsum) + eta / (k as f64)).collect();
            let best = probs.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);
            Ok(json!({ "algorithm": "exp3", "eta": eta, "probabilities": probs, "selected_arm": best }))
        }
        other => Err(MathError::Unsupported(format!("Unknown bandit algorithm '{other}'."))),
    }
}

// ============================================================
// 3. Policy Gradient & RLHF (GAE, PPO, GRPO)
// ============================================================

fn op_gae(params: &Value) -> MathResult<Value> {
    let rewards = parse_vec(params.get("rewards"), "rewards")?;
    let values = parse_vec(params.get("values"), "values")?;
    let n = rewards.len();
    if n == 0 || values.len() != n {
        return Err(MathError::Dimension("rewards and values must be non-empty and same length.".into()));
    }
    let dones: Vec<bool> = params["dones"]
        .as_array()
        .map(|a| a.iter().map(|v| v.as_bool().unwrap_or_else(|| v.as_f64().unwrap_or(0.0) > 0.5)).collect())
        .unwrap_or_else(|| vec![false; n]);
    let next_val = params["next_value"].as_f64().unwrap_or(0.0);
    let gamma = params["gamma"].as_f64().unwrap_or(0.99);
    let lam = params["lambda"].as_f64().unwrap_or(0.95);

    let mut adv = vec![0.0; n];
    let mut gae = 0.0;
    for t in (0..n).rev() {
        let non_term = if dones[t] { 0.0 } else { 1.0 };
        let nv = if t + 1 < n { values[t + 1] } else { next_val };
        let delta = rewards[t] + gamma * nv * non_term - values[t];
        gae = delta + gamma * lam * non_term * gae;
        adv[t] = gae;
    }
    let returns: Vec<f64> = adv.iter().zip(values.iter()).map(|(&a, &v)| a + v).collect();
    Ok(json!({ "advantages": adv, "returns": returns, "gamma": gamma, "lambda": lam }))
}

fn op_ppo(params: &Value) -> MathResult<Value> {
    let lp = parse_vec(params.get("log_probs"), "log_probs")?;
    let old_lp = parse_vec(params.get("old_log_probs"), "old_log_probs")?;
    let adv = parse_vec(params.get("advantages"), "advantages")?;
    let n = lp.len();
    if n == 0 || old_lp.len() != n || adv.len() != n {
        return Err(MathError::Dimension("log_probs, old_log_probs, and advantages must be equal length.".into()));
    }
    let eps = params["clip_eps"].as_f64().unwrap_or(0.2);
    let mut surr1_sum = 0.0;
    let mut surr_clip_sum = 0.0;
    let mut clipped = 0usize;
    let mut kl_sum = 0.0;
    let mut ratios = Vec::with_capacity(n);

    for i in 0..n {
        let r = (lp[i] - old_lp[i]).exp();
        ratios.push(r);
        let s1 = r * adv[i];
        let rc = r.clamp(1.0 - eps, 1.0 + eps);
        let s2 = rc * adv[i];
        surr1_sum += s1;
        surr_clip_sum += s1.min(s2);
        if (r - 1.0).abs() > eps {
            clipped += 1;
        }
        kl_sum += (r - 1.0) - (lp[i] - old_lp[i]);
    }
    Ok(json!({
        "ratios": ratios,
        "unclipped_objective": surr1_sum / (n as f64),
        "clipped_objective": surr_clip_sum / (n as f64),
        "clip_fraction": (clipped as f64) / (n as f64),
        "approx_kl": kl_sum / (n as f64),
        "clip_eps": eps,
    }))
}

fn op_grpo(params: &Value) -> MathResult<Value> {
    let rewards = parse_vec(params.get("rewards"), "rewards")?;
    let n = rewards.len();
    if n == 0 {
        return Err(MathError::Dimension("rewards cannot be empty.".into()));
    }
    let lp = params.get("log_probs").map(|v| parse_vec(Some(v), "log_probs")).transpose()?.unwrap_or_else(|| vec![0.0; n]);
    let old_lp = params.get("old_log_probs").map(|v| parse_vec(Some(v), "old_log_probs")).transpose()?.unwrap_or_else(|| lp.clone());
    let ref_lp = params.get("ref_log_probs").map(|v| parse_vec(Some(v), "ref_log_probs")).transpose()?.unwrap_or_else(|| old_lp.clone());
    let clip_eps = params["clip_eps"].as_f64().unwrap_or(0.2);
    let kl_beta = params["kl_beta"].as_f64().unwrap_or(0.04);
    let eps_std = params["eps"].as_f64().unwrap_or(1e-8);

    let mean: f64 = rewards.iter().sum::<f64>() / (n as f64);
    let var: f64 = rewards.iter().map(|&r| (r - mean) * (r - mean)).sum::<f64>() / (n as f64);
    let std = var.sqrt();
    let adv: Vec<f64> = rewards.iter().map(|&r| (r - mean) / (std + eps_std)).collect();

    let mut obj_sum = 0.0;
    let mut kl_sum = 0.0;
    for i in 0..n {
        let ratio = (lp[i] - old_lp[i]).exp();
        let s1 = ratio * adv[i];
        let s2 = ratio.clamp(1.0 - clip_eps, 1.0 + clip_eps) * adv[i];
        let diff_ref = ref_lp[i] - lp[i];
        let schulman_kl = diff_ref.exp() - diff_ref - 1.0;
        obj_sum += s1.min(s2) - kl_beta * schulman_kl;
        kl_sum += schulman_kl;
    }

    Ok(json!({
        "group_mean": mean,
        "group_std": std,
        "advantages": adv,
        "mean_kl_penalty": kl_sum / (n as f64),
        "grpo_objective": obj_sum / (n as f64),
        "kl_beta": kl_beta,
    }))
}

// ============================================================
// 4. MCTS / UCT / AlphaZero PUCT
// ============================================================

fn op_mcts_ucb(params: &Value) -> MathResult<Value> {
    let q_vals = parse_vec(params.get("q_values"), "q_values")?;
    let visits = parse_vec(params.get("visits"), "visits")?;
    let n = q_vals.len();
    if n == 0 || visits.len() != n {
        return Err(MathError::Dimension("q_values and visits must be non-empty and same length.".into()));
    }
    let priors = params.get("priors").map(|v| parse_vec(Some(v), "priors")).transpose()?;
    let c = params["c_puct"].as_f64().or_else(|| params["c"].as_f64()).unwrap_or(std::f64::consts::SQRT_2);
    let temp = params["temperature"].as_f64().unwrap_or(1.0);
    let total_n: f64 = params["parent_visits"].as_f64().unwrap_or_else(|| visits.iter().sum::<f64>()).max(1.0);

    let scores: Vec<f64> = (0..n)
        .map(|i| {
            if let Some(ref p) = priors {
                q_vals[i] + c * p[i] * total_n.sqrt() / (1.0 + visits[i])
            } else if visits[i] <= 0.0 {
                f64::INFINITY
            } else {
                q_vals[i] + c * (total_n.ln() / visits[i]).sqrt()
            }
        })
        .collect();
    let best = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);

    let policy: Vec<f64> = if temp <= 1e-6 {
        let mut p = vec![0.0; n];
        let mx_i = visits.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);
        p[mx_i] = 1.0;
        p
    } else {
        let ws: Vec<f64> = visits.iter().map(|&v| v.max(0.0).powf(1.0 / temp)).collect();
        let sum: f64 = ws.iter().sum();
        if sum > 0.0 { ws.into_iter().map(|w| w / sum).collect() } else { vec![1.0 / (n as f64); n] }
    };
    let entropy: f64 = -policy.iter().map(|&p| if p > 1e-30 { p * p.ln() } else { 0.0 }).sum::<f64>();

    Ok(json!({
        "mode": if priors.is_some() { "puct" } else { "uct" },
        "scores": scores.iter().map(|&x| f64_to_json(x)).collect::<Vec<_>>(),
        "best_child_index": best,
        "visit_policy": policy,
        "policy_entropy_nats": entropy,
    }))
}

// ============================================================
// 5. AI Evaluation: Pass@k, Calibration/Temp Scaling, McNemar, Elo
// ============================================================

/// Exact overflow-safe unbiased Pass@k = 1 - C(n-c, k) / C(n, k).
pub fn pass_at_k_exact(n: u64, c: u64, k: u64) -> f64 {
    if n == 0 || k == 0 {
        return 0.0;
    }
    if n - c < k {
        return 1.0;
    }
    let mut prod = 1.0_f64;
    for i in 0..k {
        prod *= ((n - c - i) as f64) / ((n - i) as f64);
    }
    (1.0 - prod).clamp(0.0, 1.0)
}

fn op_pass_at_k(params: &Value) -> MathResult<Value> {
    if let Some(probs) = params["problems"].as_array() {
        let ks: Vec<u64> = params["k_values"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_else(|| vec![1, 5, 10]);
        let mut results = serde_json::Map::new();
        for k in ks {
            let mut sum = 0.0;
            for p in probs {
                let n = p["n"].as_u64().ok_or_else(|| MathError::Parse("Each problem needs 'n'.".into()))?;
                let c = p["c"].as_u64().ok_or_else(|| MathError::Parse("Each problem needs 'c'.".into()))?;
                sum += pass_at_k_exact(n, c.min(n), k);
            }
            results.insert(format!("pass@{k}"), json!(sum / (probs.len().max(1) as f64)));
        }
        return Ok(json!({ "n_problems": probs.len(), "metrics": results }));
    }
    let n = params["n"].as_u64().ok_or_else(|| MathError::Parse("Provide 'n' total samples.".into()))?;
    let c = params["c"].as_u64().ok_or_else(|| MathError::Parse("Provide 'c' correct samples.".into()))?;
    let k = params["k"].as_u64().unwrap_or(1);
    Ok(json!({ "n": n, "c": c, "k": k, "pass_at_k": pass_at_k_exact(n, c.min(n), k) }))
}

fn op_calibration(params: &Value) -> MathResult<Value> {
    let n_bins = params["n_bins"].as_u64().unwrap_or(10).clamp(2, 50) as usize;
    let labels: Vec<usize> = params["labels"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'labels' array.".into()))?
        .iter()
        .map(|v| v.as_u64().unwrap_or(0) as usize)
        .collect();
    let n = labels.len();
    if n == 0 {
        return Err(MathError::Dimension("labels cannot be empty.".into()));
    }

    let (confs, correct, opt_temp) = if let Some(logits_v) = params.get("logits") {
        let logits = parse_f64_matrix(logits_v)?;
        if logits.nrows() != n {
            return Err(MathError::Dimension("logits rows must equal labels len.".into()));
        }
        let nll_at = |t: f64| -> f64 {
            let mut sum = 0.0;
            for (i, &yi) in labels.iter().enumerate() {
                let row: Vec<f64> = (0..logits.ncols()).map(|j| logits[(i, j)] / t).collect();
                let probs = crate::engines::deep_learning::softmax_slice(&row);
                sum -= probs[yi.min(probs.len() - 1)].max(1e-30).ln();
            }
            sum / (n as f64)
        };
        // Golden-section search for optimal Temperature T* in [0.05, 10.0]
        let (mut lo, mut hi) = (0.05_f64, 10.0_f64);
        let phi = 0.5 * (5.0_f64.sqrt() - 1.0);
        for _ in 0..50 {
            let c1 = hi - phi * (hi - lo);
            let c2 = lo + phi * (hi - lo);
            if nll_at(c1) < nll_at(c2) { hi = c2; } else { lo = c1; }
        }
        let t_star = 0.5 * (lo + hi);
        let mut cf = Vec::with_capacity(n);
        let mut cr = Vec::with_capacity(n);
        for (i, &yi) in labels.iter().enumerate() {
            let row: Vec<f64> = (0..logits.ncols()).map(|j| logits[(i, j)]).collect();
            let probs = crate::engines::deep_learning::softmax_slice(&row);
            let (pred, &mx) = probs.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
            cf.push(mx);
            cr.push(if pred == yi { 1.0 } else { 0.0 });
        }
        (cf, cr, Some((t_star, nll_at(1.0), nll_at(t_star))))
    } else {
        let probs = parse_vec(params.get("probs"), "probs")?;
        if probs.len() != n {
            return Err(MathError::Dimension("probs length must equal labels length.".into()));
        }
        let mut cf = Vec::with_capacity(n);
        let mut cr = Vec::with_capacity(n);
        for (&p, &y) in probs.iter().zip(labels.iter()) {
            let pred = usize::from(p >= 0.5);
            cf.push(if pred == 1 { p } else { 1.0 - p });
            cr.push(if pred == y { 1.0 } else { 0.0 });
        }
        (cf, cr, None)
    };

    let mut brier = 0.0;
    let mut nll = 0.0;
    let mut bin_cnt = vec![0usize; n_bins];
    let mut bin_conf = vec![0.0_f64; n_bins];
    let mut bin_acc = vec![0.0_f64; n_bins];
    for i in 0..n {
        let c = confs[i].clamp(0.0, 1.0);
        let y = correct[i];
        brier += (c - y) * (c - y);
        nll -= if y > 0.5 { c.max(1e-30).ln() } else { (1.0 - c).max(1e-30).ln() };
        let b = ((c * (n_bins as f64)).floor() as usize).min(n_bins - 1);
        bin_cnt[b] += 1;
        bin_conf[b] += c;
        bin_acc[b] += y;
    }
    let mut ece = 0.0;
    let mut mce = 0.0_f64;
    for b in 0..n_bins {
        if bin_cnt[b] > 0 {
            let gap = ((bin_acc[b] / (bin_cnt[b] as f64)) - (bin_conf[b] / (bin_cnt[b] as f64))).abs();
            ece += ((bin_cnt[b] as f64) / (n as f64)) * gap;
            mce = mce.max(gap);
        }
    }

    Ok(json!({
        "ece": ece,
        "mce": mce,
        "brier_score": brier / (n as f64),
        "nll": nll / (n as f64),
        "accuracy": correct.iter().sum::<f64>() / (n as f64),
        "temperature_scaling": opt_temp.map(|(t, before, after)| json!({
            "optimal_temperature": t,
            "nll_before": before,
            "nll_after": after,
        })),
    }))
}

fn log_factorial(n: u64) -> f64 {
    (2..=n).map(|i| (i as f64).ln()).sum()
}

fn op_mcnemar(params: &Value) -> MathResult<Value> {
    let b = params["b"].as_u64().ok_or_else(|| MathError::Parse("Provide discordant count 'b' (A right, B wrong).".into()))?;
    let c = params["c"].as_u64().ok_or_else(|| MathError::Parse("Provide discordant count 'c' (A wrong, B right).".into()))?;
    let total = b + c;
    let chi2 = if total > 0 {
        let num = ((b as f64 - c as f64).abs() - 1.0).max(0.0);
        num * num / (total as f64)
    } else {
        0.0
    };
    let p_val = if total == 0 {
        1.0
    } else {
        let k_min = b.min(c);
        let mut tail = 0.0;
        let ln_half = -std::f64::consts::LN_2;
        for i in 0..=k_min {
            let log_p = log_factorial(total) - log_factorial(i) - log_factorial(total - i) + (total as f64) * ln_half;
            tail += log_p.exp();
        }
        (2.0 * tail).min(1.0)
    };
    let wilson = |k: u64, n: u64| -> Option<(f64, f64)> {
        if n == 0 { return None; }
        let z = 1.959_963_984_540_054;
        let p = (k as f64) / (n as f64);
        let denom = 1.0 + z * z / (n as f64);
        let center = (p + z * z / (2.0 * n as f64)) / denom;
        let rad = (z * ((p * (1.0 - p) + z * z / (4.0 * n as f64)) / (n as f64)).sqrt()) / denom;
        Some(((center - rad).max(0.0), (center + rad).min(1.0)))
    };
    let a = params["a"].as_u64().unwrap_or(0);
    let d = params["d"].as_u64().unwrap_or(0);
    let n_all = a + b + c + d;
    Ok(json!({
        "b": b,
        "c": c,
        "chi2_corrected": chi2,
        "exact_p_value": p_val,
        "significant_0_05": p_val < 0.05,
        "model_a_wilson_95_ci": if n_all > 0 { wilson(a + b, n_all).map(|(l, r)| json!([l, r])).unwrap_or(Value::Null) } else { Value::Null },
        "model_b_wilson_95_ci": if n_all > 0 { wilson(a + c, n_all).map(|(l, r)| json!([l, r])).unwrap_or(Value::Null) } else { Value::Null },
    }))
}

fn op_elo_bt(params: &Value) -> MathResult<Value> {
    let w = parse_f64_matrix(params.get("win_matrix").ok_or_else(|| MathError::Parse("Provide square 'win_matrix' where W[i][j] = wins of i over j.".into()))?)?;
    let n = w.nrows();
    if n == 0 || w.ncols() != n {
        return Err(MathError::Dimension("win_matrix must be square and non-empty.".into()));
    }
    let names: Vec<String> = params["models"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_else(|| (0..n).map(|i| format!("model_{i}")).collect());
    let base_elo = params["base_elo"].as_f64().unwrap_or(1000.0);

    // Bradley-Terry MM fixed-point iteration
    let mut p = vec![1.0_f64; n];
    for _ in 0..500 {
        let mut next_p = vec![0.0_f64; n];
        for i in 0..n {
            let wins_i: f64 = (0..n).filter(|&j| j != i).map(|j| w[(i, j)]).sum();
            let denom: f64 = (0..n)
                .filter(|&j| j != i)
                .map(|j| (w[(i, j)] + w[(j, i)]) / (p[i] + p[j]))
                .sum();
            next_p[i] = if denom > 0.0 && wins_i > 0.0 { wins_i / denom } else { 1e-6 };
        }
        let gmean = (next_p.iter().map(|&x| x.max(1e-12).ln()).sum::<f64>() / (n as f64)).exp();
        let mut diff = 0.0_f64;
        for i in 0..n {
            let v = next_p[i] / gmean;
            diff = diff.max((v - p[i]).abs());
            p[i] = v;
        }
        if diff < 1e-10 {
            break;
        }
    }
    let elos: Vec<f64> = p.iter().map(|&x| base_elo + 400.0 * x.max(1e-12).log10()).collect();
    let mut ranking: Vec<Value> = (0..n)
        .map(|i| json!({ "model": names.get(i).cloned().unwrap_or_else(|| format!("model_{i}")), "strength": p[i], "elo": elos[i] }))
        .collect();
    ranking.sort_by(|a, b| b["elo"].as_f64().unwrap().total_cmp(&a["elo"].as_f64().unwrap()));
    Ok(json!({ "base_elo": base_elo, "ratings": ranking }))
}
