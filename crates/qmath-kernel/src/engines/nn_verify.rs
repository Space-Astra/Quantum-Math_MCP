//! Neural Network Formal Verification, Robustness, Privacy & Fairness Engine (Pure Rust).
//!
//! Operations:
//! - `ibp_crown_bounds`: Sound Interval Bound Propagation (IBP) & strictly tighter backward
//!   CROWN / LiRPA linear relaxation bounds + specification margin certification + PGD falsifier.
//! - `lipschitz_spectral`: Exact SVD spectral norms, Frobenius/L1/L∞ norms, global Lipschitz upper
//!   bound, and certified L2 robustness radius `margin / (sqrt(2) * L)`.
//! - `exact_relu_smt`: Complete exact formal verification of small ReLU MLPs over rational boxes
//!   via IBP pre-bounds + branch-and-bound exact `QF_LRA` SMT (`smt_check_sat`) with honest `UNKNOWN`.
//! - `fairness_privacy_dp`: Balle-Wang analytical Gaussian DP, Laplace DP, DP-SGD Rényi DP (RDP)
//!   accountant, and exact group fairness audit (DP, EO, Equalized Odds, PP, Disparate Impact).

use std::collections::BTreeSet;

use nalgebra::{DMatrix, DVector};
use num_traits::ToPrimitive;
use serde_json::{Value, json};

use crate::cas::parser::float_to_rational;
use crate::engines::deep_learning::erf_f64;
use crate::engines::linalg::parse_f64_matrix;
use crate::formal::smt_lra::{LraOutcome, SmtFormula, format_model, parse_smt_formula, smt_check_sat};
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `nn_verify`.
pub fn dispatch_nn_verify(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "ibp_crown_bounds" | "crown" | "ibp" => op_ibp_crown(params),
        "lipschitz_spectral" | "lipschitz" => op_lipschitz(params),
        "exact_relu_smt" | "relu_smt" => op_exact_relu_smt(params),
        "fairness_privacy_dp" | "dp_accountant" | "fairness" => op_fairness_privacy(op, params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown nn_verify operation '{op}'. Supported: ibp_crown_bounds, lipschitz_spectral, exact_relu_smt, fairness_privacy_dp."
        ))),
    }
}

#[derive(Clone)]
struct Layer {
    w: DMatrix<f64>,
    b: DVector<f64>,
    act: String, // "relu", "tanh", "linear"
}

fn parse_vec(v: Option<&Value>, label: &str) -> MathResult<Vec<f64>> {
    let arr = v
        .and_then(Value::as_array)
        .ok_or_else(|| MathError::Parse(format!("Provide numeric array '{label}'.")))?;
    arr.iter()
        .map(|item| item.as_f64().ok_or_else(|| MathError::Parse(format!("Element of '{label}' must be numeric."))))
        .collect()
}

fn parse_layers(params: &Value) -> MathResult<Vec<Layer>> {
    let arr = params["layers"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'layers' array of { weights, biases, activation? }.".into()))?;
    if arr.is_empty() {
        return Err(MathError::Dimension("layers cannot be empty.".into()));
    }
    let mut layers = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let w = parse_f64_matrix(item.get("weights").ok_or_else(|| MathError::Parse(format!("Layer {idx} missing 'weights'.")))?)?;
        let bv = parse_vec(item.get("biases"), "biases")?;
        if bv.len() != w.nrows() {
            return Err(MathError::Dimension(format!("Layer {idx} biases len ({}) != weights rows ({}).", bv.len(), w.nrows())));
        }
        let act = item["activation"]
            .as_str()
            .unwrap_or(if idx + 1 == arr.len() { "linear" } else { "relu" })
            .to_lowercase();
        layers.push(Layer { w, b: DVector::from_vec(bv), act });
    }
    Ok(layers)
}

