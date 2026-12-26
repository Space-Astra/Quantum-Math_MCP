//! Quantitative Finance, Derivatives Pricing, Portfolio Risk & Actuarial Science Engine (Pure Rust).
//!
//! Operations:
//! - `time_value_money`: NPV, IRR, MIRR, profitability index, loan/annuity payments, EAR & amortization
//! - `bond_pricing`: Bond price <-> YTM solver, Macaulay/Modified duration, convexity & DV01
//! - `option_pricing`: Black-Scholes-Merton prices, full Greeks, Implied Volatility & CRR Binomial (Euro/American)
//! - `portfolio_risk`: Markowitz GMV & Tangency portfolios, Gaussian & Historical VaR/CVaR, Sortino & Max Drawdown
//! - `actuarial_life`: Mortality/Gompertz-Makeham life tables, e_x, A_x, a_due_x & net level annual premium

use nalgebra::{DMatrix, DVector};
use serde_json::{Value, json};
use statrs::distribution::{Continuous, ContinuousCDF, Normal};

use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `financial_actuarial`.
pub fn dispatch_financial(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "time_value_money" => op_tvm(params),
        "bond_pricing" => op_bond(params),
        "option_pricing" => op_option(params),
        "portfolio_risk" => op_portfolio(params),
        "actuarial_life" => op_actuarial(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown financial_actuarial operation '{op}'. Supported: time_value_money, bond_pricing, option_pricing, portfolio_risk, actuarial_life."
        ))),
    }
}

fn std_normal() -> Normal {
    Normal::new(0.0, 1.0).expect("valid standard normal")
}

// ============================================================
// 1. Time Value of Money (NPV, IRR, MIRR, Loan Amortization)
// ============================================================

fn npv(cash_flows: &[f64], rate: f64) -> f64 {
    cash_flows
        .iter()
        .enumerate()
        .map(|(t, &cf)| cf / (1.0 + rate).powi(t as i32))
        .sum()
}

fn solve_irr(cash_flows: &[f64]) -> Option<f64> {
    let has_pos = cash_flows.iter().any(|&c| c > 0.0);
    let has_neg = cash_flows.iter().any(|&c| c < 0.0);
    if !(has_pos && has_neg) {
        return None;
    }
    // Scan for sign change bracket in (-0.99, 100.0)
    let mut grid: Vec<f64> = Vec::with_capacity(200);
    for i in 1..100 {
        grid.push(-1.0 + (i as f64) * 0.02); // -0.98 .. 0.98
    }
    for i in 0..100 {
        grid.push(1.0 + (i as f64) * (i as f64) * 0.01);
    }
    let mut bracket: Option<(f64, f64)> = None;
    let mut prev_r = grid[0];
    let mut prev_v = npv(cash_flows, prev_r);
    for &r in grid.iter().skip(1) {
        let v = npv(cash_flows, r);
        if prev_v.is_finite() && v.is_finite() && prev_v.signum() != v.signum() {
            bracket = Some((prev_r, r));
            break;
        }
        prev_r = r;
        prev_v = v;
    }
    let (mut lo, mut hi) = bracket?;
    let mut v_lo = npv(cash_flows, lo);
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let v_mid = npv(cash_flows, mid);
        if v_mid.abs() < 1e-12 || (hi - lo).abs() < 1e-12 {
            return Some(mid);
        }
        if v_lo.signum() == v_mid.signum() {
            lo = mid;
            v_lo = v_mid;
        } else {
            hi = mid;
        }
    }
    Some(0.5 * (lo + hi))
}

