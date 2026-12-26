//! Probability, Statistics, Distributions, Regression, Hypothesis Testing, Bayesian Updates,
//! and Markov Chain Analysis powered by `statrs` + `nalgebra`.

use nalgebra::{DMatrix, DVector};
use serde_json::{Value, json};
use statrs::distribution::{
    Beta, Binomial, Cauchy, ChiSquared, Continuous, ContinuousCDF, Discrete, DiscreteCDF, Exp,
    FisherSnedecor, Gamma, Geometric, Hypergeometric, LogNormal, Normal, Poisson, StudentsT,
    Uniform, Weibull,
};
use statrs::statistics::Distribution;

use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

fn parse_f64_vec(v: &Value, name: &str) -> MathResult<Vec<f64>> {
    let arr = v
        .as_array()
        .ok_or_else(|| MathError::Parse(format!("Expected numeric array '{name}'.")))?;
    if arr.is_empty() {
        return Err(MathError::Dimension(format!("Array '{name}' cannot be empty.")));
    }
    arr.iter()
        .map(|x| x.as_f64().ok_or_else(|| MathError::Parse(format!("Non-numeric entry in '{name}': {x}"))))
        .collect()
}

fn quantile_sorted(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    if n == 1 {
        return sorted[0];
    }
    let idx = p * ((n - 1) as f64);
    let lo = idx.floor() as usize;
    let hi = idx.ceil() as usize;
    let frac = idx - (lo as f64);
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

pub fn descriptive_stats(data: &[f64]) -> MathResult<Value> {
    let n = data.len();
    if n == 0 {
        return Err(MathError::Dimension("Data cannot be empty.".into()));
    }
    let nf = n as f64;
    let sum: f64 = data.iter().sum();
    let mean = sum / nf;
    let var_pop = data.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / nf;
    let var_samp = if n > 1 {
        data.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (nf - 1.0)
    } else {
        0.0
    };
    let std_samp = var_samp.sqrt();
    let std_pop = var_pop.sqrt();
    let skew = if std_pop > 1e-15 {
        data.iter().map(|&x| ((x - mean) / std_pop).powi(3)).sum::<f64>() / nf
    } else {
        0.0
    };
    let excess_kurtosis = if std_pop > 1e-15 {
        data.iter().map(|&x| ((x - mean) / std_pop).powi(4)).sum::<f64>() / nf - 3.0
    } else {
        0.0
    };
    let mut sorted = data.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let q1 = quantile_sorted(&sorted, 0.25);
    let median = quantile_sorted(&sorted, 0.5);
    let q3 = quantile_sorted(&sorted, 0.75);

    Ok(json!({
        "count": n,
        "sum": sum,
        "mean": mean,
        "median": median,
        "min": sorted[0],
        "max": sorted[n - 1],
        "range": sorted[n - 1] - sorted[0],
        "variance_sample": var_samp,
        "std_sample": std_samp,
        "variance_population": var_pop,
        "std_population": std_pop,
        "std_error_mean": std_samp / nf.sqrt(),
        "q1": q1,
        "q3": q3,
        "iqr": q3 - q1,
        "skewness": skew,
        "excess_kurtosis": excess_kurtosis,
    }))
}

fn eval_distribution(params: &Value) -> MathResult<Value> {
    let dist_name = params["distribution"]
        .as_str()
        .ok_or_else(|| MathError::Parse("Provide 'distribution' name (e.g. normal, student_t, chi_squared, binomial, poisson, gamma, beta, exponential, uniform, weibull, log_normal, cauchy, geometric, fisher_snedecor, hypergeometric).".into()))?
        .to_lowercase();
    let dp = &params["dist_params"];
    let x = params["x"].as_f64();
    let q = params["q"].as_f64();

    let p_get = |k: &str, default: Option<f64>| -> MathResult<f64> {
        dp.get(k)
            .and_then(Value::as_f64)
            .or(default)
            .ok_or_else(|| MathError::Parse(format!("Missing distribution parameter '{k}' for '{dist_name}'.")))
    };

    macro_rules! eval_cont {
        ($d:expr) => {{
            let d = $d.map_err(|e| MathError::Domain(e.to_string()))?;
            let pdf = x.map(|xv| f64_to_json(d.pdf(xv)));
            let cdf = x.map(|xv| f64_to_json(d.cdf(xv)));
            let sf = x.map(|xv| f64_to_json(d.sf(xv)));
            let quantile = q.map(|qv| f64_to_json(d.inverse_cdf(qv)));
            Ok(json!({
                "distribution": dist_name,
                "x": x,
                "pdf": pdf,
                "cdf": cdf,
                "survival_sf": sf,
                "quantile_ppf": quantile,
                "mean": d.mean().map(f64_to_json),
                "variance": d.variance().map(f64_to_json),
                "std_dev": d.std_dev().map(f64_to_json),
                "skewness": d.skewness().map(f64_to_json),
                "entropy": d.entropy().map(f64_to_json),
            }))
        }};
    }

    match dist_name.as_str() {
        "normal" | "gaussian" => {
            let mu = p_get("mean", Some(0.0))?;
            let sigma = p_get("std", Some(1.0))?;
            eval_cont!(Normal::new(mu, sigma))
        }
        "student_t" | "t" => {
            let df = p_get("df", None)?;
            let loc = p_get("loc", Some(0.0))?;
            let scale = p_get("scale", Some(1.0))?;
            eval_cont!(StudentsT::new(loc, scale, df))
        }
        "chi_squared" | "chi2" => {
            let df = p_get("df", None)?;
            eval_cont!(ChiSquared::new(df))
        }
        "fisher_snedecor" | "f" => {
            let d1 = p_get("d1", None)?;
            let d2 = p_get("d2", None)?;
            eval_cont!(FisherSnedecor::new(d1, d2))
        }
        "exponential" | "exp" => {
            let rate = p_get("rate", Some(1.0))?;
            eval_cont!(Exp::new(rate))
        }
        "gamma" => {
            let shape = p_get("shape", None)?;
            let rate = p_get("rate", Some(1.0))?;
            eval_cont!(Gamma::new(shape, rate))
        }
        "beta" => {
            let alpha = p_get("alpha", None)?;
            let beta = p_get("beta", None)?;
            eval_cont!(Beta::new(alpha, beta))
        }
        "weibull" => {
            let shape = p_get("shape", None)?;
            let scale = p_get("scale", Some(1.0))?;
            eval_cont!(Weibull::new(shape, scale))
        }
        "log_normal" | "lognormal" => {
            let mu = p_get("mean", Some(0.0))?;
            let sigma = p_get("std", Some(1.0))?;
            eval_cont!(LogNormal::new(mu, sigma))
        }
        "uniform" => {
            let min = p_get("min", Some(0.0))?;
            let max = p_get("max", Some(1.0))?;
            eval_cont!(Uniform::new(min, max))
        }
        "cauchy" => {
            let loc = p_get("loc", Some(0.0))?;
            let scale = p_get("scale", Some(1.0))?;
            eval_cont!(Cauchy::new(loc, scale))
        }
        "binomial" => {
            let n = p_get("n", None)?.round() as u64;
            let p = p_get("p", None)?;
            let d = Binomial::new(p, n).map_err(|e| MathError::Domain(e.to_string()))?;
            let k = x.map(|v| v.round() as u64);
            Ok(json!({
                "distribution": "binomial",
                "k": k,
                "pmf": k.map(|kv| d.pmf(kv)),
                "cdf": k.map(|kv| d.cdf(kv)),
                "mean": d.mean(),
                "variance": d.variance(),
                "std_dev": d.std_dev(),
            }))
        }
        "poisson" => {
            let lambda = p_get("lambda", None)?;
            let d = Poisson::new(lambda).map_err(|e| MathError::Domain(e.to_string()))?;
            let k = x.map(|v| v.round() as u64);
            Ok(json!({
                "distribution": "poisson",
                "k": k,
                "pmf": k.map(|kv| d.pmf(kv)),
                "cdf": k.map(|kv| d.cdf(kv)),
                "mean": d.mean(),
                "variance": d.variance(),
                "std_dev": d.std_dev(),
            }))
        }
        "geometric" => {
            let p = p_get("p", None)?;
            let d = Geometric::new(p).map_err(|e| MathError::Domain(e.to_string()))?;
            let k = x.map(|v| v.round() as u64);
            Ok(json!({
                "distribution": "geometric",
                "k": k,
                "pmf": k.map(|kv| d.pmf(kv)),
                "cdf": k.map(|kv| d.cdf(kv)),
                "mean": d.mean(),
                "variance": d.variance(),
            }))
        }
        "hypergeometric" => {
            let pop = p_get("population", None)?.round() as u64;
            let succ = p_get("successes", None)?.round() as u64;
            let draws = p_get("draws", None)?.round() as u64;
            let d = Hypergeometric::new(pop, succ, draws).map_err(|e| MathError::Domain(e.to_string()))?;
            let k = x.map(|v| v.round() as u64);
            Ok(json!({
                "distribution": "hypergeometric",
                "k": k,
                "pmf": k.map(|kv| d.pmf(kv)),
                "cdf": k.map(|kv| d.cdf(kv)),
                "mean": d.mean(),
                "variance": d.variance(),
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown distribution '{dist_name}'."))),
    }
}

fn pearson_r(x: &[f64], y: &[f64]) -> MathResult<f64> {
    if x.len() != y.len() || x.len() < 2 {
        return Err(MathError::Dimension("Correlation requires two arrays of equal length >= 2.".into()));
    }
    let n = x.len() as f64;
    let mx = x.iter().sum::<f64>() / n;
    let my = y.iter().sum::<f64>() / n;
    let mut num = 0.0;
    let mut dx2 = 0.0;
    let mut dy2 = 0.0;
    for (&xi, &yi) in x.iter().zip(y.iter()) {
        let a = xi - mx;
        let b = yi - my;
        num += a * b;
        dx2 += a * a;
        dy2 += b * b;
    }
    let den = (dx2 * dy2).sqrt();
    if den < 1e-15 { Ok(0.0) } else { Ok(num / den) }
}

fn ranks(data: &[f64]) -> Vec<f64> {
    let n = data.len();
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&a, &b| data[a].total_cmp(&data[b]));
    let mut r = vec![0.0; n];
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j + 1 < n && (data[idx[j + 1]] - data[idx[i]]).abs() < 1e-13 {
            j += 1;
        }
        let avg_rank = 0.5 * ((i + j) as f64) + 1.0;
        for k in i..=j {
            r[idx[k]] = avg_rank;
        }
        i = j + 1;
    }
    r
}

fn hypothesis_test(params: &Value) -> MathResult<Value> {
    let test = params["test"]
        .as_str()
        .ok_or_else(|| MathError::Parse("Provide 'test' name (t_1samp, t_2samp_welch, t_paired, anova_1way, chi2_gof, chi2_contingency, mann_whitney).".into()))?
        .to_lowercase();

    match test.as_str() {
        "t_1samp" => {
            let x = parse_f64_vec(&params["data"], "data")?;
            let mu0 = params["popmean"].as_f64().unwrap_or(0.0);
            let n = x.len() as f64;
            if x.len() < 2 {
                return Err(MathError::Dimension("t-test requires n >= 2.".into()));
            }
            let mean = x.iter().sum::<f64>() / n;
            let s2 = x.iter().map(|&v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0);
            let t_stat = (mean - mu0) / (s2 / n).sqrt();
            let df = n - 1.0;
            let dist = StudentsT::new(0.0, 1.0, df).map_err(|e| MathError::Domain(e.to_string()))?;
            let p_two = 2.0 * (1.0 - dist.cdf(t_stat.abs()));
            Ok(json!({
                "test": "one_sample_t_test",
                "t_statistic": t_stat,
                "df": df,
                "p_value_two_sided": p_two,
                "sample_mean": mean,
                "reject_at_0_05": p_two < 0.05,
            }))
        }
        "t_2samp_welch" | "t_2samp" => {
            let x = parse_f64_vec(&params["data"], "data")?;
            let y = parse_f64_vec(&params["data_b"], "data_b")?;
            let (nx, ny) = (x.len() as f64, y.len() as f64);
            let mx = x.iter().sum::<f64>() / nx;
            let my = y.iter().sum::<f64>() / ny;
            let vx = x.iter().map(|&v| (v - mx).powi(2)).sum::<f64>() / (nx - 1.0);
            let vy = y.iter().map(|&v| (v - my).powi(2)).sum::<f64>() / (ny - 1.0);
            let se = (vx / nx + vy / ny).sqrt();
            let t_stat = (mx - my) / se;
            let df = (vx / nx + vy / ny).powi(2)
                / ((vx / nx).powi(2) / (nx - 1.0) + (vy / ny).powi(2) / (ny - 1.0));
            let dist = StudentsT::new(0.0, 1.0, df).map_err(|e| MathError::Domain(e.to_string()))?;
            let p_two = 2.0 * (1.0 - dist.cdf(t_stat.abs()));
            Ok(json!({
                "test": "welch_two_sample_t_test",
                "t_statistic": t_stat,
                "df": df,
                "p_value_two_sided": p_two,
                "mean_a": mx,
                "mean_b": my,
                "reject_at_0_05": p_two < 0.05,
            }))
        }
        "t_paired" => {
            let x = parse_f64_vec(&params["data"], "data")?;
            let y = parse_f64_vec(&params["data_b"], "data_b")?;
            if x.len() != y.len() || x.len() < 2 {
                return Err(MathError::Dimension("Paired t-test requires equal length arrays (n >= 2).".into()));
            }
            let diff: Vec<f64> = x.iter().zip(y.iter()).map(|(a, b)| a - b).collect();
            let n = diff.len() as f64;
            let m = diff.iter().sum::<f64>() / n;
            let v = diff.iter().map(|&d| (d - m).powi(2)).sum::<f64>() / (n - 1.0);
            let t_stat = m / (v / n).sqrt();
            let df = n - 1.0;
            let dist = StudentsT::new(0.0, 1.0, df).map_err(|e| MathError::Domain(e.to_string()))?;
            let p_two = 2.0 * (1.0 - dist.cdf(t_stat.abs()));
            Ok(json!({
                "test": "paired_t_test",
                "t_statistic": t_stat,
                "df": df,
                "p_value_two_sided": p_two,
                "mean_diff": m,
                "reject_at_0_05": p_two < 0.05,
            }))
        }
        "anova_1way" | "anova" => {
            let groups_val = params["groups"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'groups' as array of numeric arrays.".into()))?;
            let groups: Vec<Vec<f64>> = groups_val
                .iter()
                .enumerate()
                .map(|(i, g)| parse_f64_vec(g, &format!("groups[{i}]")))
                .collect::<MathResult<_>>()?;
            let k = groups.len();
            if k < 2 {
                return Err(MathError::Dimension("ANOVA requires at least 2 groups.".into()));
            }
            let n_total: usize = groups.iter().map(Vec::len).sum();
            let grand_mean: f64 = groups.iter().flat_map(|g| g.iter()).sum::<f64>() / (n_total as f64);
            let mut ss_between = 0.0;
            let mut ss_within = 0.0;
            for g in &groups {
                let gm = g.iter().sum::<f64>() / (g.len() as f64);
                ss_between += (g.len() as f64) * (gm - grand_mean).powi(2);
                ss_within += g.iter().map(|&x| (x - gm).powi(2)).sum::<f64>();
            }
            let df1 = (k - 1) as f64;
            let df2 = (n_total - k) as f64;
            let f_stat = (ss_between / df1) / (ss_within / df2);
            let dist = FisherSnedecor::new(df1, df2).map_err(|e| MathError::Domain(e.to_string()))?;
            let p_val = 1.0 - dist.cdf(f_stat);
            Ok(json!({
                "test": "one_way_anova",
                "f_statistic": f_stat,
                "df_between": df1,
                "df_within": df2,
                "p_value": p_val,
                "reject_at_0_05": p_val < 0.05,
            }))
        }
        "chi2_gof" => {
            let obs = parse_f64_vec(&params["observed"], "observed")?;
            let exp = if !params["expected"].is_null() {
                parse_f64_vec(&params["expected"], "expected")?
            } else {
                let avg = obs.iter().sum::<f64>() / (obs.len() as f64);
                vec![avg; obs.len()]
            };
            if obs.len() != exp.len() || obs.len() < 2 {
                return Err(MathError::Dimension("Observed and expected arrays must match (len >= 2).".into()));
            }
            let chi2: f64 = obs.iter().zip(exp.iter()).map(|(o, e)| (o - e).powi(2) / e).sum();
            let df = (obs.len() - 1) as f64;
            let dist = ChiSquared::new(df).map_err(|e| MathError::Domain(e.to_string()))?;
            let p_val = 1.0 - dist.cdf(chi2);
            Ok(json!({
                "test": "chi_squared_goodness_of_fit",
                "chi2_statistic": chi2,
                "df": df,
                "p_value": p_val,
                "reject_at_0_05": p_val < 0.05,
            }))
        }
        "chi2_contingency" => {
            let table = crate::engines::linalg::parse_f64_matrix(&params["table"])?;
            let (r, c) = (table.nrows(), table.ncols());
            let total: f64 = table.iter().sum();
            let row_sums: Vec<f64> = (0..r).map(|i| table.row(i).sum()).collect();
            let col_sums: Vec<f64> = (0..c).map(|j| table.column(j).sum()).collect();
            let mut chi2 = 0.0;
            for i in 0..r {
                for j in 0..c {
                    let e = row_sums[i] * col_sums[j] / total;
                    chi2 += (table[(i, j)] - e).powi(2) / e;
                }
            }
            let df = ((r - 1) * (c - 1)) as f64;
            let dist = ChiSquared::new(df).map_err(|e| MathError::Domain(e.to_string()))?;
            let p_val = 1.0 - dist.cdf(chi2);
            Ok(json!({
                "test": "chi_squared_independence",
                "chi2_statistic": chi2,
                "df": df,
                "p_value": p_val,
                "reject_at_0_05": p_val < 0.05,
            }))
        }
        "mann_whitney" => {
            let x = parse_f64_vec(&params["data"], "data")?;
            let y = parse_f64_vec(&params["data_b"], "data_b")?;
            let mut combined = x.clone();
            combined.extend_from_slice(&y);
            let rks = ranks(&combined);
            let r1: f64 = rks[..x.len()].iter().sum();
            let (n1, n2) = (x.len() as f64, y.len() as f64);
            let u1 = r1 - n1 * (n1 + 1.0) / 2.0;
            let u2 = n1 * n2 - u1;
            let u = u1.min(u2);
            let mean_u = n1 * n2 / 2.0;
            let std_u = (n1 * n2 * (n1 + n2 + 1.0) / 12.0).sqrt();
            let z = (u - mean_u) / std_u;
            let norm = Normal::new(0.0, 1.0).unwrap();
            let p_val = 2.0 * (1.0 - norm.cdf(z.abs()));
            Ok(json!({
                "test": "mann_whitney_u",
                "u_statistic": u,
                "z_approx": z,
                "p_value_two_sided": p_val,
                "reject_at_0_05": p_val < 0.05,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown hypothesis test '{test}'."))),
    }
}

/// Master dispatcher for `probability_stats` tool.
pub fn dispatch_stats(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "descriptive" => {
            let data = parse_f64_vec(&params["data"], "data")?;
            descriptive_stats(&data)
        }
        "distribution" => eval_distribution(params),
        "correlation" => {
            let x = parse_f64_vec(&params["x"], "x")?;
            let y = parse_f64_vec(&params["y"], "y")?;
            let r_p = pearson_r(&x, &y)?;
            let r_s = pearson_r(&ranks(&x), &ranks(&y))?;
            // Kendall tau-a
            let mut conc = 0i64;
            let mut disc = 0i64;
            for i in 0..x.len() {
                for j in (i + 1)..x.len() {
                    let s = (x[j] - x[i]) * (y[j] - y[i]);
                    if s > 0.0 { conc += 1; } else if s < 0.0 { disc += 1; }
                }
            }
            let pairs = (x.len() * (x.len() - 1) / 2) as f64;
            let tau = if pairs > 0.0 { ((conc - disc) as f64) / pairs } else { 0.0 };
            Ok(json!({
                "pearson_r": r_p,
                "r_squared": r_p * r_p,
                "spearman_rho": r_s,
                "kendall_tau": tau,
            }))
        }
        "regression" => {
            let x = parse_f64_vec(&params["x"], "x")?;
            let y = parse_f64_vec(&params["y"], "y")?;
            if x.len() != y.len() {
                return Err(MathError::Dimension("x and y must have identical lengths.".into()));
            }
            let deg = params["degree"].as_u64().unwrap_or(1) as usize;
            let n = x.len();
            if deg >= n || deg > 12 {
                return Err(MathError::Domain("Polynomial regression degree must be < n and <= 12.".into()));
            }
            let p = deg + 1;
            let mut design = DMatrix::<f64>::zeros(n, p);
            for i in 0..n {
                let mut xp = 1.0;
                for j in 0..p {
                    design[(i, j)] = xp;
                    xp *= x[i];
                }
            }
            let yv = DVector::from_vec(y.clone());
            let coeffs = design
                .clone()
                .svd(true, true)
                .solve(&yv, 1e-12)
                .map_err(|e| MathError::Eval(format!("OLS solve failed: {e}")))?;
            let preds = &design * &coeffs;
            let y_mean = y.iter().sum::<f64>() / (n as f64);
            let ss_res: f64 = (0..n).map(|i| (y[i] - preds[i]).powi(2)).sum();
            let ss_tot: f64 = y.iter().map(|&yi| (yi - y_mean).powi(2)).sum();
            let r2 = if ss_tot > 1e-15 { 1.0 - ss_res / ss_tot } else { 1.0 };
            let rmse = (ss_res / (n as f64)).sqrt();
            let c_vec: Vec<f64> = coeffs.iter().copied().collect();
            let formula = c_vec
                .iter()
                .enumerate()
                .map(|(j, &c)| match j {
                    0 => format!("{c:.6}"),
                    1 => format!("({c:.6})*x"),
                    _ => format!("({c:.6})*x^{j}"),
                })
                .collect::<Vec<_>>()
                .join(" + ");
            Ok(json!({
                "degree": deg,
                "coefficients_ascending_power": c_vec,
                "formula": formula,
                "r_squared": r2,
                "rmse": rmse,
                "ss_residual": ss_res,
            }))
        }
        "hypothesis_test" => hypothesis_test(params),
        "bayesian_update" => {
            let model = params["model"].as_str().unwrap_or("beta_binomial").to_lowercase();
            match model.as_str() {
                "beta_binomial" => {
                    let a0 = params["prior_alpha"].as_f64().unwrap_or(1.0);
                    let b0 = params["prior_beta"].as_f64().unwrap_or(1.0);
                    let succ = params["successes"].as_f64().ok_or_else(|| MathError::Parse("Provide 'successes'.".into()))?;
                    let trials = params["trials"].as_f64().ok_or_else(|| MathError::Parse("Provide 'trials'.".into()))?;
                    let a1 = a0 + succ;
                    let b1 = b0 + (trials - succ);
                    let post = Beta::new(a1, b1).map_err(|e| MathError::Domain(e.to_string()))?;
                    Ok(json!({
                        "model": "Beta-Binomial",
                        "posterior_alpha": a1,
                        "posterior_beta": b1,
                        "posterior_mean": a1 / (a1 + b1),
                        "posterior_std": post.std_dev(),
                        "credible_interval_95": [post.inverse_cdf(0.025), post.inverse_cdf(0.975)],
                    }))
                }
                "normal_normal" => {
                    let mu0 = params["prior_mean"].as_f64().unwrap_or(0.0);
                    let v0 = params["prior_var"].as_f64().unwrap_or(1.0);
                    let obs_var = params["obs_var"].as_f64().unwrap_or(1.0);
                    let data = parse_f64_vec(&params["data"], "data")?;
                    let n = data.len() as f64;
                    let xbar = data.iter().sum::<f64>() / n;
                    let post_prec = 1.0 / v0 + n / obs_var;
                    let post_var = 1.0 / post_prec;
                    let post_mean = post_var * (mu0 / v0 + n * xbar / obs_var);
                    let post_sd = post_var.sqrt();
                    Ok(json!({
                        "model": "Normal-Normal",
                        "posterior_mean": post_mean,
                        "posterior_var": post_var,
                        "posterior_std": post_sd,
                        "credible_interval_95": [post_mean - 1.959964 * post_sd, post_mean + 1.959964 * post_sd],
                    }))
                }
                "gamma_poisson" => {
                    let a0 = params["prior_alpha"].as_f64().unwrap_or(1.0);
                    let b0 = params["prior_beta"].as_f64().unwrap_or(1.0);
                    let data = parse_f64_vec(&params["data"], "data")?;
                    let a1 = a0 + data.iter().sum::<f64>();
                    let b1 = b0 + (data.len() as f64);
                    Ok(json!({
                        "model": "Gamma-Poisson",
                        "posterior_alpha": a1,
                        "posterior_beta": b1,
                        "posterior_mean": a1 / b1,
                        "posterior_var": a1 / (b1 * b1),
                    }))
                }
                _ => Err(MathError::Unsupported(format!("Unknown Bayesian conjugate model '{model}'."))),
            }
        }
        "markov_chain" => {
            let p = crate::engines::linalg::parse_f64_matrix(&params["transition_matrix"])?;
            if !p.is_square() {
                return Err(MathError::Dimension("Transition matrix must be square.".into()));
            }
            let n = p.nrows();
            let steps = params["steps"].as_u64().unwrap_or(1) as usize;
            // Compute P^steps
            let mut pn = DMatrix::<f64>::identity(n, n);
            let mut base = p.clone();
            let mut e = steps;
            while e > 0 {
                if e & 1 == 1 { pn = &pn * &base; }
                base = &base * &base;
                e >>= 1;
            }
            // Stationary distribution pi * P = pi, sum(pi) = 1 -> solve (P^T - I) pi = 0 with last row all 1s
            let mut a = p.transpose() - DMatrix::<f64>::identity(n, n);
            let mut b = DVector::<f64>::zeros(n);
            for j in 0..n {
                a[(n - 1, j)] = 1.0;
            }
            b[n - 1] = 1.0;
            let stationary = a
                .svd(true, true)
                .solve(&b, 1e-12)
                .ok()
                .map(|v| v.iter().map(|&x| f64_to_json(if x.abs() < 1e-12 { 0.0 } else { x })).collect::<Vec<_>>());
            Ok(json!({
                "states": n,
                "steps": steps,
                "n_step_matrix": crate::engines::linalg::f64_matrix_to_json(&pn),
                "stationary_distribution": stationary,
            }))
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown probability_stats operation '{op}'. Supported: descriptive, distribution, correlation, regression, hypothesis_test, bayesian_update, markov_chain."
        ))),
    }
}