fn parse_box(params: &Value, dim: usize) -> MathResult<(Vec<f64>, Vec<f64>)> {
    if let (Some(lv), Some(uv)) = (params.get("lower"), params.get("upper")) {
        let lo = parse_vec(Some(lv), "lower")?;
        let hi = parse_vec(Some(uv), "upper")?;
        if lo.len() != dim || hi.len() != dim {
            return Err(MathError::Dimension("Input box dimensions must match first layer columns.".into()));
        }
        Ok((lo, hi))
    } else if let (Some(cv), Some(eps)) = (params.get("center"), params["epsilon"].as_f64()) {
        let c = parse_vec(Some(cv), "center")?;
        if c.len() != dim {
            return Err(MathError::Dimension("center length must match first layer columns.".into()));
        }
        let lo = c.iter().map(|&x| x - eps).collect();
        let hi = c.iter().map(|&x| x + eps).collect();
        Ok((lo, hi))
    } else {
        Err(MathError::Parse("Provide input box via ('lower','upper') or ('center','epsilon').".into()))
    }
}

fn forward(layers: &[Layer], x: &[f64]) -> Vec<f64> {
    let mut cur = DVector::from_column_slice(x);
    for l in layers {
        let mut z = &l.w * cur + &l.b;
        match l.act.as_str() {
            "relu" => z.apply(|v| *v = v.max(0.0)),
            "tanh" => z.apply(|v| *v = v.tanh()),
            _ => {}
        }
        cur = z;
    }
    cur.iter().copied().collect()
}

fn ibp_propagate(layers: &[Layer], x_lo: &[f64], x_hi: &[f64]) -> Vec<(Vec<f64>, Vec<f64>)> {
    let mut lo = x_lo.to_vec();
    let mut hi = x_hi.to_vec();
    let mut pre_bounds = Vec::with_capacity(layers.len());
    for l in layers {
        let out_d = l.w.nrows();
        let in_d = l.w.ncols();
        let mut zlo = vec![0.0; out_d];
        let mut zhi = vec![0.0; out_d];
        for i in 0..out_d {
            let mut s_lo = l.b[i];
            let mut s_hi = l.b[i];
            for j in 0..in_d {
                let w = l.w[(i, j)];
                if w >= 0.0 {
                    s_lo += w * lo[j];
                    s_hi += w * hi[j];
                } else {
                    s_lo += w * hi[j];
                    s_hi += w * lo[j];
                }
            }
            zlo[i] = s_lo;
            zhi[i] = s_hi;
        }
        pre_bounds.push((zlo.clone(), zhi.clone()));
        match l.act.as_str() {
            "relu" => {
                lo = zlo.iter().map(|&v| v.max(0.0)).collect();
                hi = zhi.iter().map(|&v| v.max(0.0)).collect();
            }
            "tanh" => {
                lo = zlo.iter().map(|&v| v.tanh()).collect();
                hi = zhi.iter().map(|&v| v.tanh()).collect();
            }
            _ => {
                lo = zlo;
                hi = zhi;
            }
        }
    }
    pre_bounds
}

