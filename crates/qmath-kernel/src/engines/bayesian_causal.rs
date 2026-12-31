//! Bayesian Inference, Gaussian Processes, Causal DAGs & Optimal Transport Engine (Pure Rust).
//!
//! Operations:
//! - `gaussian_process`: Exact Cholesky GP regression (`rbf`, `matern32`, `matern52`, `linear`),
//!   exact log marginal likelihood, and Bayesian Optimization acquisitions (`ei`, `pi`, `ucb`).
//! - `causal_dag`: DAG validation/topo-sort, Bayes-Ball d-separation, minimal Pearl Backdoor
//!   adjustment sets, and Linear SEM exact total effect matrix `(I - B)^(-1) - I`.
//! - `conjugate_vi_mcmc`: Closed-form `beta_binomial`, `normal_normal`, `gamma_poisson`,
//!   `dirichlet_multinomial` posteriors + deterministic Metropolis-Hastings MCMC with ESS.
//! - `optimal_transport`: Exact 1D Wasserstein W1/W2 distances & log-domain Sinkhorn-Knopp OT.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::f64::consts::PI;

use nalgebra::{DMatrix, DVector};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{Value, json};

use crate::cas::parser::parse_expr;
use crate::engines::deep_learning::erf_f64;
use crate::engines::linalg::parse_f64_matrix;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `bayesian_causal_ai`.
pub fn dispatch_bayesian_causal(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "gaussian_process" | "gp" => op_gp(params),
        "causal_dag" | "d_separation" | "backdoor" | "linear_sem" => op_causal_dag(op, params),
        "conjugate_vi_mcmc" | "conjugate" | "mcmc" => op_conjugate_mcmc(params),
        "optimal_transport" | "wasserstein_1d" | "sinkhorn" => op_optimal_transport(op, params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown bayesian_causal_ai operation '{op}'. Supported: gaussian_process, causal_dag, conjugate_vi_mcmc, optimal_transport."
        ))),
    }
}

fn parse_vec(v: Option<&Value>, label: &str) -> MathResult<Vec<f64>> {
    let arr = v
        .and_then(Value::as_array)
        .ok_or_else(|| MathError::Parse(format!("Provide numeric array '{label}'.")))?;
    arr.iter()
        .map(|item| item.as_f64().ok_or_else(|| MathError::Parse(format!("Element of '{label}' must be numeric."))))
        .collect()
}

fn parse_points(v: Option<&Value>, label: &str) -> MathResult<Vec<Vec<f64>>> {
    let arr = v
        .and_then(Value::as_array)
        .ok_or_else(|| MathError::Parse(format!("Provide '{label}' array.")))?;
    if arr.is_empty() {
        return Err(MathError::Dimension(format!("'{label}' cannot be empty.")));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(sub) = item.as_array() {
            let row: MathResult<Vec<f64>> = sub
                .iter()
                .map(|x| x.as_f64().ok_or_else(|| MathError::Parse("Point coordinate must be numeric.".into())))
                .collect();
            out.push(row?);
        } else if let Some(x) = item.as_f64() {
            out.push(vec![x]);
        } else {
            return Err(MathError::Parse(format!("Invalid point in '{label}'.")));
        }
    }
    Ok(out)
}

fn normal_cdf(z: f64) -> f64 {
    0.5 * (1.0 + erf_f64(z / std::f64::consts::SQRT_2))
}

fn normal_pdf(z: f64) -> f64 {
    (-0.5 * z * z).exp() / (2.0 * PI).sqrt()
}

// ============================================================
// 1. Exact Gaussian Process Regression & BO Acquisition
// ============================================================

