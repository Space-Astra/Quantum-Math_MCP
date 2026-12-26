//! Numerical Calculus, Adaptive Gauss-Kronrod Quadrature, Dormand-Prince RK45 ODE Solver,
//! FFT/IFFT Spectrum Analysis, and Symbolic/Numeric Integral Transforms (Laplace, Fourier).

use std::collections::HashMap;

use rand::{Rng, SeedableRng};
use rand::rngs::StdRng;
use rustfft::{FftPlanner, num_complex::Complex};
use serde_json::{Value, json};

use crate::cas::expr::{Expr, MathConst, format_f64_clean};
use crate::cas::format::{to_latex, to_pretty, to_wolfram};
use crate::cas::simplify::simplify;
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

// 15-point Gauss-Kronrod abscissae & weights on [-1, 1]
const GK_X: [f64; 8] = [
    0.0,
    0.20778495500789847,
    0.405_845_151_377_397_2,
    0.586_087_235_467_691_1,
    0.741_531_185_599_394_5,
    0.864_864_423_359_769_1,
    0.949_107_912_342_758_5,
    0.991_455_371_120_812_6,
];
const GK_W15: [f64; 8] = [
    0.20948214108472783,
    0.20443294007529889,
    0.19035057806478541,
    0.169_004_726_639_267_9,
    0.14065325971552592,
    0.10479001032225018,
    0.06309209262997855,
    0.02293532201052922,
];
const GK_W7: [f64; 4] = [
    0.417_959_183_673_469_4, // index 0 (x=0)
    0.381_830_050_505_118_9, // index 2
    0.27970539148927667,     // index 4
    0.129_484_966_168_869_7, // index 6
];

/// Adaptive 15-point Gauss-Kronrod quadrature on finite or infinite interval [a, b].
pub fn quad_adaptive(f: &dyn Fn(f64) -> MathResult<f64>, a: f64, b: f64, tol: f64) -> MathResult<(f64, f64)> {
    if a == b {
        return Ok((0.0, 0.0));
    }
    if a > b {
        let (v, e) = quad_adaptive(f, b, a, tol)?;
        return Ok((-v, e));
    }
    // Transform infinite intervals cleanly to finite [-pi/2, pi/2] or [0, 1]
    if a.is_infinite() && b.is_infinite() {
        let eps = 1e-9;
        let lim = std::f64::consts::FRAC_PI_2 - eps;
        let transformed = |t: f64| -> MathResult<f64> {
            let x = t.tan();
            let c = t.cos();
            let val = f(x)?;
            if !val.is_finite() { return Ok(0.0); }
            Ok(val / (c * c))
        };
        return gk_rec(&transformed, -lim, lim, tol, 0);
    }
    if b.is_infinite() {
        let transformed = |t: f64| -> MathResult<f64> {
            let denom = 1.0 - t;
            if denom.abs() < 1e-12 { return Ok(0.0); }
            let x = a + t / denom;
            let val = f(x)?;
            if !val.is_finite() { return Ok(0.0); }
            Ok(val / (denom * denom))
        };
        return gk_rec(&transformed, 0.0, 1.0 - 1e-11, tol, 0);
    }
    if a.is_infinite() {
        let transformed = |t: f64| -> MathResult<f64> {
            let denom = 1.0 - t;
            if denom.abs() < 1e-12 { return Ok(0.0); }
            let x = b - t / denom;
            let val = f(x)?;
            if !val.is_finite() { return Ok(0.0); }
            Ok(val / (denom * denom))
        };
        return gk_rec(&transformed, 0.0, 1.0 - 1e-11, tol, 0);
    }
    gk_rec(f, a, b, tol, 0)
}