/// Backward CROWN linear bound propagation for a specification matrix `spec` (m_spec x out_dim).
/// Returns `(lb, ub)` for `spec * f(x)` over `x in [x_lo, x_hi]`.
fn crown_backward(
    layers: &[Layer],
    pre_bounds: &[(Vec<f64>, Vec<f64>)],
    x_lo: &[f64],
    x_hi: &[f64],
    spec: &DMatrix<f64>,
) -> (Vec<f64>, Vec<f64>) {
    let m = spec.nrows();
    let mut a_lo = spec.clone();
    let mut a_hi = spec.clone();
    let mut b_lo = DVector::<f64>::zeros(m);
    let mut b_hi = DVector::<f64>::zeros(m);

    for idx in (0..layers.len()).rev() {
        let l = &layers[idx];
        // Backpropagate through affine layer z = W * h + b
        b_lo += &a_lo * &l.b;
        b_hi += &a_hi * &l.b;
        a_lo = &a_lo * &l.w;
        a_hi = &a_hi * &l.w;

        if idx == 0 {
            break;
        }
        let prev_act = layers[idx - 1].act.as_str();
        let (ref pl, ref pu) = pre_bounds[idx - 1];
        let d = pl.len();

        let mut next_lo = DMatrix::<f64>::zeros(m, d);
        let mut next_hi = DMatrix::<f64>::zeros(m, d);

        for j in 0..d {
            let (lj, uj) = (pl[j], pu[j]);
            let (slope_l, bias_l, slope_u, bias_u) = match prev_act {
                "relu" => {
                    if lj >= 0.0 {
                        (1.0, 0.0, 1.0, 0.0)
                    } else if uj <= 0.0 {
                        (0.0, 0.0, 0.0, 0.0)
                    } else {
                        let su = uj / (uj - lj);
                        let bu = -su * lj;
                        let sl = if uj > -lj { 1.0 } else { 0.0 };
                        (sl, 0.0, su, bu)
                    }
                }
                "tanh" => {
                    let (tl, tu) = (lj.tanh(), uj.tanh());
                    if (uj - lj) < 1e-12 {
                        let s = 1.0 - tl * tl;
                        (s, tl - s * lj, s, tl - s * lj)
                    } else {
                        let sec = (tu - tl) / (uj - lj);
                        let b_sec = tl - sec * lj;
                        let mid = 0.5 * (lj + uj);
                        let tm = mid.tanh();
                        let deriv = (1.0 - tm * tm).min(1.0 - tl * tl).min(1.0 - tu * tu);
                        if lj >= 0.0 {
                            (sec, b_sec, deriv, tu - deriv * uj)
                        } else if uj <= 0.0 {
                            (deriv, tl - deriv * lj, sec, b_sec)
                        } else {
                            // Safe linear envelope covering S-curve crossing 0
                            let max_d = 1.0_f64;
                            let slack_u = (tu - max_d * uj).max(tl - max_d * lj).max(0.0);
                            let slack_l = (tu - max_d * uj).min(tl - max_d * lj).min(0.0);
                            (max_d, slack_l, max_d, slack_u)
                        }
                    }
                }
                _ => (1.0, 0.0, 1.0, 0.0),
            };

            for r in 0..m {
                let c_lo = a_lo[(r, j)];
                if c_lo >= 0.0 {
                    next_lo[(r, j)] = c_lo * slope_l;
                    b_lo[r] += c_lo * bias_l;
                } else {
                    next_lo[(r, j)] = c_lo * slope_u;
                    b_lo[r] += c_lo * bias_u;
                }
                let c_hi = a_hi[(r, j)];
                if c_hi >= 0.0 {
                    next_hi[(r, j)] = c_hi * slope_u;
                    b_hi[r] += c_hi * bias_u;
                } else {
                    next_hi[(r, j)] = c_hi * slope_l;
                    b_hi[r] += c_hi * bias_l;
                }
            }
        }
        a_lo = next_lo;
        a_hi = next_hi;
    }

    let in_d = x_lo.len();
    let mut lb = vec![0.0; m];
    let mut ub = vec![0.0; m];
    for r in 0..m {
        let mut lsum = b_lo[r];
        let mut usum = b_hi[r];
        for j in 0..in_d {
            let cl = a_lo[(r, j)];
            lsum += if cl >= 0.0 { cl * x_lo[j] } else { cl * x_hi[j] };
            let cu = a_hi[(r, j)];
            usum += if cu >= 0.0 { cu * x_hi[j] } else { cu * x_lo[j] };
        }
        lb[r] = lsum;
        ub[r] = usum;
    }
    (lb, ub)
}

fn pgd_find_counterexample(
    layers: &[Layer],
    x_lo: &[f64],
    x_hi: &[f64],
    true_label: usize,
    steps: usize,
) -> Option<(Vec<f64>, Vec<f64>)> {
    let dim = x_lo.len();
    let mut x: Vec<f64> = (0..dim).map(|j| 0.5 * (x_lo[j] + x_hi[j])).collect();
    let check_adv = |xv: &[f64]| -> Option<Vec<f64>> {
        let y = forward(layers, xv);
        let argmax = y.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i)?;
        if argmax != true_label { Some(y) } else { None }
    };
    if let Some(y) = check_adv(&x) {
        return Some((x, y));
    }
    let out_dim = layers.last().unwrap().w.nrows();
    for target in 0..out_dim {
        if target == true_label {
            continue;
        }
        x = (0..dim).map(|j| 0.5 * (x_lo[j] + x_hi[j])).collect();
        for _ in 0..steps {
            if let Some(y) = check_adv(&x) {
                return Some((x, y));
            }
            let h = 1e-5;
            let mut g = vec![0.0; dim];
            for j in 0..dim {
                let mut xp = x.clone();
                let mut xm = x.clone();
                xp[j] = (xp[j] + h).min(x_hi[j]);
                xm[j] = (xm[j] - h).max(x_lo[j]);
                let den = xp[j] - xm[j];
                if den > 1e-12 {
                    let yp = forward(layers, &xp);
                    let ym = forward(layers, &xm);
                    let mp = yp[target] - yp[true_label];
                    let mm = ym[target] - ym[true_label];
                    g[j] = (mp - mm) / den;
                }
            }
            for j in 0..dim {
                let step = 0.25 * (x_hi[j] - x_lo[j]).max(1e-6);
                x[j] = (x[j] + step * g[j].signum()).clamp(x_lo[j], x_hi[j]);
            }
        }
        if let Some(y) = check_adv(&x) {
            return Some((x, y));
        }
    }
    None
}