fn gp_kernel(a: &[f64], b: &[f64], kind: &str, l: f64, sf2: f64) -> f64 {
    if kind == "linear" {
        let dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        return sf2 * dot;
    }
    let r2: f64 = a.iter().zip(b.iter()).map(|(x, y)| (x - y) * (x - y)).sum();
    let r = r2.sqrt();
    match kind {
        "matern32" => {
            let s = 3.0_f64.sqrt() * r / l;
            sf2 * (1.0 + s) * (-s).exp()
        }
        "matern52" => {
            let s = 5.0_f64.sqrt() * r / l;
            sf2 * (1.0 + s + s * s / 3.0) * (-s).exp()
        }
        _ => sf2 * (-0.5 * r2 / (l * l)).exp(),
    }
}

fn op_gp(params: &Value) -> MathResult<Value> {
    let x_tr = parse_points(params.get("x_train"), "x_train")?;
    let y_tr = parse_vec(params.get("y_train"), "y_train")?;
    let x_te = parse_points(params.get("x_test"), "x_test")?;
    let n = x_tr.len();
    let m = x_te.len();
    if y_tr.len() != n {
        return Err(MathError::Dimension("y_train length must equal x_train length.".into()));
    }
    let kernel = params["kernel"].as_str().unwrap_or("rbf").to_lowercase();
    let l = params["length_scale"].as_f64().unwrap_or(1.0).max(1e-6);
    let sf2 = params["signal_var"].as_f64().unwrap_or(1.0).max(1e-9);
    let sn2 = params["noise_var"].as_f64().unwrap_or(1e-4).max(1e-10);
    let kappa = params["kappa"].as_f64().unwrap_or(1.96);

    let mut k_mat = DMatrix::<f64>::zeros(n, n);
    for i in 0..n {
        for j in 0..n {
            k_mat[(i, j)] = gp_kernel(&x_tr[i], &x_tr[j], &kernel, l, sf2);
            if i == j {
                k_mat[(i, j)] += sn2;
            }
        }
    }
    let chol = k_mat
        .cholesky()
        .ok_or_else(|| MathError::Eval("GP covariance matrix is not positive definite; increase noise_var.".into()))?;
    let y_vec = DVector::from_vec(y_tr.clone());
    let alpha = chol.solve(&y_vec);

    let log_det: f64 = 2.0 * (0..n).map(|i| chol.l()[(i, i)].ln()).sum::<f64>();
    let lml = -0.5 * y_vec.dot(&alpha) - 0.5 * log_det - 0.5 * (n as f64) * (2.0 * PI).ln();

    let mut k_star = DMatrix::<f64>::zeros(n, m);
    for i in 0..n {
        for j in 0..m {
            k_star[(i, j)] = gp_kernel(&x_tr[i], &x_te[j], &kernel, l, sf2);
        }
    }
    let mut k_ss = DMatrix::<f64>::zeros(m, m);
    for i in 0..m {
        for j in 0..m {
            k_ss[(i, j)] = gp_kernel(&x_te[i], &x_te[j], &kernel, l, sf2);
        }
    }

    let mean_v = k_star.transpose() * alpha;
    let v_mat = chol.l().solve_lower_triangular(&k_star).ok_or_else(|| MathError::Eval("Triangular solve failed.".into()))?;
    let cov = &k_ss - v_mat.transpose() * &v_mat;

    let best_y = y_tr.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut means = Vec::with_capacity(m);
    let mut vars = Vec::with_capacity(m);
    let mut stds = Vec::with_capacity(m);
    let mut ei = Vec::with_capacity(m);
    let mut pi = Vec::with_capacity(m);
    let mut ucb = Vec::with_capacity(m);

    for i in 0..m {
        let mu = mean_v[i];
        let vr = cov[(i, i)].max(0.0);
        let sd = vr.sqrt();
        means.push(mu);
        vars.push(vr);
        stds.push(sd);
        if sd > 1e-12 {
            let z = (mu - best_y) / sd;
            pi.push(normal_cdf(z));
            ei.push((mu - best_y) * normal_cdf(z) + sd * normal_pdf(z));
        } else {
            pi.push(if mu > best_y { 1.0 } else { 0.0 });
            ei.push((mu - best_y).max(0.0));
        }
        ucb.push(mu + kappa * sd);
    }
    let best_idx = ei.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);
    let cov_out: Vec<Vec<f64>> = (0..m).map(|i| (0..m).map(|j| cov[(i, j)]).collect()).collect();

    Ok(json!({
        "kernel": kernel,
        "log_marginal_likelihood": lml,
        "mean": means,
        "variance": vars,
        "std": stds,
        "covariance": cov_out,
        "acquisition": { "ei": ei, "pi": pi, "ucb": ucb, "kappa": kappa },
        "best_candidate_index": best_idx,
    }))
}