fn gk_rec(f: &dyn Fn(f64) -> MathResult<f64>, a: f64, b: f64, tol: f64, depth: usize) -> MathResult<(f64, f64)> {
    let mid = 0.5 * (a + b);
    let half = 0.5 * (b - a);
    let f0 = f(mid)?;
    let mut i15 = GK_W15[0] * f0;
    let mut i7 = GK_W7[0] * f0;

    for k in 1..8 {
        let dx = half * GK_X[k];
        let fp = f(mid + dx)?;
        let fm = f(mid - dx)?;
        let fsum = fp + fm;
        i15 += GK_W15[k] * fsum;
        if k % 2 == 0 {
            i7 += GK_W7[k / 2] * fsum;
        }
    }
    let res15 = i15 * half;
    let res7 = i7 * half;
    let err = (res15 - res7).abs();

    if err <= tol.max(1e-13 * res15.abs()) || depth >= 16 || half.abs() < 1e-13 {
        return Ok((res15, err));
    }
    let (l_val, l_err) = gk_rec(f, a, mid, tol * 0.5, depth + 1)?;
    let (r_val, r_err) = gk_rec(f, mid, b, tol * 0.5, depth + 1)?;
    Ok((l_val + r_val, l_err + r_err))
}

/// 2D iterated numerical integration ∫_{a}^{b} ∫_{c}^{d} f(x, y) dy dx.
pub fn quad_2d(
    expr: &Expr,
    x_var: &str,
    x_bounds: (f64, f64),
    y_var: &str,
    y_bounds: (f64, f64),
    tol: f64,
) -> MathResult<(f64, f64)> {
    let outer = |x: f64| -> MathResult<f64> {
        let inner = |y: f64| -> MathResult<f64> {
            let mut env = HashMap::with_capacity(2);
            env.insert(x_var.to_string(), x);
            env.insert(y_var.to_string(), y);
            expr.eval_f64(&env)
        };
        let (v, _) = quad_adaptive(&inner, y_bounds.0, y_bounds.1, tol * 0.2)?;
        Ok(v)
    };
    quad_adaptive(&outer, x_bounds.0, x_bounds.1, tol)
}

/// Monte Carlo multi-dimensional numerical integration with reproducible seed & standard error.
pub fn monte_carlo_integrate(
    expr: &Expr,
    bounds: &[(String, f64, f64)],
    samples: usize,
    seed: u64,
) -> MathResult<Value> {
    let n = samples.clamp(100, 500_000);
    let mut rng = StdRng::seed_from_u64(seed);
    let mut vol = 1.0_f64;
    for &(_, lo, hi) in bounds {
        vol *= hi - lo;
    }
    let mut sum = 0.0_f64;
    let mut sum2 = 0.0_f64;
    let mut env = HashMap::with_capacity(bounds.len());
    for _ in 0..n {
        for (var, lo, hi) in bounds {
            env.insert(var.clone(), rng.gen_range(*lo..*hi));
        }
        let v = expr.eval_f64(&env)?;
        sum += v;
        sum2 += v * v;
    }
    let mean = sum / (n as f64);
    let var = (sum2 / (n as f64) - mean * mean).max(0.0);
    let est = vol * mean;
    let std_err = vol.abs() * (var / (n as f64)).sqrt();
    Ok(json!({
        "estimate": est,
        "std_error": std_err,
        "confidence_95": [est - 1.96 * std_err, est + 1.96 * std_err],
        "samples": n,
        "volume": vol,
    }))
}