fn op_ibp_crown(params: &Value) -> MathResult<Value> {
    let layers = parse_layers(params)?;
    let in_dim = layers[0].w.ncols();
    let out_dim = layers.last().unwrap().w.nrows();
    let (x_lo, x_hi) = parse_box(params, in_dim)?;
    let pre_bounds = ibp_propagate(&layers, &x_lo, &x_hi);
    let (ref ibp_lo, ref ibp_hi) = *pre_bounds.last().unwrap();

    let id = DMatrix::<f64>::identity(out_dim, out_dim);
    let (crown_lo, crown_hi) = crown_backward(&layers, &pre_bounds, &x_lo, &x_hi, &id);

    // Handle final activation if last layer is nonlinear
    let last_act = layers.last().unwrap().act.as_str();
    let (c_lo, c_hi) = match last_act {
        "relu" => (
            crown_lo.iter().map(|&v| v.max(0.0)).collect(),
            crown_hi.iter().map(|&v| v.max(0.0)).collect(),
        ),
        "tanh" => (
            crown_lo.iter().map(|&v| v.tanh()).collect(),
            crown_hi.iter().map(|&v| v.tanh()).collect(),
        ),
        _ => (crown_lo, crown_hi),
    };

    let mut resp = json!({
        "ibp_lower": ibp_lo,
        "ibp_upper": ibp_hi,
        "crown_lower": c_lo,
        "crown_upper": c_hi,
    });

    if let Some(tl) = params["true_label"].as_u64() {
        let true_label = tl as usize;
        if true_label >= out_dim {
            return Err(MathError::Domain("true_label out of range.".into()));
        }
        let mut spec = DMatrix::<f64>::zeros(out_dim - 1, out_dim);
        let mut r = 0;
        for j in 0..out_dim {
            if j == true_label {
                continue;
            }
            spec[(r, true_label)] = 1.0;
            spec[(r, j)] = -1.0;
            r += 1;
        }
        let (m_lo, _) = crown_backward(&layers, &pre_bounds, &x_lo, &x_hi, &spec);
        let min_margin = m_lo.iter().copied().fold(f64::INFINITY, f64::min);
        resp["crown_min_margin"] = json!(min_margin);
        if min_margin > 0.0 {
            resp["status"] = json!("CERTIFIED_ROBUST");
            resp["certified"] = json!(true);
        } else {
            let pgd_steps = params["pgd_steps"].as_u64().unwrap_or(20).clamp(1, 200) as usize;
            if let Some((adv_x, adv_y)) = pgd_find_counterexample(&layers, &x_lo, &x_hi, true_label, pgd_steps) {
                resp["status"] = json!("REFUTED_ADVERSARIAL");
                resp["certified"] = json!(false);
                resp["counterexample"] = json!(adv_x);
                resp["counterexample_output"] = json!(adv_y);
            } else {
                resp["status"] = json!("UNVERIFIED");
                resp["certified"] = json!(null);
            }
        }
    }
    Ok(resp)
}

// ============================================================
// 2. Lipschitz Constant & Spectral Norm Robustness Radius
// ============================================================