// ============================================================
// 2. Causal DAG: d-separation, Pearl Backdoor & Linear SEM
// ============================================================

fn ancestors(nodes: &BTreeSet<String>, parents: &BTreeMap<String, Vec<String>>) -> BTreeSet<String> {
    let mut vis = nodes.clone();
    let mut q: VecDeque<String> = nodes.iter().cloned().collect();
    while let Some(u) = q.pop_front() {
        if let Some(ps) = parents.get(&u) {
            for p in ps {
                if vis.insert(p.clone()) {
                    q.push_back(p.clone());
                }
            }
        }
    }
    vis
}

fn descendants(start: &str, children: &BTreeMap<String, Vec<String>>) -> BTreeSet<String> {
    let mut vis = BTreeSet::new();
    let mut q = VecDeque::new();
    vis.insert(start.to_string());
    q.push_back(start.to_string());
    while let Some(u) = q.pop_front() {
        if let Some(cs) = children.get(&u) {
            for c in cs {
                if vis.insert(c.clone()) {
                    q.push_back(c.clone());
                }
            }
        }
    }
    vis
}

/// Exact Bayes-Ball algorithm checking `X ⊥ Y | Z`.
fn is_d_separated(
    x: &BTreeSet<String>,
    y: &BTreeSet<String>,
    z: &BTreeSet<String>,
    parents: &BTreeMap<String, Vec<String>>,
    children: &BTreeMap<String, Vec<String>>,
) -> bool {
    let anc_z = ancestors(z, parents);
    // Queue items: (node, arrived_from_child: bool)
    let mut visited: BTreeSet<(String, bool)> = BTreeSet::new();
    let mut q: VecDeque<(String, bool)> = VecDeque::new();
    for xn in x {
        q.push_back((xn.clone(), true)); // pretend coming up from child to explore both parents & children
    }
    while let Some((u, from_child)) = q.pop_front() {
        if !visited.insert((u.clone(), from_child)) {
            continue;
        }
        if y.contains(&u) && !z.contains(&u) {
            return false;
        }
        let in_z = z.contains(&u);
        if from_child && !in_z {
            for p in parents.get(&u).into_iter().flatten() {
                q.push_back((p.clone(), true));
            }
            for c in children.get(&u).into_iter().flatten() {
                q.push_back((c.clone(), false));
            }
        }
        if !from_child {
            if !in_z {
                for c in children.get(&u).into_iter().flatten() {
                    q.push_back((c.clone(), false));
                }
            }
            if anc_z.contains(&u) {
                for p in parents.get(&u).into_iter().flatten() {
                    q.push_back((p.clone(), true));
                }
            }
        }
    }
    true
}

