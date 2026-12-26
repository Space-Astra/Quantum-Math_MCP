//! Information Theory & Game Theory Engine (Pure Rust).
//!
//! Operations:
//! - `entropy`: Shannon, max, normalized, perplexity, min-entropy, collision, and Rényi entropy
//! - `divergence`: KL(P||Q), KL(Q||P), Jensen-Shannon divergence/distance, cross-entropy, TV, Hellinger, Bhattacharyya
//! - `mutual_info`: Joint distribution marginals, H(X), H(Y), H(X,Y), H(X|Y), H(Y|X), I(X;Y), NMI, VI
//! - `channel_capacity`: Blahut-Arimoto discrete memoryless channel capacity & optimal input distribution
//! - `huffman_code`: Deterministic optimal prefix-free Huffman coding, redundancy, efficiency, optional encoding
//! - `zero_sum_game`: Pure saddle points & exact minimax mixed equilibrium via Two-Phase Simplex LP
//! - `nash_equilibrium`: Bimatrix games — pure Nash, IESDS elimination trace, exact BigRational mixed support enumeration
//! - `shapley_value`: Cooperative TU-game exact Shapley values, efficiency check, and Core membership audit

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap, HashMap};

use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use serde_json::{Value, json};

use crate::cas::simplify::solve_rat_linear_unique;
use crate::engines::linalg::json_to_rational;
use crate::engines::optimization::solve_lp;
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `game_information`.
pub fn dispatch_game_info(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "entropy" => op_entropy(params),
        "divergence" => op_divergence(params),
        "mutual_info" => op_mutual_info(params),
        "channel_capacity" => op_channel_capacity(params),
        "huffman_code" => op_huffman_code(params),
        "zero_sum_game" => op_zero_sum_game(params),
        "nash_equilibrium" => op_nash_equilibrium(params),
        "shapley_value" => op_shapley_value(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown game_information operation '{op}'. Supported: entropy, divergence, mutual_info, channel_capacity, huffman_code, zero_sum_game, nash_equilibrium, shapley_value."
        ))),
    }
}

fn parse_base(params: &Value) -> MathResult<f64> {
    let base = params["base"].as_f64().unwrap_or(2.0);
    if !base.is_finite() || base <= 0.0 || (base - 1.0).abs() < 1e-12 {
        return Err(MathError::Domain("Logarithm base must be positive and != 1.".into()));
    }
    Ok(base)
}

fn parse_prob_vec(v: &Value, label: &str) -> MathResult<Vec<f64>> {
    let arr = v
        .as_array()
        .ok_or_else(|| MathError::Parse(format!("Provide numeric probability array '{label}'.")))?;
    if arr.is_empty() {
        return Err(MathError::Dimension(format!("Array '{label}' cannot be empty.")));
    }
    let mut raw = Vec::with_capacity(arr.len());
    let mut sum = 0.0;
    for x in arr {
        let f = x
            .as_f64()
            .ok_or_else(|| MathError::Parse(format!("All entries in '{label}' must be numbers.")))?;
        if !f.is_finite() || f < 0.0 {
            return Err(MathError::Domain(format!("Probabilities in '{label}' must be finite and >= 0.")));
        }
        raw.push(f);
        sum += f;
    }
    if sum <= 0.0 {
        return Err(MathError::Domain(format!("Sum of weights in '{label}' must be > 0.")));
    }
    Ok(raw.into_iter().map(|x| x / sum).collect())
}

fn shannon(probs: &[f64], base: f64) -> f64 {
    let ln_b = base.ln();
    let mut h = 0.0;
    for &p in probs {
        if p > 0.0 {
            h -= p * (p.ln() / ln_b);
        }
    }
    if h.abs() < 1e-15 { 0.0 } else { h }
}

// ============================================================
// 1. Entropy
// ============================================================