fn op_lipschitz(params: &Value) -> MathResult<Value> {
    let layers = parse_layers(params)?;
    let mut global_lip = 1.0_f64;
    let mut stats = Vec::with_capacity(layers.len());
    for (idx, l) in layers.iter().enumerate() {
        let svd = l.w.clone().svd(false, false);
        let spectral = svd.singular_values.iter().copied().fold(0.0_f64, f64::max);
        let frob = l.w.norm();
        let l1 = (0..l.w.ncols()).map(|j| (0..l.w.nrows()).map(|i| l.w[(i, j)].abs()).sum::<f64>()).fold(0.0_f64, f64::max);
        let linf = (0..l.w.nrows()).map(|i| (0..l.w.ncols()).map(|j| l.w[(i, j)].abs()).sum::<f64>()).fold(0.0_f64, f64::max);
        global_lip *= spectral;
        stats.push(json!({
            "layer": idx,
            "activation": l.act,
            "spectral_norm": spectral,
            "frobenius_norm": frob,
            "l1_norm": l1,
            "linf_norm": linf,
        }));
    }

    let cert_radius = if let (Some(x0v), Some(tl)) = (params.get("x0"), params["true_label"].as_u64()) {
        let x0 = parse_vec(Some(x0v), "x0")?;
        let y = forward(&layers, &x0);
        let t = tl as usize;
        if t < y.len() && y.len() >= 2 {
            let best_other = y.iter().enumerate().filter(|&(i, _)| i != t).map(|(_, &v)| v).fold(f64::NEG_INFINITY, f64::max);
            let margin = y[t] - best_other;
            Some(json!({
                "margin": margin,
                "certified_l2_radius": (margin / (2.0_f64.sqrt() * global_lip.max(1e-12))).max(0.0),
            }))
        } else {
            None
        }
    } else {
        None
    };

    Ok(json!({
        "global_lipschitz_upper_bound": global_lip,
        "layers": stats,
        "robustness_certificate": cert_radius,
    }))
}

// ============================================================
// 3. Complete Exact ReLU MLP Verification via QF_LRA SMT
// ============================================================

fn rat_str(x: f64) -> String {
    float_to_rational(x)
        .map(|r| r.to_string())
        .unwrap_or_else(|| format!("{x}"))
}

fn linear_expr_str(coeffs: &[f64], vars: &[String], bias: f64) -> String {
    let mut parts = Vec::new();
    for (&c, v) in coeffs.iter().zip(vars.iter()) {
        if c.abs() > 1e-15 {
            parts.push(format!("({})*{}", rat_str(c), v));
        }
    }
    if bias.abs() > 1e-15 || parts.is_empty() {
        parts.push(format!("({})", rat_str(bias)));
    }
    parts.join(" + ")
}

