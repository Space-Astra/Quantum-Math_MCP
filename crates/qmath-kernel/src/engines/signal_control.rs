//! Signal Processing, Digital Filters, Control Theory & Kalman Filtering Engine (Pure Rust).
//!
//! Operations:
//! - `convolution`: Linear (full/same/valid) & circular convolution, cross-correlation, ACF & Levinson-Durbin PACF
//! - `spectral_analysis`: Windowed FFT / Welch PSD, spectral peaks, centroid, bandwidth & energy
//! - `digital_filter`: Windowed-sinc FIR design, 2nd-order Butterworth IIR biquad, lfilter / filtfilt, freq response
//! - `control_system`: Exact BigRational Routh-Hurwitz, transfer function poles/zeros/step response, Bode & margins, state-space controllability/observability
//! - `kalman_filter`: Discrete-time predict/update linear Kalman filter with log-likelihood

use std::f64::consts::PI;

use nalgebra::{DMatrix, DVector};
use num_complex::Complex64;
use num_rational::BigRational;
use num_traits::{ToPrimitive, Zero};
use rustfft::FftPlanner;
use rustfft::num_complex::Complex as FftComplex;
use serde_json::{Value, json};

use crate::cas::simplify::Poly;
use crate::cas::solve::poly_complex_roots_durand_kerner;
use crate::engines::linalg::{json_to_rational, parse_f64_matrix};
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `signal_control`.
pub fn dispatch_signal_control(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "convolution" => op_convolution(params),
        "spectral_analysis" => op_spectral_analysis(params),
        "digital_filter" => op_digital_filter(params),
        "control_system" => op_control_system(params),
        "kalman_filter" => op_kalman_filter(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown signal_control operation '{op}'. Supported: convolution, spectral_analysis, digital_filter, control_system, kalman_filter."
        ))),
    }
}

fn parse_f64_vec(v: &Value, label: &str) -> MathResult<Vec<f64>> {
    let arr = v
        .as_array()
        .ok_or_else(|| MathError::Parse(format!("Provide numeric array '{label}'.")))?;
    if arr.is_empty() {
        return Err(MathError::Dimension(format!("Array '{label}' cannot be empty.")));
    }
    arr.iter()
        .map(|x| x.as_f64().ok_or_else(|| MathError::Parse(format!("Entries in '{label}' must be numeric."))))
        .collect()
}

// ============================================================
// 1. Convolution, Cross-Correlation, ACF & Levinson-Durbin PACF
// ============================================================

fn linear_conv(x: &[f64], y: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; x.len() + y.len() - 1];
    for (i, &xi) in x.iter().enumerate() {
        for (j, &yj) in y.iter().enumerate() {
            out[i + j] += xi * yj;
        }
    }
    out
}

fn op_convolution(params: &Value) -> MathResult<Value> {
    let x = parse_f64_vec(params.get("x").ok_or_else(|| MathError::Parse("Provide 'x'.".into()))?, "x")?;
    let mode = params["mode"].as_str().unwrap_or("full").to_lowercase();

    if mode == "autocorrelate" || mode == "acf" {
        let n = x.len();
        let max_lag = params["max_lag"].as_u64().map(|l| l as usize).unwrap_or((n.saturating_sub(1)).min(20)).min(n.saturating_sub(1));
        let mean = x.iter().sum::<f64>() / (n as f64);
        let centered: Vec<f64> = x.iter().map(|v| v - mean).collect();
        let var: f64 = centered.iter().map(|v| v * v).sum();
        let mut acf = vec![1.0; max_lag + 1];
        if var > 1e-15 {
            for (lag, slot) in acf.iter_mut().enumerate().skip(1) {
                let c: f64 = (0..(n - lag)).map(|i| centered[i] * centered[i + lag]).sum();
                *slot = c / var;
            }
        }
        // Levinson-Durbin PACF
        let mut pacf = vec![1.0; max_lag + 1];
        let mut phi = vec![vec![0.0; max_lag + 1]; max_lag + 1];
        if max_lag >= 1 {
            phi[1][1] = acf[1];
            pacf[1] = acf[1];
            for k in 2..=max_lag {
                let num = acf[k] - (1..k).map(|j| phi[k - 1][j] * acf[k - j]).sum::<f64>();
                let den = 1.0 - (1..k).map(|j| phi[k - 1][j] * acf[j]).sum::<f64>();
                if den.abs() < 1e-14 {
                    break;
                }
                phi[k][k] = num / den;
                for j in 1..k {
                    phi[k][j] = phi[k - 1][j] - phi[k][k] * phi[k - 1][k - j];
                }
                pacf[k] = phi[k][k];
            }
        }
        return Ok(json!({
            "mode": "autocorrelate",
            "max_lag": max_lag,
            "acf": acf,
            "pacf": pacf,
        }));
    }

    let y = parse_f64_vec(params.get("y").ok_or_else(|| MathError::Parse("Provide 'y'.".into()))?, "y")?;
    let res = match mode.as_str() {
        "full" => linear_conv(&x, &y),
        "same" => {
            let full = linear_conv(&x, &y);
            let out_len = x.len();
            let start = (full.len() - out_len) / 2;
            full[start..start + out_len].to_vec()
        }
        "valid" => {
            let full = linear_conv(&x, &y);
            let min_l = x.len().min(y.len());
            let max_l = x.len().max(y.len());
            let start = min_l - 1;
            full[start..start + (max_l - min_l + 1)].to_vec()
        }
        "circular" => {
            let n = x.len().max(y.len());
            let mut out = vec![0.0; n];
            for (i, &xi) in x.iter().enumerate() {
                for (j, &yj) in y.iter().enumerate() {
                    out[(i + j) % n] += xi * yj;
                }
            }
            out
        }
        "cross_correlate" | "xcorr" => {
            let y_rev: Vec<f64> = y.iter().copied().rev().collect();
            linear_conv(&x, &y_rev)
        }
        _ => return Err(MathError::Unsupported(format!("Unknown convolution mode '{mode}'."))),
    };

    Ok(json!({ "mode": mode, "length": res.len(), "result": res }))
}