fn op_entropy(params: &Value) -> MathResult<Value> {
    let probs = parse_prob_vec(
        params.get("probs").ok_or_else(|| MathError::Parse("Provide 'probs' array.".into()))?,
        "probs",
    )?;
    let base = parse_base(params)?;
    let ln_b = base.ln();
    let h = shannon(&probs, base);
    let h_max = (probs.len() as f64).ln() / ln_b;
    let p_max = probs.iter().copied().fold(0.0_f64, f64::max);
    let sum_sq: f64 = probs.iter().map(|p| p * p).sum();
    let h_min = -p_max.ln() / ln_b;
    let h_col = -sum_sq.ln() / ln_b;
    let mut out = json!({
        "base": base,
        "shannon_entropy": h,
        "max_entropy": h_max,
        "normalized_entropy": if h_max > 0.0 { h / h_max } else { 0.0 },
        "perplexity": base.powf(h),
        "min_entropy": if h_min.abs() < 1e-15 { 0.0 } else { h_min },
        "collision_entropy": if h_col.abs() < 1e-15 { 0.0 } else { h_col },
    });
    if let Some(alpha) = params["alpha"].as_f64() {
        if !alpha.is_finite() || alpha <= 0.0 || (alpha - 1.0).abs() < 1e-12 {
            return Err(MathError::Domain("Rényi alpha must be > 0 and != 1.".into()));
        }
        let s: f64 = probs.iter().filter(|&&p| p > 0.0).map(|p| p.powf(alpha)).sum();
        let h_alpha = s.ln() / ((1.0 - alpha) * ln_b);
        out["renyi_alpha"] = json!(alpha);
        out["renyi_entropy"] = json!(if h_alpha.abs() < 1e-15 { 0.0 } else { h_alpha });
    }
    Ok(out)
}

// ============================================================
// 2. Divergences
// ============================================================

fn kl_div(p: &[f64], q: &[f64], ln_b: f64) -> f64 {
    let mut acc = 0.0;
    for (&pi, &qi) in p.iter().zip(q.iter()) {
        if pi > 0.0 {
            if qi <= 0.0 {
                return f64::INFINITY;
            }
            acc += pi * (pi / qi).ln() / ln_b;
        }
    }
    if acc < 0.0 && acc > -1e-14 { 0.0 } else { acc }
}

fn op_divergence(params: &Value) -> MathResult<Value> {
    let p = parse_prob_vec(params.get("p").ok_or_else(|| MathError::Parse("Provide 'p'.".into()))?, "p")?;
    let q = parse_prob_vec(params.get("q").ok_or_else(|| MathError::Parse("Provide 'q'.".into()))?, "q")?;
    if p.len() != q.len() {
        return Err(MathError::Dimension("Distributions p and q must have equal length.".into()));
    }
    let base = parse_base(params)?;
    let ln_b = base.ln();
    let kl_pq = kl_div(&p, &q, ln_b);
    let kl_qp = kl_div(&q, &p, ln_b);
    let m: Vec<f64> = p.iter().zip(q.iter()).map(|(a, b)| 0.5 * (a + b)).collect();
    let js_div = 0.5 * kl_div(&p, &m, ln_b) + 0.5 * kl_div(&q, &m, ln_b);
    let cross_ent = shannon(&p, base) + kl_pq;
    let tv: f64 = 0.5 * p.iter().zip(q.iter()).map(|(a, b)| (a - b).abs()).sum::<f64>();
    let bc: f64 = p.iter().zip(q.iter()).map(|(a, b)| (a * b).sqrt()).sum();
    let hellinger = (1.0 - bc).max(0.0).sqrt();

    Ok(json!({
        "base": base,
        "kl_p_q": f64_to_json(kl_pq),
        "kl_q_p": f64_to_json(kl_qp),
        "js_divergence": f64_to_json(js_div),
        "js_distance": f64_to_json(js_div.max(0.0).sqrt()),
        "cross_entropy": f64_to_json(cross_ent),
        "total_variation": tv,
        "bhattacharyya_coeff": bc,
        "hellinger_distance": hellinger,
    }))
}

// ============================================================
// 3. Mutual Information on Joint Distribution P(X, Y)
// ============================================================