fn op_exact_relu_smt(params: &Value) -> MathResult<Value> {
    let layers = parse_layers(params)?;
    let in_dim = layers[0].w.ncols();
    let out_dim = layers.last().unwrap().w.nrows();
    let (x_lo, x_hi) = parse_box(params, in_dim)?;
    let max_branches = params["max_branches"].as_u64().unwrap_or(1024).clamp(1, 8192) as usize;

    let pre_bounds = ibp_propagate(&layers, &x_lo, &x_hi);
    // Identify unstable ReLU neurons (hidden layers only)
    let mut unstable: Vec<(usize, usize)> = Vec::new();
    for (li, l) in layers.iter().enumerate() {
        if li + 1 == layers.len() || l.act != "relu" {
            continue;
        }
        let (ref pl, ref pu) = pre_bounds[li];
        for j in 0..pl.len() {
            if pl[j] < 0.0 && pu[j] > 0.0 {
                unstable.push((li, j));
            }
        }
    }

    let in_vars: Vec<String> = (0..in_dim).map(|j| format!("x_{j}")).collect();
    let mut base_constraints = Vec::new();
    for j in 0..in_dim {
        base_constraints.push(parse_smt_formula(&format!("{} >= {}", in_vars[j], rat_str(x_lo[j])))?);
        base_constraints.push(parse_smt_formula(&format!("{} <= {}", in_vars[j], rat_str(x_hi[j])))?);
    }

    // Encode linear layer equations recursively given a ReLU phase assignment:
    // phase: 1 => active (z >= 0, h = z), 0 => inactive (z <= 0, h = 0)
    let mut branch_count = 0usize;
    let mut budget_hit = false;

    #[allow(clippy::too_many_arguments)]
    fn search_phase(
        layers: &[Layer],
        pre_bounds: &[(Vec<f64>, Vec<f64>)],
        unstable: &[(usize, usize)],
        depth: usize,
        phases: &mut Vec<bool>,
        base_c: &[SmtFormula],
        in_vars: &[String],
        params: &Value,
        out_dim: usize,
        max_branches: usize,
        branch_count: &mut usize,
        budget_hit: &mut bool,
    ) -> MathResult<Option<Value>> {
        if *branch_count >= max_branches {
            *budget_hit = true;
            return Ok(None);
        }
        if depth < unstable.len() {
            // Branch on active then inactive
            for act_on in [true, false] {
                phases.push(act_on);
                if let Some(cex) = search_phase(
                    layers, pre_bounds, unstable, depth + 1, phases, base_c, in_vars, params, out_dim, max_branches, branch_count, budget_hit,
                )? {
                    phases.pop();
                    return Ok(Some(cex));
                }
                phases.pop();
                if *budget_hit {
                    return Ok(None);
                }
            }
            return Ok(None);
        }

        *branch_count += 1;
        let mut phase_map = std::collections::HashMap::new();
        for (&(li, j), &on) in unstable.iter().zip(phases.iter()) {
            phase_map.insert((li, j), on);
        }

        let mut formulas = base_c.to_vec();
        // Propagate symbolic affine form (coeffs on x_0..x_{d-1}, bias) directly through fixed ReLU phases!
        let in_d = in_vars.len();
        let mut cur_c: Vec<Vec<f64>> = (0..in_d).map(|i| { let mut r = vec![0.0; in_d]; r[i] = 1.0; r }).collect();
        let mut cur_b: Vec<f64> = vec![0.0; in_d];

        for (li, l) in layers.iter().enumerate() {
            let od = l.w.nrows();
            let id = l.w.ncols();
            let mut next_c = vec![vec![0.0; in_d]; od];
            let mut next_b = vec![0.0; od];
            for i in 0..od {
                let mut b = l.b[i];
                for j in 0..id {
                    let w = l.w[(i, j)];
                    b += w * cur_b[j];
                    for k in 0..in_d {
                        next_c[i][k] += w * cur_c[j][k];
                    }
                }
                next_b[i] = b;
            }
            if li + 1 < layers.len() && l.act == "relu" {
                let (ref pl, ref pu) = pre_bounds[li];
                for i in 0..od {
                    let on = if pl[i] >= 0.0 {
                        true
                    } else if pu[i] <= 0.0 {
                        false
                    } else {
                        let flag = *phase_map.get(&(li, i)).unwrap_or(&true);
                        let lhs = linear_expr_str(&next_c[i], in_vars, next_b[i]);
                        let rel = if flag { ">=" } else { "<=" };
                        formulas.push(parse_smt_formula(&format!("{lhs} {rel} 0"))?);
                        flag
                    };
                    if !on {
                        next_c[i].fill(0.0);
                        next_b[i] = 0.0;
                    }
                }
            }
            cur_c = next_c;
            cur_b = next_b;
        }

        // Add negated safety specification
        if let Some(tl) = params["true_label"].as_u64() {
            let t = tl as usize;
            let mut viols = Vec::new();
            for j in 0..out_dim {
                if j == t { continue; }
                let diff_c: Vec<f64> = (0..in_d).map(|k| cur_c[j][k] - cur_c[t][k]).collect();
                let diff_b = cur_b[j] - cur_b[t];
                let s = linear_expr_str(&diff_c, in_vars, diff_b);
                viols.push(parse_smt_formula(&format!("{s} >= 0"))?);
            }
            formulas.push(SmtFormula::Or(viols));
        } else {
            let idx = params["output_index"].as_u64().unwrap_or(0) as usize;
            let out_s = linear_expr_str(&cur_c[idx], in_vars, cur_b[idx]);
            let mut viols = Vec::new();
            if let Some(mn) = params["min_value"].as_f64() {
                viols.push(parse_smt_formula(&format!("{out_s} < {}", rat_str(mn)))?);
            }
            if let Some(mx) = params["max_value"].as_f64() {
                viols.push(parse_smt_formula(&format!("{out_s} > {}", rat_str(mx)))?);
            }
            if viols.is_empty() {
                return Err(MathError::Parse("Provide 'true_label' or ('output_index' + 'min_value'/'max_value').".into()));
            }
            formulas.push(SmtFormula::Or(viols));
        }

        let query = SmtFormula::And(formulas);
        match smt_check_sat(&query, &BTreeSet::new())? {
            LraOutcome::Sat(model) => {
                let cex_f64: Vec<f64> = in_vars
                    .iter()
                    .map(|vn| model.get(vn).and_then(ToPrimitive::to_f64).unwrap_or(0.0))
                    .collect();
                let out_y = forward(layers, &cex_f64);
                Ok(Some(json!({
                    "counterexample_exact": format_model(&model),
                    "counterexample": cex_f64,
                    "counterexample_output": out_y,
                })))
            }
            LraOutcome::Unsat { .. } => Ok(None),
        }
    }

    let mut phases = Vec::new();
    let cex = search_phase(
        &layers, &pre_bounds, &unstable, 0, &mut phases, &base_constraints, &in_vars, params, out_dim, max_branches, &mut branch_count, &mut budget_hit,
    )?;

    if let Some(c) = cex {
        return Ok(json!({
            "status": "UNSAFE_COUNTEREXAMPLE",
            "safe": false,
            "branches_checked": branch_count,
            "unstable_relus": unstable.len(),
            "counterexample": c["counterexample"],
            "counterexample_exact": c["counterexample_exact"],
            "counterexample_output": c["counterexample_output"],
        }));
    }
    if budget_hit {
        return Ok(json!({
            "status": "UNKNOWN",
            "safe": null,
            "reason": "branch_limit",
            "branches_checked": branch_count,
            "unstable_relus": unstable.len(),
        }));
    }
    Ok(json!({
        "status": "SAFE_PROVED",
        "safe": true,
        "branches_checked": branch_count,
        "unstable_relus": unstable.len(),
    }))
}