fn op_tvm(params: &Value) -> MathResult<Value> {
    if let Some(cf_arr) = params.get("cash_flows").and_then(Value::as_array) {
        let cfs: Vec<f64> = cf_arr
            .iter()
            .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("cash_flows must be numbers.".into())))
            .collect::<MathResult<_>>()?;
        if cfs.len() < 2 {
            return Err(MathError::Dimension("cash_flows requires at least 2 entries.".into()));
        }
        let rate = params["rate"].as_f64().unwrap_or(0.08);
        if rate <= -1.0 {
            return Err(MathError::Domain("Discount rate must be > -1.".into()));
        }
        let npv_val = npv(&cfs, rate);
        let pv_inflows: f64 = cfs
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c > 0.0)
            .map(|(t, &c)| c / (1.0 + rate).powi(t as i32))
            .sum();
        let pv_outflows: f64 = cfs
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c < 0.0)
            .map(|(t, &c)| -c / (1.0 + rate).powi(t as i32))
            .sum();
        let pi = if pv_outflows > 0.0 {
            Some(pv_inflows / pv_outflows)
        } else {
            None
        };
        let irr = solve_irr(&cfs);

        let fin_r = params["finance_rate"].as_f64().unwrap_or(rate);
        let reinv_r = params["reinvest_rate"].as_f64().unwrap_or(rate);
        let n = (cfs.len() - 1) as f64;
        let fv_pos: f64 = cfs
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c > 0.0)
            .map(|(t, &c)| c * (1.0 + reinv_r).powf(n - (t as f64)))
            .sum();
        let pv_neg: f64 = cfs
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c < 0.0)
            .map(|(t, &c)| -c / (1.0 + fin_r).powi(t as i32))
            .sum();
        let mirr = if pv_neg > 0.0 && fv_pos > 0.0 {
            Some((fv_pos / pv_neg).powf(1.0 / n) - 1.0)
        } else {
            None
        };

        return Ok(json!({
            "mode": "cash_flows",
            "discount_rate": rate,
            "npv": npv_val,
            "profitability_index": pi.map(f64_to_json).unwrap_or(Value::Null),
            "irr": irr.map(f64_to_json).unwrap_or(Value::Null),
            "mirr": mirr.map(f64_to_json).unwrap_or(Value::Null),
        }));
    }

    let principal = params["principal"]
        .as_f64()
        .ok_or_else(|| MathError::Parse("Provide either 'cash_flows' or 'principal'.".into()))?;
    let annual_rate = params["rate"]
        .as_f64()
        .ok_or_else(|| MathError::Parse("Provide annual 'rate'.".into()))?;
    let periods = params["periods"]
        .as_u64()
        .ok_or_else(|| MathError::Parse("Provide integer 'periods'.".into()))?
        .clamp(1, 1200) as usize;
    let m = params["payments_per_year"].as_u64().unwrap_or(12).max(1) as f64;
    let r = annual_rate / m;
    let payment = if r.abs() < 1e-14 {
        principal / (periods as f64)
    } else {
        principal * r / (1.0 - (1.0 + r).powi(-(periods as i32)))
    };
    let total_paid = payment * (periods as f64);
    let total_interest = total_paid - principal;
    let ear = (1.0 + r).powf(m) - 1.0;

    let mut balance = principal;
    let mut schedule = Vec::new();
    for p in 1..=periods {
        let interest = balance * r;
        let prin_paid = payment - interest;
        balance = (balance - prin_paid).max(0.0);
        if p <= 24 || p == periods {
            schedule.push(json!({
                "period": p,
                "payment": payment,
                "interest": interest,
                "principal": prin_paid,
                "remaining_balance": balance,
            }));
        }
    }

    Ok(json!({
        "mode": "loan_amortization",
        "principal": principal,
        "annual_rate": annual_rate,
        "periods": periods,
        "periodic_payment": payment,
        "total_paid": total_paid,
        "total_interest": total_interest,
        "effective_annual_rate": ear,
        "continuous_rate": (1.0 + r).ln() * m,
        "schedule_sample": schedule,
    }))
}

// ============================================================
// 2. Bond Pricing, YTM, Duration & Convexity
// ============================================================

fn bond_price_and_sens(face: f64, coupon_rate: f64, years: f64, freq: usize, ytm: f64) -> (f64, f64, f64, f64) {
    let f = freq as f64;
    let n = (years * f).round().max(1.0) as usize;
    let c = face * coupon_rate / f;
    let y = ytm / f;
    let mut price = 0.0;
    let mut mac_num = 0.0;
    let mut conv_num = 0.0;
    for k in 1..=n {
        let cf = if k == n { c + face } else { c };
        let df = (1.0 + y).powi(-(k as i32));
        let pv = cf * df;
        price += pv;
        mac_num += ((k as f64) / f) * pv;
        conv_num += (k as f64) * ((k + 1) as f64) * pv / (f * f * (1.0 + y).powi(2));
    }
    let mac_dur = mac_num / price;
    let mod_dur = mac_dur / (1.0 + y);
    let convexity = conv_num / price;
    (price, mac_dur, mod_dur, convexity)
}