fn op_mutual_info(params: &Value) -> MathResult<Value> {
    let rows = params["joint"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'joint' 2D probability matrix.".into()))?;
    if rows.is_empty() {
        return Err(MathError::Dimension("Joint matrix cannot be empty.".into()));
    }
    let cols = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Joint rows must be arrays.".into()))?
        .len();
    if cols == 0 {
        return Err(MathError::Dimension("Joint matrix cannot have 0 columns.".into()));
    }
    let mut joint = Vec::with_capacity(rows.len());
    let mut total = 0.0;
    for r in rows {
        let ca = r.as_array().ok_or_else(|| MathError::Parse("Joint row must be array.".into()))?;
        if ca.len() != cols {
            return Err(MathError::Dimension("Ragged joint matrix.".into()));
        }
        let mut row = Vec::with_capacity(cols);
        for c in ca {
            let f = c.as_f64().ok_or_else(|| MathError::Parse("Joint entries must be numbers.".into()))?;
            if !f.is_finite() || f < 0.0 {
                return Err(MathError::Domain("Joint entries must be finite and >= 0.".into()));
            }
            row.push(f);
            total += f;
        }
        joint.push(row);
    }
    if total <= 0.0 {
        return Err(MathError::Domain("Joint distribution sum must be > 0.".into()));
    }
    for row in &mut joint {
        for cell in row {
            *cell /= total;
        }
    }

    let base = parse_base(params)?;
    let px: Vec<f64> = joint.iter().map(|r| r.iter().sum()).collect();
    let py: Vec<f64> = (0..cols).map(|j| joint.iter().map(|r| r[j]).sum()).collect();
    let flat: Vec<f64> = joint.iter().flat_map(|r| r.iter().copied()).collect();

    let hx = shannon(&px, base);
    let hy = shannon(&py, base);
    let hxy = shannon(&flat, base);
    let mi = (hx + hy - hxy).max(0.0);
    let nmi = if hx + hy > 0.0 { 2.0 * mi / (hx + hy) } else { 0.0 };

    Ok(json!({
        "base": base,
        "marginal_x": px,
        "marginal_y": py,
        "H_x": hx,
        "H_y": hy,
        "H_xy": hxy,
        "H_x_given_y": (hxy - hy).max(0.0),
        "H_y_given_x": (hxy - hx).max(0.0),
        "mutual_info": mi,
        "normalized_mi": nmi,
        "variation_of_information": (hxy - mi).max(0.0),
    }))
}

// ============================================================
// 4. Channel Capacity (Blahut-Arimoto)
// ============================================================

fn op_channel_capacity(params: &Value) -> MathResult<Value> {
    let rows = params["transition_matrix"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'transition_matrix' W[i][j] = P(Y=j|X=i).".into()))?;
    let m = rows.len();
    if m == 0 {
        return Err(MathError::Dimension("Transition matrix cannot be empty.".into()));
    }
    let n = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Rows must be arrays.".into()))?
        .len();
    if n == 0 {
        return Err(MathError::Dimension("Transition matrix must have >= 1 column.".into()));
    }
    let mut w = Vec::with_capacity(m);
    for r in rows {
        let ca = r.as_array().ok_or_else(|| MathError::Parse("Rows must be arrays.".into()))?;
        if ca.len() != n {
            return Err(MathError::Dimension("Ragged transition matrix.".into()));
        }
        let mut row: Vec<f64> = ca
            .iter()
            .map(|c| {
                let f = c.as_f64().ok_or_else(|| MathError::Parse("Channel entries must be numeric.".into()))?;
                if !f.is_finite() || f < 0.0 {
                    return Err(MathError::Domain("Channel probabilities must be finite and >= 0.".into()));
                }
                Ok(f)
            })
            .collect::<MathResult<_>>()?;
        let s: f64 = row.iter().sum();
        if s <= 0.0 {
            return Err(MathError::Domain("Each channel row must have positive sum.".into()));
        }
        for cell in &mut row {
            *cell /= s;
        }
        w.push(row);
    }

    let base = parse_base(params)?;
    let ln_b = base.ln();
    let tol = params["tolerance"].as_f64().unwrap_or(1e-10).max(1e-14);
    let max_iters = params["max_iters"].as_u64().unwrap_or(2000).clamp(1, 50_000) as usize;

    let mut p = vec![1.0 / (m as f64); m];
    let mut q = vec![0.0f64; n];
    let mut c = vec![0.0f64; m];
    let mut i_low = 0.0;
    let mut i_high = 0.0;
    let mut iters = 0usize;

    for it in 1..=max_iters {
        iters = it;
        for (j, qj) in q.iter_mut().enumerate() {
            *qj = (0..m).map(|i| p[i] * w[i][j]).sum();
        }
        for i in 0..m {
            let mut kl = 0.0;
            for j in 0..n {
                if w[i][j] > 0.0 && q[j] > 0.0 {
                    kl += w[i][j] * (w[i][j] / q[j]).ln();
                }
            }
            c[i] = kl.exp();
        }
        let sum_pc: f64 = p.iter().zip(c.iter()).map(|(pi, ci)| pi * ci).sum();
        let max_c = c.iter().copied().fold(0.0_f64, f64::max);
        i_low = sum_pc.ln() / ln_b;
        i_high = max_c.ln() / ln_b;
        if (i_high - i_low).abs() < tol {
            break;
        }
        for i in 0..m {
            p[i] = (p[i] * c[i]) / sum_pc;
        }
    }

    for (j, qj) in q.iter_mut().enumerate() {
        *qj = (0..m).map(|i| p[i] * w[i][j]).sum();
    }

    Ok(json!({
        "base": base,
        "capacity": i_low,
        "upper_bound": i_high,
        "duality_gap": (i_high - i_low).max(0.0),
        "iterations": iters,
        "optimal_input_distribution": p,
        "output_distribution": q,
    }))
}

// ============================================================
// 5. Optimal Huffman Coding
// ============================================================

#[derive(Debug)]
struct HuffNode {
    weight: f64,
    order_id: usize,
    symbol: Option<String>,
    left: Option<Box<HuffNode>>,
    right: Option<Box<HuffNode>>,
}

impl PartialEq for HuffNode {
    fn eq(&self, other: &Self) -> bool {
        self.weight == other.weight && self.order_id == other.order_id
    }
}
impl Eq for HuffNode {}
impl PartialOrd for HuffNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HuffNode {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap: reverse comparison
        other
            .weight
            .total_cmp(&self.weight)
            .then_with(|| other.order_id.cmp(&self.order_id))
    }
}

fn assign_codes(node: &HuffNode, prefix: &mut String, out: &mut BTreeMap<String, String>) {
    if let Some(ref sym) = node.symbol {
        out.insert(sym.clone(), if prefix.is_empty() { "0".into() } else { prefix.clone() });
        return;
    }
    if let Some(ref l) = node.left {
        prefix.push('0');
        assign_codes(l, prefix, out);
        prefix.pop();
    }
    if let Some(ref r) = node.right {
        prefix.push('1');
        assign_codes(r, prefix, out);
        prefix.pop();
    }
}

fn op_huffman_code(params: &Value) -> MathResult<Value> {
    let mut entries: Vec<(String, f64)> = Vec::new();
    match params.get("weights") {
        Some(Value::Object(map)) => {
            for (k, v) in map {
                let w = v.as_f64().ok_or_else(|| MathError::Parse("Weights must be numeric.".into()))?;
                if !w.is_finite() || w <= 0.0 {
                    return Err(MathError::Domain("Huffman weights must be finite and > 0.".into()));
                }
                entries.push((k.clone(), w));
            }
            entries.sort_by(|a, b| a.0.cmp(&b.0));
        }
        Some(Value::Array(arr)) => {
            for (i, item) in arr.iter().enumerate() {
                if let Some(pair) = item.as_array()
                    && pair.len() == 2
                {
                    let sym = pair[0].as_str().map(String::from).unwrap_or_else(|| pair[0].to_string());
                    let w = pair[1].as_f64().ok_or_else(|| MathError::Parse("Weights must be numeric.".into()))?;
                    if !w.is_finite() || w <= 0.0 {
                        return Err(MathError::Domain("Huffman weights must be finite and > 0.".into()));
                    }
                    entries.push((sym, w));
                } else if let Some(w) = item.as_f64() {
                    if !w.is_finite() || w <= 0.0 {
                        return Err(MathError::Domain("Huffman weights must be finite and > 0.".into()));
                    }
                    entries.push((format!("s{i}"), w));
                } else {
                    return Err(MathError::Parse("Invalid weights entry.".into()));
                }
            }
        }
        _ => return Err(MathError::Parse("Provide 'weights' as object or array.".into())),
    }
    if entries.is_empty() {
        return Err(MathError::Dimension("Weights cannot be empty.".into()));
    }

    let total: f64 = entries.iter().map(|e| e.1).sum();
    let probs: Vec<f64> = entries.iter().map(|e| e.1 / total).collect();

    let mut heap = BinaryHeap::new();
    let mut next_id = 0usize;
    for (sym, w) in &entries {
        heap.push(HuffNode {
            weight: *w / total,
            order_id: next_id,
            symbol: Some(sym.clone()),
            left: None,
            right: None,
        });
        next_id += 1;
    }

    while heap.len() > 1 {
        let a = heap.pop().unwrap();
        let b = heap.pop().unwrap();
        heap.push(HuffNode {
            weight: a.weight + b.weight,
            order_id: next_id,
            symbol: None,
            left: Some(Box::new(a)),
            right: Some(Box::new(b)),
        });
        next_id += 1;
    }
    let root = heap.pop().unwrap();
    let mut codes = BTreeMap::new();
    let mut prefix = String::new();
    assign_codes(&root, &mut prefix, &mut codes);

    let avg_len: f64 = entries
        .iter()
        .zip(probs.iter())
        .map(|((sym, _), &p)| p * (codes[sym].len() as f64))
        .sum();
    let h = shannon(&probs, 2.0);
    let mut out = json!({
        "codes": codes,
        "average_length": avg_len,
        "shannon_entropy": h,
        "redundancy": avg_len - h,
        "efficiency": if avg_len > 0.0 && h > 0.0 { h / avg_len } else { 1.0 },
    });

    if let Some(seq) = params.get("encode_symbols").and_then(Value::as_array) {
        let mut bits = String::new();
        for s in seq {
            let key = s.as_str().map(String::from).unwrap_or_else(|| s.to_string());
            let code = codes
                .get(&key)
                .ok_or_else(|| MathError::Parse(format!("Symbol '{key}' not in Huffman dictionary.")))?;
            bits.push_str(code);
        }
        out["encoded"] = json!(bits);
        out["encoded_bits"] = json!(bits.len());
    }
    Ok(out)
}

// ============================================================
// 6. Two-Player Zero-Sum Game (Minimax via LP)
// ============================================================

fn parse_f64_mat(v: &Value, label: &str) -> MathResult<Vec<Vec<f64>>> {
    let rows = v
        .as_array()
        .ok_or_else(|| MathError::Parse(format!("Provide 2D numeric matrix '{label}'.")))?;
    let m = rows.len();
    if m == 0 {
        return Err(MathError::Dimension(format!("Matrix '{label}' cannot be empty.")));
    }
    let n = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse(format!("Rows of '{label}' must be arrays.")))?
        .len();
    if n == 0 {
        return Err(MathError::Dimension(format!("Matrix '{label}' cannot have 0 columns.")));
    }
    let mut out = Vec::with_capacity(m);
    for r in rows {
        let ca = r.as_array().ok_or_else(|| MathError::Parse("Row must be array.".into()))?;
        if ca.len() != n {
            return Err(MathError::Dimension(format!("Ragged matrix '{label}'.")));
        }
        let row: Vec<f64> = ca
            .iter()
            .map(|c| c.as_f64().ok_or_else(|| MathError::Parse("Matrix entries must be numeric.".into())))
            .collect::<MathResult<_>>()?;
        out.push(row);
    }
    Ok(out)
}