// ============================================================
// 4. Differential Privacy (Balle-Wang & RDP) & Group Fairness
// ============================================================

fn std_norm_cdf(z: f64) -> f64 {
    0.5 * (1.0 + erf_f64(z / std::f64::consts::SQRT_2))
}

fn balle_wang_delta(eps: f64, sigma: f64, sens: f64) -> f64 {
    let mu = sens / sigma;
    std_norm_cdf(0.5 * mu - eps / mu) - eps.exp() * std_norm_cdf(-0.5 * mu - eps / mu)
}

fn rdp_subsampled_gaussian(q: f64, sigma: f64, alpha: usize) -> f64 {
    if q <= 0.0 {
        return 0.0;
    }
    if q >= 1.0 {
        return (alpha as f64) / (2.0 * sigma * sigma);
    }
    // Exact Mironov (2019) integer-order upper bound in log domain
    let mut terms = Vec::with_capacity(alpha + 1);
    let log_comb = |n: usize, k: usize| -> f64 {
        let mut s = 0.0;
        for i in 1..=k { s += ((n - k + i) as f64).ln() - (i as f64).ln(); }
        s
    };
    for j in 0..=alpha {
        let log_t = log_comb(alpha, j)
            + (j as f64) * q.ln()
            + ((alpha - j) as f64) * (1.0 - q).ln()
            + if j >= 2 { ((j * (j - 1)) as f64) / (2.0 * sigma * sigma) } else { 0.0 };
        terms.push(log_t);
    }
    let mx = terms.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let lse = mx + terms.iter().map(|&t| (t - mx).exp()).sum::<f64>().ln();
    lse / ((alpha - 1) as f64)
}