// ============================================================
// 2. Windowed Spectral Analysis / Welch PSD
// ============================================================

fn window_coeffs(kind: &str, n: usize) -> Vec<f64> {
    if n <= 1 {
        return vec![1.0; n];
    }
    let denom = (n - 1) as f64;
    (0..n)
        .map(|i| {
            let t = 2.0 * PI * (i as f64) / denom;
            match kind {
                "hamming" => 0.54 - 0.46 * t.cos(),
                "blackman" => 0.42 - 0.5 * t.cos() + 0.08 * (2.0 * t).cos(),
                "rect" | "rectangular" => 1.0,
                _ => 0.5 * (1.0 - t.cos()), // hann
            }
        })
        .collect()
}

fn op_spectral_analysis(params: &Value) -> MathResult<Value> {
    let sig = parse_f64_vec(
        params.get("signal").ok_or_else(|| MathError::Parse("Provide 'signal' array.".into()))?,
        "signal",
    )?;
    if sig.len() < 2 {
        return Err(MathError::Dimension("Signal must contain at least 2 samples.".into()));
    }
    let fs = params["sample_rate"].as_f64().unwrap_or(1.0);
    if !fs.is_finite() || fs <= 0.0 {
        return Err(MathError::Domain("sample_rate must be positive.".into()));
    }
    let win_kind = params["window"].as_str().unwrap_or("hann").to_lowercase();
    let top_k = params["top_k"].as_u64().unwrap_or(10) as usize;
    let min_seg = sig.len().min(4);
    let seg_len = params["segment_len"]
        .as_u64()
        .map(|l| (l as usize).clamp(min_seg, sig.len()))
        .unwrap_or(sig.len());

    let win = window_coeffs(&win_kind, seg_len);
    let win_power: f64 = win.iter().map(|w| w * w).sum();
    let step = (seg_len / 2).max(1);
    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(seg_len);
    let n_bins = seg_len / 2 + 1;
    let mut psd_acc = vec![0.0; n_bins];
    let mut n_segs = 0usize;

    let mut start = 0usize;
    while start + seg_len <= sig.len() {
        let mut buf: Vec<FftComplex<f64>> = sig[start..start + seg_len]
            .iter()
            .zip(win.iter())
            .map(|(&s, &w)| FftComplex::new(s * w, 0.0))
            .collect();
        fft.process(&mut buf);
        for (k, slot) in psd_acc.iter_mut().enumerate() {
            let mag2 = buf[k].norm_sqr();
            let scale = if k == 0 || (seg_len.is_multiple_of(2) && k == n_bins - 1) {
                1.0
            } else {
                2.0
            };
            *slot += scale * mag2 / (fs * win_power);
        }
        n_segs += 1;
        start += step;
    }
    if n_segs > 0 {
        for slot in &mut psd_acc {
            *slot /= n_segs as f64;
        }
    }

    let freqs: Vec<f64> = (0..n_bins)
        .map(|k| (k as f64) * fs / (seg_len as f64))
        .collect();
    let total_power: f64 = psd_acc.iter().sum::<f64>() * (fs / (seg_len as f64));
    let sum_psd: f64 = psd_acc.iter().sum();
    let centroid = if sum_psd > 0.0 {
        freqs.iter().zip(psd_acc.iter()).map(|(f, p)| f * p).sum::<f64>() / sum_psd
    } else {
        0.0
    };
    let bandwidth = if sum_psd > 0.0 {
        (freqs
            .iter()
            .zip(psd_acc.iter())
            .map(|(f, p)| (f - centroid).powi(2) * p)
            .sum::<f64>()
            / sum_psd)
            .sqrt()
    } else {
        0.0
    };

    let mut ranked: Vec<(usize, f64)> = psd_acc.iter().copied().enumerate().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top_peaks: Vec<Value> = ranked
        .into_iter()
        .take(top_k)
        .map(|(k, p)| {
            json!({
                "bin": k,
                "freq_hz": freqs[k],
                "power": p,
                "magnitude": p.sqrt(),
                "db": f64_to_json(10.0 * p.max(1e-30).log10()),
            })
        })
        .collect();

    Ok(json!({
        "sample_rate": fs,
        "window": win_kind,
        "segment_len": seg_len,
        "segments_averaged": n_segs,
        "total_energy": total_power,
        "spectral_centroid_hz": centroid,
        "spectral_bandwidth_hz": bandwidth,
        "top_peaks": top_peaks,
    }))
}

