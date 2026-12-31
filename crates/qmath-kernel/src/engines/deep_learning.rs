//! Deep Learning, Transformer & LLM Mathematics Engine (Pure Rust).
//!
//! Operations:
//! - `attention_transformer`: Scaled Dot-Product / Multi-Head Attention with causal mask,
//!   temperature, attention entropy, analytical backward (`dQ, dK, dV`), and exact RoPE embedding.
//! - `activations_norms_losses`: `relu`, `leaky_relu`, `gelu` (exact erf + tanh), `silu`, `swiglu`,
//!   `sigmoid`, `tanh`, `softplus`, `softmax` (+ Jacobian), `log_softmax`; `layernorm`/`rmsnorm`/`batchnorm`
//!   (+ analytical `dx`); `cross_entropy`, `kl_loss`, `mse`, `huber`, `focal`, `infonce`, `dpo_loss`.
//! - `llm_scaling_memory`: Exact Transformer/GQA/SwiGLU/MoE param count, FLOPs, GPU-hours, VRAM & KV-cache;
//!   Hoffmann/Chinchilla scaling law (loss & compute-optimal N*/D*); LoRA/QLoRA parameter & memory analysis.
//! - `autograd_verify`: Symbolic gradient & Hessian check against central finite differences, curvature
//!   classification, condition number, and multi-step SGD/Momentum/Adam/AdamW/Lion trajectory simulation.
//! - `quantization_numerics`: `int8_sym`, `int8_asym`, `int4_group`, `bf16`, `fp16`, `fp8_e4m3`,
//!   `fp8_e5m2` simulation with exact SQNR (dB), MSE, MAE, max abs error, and clipping ratio.

use std::collections::HashMap;
use std::f64::consts::PI;

use nalgebra::DMatrix;
use serde_json::{Value, json};

use crate::cas::calculus::differentiate;
use crate::cas::format::to_pretty;
use crate::cas::parser::parse_expr;
use crate::cas::simplify::simplify;
use crate::engines::linalg::parse_f64_matrix;
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `deep_learning_math`.
pub fn dispatch_deep_learning(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "attention_transformer" | "attention" | "rope" => {
            let sub = params["sub_op"]
                .as_str()
                .map(str::to_lowercase)
                .unwrap_or_else(|| if op.eq_ignore_ascii_case("rope") { "rope".into() } else { "attention".into() });
            match sub.as_str() {
                "rope" => op_rope(params),
                _ => op_attention(params),
            }
        }
        "activations_norms_losses" | "activation" | "norm" | "loss" => {
            let sub = params["sub_op"]
                .as_str()
                .map(str::to_lowercase)
                .unwrap_or_else(|| op.to_lowercase());
            match sub.as_str() {
                "activation" | "activations" => op_activation(params),
                "norm" | "norms" | "layernorm" | "rmsnorm" | "batchnorm" => op_norm(params),
                "loss" | "losses" => op_loss(params),
                _ => {
                    if params.get("activation").is_some() {
                        op_activation(params)
                    } else if params.get("norm").is_some() {
                        op_norm(params)
                    } else if params.get("loss").is_some() {
                        op_loss(params)
                    } else {
                        Err(MathError::Parse("Specify sub_op: 'activation', 'norm', or 'loss'.".into()))
                    }
                }
            }
        }
        "llm_scaling_memory" | "chinchilla" | "lora" => {
            let sub = params["sub_op"]
                .as_str()
                .map(str::to_lowercase)
                .unwrap_or_else(|| match op.to_lowercase().as_str() {
                    "chinchilla" => "chinchilla".into(),
                    "lora" => "lora".into(),
                    _ => "architecture".into(),
                });
            match sub.as_str() {
                "chinchilla" => op_chinchilla(params),
                "lora" => op_lora(params),
                _ => op_llm_architecture(params),
            }
        }
        "autograd_verify" | "gradcheck" => op_autograd_verify(params),
        "quantization_numerics" | "quantize" => op_quantize(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown deep_learning_math operation '{op}'. Supported: attention_transformer, activations_norms_losses, llm_scaling_memory, autograd_verify, quantization_numerics."
        ))),
    }
}

fn parse_vec(v: Option<&Value>, label: &str) -> MathResult<Vec<f64>> {
    let arr = v
        .and_then(Value::as_array)
        .ok_or_else(|| MathError::Parse(format!("Provide numeric array '{label}'.")))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let x = item
            .as_f64()
            .ok_or_else(|| MathError::Parse(format!("Element of '{label}' must be a number.")))?;
        if !x.is_finite() {
            return Err(MathError::Domain(format!("Non-finite value in '{label}'.")));
        }
        out.push(x);
    }
    Ok(out)
}

fn mat_to_json(m: &DMatrix<f64>) -> Vec<Vec<Value>> {
    (0..m.nrows())
        .map(|i| (0..m.ncols()).map(|j| f64_to_json(m[(i, j)])).collect())
        .collect()
}

/// Abramowitz-Stegun 7.1.26 error function approximation (max |err| < 1.5e-7).
pub fn erf_f64(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * ax);
    let y = 1.0
        - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t
            + 0.254_829_592)
            * t
            * (-ax * ax).exp();
    sign * y
}

/// Stable softmax over a 1D slice.
pub fn softmax_slice(x: &[f64]) -> Vec<f64> {
    if x.is_empty() {
        return vec![];
    }
    let mx = x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let exps: Vec<f64> = x.iter().map(|&v| (v - mx).exp()).collect();
    let sum: f64 = exps.iter().sum();
    exps.into_iter().map(|e| e / sum).collect()
}

pub fn gelu_exact(x: f64) -> f64 {
    0.5 * x * (1.0 + erf_f64(x / std::f64::consts::SQRT_2))
}

pub fn silu_val(x: f64) -> f64 {
    x / (1.0 + (-x).exp())
}

// ============================================================
// 1. Attention & RoPE
// ============================================================

type AttnGrads = (DMatrix<f64>, DMatrix<f64>, DMatrix<f64>);
type AttnOutput = (DMatrix<f64>, DMatrix<f64>, Vec<f64>, Option<AttnGrads>);