fn op_bond(params: &Value) -> MathResult<Value> {
    let face = params["face"].as_f64().unwrap_or(1000.0);
    let coupon_rate = params["coupon_rate"].as_f64().unwrap_or(0.05);
    let years = params["maturity_years"]
        .as_f64()
        .ok_or_else(|| MathError::Parse("Provide 'maturity_years'.".into()))?;
    if years <= 0.0 {
        return Err(MathError::Domain("maturity_years must be > 0.".into()));
    }
    let freq = params["freq"].as_u64().unwrap_or(2).clamp(1, 12) as usize;

    let ytm = if let Some(y) = params["ytm"].as_f64() {
        y
    } else if let Some(target_p) = params["price"].as_f64() {
        let mut lo = -0.5;
        let mut hi = 2.0;
        let mut f_lo = bond_price_and_sens(face, coupon_rate, years, freq, lo).0 - target_p;
        for _ in 0..120 {
            let mid = 0.5 * (lo + hi);
            let f_mid = bond_price_and_sens(face, coupon_rate, years, freq, mid).0 - target_p;
            if f_mid.abs() < 1e-11 || (hi - lo).abs() < 1e-12 {
                lo = mid;
                hi = mid;
                break;
            }
            if f_lo.signum() == f_mid.signum() {
                lo = mid;
                f_lo = f_mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    } else {
        return Err(MathError::Parse("Provide either 'ytm' or 'price'.".into()));
    };

    let (price, mac_dur, mod_dur, convexity) = bond_price_and_sens(face, coupon_rate, years, freq, ytm);
    Ok(json!({
        "face": face,
        "coupon_rate": coupon_rate,
        "maturity_years": years,
        "freq": freq,
        "price": price,
        "ytm": ytm,
        "macaulay_duration": mac_dur,
        "modified_duration": mod_dur,
        "convexity": convexity,
        "dv01": price * mod_dur * 1e-4,
    }))
}

// ============================================================
// 3. Option Pricing (Black-Scholes-Merton, IV, CRR Binomial)
// ============================================================

fn bsm_price_greeks(s: f64, k: f64, t: f64, r: f64, q: f64, sigma: f64) -> Value {
    let norm = std_normal();
    let sqrt_t = t.sqrt();
    let d1 = ((s / k).ln() + (r - q + 0.5 * sigma * sigma) * t) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;
    let eq_t = (-q * t).exp();
    let er_t = (-r * t).exp();
    let nd1 = norm.cdf(d1);
    let nd2 = norm.cdf(d2);
    let n_neg_d1 = norm.cdf(-d1);
    let n_neg_d2 = norm.cdf(-d2);
    let pdf_d1 = norm.pdf(d1);

    let call = s * eq_t * nd1 - k * er_t * nd2;
    let put = k * er_t * n_neg_d2 - s * eq_t * n_neg_d1;
    let gamma = eq_t * pdf_d1 / (s * sigma * sqrt_t);
    let vega = s * eq_t * pdf_d1 * sqrt_t;
    let theta_call = -(s * eq_t * pdf_d1 * sigma) / (2.0 * sqrt_t) - r * k * er_t * nd2 + q * s * eq_t * nd1;
    let theta_put = -(s * eq_t * pdf_d1 * sigma) / (2.0 * sqrt_t) + r * k * er_t * n_neg_d2 - q * s * eq_t * n_neg_d1;
    let parity_diff = (call - put) - (s * eq_t - k * er_t);

    json!({
        "call": call,
        "put": put,
        "d1": d1,
        "d2": d2,
        "put_call_parity_error": parity_diff,
        "greeks": {
            "delta_call": eq_t * nd1,
            "delta_put": eq_t * (nd1 - 1.0),
            "gamma": gamma,
            "vega": vega,
            "theta_call": theta_call,
            "theta_put": theta_put,
            "rho_call": k * t * er_t * nd2,
            "rho_put": -k * t * er_t * n_neg_d2,
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn crr_binomial(s: f64, k: f64, t: f64, r: f64, q: f64, sigma: f64, is_call: bool, american: bool, steps: usize) -> f64 {
    let dt = t / (steps as f64);
    let u = (sigma * dt.sqrt()).exp();
    let d = 1.0 / u;
    let p = (((r - q) * dt).exp() - d) / (u - d);
    let disc = (-r * dt).exp();
    let mut vals: Vec<f64> = (0..=steps)
        .map(|i| {
            let st = s * u.powi(i as i32) * d.powi((steps - i) as i32);
            if is_call { (st - k).max(0.0) } else { (k - st).max(0.0) }
        })
        .collect();
    for step in (0..steps).rev() {
        for i in 0..=step {
            let hold = disc * (p * vals[i + 1] + (1.0 - p) * vals[i]);
            vals[i] = if american {
                let st = s * u.powi(i as i32) * d.powi((step - i) as i32);
                let ex = if is_call { (st - k).max(0.0) } else { (k - st).max(0.0) };
                hold.max(ex)
            } else {
                hold
            };
        }
    }
    vals[0]
}

fn solve_implied_vol(s: f64, k: f64, t: f64, r: f64, q: f64, target: f64, is_call: bool) -> MathResult<f64> {
    let key = if is_call { "call" } else { "put" };
    let price = |sig: f64| bsm_price_greeks(s, k, t, r, q, sig)[key].as_f64().unwrap_or(f64::NAN);
    let (mut lo, mut hi) = (1e-5, 5.0);
    let mut f_lo = price(lo) - target;
    let f_hi = price(hi) - target;
    if f_lo.signum() == f_hi.signum() {
        return Err(MathError::Domain("Market price is outside arbitrage bounds for IV in [1e-5, 5.0].".into()));
    }
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let f_mid = price(mid) - target;
        if f_mid.abs() < 1e-11 || (hi - lo).abs() < 1e-12 {
            return Ok(mid);
        }
        if f_lo.signum() == f_mid.signum() {
            lo = mid;
            f_lo = f_mid;
        } else {
            hi = mid;
        }
    }
    Ok(0.5 * (lo + hi))
}

fn op_option(params: &Value) -> MathResult<Value> {
    let s = params["spot"].as_f64().ok_or_else(|| MathError::Parse("Provide 'spot' S.".into()))?;
    let k = params["strike"].as_f64().ok_or_else(|| MathError::Parse("Provide 'strike' K.".into()))?;
    let t = params["time"].as_f64().ok_or_else(|| MathError::Parse("Provide 'time' T (years).".into()))?;
    let r = params["rate"].as_f64().ok_or_else(|| MathError::Parse("Provide risk-free 'rate' r.".into()))?;
    let q = params["dividend"].as_f64().unwrap_or(0.0);
    if s <= 0.0 || k <= 0.0 || t <= 0.0 {
        return Err(MathError::Domain("spot, strike, and time must be > 0.".into()));
    }
    let opt_type = params["option_type"].as_str().unwrap_or("both").to_lowercase();
    let is_call = opt_type != "put";
    let style = params["style"].as_str().unwrap_or("european").to_lowercase();
    let steps = params["steps"].as_u64().unwrap_or(100).clamp(1, 1000) as usize;

    let mut implied_vol = None;
    let sigma = if let Some(mp) = params["market_price"].as_f64() {
        let iv = solve_implied_vol(s, k, t, r, q, mp, is_call)?;
        implied_vol = Some(iv);
        iv
    } else {
        let sig = params["volatility"].as_f64().ok_or_else(|| MathError::Parse("Provide 'volatility' or 'market_price'.".into()))?;
        if sig <= 0.0 {
            return Err(MathError::Domain("volatility must be > 0.".into()));
        }
        sig
    };

    let mut out = bsm_price_greeks(s, k, t, r, q, sigma);
    out["volatility"] = json!(sigma);
    out["style"] = json!(style);
    if let Some(iv) = implied_vol {
        out["implied_volatility"] = json!(iv);
    }
    let american = style == "american";
    out["crr_binomial_call"] = json!(crr_binomial(s, k, t, r, q, sigma, true, american, steps));
    out["crr_binomial_put"] = json!(crr_binomial(s, k, t, r, q, sigma, false, american, steps));
    out["binomial_steps"] = json!(steps);
    Ok(out)
}

// ============================================================
// 4. Portfolio Optimization & Risk (Markowitz, VaR, CVaR, Sortino, MDD)
// ============================================================

fn op_portfolio(params: &Value) -> MathResult<Value> {
    let mut out = serde_json::Map::new();
    let rf = params["risk_free_rate"].as_f64().unwrap_or(0.0);
    let conf = params["confidence"].as_f64().unwrap_or(0.95).clamp(0.5, 0.9999);

    if let (Some(mu_v), Some(cov_v)) = (
        params.get("expected_returns").and_then(Value::as_array),
        params.get("covariance").and_then(Value::as_array),
    ) {
        let n = mu_v.len();
        if n == 0 || cov_v.len() != n {
            return Err(MathError::Dimension("expected_returns and covariance dimensions must match.".into()));
        }
        let mu = DVector::from_vec(
            mu_v.iter()
                .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("Returns must be numeric.".into())))
                .collect::<MathResult<Vec<_>>>()?,
        );
        let mut flat = Vec::with_capacity(n * n);
        for row in cov_v {
            let ca = row.as_array().ok_or_else(|| MathError::Parse("Covariance rows must be arrays.".into()))?;
            if ca.len() != n {
                return Err(MathError::Dimension("Covariance matrix must be square.".into()));
            }
            for c in ca {
                flat.push(c.as_f64().ok_or_else(|| MathError::Parse("Covariance entries must be numeric.".into()))?);
            }
        }
        let cov = DMatrix::from_row_slice(n, n, &flat);
        let cov_inv = cov
            .clone()
            .try_inverse()
            .ok_or_else(|| MathError::Domain("Covariance matrix is singular.".into()))?;
        let ones = DVector::from_element(n, 1.0);
        let inv_ones = &cov_inv * &ones;
        let denom_gmv = ones.dot(&inv_ones);
        let w_gmv = &inv_ones / denom_gmv;
        let ret_gmv = mu.dot(&w_gmv);
        let vol_gmv = (w_gmv.dot(&(&cov * &w_gmv))).max(0.0).sqrt();

        let excess = &mu - &ones * rf;
        let inv_ex = &cov_inv * &excess;
        let denom_tan = ones.dot(&inv_ex);
        let tangency = if denom_tan.abs() > 1e-12 {
            let w_tan = &inv_ex / denom_tan;
            let ret_tan = mu.dot(&w_tan);
            let vol_tan = (w_tan.dot(&(&cov * &w_tan))).max(0.0).sqrt();
            json!({
                "weights": w_tan.iter().copied().collect::<Vec<_>>(),
                "expected_return": ret_tan,
                "volatility": vol_tan,
                "sharpe_ratio": if vol_tan > 0.0 { (ret_tan - rf) / vol_tan } else { 0.0 },
            })
        } else {
            Value::Null
        };

        out.insert(
            "gmv_portfolio".into(),
            json!({
                "weights": w_gmv.iter().copied().collect::<Vec<_>>(),
                "expected_return": ret_gmv,
                "volatility": vol_gmv,
                "sharpe_ratio": if vol_gmv > 0.0 { (ret_gmv - rf) / vol_gmv } else { 0.0 },
            }),
        );
        out.insert("tangency_portfolio".into(), tangency);

        let w = if let Some(wv) = params.get("weights").and_then(Value::as_array) {
            if wv.len() != n {
                return Err(MathError::Dimension("weights length must match expected_returns.".into()));
            }
            DVector::from_vec(
                wv.iter()
                    .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("Weights must be numeric.".into())))
                    .collect::<MathResult<Vec<_>>>()?,
            )
        } else {
            DVector::from_element(n, 1.0 / (n as f64))
        };
        let p_ret = mu.dot(&w);
        let p_vol = (w.dot(&(&cov * &w))).max(0.0).sqrt();
        let norm = std_normal();
        let z = norm.inverse_cdf(conf);
        let var_g = -(p_ret - z * p_vol);
        let cvar_g = -p_ret + p_vol * norm.pdf(z) / (1.0 - conf);
        out.insert(
            "portfolio".into(),
            json!({
                "weights": w.iter().copied().collect::<Vec<_>>(),
                "expected_return": p_ret,
                "volatility": p_vol,
                "sharpe_ratio": if p_vol > 0.0 { (p_ret - rf) / p_vol } else { 0.0 },
                "gaussian_var": var_g,
                "gaussian_cvar": cvar_g,
            }),
        );
    }

    if let Some(ret_arr) = params.get("returns_series").and_then(Value::as_array) {
        let rets: Vec<f64> = ret_arr
            .iter()
            .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("returns_series must be numeric.".into())))
            .collect::<MathResult<_>>()?;
        if rets.len() < 2 {
            return Err(MathError::Dimension("returns_series requires >= 2 entries.".into()));
        }
        let mut sorted = rets.clone();
        sorted.sort_by(f64::total_cmp);
        let cut = ((1.0 - conf) * (sorted.len() as f64)).floor() as usize;
        let idx = cut.min(sorted.len() - 1);
        let hist_var = -sorted[idx];
        let tail = &sorted[..=idx];
        let hist_cvar = -(tail.iter().sum::<f64>() / (tail.len() as f64));
        let mean_r = rets.iter().sum::<f64>() / (rets.len() as f64);
        let down_dev = (rets
            .iter()
            .map(|&r| (r - rf).min(0.0).powi(2))
            .sum::<f64>()
            / (rets.len() as f64))
            .sqrt();
        let mut equity = 1.0;
        let mut peak = 1.0;
        let mut max_dd = 0.0_f64;
        for &r in &rets {
            equity *= 1.0 + r;
            if equity > peak {
                peak = equity;
            }
            max_dd = max_dd.max((peak - equity) / peak);
        }
        out.insert(
            "historical_risk".into(),
            json!({
                "confidence": conf,
                "historical_var": hist_var,
                "historical_cvar": hist_cvar,
                "mean_return": mean_r,
                "sortino_ratio": if down_dev > 0.0 { (mean_r - rf) / down_dev } else { 0.0 },
                "max_drawdown": max_dd,
            }),
        );
    }

    if out.is_empty() {
        return Err(MathError::Parse("Provide expected_returns+covariance and/or returns_series.".into()));
    }
    Ok(Value::Object(out))
}