fn op_zero_sum_game(params: &Value) -> MathResult<Value> {
    let a = parse_f64_mat(
        params.get("payoff_matrix").ok_or_else(|| MathError::Parse("Provide 'payoff_matrix'.".into()))?,
        "payoff_matrix",
    )?;
    let m = a.len();
    let n = a[0].len();

    let row_mins: Vec<f64> = a
        .iter()
        .map(|r| r.iter().copied().fold(f64::INFINITY, f64::min))
        .collect();
    let col_maxs: Vec<f64> = (0..n)
        .map(|j| a.iter().map(|r| r[j]).fold(f64::NEG_INFINITY, f64::max))
        .collect();
    let maximin = row_mins.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let minimax = col_maxs.iter().copied().fold(f64::INFINITY, f64::min);

    let mut saddle_points = Vec::new();
    for (i, &rmin) in row_mins.iter().enumerate() {
        for (j, &cmax) in col_maxs.iter().enumerate() {
            if (a[i][j] - rmin).abs() < 1e-11 && (a[i][j] - cmax).abs() < 1e-11 {
                saddle_points.push(json!([i, j]));
            }
        }
    }

    if !saddle_points.is_empty() && (maximin - minimax).abs() < 1e-10 {
        let i0 = saddle_points[0][0].as_u64().unwrap() as usize;
        let j0 = saddle_points[0][1].as_u64().unwrap() as usize;
        let mut p = vec![0.0; m];
        let mut q = vec![0.0; n];
        p[i0] = 1.0;
        q[j0] = 1.0;
        return Ok(json!({
            "value": maximin,
            "is_pure": true,
            "saddle_points": saddle_points,
            "row_strategy": p,
            "col_strategy": q,
            "maximin": maximin,
            "minimax": minimax,
        }));
    }

    // Shift payoffs so M = A + s >= 1.0
    let min_val = a
        .iter()
        .flat_map(|r| r.iter().copied())
        .fold(f64::INFINITY, f64::min);
    let shift = if min_val <= 0.0 { 1.0 - min_val } else { 1.0 };

    // Row LP: minimize sum y_i s.t. -M^T y <= -1, y >= 0
    let c_row = vec![1.0; m];
    let a_ub_row: Vec<Vec<f64>> = (0..n)
        .map(|j| (0..m).map(|i| -(a[i][j] + shift)).collect())
        .collect();
    let b_ub_row = vec![-1.0; n];
    let (y_sol, y_sum) = solve_lp(&c_row, &a_ub_row, &b_ub_row, &[], &[], false)?;
    let v_shifted = 1.0 / y_sum;
    let p_strat: Vec<f64> = y_sol.into_iter().map(|yi| (yi * v_shifted).max(0.0)).collect();

    // Col LP: maximize sum z_j s.t. M z <= 1, z >= 0
    let c_col = vec![1.0; n];
    let a_ub_col: Vec<Vec<f64>> = (0..m)
        .map(|i| (0..n).map(|j| a[i][j] + shift).collect())
        .collect();
    let b_ub_col = vec![1.0; m];
    let (z_sol, z_sum) = solve_lp(&c_col, &a_ub_col, &b_ub_col, &[], &[], true)?;
    let v_shifted_c = 1.0 / z_sum;
    let q_strat: Vec<f64> = z_sol.into_iter().map(|zj| (zj * v_shifted_c).max(0.0)).collect();

    let clean = |v: f64| if v.abs() < 1e-12 { 0.0 } else { v };
    Ok(json!({
        "value": clean(v_shifted - shift),
        "is_pure": false,
        "saddle_points": saddle_points,
        "row_strategy": p_strat.into_iter().map(clean).collect::<Vec<_>>(),
        "col_strategy": q_strat.into_iter().map(clean).collect::<Vec<_>>(),
        "maximin": maximin,
        "minimax": minimax,
    }))
}

