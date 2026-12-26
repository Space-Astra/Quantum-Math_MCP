//! Biology, Chemistry & Bioinformatics Mathematics Engine (Pure Rust).
//!
//! Operations:
//! - `stoichiometry_balance`: Exact BigRational nullspace chemical equation balancing & IUPAC molar masses
//! - `chemical_kinetics_eq`: Arrhenius, Michaelis-Menten (+ fit), exact Acid-Base pH/Buffer & Nernst equation
//! - `epidemiology_sir`: RK4 SIR/SEIR/SIS compartmental ODE simulator, R_0 & herd immunity threshold
//! - `population_genetics`: Hardy-Weinberg χ² test & Leslie age-structured population matrix
//! - `sequence_alignment`: Needleman-Wunsch global / Smith-Waterman local DP alignment, GC content & entropy

use std::collections::{BTreeMap, HashMap};

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{Signed, Zero};
use serde_json::{Value, json};
use statrs::distribution::{ChiSquared, ContinuousCDF};

use crate::engines::linalg::{exact_nullspace, parse_f64_matrix};
use crate::engines::optimization::nelder_mead;
use crate::safety::{MathError, MathResult};

const R_GAS: f64 = 8.314_462_618;
const FARADAY: f64 = 96_485.332_12;

/// Master dispatcher for `bio_chem_math`.
pub fn dispatch_bio_chem(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "stoichiometry_balance" => op_stoichiometry(params),
        "chemical_kinetics_eq" => op_kinetics_eq(params),
        "epidemiology_sir" => op_sir(params),
        "population_genetics" => op_pop_genetics(params),
        "sequence_alignment" => op_alignment(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown bio_chem_math operation '{op}'. Supported: stoichiometry_balance, chemical_kinetics_eq, epidemiology_sir, population_genetics, sequence_alignment."
        ))),
    }
}

// ============================================================
// 1. Chemical Equation Balancing (Exact BigRational Nullspace)
// ============================================================

fn atomic_mass(sym: &str) -> Option<f64> {
    Some(match sym {
        "H" => 1.008, "He" => 4.0026, "Li" => 6.94, "Be" => 9.0122, "B" => 10.81,
        "C" => 12.011, "N" => 14.007, "O" => 15.999, "F" => 18.998, "Ne" => 20.18,
        "Na" => 22.99, "Mg" => 24.305, "Al" => 26.982, "Si" => 28.085, "P" => 30.974,
        "S" => 32.06, "Cl" => 35.45, "Ar" => 39.948, "K" => 39.098, "Ca" => 40.078,
        "Sc" => 44.956, "Ti" => 47.867, "V" => 50.942, "Cr" => 51.996, "Mn" => 54.938,
        "Fe" => 55.845, "Co" => 58.933, "Ni" => 58.693, "Cu" => 63.546, "Zn" => 65.38,
        "Ga" => 69.723, "Ge" => 72.63, "As" => 74.922, "Se" => 78.971, "Br" => 79.904,
        "Kr" => 83.798, "Rb" => 85.468, "Sr" => 87.62, "Y" => 88.906, "Zr" => 91.224,
        "Mo" => 95.95, "Ag" => 107.87, "Cd" => 112.41, "In" => 114.82, "Sn" => 118.71,
        "Sb" => 121.76, "Te" => 127.6, "I" => 126.9, "Xe" => 131.29, "Cs" => 132.91,
        "Ba" => 137.33, "Pt" => 195.08, "Au" => 196.97, "Hg" => 200.59, "Pb" => 207.2,
        "Bi" => 208.98, "U" => 238.03,
        _ => return None,
    })
}