/// Adaptive Dormand-Prince RK45 ODE IVP solver for coupled system dy_i/dt = rhs_i(t, y_0, ..., y_{m-1}).
pub fn solve_ode_rk45(
    rhs_exprs: &[Expr],
    t_var: &str,
    state_vars: &[String],
    t_span: (f64, f64),
    y0: &[f64],
    tol: f64,
    max_points: usize,
) -> MathResult<Value> {
    let m = rhs_exprs.len();
    if m == 0 || m != state_vars.len() || m != y0.len() {
        return Err(MathError::Dimension(
            "rhs_exprs, state_vars, and y0 must have identical non-zero length.".into(),
        ));
    }
    let (t0, tf) = t_span;
    if (tf - t0).abs() < 1e-15 {
        return Ok(json!({ "t": [t0], "y": [y0], "steps": 0 }));
    }
    let dir = if tf > t0 { 1.0 } else { -1.0 };
    let mut t = t0;
    let mut y = y0.to_vec();
    let mut h = dir * ((tf - t0).abs() / 100.0).clamp(1e-6, 0.1);
    let rtol = tol.clamp(1e-12, 1e-2);
    let atol = rtol * 1e-2;

    let eval_rhs = |tv: f64, yv: &[f64]| -> MathResult<Vec<f64>> {
        let mut env = HashMap::with_capacity(m + 1);
        env.insert(t_var.to_string(), tv);
        for (name, &val) in state_vars.iter().zip(yv.iter()) {
            env.insert(name.clone(), val);
        }
        rhs_exprs.iter().map(|e| e.eval_f64(&env)).collect()
    };

    let mut ts = vec![t];
    let mut ys = vec![y.clone()];
    let mut accepted = 0usize;
    let mut rejected = 0usize;

    for _ in 0..50_000 {
        if dir * (tf - t) <= 1e-13 {
            break;
        }
        if dir * (t + h - tf) > 0.0 {
            h = tf - t;
        }

        let k1 = eval_rhs(t, &y)?;
        let y2: Vec<f64> = (0..m).map(|i| y[i] + h * (1.0 / 5.0) * k1[i]).collect();
        let k2 = eval_rhs(t + h * (1.0 / 5.0), &y2)?;
        let y3: Vec<f64> = (0..m)
            .map(|i| y[i] + h * ((3.0 / 40.0) * k1[i] + (9.0 / 40.0) * k2[i]))
            .collect();
        let k3 = eval_rhs(t + h * (3.0 / 10.0), &y3)?;
        let y4: Vec<f64> = (0..m)
            .map(|i| y[i] + h * ((44.0 / 45.0) * k1[i] - (56.0 / 15.0) * k2[i] + (32.0 / 9.0) * k3[i]))
            .collect();
        let k4 = eval_rhs(t + h * (4.0 / 5.0), &y4)?;
        let y5: Vec<f64> = (0..m)
            .map(|i| {
                y[i] + h
                    * ((19372.0 / 6561.0) * k1[i] - (25360.0 / 2187.0) * k2[i]
                        + (64448.0 / 6561.0) * k3[i]
                        - (212.0 / 729.0) * k4[i])
            })
            .collect();
        let k5 = eval_rhs(t + h * (8.0 / 9.0), &y5)?;
        let y6: Vec<f64> = (0..m)
            .map(|i| {
                y[i] + h
                    * ((9017.0 / 3168.0) * k1[i] - (355.0 / 33.0) * k2[i]
                        + (46732.0 / 5247.0) * k3[i]
                        + (49.0 / 176.0) * k4[i]
                        - (5103.0 / 18656.0) * k5[i])
            })
            .collect();
        let k6 = eval_rhs(t + h, &y6)?;

        // 5th-order solution
        let y_new: Vec<f64> = (0..m)
            .map(|i| {
                y[i] + h
                    * ((35.0 / 384.0) * k1[i]
                        + (500.0 / 1113.0) * k3[i]
                        + (125.0 / 192.0) * k4[i]
                        - (2187.0 / 6784.0) * k5[i]
                        + (11.0 / 84.0) * k6[i])
            })
            .collect();
        let k7 = eval_rhs(t + h, &y_new)?;

        // 4th-order embedded error estimate
        let mut err_norm = 0.0_f64;
        for i in 0..m {
            let e_i = h
                * ((71.0 / 57600.0) * k1[i]
                    - (71.0 / 16695.0) * k3[i]
                    + (71.0 / 1920.0) * k4[i]
                    - (17253.0 / 339200.0) * k5[i]
                    + (22.0 / 525.0) * k6[i]
                    - (1.0 / 40.0) * k7[i]);
            let sc = atol + rtol * y[i].abs().max(y_new[i].abs());
            err_norm += (e_i / sc).powi(2);
        }
        err_norm = (err_norm / (m as f64)).sqrt();

        if err_norm <= 1.0 || h.abs() <= 1e-12 {
            t += h;
            y = y_new;
            ts.push(t);
            ys.push(y.clone());
            accepted += 1;
        } else {
            rejected += 1;
        }

        let factor = if err_norm == 0.0 {
            5.0
        } else {
            (0.9 * err_norm.powf(-0.2)).clamp(0.2, 5.0)
        };
        h *= factor;
    }

    // Downsample trajectory cleanly if > max_points
    let cap = max_points.clamp(10, 500);
    let (out_t, out_y) = if ts.len() > cap {
        let mut st = Vec::with_capacity(cap);
        let mut sy = Vec::with_capacity(cap);
        for k in 0..cap {
            let idx = (k * (ts.len() - 1)) / (cap - 1);
            st.push(ts[idx]);
            sy.push(ys[idx].clone());
        }
        (st, sy)
    } else {
        (ts, ys)
    };

    let final_state: HashMap<String, Value> = state_vars
        .iter()
        .zip(y.iter())
        .map(|(name, &val)| (name.clone(), f64_to_json(val)))
        .collect();

    Ok(json!({
        "method": "Dormand-Prince RK45 (adaptive)",
        "t_span": [t0, tf],
        "accepted_steps": accepted,
        "rejected_steps": rejected,
        "final_state": final_state,
        "t": out_t,
        "y": out_y,
    }))
}