// ============================================================
// 7. Bimatrix Nash Equilibrium (Pure + IESDS + Exact Mixed Support Enum)
// ============================================================

fn parse_rat_mat_local(v: &Value, label: &str) -> MathResult<Vec<Vec<BigRational>>> {
    let rows = v
        .as_array()
        .ok_or_else(|| MathError::Parse(format!("Provide 2D matrix '{label}'.")))?;
    let m = rows.len();
    if m == 0 || m > 8 {
        return Err(MathError::Dimension(format!("Matrix '{label}' row count ({m}) must be in 1..=8.")));
    }
    let n = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Row must be array.".into()))?
        .len();
    if n == 0 || n > 8 {
        return Err(MathError::Dimension(format!("Matrix '{label}' column count ({n}) must be in 1..=8.")));
    }
    let mut out = Vec::with_capacity(m);
    for r in rows {
        let ca = r.as_array().ok_or_else(|| MathError::Parse("Row must be array.".into()))?;
        if ca.len() != n {
            return Err(MathError::Dimension(format!("Ragged matrix '{label}'.")));
        }
        out.push(ca.iter().map(json_to_rational).collect::<MathResult<_>>()?);
    }
    Ok(out)
}

fn combinations(n: usize, k: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut cur = Vec::with_capacity(k);
    fn dfs(start: usize, n: usize, k: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in start..=(n - (k - cur.len())) {
            cur.push(i);
            dfs(i + 1, n, k, cur, out);
            cur.pop();
        }
    }
    if k <= n {
        dfs(0, n, k, &mut cur, &mut out);
    }
    out
}