fn single_head_attention(
    q: &DMatrix<f64>,
    k: &DMatrix<f64>,
    v: &DMatrix<f64>,
    causal: bool,
    temperature: f64,
    d_out: Option<&DMatrix<f64>>,
) -> AttnOutput {
    let sq = q.nrows();
    let dk = q.ncols();
    let sk = k.nrows();
    let dv = v.ncols();
    let scale = 1.0 / ((dk as f64).sqrt() * temperature);

    let mut scores = q * k.transpose() * scale;
    if causal {
        for i in 0..sq {
            for j in 0..sk {
                if j > i {
                    scores[(i, j)] = f64::NEG_INFINITY;
                }
            }
        }
    }

    let mut attn = DMatrix::<f64>::zeros(sq, sk);
    let mut entropies = Vec::with_capacity(sq);
    for i in 0..sq {
        let row: Vec<f64> = (0..sk).map(|j| scores[(i, j)]).collect();
        let probs = softmax_slice(&row);
        let mut h = 0.0;
        for (j, &p) in probs.iter().enumerate() {
            attn[(i, j)] = p;
            if p > 1e-30 {
                h -= p * p.ln();
            }
        }
        entropies.push(h);
    }

    let out = &attn * v;

    let grads = d_out.map(|dout| {
        let dv_grad = attn.transpose() * dout;
        let dp = dout * v.transpose();
        let mut ds = DMatrix::<f64>::zeros(sq, sk);
        for i in 0..sq {
            let dot: f64 = (0..sk).map(|j| dp[(i, j)] * attn[(i, j)]).sum();
            for j in 0..sk {
                ds[(i, j)] = attn[(i, j)] * (dp[(i, j)] - dot) * scale;
            }
        }
        let dq = &ds * k;
        let dk_grad = ds.transpose() * q;
        let _ = dv;
        (dq, dk_grad, dv_grad)
    });

    (out, attn, entropies, grads)
}

fn op_attention(params: &Value) -> MathResult<Value> {
    let q = parse_f64_matrix(params.get("q").ok_or_else(|| MathError::Parse("Provide matrix 'q' (seq_q x d_model).".into()))?)?;
    let k = parse_f64_matrix(params.get("k").ok_or_else(|| MathError::Parse("Provide matrix 'k' (seq_k x d_model).".into()))?)?;
    let v = parse_f64_matrix(params.get("v").ok_or_else(|| MathError::Parse("Provide matrix 'v' (seq_k x d_v).".into()))?)?;
    if q.ncols() != k.ncols() || k.nrows() != v.nrows() {
        return Err(MathError::Dimension("Require q.cols == k.cols and k.rows == v.rows.".into()));
    }
    let causal = params["causal_mask"].as_bool().unwrap_or(false);
    let temperature = params["temperature"].as_f64().unwrap_or(1.0);
    if temperature <= 0.0 || !temperature.is_finite() {
        return Err(MathError::Domain("temperature must be finite and > 0.".into()));
    }
    let num_heads = params["num_heads"].as_u64().unwrap_or(1) as usize;
    if num_heads == 0 || !q.ncols().is_multiple_of(num_heads) || !v.ncols().is_multiple_of(num_heads) {
        return Err(MathError::Dimension("d_model and d_v must be divisible by num_heads.".into()));
    }
    let d_out = match params.get("d_out") {
        Some(dv) => {
            let m = parse_f64_matrix(dv)?;
            if m.nrows() != q.nrows() || m.ncols() != v.ncols() {
                return Err(MathError::Dimension("d_out shape must equal (seq_q x d_v).".into()));
            }
            Some(m)
        }
        None => None,
    };

    if num_heads == 1 {
        let (out, attn, ent, grads) = single_head_attention(&q, &k, &v, causal, temperature, d_out.as_ref());
        let mut resp = json!({
            "num_heads": 1,
            "causal_mask": causal,
            "temperature": temperature,
            "output": mat_to_json(&out),
            "attention_weights": mat_to_json(&attn),
            "attention_entropy_nats": ent,
        });
        if let Some((dq, dk, dv)) = grads {
            resp["grad_q"] = json!(mat_to_json(&dq));
            resp["grad_k"] = json!(mat_to_json(&dk));
            resp["grad_v"] = json!(mat_to_json(&dv));
        }
        return Ok(resp);
    }

    let dk = q.ncols() / num_heads;
    let dv_h = v.ncols() / num_heads;
    let mut out_full = DMatrix::<f64>::zeros(q.nrows(), v.ncols());
    let mut dq_full = d_out.as_ref().map(|_| DMatrix::<f64>::zeros(q.nrows(), q.ncols()));
    let mut dk_full = d_out.as_ref().map(|_| DMatrix::<f64>::zeros(k.nrows(), k.ncols()));
    let mut dv_full = d_out.as_ref().map(|_| DMatrix::<f64>::zeros(v.nrows(), v.ncols()));
    let mut head_weights = Vec::with_capacity(num_heads);
    let mut head_entropies = Vec::with_capacity(num_heads);

    for h in 0..num_heads {
        let qh = q.columns(h * dk, dk).into_owned();
        let kh = k.columns(h * dk, dk).into_owned();
        let vh = v.columns(h * dv_h, dv_h).into_owned();
        let doh = d_out.as_ref().map(|m| m.columns(h * dv_h, dv_h).into_owned());
        let (oh, ah, eh, gh) = single_head_attention(&qh, &kh, &vh, causal, temperature, doh.as_ref());
        out_full.columns_mut(h * dv_h, dv_h).copy_from(&oh);
        head_weights.push(mat_to_json(&ah));
        head_entropies.push(eh);
        if let Some((dqh, dkh, dvh)) = gh {
            dq_full.as_mut().unwrap().columns_mut(h * dk, dk).copy_from(&dqh);
            dk_full.as_mut().unwrap().columns_mut(h * dk, dk).copy_from(&dkh);
            dv_full.as_mut().unwrap().columns_mut(h * dv_h, dv_h).copy_from(&dvh);
        }
    }

    let mut resp = json!({
        "num_heads": num_heads,
        "head_dim": dk,
        "causal_mask": causal,
        "temperature": temperature,
        "output": mat_to_json(&out_full),
        "head_attention_weights": head_weights,
        "head_entropy_nats": head_entropies,
    });
    if let (Some(dq), Some(dkm), Some(dvm)) = (dq_full, dk_full, dv_full) {
        resp["grad_q"] = json!(mat_to_json(&dq));
        resp["grad_k"] = json!(mat_to_json(&dkm));
        resp["grad_v"] = json!(mat_to_json(&dvm));
    }
    Ok(resp)
}