// ============================================================
// 3. Digital Filters (FIR, Butterworth 2nd, lfilter/filtfilt, freqz)
// ============================================================

fn design_fir_windowed_sinc(filter_type: &str, num_taps: usize, fs: f64, f1: f64, f2: Option<f64>) -> MathResult<Vec<f64>> {
    if !(3..=255).contains(&num_taps) || num_taps.is_multiple_of(2) {
        return Err(MathError::Domain("num_taps must be an odd integer in 3..=255.".into()));
    }
    if !fs.is_finite() || fs <= 0.0 {
        return Err(MathError::Domain("sample_rate must be positive and finite.".into()));
    }
    if !f1.is_finite() || f1 <= 0.0 || f1 >= 0.5 * fs {
        return Err(MathError::Domain("Cutoff frequency must be strictly between 0 and Nyquist (fs/2).".into()));
    }
    let m = (num_taps - 1) as f64;
    let half = m * 0.5;
    let win = window_coeffs("hamming", num_taps);
    let lp_kernel = |fc: f64| -> Vec<f64> {
        let wc = 2.0 * fc / fs;
        let mut h: Vec<f64> = (0..num_taps)
            .map(|i| {
                let n = (i as f64) - half;
                let sinc = if n.abs() < 1e-12 {
                    wc
                } else {
                    (PI * wc * n).sin() / (PI * n)
                };
                sinc * win[i]
            })
            .collect();
        let sum: f64 = h.iter().sum();
        if sum.abs() > 1e-14 {
            for c in &mut h {
                *c /= sum;
            }
        }
        h
    };
    match filter_type {
        "lowpass" => Ok(lp_kernel(f1)),
        "highpass" => {
            let mut h = lp_kernel(f1);
            for c in &mut h {
                *c = -*c;
            }
            h[num_taps / 2] += 1.0;
            Ok(h)
        }
        "bandpass" => {
            let hi = f2.ok_or_else(|| MathError::Parse("Provide 'high_cutoff' for bandpass FIR.".into()))?;
            if !hi.is_finite() || f1 >= hi || hi >= 0.5 * fs {
                return Err(MathError::Domain("Bandpass requires 0 < cutoff < high_cutoff < Nyquist (fs/2).".into()));
            }
            let h_hi = lp_kernel(hi);
            let h_lo = lp_kernel(f1);
            Ok(h_hi.iter().zip(h_lo.iter()).map(|(a, b)| a - b).collect())
        }
        _ => Err(MathError::Unsupported(format!("Unknown FIR type '{filter_type}'."))),
    }
}

fn design_butterworth_2nd(filter_type: &str, fc: f64, fs: f64) -> MathResult<(Vec<f64>, Vec<f64>)> {
    if fc <= 0.0 || fc >= 0.5 * fs {
        return Err(MathError::Domain("Cutoff frequency must be strictly between 0 and Nyquist (fs/2).".into()));
    }
    let k = (PI * fc / fs).tan();
    let k2 = k * k;
    let s2 = std::f64::consts::SQRT_2;
    let norm = 1.0 / (1.0 + s2 * k + k2);
    let a = vec![1.0, 2.0 * (k2 - 1.0) * norm, (1.0 - s2 * k + k2) * norm];
    let b = match filter_type {
        "highpass" => vec![norm, -2.0 * norm, norm],
        _ => vec![k2 * norm, 2.0 * k2 * norm, k2 * norm],
    };
    Ok((b, a))
}

fn apply_iir(b: &[f64], a: &[f64], x: &[f64]) -> MathResult<Vec<f64>> {
    if a.is_empty() || a[0].abs() < 1e-15 {
        return Err(MathError::Domain("Filter denominator a[0] must be non-zero.".into()));
    }
    let a0 = a[0];
    let bn: Vec<f64> = b.iter().map(|v| v / a0).collect();
    let an: Vec<f64> = a.iter().map(|v| v / a0).collect();
    let order = bn.len().max(an.len());
    let mut z = vec![0.0; order];
    let mut y = vec![0.0; x.len()];
    // Direct-Form II Transposed
    for (n, &xn) in x.iter().enumerate() {
        let yn = bn[0] * xn + z[0];
        y[n] = yn;
        for i in 1..order {
            let bi = bn.get(i).copied().unwrap_or(0.0);
            let ai = an.get(i).copied().unwrap_or(0.0);
            z[i - 1] = bi * xn - ai * yn + z[i];
        }
    }
    Ok(y)
}