fn op_nash_equilibrium(params: &Value) -> MathResult<Value> {
    let a = parse_rat_mat_local(
        params.get("payoff_a").ok_or_else(|| MathError::Parse("Provide 'payoff_a'.".into()))?,
        "payoff_a",
    )?;
    let b = parse_rat_mat_local(
        params.get("payoff_b").ok_or_else(|| MathError::Parse("Provide 'payoff_b'.".into()))?,
        "payoff_b",
    )?;
    let m = a.len();
    let n = a[0].len();
    if b.len() != m || b[0].len() != n {
        return Err(MathError::Dimension("payoff_a and payoff_b must have identical dimensions.".into()));
    }

    // 1. Pure-strategy Nash equilibria
    let mut pure_eq = Vec::new();
    for i in 0..m {
        for j in 0..n {
            let best_row = (0..m).all(|i2| a[i][j] >= a[i2][j]);
            let best_col = (0..n).all(|j2| b[i][j] >= b[i][j2]);
            if best_row && best_col {
                pure_eq.push(json!({
                    "row_action": i,
                    "col_action": j,
                    "payoff_a": a[i][j].to_string(),
                    "payoff_b": b[i][j].to_string(),
                }));
            }
        }
    }

    // 2. Iterated Elimination of Strictly Dominated Strategies (IESDS)
    let mut alive_r: Vec<usize> = (0..m).collect();
    let mut alive_c: Vec<usize> = (0..n).collect();
    let mut iesds_trace = Vec::new();
    loop {
        let mut changed = false;
        let mut drop_r = None;
        for &r1 in &alive_r {
            if alive_r.iter().any(|&r2| r2 != r1 && alive_c.iter().all(|&c| a[r2][c] > a[r1][c])) {
                drop_r = Some(r1);
                break;
            }
        }
        if let Some(r) = drop_r {
            alive_r.retain(|&x| x != r);
            iesds_trace.push(format!("Eliminated strictly dominated row strategy {r}"));
            changed = true;
        }
        let mut drop_c = None;
        for &c1 in &alive_c {
            if alive_c.iter().any(|&c2| c2 != c1 && alive_r.iter().all(|&r| b[r][c2] > b[r][c1])) {
                drop_c = Some(c1);
                break;
            }
        }
        if let Some(c) = drop_c {
            alive_c.retain(|&x| x != c);
            iesds_trace.push(format!("Eliminated strictly dominated column strategy {c}"));
            changed = true;
        }
        if !changed {
            break;
        }
    }

    // 3. Exact Rational Support Enumeration for mixed equilibria (|S1| == |S2| >= 2)
    let mut mixed_eq = Vec::new();
    let max_k = m.min(n);
    for k in 2..=max_k {
        for s1 in combinations(m, k) {
            for s2 in combinations(n, k) {
                // Solve for q (len k) and v1: sum_{j in S2} A[i,j] q_j - v1 = 0 for i in S1, sum q_j = 1
                let mut aug1 = vec![vec![BigRational::zero(); k + 2]; k + 1];
                for (row_idx, &i) in s1.iter().enumerate() {
                    for (col_idx, &j) in s2.iter().enumerate() {
                        aug1[row_idx][col_idx] = a[i][j].clone();
                    }
                    aug1[row_idx][k] = -BigRational::one();
                }
                for cell in &mut aug1[k][..k] {
                    *cell = BigRational::one();
                }
                aug1[k][k + 1] = BigRational::one();
                let Ok(sol1) = solve_rat_linear_unique(&mut aug1) else {
                    continue;
                };
                if !sol1[..k].iter().all(Signed::is_positive) {
                    continue;
                }
                let v1 = &sol1[k];
                let mut q_full = vec![BigRational::zero(); n];
                for (&j, qv) in s2.iter().zip(sol1[..k].iter()) {
                    q_full[j] = qv.clone();
                }
                // Best-response condition for row player: (A q)_i <= v1 for all i
                let row_ok = (0..m).all(|i| {
                    let eu: BigRational = (0..n)
                        .fold(BigRational::zero(), |acc, j| acc + &a[i][j] * &q_full[j]);
                    eu <= *v1
                });
                if !row_ok {
                    continue;
                }

                // Symmetrically solve for p (len k) and v2: sum_{i in S1} B[i,j] p_i - v2 = 0 for j in S2, sum p_i = 1
                let mut aug2 = vec![vec![BigRational::zero(); k + 2]; k + 1];
                for (row_idx, &j) in s2.iter().enumerate() {
                    for (col_idx, &i) in s1.iter().enumerate() {
                        aug2[row_idx][col_idx] = b[i][j].clone();
                    }
                    aug2[row_idx][k] = -BigRational::one();
                }
                for cell in &mut aug2[k][..k] {
                    *cell = BigRational::one();
                }
                aug2[k][k + 1] = BigRational::one();
                let Ok(sol2) = solve_rat_linear_unique(&mut aug2) else {
                    continue;
                };
                if !sol2[..k].iter().all(Signed::is_positive) {
                    continue;
                }
                let v2 = &sol2[k];
                let mut p_full = vec![BigRational::zero(); m];
                for (&i, pv) in s1.iter().zip(sol2[..k].iter()) {
                    p_full[i] = pv.clone();
                }
                let col_ok = (0..n).all(|j| {
                    let eu: BigRational = (0..m)
                        .fold(BigRational::zero(), |acc, i| acc + &p_full[i] * &b[i][j]);
                    eu <= *v2
                });
                if !col_ok {
                    continue;
                }

                mixed_eq.push(json!({
                    "support_row": s1,
                    "support_col": s2,
                    "row_strategy_exact": p_full.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    "row_strategy": p_full.iter().map(|r| r.to_f64().unwrap_or(0.0)).collect::<Vec<_>>(),
                    "col_strategy_exact": q_full.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    "col_strategy": q_full.iter().map(|r| r.to_f64().unwrap_or(0.0)).collect::<Vec<_>>(),
                    "payoff_a_exact": v1.to_string(),
                    "payoff_a": v1.to_f64().unwrap_or(0.0),
                    "payoff_b_exact": v2.to_string(),
                    "payoff_b": v2.to_f64().unwrap_or(0.0),
                }));
            }
        }
    }

    Ok(json!({
        "pure_equilibria": pure_eq,
        "mixed_equilibria": mixed_eq,
        "iesds": {
            "surviving_rows": alive_r,
            "surviving_cols": alive_c,
            "trace": iesds_trace,
        },
    }))
}