fn rope_rotate_row(x: &[f64], pos: f64, base: f64, scale: f64) -> MathResult<(Vec<f64>, Vec<f64>)> {
    let d = x.len();
    if d == 0 || !d.is_multiple_of(2) {
        return Err(MathError::Dimension("RoPE requires non-empty even head dimension.".into()));
    }
    let mut out = vec![0.0; d];
    let mut freqs = Vec::with_capacity(d / 2);
    let eff_pos = pos / scale;
    for i in 0..(d / 2) {
        let theta = base.powf(-2.0 * (i as f64) / (d as f64));
        let angle = eff_pos * theta;
        let (s, c) = angle.sin_cos();
        let x0 = x[2 * i];
        let x1 = x[2 * i + 1];
        out[2 * i] = x0 * c - x1 * s;
        out[2 * i + 1] = x0 * s + x1 * c;
        freqs.push(theta);
    }
    Ok((out, freqs))
}

fn op_rope(params: &Value) -> MathResult<Value> {
    let pos = params["position"].as_f64().unwrap_or(0.0);
    let base = params["base"].as_f64().unwrap_or(10_000.0);
    let scale = params["scale"].as_f64().unwrap_or(1.0);
    if base <= 0.0 || scale <= 0.0 {
        return Err(MathError::Domain("RoPE base and scale must be > 0.".into()));
    }
    let x_val = params.get("x").ok_or_else(|| MathError::Parse("Provide vector or matrix 'x'.".into()))?;
    if x_val.as_array().and_then(|a| a.first()).is_some_and(Value::is_array) {
        let m = parse_f64_matrix(x_val)?;
        let mut rotated = Vec::with_capacity(m.nrows());
        let mut freqs = vec![];
        for i in 0..m.nrows() {
            let row: Vec<f64> = (0..m.ncols()).map(|j| m[(i, j)]).collect();
            let (rot, f) = rope_rotate_row(&row, pos + (i as f64), base, scale)?;
            freqs = f;
            rotated.push(rot);
        }
        return Ok(json!({
            "position_start": pos,
            "base": base,
            "scale": scale,
            "frequencies": freqs,
            "rotated": rotated,
        }));
    }
    let x = parse_vec(Some(x_val), "x")?;
    let norm_before: f64 = x.iter().map(|v| v * v).sum::<f64>().sqrt();
    let (rot, freqs) = rope_rotate_row(&x, pos, base, scale)?;
    let norm_after: f64 = rot.iter().map(|v| v * v).sum::<f64>().sqrt();
    Ok(json!({
        "position": pos,
        "base": base,
        "scale": scale,
        "frequencies": freqs,
        "rotated": rot,
        "norm_before": norm_before,
        "norm_after": norm_after,
        "norm_error": (norm_after - norm_before).abs(),
    }))
}

// ============================================================
// 2. Activations, Norms & Losses
// ============================================================

fn op_activation(params: &Value) -> MathResult<Value> {
    let kind = params["activation"]
        .as_str()
        .or_else(|| params["fn_name"].as_str())
        .unwrap_or("gelu")
        .to_lowercase();
    let x = parse_vec(params.get("x").or_else(|| params.get("values")), "x")?;
    if x.is_empty() {
        return Err(MathError::Dimension("Input 'x' cannot be empty.".into()));
    }
    let alpha = params["alpha"].as_f64().unwrap_or(0.01);

    match kind.as_str() {
        "relu" => Ok(json!({
            "activation": "relu",
            "output": x.iter().map(|&v| v.max(0.0)).collect::<Vec<_>>(),
            "derivative": x.iter().map(|&v| if v > 0.0 { 1.0 } else { 0.0 }).collect::<Vec<_>>(),
        })),
        "leaky_relu" => Ok(json!({
            "activation": "leaky_relu",
            "alpha": alpha,
            "output": x.iter().map(|&v| if v >= 0.0 { v } else { alpha * v }).collect::<Vec<_>>(),
            "derivative": x.iter().map(|&v| if v >= 0.0 { 1.0 } else { alpha }).collect::<Vec<_>>(),
        })),
        "sigmoid" => {
            let out: Vec<f64> = x.iter().map(|&v| 1.0 / (1.0 + (-v).exp())).collect();
            let der: Vec<f64> = out.iter().map(|&s| s * (1.0 - s)).collect();
            Ok(json!({ "activation": "sigmoid", "output": out, "derivative": der }))
        }
        "tanh" => {
            let out: Vec<f64> = x.iter().map(|&v| v.tanh()).collect();
            let der: Vec<f64> = out.iter().map(|&t| 1.0 - t * t).collect();
            Ok(json!({ "activation": "tanh", "output": out, "derivative": der }))
        }
        "softplus" => Ok(json!({
            "activation": "softplus",
            "output": x.iter().map(|&v| if v > 30.0 { v } else { (1.0 + v.exp()).ln() }).collect::<Vec<_>>(),
            "derivative": x.iter().map(|&v| 1.0 / (1.0 + (-v).exp())).collect::<Vec<_>>(),
        })),
        "gelu" => {
            let out: Vec<f64> = x.iter().map(|&v| gelu_exact(v)).collect();
            let out_tanh: Vec<f64> = x
                .iter()
                .map(|&v| 0.5 * v * (1.0 + ((2.0 / PI).sqrt() * (v + 0.044_715 * v * v * v)).tanh()))
                .collect();
            let der: Vec<f64> = x
                .iter()
                .map(|&v| {
                    let cdf = 0.5 * (1.0 + erf_f64(v / std::f64::consts::SQRT_2));
                    let pdf = (-0.5 * v * v).exp() / (2.0 * PI).sqrt();
                    cdf + v * pdf
                })
                .collect();
            Ok(json!({
                "activation": "gelu",
                "output": out,
                "output_tanh_approx": out_tanh,
                "derivative": der,
            }))
        }
        "silu" | "swish" => {
            let out: Vec<f64> = x.iter().map(|&v| silu_val(v)).collect();
            let der: Vec<f64> = x
                .iter()
                .map(|&v| {
                    let s = 1.0 / (1.0 + (-v).exp());
                    s + v * s * (1.0 - s)
                })
                .collect();
            Ok(json!({ "activation": "silu", "output": out, "derivative": der }))
        }
        "swiglu" => {
            let gate = parse_vec(params.get("gate"), "gate")?;
            if gate.len() != x.len() {
                return Err(MathError::Dimension("swiglu requires gate.len() == x.len().".into()));
            }
            let out: Vec<f64> = x.iter().zip(gate.iter()).map(|(&xi, &gi)| silu_val(gi) * xi).collect();
            let dx: Vec<f64> = gate.iter().map(|&gi| silu_val(gi)).collect();
            let dg: Vec<f64> = x
                .iter()
                .zip(gate.iter())
                .map(|(&xi, &gi)| {
                    let s = 1.0 / (1.0 + (-gi).exp());
                    xi * (s + gi * s * (1.0 - s))
                })
                .collect();
            Ok(json!({ "activation": "swiglu", "output": out, "d_x": dx, "d_gate": dg }))
        }
        "softmax" => {
            let out = softmax_slice(&x);
            let jac = if out.len() <= 32 {
                let n = out.len();
                let j: Vec<Vec<f64>> = (0..n)
                    .map(|i| (0..n).map(|k| out[i] * ((if i == k { 1.0 } else { 0.0 }) - out[k])).collect())
                    .collect();
                Some(j)
            } else {
                None
            };
            Ok(json!({ "activation": "softmax", "output": out, "jacobian": jac }))
        }
        "log_softmax" => {
            let mx = x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let lse = mx + x.iter().map(|&v| (v - mx).exp()).sum::<f64>().ln();
            let out: Vec<f64> = x.iter().map(|&v| v - lse).collect();
            Ok(json!({ "activation": "log_softmax", "output": out, "log_sum_exp": lse }))
        }
        other => Err(MathError::Unsupported(format!("Unknown activation '{other}'."))),
    }
}