fn apply_filtfilt(b: &[f64], a: &[f64], x: &[f64]) -> MathResult<Vec<f64>> {
    let pad = (3 * b.len().max(a.len())).min(x.len().saturating_sub(1));
    if pad == 0 {
        return apply_iir(b, a, x);
    }
    let mut ext = Vec::with_capacity(x.len() + 2 * pad);
    for i in (1..=pad).rev() {
        ext.push(2.0 * x[0] - x[i]);
    }
    ext.extend_from_slice(x);
    for i in 1..=pad {
        ext.push(2.0 * x[x.len() - 1] - x[x.len() - 1 - i]);
    }
    let fwd = apply_iir(b, a, &ext)?;
    let rev_in: Vec<f64> = fwd.into_iter().rev().collect();
    let bwd = apply_iir(b, a, &rev_in)?;
    let out: Vec<f64> = bwd.into_iter().rev().collect();
    Ok(out[pad..pad + x.len()].to_vec())
}

fn eval_poly_z_inv(coeffs: &[f64], w: f64) -> Complex64 {
    let mut acc = Complex64::new(0.0, 0.0);
    for (k, &c) in coeffs.iter().enumerate() {
        let ang = -(k as f64) * w;
        acc += Complex64::new(c * ang.cos(), c * ang.sin());
    }
    acc
}