/// Fast Fourier Transform (FFT / IFFT) using `rustfft`.
pub fn compute_fft(signal: &[f64], inverse: bool, sample_rate: Option<f64>) -> MathResult<Value> {
    let n = signal.len();
    if n == 0 {
        return Err(MathError::Dimension("Input signal cannot be empty.".into()));
    }
    if n > 131_072 {
        return Err(MathError::Safety("FFT length capped at 131,072 samples.".into()));
    }
    let mut planner = FftPlanner::<f64>::new();
    let fft = if inverse {
        planner.plan_fft_inverse(n)
    } else {
        planner.plan_fft_forward(n)
    };
    let mut buf: Vec<Complex<f64>> = signal.iter().map(|&x| Complex::new(x, 0.0)).collect();
    fft.process(&mut buf);
    if inverse {
        for c in &mut buf {
            *c /= n as f64;
        }
    }
    let magnitudes: Vec<f64> = buf.iter().map(|c| c.norm()).collect();
    let phases: Vec<f64> = buf.iter().map(|c| c.arg()).collect();

    let mut top_bins: Vec<(usize, f64)> = magnitudes
        .iter()
        .enumerate()
        .take((n / 2) + 1)
        .map(|(i, &m)| (i, m))
        .collect();
    top_bins.sort_by(|a, b| b.1.total_cmp(&a.1));
    let dominant: Vec<Value> = top_bins
        .into_iter()
        .take(5)
        .map(|(idx, mag)| {
            let freq = sample_rate.map(|sr| (idx as f64) * sr / (n as f64));
            json!({ "bin": idx, "frequency_hz": freq, "magnitude": mag })
        })
        .collect();

    let spectrum: Vec<Value> = buf
        .iter()
        .take(256)
        .map(|c| json!({"re": f64_to_json(c.re), "im": f64_to_json(c.im)}))
        .collect();

    Ok(json!({
        "length": n,
        "inverse": inverse,
        "spectrum_preview": spectrum,
        "magnitudes_preview": magnitudes.into_iter().take(256).collect::<Vec<_>>(),
        "phases_preview": phases.into_iter().take(256).collect::<Vec<_>>(),
        "dominant_frequencies": dominant,
    }))
}

/// Symbolic Laplace Transform L{f(t)}(s) covering standard engineering & physics pairs.
pub fn symbolic_laplace(expr: &Expr, t: &str, s: &str) -> MathResult<Value> {
    let e = simplify(expr);
    let l_expr = laplace_rec(&e, t, s)?;
    let simplified = simplify(&l_expr);
    Ok(json!({
        "transform": to_pretty(&simplified),
        "latex": to_latex(&simplified),
        "wolfram": to_wolfram(&simplified),
    }))
}