fn op_norm(params: &Value) -> MathResult<Value> {
    let kind = params["norm"].as_str().unwrap_or("rmsnorm").to_lowercase();
    let x = parse_vec(params.get("x").or_else(|| params.get("values")), "x")?;
    let n = x.len();
    if n == 0 {
        return Err(MathError::Dimension("Input 'x' cannot be empty.".into()));
    }
    let eps = params["eps"].as_f64().unwrap_or(1e-5);
    let gamma = match params.get("gamma") {
        Some(g) => parse_vec(Some(g), "gamma")?,
        None => vec![1.0; n],
    };
    let beta = match params.get("beta") {
        Some(b) => parse_vec(Some(b), "beta")?,
        None => vec![0.0; n],
    };
    if gamma.len() != n || beta.len() != n {
        return Err(MathError::Dimension("gamma and beta must match x length.".into()));
    }
    let dy = match params.get("dy") {
        Some(d) => Some(parse_vec(Some(d), "dy")?),
        None => None,
    };

    match kind.as_str() {
        "rmsnorm" => {
            let ms: f64 = x.iter().map(|&v| v * v).sum::<f64>() / (n as f64);
            let inv_rms = 1.0 / (ms + eps).sqrt();
            let xhat: Vec<f64> = x.iter().map(|&v| v * inv_rms).collect();
            let out: Vec<f64> = xhat.iter().zip(gamma.iter()).map(|(&xh, &g)| xh * g).collect();
            let dx = dy.as_ref().map(|dyv| {
                let c: f64 = xhat.iter().zip(gamma.iter()).zip(dyv.iter()).map(|((&xh, &g), &d)| xh * g * d).sum::<f64>() / (n as f64);
                xhat.iter().zip(gamma.iter()).zip(dyv.iter()).map(|((&xh, &g), &d)| inv_rms * (g * d - xh * c)).collect::<Vec<_>>()
            });
            Ok(json!({ "norm": "rmsnorm", "rms": (ms + eps).sqrt(), "output": out, "dx": dx }))
        }
        "layernorm" | "batchnorm" => {
            let mean: f64 = x.iter().sum::<f64>() / (n as f64);
            let var: f64 = x.iter().map(|&v| (v - mean) * (v - mean)).sum::<f64>() / (n as f64);
            let inv_std = 1.0 / (var + eps).sqrt();
            let xhat: Vec<f64> = x.iter().map(|&v| (v - mean) * inv_std).collect();
            let out: Vec<f64> = xhat.iter().zip(gamma.iter()).zip(beta.iter()).map(|((&xh, &g), &b)| xh * g + b).collect();
            let dx = dy.as_ref().map(|dyv| {
                let dxh: Vec<f64> = dyv.iter().zip(gamma.iter()).map(|(&d, &g)| d * g).collect();
                let sum1: f64 = dxh.iter().sum();
                let sum2: f64 = dxh.iter().zip(xhat.iter()).map(|(&a, &b)| a * b).sum();
                dxh.iter().zip(xhat.iter()).map(|(&a, &xh)| (inv_std / (n as f64)) * ((n as f64) * a - sum1 - xh * sum2)).collect::<Vec<_>>()
            });
            Ok(json!({ "norm": kind, "mean": mean, "variance": var, "output": out, "dx": dx }))
        }
        other => Err(MathError::Unsupported(format!("Unknown norm '{other}'."))),
    }
}