fn op_digital_filter(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("butterworth_2nd").to_lowercase();
    let fs = params["sample_rate"].as_f64().unwrap_or(1000.0);

    match sub_op.as_str() {
        "fir_design" => {
            let ftype = params["filter_type"].as_str().unwrap_or("lowpass").to_lowercase();
            let taps = params["num_taps"].as_u64().unwrap_or(31) as usize;
            let fc = params["cutoff"]
                .as_f64()
                .ok_or_else(|| MathError::Parse("Provide 'cutoff' frequency.".into()))?;
            let f2 = params["high_cutoff"].as_f64();
            let b = design_fir_windowed_sinc(&ftype, taps, fs, fc, f2)?;
            let mut out = json!({ "type": ftype, "num_taps": taps, "sample_rate": fs, "b": b, "a": [1.0] });
            if let Some(sig_v) = params.get("signal") {
                let sig = parse_f64_vec(sig_v, "signal")?;
                out["filtered"] = json!(apply_iir(&b, &[1.0], &sig)?);
            }
            Ok(out)
        }
        "butterworth_2nd" => {
            let ftype = params["filter_type"].as_str().unwrap_or("lowpass").to_lowercase();
            let fc = params["cutoff"]
                .as_f64()
                .ok_or_else(|| MathError::Parse("Provide 'cutoff' frequency.".into()))?;
            let (b, a) = design_butterworth_2nd(&ftype, fc, fs)?;
            let mut out = json!({ "type": ftype, "cutoff": fc, "sample_rate": fs, "b": b, "a": a });
            if let Some(sig_v) = params.get("signal") {
                let sig = parse_f64_vec(sig_v, "signal")?;
                let zero_phase = params["zero_phase"].as_bool().unwrap_or(false);
                let y = if zero_phase {
                    apply_filtfilt(&b, &a, &sig)?
                } else {
                    apply_iir(&b, &a, &sig)?
                };
                out["filtered"] = json!(y);
            }
            Ok(out)
        }
        "apply" => {
            let b = parse_f64_vec(params.get("b").ok_or_else(|| MathError::Parse("Provide 'b'.".into()))?, "b")?;
            let a = if let Some(av) = params.get("a") {
                parse_f64_vec(av, "a")?
            } else {
                vec![1.0]
            };
            let sig = parse_f64_vec(params.get("signal").ok_or_else(|| MathError::Parse("Provide 'signal'.".into()))?, "signal")?;
            let zero_phase = params["zero_phase"].as_bool().unwrap_or(false);
            let y = if zero_phase {
                apply_filtfilt(&b, &a, &sig)?
            } else {
                apply_iir(&b, &a, &sig)?
            };
            Ok(json!({ "zero_phase": zero_phase, "filtered": y }))
        }
        "freq_response" => {
            let b = parse_f64_vec(params.get("b").ok_or_else(|| MathError::Parse("Provide 'b'.".into()))?, "b")?;
            let a = if let Some(av) = params.get("a") {
                parse_f64_vec(av, "a")?
            } else {
                vec![1.0]
            };
            let n_freqs = params["n_freqs"].as_u64().unwrap_or(64).clamp(4, 512) as usize;
            let mut freqs = Vec::with_capacity(n_freqs);
            let mut mag = Vec::with_capacity(n_freqs);
            let mut mag_db = Vec::with_capacity(n_freqs);
            let mut phase_deg = Vec::with_capacity(n_freqs);
            for i in 0..n_freqs {
                let f = 0.5 * fs * (i as f64) / ((n_freqs - 1) as f64);
                let w = 2.0 * PI * f / fs;
                let h = eval_poly_z_inv(&b, w) / eval_poly_z_inv(&a, w);
                let m = h.norm();
                freqs.push(f);
                mag.push(m);
                mag_db.push(f64_to_json(20.0 * m.max(1e-20).log10()));
                phase_deg.push(h.arg().to_degrees());
            }
            Ok(json!({
                "sample_rate": fs,
                "frequencies": freqs,
                "magnitude": mag,
                "magnitude_db": mag_db,
                "phase_deg": phase_deg,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown digital_filter sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 4. Control Systems (Routh-Hurwitz, Transfer, Bode, State-Space)
// ============================================================

fn routh_hurwitz_exact(coeffs_desc: &[BigRational]) -> MathResult<Value> {
    if coeffs_desc.is_empty() {
        return Err(MathError::Dimension("Polynomial cannot be empty.".into()));
    }
    let start = coeffs_desc.iter().position(|c| !c.is_zero()).unwrap_or(coeffs_desc.len());
    let c = &coeffs_desc[start..];
    if c.is_empty() {
        return Err(MathError::Domain("Characteristic polynomial is identically zero.".into()));
    }
    let deg = c.len() - 1;
    if deg == 0 {
        return Ok(json!({
            "is_hurwitz_stable": true,
            "rhp_pole_count": 0,
            "routh_table": [[c[0].to_string()]],
        }));
    }
    let cols = c.len().div_ceil(2);
    let mut table = vec![vec![BigRational::zero(); cols]; deg + 1];
    for (i, coeff) in c.iter().enumerate() {
        if i % 2 == 0 {
            table[0][i / 2] = coeff.clone();
        } else {
            table[1][i / 2] = coeff.clone();
        }
    }
    let eps = BigRational::new(1.into(), 1_000_000.into());
    let mut zero_pivot_used = false;
    let mut zero_row_found = false;

    for r in 2..=deg {
        if table[r - 1].iter().all(Zero::is_zero) {
            zero_row_found = true;
            // Derivative of auxiliary polynomial from row r - 2
            let aux_deg = deg - (r - 2);
            for j in 0..cols {
                let p_exp = aux_deg as i64 - 2 * (j as i64);
                if p_exp > 0 {
                    table[r - 1][j] = &table[r - 2][j] * BigRational::from_integer(p_exp.into());
                } else {
                    table[r - 1][j] = BigRational::zero();
                }
            }
        }
        let piv = if table[r - 1][0].is_zero() {
            zero_pivot_used = true;
            eps.clone()
        } else {
            table[r - 1][0].clone()
        };
        for j in 0..(cols - 1) {
            let num = &piv * &table[r - 2][j + 1] - &table[r - 2][0] * &table[r - 1][j + 1];
            table[r][j] = num / &piv;
        }
    }

    let first_col: Vec<f64> = table
        .iter()
        .map(|row| row[0].to_f64().unwrap_or(0.0))
        .collect();
    let mut sign_changes = 0usize;
    let mut prev_sign = 0i8;
    for &v in &first_col {
        if v.abs() > 1e-18 {
            let s = if v > 0.0 { 1 } else { -1 };
            if prev_sign != 0 && s != prev_sign {
                sign_changes += 1;
            }
            prev_sign = s;
        }
    }
    let stable = sign_changes == 0 && !zero_row_found && !zero_pivot_used;

    Ok(json!({
        "degree": deg,
        "is_hurwitz_stable": stable,
        "rhp_pole_count": sign_changes,
        "special_case_zero_pivot": zero_pivot_used,
        "special_case_zero_row": zero_row_found,
        "first_column": table.iter().map(|r| r[0].to_string()).collect::<Vec<_>>(),
        "routh_table": table.iter().map(|r| r.iter().map(ToString::to_string).collect::<Vec<_>>()).collect::<Vec<_>>(),
    }))
}

fn poly_roots_desc(coeffs_desc: &[f64]) -> Vec<Complex64> {
    let start = coeffs_desc.iter().position(|c| c.abs() > 1e-14).unwrap_or(coeffs_desc.len());
    let c = &coeffs_desc[start..];
    if c.len() <= 1 {
        return Vec::new();
    }
    match c.len() - 1 {
        1 => vec![Complex64::new(-c[1] / c[0], 0.0)],
        2 => {
            let (a, b, d) = (c[0], c[1], c[2]);
            let disc = Complex64::new(b * b - 4.0 * a * d, 0.0).sqrt();
            vec![(-b + disc) / (2.0 * a), (-b - disc) / (2.0 * a)]
        }
        _ => {
            let asc: Vec<BigRational> = c
                .iter()
                .rev()
                .map(|&v| BigRational::from_float(v).unwrap_or_else(BigRational::zero))
                .collect();
            poly_complex_roots_durand_kerner(&Poly::from_coeffs(asc))
        }
    }
}

fn eval_poly_desc_c(coeffs: &[f64], s: Complex64) -> Complex64 {
    let mut acc = Complex64::new(0.0, 0.0);
    for &c in coeffs {
        acc = acc * s + c;
    }
    acc
}

fn op_control_system(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("routh_hurwitz").to_lowercase();
    match sub_op.as_str() {
        "routh_hurwitz" => {
            let arr = params["den"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'den' polynomial coefficients (descending powers of s).".into()))?;
            let coeffs: Vec<BigRational> = arr.iter().map(json_to_rational).collect::<MathResult<_>>()?;
            routh_hurwitz_exact(&coeffs)
        }
        "transfer_analysis" => {
            let num = parse_f64_vec(params.get("num").ok_or_else(|| MathError::Parse("Provide 'num'.".into()))?, "num")?;
            let den = parse_f64_vec(params.get("den").ok_or_else(|| MathError::Parse("Provide 'den'.".into()))?, "den")?;
            let den_rat: Vec<BigRational> = den
                .iter()
                .map(|&v| BigRational::from_float(v).unwrap_or_else(BigRational::zero))
                .collect();
            let routh = routh_hurwitz_exact(&den_rat)?;
            let poles = poly_roots_desc(&den);
            let zeros = poly_roots_desc(&num);
            let bibo_stable = poles.iter().all(|p| p.re < -1e-12);
            let dc_gain = if den.last().copied().unwrap_or(0.0).abs() > 1e-14 {
                f64_to_json(*num.last().unwrap() / *den.last().unwrap())
            } else {
                Value::String("Infinity".into())
            };

            let mut second_order = Value::Null;
            if den.len() == 3 && den[0].abs() > 1e-14 {
                let a1 = den[1] / den[0];
                let a0 = den[2] / den[0];
                if a0 > 0.0 {
                    let wn = a0.sqrt();
                    let zeta = a1 / (2.0 * wn);
                    second_order = json!({ "omega_n": wn, "damping_ratio_zeta": zeta });
                }
            }

            // Unit step response via controllable canonical form RK4
            let n = den.len().saturating_sub(1);
            let mut step_resp = Vec::new();
            if n >= 1 && num.len() <= den.len() && den[0].abs() > 1e-14 {
                let lead = den[0];
                let a_norm: Vec<f64> = den[1..].iter().map(|v| v / lead).collect();
                let mut b_pad = vec![0.0; den.len()];
                let offset = den.len() - num.len();
                for (i, &nv) in num.iter().enumerate() {
                    b_pad[offset + i] = nv / lead;
                }
                let d0 = b_pad[0];
                let c_vec: Vec<f64> = (0..n)
                    .map(|i| b_pad[n - i] - d0 * a_norm[n - 1 - i])
                    .collect();
                let t_final = params["t_final"].as_f64().unwrap_or(10.0);
                let steps = params["steps"].as_u64().unwrap_or(50).clamp(5, 500) as usize;
                let sub_steps = 10usize;
                let dt = t_final / ((steps * sub_steps) as f64);
                let mut state = vec![0.0; n];
                let rhs_fn = |x: &[f64]| -> Vec<f64> {
                    let mut dx = vec![0.0; n];
                    dx[..(n - 1)].copy_from_slice(&x[1..n]);
                    let mut last = 1.0; // unit step u(t)=1
                    for i in 0..n {
                        last -= a_norm[n - 1 - i] * x[i];
                    }
                    dx[n - 1] = last;
                    dx
                };
                for k in 0..=steps {
                    let y: f64 = c_vec.iter().zip(state.iter()).map(|(c, x)| c * x).sum::<f64>() + d0;
                    step_resp.push(json!({ "t": (k as f64) * t_final / (steps as f64), "y": y }));
                    if k < steps {
                        for _ in 0..sub_steps {
                            let k1 = rhs_fn(&state);
                            let s2: Vec<f64> = state.iter().zip(&k1).map(|(a, b)| a + 0.5 * dt * b).collect();
                            let k2 = rhs_fn(&s2);
                            let s3: Vec<f64> = state.iter().zip(&k2).map(|(a, b)| a + 0.5 * dt * b).collect();
                            let k3 = rhs_fn(&s3);
                            let s4: Vec<f64> = state.iter().zip(&k3).map(|(a, b)| a + dt * b).collect();
                            let k4 = rhs_fn(&s4);
                            for i in 0..n {
                                state[i] += dt * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]) / 6.0;
                            }
                        }
                    }
                }
            }

            let fmt_roots = |rs: &[Complex64]| -> Vec<Value> {
                rs.iter()
                    .map(|z| json!({ "re": if z.re.abs() < 1e-13 { 0.0 } else { z.re }, "im": if z.im.abs() < 1e-13 { 0.0 } else { z.im } }))
                    .collect()
            };
            Ok(json!({
                "poles": fmt_roots(&poles),
                "zeros": fmt_roots(&zeros),
                "bibo_stable": bibo_stable,
                "routh_hurwitz": routh,
                "dc_gain": dc_gain,
                "second_order_params": second_order,
                "step_response": step_resp,
            }))
        }
        "bode" => {
            let num = parse_f64_vec(params.get("num").ok_or_else(|| MathError::Parse("Provide 'num'.".into()))?, "num")?;
            let den = parse_f64_vec(params.get("den").ok_or_else(|| MathError::Parse("Provide 'den'.".into()))?, "den")?;
            let w_min = params["w_min"].as_f64().unwrap_or(0.01).max(1e-6);
            let w_max = params["w_max"].as_f64().unwrap_or(100.0).max(w_min * 1.1);
            let n_pts = params["n_points"].as_u64().unwrap_or(50).clamp(5, 500) as usize;
            let log_min = w_min.ln();
            let log_max = w_max.ln();
            let mut omega = Vec::with_capacity(n_pts);
            let mut mag_db = Vec::with_capacity(n_pts);
            let mut phase_deg = Vec::with_capacity(n_pts);
            let mut gain_margin_db: Option<f64> = None;
            let mut phase_margin_deg: Option<f64> = None;
            let mut prev_db: Option<f64> = None;
            let mut prev_ph: Option<f64> = None;

            for i in 0..n_pts {
                let w = (log_min + (log_max - log_min) * (i as f64) / ((n_pts - 1) as f64)).exp();
                let s = Complex64::new(0.0, w);
                let h = eval_poly_desc_c(&num, s) / eval_poly_desc_c(&den, s);
                let db = 20.0 * h.norm().max(1e-20).log10();
                let ph = h.arg().to_degrees();
                if let Some(pdb) = prev_db
                    && pdb >= 0.0
                    && db < 0.0
                    && phase_margin_deg.is_none()
                {
                    phase_margin_deg = Some(180.0 + ph);
                }
                if let Some(pph) = prev_ph
                    && ((pph > -180.0 && ph <= -180.0) || (pph < -180.0 && ph >= -180.0))
                    && gain_margin_db.is_none()
                {
                    gain_margin_db = Some(-db);
                }
                prev_db = Some(db);
                prev_ph = Some(ph);
                omega.push(w);
                mag_db.push(f64_to_json(db));
                phase_deg.push(ph);
            }
            Ok(json!({
                "omega": omega,
                "magnitude_db": mag_db,
                "phase_deg": phase_deg,
                "estimated_gain_margin_db": gain_margin_db.map(f64_to_json).unwrap_or(Value::Null),
                "estimated_phase_margin_deg": phase_margin_deg.map(f64_to_json).unwrap_or(Value::Null),
            }))
        }
        "state_space" => {
            let a = parse_f64_matrix(params.get("A").ok_or_else(|| MathError::Parse("Provide matrix 'A'.".into()))?)?;
            let b = parse_f64_matrix(params.get("B").ok_or_else(|| MathError::Parse("Provide matrix 'B'.".into()))?)?;
            let c = parse_f64_matrix(params.get("C").ok_or_else(|| MathError::Parse("Provide matrix 'C'.".into()))?)?;
            let n = a.nrows();
            if a.ncols() != n || b.nrows() != n || c.ncols() != n {
                return Err(MathError::Dimension("State-space dimensions require A:(n,n), B:(n,m), C:(p,n).".into()));
            }
            let eigs = a.complex_eigenvalues();
            let stable = eigs.iter().all(|e| e.re < -1e-12);

            // Controllability [B, AB, ..., A^(n-1)B]
            let m_in = b.ncols();
            let mut ctrl = DMatrix::<f64>::zeros(n, n * m_in);
            let mut cur_b = b.clone();
            for k in 0..n {
                ctrl.view_mut((0, k * m_in), (n, m_in)).copy_from(&cur_b);
                if k + 1 < n {
                    cur_b = &a * &cur_b;
                }
            }
            let ctrl_rank = ctrl.svd(false, false).rank(1e-9);

            // Observability [C; CA; ...; CA^(n-1)]
            let p_out = c.nrows();
            let mut obs = DMatrix::<f64>::zeros(n * p_out, n);
            let mut cur_c = c.clone();
            for k in 0..n {
                obs.view_mut((k * p_out, 0), (p_out, n)).copy_from(&cur_c);
                if k + 1 < n {
                    cur_c = &cur_c * &a;
                }
            }
            let obs_rank = obs.svd(false, false).rank(1e-9);

            let dc_gain = a.clone().try_inverse().map(|ainv| {
                let mut g = -(&c * ainv * &b);
                if let Some(dv) = params.get("D")
                    && let Ok(d) = parse_f64_matrix(dv)
                    && d.nrows() == g.nrows()
                    && d.ncols() == g.ncols()
                {
                    g += d;
                }
                (0..g.nrows())
                    .map(|i| (0..g.ncols()).map(|j| f64_to_json(g[(i, j)])).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            });

            Ok(json!({
                "state_dim": n,
                "eigenvalues": eigs.iter().map(|z| json!({ "re": z.re, "im": z.im })).collect::<Vec<_>>(),
                "is_stable": stable,
                "controllability_rank": ctrl_rank,
                "is_controllable": ctrl_rank == n,
                "observability_rank": obs_rank,
                "is_observable": obs_rank == n,
                "dc_gain": dc_gain,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown control_system sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 5. Discrete-Time Linear Kalman Filter
// ============================================================

fn op_kalman_filter(params: &Value) -> MathResult<Value> {
    let f_mat = parse_f64_matrix(params.get("F").ok_or_else(|| MathError::Parse("Provide 'F'.".into()))?)?;
    let h_mat = parse_f64_matrix(params.get("H").ok_or_else(|| MathError::Parse("Provide 'H'.".into()))?)?;
    let q_mat = parse_f64_matrix(params.get("Q").ok_or_else(|| MathError::Parse("Provide 'Q'.".into()))?)?;
    let r_mat = parse_f64_matrix(params.get("R").ok_or_else(|| MathError::Parse("Provide 'R'.".into()))?)?;
    let x0_v = parse_f64_vec(params.get("x0").ok_or_else(|| MathError::Parse("Provide 'x0'.".into()))?, "x0")?;
    let mut p = parse_f64_matrix(params.get("P0").ok_or_else(|| MathError::Parse("Provide 'P0'.".into()))?)?;
    let meas_arr = params["measurements"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'measurements' 2D array.".into()))?;

    let n = f_mat.nrows();
    let m = h_mat.nrows();
    if f_mat.ncols() != n
        || h_mat.ncols() != n
        || q_mat.nrows() != n
        || q_mat.ncols() != n
        || r_mat.nrows() != m
        || r_mat.ncols() != m
        || p.nrows() != n
        || p.ncols() != n
        || x0_v.len() != n
    {
        return Err(MathError::Dimension("Incompatible Kalman filter matrix dimensions.".into()));
    }
    let b_opt = params.get("B").map(parse_f64_matrix).transpose()?;
    if let Some(ref b) = b_opt
        && b.nrows() != n
    {
        return Err(MathError::Dimension("Control matrix B row count must match state dimension.".into()));
    }
    let controls = params.get("controls").and_then(Value::as_array);
    let mut x = DVector::from_vec(x0_v);
    let id = DMatrix::<f64>::identity(n, n);

    let mut states = Vec::with_capacity(meas_arr.len());
    let mut cov_diags = Vec::with_capacity(meas_arr.len());
    let mut innovations = Vec::with_capacity(meas_arr.len());
    let mut log_lik = 0.0;

    for (t, mv) in meas_arr.iter().enumerate() {
        let z = DVector::from_vec(parse_f64_vec(mv, "measurement")?);
        if z.len() != m {
            return Err(MathError::Dimension("Measurement vector length must match H rows.".into()));
        }
        // Predict
        let mut x_pred = &f_mat * &x;
        if let (Some(b), Some(ctrls)) = (&b_opt, controls)
            && let Some(uv) = ctrls.get(t)
        {
            let u = DVector::from_vec(parse_f64_vec(uv, "control")?);
            if u.len() != b.ncols() {
                return Err(MathError::Dimension("Control vector length must match B columns.".into()));
            }
            x_pred += b * u;
        }
        let p_pred = &f_mat * &p * f_mat.transpose() + &q_mat;

        // Update
        let innov = z - &h_mat * &x_pred;
        let s = &h_mat * &p_pred * h_mat.transpose() + &r_mat;
        let s_inv = s
            .clone()
            .try_inverse()
            .ok_or_else(|| MathError::Domain("Innovation covariance S is singular.".into()))?;
        let s_det = s.determinant().max(1e-30);
        log_lik += -0.5 * ((m as f64) * (2.0 * PI).ln() + s_det.ln() + (innov.transpose() * &s_inv * &innov)[(0, 0)]);

        let k_gain = &p_pred * h_mat.transpose() * s_inv;
        x = x_pred + &k_gain * &innov;
        p = (&id - &k_gain * &h_mat) * p_pred;

        states.push(x.iter().copied().collect::<Vec<_>>());
        cov_diags.push((0..n).map(|i| p[(i, i)]).collect::<Vec<_>>());
        innovations.push(innov.iter().copied().collect::<Vec<_>>());
    }

    Ok(json!({
        "steps": meas_arr.len(),
        "states": states,
        "covariance_diags": cov_diags,
        "innovations": innovations,
        "log_likelihood": log_lik,
    }))
}