fn op_fairness_privacy(op: &str, params: &Value) -> MathResult<Value> {
    let sub = params["sub_op"]
        .as_str()
        .map(str::to_lowercase)
        .unwrap_or_else(|| if op == "fairness" || params.get("groups").is_some() { "fairness".into() } else { "dp_accountant".into() });

    match sub.as_str() {
        "dp_accountant" => {
            let delta = params["delta"].as_f64().unwrap_or(1e-5).clamp(1e-15, 0.5);
            let sens = params["sensitivity"].as_f64().unwrap_or(1.0).max(1e-12);
            if let Some(steps) = params["steps"].as_u64() {
                let q = params["sampling_rate"].as_f64().unwrap_or(0.01);
                let sigma = params["noise_multiplier"].as_f64().unwrap_or(1.0).max(1e-6);
                let orders = [2usize, 3, 4, 5, 6, 8, 10, 12, 16, 20, 24, 32, 48, 64, 96, 128];
                let mut best_eps = f64::INFINITY;
                let mut best_alpha = 2usize;
                for &alpha in &orders {
                    let rdp_total = (steps as f64) * rdp_subsampled_gaussian(q, sigma, alpha);
                    let eps = rdp_total + (1.0 / delta).ln() / ((alpha - 1) as f64);
                    if eps < best_eps {
                        best_eps = eps;
                        best_alpha = alpha;
                    }
                }
                return Ok(json!({
                    "mechanism": "dp_sgd_rdp",
                    "steps": steps,
                    "sampling_rate": q,
                    "noise_multiplier": sigma,
                    "delta": delta,
                    "epsilon": best_eps,
                    "optimal_order_alpha": best_alpha,
                }));
            }
            let eps = params["epsilon"].as_f64().unwrap_or(1.0).max(1e-9);
            let laplace_scale = sens / eps;
            // Binary search exact Balle-Wang Gaussian sigma such that balle_wang_delta(eps, sigma, sens) <= delta
            let (mut lo, mut hi) = (1e-4_f64, 1000.0 * sens / eps.min(1.0));
            for _ in 0..80 {
                let mid = 0.5 * (lo + hi);
                if balle_wang_delta(eps, mid, sens) > delta { lo = mid; } else { hi = mid; }
            }
            let sigma_bw = 0.5 * (lo + hi);
            Ok(json!({
                "mechanism": "single_query_dp",
                "epsilon": eps,
                "delta": delta,
                "sensitivity": sens,
                "laplace_scale": laplace_scale,
                "gaussian_sigma_balle_wang": f64_to_json(sigma_bw),
            }))
        }
        "fairness" => {
            let groups = params["groups"].as_array().ok_or_else(|| MathError::Parse("Provide 'groups': [{ name, tp, fp, tn, fn }].".into()))?;
            if groups.len() < 2 {
                return Err(MathError::Dimension("Fairness audit requires at least 2 groups.".into()));
            }
            let mut per_group = Vec::with_capacity(groups.len());
            let mut srs = Vec::new();
            let mut tprs = Vec::new();
            let mut fprs = Vec::new();
            let mut ppvs = Vec::new();
            for g in groups {
                let name = g["name"].as_str().unwrap_or("group");
                let tp = g["tp"].as_f64().unwrap_or(0.0);
                let fp = g["fp"].as_f64().unwrap_or(0.0);
                let tn = g["tn"].as_f64().unwrap_or(0.0);
                let fn_ = g["fn"].as_f64().unwrap_or(0.0);
                let total = (tp + fp + tn + fn_).max(1e-12);
                let sr = (tp + fp) / total;
                let tpr = tp / (tp + fn_).max(1e-12);
                let fpr = fp / (fp + tn).max(1e-12);
                let ppv = tp / (tp + fp).max(1e-12);
                srs.push(sr);
                tprs.push(tpr);
                fprs.push(fpr);
                ppvs.push(ppv);
                per_group.push(json!({ "name": name, "selection_rate": sr, "tpr": tpr, "fpr": fpr, "ppv": ppv }));
            }
            let span = |xs: &[f64]| xs.iter().copied().fold(f64::NEG_INFINITY, f64::max) - xs.iter().copied().fold(f64::INFINITY, f64::min);
            let min_sr = srs.iter().copied().fold(f64::INFINITY, f64::min);
            let max_sr = srs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let di = if max_sr > 0.0 { min_sr / max_sr } else { 1.0 };
            let dp_gap = span(&srs);
            let eo_gap = span(&tprs);
            let fpr_gap = span(&fprs);
            let pp_gap = span(&ppvs);
            Ok(json!({
                "groups": per_group,
                "demographic_parity_gap": dp_gap,
                "equal_opportunity_gap": eo_gap,
                "equalized_odds_gap": eo_gap.max(fpr_gap),
                "predictive_parity_gap": pp_gap,
                "disparate_impact_ratio": di,
                "passes_80_percent_rule": di >= 0.8,
            }))
        }
        other => Err(MathError::Unsupported(format!("Unknown fairness_privacy_dp sub_op '{other}'."))),
    }
}