fn op_loss(params: &Value) -> MathResult<Value> {
    let kind = params["loss"].as_str().unwrap_or("cross_entropy").to_lowercase();
    match kind.as_str() {
        "cross_entropy" => {
            let logits = parse_vec(params.get("logits"), "logits")?;
            let probs = softmax_slice(&logits);
            let targets = if let Some(idx) = params["target"].as_u64() {
                let i = idx as usize;
                if i >= logits.len() {
                    return Err(MathError::Domain("target index out of range.".into()));
                }
                let mut t = vec![0.0; logits.len()];
                t[i] = 1.0;
                t
            } else {
                let t = parse_vec(params.get("targets"), "targets")?;
                if t.len() != logits.len() {
                    return Err(MathError::Dimension("targets length must match logits length.".into()));
                }
                t
            };
            let loss: f64 = -targets.iter().zip(probs.iter()).map(|(&t, &p)| if t > 0.0 { t * p.max(1e-30).ln() } else { 0.0 }).sum::<f64>();
            let d_logits: Vec<f64> = probs.iter().zip(targets.iter()).map(|(&p, &t)| p - t).collect();
            Ok(json!({
                "loss_type": "cross_entropy",
                "loss": loss,
                "perplexity": loss.exp(),
                "probs": probs,
                "d_logits": d_logits,
            }))
        }
        "dpo_loss" | "dpo" => {
            let pi_c = params["pi_chosen"].as_f64().ok_or_else(|| MathError::Parse("Provide 'pi_chosen' log-prob.".into()))?;
            let pi_r = params["pi_rejected"].as_f64().ok_or_else(|| MathError::Parse("Provide 'pi_rejected' log-prob.".into()))?;
            let ref_c = params["ref_chosen"].as_f64().ok_or_else(|| MathError::Parse("Provide 'ref_chosen' log-prob.".into()))?;
            let ref_r = params["ref_rejected"].as_f64().ok_or_else(|| MathError::Parse("Provide 'ref_rejected' log-prob.".into()))?;
            let beta = params["beta"].as_f64().unwrap_or(0.1);
            let r_chosen = beta * (pi_c - ref_c);
            let r_rejected = beta * (pi_r - ref_r);
            let margin = r_chosen - r_rejected;
            let loss = if -margin > 30.0 { -margin } else { (1.0 + (-margin).exp()).ln() };
            let grad_weight = 1.0 / (1.0 + margin.exp());
            Ok(json!({
                "loss_type": "dpo_loss",
                "beta": beta,
                "loss": loss,
                "reward_chosen": r_chosen,
                "reward_rejected": r_rejected,
                "reward_margin": margin,
                "grad_weight": grad_weight,
                "chosen_preferred": margin > 0.0,
            }))
        }
        "kl_loss" => {
            let p = parse_vec(params.get("p"), "p")?;
            let q = parse_vec(params.get("q"), "q")?;
            if p.len() != q.len() {
                return Err(MathError::Dimension("p and q must match length.".into()));
            }
            let kl: f64 = p.iter().zip(q.iter()).map(|(&pi, &qi)| if pi > 0.0 { pi * (pi / qi.max(1e-30)).ln() } else { 0.0 }).sum();
            Ok(json!({ "loss_type": "kl_loss", "loss": kl }))
        }
        "mse" => {
            let pred = parse_vec(params.get("predictions").or_else(|| params.get("pred")), "predictions")?;
            let targ = parse_vec(params.get("targets"), "targets")?;
            if pred.len() != targ.len() || pred.is_empty() {
                return Err(MathError::Dimension("predictions and targets must be non-empty and equal length.".into()));
            }
            let n = pred.len() as f64;
            let loss: f64 = pred.iter().zip(targ.iter()).map(|(&p, &t)| (p - t) * (p - t)).sum::<f64>() / n;
            let grad: Vec<f64> = pred.iter().zip(targ.iter()).map(|(&p, &t)| 2.0 * (p - t) / n).collect();
            Ok(json!({ "loss_type": "mse", "loss": loss, "d_pred": grad }))
        }
        "huber" => {
            let pred = parse_vec(params.get("predictions").or_else(|| params.get("pred")), "predictions")?;
            let targ = parse_vec(params.get("targets"), "targets")?;
            let delta = params["delta"].as_f64().unwrap_or(1.0);
            if pred.len() != targ.len() || pred.is_empty() {
                return Err(MathError::Dimension("predictions and targets must be non-empty and equal length.".into()));
            }
            let n = pred.len() as f64;
            let mut sum = 0.0;
            let mut grad = Vec::with_capacity(pred.len());
            for (&p, &t) in pred.iter().zip(targ.iter()) {
                let r = p - t;
                if r.abs() <= delta {
                    sum += 0.5 * r * r;
                    grad.push(r / n);
                } else {
                    sum += delta * (r.abs() - 0.5 * delta);
                    grad.push(delta * r.signum() / n);
                }
            }
            Ok(json!({ "loss_type": "huber", "delta": delta, "loss": sum / n, "d_pred": grad }))
        }
        "focal" => {
            let probs = parse_vec(params.get("probs"), "probs")?;
            let targ = parse_vec(params.get("targets"), "targets")?;
            let gamma = params["gamma"].as_f64().unwrap_or(2.0);
            if probs.len() != targ.len() || probs.is_empty() {
                return Err(MathError::Dimension("probs and targets must match length.".into()));
            }
            let loss: f64 = probs
                .iter()
                .zip(targ.iter())
                .map(|(&p, &y)| {
                    let pt = if y >= 0.5 { p } else { 1.0 - p }.clamp(1e-12, 1.0);
                    -(1.0 - pt).powf(gamma) * pt.ln()
                })
                .sum::<f64>()
                / (probs.len() as f64);
            Ok(json!({ "loss_type": "focal", "gamma": gamma, "loss": loss }))
        }
        "infonce" => {
            let sim = parse_f64_matrix(params.get("sim_matrix").ok_or_else(|| MathError::Parse("Provide square 'sim_matrix'.".into()))?)?;
            let temp = params["temperature"].as_f64().unwrap_or(0.07);
            if sim.nrows() != sim.ncols() || sim.nrows() == 0 {
                return Err(MathError::Dimension("sim_matrix must be square and non-empty.".into()));
            }
            let n = sim.nrows();
            let mut total = 0.0;
            for i in 0..n {
                let row: Vec<f64> = (0..n).map(|j| sim[(i, j)] / temp).collect();
                let probs = softmax_slice(&row);
                total -= probs[i].max(1e-30).ln();
            }
            Ok(json!({ "loss_type": "infonce", "temperature": temp, "loss": total / (n as f64) }))
        }
        other => Err(MathError::Unsupported(format!("Unknown loss '{other}'."))),
    }
}

// ============================================================
// 3. LLM Scaling Laws, Architecture & Memory
// ============================================================