// ============================================================
// 8. Cooperative Game Theory — Exact Shapley Value & Core Check
// ============================================================

fn op_shapley_value(params: &Value) -> MathResult<Value> {
    let players: Vec<String> = params["players"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'players' string array.".into()))?
        .iter()
        .map(|v| v.as_str().map(String::from).ok_or_else(|| MathError::Parse("Player names must be strings.".into())))
        .collect::<MathResult<_>>()?;
    let n = players.len();
    if n == 0 || n > 12 {
        return Err(MathError::Dimension(format!("Player count ({n}) must be in 1..=12.")));
    }
    let idx_map: HashMap<&str, usize> = players.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
    let v_obj = params["characteristic_fn"]
        .as_object()
        .ok_or_else(|| MathError::Parse("Provide 'characteristic_fn' object mapping 'A,B' -> value.".into()))?;

    let mut val = vec![0.0f64; 1 << n];
    for (k, v) in v_obj {
        let f = v.as_f64().ok_or_else(|| MathError::Parse("Coalition values must be numeric.".into()))?;
        let trimmed = k.trim();
        let mut mask = 0usize;
        if !trimmed.is_empty() {
            for part in trimmed.split(',') {
                let p = part.trim();
                if p.is_empty() {
                    continue;
                }
                let &idx = idx_map
                    .get(p)
                    .ok_or_else(|| MathError::Parse(format!("Unknown player '{p}' in coalition '{k}'.")))?;
                mask |= 1 << idx;
            }
        }
        val[mask] = f;
    }

    let mut fact = vec![1.0f64; n + 1];
    for k in 1..=n {
        fact[k] = fact[k - 1] * (k as f64);
    }

    let mut shapley = vec![0.0f64; n];
    let full_mask = (1usize << n) - 1;
    for (i, phi) in shapley.iter_mut().enumerate() {
        let bit = 1usize << i;
        let mut sum = 0.0;
        for s in 0..=full_mask {
            if s & bit != 0 {
                continue;
            }
            let sz = s.count_ones() as usize;
            let coeff = fact[sz] * fact[n - sz - 1] / fact[n];
            sum += coeff * (val[s | bit] - val[s]);
        }
        *phi = sum;
    }

    let phi_map: BTreeMap<String, f64> = players
        .iter()
        .cloned()
        .zip(shapley.iter().copied())
        .collect();
    let total_phi: f64 = shapley.iter().sum();
    let grand = val[full_mask];

    let mut core_violation: Option<Value> = None;
    for (s, &vs) in val.iter().enumerate().take(full_mask + 1).skip(1) {
        let coal_sum: f64 = (0..n)
            .filter(|&i| (s >> i) & 1 == 1)
            .map(|i| shapley[i])
            .sum();
        if coal_sum + 1e-9 < vs {
            let members: Vec<&str> = (0..n)
                .filter(|&i| (s >> i) & 1 == 1)
                .map(|i| players[i].as_str())
                .collect();
            core_violation = Some(json!({
                "coalition": members,
                "shapley_sum": coal_sum,
                "coalition_value": vs,
            }));
            break;
        }
    }

    Ok(json!({
        "players": players,
        "shapley_values": phi_map,
        "grand_coalition_value": grand,
        "sum_of_shapley": total_phi,
        "efficiency_ok": (total_phi - grand).abs() < 1e-9,
        "in_core": core_violation.is_none(),
        "core_violation": core_violation,
    }))
}
