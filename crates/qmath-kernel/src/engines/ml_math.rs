//! Machine Learning & Multivariate Data Mathematics Engine (Pure Rust).
//!
//! Operations:
//! - `pca_svd`: Centered/standardized SVD PCA, explained variance ratios, loadings, scores & reconstruction MSE
//! - `kmeans_cluster`: Deterministic K-Means++ initialization + Lloyd iterations + exact mean Silhouette score
//! - `gmm_em`: Diagonal-covariance multivariate Gaussian Mixture Model EM with log-sum-exp, AIC/BIC
//! - `regularized_regression`: Closed-form Ridge, Coordinate-Descent LASSO, L2 Logistic (IRLS + ROC-AUC)
//! - `kernel_metrics`: Pairwise Euclidean/Manhattan/Cosine/RBF/Polynomial matrices & Classical MDS embedding

use std::f64::consts::PI;

use nalgebra::{DMatrix, DVector};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{Value, json};

use crate::engines::linalg::parse_f64_matrix;
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `ml_math`.
pub fn dispatch_ml_math(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "pca_svd" => op_pca(params),
        "kmeans_cluster" => op_kmeans(params),
        "gmm_em" => op_gmm(params),
        "regularized_regression" => op_regression(params),
        "kernel_metrics" => op_kernel_metrics(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown ml_math operation '{op}'. Supported: pca_svd, kmeans_cluster, gmm_em, regularized_regression, kernel_metrics."
        ))),
    }
}

fn mat_to_vec2(m: &DMatrix<f64>) -> Vec<Vec<f64>> {
    (0..m.nrows())
        .map(|i| (0..m.ncols()).map(|j| m[(i, j)]).collect())
        .collect()
}

fn sq_dist(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| (x - y) * (x - y)).sum()
}

// ============================================================
// 1. PCA via SVD
// ============================================================

fn op_pca(params: &Value) -> MathResult<Value> {
    let raw = parse_f64_matrix(params.get("data").ok_or_else(|| MathError::Parse("Provide 'data' matrix (n x d).".into()))?)?;
    let (n, d) = (raw.nrows(), raw.ncols());
    if n < 2 || d == 0 {
        return Err(MathError::Dimension("PCA requires n >= 2 rows and d >= 1 columns.".into()));
    }
    let standardize = params["standardize"].as_bool().unwrap_or(false);
    let k = params["n_components"]
        .as_u64()
        .map(|v| (v as usize).clamp(1, n.min(d)))
        .unwrap_or_else(|| n.min(d));

    let mut means = vec![0.0; d];
    let mut stds = vec![1.0; d];
    for j in 0..d {
        let m: f64 = (0..n).map(|i| raw[(i, j)]).sum::<f64>() / (n as f64);
        means[j] = m;
        if standardize {
            let v: f64 = (0..n).map(|i| (raw[(i, j)] - m).powi(2)).sum::<f64>() / ((n - 1) as f64);
            stds[j] = if v > 1e-18 { v.sqrt() } else { 1.0 };
        }
    }
    let mut x = DMatrix::<f64>::zeros(n, d);
    for i in 0..n {
        for j in 0..d {
            x[(i, j)] = (raw[(i, j)] - means[j]) / stds[j];
        }
    }

    let svd = x.clone().svd(true, true);
    let vt = svd.v_t.ok_or_else(|| MathError::Eval("SVD failed to produce V^T.".into()))?;
    let total_var: f64 = svd.singular_values.iter().map(|s| s * s / ((n - 1) as f64)).sum();
    let var_vals: Vec<f64> = svd.singular_values.iter().take(k).map(|s| s * s / ((n - 1) as f64)).collect();
    let ratios: Vec<f64> = var_vals
        .iter()
        .map(|&v| if total_var > 0.0 { v / total_var } else { 0.0 })
        .collect();
    let mut cum = Vec::with_capacity(k);
    let mut acc = 0.0;
    for &r in &ratios {
        acc += r;
        cum.push(acc);
    }

    let vk_t = vt.rows(0, k).into_owned();
    let scores = &x * vk_t.transpose();
    let recon = &scores * &vk_t;
    let mse = (&x - recon).norm_squared() / ((n * d) as f64);

    Ok(json!({
        "n_samples": n,
        "n_features": d,
        "n_components": k,
        "standardized": standardize,
        "means": means,
        "explained_variance": var_vals,
        "explained_variance_ratio": ratios,
        "cumulative_variance_ratio": cum,
        "components": mat_to_vec2(&vk_t),
        "projected": if n <= 200 { json!(mat_to_vec2(&scores)) } else { Value::Null },
        "reconstruction_mse": mse,
    }))
}