fn op_llm_architecture(params: &Value) -> MathResult<Value> {
    let vocab = params["vocab_size"].as_u64().unwrap_or(32_000) as f64;
    let d = params["d_model"].as_u64().unwrap_or(4096) as f64;
    let layers = params["n_layers"].as_u64().unwrap_or(32) as f64;
    let n_heads = params["n_heads"].as_u64().unwrap_or(32) as f64;
    let n_kv = params["n_kv_heads"].as_u64().unwrap_or(n_heads as u64) as f64;
    let d_ff = params["d_ff"].as_u64().map(|v| v as f64).unwrap_or(4.0 * d);
    let swiglu = params["swiglu"].as_bool().unwrap_or(true);
    let n_experts = params["n_experts"].as_u64().unwrap_or(1) as f64;
    let top_k = params["top_k"].as_u64().unwrap_or(1).min(n_experts as u64) as f64;
    let tie = params["tie_embeddings"].as_bool().unwrap_or(false);
    let prec_bytes = params["precision_bytes"].as_f64().unwrap_or(2.0);
    let zero_stage = params["zero_stage"].as_u64().unwrap_or(0);
    let batch_size = params["batch_size"].as_f64().unwrap_or(1.0);
    let seq_len = params["seq_len"].as_f64().unwrap_or(4096.0);
    let act_ckpt = params["activation_checkpointing"].as_bool().unwrap_or(false);

    let head_dim = d / n_heads;
    let embed_params = vocab * d * (if tie { 1.0 } else { 2.0 });
    let attn_params_per_layer = 2.0 * d * d + 2.0 * d * (n_kv * head_dim);
    let ffn_mult = if swiglu { 3.0 } else { 2.0 };
    let ffn_per_expert = ffn_mult * d * d_ff;
    let ffn_params_per_layer = n_experts * ffn_per_expert;
    let active_ffn_per_layer = top_k * ffn_per_expert;
    let norm_params = (2.0 * layers + 1.0) * d;

    let total_params = embed_params + layers * (attn_params_per_layer + ffn_params_per_layer) + norm_params;
    let active_params = embed_params + layers * (attn_params_per_layer + active_ffn_per_layer) + norm_params;

    // FLOPs per token (forward = 2N + 2*L*d*S, train ≈ 6N + 4*L*d*S)
    let attn_fwd_flops_tok = 2.0 * layers * d * seq_len;
    let fwd_flops_per_tok = 2.0 * active_params + attn_fwd_flops_tok;
    let train_flops_per_tok = 6.0 * active_params + 2.0 * attn_fwd_flops_tok;

    // KV cache bytes per token: 2 (K+V) * layers * n_kv * head_dim * prec_bytes
    let kv_bytes_per_token = 2.0 * layers * n_kv * head_dim * prec_bytes;
    let kv_cache_gb = (kv_bytes_per_token * batch_size * seq_len) / 1e9;

    // VRAM breakdown (AdamW fp32 states: 12 bytes/param + model + grads)
    let num_gpus = params["num_gpus"].as_f64().unwrap_or(1.0).max(1.0);
    let weight_gb = (total_params * prec_bytes) / 1e9;
    let grad_gb = (total_params * prec_bytes) / 1e9;
    let opt_gb = (total_params * 12.0) / 1e9;
    let (sh_w, sh_g, sh_o) = match zero_stage {
        1 => (weight_gb, grad_gb, opt_gb / num_gpus),
        2 => (weight_gb, grad_gb / num_gpus, opt_gb / num_gpus),
        3 => (weight_gb / num_gpus, grad_gb / num_gpus, opt_gb / num_gpus),
        _ => (weight_gb, grad_gb, opt_gb),
    };
    let act_factor = if act_ckpt { 2.0 } else { 34.0 };
    let act_gb = (layers * batch_size * seq_len * d * act_factor * prec_bytes) / 1e9;
    let total_train_vram_gb = sh_w + sh_g + sh_o + act_gb;
    let inference_vram_gb = weight_gb + kv_cache_gb;

    let gpu_hours = if let Some(tokens) = params["tokens"].as_f64() {
        let gpu_tflops = params["gpu_tflops"].as_f64().unwrap_or(312.0);
        let mfu = params["mfu"].as_f64().unwrap_or(0.4);
        let total_flops = train_flops_per_tok * tokens;
        Some(total_flops / (num_gpus * gpu_tflops * 1e12 * mfu * 3600.0))
    } else {
        None
    };

    Ok(json!({
        "total_params": total_params,
        "total_params_billions": total_params / 1e9,
        "active_params": active_params,
        "active_params_billions": active_params / 1e9,
        "breakdown": {
            "embeddings": embed_params,
            "attention": layers * attn_params_per_layer,
            "ffn": layers * ffn_params_per_layer,
            "norms": norm_params,
        },
        "flops_per_token": {
            "forward": fwd_flops_per_tok,
            "train": train_flops_per_tok,
        },
        "kv_cache": {
            "bytes_per_token": kv_bytes_per_token,
            "total_gb": kv_cache_gb,
        },
        "vram_gb": {
            "weights_per_gpu": sh_w,
            "grads_per_gpu": sh_g,
            "optimizer_per_gpu": sh_o,
            "activations_est": act_gb,
            "total_training_per_gpu": total_train_vram_gb,
            "inference_total": inference_vram_gb,
        },
        "zero_stage": zero_stage,
        "estimated_train_gpu_hours": gpu_hours,
    }))
}

fn op_chinchilla(params: &Value) -> MathResult<Value> {
    // Hoffmann et al. (2022) canonical coefficients
    let e = params["e"].as_f64().unwrap_or(1.69);
    let a = params["a"].as_f64().unwrap_or(406.4);
    let b = params["b"].as_f64().unwrap_or(410.7);
    let alpha = params["alpha"].as_f64().unwrap_or(0.34);
    let beta = params["beta"].as_f64().unwrap_or(0.28);

    let pred_loss = params["params"]
        .as_f64()
        .zip(params["tokens"].as_f64())
        .map(|(n, d)| e + a / n.powf(alpha) + b / d.powf(beta));

    let optimal = params["flop_budget"].as_f64().map(|c| {
        let g = ((alpha * a) / (beta * b)).powf(1.0 / (alpha + beta));
        let a_exp = beta / (alpha + beta);
        let b_exp = alpha / (alpha + beta);
        let c6 = c / 6.0;
        let n_opt = g * c6.powf(a_exp);
        let d_opt = c6.powf(b_exp) / g;
        let l_opt = e + a / n_opt.powf(alpha) + b / d_opt.powf(beta);
        json!({
            "flop_budget": c,
            "optimal_params": n_opt,
            "optimal_params_billions": n_opt / 1e9,
            "optimal_tokens": d_opt,
            "optimal_tokens_billions": d_opt / 1e9,
            "tokens_per_param": d_opt / n_opt,
            "predicted_loss": l_opt,
        })
    });

    Ok(json!({
        "law": "L(N, D) = E + A/N^alpha + B/D^beta",
        "coefficients": { "E": e, "A": a, "B": b, "alpha": alpha, "beta": beta },
        "predicted_loss": pred_loss,
        "compute_optimal": optimal,
    }))
}

fn op_lora(params: &Value) -> MathResult<Value> {
    let d_in = params["d_model"].as_u64().unwrap_or(4096) as f64;
    let d_out = params["d_out"].as_u64().unwrap_or(d_in as u64) as f64;
    let layers = params["n_layers"].as_u64().unwrap_or(32) as f64;
    let target_mods = params["target_modules_per_layer"].as_u64().unwrap_or(4) as f64;
    let rank = params["rank"].as_u64().unwrap_or(16) as f64;
    let prec_bytes = params["precision_bytes"].as_f64().unwrap_or(2.0);
    let trainable = layers * target_mods * rank * (d_in + d_out);
    let base_params = params["base_params"].as_f64().unwrap_or(layers * target_mods * d_in * d_out);
    Ok(json!({
        "rank": rank,
        "target_modules_per_layer": target_mods,
        "trainable_params": trainable,
        "base_params": base_params,
        "trainable_fraction": trainable / base_params.max(1.0),
        "compression_ratio": base_params / trainable.max(1.0),
        "adapter_memory_mb": (trainable * prec_bytes) / 1e6,
        "adapter_plus_adam_mb": (trainable * (prec_bytes + 12.0)) / 1e6,
    }))
}

// ============================================================
// 4. Symbolic Autograd Verification & Optimizer Dynamics
// ============================================================