fn op_causal_dag(op: &str, params: &Value) -> MathResult<Value> {
    let nodes_vec: Vec<String> = params["nodes"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'nodes' array.".into()))?
        .iter()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect();
    let edges_arr = params["edges"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'edges' array [[u, v], ...].".into()))?;
    let mut parents: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut indeg: BTreeMap<String, usize> = BTreeMap::new();
    for n in &nodes_vec {
        indeg.insert(n.clone(), 0);
    }
    for e in edges_arr {
        let ea = e.as_array().ok_or_else(|| MathError::Parse("Each edge must be [u, v].".into()))?;
        let u = ea.first().and_then(Value::as_str).ok_or_else(|| MathError::Parse("Invalid edge source.".into()))?.to_string();
        let v = ea.get(1).and_then(Value::as_str).ok_or_else(|| MathError::Parse("Invalid edge target.".into()))?.to_string();
        children.entry(u.clone()).or_default().push(v.clone());
        parents.entry(v.clone()).or_default().push(u);
        *indeg.entry(v).or_insert(0) += 1;
    }

    // Kahn's topological sort / cycle check
    let mut q: VecDeque<String> = indeg.iter().filter(|(_, d)| **d == 0).map(|(k, _)| k.clone()).collect();
    let mut topo = Vec::with_capacity(nodes_vec.len());
    while let Some(u) = q.pop_front() {
        topo.push(u.clone());
        for c in children.get(&u).into_iter().flatten() {
            let entry = indeg.get_mut(c).unwrap();
            *entry -= 1;
            if *entry == 0 {
                q.push_back(c.clone());
            }
        }
    }
    if topo.len() != nodes_vec.len() {
        return Err(MathError::Domain("Graph contains a directed cycle; causal DAG must be acyclic.".into()));
    }

    let sub = params["sub_op"]
        .as_str()
        .map(str::to_lowercase)
        .unwrap_or_else(|| {
            if op == "linear_sem" || params.get("weight_matrix").is_some() {
                "linear_sem".into()
            } else if op == "backdoor" || params.get("treatment").is_some() {
                "backdoor".into()
            } else {
                "d_separation".into()
            }
        });

    match sub.as_str() {
        "d_separation" => {
            let to_set = |key: &str| -> BTreeSet<String> {
                match params.get(key) {
                    Some(Value::String(s)) => [s.clone()].into_iter().collect(),
                    Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
                    _ => BTreeSet::new(),
                }
            };
            let x = to_set("x");
            let y = to_set("y");
            let z = to_set("z");
            let sep = is_d_separated(&x, &y, &z, &parents, &children);
            Ok(json!({
                "topological_order": topo,
                "d_separated": sep,
                "x": x,
                "y": y,
                "z": z,
            }))
        }
        "backdoor" => {
            let treat = params["treatment"].as_str().ok_or_else(|| MathError::Parse("Provide 'treatment'.".into()))?;
            let out = params["outcome"].as_str().ok_or_else(|| MathError::Parse("Provide 'outcome'.".into()))?;
            let desc_t = descendants(treat, &children);
            let candidates: Vec<String> = nodes_vec
                .iter()
                .filter(|n| *n != out && !desc_t.contains(*n))
                .cloned()
                .collect();
            if candidates.len() > 14 {
                return Err(MathError::Domain("Backdoor enumeration capped at 14 non-descendant candidate nodes.".into()));
            }
            // Build mutilated graph G_{\underline{X}} (remove outgoing edges from treatment)
            let mut mut_children = children.clone();
            let mut mut_parents = parents.clone();
            if let Some(cs) = mut_children.remove(treat) {
                for c in cs {
                    if let Some(ps) = mut_parents.get_mut(&c) {
                        ps.retain(|p| p != treat);
                    }
                }
            }
            let x_set: BTreeSet<String> = [treat.to_string()].into_iter().collect();
            let y_set: BTreeSet<String> = [out.to_string()].into_iter().collect();
            let mut valid_sets: Vec<Vec<String>> = Vec::new();
            let total_masks = 1usize << candidates.len();
            for mask in 0..total_masks {
                let z: BTreeSet<String> = (0..candidates.len())
                    .filter(|&i| (mask & (1 << i)) != 0)
                    .map(|i| candidates[i].clone())
                    .collect();
                if is_d_separated(&x_set, &y_set, &z, &mut_parents, &mut_children) {
                    valid_sets.push(z.into_iter().collect());
                }
            }
            valid_sets.sort_by_key(Vec::len);
            let mut minimal: Vec<Vec<String>> = Vec::new();
            for s in &valid_sets {
                let s_set: BTreeSet<_> = s.iter().collect();
                if !minimal.iter().any(|m| m.iter().all(|item| s_set.contains(item))) {
                    minimal.push(s.clone());
                }
            }
            Ok(json!({
                "topological_order": topo,
                "treatment": treat,
                "outcome": out,
                "minimal_backdoor_sets": minimal,
                "identifiable": !minimal.is_empty(),
            }))
        }
        "linear_sem" => {
            let b = parse_f64_matrix(params.get("weight_matrix").ok_or_else(|| MathError::Parse("Provide square 'weight_matrix' B (row i = effect of i -> j).".into()))?)?;
            let n = b.nrows();
            if b.ncols() != n {
                return Err(MathError::Dimension("weight_matrix must be square.".into()));
            }
            let im = DMatrix::<f64>::identity(n, n) - &b;
            let inv = im.try_inverse().ok_or_else(|| MathError::Eval("(I - B) is singular.".into()))?;
            let total = inv - DMatrix::<f64>::identity(n, n);
            let indirect = &total - &b;
            let to_v = |m: &DMatrix<f64>| -> Vec<Vec<f64>> {
                (0..m.nrows()).map(|i| (0..m.ncols()).map(|j| m[(i, j)]).collect()).collect()
            };
            Ok(json!({
                "topological_order": topo,
                "direct_effects": to_v(&b),
                "total_effects": to_v(&total),
                "indirect_effects": to_v(&indirect),
            }))
        }
        other => Err(MathError::Unsupported(format!("Unknown causal_dag sub_op '{other}'."))),
    }
}

// ============================================================
// 3. Conjugate Bayesian Posteriors & Metropolis-Hastings MCMC
// ============================================================

fn op_conjugate_mcmc(params: &Value) -> MathResult<Value> {
    let sub = params["sub_op"].as_str().unwrap_or("beta_binomial").to_lowercase();
    match sub.as_str() {
        "beta_binomial" => {
            let a0 = params["alpha"].as_f64().unwrap_or(1.0);
            let b0 = params["beta"].as_f64().unwrap_or(1.0);
            let k = params["successes"].as_f64().unwrap_or(0.0);
            let n = params["trials"].as_f64().unwrap_or(0.0);
            let a1 = a0 + k;
            let b1 = b0 + (n - k).max(0.0);
            let mean = a1 / (a1 + b1);
            let var = (a1 * b1) / ((a1 + b1).powi(2) * (a1 + b1 + 1.0));
            let map = if a1 > 1.0 && b1 > 1.0 { Some((a1 - 1.0) / (a1 + b1 - 2.0)) } else { None };
            let sd = var.sqrt();
            Ok(json!({
                "model": "beta_binomial",
                "posterior_alpha": a1,
                "posterior_beta": b1,
                "mean": mean,
                "variance": var,
                "map": map,
                "approx_95_ci": [(mean - 1.96 * sd).max(0.0), (mean + 1.96 * sd).min(1.0)],
                "posterior_predictive_prob": mean,
            }))
        }
        "normal_normal" => {
            let mu0 = params["mu0"].as_f64().unwrap_or(0.0);
            let s02 = params["prior_var"].as_f64().unwrap_or(1.0).max(1e-12);
            let s2 = params["likelihood_var"].as_f64().unwrap_or(1.0).max(1e-12);
            let data = parse_vec(params.get("data"), "data")?;
            let n = data.len() as f64;
            let xbar = data.iter().sum::<f64>() / n.max(1.0);
            let prec = 1.0 / s02 + n / s2;
            let post_var = 1.0 / prec;
            let post_mu = post_var * (mu0 / s02 + (n * xbar) / s2);
            let sd = post_var.sqrt();
            Ok(json!({
                "model": "normal_normal",
                "posterior_mean": post_mu,
                "posterior_variance": post_var,
                "credible_95_ci": [post_mu - 1.959_964 * sd, post_mu + 1.959_964 * sd],
                "predictive_variance": post_var + s2,
            }))
        }
        "gamma_poisson" => {
            let a0 = params["alpha"].as_f64().unwrap_or(1.0);
            let b0 = params["beta"].as_f64().unwrap_or(1.0);
            let data = parse_vec(params.get("data"), "data")?;
            let sum_x: f64 = data.iter().sum();
            let a1 = a0 + sum_x;
            let b1 = b0 + (data.len() as f64);
            let mean = a1 / b1;
            let var = a1 / (b1 * b1);
            let map = if a1 >= 1.0 { Some((a1 - 1.0) / b1) } else { None };
            Ok(json!({ "model": "gamma_poisson", "posterior_alpha": a1, "posterior_beta": b1, "mean": mean, "variance": var, "map": map }))
        }
        "dirichlet_multinomial" => {
            let alpha = parse_vec(params.get("alpha"), "alpha")?;
            let counts = parse_vec(params.get("counts"), "counts")?;
            if alpha.len() != counts.len() || alpha.is_empty() {
                return Err(MathError::Dimension("alpha and counts must be non-empty and same length.".into()));
            }
            let post: Vec<f64> = alpha.iter().zip(counts.iter()).map(|(&a, &c)| a + c).collect();
            let s: f64 = post.iter().sum();
            let mean: Vec<f64> = post.iter().map(|&a| a / s).collect();
            Ok(json!({ "model": "dirichlet_multinomial", "posterior_alpha": post, "posterior_mean": mean }))
        }
        "mh_mcmc" => {
            let log_p_s = params["log_density"].as_str().ok_or_else(|| MathError::Parse("Provide symbolic 'log_density' expression.".into()))?;
            let var = params["variable"].as_str().unwrap_or("x");
            let mut x = params["initial"].as_f64().unwrap_or(0.0);
            let step = params["step_size"].as_f64().unwrap_or(1.0);
            let n_samples = params["n_samples"].as_u64().unwrap_or(4000).clamp(100, 50_000) as usize;
            let burn_in = params["burn_in"].as_u64().unwrap_or(1000).min(20_000) as usize;
            let seed = params["seed"].as_u64().unwrap_or(42);
            let expr = parse_expr(log_p_s)?;
            let eval_lp = |xv: f64| -> f64 {
                let mut env = HashMap::new();
                env.insert(var.to_string(), xv);
                expr.eval_f64(&env).unwrap_or(f64::NEG_INFINITY)
            };
            let mut rng = StdRng::seed_from_u64(seed);
            let mut cur_lp = eval_lp(x);
            let mut accepted = 0usize;
            let mut chain = Vec::with_capacity(n_samples);
            for i in 0..(burn_in + n_samples) {
                let u1: f64 = rng.r#gen::<f64>().max(1e-30);
                let u2: f64 = rng.r#gen();
                let z = (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos();
                let prop = x + step * z;
                let prop_lp = eval_lp(prop);
                if (prop_lp - cur_lp) >= rng.r#gen::<f64>().max(1e-30).ln() {
                    x = prop;
                    cur_lp = prop_lp;
                    if i >= burn_in { accepted += 1; }
                }
                if i >= burn_in { chain.push(x); }
            }
            let mean: f64 = chain.iter().sum::<f64>() / (n_samples as f64);
            let var_s: f64 = chain.iter().map(|&v| (v - mean) * (v - mean)).sum::<f64>() / (n_samples as f64);
            let mut sorted = chain.clone();
            sorted.sort_by(|a, b| a.total_cmp(b));
            let q025 = sorted[(n_samples as f64 * 0.025) as usize];
            let q50 = sorted[n_samples / 2];
            let q975 = sorted[((n_samples as f64 * 0.975) as usize).min(n_samples - 1)];
            // Lag-k autocorrelation ESS estimate
            let mut rho_sum = 0.0;
            if var_s > 1e-18 {
                for lag in 1..25.min(n_samples / 4) {
                    let cov: f64 = (0..(n_samples - lag)).map(|i| (chain[i] - mean) * (chain[i + lag] - mean)).sum::<f64>() / (n_samples as f64);
                    let r = cov / var_s;
                    if r <= 0.05 { break; }
                    rho_sum += r;
                }
            }
            let ess = (n_samples as f64) / (1.0 + 2.0 * rho_sum);
            Ok(json!({
                "model": "mh_mcmc",
                "n_samples": n_samples,
                "burn_in": burn_in,
                "acceptance_rate": (accepted as f64) / (n_samples as f64),
                "mean": mean,
                "std": var_s.sqrt(),
                "quantiles": { "q025": q025, "median": q50, "q975": q975 },
                "ess": ess,
            }))
        }
        other => Err(MathError::Unsupported(format!("Unknown conjugate_vi_mcmc sub_op '{other}'."))),
    }
}

// ============================================================
// 4. Optimal Transport (Exact 1D Wasserstein & Sinkhorn-Knopp)
// ============================================================

pub fn wasserstein_1d_exact(u: &[f64], v: &[f64], uw: Option<&[f64]>, vw: Option<&[f64]>) -> MathResult<(f64, f64)> {
    if u.is_empty() || v.is_empty() {
        return Err(MathError::Dimension("Distributions u and v must be non-empty.".into()));
    }
    let build = |vals: &[f64], ws: Option<&[f64]>| -> Vec<(f64, f64)> {
        let mut pairs: Vec<(f64, f64)> = match ws {
            Some(w) => {
                let s: f64 = w.iter().sum::<f64>().max(1e-30);
                vals.iter().zip(w.iter()).map(|(&x, &wi)| (x, wi / s)).collect()
            }
            None => vals.iter().map(|&x| (x, 1.0 / (vals.len() as f64))).collect(),
        };
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        pairs
    };
    let mut su = build(u, uw);
    let mut sv = build(v, vw);
    let (mut i, mut j) = (0usize, 0usize);
    let mut w1 = 0.0_f64;
    let mut w2_sq = 0.0_f64;
    while i < su.len() && j < sv.len() {
        let m = su[i].1.min(sv[j].1);
        let d = (su[i].0 - sv[j].0).abs();
        w1 += m * d;
        w2_sq += m * d * d;
        su[i].1 -= m;
        sv[j].1 -= m;
        if su[i].1 <= 1e-15 { i += 1; }
        if sv[j].1 <= 1e-15 { j += 1; }
    }
    Ok((w1, w2_sq.sqrt()))
}

fn sinkhorn_cost(a: &[f64], b: &[f64], c: &DMatrix<f64>, reg: f64, max_iters: usize, tol: f64) -> (DMatrix<f64>, f64, f64) {
    let n = a.len();
    let m = b.len();
    let log_a: Vec<f64> = a.iter().map(|&x| x.max(1e-30).ln()).collect();
    let log_b: Vec<f64> = b.iter().map(|&x| x.max(1e-30).ln()).collect();
    let mut u = vec![0.0_f64; n];
    let mut v = vec![0.0_f64; m];

    for _ in 0..max_iters {
        let prev_u = u.clone();
        for i in 0..n {
            let mut mx = f64::NEG_INFINITY;
            for j in 0..m {
                mx = mx.max(-c[(i, j)] / reg + v[j]);
            }
            let sum: f64 = (0..m).map(|j| (-c[(i, j)] / reg + v[j] - mx).exp()).sum();
            u[i] = log_a[i] - (mx + sum.ln());
        }
        for j in 0..m {
            let mut mx = f64::NEG_INFINITY;
            for i in 0..n {
                mx = mx.max(-c[(i, j)] / reg + u[i]);
            }
            let sum: f64 = (0..n).map(|i| (-c[(i, j)] / reg + u[i] - mx).exp()).sum();
            v[j] = log_b[j] - (mx + sum.ln());
        }
        let max_delta: f64 = u.iter().zip(prev_u.iter()).map(|(x, y)| (x - y).abs()).fold(0.0_f64, f64::max);
        if max_delta < tol {
            break;
        }
    }

    let mut plan = DMatrix::<f64>::zeros(n, m);
    let mut cost = 0.0_f64;
    let mut max_err = 0.0_f64;
    for i in 0..n {
        let mut rs = 0.0;
        for j in 0..m {
            let pij = (u[i] + v[j] - c[(i, j)] / reg).exp();
            plan[(i, j)] = pij;
            cost += pij * c[(i, j)];
            rs += pij;
        }
        max_err = max_err.max((rs - a[i]).abs());
    }
    for j in 0..m {
        let cs: f64 = (0..n).map(|i| plan[(i, j)]).sum();
        max_err = max_err.max((cs - b[j]).abs());
    }
    (plan, cost, max_err)
}

fn op_optimal_transport(op: &str, params: &Value) -> MathResult<Value> {
    let sub = params["sub_op"]
        .as_str()
        .map(str::to_lowercase)
        .unwrap_or_else(|| if op == "sinkhorn" || params.get("cost_matrix").is_some() { "sinkhorn".into() } else { "wasserstein_1d".into() });
    match sub.as_str() {
        "wasserstein_1d" => {
            let u = parse_vec(params.get("u"), "u")?;
            let v = parse_vec(params.get("v"), "v")?;
            let uw = params.get("u_weights").map(|x| parse_vec(Some(x), "u_weights")).transpose()?;
            let vw = params.get("v_weights").map(|x| parse_vec(Some(x), "v_weights")).transpose()?;
            let (w1, w2) = wasserstein_1d_exact(&u, &v, uw.as_deref(), vw.as_deref())?;
            Ok(json!({ "wasserstein_1": w1, "wasserstein_2": w2 }))
        }
        "sinkhorn" => {
            let a_raw = parse_vec(params.get("a"), "a")?;
            let b_raw = parse_vec(params.get("b"), "b")?;
            let c = parse_f64_matrix(params.get("cost_matrix").ok_or_else(|| MathError::Parse("Provide 'cost_matrix'.".into()))?)?;
            if c.nrows() != a_raw.len() || c.ncols() != b_raw.len() {
                return Err(MathError::Dimension("cost_matrix shape must match (a.len(), b.len()).".into()));
            }
            let sa: f64 = a_raw.iter().sum::<f64>().max(1e-30);
            let sb: f64 = b_raw.iter().sum::<f64>().max(1e-30);
            let a: Vec<f64> = a_raw.iter().map(|&x| x / sa).collect();
            let b: Vec<f64> = b_raw.iter().map(|&x| x / sb).collect();
            let reg = params["reg"].as_f64().unwrap_or(0.1).max(1e-4);
            let max_iters = params["max_iters"].as_u64().unwrap_or(500).clamp(10, 5000) as usize;
            let tol = params["tol"].as_f64().unwrap_or(1e-9);
            let (plan, cost, err) = sinkhorn_cost(&a, &b, &c, reg, max_iters, tol);
            let div = if a.len() == b.len() {
                let (_, caa, _) = sinkhorn_cost(&a, &a, &c, reg, max_iters, tol);
                let (_, cbb, _) = sinkhorn_cost(&b, &b, &c, reg, max_iters, tol);
                Some(cost - 0.5 * (caa + cbb))
            } else {
                None
            };
            let plan_v: Vec<Vec<f64>> = (0..plan.nrows()).map(|i| (0..plan.ncols()).map(|j| plan[(i, j)]).collect()).collect();
            Ok(json!({
                "reg": reg,
                "transport_cost": cost,
                "sinkhorn_divergence": div,
                "marginal_error": err,
                "plan": plan_v,
            }))
        }
        other => Err(MathError::Unsupported(format!("Unknown optimal_transport sub_op '{other}'."))),
    }
}