// ============================================================
// 5. Actuarial Life Contingencies (A_x, a_due_x, Net Premium)
// ============================================================

fn op_actuarial(params: &Value) -> MathResult<Value> {
    let age = params["age"].as_u64().unwrap_or(40) as usize;
    let i_rate = params["interest_rate"].as_f64().unwrap_or(0.04);
    if i_rate <= -1.0 {
        return Err(MathError::Domain("interest_rate must be > -1.".into()));
    }
    let v = 1.0 / (1.0 + i_rate);
    let d_disc = i_rate / (1.0 + i_rate);

    let qs: Vec<f64> = if let Some(arr) = params.get("mortality_rates").and_then(Value::as_array) {
        arr.iter()
            .map(|x| {
                let f = x.as_f64().ok_or_else(|| MathError::Parse("mortality_rates must be numeric.".into()))?;
                Ok(f.clamp(0.0, 1.0))
            })
            .collect::<MathResult<_>>()?
    } else {
        // Gompertz-Makeham law: mu(x) = a + b * c^x -> q_x = 1 - exp(-integral)
        let a = params["a"].as_f64().unwrap_or(0.00022);
        let b = params["b"].as_f64().unwrap_or(2.7e-6);
        let c = params["c"].as_f64().unwrap_or(1.124);
        let max_age = params["max_age"].as_u64().unwrap_or(110) as usize;
        if age >= max_age {
            return Err(MathError::Domain("age must be < max_age.".into()));
        }
        (age..max_age)
            .map(|x| {
                let mu = a + b * c.powi(x as i32);
                let q = 1.0 - (-mu).exp();
                if x == max_age - 1 { 1.0 } else { q.clamp(0.0, 1.0) }
            })
            .collect()
    };

    let n = params["term"]
        .as_u64()
        .map(|t| (t as usize).min(qs.len()))
        .unwrap_or(qs.len());
    if n == 0 {
        return Err(MathError::Dimension("Empty mortality horizon.".into()));
    }

    let is_whole_life = params.get("term").is_none();
    let mut t_p_x = 1.0; // survival probability _t p_x
    let mut e_x = 0.0;
    let mut a_ins = 0.0;
    let mut a_due = 0.0;
    for (t, &q) in qs.iter().enumerate().take(n) {
        a_due += v.powi(t as i32) * t_p_x;
        a_ins += v.powi((t + 1) as i32) * t_p_x * q;
        let next_p = t_p_x * (1.0 - q);
        e_x += next_p;
        t_p_x = next_p;
    }

    let net_premium = if a_due > 0.0 { a_ins / a_due } else { 0.0 };
    let identity_residual = if is_whole_life && (t_p_x < 1e-12) {
        Some((a_ins + d_disc * a_due) - 1.0)
    } else {
        None
    };

    Ok(json!({
        "age": age,
        "term": if is_whole_life { json!("whole_life") } else { json!(n) },
        "interest_rate": i_rate,
        "curtate_life_expectancy": e_x,
        "insurance_apv_Ax": a_ins,
        "annuity_due_apv": a_due,
        "net_level_annual_premium": net_premium,
        "endowment_survival_prob": t_p_x,
        "identity_Ax_plus_d_adue_minus_1": identity_residual,
    }))
}