fn op_autograd_verify(params: &Value) -> MathResult<Value> {
    let expr_s = params["expression"].as_str().ok_or_else(|| MathError::Parse("Provide symbolic scalar 'expression'.".into()))?;
    let vars: Vec<String> = params["variables"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'variables' array.".into()))?
        .iter()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect();
    let pt = parse_vec(params.get("point"), "point")?;
    if vars.is_empty() || vars.len() != pt.len() {
        return Err(MathError::Dimension("variables and point must be non-empty and same length.".into()));
    }
    let f = parse_expr(expr_s)?;
    let h = params["eps"].as_f64().unwrap_or(1e-6);

    let eval_at = |x: &[f64]| -> MathResult<f64> {
        let mut env = HashMap::new();
        for (k, &v) in vars.iter().zip(x.iter()) {
            env.insert(k.clone(), v);
        }
        f.eval_f64(&env)
    };

    let n = vars.len();
    let mut grad_exprs = Vec::with_capacity(n);
    let mut grad_sym = Vec::with_capacity(n);
    let mut grad_fd = Vec::with_capacity(n);
    let mut max_abs_err = 0.0_f64;
    let mut max_rel_err = 0.0_f64;
    let mut env0 = HashMap::new();
    for (k, &v) in vars.iter().zip(pt.iter()) {
        env0.insert(k.clone(), v);
    }

    for i in 0..n {
        let dg = simplify(&differentiate(&f, &vars[i])?);
        let gs = dg.eval_f64(&env0)?;
        let mut xp = pt.clone();
        let mut xm = pt.clone();
        xp[i] += h;
        xm[i] -= h;
        let gfd = (eval_at(&xp)? - eval_at(&xm)?) / (2.0 * h);
        let ae = (gs - gfd).abs();
        let re = ae / (1.0 + gs.abs().max(gfd.abs()));
        max_abs_err = max_abs_err.max(ae);
        max_rel_err = max_rel_err.max(re);
        grad_exprs.push(to_pretty(&dg));
        grad_sym.push(gs);
        grad_fd.push(gfd);
    }

    // Hessian & curvature classification
    let mut hess = DMatrix::<f64>::zeros(n, n);
    let mut hess_exprs = Vec::with_capacity(n);
    for i in 0..n {
        let dg_i = differentiate(&f, &vars[i])?;
        let mut row_s = Vec::with_capacity(n);
        for (j, vj) in vars.iter().enumerate() {
            let hij = simplify(&differentiate(&dg_i, vj)?);
            hess[(i, j)] = hij.eval_f64(&env0)?;
            row_s.push(to_pretty(&hij));
        }
        hess_exprs.push(row_s);
    }
    let sym_h = (&hess + hess.transpose()) * 0.5;
    let eigs = sym_h.symmetric_eigen().eigenvalues;
    let eig_vec: Vec<f64> = eigs.iter().copied().collect();
    let min_e = eig_vec.iter().copied().fold(f64::INFINITY, f64::min);
    let max_e = eig_vec.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let curvature = if min_e > 1e-10 {
        "strictly_convex"
    } else if min_e >= -1e-10 && max_e > 1e-10 {
        "convex"
    } else if max_e < -1e-10 {
        "strictly_concave"
    } else if max_e <= 1e-10 && min_e < -1e-10 {
        "concave"
    } else if min_e < -1e-10 && max_e > 1e-10 {
        "saddle"
    } else {
        "flat"
    };
    let cond = if min_e.abs() > 1e-12 {
        Some(eig_vec.iter().map(|v| v.abs()).fold(0.0_f64, f64::max) / eig_vec.iter().map(|v| v.abs()).fold(f64::INFINITY, f64::min))
    } else {
        None
    };

    // Optional optimizer simulation
    let opt_sim = if let Some(opt_name) = params["optimizer"].as_str() {
        let steps = params["steps"].as_u64().unwrap_or(20).clamp(1, 500) as usize;
        let base_lr = params["lr"].as_f64().unwrap_or(0.1);
        let wd = params["weight_decay"].as_f64().unwrap_or(0.0);
        let warmup = params["warmup_steps"].as_u64().unwrap_or(0) as usize;
        let cosine = params["cosine_decay"].as_bool().unwrap_or(false);
        let grad_compiled: Vec<_> = vars.iter().map(|v| simplify(&differentiate(&f, v).unwrap())).collect();

        let mut x = pt.clone();
        let mut m = vec![0.0; n];
        let mut v_buf = vec![0.0; n];
        let (beta1, beta2, eps_a) = (0.9_f64, 0.999_f64, 1e-8_f64);
        let mut loss_history = Vec::with_capacity(steps + 1);
        loss_history.push(eval_at(&x)?);

        for t in 1..=steps {
            let lr = if warmup > 0 && t <= warmup {
                base_lr * (t as f64) / (warmup as f64)
            } else if cosine && steps > warmup {
                let prog = ((t - warmup) as f64) / ((steps - warmup) as f64);
                base_lr * 0.5 * (1.0 + (PI * prog).cos())
            } else {
                base_lr
            };
            let mut env = HashMap::new();
            for (k, &xv) in vars.iter().zip(x.iter()) {
                env.insert(k.clone(), xv);
            }
            let g: Vec<f64> = grad_compiled.iter().map(|ge| ge.eval_f64(&env).unwrap_or(0.0)).collect();
            match opt_name.to_lowercase().as_str() {
                "sgd" => {
                    for i in 0..n {
                        x[i] -= lr * (g[i] + wd * x[i]);
                    }
                }
                "momentum" => {
                    for i in 0..n {
                        m[i] = beta1 * m[i] + g[i] + wd * x[i];
                        x[i] -= lr * m[i];
                    }
                }
                "adam" => {
                    for i in 0..n {
                        let gi = g[i] + wd * x[i];
                        m[i] = beta1 * m[i] + (1.0 - beta1) * gi;
                        v_buf[i] = beta2 * v_buf[i] + (1.0 - beta2) * gi * gi;
                        let mhat = m[i] / (1.0 - beta1.powi(t as i32));
                        let vhat = v_buf[i] / (1.0 - beta2.powi(t as i32));
                        x[i] -= lr * mhat / (vhat.sqrt() + eps_a);
                    }
                }
                "adamw" => {
                    for i in 0..n {
                        x[i] *= 1.0 - lr * wd;
                        m[i] = beta1 * m[i] + (1.0 - beta1) * g[i];
                        v_buf[i] = beta2 * v_buf[i] + (1.0 - beta2) * g[i] * g[i];
                        let mhat = m[i] / (1.0 - beta1.powi(t as i32));
                        let vhat = v_buf[i] / (1.0 - beta2.powi(t as i32));
                        x[i] -= lr * mhat / (vhat.sqrt() + eps_a);
                    }
                }
                "lion" => {
                    for i in 0..n {
                        x[i] *= 1.0 - lr * wd;
                        let c = 0.9 * m[i] + 0.1 * g[i];
                        x[i] -= lr * c.signum();
                        m[i] = 0.99 * m[i] + 0.01 * g[i];
                    }
                }
                other => return Err(MathError::Unsupported(format!("Unknown optimizer '{other}'."))),
            }
            loss_history.push(eval_at(&x)?);
        }
        Some(json!({
            "optimizer": opt_name,
            "steps": steps,
            "final_point": x,
            "initial_loss": loss_history.first().copied(),
            "final_loss": loss_history.last().copied(),
            "loss_history": loss_history,
        }))
    } else {
        None
    };

    Ok(json!({
        "f_value": eval_at(&pt)?,
        "gradient_symbolic_expr": grad_exprs,
        "gradient_symbolic": grad_sym,
        "gradient_finite_diff": grad_fd,
        "max_abs_error": max_abs_err,
        "max_rel_error": max_rel_err,
        "gradcheck_passed": max_rel_err < 1e-5,
        "hessian_symbolic_expr": hess_exprs,
        "hessian_eigenvalues": eig_vec,
        "curvature": curvature,
        "condition_number": cond,
        "optimizer_simulation": opt_sim,
    }))
}

// ============================================================
// 5. Quantization Numerics (INT8 / INT4 / BF16 / FP16 / FP8)
// ============================================================

fn quantize_float_bits(x: f64, exp_bits: u32, mant_bits: u32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let sign = x.signum();
    let ax = x.abs();
    let bias = ((1i32 << (exp_bits - 1)) - 1) as f64;
    let max_exp = ((1i32 << exp_bits) - 2) as f64 - bias;
    let min_exp = 1.0 - bias;
    let max_val = (2.0 - 2.0_f64.powi(-(mant_bits as i32))) * 2.0_f64.powf(max_exp);
    if ax > max_val {
        return sign * max_val;
    }
    let min_normal = 2.0_f64.powf(min_exp);
    let step = if ax < min_normal {
        min_normal * 2.0_f64.powi(-(mant_bits as i32))
    } else {
        let e = ax.log2().floor();
        2.0_f64.powf(e - (mant_bits as f64))
    };
    sign * (ax / step).round() * step
}

fn op_quantize(params: &Value) -> MathResult<Value> {
    let vals = parse_vec(params.get("values").or_else(|| params.get("x")), "values")?;
    if vals.is_empty() {
        return Err(MathError::Dimension("Provide non-empty 'values' array.".into()));
    }
    let fmt = params["format"].as_str().unwrap_or("int8_sym").to_lowercase();
    let group_size = params["group_size"].as_u64().unwrap_or(32).max(1) as usize;

    let mut deq = Vec::with_capacity(vals.len());
    let mut clipped = 0usize;
    let mut meta = serde_json::Map::new();

    match fmt.as_str() {
        "int8_sym" => {
            let amax = vals.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            let scale = if amax > 0.0 { amax / 127.0 } else { 1.0 };
            for &v in &vals {
                let q = (v / scale).round().clamp(-127.0, 127.0);
                if (v / scale).abs() > 127.0 { clipped += 1; }
                deq.push(q * scale);
            }
            meta.insert("scale".into(), json!(scale));
        }
        "int8_asym" => {
            let mn = vals.iter().copied().fold(f64::INFINITY, f64::min);
            let mx = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let scale = if mx > mn { (mx - mn) / 255.0 } else { 1.0 };
            let zp = (-mn / scale).round().clamp(0.0, 255.0);
            for &v in &vals {
                let q = (v / scale + zp).round().clamp(0.0, 255.0);
                deq.push((q - zp) * scale);
            }
            meta.insert("scale".into(), json!(scale));
            meta.insert("zero_point".into(), json!(zp));
        }
        "int4_group" => {
            let mut scales = Vec::new();
            for chunk in vals.chunks(group_size) {
                let amax = chunk.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
                let scale = if amax > 0.0 { amax / 7.0 } else { 1.0 };
                scales.push(scale);
                for &v in chunk {
                    let q = (v / scale).round().clamp(-8.0, 7.0);
                    deq.push(q * scale);
                }
            }
            meta.insert("group_size".into(), json!(group_size));
            meta.insert("scales".into(), json!(scales));
        }
        "bf16" => {
            for &v in &vals { deq.push(quantize_float_bits(v, 8, 7)); }
        }
        "fp16" => {
            for &v in &vals {
                let q = quantize_float_bits(v, 5, 10);
                if v.abs() > 65_504.0 { clipped += 1; }
                deq.push(q);
            }
        }
        "fp8_e4m3" => {
            for &v in &vals {
                let q = quantize_float_bits(v, 4, 3);
                if v.abs() > 448.0 { clipped += 1; }
                deq.push(q);
            }
        }
        "fp8_e5m2" => {
            for &v in &vals {
                let q = quantize_float_bits(v, 5, 2);
                if v.abs() > 57_344.0 { clipped += 1; }
                deq.push(q);
            }
        }
        other => return Err(MathError::Unsupported(format!("Unknown quantization format '{other}'."))),
    }

    let n = vals.len() as f64;
    let sig_pow: f64 = vals.iter().map(|v| v * v).sum();
    let err_pow: f64 = vals.iter().zip(deq.iter()).map(|(a, b)| (a - b) * (a - b)).sum();
    let mae: f64 = vals.iter().zip(deq.iter()).map(|(a, b)| (a - b).abs()).sum::<f64>() / n;
    let max_err: f64 = vals.iter().zip(deq.iter()).map(|(a, b)| (a - b).abs()).fold(0.0_f64, f64::max);
    let sqnr_db = if err_pow <= 1e-30 {
        f64::INFINITY
    } else if sig_pow <= 1e-30 {
        0.0
    } else {
        10.0 * (sig_pow / err_pow).log10()
    };

    let mut resp = json!({
        "format": fmt,
        "dequantized": deq,
        "mse": err_pow / n,
        "mae": mae,
        "max_abs_error": max_err,
        "sqnr_db": f64_to_json(sqnr_db),
        "clipping_ratio": (clipped as f64) / n,
    });
    if let Some(obj) = resp.as_object_mut() {
        for (k, v) in meta {
            obj.insert(k, v);
        }
    }
    Ok(resp)
}