fn parse_formula(s: &str) -> MathResult<BTreeMap<String, i64>> {
    let bytes = s.trim().as_bytes();
    let mut stack: Vec<BTreeMap<String, i64>> = vec![BTreeMap::new()];
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '(' || ch == '[' {
            stack.push(BTreeMap::new());
            i += 1;
        } else if ch == ')' || ch == ']' {
            if stack.len() < 2 {
                return Err(MathError::Parse(format!("Unmatched '{ch}' in formula '{s}'.")));
            }
            i += 1;
            let num_start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let mult: i64 = if i > num_start {
                s[num_start..i].parse().unwrap_or(1)
            } else {
                1
            };
            let group = stack.pop().unwrap();
            let top = stack.last_mut().unwrap();
            for (el, cnt) in group {
                *top.entry(el).or_insert(0) += cnt * mult;
            }
        } else if ch.is_ascii_uppercase() {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_lowercase() {
                i += 1;
            }
            let elem = s[start..i].to_string();
            let num_start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let cnt: i64 = if i > num_start {
                s[num_start..i].parse().unwrap_or(1)
            } else {
                1
            };
            let top = stack.last_mut().unwrap();
            *top.entry(elem).or_insert(0) += cnt;
        } else {
            return Err(MathError::Parse(format!("Unexpected character '{ch}' in formula '{s}'.")));
        }
    }
    if stack.len() != 1 {
        return Err(MathError::Parse(format!("Unclosed group in formula '{s}'.")));
    }
    Ok(stack.pop().unwrap())
}

fn op_stoichiometry(params: &Value) -> MathResult<Value> {
    let eq = params["equation"]
        .as_str()
        .ok_or_else(|| MathError::Parse("Provide chemical 'equation' e.g. 'Fe + O2 -> Fe2O3'.".into()))?;
    let (lhs_s, rhs_s) = eq
        .split_once("->")
        .or_else(|| eq.split_once("=>"))
        .or_else(|| eq.split_once('='))
        .ok_or_else(|| MathError::Parse("Equation must contain '->', '=>', or '='.".into()))?;

    let reactants: Vec<String> = lhs_s.split('+').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let products: Vec<String> = rhs_s.split('+').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if reactants.is_empty() || products.is_empty() {
        return Err(MathError::Parse("Both reactants and products must be non-empty.".into()));
    }

    let n_r = reactants.len();
    let n_all = n_r + products.len();
    let mut parsed = Vec::with_capacity(n_all);
    let mut elem_set = BTreeMap::<String, usize>::new();
    for sp in reactants.iter().chain(products.iter()) {
        let map = parse_formula(sp)?;
        for el in map.keys() {
            let next_idx = elem_set.len();
            elem_set.entry(el.clone()).or_insert(next_idx);
        }
        parsed.push(map);
    }

    let n_el = elem_set.len();
    let mut mat = vec![vec![BigRational::zero(); n_all]; n_el];
    for (col, map) in parsed.iter().enumerate() {
        let sign = if col < n_r { 1i64 } else { -1i64 };
        for (el, &cnt) in map {
            let row = elem_set[el];
            mat[row][col] = BigRational::from_integer(BigInt::from(sign * cnt));
        }
    }

    let ns = exact_nullspace(&mat);
    if ns.is_empty() {
        return Err(MathError::Domain("No non-trivial balance exists for this equation.".into()));
    }
    let vec_r = &ns[0];
    let lcm_den = vec_r.iter().fold(BigInt::from(1), |acc, r| acc.lcm(r.denom()));
    let mut ints: Vec<BigInt> = vec_r.iter().map(|r| r.numer() * (&lcm_den / r.denom())).collect();
    if ints.iter().all(|c| !c.is_positive()) {
        ints = ints.into_iter().map(|c| -c).collect();
    }
    let g = ints.iter().fold(BigInt::from(0), |acc, c| acc.gcd(&c.abs()));
    if g > BigInt::from(1) {
        ints = ints.into_iter().map(|c| c / &g).collect();
    }
    if !ints.iter().all(Signed::is_positive) {
        return Err(MathError::Domain("Equation cannot be balanced with strictly positive integer coefficients.".into()));
    }

    let fmt_side = |names: &[String], coeffs: &[BigInt]| -> String {
        names
            .iter()
            .zip(coeffs)
            .map(|(nm, c)| if c == &BigInt::from(1) { nm.clone() } else { format!("{c}{nm}") })
            .collect::<Vec<_>>()
            .join(" + ")
    };
    let balanced = format!("{} -> {}", fmt_side(&reactants, &ints[..n_r]), fmt_side(&products, &ints[n_r..]));

    let mut molar_masses = BTreeMap::new();
    for (sp, map) in reactants.iter().chain(products.iter()).zip(&parsed) {
        let mm: Option<f64> = map.iter().try_fold(0.0, |acc, (el, &cnt)| {
            atomic_mass(el).map(|m| acc + m * (cnt as f64))
        });
        if let Some(val) = mm {
            molar_masses.insert(sp.clone(), val);
        }
    }

    Ok(json!({
        "balanced_equation": balanced,
        "reactants": reactants,
        "products": products,
        "coefficients": ints.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "molar_masses_g_per_mol": molar_masses,
    }))
}