// ============================================================
// 2. K-Means++ Clustering & Silhouette Score
// ============================================================

fn op_kmeans(params: &Value) -> MathResult<Value> {
    let raw = parse_f64_matrix(params.get("data").ok_or_else(|| MathError::Parse("Provide 'data' matrix.".into()))?)?;
    let (n, d) = (raw.nrows(), raw.ncols());
    let k = params["k"].as_u64().ok_or_else(|| MathError::Parse("Provide 'k'.".into()))? as usize;
    if k == 0 || k > n {
        return Err(MathError::Domain(format!("k ({k}) must be in 1..={n}.")));
    }
    let max_iters = params["max_iters"].as_u64().unwrap_or(100).clamp(1, 2000) as usize;
    let seed = params["seed"].as_u64().unwrap_or(42);
    let pts = mat_to_vec2(&raw);
    let mut rng = StdRng::seed_from_u64(seed);

    // K-Means++ initialization
    let first = rng.gen_range(0..n);
    let mut centroids = vec![pts[first].clone()];
    while centroids.len() < k {
        let dists: Vec<f64> = pts
            .iter()
            .map(|p| centroids.iter().map(|c| sq_dist(p, c)).fold(f64::INFINITY, f64::min))
            .collect();
        let total: f64 = dists.iter().sum();
        if total <= 0.0 {
            centroids.push(pts[centroids.len() % n].clone());
            continue;
        }
        let target = rng.r#gen::<f64>() * total;
        let mut run = 0.0;
        let mut picked = n - 1;
        for (i, &di) in dists.iter().enumerate() {
            run += di;
            if run >= target {
                picked = i;
                break;
            }
        }
        centroids.push(pts[picked].clone());
    }

    let mut labels = vec![0usize; n];
    let mut iters = 0usize;
    let mut inertia = 0.0;
    for it in 1..=max_iters {
        iters = it;
        let mut changed = false;
        inertia = 0.0;
        for (i, p) in pts.iter().enumerate() {
            let (best_c, best_d) = centroids
                .iter()
                .enumerate()
                .map(|(ci, c)| (ci, sq_dist(p, c)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            if labels[i] != best_c {
                labels[i] = best_c;
                changed = true;
            }
            inertia += best_d;
        }
        let mut sums = vec![vec![0.0; d]; k];
        let mut counts = vec![0usize; k];
        for (i, p) in pts.iter().enumerate() {
            let c = labels[i];
            counts[c] += 1;
            for j in 0..d {
                sums[c][j] += p[j];
            }
        }
        for c in 0..k {
            if counts[c] > 0 {
                for j in 0..d {
                    centroids[c][j] = sums[c][j] / (counts[c] as f64);
                }
            }
        }
        if !changed {
            break;
        }
    }

    let mut sizes = vec![0usize; k];
    for &l in &labels {
        sizes[l] += 1;
    }

    let silhouette = if k >= 2 && k < n && n <= 1000 {
        let mut s_sum = 0.0;
        for i in 0..n {
            let ci = labels[i];
            let mut intra = 0.0;
            let mut intra_cnt = 0usize;
            let mut inter_sums = vec![0.0; k];
            let mut inter_cnts = vec![0usize; k];
            for j in 0..n {
                if i == j {
                    continue;
                }
                let dist = sq_dist(&pts[i], &pts[j]).sqrt();
                if labels[j] == ci {
                    intra += dist;
                    intra_cnt += 1;
                } else {
                    inter_sums[labels[j]] += dist;
                    inter_cnts[labels[j]] += 1;
                }
            }
            let a = if intra_cnt > 0 { intra / (intra_cnt as f64) } else { 0.0 };
            let b = (0..k)
                .filter(|&c| c != ci && inter_cnts[c] > 0)
                .map(|c| inter_sums[c] / (inter_cnts[c] as f64))
                .fold(f64::INFINITY, f64::min);
            if b.is_finite() && a.max(b) > 0.0 {
                s_sum += (b - a) / a.max(b);
            }
        }
        Some(s_sum / (n as f64))
    } else {
        None
    };

    Ok(json!({
        "k": k,
        "iterations": iters,
        "inertia": inertia,
        "cluster_sizes": sizes,
        "centroids": centroids,
        "labels": labels,
        "silhouette_score": silhouette,
    }))
}

// ============================================================
// 3. Diagonal-Covariance Gaussian Mixture Model (EM)
// ============================================================

fn log_sum_exp(xs: &[f64]) -> f64 {
    let m = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !m.is_finite() {
        return m;
    }
    m + xs.iter().map(|&x| (x - m).exp()).sum::<f64>().ln()
}

fn op_gmm(params: &Value) -> MathResult<Value> {
    let raw = parse_f64_matrix(params.get("data").ok_or_else(|| MathError::Parse("Provide 'data' matrix.".into()))?)?;
    let (n, d) = (raw.nrows(), raw.ncols());
    let k = params["k"].as_u64().ok_or_else(|| MathError::Parse("Provide 'k'.".into()))? as usize;
    if k == 0 || k > 10 || k > n {
        return Err(MathError::Domain("GMM k must be in 1..=min(10, n).".into()));
    }
    let max_iters = params["max_iters"].as_u64().unwrap_or(100).clamp(1, 1000) as usize;
    let reg = params["reg_covar"].as_f64().unwrap_or(1e-6).max(1e-10);
    let seed = params["seed"].as_u64().unwrap_or(42);
    let pts = mat_to_vec2(&raw);
    let mut rng = StdRng::seed_from_u64(seed);

    let mut weights = vec![1.0 / (k as f64); k];
    let mut means: Vec<Vec<f64>> = Vec::with_capacity(k);
    for c in 0..k {
        let idx = if c == 0 {
            rng.gen_range(0..n)
        } else {
            pts.iter()
                .enumerate()
                .max_by(|a, b| {
                    let da = means.iter().map(|m| sq_dist(a.1, m)).fold(f64::INFINITY, f64::min);
                    let db = means.iter().map(|m| sq_dist(b.1, m)).fold(f64::INFINITY, f64::min);
                    da.total_cmp(&db)
                })
                .map(|(i, _)| i)
                .unwrap_or(c % n)
        };
        means.push(pts[idx].clone());
    }
    let global_var: Vec<f64> = (0..d)
        .map(|j| {
            let m = pts.iter().map(|p| p[j]).sum::<f64>() / (n as f64);
            (pts.iter().map(|p| (p[j] - m).powi(2)).sum::<f64>() / (n as f64)).max(reg)
        })
        .collect();
    let mut vars = vec![global_var; k];

    let mut resp = vec![vec![0.0; k]; n];
    let mut prev_ll = f64::NEG_INFINITY;
    let mut ll = 0.0;
    let mut iters = 0usize;
    let log_2pi = (2.0 * PI).ln();

    for it in 1..=max_iters {
        iters = it;
        ll = 0.0;
        // E-step
        for (i, p) in pts.iter().enumerate() {
            let mut log_probs = vec![0.0; k];
            for c in 0..k {
                let mut lp = weights[c].max(1e-300).ln();
                for j in 0..d {
                    let v = vars[c][j];
                    let diff = p[j] - means[c][j];
                    lp += -0.5 * (log_2pi + v.ln() + diff * diff / v);
                }
                log_probs[c] = lp;
            }
            let lse = log_sum_exp(&log_probs);
            ll += lse;
            for c in 0..k {
                resp[i][c] = (log_probs[c] - lse).exp();
            }
        }
        // M-step
        for c in 0..k {
            let nk: f64 = (0..n).map(|i| resp[i][c]).sum::<f64>().max(1e-12);
            weights[c] = nk / (n as f64);
            for j in 0..d {
                means[c][j] = (0..n).map(|i| resp[i][c] * pts[i][j]).sum::<f64>() / nk;
            }
            for j in 0..d {
                let v = (0..n)
                    .map(|i| resp[i][c] * (pts[i][j] - means[c][j]).powi(2))
                    .sum::<f64>()
                    / nk;
                vars[c][j] = v + reg;
            }
        }
        if (ll - prev_ll).abs() < 1e-6 {
            break;
        }
        prev_ll = ll;
    }

    let labels: Vec<usize> = resp
        .iter()
        .map(|r| r.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0))
        .collect();
    let n_params = (k * (2 * d + 1) - 1) as f64;
    let aic = 2.0 * n_params - 2.0 * ll;
    let bic = n_params * (n as f64).ln() - 2.0 * ll;

    Ok(json!({
        "k": k,
        "iterations": iters,
        "weights": weights,
        "means": means,
        "variances_diag": vars,
        "log_likelihood": ll,
        "aic": aic,
        "bic": bic,
        "labels": labels,
    }))
}

// ============================================================
// 4. Regularized Regression (Ridge, LASSO, L2 Logistic + ROC-AUC)
// ============================================================

fn soft_threshold(z: f64, gamma: f64) -> f64 {
    if z > gamma {
        z - gamma
    } else if z < -gamma {
        z + gamma
    } else {
        0.0
    }
}

fn roc_auc(y_true: &[f64], probs: &[f64]) -> Option<f64> {
    let pos: Vec<f64> = y_true.iter().zip(probs).filter(|(y, _)| **y >= 0.5).map(|(_, p)| *p).collect();
    let neg: Vec<f64> = y_true.iter().zip(probs).filter(|(y, _)| **y < 0.5).map(|(_, p)| *p).collect();
    if pos.is_empty() || neg.is_empty() {
        return None;
    }
    let mut wins = 0.0;
    for &pp in &pos {
        for &pn in &neg {
            if pp > pn {
                wins += 1.0;
            } else if (pp - pn).abs() < 1e-15 {
                wins += 0.5;
            }
        }
    }
    Some(wins / ((pos.len() * neg.len()) as f64))
}

fn op_regression(params: &Value) -> MathResult<Value> {
    let model = params["model"].as_str().unwrap_or("ridge").to_lowercase();
    let x_mat = parse_f64_matrix(params.get("X").ok_or_else(|| MathError::Parse("Provide feature matrix 'X'.".into()))?)?;
    let y_vec: Vec<f64> = params["y"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide target array 'y'.".into()))?
        .iter()
        .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("y entries must be numeric.".into())))
        .collect::<MathResult<_>>()?;
    let (n, d) = (x_mat.nrows(), x_mat.ncols());
    if y_vec.len() != n || n == 0 || d == 0 {
        return Err(MathError::Dimension("Incompatible X and y dimensions.".into()));
    }
    let lam = params["lambda"].as_f64().unwrap_or(1.0).max(0.0);
    let fit_intercept = params["fit_intercept"].as_bool().unwrap_or(true);
    let y = DVector::from_vec(y_vec.clone());

    match model.as_str() {
        "ridge" => {
            let p = if fit_intercept { d + 1 } else { d };
            let mut xd = DMatrix::<f64>::zeros(n, p);
            xd.view_mut((0, 0), (n, d)).copy_from(&x_mat);
            if fit_intercept {
                for i in 0..n {
                    xd[(i, d)] = 1.0;
                }
            }
            let mut xtx = xd.transpose() * &xd;
            for j in 0..d {
                xtx[(j, j)] += lam;
            }
            if fit_intercept {
                xtx[(d, d)] += 1e-12;
            }
            let xty = xd.transpose() * &y;
            let beta = xtx
                .lu()
                .solve(&xty)
                .ok_or_else(|| MathError::Domain("Singular Ridge normal matrix.".into()))?;
            let pred = &xd * &beta;
            let y_mean = y.sum() / (n as f64);
            let ss_res: f64 = (&y - &pred).norm_squared();
            let ss_tot: f64 = y.iter().map(|v| (v - y_mean).powi(2)).sum();
            let r2 = if ss_tot > 0.0 { 1.0 - ss_res / ss_tot } else { 1.0 };
            let weights: Vec<f64> = beta.iter().take(d).copied().collect();
            let intercept = if fit_intercept { beta[d] } else { 0.0 };
            Ok(json!({
                "model": "ridge",
                "lambda": lam,
                "weights": weights,
                "intercept": intercept,
                "r2": r2,
                "rmse": (ss_res / (n as f64)).sqrt(),
            }))
        }
        "lasso" => {
            let max_iters = params["max_iters"].as_u64().unwrap_or(500).clamp(10, 5000) as usize;
            let mut w = vec![0.0; d];
            let mut b = if fit_intercept { y.sum() / (n as f64) } else { 0.0 };
            let col_norm2: Vec<f64> = (0..d)
                .map(|j| (0..n).map(|i| x_mat[(i, j)].powi(2)).sum::<f64>())
                .collect();
            let mut iters = 0usize;
            for it in 1..=max_iters {
                iters = it;
                let mut max_change = 0.0_f64;
                if fit_intercept {
                    let new_b = (0..n)
                        .map(|i| y_vec[i] - (0..d).map(|j| x_mat[(i, j)] * w[j]).sum::<f64>())
                        .sum::<f64>()
                        / (n as f64);
                    max_change = max_change.max((new_b - b).abs());
                    b = new_b;
                }
                for j in 0..d {
                    if col_norm2[j] < 1e-15 {
                        continue;
                    }
                    let rho: f64 = (0..n)
                        .map(|i| {
                            let r_no_j = y_vec[i]
                                - b
                                - (0..d).filter(|&k| k != j).map(|k| x_mat[(i, k)] * w[k]).sum::<f64>();
                            x_mat[(i, j)] * r_no_j
                        })
                        .sum();
                    let new_wj = soft_threshold(rho, lam) / col_norm2[j];
                    max_change = max_change.max((new_wj - w[j]).abs());
                    w[j] = new_wj;
                }
                if max_change < 1e-7 {
                    break;
                }
            }
            let preds: Vec<f64> = (0..n)
                .map(|i| b + (0..d).map(|j| x_mat[(i, j)] * w[j]).sum::<f64>())
                .collect();
            let ss_res: f64 = y_vec.iter().zip(&preds).map(|(a, b)| (a - b).powi(2)).sum();
            let y_mean = y.sum() / (n as f64);
            let ss_tot: f64 = y_vec.iter().map(|v| (v - y_mean).powi(2)).sum();
            let nnz = w.iter().filter(|&&v| v.abs() > 1e-10).count();
            Ok(json!({
                "model": "lasso",
                "lambda": lam,
                "iterations": iters,
                "weights": w,
                "intercept": b,
                "nonzero_weights": nnz,
                "r2": if ss_tot > 0.0 { 1.0 - ss_res / ss_tot } else { 1.0 },
                "rmse": (ss_res / (n as f64)).sqrt(),
            }))
        }
        "logistic" => {
            let p = if fit_intercept { d + 1 } else { d };
            let mut xd = DMatrix::<f64>::zeros(n, p);
            xd.view_mut((0, 0), (n, d)).copy_from(&x_mat);
            if fit_intercept {
                for i in 0..n {
                    xd[(i, d)] = 1.0;
                }
            }
            let mut beta = DVector::<f64>::zeros(p);
            let eff_lam = lam.max(1e-6);
            for _ in 0..50 {
                let eta = &xd * &beta;
                let probs: Vec<f64> = eta.iter().map(|&e| 1.0 / (1.0 + (-e.clamp(-40.0, 40.0)).exp())).collect();
                let mut grad = xd.transpose() * DVector::from_iterator(n, probs.iter().zip(&y_vec).map(|(pr, yv)| pr - yv));
                for j in 0..d {
                    grad[j] += eff_lam * beta[j];
                }
                let mut h = DMatrix::<f64>::zeros(p, p);
                for (i, &pr) in probs.iter().enumerate() {
                    let wt = (pr * (1.0 - pr)).max(1e-9);
                    let row = xd.row(i);
                    h += row.transpose() * row * wt;
                }
                for j in 0..d {
                    h[(j, j)] += eff_lam;
                }
                if fit_intercept {
                    h[(d, d)] += 1e-8;
                }
                let Some(step) = h.lu().solve(&grad) else { break };
                beta -= &step;
                if step.norm() < 1e-8 {
                    break;
                }
            }
            let probs: Vec<f64> = (&xd * &beta)
                .iter()
                .map(|&e| 1.0 / (1.0 + (-e.clamp(-40.0, 40.0)).exp()))
                .collect();
            let log_loss = -probs
                .iter()
                .zip(&y_vec)
                .map(|(&pr, &yv)| {
                    let prc = pr.clamp(1e-15, 1.0 - 1e-15);
                    yv * prc.ln() + (1.0 - yv) * (1.0 - prc).ln()
                })
                .sum::<f64>()
                / (n as f64);
            let (mut tp, mut tn, mut fp, mut fn_) = (0usize, 0usize, 0usize, 0usize);
            for (&pr, &yv) in probs.iter().zip(&y_vec) {
                let pred = pr >= 0.5;
                let actual = yv >= 0.5;
                match (actual, pred) {
                    (true, true) => tp += 1,
                    (false, false) => tn += 1,
                    (false, true) => fp += 1,
                    (true, false) => fn_ += 1,
                }
            }
            Ok(json!({
                "model": "logistic",
                "lambda": lam,
                "weights": beta.iter().take(d).copied().collect::<Vec<_>>(),
                "intercept": if fit_intercept { beta[d] } else { 0.0 },
                "log_loss": log_loss,
                "accuracy": ((tp + tn) as f64) / (n as f64),
                "confusion_matrix": { "TN": tn, "FP": fp, "FN": fn_, "TP": tp },
                "roc_auc": roc_auc(&y_vec, &probs),
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown regression model '{model}'."))),
    }
}

// ============================================================
// 5. Kernel Matrices, Distance Metrics & Classical MDS
// ============================================================

fn op_kernel_metrics(params: &Value) -> MathResult<Value> {
    let raw = parse_f64_matrix(params.get("data").ok_or_else(|| MathError::Parse("Provide 'data' matrix.".into()))?)?;
    let (n, d) = (raw.nrows(), raw.ncols());
    if n == 0 || n > 200 {
        return Err(MathError::Safety("kernel_metrics limited to 1..=200 rows.".into()));
    }
    let metric = params["metric"].as_str().unwrap_or("rbf").to_lowercase();
    let pts = mat_to_vec2(&raw);
    let gamma = params["gamma"].as_f64().unwrap_or(1.0 / (d as f64));
    let degree = params["degree"].as_u64().unwrap_or(2) as i32;

    if metric == "mds" {
        let k_dim = params["n_components"].as_u64().unwrap_or(2).clamp(1, n.min(10) as u64) as usize;
        let mut d2 = DMatrix::<f64>::zeros(n, n);
        for i in 0..n {
            for j in 0..n {
                d2[(i, j)] = sq_dist(&pts[i], &pts[j]);
            }
        }
        let j_mat = DMatrix::<f64>::identity(n, n) - DMatrix::from_element(n, n, 1.0 / (n as f64));
        let b_mat = -0.5 * &j_mat * d2 * &j_mat;
        let eig = b_mat.symmetric_eigen();
        let mut pairs: Vec<(f64, usize)> = eig.eigenvalues.iter().copied().enumerate().map(|(i, v)| (v, i)).collect();
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut emb = vec![vec![0.0; k_dim]; n];
        let mut evals = Vec::with_capacity(k_dim);
        for (dim_idx, &(val, col_idx)) in pairs.iter().take(k_dim).enumerate() {
            let ev = val.max(0.0);
            evals.push(ev);
            let s = ev.sqrt();
            for (i, row) in emb.iter_mut().enumerate().take(n) {
                row[dim_idx] = eig.eigenvectors[(i, col_idx)] * s;
            }
        }
        return Ok(json!({ "metric": "mds", "eigenvalues": evals, "embedding": emb }));
    }

    let mut mat = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in i..n {
            let v = match metric.as_str() {
                "euclidean" => sq_dist(&pts[i], &pts[j]).sqrt(),
                "manhattan" => pts[i].iter().zip(&pts[j]).map(|(a, b)| (a - b).abs()).sum(),
                "cosine" => {
                    let dot: f64 = pts[i].iter().zip(&pts[j]).map(|(a, b)| a * b).sum();
                    let na = pts[i].iter().map(|a| a * a).sum::<f64>().sqrt();
                    let nb = pts[j].iter().map(|b| b * b).sum::<f64>().sqrt();
                    if na > 1e-15 && nb > 1e-15 { 1.0 - dot / (na * nb) } else { 1.0 }
                }
                "rbf" => (-gamma * sq_dist(&pts[i], &pts[j])).exp(),
                "polynomial" | "poly" => {
                    let dot: f64 = pts[i].iter().zip(&pts[j]).map(|(a, b)| a * b).sum();
                    (gamma * dot + 1.0).powi(degree)
                }
                _ => return Err(MathError::Unsupported(format!("Unknown metric '{metric}'."))),
            };
            mat[i][j] = v;
            mat[j][i] = v;
        }
    }
    Ok(json!({
        "metric": metric,
        "matrix": mat.iter().map(|r| r.iter().map(|&v| f64_to_json(v)).collect::<Vec<_>>()).collect::<Vec<_>>(),
    }))
}