fn laplace_rec(expr: &Expr, t: &str, s: &str) -> MathResult<Expr> {
    let sv = Expr::sym(s);
    if !expr.contains_var(t) {
        // L{c} = c / s
        return Ok(simplify(&Expr::div(expr.clone(), sv)));
    }
    if let Expr::Add(terms) = expr {
        let mut out = Vec::new();
        for term in terms {
            out.push(laplace_rec(term, t, s)?);
        }
        return Ok(simplify(&Expr::Add(out)));
    }
    if let Expr::Mul(fs) = expr {
        let (consts, vars): (Vec<Expr>, Vec<Expr>) = fs.iter().cloned().partition(|f| !f.contains_var(t));
        if !consts.is_empty() {
            let v_expr = simplify(&Expr::Mul(vars));
            let lv = laplace_rec(&v_expr, t, s)?;
            let mut out = consts;
            out.push(lv);
            return Ok(simplify(&Expr::Mul(out)));
        }
        // Frequency shifting: e^(a*t) * g(t) -> G(s - a)
        for (idx, f) in fs.iter().enumerate() {
            if let Expr::Pow(b, e) = f
                && matches!(b.as_ref(), Expr::Const(MathConst::E))
                && let Some((a, b0)) = crate::cas::calculus::as_linear(e, t)
                && b0.is_zero()
            {
                let rest: Vec<Expr> = fs.iter().enumerate().filter(|(i, _)| *i != idx).map(|(_, x)| x.clone()).collect();
                let g = simplify(&Expr::Mul(rest));
                let lg = laplace_rec(&g, t, s)?;
                return Ok(simplify(&lg.subs_one(s, &simplify(&Expr::sub(sv, a)))));
            }
        }
    }
    if expr == &Expr::sym(t) {
        return Ok(Expr::pow(sv, Expr::int(-2)));
    }
    if let Expr::Pow(b, e) = expr {
        // t^n -> n! / s^(n+1)
        if b.as_ref() == &Expr::sym(t)
            && let Some(n) = e.as_i64()
            && (0..=50).contains(&n)
        {
            return Ok(simplify(&Expr::div(
                Expr::call("factorial", vec![Expr::int(n)]),
                Expr::pow(sv, Expr::int(n + 1)),
            )));
        }
        // e^(a*t) -> 1 / (s - a)
        if matches!(b.as_ref(), Expr::Const(MathConst::E))
            && let Some((a, b0)) = crate::cas::calculus::as_linear(e, t)
            && b0.is_zero()
        {
            return Ok(simplify(&Expr::pow(Expr::sub(sv, a), Expr::int(-1))));
        }
    }
    if let Expr::Call(name, args) = expr
        && args.len() == 1
        && let Some((w, b0)) = crate::cas::calculus::as_linear(&args[0], t)
        && b0.is_zero()
    {
        let s2 = Expr::pow(sv.clone(), Expr::int(2));
        let w2 = Expr::pow(w.clone(), Expr::int(2));
        return match name.as_str() {
            "sin" => Ok(simplify(&Expr::div(w, Expr::add(s2, w2)))),
            "cos" => Ok(simplify(&Expr::div(sv, Expr::add(s2, w2)))),
            "sinh" => Ok(simplify(&Expr::div(w, Expr::sub(s2, w2)))),
            "cosh" => Ok(simplify(&Expr::div(sv, Expr::sub(s2, w2)))),
            _ => Err(MathError::Unsupported(format!("Laplace transform of {name} not in symbolic table."))),
        };
    }
    Err(MathError::Unsupported(format!(
        "Symbolic Laplace transform not implemented for '{}'.",
        to_pretty(expr)
    )))
}

/// Numerical Laplace transform L{f(t)}(s) at real s > abscissa via adaptive quadrature on [0, oo).
pub fn numeric_laplace(expr: &Expr, t: &str, s_val: f64) -> MathResult<Value> {
    let integrand = |tv: f64| -> MathResult<f64> {
        let fv = expr.eval_at(t, tv)?;
        let e = (-s_val * tv).exp();
        if !e.is_finite() { return Ok(0.0); }
        Ok(fv * e)
    };
    let (val, err) = quad_adaptive(&integrand, 0.0, f64::INFINITY, 1e-9)?;
    Ok(json!({
        "s": s_val,
        "value": val,
        "formatted": format_f64_clean(val),
        "error_estimate": err,
    }))
}