// ============================================================
// 2. Chemical Kinetics & Equilibrium
// ============================================================

fn op_kinetics_eq(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("acid_base_ph").to_lowercase();
    match sub_op.as_str() {
        "arrhenius" => {
            if let (Some(k1), Some(t1), Some(k2), Some(t2)) = (
                params["k1"].as_f64(), params["T1"].as_f64(),
                params["k2"].as_f64(), params["T2"].as_f64(),
            ) {
                let ea = -R_GAS * (k2 / k1).ln() / (1.0 / t2 - 1.0 / t1);
                return Ok(json!({ "activation_energy_J_mol": ea, "activation_energy_kJ_mol": ea / 1000.0 }));
            }
            let a = params["A"].as_f64().ok_or_else(|| MathError::Parse("Provide 'A'.".into()))?;
            let ea = params["Ea"].as_f64().ok_or_else(|| MathError::Parse("Provide 'Ea' (J/mol).".into()))?;
            let t = params["T"].as_f64().ok_or_else(|| MathError::Parse("Provide 'T' (K).".into()))?;
            Ok(json!({ "rate_constant_k": a * (-ea / (R_GAS * t)).exp() }))
        }
        "michaelis_menten" => {
            if let (Some(s_arr), Some(v_arr)) = (params["S"].as_array(), params["v"].as_array()) {
                let ss: Vec<f64> = s_arr.iter().filter_map(Value::as_f64).collect();
                let vs: Vec<f64> = v_arr.iter().filter_map(Value::as_f64).collect();
                if ss.len() < 2 || vs.len() != ss.len() {
                    return Err(MathError::Dimension("S and v arrays must match and have >= 2 points.".into()));
                }
                let vmax0 = vs.iter().copied().fold(0.0_f64, f64::max) * 1.2;
                let km0 = ss.iter().copied().sum::<f64>() / (ss.len() as f64);
                let (best, sse, _) = nelder_mead(
                    &|p: &[f64]| {
                        if p[0] <= 0.0 || p[1] <= 0.0 {
                            return Ok(1e30);
                        }
                        Ok(ss.iter().zip(&vs).map(|(&s, &v)| (v - p[0] * s / (p[1] + s)).powi(2)).sum())
                    },
                    &[vmax0, km0],
                    1000,
                )?;
                return Ok(json!({ "Vmax": best[0], "Km": best[1], "sse": sse }));
            }
            let vmax = params["Vmax"].as_f64().ok_or_else(|| MathError::Parse("Provide 'Vmax'.".into()))?;
            let km = params["Km"].as_f64().ok_or_else(|| MathError::Parse("Provide 'Km'.".into()))?;
            let s = params["substrate"].as_f64().ok_or_else(|| MathError::Parse("Provide 'substrate'.".into()))?;
            Ok(json!({ "velocity": vmax * s / (km + s) }))
        }
        "acid_base_ph" => {
            if let (Some(pka), Some(acid), Some(base)) = (
                params["pka"].as_f64(), params["acid_conc"].as_f64(), params["base_conc"].as_f64()
            ) {
                let ph = pka + (base / acid).log10();
                return Ok(json!({ "mode": "henderson_hasselbalch", "pH": ph, "pOH": 14.0 - ph }));
            }
            let conc = params["conc"].as_f64().ok_or_else(|| MathError::Parse("Provide 'conc' (mol/L).".into()))?;
            let ka = params["Ka"].as_f64().or_else(|| params["pka"].as_f64().map(|p| 10.0_f64.powf(-p)));
            let (h, alpha) = if let Some(ka_v) = ka {
                // Solve [H+]^2 + Ka*[H+] - Ka*C = 0
                let h = 0.5 * (-ka_v + (ka_v * ka_v + 4.0 * ka_v * conc).sqrt());
                (h, h / conc)
            } else {
                (conc, 1.0)
            };
            let ph = -h.log10();
            Ok(json!({
                "mode": "weak_or_strong_acid",
                "H_conc": h,
                "OH_conc": 1e-14 / h,
                "pH": ph,
                "pOH": 14.0 - ph,
                "dissociation_alpha": alpha,
            }))
        }
        "nernst" => {
            let e0 = params["E0"].as_f64().ok_or_else(|| MathError::Parse("Provide 'E0' (V).".into()))?;
            let n = params["n_electrons"].as_f64().unwrap_or(1.0);
            let t = params["T"].as_f64().unwrap_or(298.15);
            let q = params["Q"].as_f64().ok_or_else(|| MathError::Parse("Provide reaction quotient 'Q'.".into()))?;
            let e = e0 - (R_GAS * t / (n * FARADAY)) * q.ln();
            Ok(json!({ "E_V": e, "delta_G_J_mol": -n * FARADAY * e }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown chemical_kinetics_eq sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 3. Epidemiology Compartmental ODEs (SIR / SEIR / SIS)
// ============================================================

fn op_sir(params: &Value) -> MathResult<Value> {
    let model = params["model"].as_str().unwrap_or("sir").to_lowercase();
    let beta = params["beta"].as_f64().ok_or_else(|| MathError::Parse("Provide 'beta'.".into()))?;
    let gamma = params["gamma"].as_f64().ok_or_else(|| MathError::Parse("Provide 'gamma'.".into()))?;
    let sigma = params["sigma"].as_f64().unwrap_or(0.2);
    let s0 = params["s0"].as_f64().unwrap_or(999.0);
    let i0 = params["i0"].as_f64().unwrap_or(1.0);
    let r0_init = params["r0"].as_f64().unwrap_or(0.0);
    let e0 = params["e0"].as_f64().unwrap_or(0.0);
    let n_pop = s0 + i0 + r0_init + if model == "seir" { e0 } else { 0.0 };
    let t_final = params["t_final"].as_f64().unwrap_or(100.0);
    let steps = params["steps"].as_u64().unwrap_or(200).clamp(10, 5000) as usize;
    let dt = t_final / (steps as f64);

    let mut y = match model.as_str() {
        "seir" => vec![s0, e0, i0, r0_init],
        "sis" => vec![s0, i0],
        _ => vec![s0, i0, r0_init],
    };
    let deriv = |st: &[f64]| -> Vec<f64> {
        match model.as_str() {
            "seir" => {
                let inf = beta * st[0] * st[2] / n_pop;
                vec![-inf, inf - sigma * st[1], sigma * st[1] - gamma * st[2], gamma * st[2]]
            }
            "sis" => {
                let inf = beta * st[0] * st[1] / n_pop;
                vec![-inf + gamma * st[1], inf - gamma * st[1]]
            }
            _ => {
                let inf = beta * st[0] * st[1] / n_pop;
                vec![-inf, inf - gamma * st[1], gamma * st[1]]
            }
        }
    };

    let i_idx = if model == "seir" { 2 } else { 1 };
    let mut peak_i = y[i_idx];
    let mut peak_t = 0.0;
    let mut traj = Vec::new();
    let stride = (steps / 25).max(1);

    for step in 1..=steps {
        let k1 = deriv(&y);
        let y2: Vec<f64> = y.iter().zip(&k1).map(|(a, b)| a + 0.5 * dt * b).collect();
        let k2 = deriv(&y2);
        let y3: Vec<f64> = y.iter().zip(&k2).map(|(a, b)| a + 0.5 * dt * b).collect();
        let k3 = deriv(&y3);
        let y4: Vec<f64> = y.iter().zip(&k3).map(|(a, b)| a + dt * b).collect();
        let k4 = deriv(&y4);
        for j in 0..y.len() {
            y[j] += dt * (k1[j] + 2.0 * k2[j] + 2.0 * k3[j] + k4[j]) / 6.0;
        }
        let t = (step as f64) * dt;
        if y[i_idx] > peak_i {
            peak_i = y[i_idx];
            peak_t = t;
        }
        if step % stride == 0 || step == steps {
            traj.push(json!({ "t": t, "state": y }));
        }
    }

    let r0_val = beta / gamma;
    let pop_final: f64 = y.iter().sum();
    Ok(json!({
        "model": model,
        "R0": r0_val,
        "herd_immunity_threshold": (1.0 - 1.0 / r0_val).max(0.0),
        "peak_infected": peak_i,
        "peak_time": peak_t,
        "final_state": y,
        "population_conservation_error": (pop_final - n_pop).abs(),
        "trajectory_sample": traj,
    }))
}

// ============================================================
// 4. Population Genetics (Hardy-Weinberg & Leslie Matrix)
// ============================================================

fn op_pop_genetics(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("hardy_weinberg").to_lowercase();
    match sub_op.as_str() {
        "hardy_weinberg" => {
            let obs = params["counts"]
                .as_array()
                .filter(|a| a.len() == 3)
                .ok_or_else(|| MathError::Parse("Provide 'counts': [n_AA, n_Aa, n_aa].".into()))?;
            let n_aa = obs[0].as_f64().unwrap_or(0.0);
            let n_ab = obs[1].as_f64().unwrap_or(0.0);
            let n_bb = obs[2].as_f64().unwrap_or(0.0);
            let n = n_aa + n_ab + n_bb;
            if n <= 0.0 {
                return Err(MathError::Domain("Total genotype count must be > 0.".into()));
            }
            let p = (2.0 * n_aa + n_ab) / (2.0 * n);
            let q = 1.0 - p;
            let exp = [n * p * p, n * 2.0 * p * q, n * q * q];
            let chi2: f64 = [n_aa, n_ab, n_bb]
                .iter()
                .zip(exp.iter())
                .filter(|(_, e)| **e > 0.0)
                .map(|(o, e)| (o - e).powi(2) / e)
                .sum();
            let p_val = 1.0 - ChiSquared::new(1.0).unwrap().cdf(chi2);
            Ok(json!({
                "total": n,
                "allele_p": p,
                "allele_q": q,
                "expected_counts": exp,
                "chi2": chi2,
                "p_value": p_val,
                "in_equilibrium_alpha_005": p_val >= 0.05,
            }))
        }
        "leslie_matrix" => {
            let l = parse_f64_matrix(params.get("leslie").ok_or_else(|| MathError::Parse("Provide 'leslie' matrix.".into()))?)?;
            let n = l.nrows();
            if n == 0 || l.ncols() != n {
                return Err(MathError::Dimension("Leslie matrix must be square.".into()));
            }
            let eigs = l.complex_eigenvalues();
            let dom_lam = eigs.iter().map(|z| z.norm()).fold(0.0_f64, f64::max);
            let mut v = if let Some(n0) = params["n0"].as_array()
                && n0.len() == n
            {
                nalgebra::DVector::from_vec(n0.iter().filter_map(Value::as_f64).collect())
            } else {
                nalgebra::DVector::from_element(n, 1.0)
            };
            let steps = params["steps"].as_u64().unwrap_or(10).clamp(1, 200) as usize;
            let mut traj = Vec::new();
            for _ in 0..steps {
                v = &l * &v;
                traj.push(v.iter().copied().collect::<Vec<_>>());
            }
            let mut w = nalgebra::DVector::from_element(n, 1.0 / (n as f64));
            for _ in 0..100 {
                let nw = &l * &w;
                let s = nw.sum();
                if s > 1e-15 { w = nw / s; }
            }
            Ok(json!({
                "dominant_lambda": dom_lam,
                "intrinsic_growth_rate_r": if dom_lam > 0.0 { dom_lam.ln() } else { f64::NEG_INFINITY },
                "stable_age_distribution": w.iter().copied().collect::<Vec<_>>(),
                "projected_final": traj.last(),
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown population_genetics sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 5. Sequence Alignment (Needleman-Wunsch / Smith-Waterman)
// ============================================================

fn seq_stats(s: &str) -> Value {
    let up = s.to_uppercase();
    let len = up.len() as f64;
    let mut counts: HashMap<char, usize> = HashMap::new();
    let mut gc = 0usize;
    for ch in up.chars() {
        *counts.entry(ch).or_insert(0) += 1;
        if ch == 'G' || ch == 'C' {
            gc += 1;
        }
    }
    let ent: f64 = counts
        .values()
        .map(|&c| {
            let p = (c as f64) / len.max(1.0);
            if p > 0.0 { -p * p.log2() } else { 0.0 }
        })
        .sum();
    json!({ "length": up.len(), "gc_content": if len > 0.0 { (gc as f64) / len } else { 0.0 }, "shannon_entropy": ent })
}

fn op_alignment(params: &Value) -> MathResult<Value> {
    let a: Vec<char> = params["seq_a"].as_str().ok_or_else(|| MathError::Parse("Provide 'seq_a'.".into()))?.chars().collect();
    let b: Vec<char> = params["seq_b"].as_str().ok_or_else(|| MathError::Parse("Provide 'seq_b'.".into()))?.chars().collect();
    let m = a.len();
    let n = b.len();
    if m == 0 || n == 0 || m > 500 || n > 500 {
        return Err(MathError::Dimension("Sequence lengths must be in 1..=500.".into()));
    }
    let mode = params["mode"].as_str().unwrap_or("global").to_lowercase();
    let local = mode == "local";
    let match_s = params["match_score"].as_i64().unwrap_or(2);
    let mismatch_p = params["mismatch_penalty"].as_i64().unwrap_or(-1);
    let gap_p = params["gap_penalty"].as_i64().unwrap_or(-2);

    let mut dp = vec![vec![0i64; n + 1]; m + 1];
    if !local {
        for (i, row) in dp.iter_mut().enumerate().take(m + 1) {
            row[0] = (i as i64) * gap_p;
        }
        for (j, cell) in dp[0].iter_mut().enumerate().take(n + 1) {
            *cell = (j as i64) * gap_p;
        }
    }
    let (mut best_s, mut best_i, mut best_j) = (0i64, m, n);
    for i in 1..=m {
        for j in 1..=n {
            let sub = if a[i - 1].eq_ignore_ascii_case(&b[j - 1]) { match_s } else { mismatch_p };
            let mut val = (dp[i - 1][j - 1] + sub)
                .max(dp[i - 1][j] + gap_p)
                .max(dp[i][j - 1] + gap_p);
            if local {
                val = val.max(0);
                if val > best_s {
                    best_s = val;
                    best_i = i;
                    best_j = j;
                }
            }
            dp[i][j] = val;
        }
    }
    if !local {
        best_s = dp[m][n];
    }

    let (mut i, mut j) = (best_i, best_j);
    let mut aa = Vec::new();
    let mut ab = Vec::new();
    while (local && dp[i][j] > 0) || (!local && (i > 0 || j > 0)) {
        if i > 0 && j > 0 {
            let sub = if a[i - 1].eq_ignore_ascii_case(&b[j - 1]) { match_s } else { mismatch_p };
            if dp[i][j] == dp[i - 1][j - 1] + sub {
                aa.push(a[i - 1]);
                ab.push(b[j - 1]);
                i -= 1;
                j -= 1;
                continue;
            }
        }
        if i > 0 && dp[i][j] == dp[i - 1][j] + gap_p {
            aa.push(a[i - 1]);
            ab.push('-');
            i -= 1;
        } else {
            aa.push('-');
            ab.push(b[j - 1]);
            j -= 1;
        }
    }
    aa.reverse();
    ab.reverse();
    let matches = aa.iter().zip(&ab).filter(|(x, y)| x == y && **x != '-').count();
    let gaps = aa.iter().filter(|&&c| c == '-').count() + ab.iter().filter(|&&c| c == '-').count();
    let alen = aa.len().max(1);

    Ok(json!({
        "mode": if local { "local" } else { "global" },
        "score": best_s,
        "aligned_a": aa.iter().collect::<String>(),
        "aligned_b": ab.iter().collect::<String>(),
        "identity_percent": 100.0 * (matches as f64) / (alen as f64),
        "gaps": gaps,
        "stats_a": seq_stats(params["seq_a"].as_str().unwrap()),
        "stats_b": seq_stats(params["seq_b"].as_str().unwrap()),
    }))
}
