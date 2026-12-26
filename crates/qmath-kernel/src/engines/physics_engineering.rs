//! Applied Physics & Mechanical/Electrical/Aerospace Engineering Engine (Pure Rust).
//!
//! Operations:
//! - `special_relativity`: Lorentz γ, rapidity, time dilation, length contraction, 4-vector boost, Doppler & energy
//! - `orbital_mechanics`: Kepler equation (elliptic/hyperbolic), Hohmann transfer Δv, state-vector -> orbital elements
//! - `em_optics`: Snell/Brewster/Fresnel reflection, ABCD ray optics, RLC resonance & transmission line VSWR
//! - `thermo_fluids`: Van der Waals cubic EOS, blackbody Planck/Wien/SB, Colebrook-White pipe flow & compressible shock
//! - `structural_mechanics`: 2D/3D stress tensor principal stresses/von Mises/Tresca & Euler-Bernoulli beam bending

use std::f64::consts::PI;

use nalgebra::DMatrix;
use num_complex::Complex64;
use serde_json::{Value, json};

use crate::engines::linalg::parse_f64_matrix;
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

const C_LIGHT: f64 = 299_792_458.0;
const H_PLANCK: f64 = 6.626_070_15e-34;
const K_BOLTZ: f64 = 1.380_649e-23;
const SIGMA_SB: f64 = 5.670_374_419e-8;
const WIEN_B: f64 = 2.897_771_955e-3;
const R_GAS: f64 = 8.314_462_618;
const MU_EARTH: f64 = 3.986_004_418e14;

/// Master dispatcher for `physics_engineering`.
pub fn dispatch_physics_eng(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "special_relativity" => op_relativity(params),
        "orbital_mechanics" => op_orbital(params),
        "em_optics" => op_em_optics(params),
        "thermo_fluids" => op_thermo_fluids(params),
        "structural_mechanics" => op_structural(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown physics_engineering operation '{op}'. Supported: special_relativity, orbital_mechanics, em_optics, thermo_fluids, structural_mechanics."
        ))),
    }
}

// ============================================================
// 1. Special Relativity
// ============================================================

fn op_relativity(params: &Value) -> MathResult<Value> {
    let beta = if let Some(b) = params["beta"].as_f64() {
        b
    } else if let Some(v) = params["velocity_mps"].as_f64() {
        v / C_LIGHT
    } else {
        return Err(MathError::Parse("Provide 'beta' (v/c) or 'velocity_mps'.".into()));
    };
    if !beta.is_finite() || beta.abs() >= 1.0 {
        return Err(MathError::Domain("|beta| = |v/c| must be strictly less than 1.".into()));
    }
    let gamma = 1.0 / (1.0 - beta * beta).sqrt();
    let rapidity = beta.atanh();
    let mut out = json!({
        "beta": beta,
        "velocity_mps": beta * C_LIGHT,
        "gamma": gamma,
        "rapidity": rapidity,
    });
    if let Some(t0) = params["proper_time"].as_f64() {
        out["dilated_time"] = json!(gamma * t0);
    }
    if let Some(l0) = params["proper_length"].as_f64() {
        out["contracted_length"] = json!(l0 / gamma);
    }
    if let Some(b2) = params["beta_2"].as_f64() {
        if b2.abs() >= 1.0 {
            return Err(MathError::Domain("|beta_2| must be < 1.".into()));
        }
        out["velocity_addition_beta"] = json!((beta + b2) / (1.0 + beta * b2));
    }
    if let Some(m0) = params["rest_mass_kg"].as_f64() {
        let e_rest = m0 * C_LIGHT * C_LIGHT;
        let e_tot = gamma * e_rest;
        out["rest_energy_J"] = json!(e_rest);
        out["total_energy_J"] = json!(e_tot);
        out["kinetic_energy_J"] = json!(e_tot - e_rest);
        out["momentum_kgms"] = json!(gamma * m0 * beta * C_LIGHT);
    }
    if let Some(f0) = params["freq_source"].as_f64() {
        let factor = ((1.0 + beta) / (1.0 - beta)).sqrt();
        out["doppler_freq_approaching"] = json!(f0 * factor);
        out["doppler_freq_receding"] = json!(f0 / factor);
    }
    if let Some(fv) = params["four_vector"].as_array()
        && fv.len() == 4
    {
        let ct = fv[0].as_f64().unwrap_or(0.0);
        let x = fv[1].as_f64().unwrap_or(0.0);
        let y = fv[2].as_f64().unwrap_or(0.0);
        let z = fv[3].as_f64().unwrap_or(0.0);
        let ct_p = gamma * (ct - beta * x);
        let x_p = gamma * (x - beta * ct);
        let s2 = ct * ct - x * x - y * y - z * z;
        let s2_p = ct_p * ct_p - x_p * x_p - y * y - z * z;
        out["lorentz_boost"] = json!({
            "original": [ct, x, y, z],
            "boosted": [ct_p, x_p, y, z],
            "invariant_s2": s2,
            "boosted_invariant_s2": s2_p,
        });
    }
    Ok(out)
}

// ============================================================
// 2. Orbital Mechanics (Kepler, Hohmann, State -> Elements)
// ============================================================

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

fn op_orbital(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("hohmann_transfer").to_lowercase();
    let mu = params["mu"].as_f64().unwrap_or(MU_EARTH);
    match sub_op.as_str() {
        "kepler_solve" => {
            let m = params["mean_anomaly"].as_f64().ok_or_else(|| MathError::Parse("Provide 'mean_anomaly' M (rad).".into()))?;
            let e = params["eccentricity"].as_f64().ok_or_else(|| MathError::Parse("Provide 'eccentricity' e.".into()))?;
            if e < 0.0 || (e - 1.0).abs() < 1e-12 {
                return Err(MathError::Domain("Requires elliptic (0 <= e < 1) or hyperbolic (e > 1).".into()));
            }
            if e < 1.0 {
                let mut ea = if e < 0.8 { m } else { PI };
                for _ in 0..80 {
                    let f = ea - e * ea.sin() - m;
                    let fp = 1.0 - e * ea.cos();
                    let delta = f / fp;
                    ea -= delta;
                    if delta.abs() < 1e-14 {
                        break;
                    }
                }
                let nu = 2.0 * (((1.0 + e) / (1.0 - e)).sqrt() * (0.5 * ea).tan()).atan();
                Ok(json!({
                    "orbit_type": "elliptic",
                    "eccentric_anomaly_rad": ea,
                    "true_anomaly_rad": nu,
                    "residual": (ea - e * ea.sin() - m).abs(),
                }))
            } else {
                let mut ha = m.signum() * (2.0 * m.abs() / e + 1.8).ln();
                for _ in 0..80 {
                    let f = e * ha.sinh() - ha - m;
                    let fp = e * ha.cosh() - 1.0;
                    let delta = f / fp;
                    ha -= delta;
                    if delta.abs() < 1e-14 {
                        break;
                    }
                }
                let nu = 2.0 * (((e + 1.0) / (e - 1.0)).sqrt() * (0.5 * ha).tanh()).atan();
                Ok(json!({
                    "orbit_type": "hyperbolic",
                    "hyperbolic_anomaly_rad": ha,
                    "true_anomaly_rad": nu,
                    "residual": (e * ha.sinh() - ha - m).abs(),
                }))
            }
        }
        "hohmann_transfer" => {
            let r1 = params["r1"].as_f64().ok_or_else(|| MathError::Parse("Provide 'r1' (m).".into()))?;
            let r2 = params["r2"].as_f64().ok_or_else(|| MathError::Parse("Provide 'r2' (m).".into()))?;
            if r1 <= 0.0 || r2 <= 0.0 || mu <= 0.0 {
                return Err(MathError::Domain("mu, r1, r2 must be > 0.".into()));
            }
            let a_t = 0.5 * (r1 + r2);
            let v1 = (mu / r1).sqrt();
            let v2 = (mu / r2).sqrt();
            let vt1 = (mu * (2.0 / r1 - 1.0 / a_t)).sqrt();
            let vt2 = (mu * (2.0 / r2 - 1.0 / a_t)).sqrt();
            let dv1 = vt1 - v1;
            let dv2 = v2 - vt2;
            let t_t = PI * (a_t.powi(3) / mu).sqrt();
            let e_t = (r2 - r1).abs() / (r1 + r2);
            Ok(json!({
                "mu": mu,
                "r1": r1,
                "r2": r2,
                "transfer_semi_major_axis": a_t,
                "transfer_eccentricity": e_t,
                "delta_v1": dv1,
                "delta_v2": dv2,
                "delta_v_total": dv1.abs() + dv2.abs(),
                "transfer_time_s": t_t,
            }))
        }
        "orbit_elements" => {
            let rv = params["r"].as_array().filter(|a| a.len() == 3).ok_or_else(|| MathError::Parse("Provide 3D position 'r'.".into()))?;
            let vv = params["v"].as_array().filter(|a| a.len() == 3).ok_or_else(|| MathError::Parse("Provide 3D velocity 'v'.".into()))?;
            let r = [rv[0].as_f64().unwrap_or(0.0), rv[1].as_f64().unwrap_or(0.0), rv[2].as_f64().unwrap_or(0.0)];
            let v = [vv[0].as_f64().unwrap_or(0.0), vv[1].as_f64().unwrap_or(0.0), vv[2].as_f64().unwrap_or(0.0)];
            let r_mag = norm3(r);
            let v_mag = norm3(v);
            let h = cross3(r, v);
            let h_mag = norm3(h);
            let n_vec = cross3([0.0, 0.0, 1.0], h);
            let n_mag = norm3(n_vec);
            let vxh = cross3(v, h);
            let e_vec = [
                vxh[0] / mu - r[0] / r_mag,
                vxh[1] / mu - r[1] / r_mag,
                vxh[2] / mu - r[2] / r_mag,
            ];
            let ecc = norm3(e_vec);
            let eps = 0.5 * v_mag * v_mag - mu / r_mag;
            let a = if eps.abs() > 1e-12 { -mu / (2.0 * eps) } else { f64::INFINITY };
            let inc = (h[2] / h_mag).clamp(-1.0, 1.0).acos();
            let raan = if n_mag > 1e-12 {
                let mut o = (n_vec[0] / n_mag).clamp(-1.0, 1.0).acos();
                if n_vec[1] < 0.0 { o = 2.0 * PI - o; }
                o
            } else { 0.0 };
            let arg_p = if n_mag > 1e-12 && ecc > 1e-12 {
                let mut w = (dot3(n_vec, e_vec) / (n_mag * ecc)).clamp(-1.0, 1.0).acos();
                if e_vec[2] < 0.0 { w = 2.0 * PI - w; }
                w
            } else { 0.0 };
            let nu = if ecc > 1e-12 {
                let mut t = (dot3(e_vec, r) / (ecc * r_mag)).clamp(-1.0, 1.0).acos();
                if dot3(r, v) < 0.0 { t = 2.0 * PI - t; }
                t
            } else { 0.0 };
            let period = if a.is_finite() && a > 0.0 { Some(2.0 * PI * (a.powi(3) / mu).sqrt()) } else { None };
            Ok(json!({
                "semi_major_axis": f64_to_json(a),
                "eccentricity": ecc,
                "inclination_deg": inc.to_degrees(),
                "raan_deg": raan.to_degrees(),
                "arg_periapsis_deg": arg_p.to_degrees(),
                "true_anomaly_deg": nu.to_degrees(),
                "specific_energy": eps,
                "period_s": period,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown orbital_mechanics sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 3. Electromagnetism, Optics & Circuits
// ============================================================

fn op_em_optics(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("fresnel_snell").to_lowercase();
    match sub_op.as_str() {
        "fresnel_snell" => {
            let n1 = params["n1"].as_f64().unwrap_or(1.0);
            let n2 = params["n2"].as_f64().unwrap_or(1.5);
            let th1 = params["angle_deg"].as_f64().unwrap_or(30.0).to_radians();
            let brewster = (n2 / n1).atan().to_degrees();
            let critical = if n1 > n2 { Some((n2 / n1).asin().to_degrees()) } else { None };
            let sin_th2 = (n1 / n2) * th1.sin();
            if sin_th2.abs() > 1.0 {
                return Ok(json!({
                    "total_internal_reflection": true,
                    "critical_angle_deg": critical,
                    "brewster_angle_deg": brewster,
                    "R_s": 1.0, "R_p": 1.0, "T_s": 0.0, "T_p": 0.0,
                }));
            }
            let th2 = sin_th2.asin();
            let c1 = th1.cos();
            let c2 = th2.cos();
            let rs = ((n1 * c1 - n2 * c2) / (n1 * c1 + n2 * c2)).powi(2);
            let rp = ((n1 * c2 - n2 * c1) / (n1 * c2 + n2 * c1)).powi(2);
            Ok(json!({
                "total_internal_reflection": false,
                "refracted_angle_deg": th2.to_degrees(),
                "brewster_angle_deg": brewster,
                "critical_angle_deg": critical,
                "R_s": rs, "R_p": rp,
                "T_s": 1.0 - rs, "T_p": 1.0 - rp,
                "R_unpolarized": 0.5 * (rs + rp),
            }))
        }
        "abcd_optics" => {
            let elems = params["elements"].as_array().ok_or_else(|| MathError::Parse("Provide 'elements' array.".into()))?;
            let mut m = [[1.0, 0.0], [0.0, 1.0]];
            let mul2 = |a: [[f64; 2]; 2], b: [[f64; 2]; 2]| [
                [a[0][0] * b[0][0] + a[0][1] * b[1][0], a[0][0] * b[0][1] + a[0][1] * b[1][1]],
                [a[1][0] * b[0][0] + a[1][1] * b[1][0], a[1][0] * b[0][1] + a[1][1] * b[1][1]],
            ];
            for el in elems {
                let kind = el["type"].as_str().unwrap_or("");
                let em = match kind {
                    "space" => [[1.0, el["d"].as_f64().unwrap_or(0.0)], [0.0, 1.0]],
                    "thin_lens" => [[1.0, 0.0], [-1.0 / el["f"].as_f64().unwrap_or(1.0), 1.0]],
                    "mirror" => [[1.0, 0.0], [-2.0 / el["R"].as_f64().unwrap_or(1.0), 1.0]],
                    "refract" => {
                        let n1 = el["n1"].as_f64().unwrap_or(1.0);
                        let n2 = el["n2"].as_f64().unwrap_or(1.5);
                        let r = el["R"].as_f64().unwrap_or(f64::INFINITY);
                        let c = if r.is_finite() { (n1 - n2) / (r * n2) } else { 0.0 };
                        [[1.0, 0.0], [c, n1 / n2]]
                    }
                    _ => return Err(MathError::Unsupported(format!("Unknown optical element '{kind}'."))),
                };
                m = mul2(em, m);
            }
            let efl = if m[1][0].abs() > 1e-12 { Some(-1.0 / m[1][0]) } else { None };
            let mut out = json!({
                "abcd": m,
                "determinant": m[0][0] * m[1][1] - m[0][1] * m[1][0],
                "effective_focal_length": efl,
            });
            if let Some(ray) = params["ray"].as_array()
                && ray.len() == 2
            {
                let y = ray[0].as_f64().unwrap_or(0.0);
                let th = ray[1].as_f64().unwrap_or(0.0);
                out["ray_out"] = json!([m[0][0] * y + m[0][1] * th, m[1][0] * y + m[1][1] * th]);
            }
            Ok(out)
        }
        "rlc_circuit" => {
            let r = params["R"].as_f64().unwrap_or(10.0);
            let l = params["L"].as_f64().unwrap_or(1e-3);
            let c = params["C"].as_f64().unwrap_or(1e-6);
            let f = params["freq_hz"].as_f64().unwrap_or(1000.0);
            let w = 2.0 * PI * f;
            let xl = w * l;
            let xc = 1.0 / (w * c);
            let z = Complex64::new(r, xl - xc);
            let f0 = 1.0 / (2.0 * PI * (l * c).sqrt());
            let q_fac = (1.0 / r) * (l / c).sqrt();
            Ok(json!({
                "freq_hz": f,
                "X_L": xl, "X_C": xc,
                "Z_re": z.re, "Z_im": z.im,
                "Z_mag": z.norm(),
                "phase_deg": z.arg().to_degrees(),
                "power_factor": (z.arg()).cos(),
                "resonant_freq_hz": f0,
                "q_factor": q_fac,
                "bandwidth_hz": f0 / q_fac,
            }))
        }
        "transmission_line" => {
            let z0 = params["z0"].as_f64().unwrap_or(50.0);
            let zl = Complex64::new(params["zl_re"].as_f64().unwrap_or(50.0), params["zl_im"].as_f64().unwrap_or(0.0));
            let bl = params["electrical_length_rad"].as_f64().unwrap_or(0.0);
            let gamma = (zl - z0) / (zl + z0);
            let gm = gamma.norm();
            let vswr = if gm < 1.0 - 1e-12 { (1.0 + gm) / (1.0 - gm) } else { f64::INFINITY };
            let rl_db = if gm > 1e-15 { -20.0 * gm.log10() } else { f64::INFINITY };
            let j_tan = Complex64::new(0.0, bl.tan());
            let z_in = z0 * (zl + z0 * j_tan) / (z0 + zl * j_tan);
            Ok(json!({
                "gamma_re": gamma.re, "gamma_im": gamma.im,
                "gamma_mag": gm,
                "vswr": f64_to_json(vswr),
                "return_loss_db": f64_to_json(rl_db),
                "z_in_re": z_in.re, "z_in_im": z_in.im,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown em_optics sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 4. Thermodynamics & Fluid Mechanics
// ============================================================

fn op_thermo_fluids(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("blackbody").to_lowercase();
    match sub_op.as_str() {
        "van_der_waals" => {
            let p = params["P"].as_f64().ok_or_else(|| MathError::Parse("Provide pressure 'P' (Pa).".into()))?;
            let t = params["T"].as_f64().ok_or_else(|| MathError::Parse("Provide temperature 'T' (K).".into()))?;
            let a = params["a"].as_f64().unwrap_or(0.364); // CO2 SI defaults
            let b = params["b"].as_f64().unwrap_or(4.267e-5);
            // P*Vm^3 - (P*b + R*T)*Vm^2 + a*Vm - a*b = 0
            let c3 = p;
            let c2 = -(p * b + R_GAS * t);
            let c1 = a;
            let c0 = -a * b;
            let poly = crate::cas::simplify::Poly::from_coeffs(vec![
                num_rational::BigRational::from_float(c0).unwrap_or_else(|| num_rational::BigRational::from_integer(0.into())),
                num_rational::BigRational::from_float(c1).unwrap_or_else(|| num_rational::BigRational::from_integer(0.into())),
                num_rational::BigRational::from_float(c2).unwrap_or_else(|| num_rational::BigRational::from_integer(0.into())),
                num_rational::BigRational::from_float(c3).unwrap_or_else(|| num_rational::BigRational::from_integer(0.into())),
            ]);
            let roots: Vec<f64> = crate::cas::solve::poly_complex_roots_durand_kerner(&poly)
                .into_iter()
                .filter(|z| z.im.abs() < 1e-8 && z.re > b)
                .map(|z| z.re)
                .collect();
            let vm_ideal = R_GAS * t / p;
            let z_vals: Vec<f64> = roots.iter().map(|&v| p * v / (R_GAS * t)).collect();
            Ok(json!({
                "molar_volume_ideal": vm_ideal,
                "molar_volumes_vdw": roots,
                "compressibility_Z": z_vals,
            }))
        }
        "blackbody" => {
            let t = params["T"].as_f64().ok_or_else(|| MathError::Parse("Provide temperature 'T' (K).".into()))?;
            if t <= 0.0 {
                return Err(MathError::Domain("Temperature T must be > 0 K.".into()));
            }
            let mut out = json!({
                "T_K": t,
                "radiant_exitance_W_m2": SIGMA_SB * t.powi(4),
                "wien_peak_wavelength_m": WIEN_B / t,
            });
            if let Some(lam) = params["wavelength_m"].as_f64() {
                let x = H_PLANCK * C_LIGHT / (lam * K_BOLTZ * t);
                let b_lam = 2.0 * H_PLANCK * C_LIGHT * C_LIGHT / (lam.powi(5) * (x.exp() - 1.0));
                out["planck_spectral_radiance"] = json!(b_lam);
            }
            Ok(out)
        }
        "pipe_flow" => {
            let v = params["velocity"].as_f64().ok_or_else(|| MathError::Parse("Provide 'velocity' (m/s).".into()))?;
            let d = params["diameter"].as_f64().ok_or_else(|| MathError::Parse("Provide 'diameter' (m).".into()))?;
            let rho = params["density"].as_f64().unwrap_or(998.0);
            let mu = params["viscosity"].as_f64().unwrap_or(1.002e-3);
            let eps = params["roughness"].as_f64().unwrap_or(0.0);
            let len = params["length"].as_f64().unwrap_or(1.0);
            let re = rho * v * d / mu;
            let (regime, f) = if re < 2300.0 {
                ("laminar", 64.0 / re.max(1e-9))
            } else {
                // Colebrook-White fixed-point iteration
                let mut inv_sf = -2.0 * ((eps / (3.7 * d)) + 5.74 / re.powf(0.9)).log10();
                for _ in 0..40 {
                    inv_sf = -2.0 * ((eps / (3.7 * d)) + 2.51 * inv_sf / re).log10();
                }
                let reg = if re < 4000.0 { "transitional" } else { "turbulent" };
                (reg, 1.0 / (inv_sf * inv_sf))
            };
            let dp = f * (len / d) * 0.5 * rho * v * v;
            Ok(json!({
                "reynolds_number": re,
                "regime": regime,
                "darcy_friction_factor": f,
                "pressure_drop_Pa": dp,
                "head_loss_m": dp / (rho * 9.80665),
            }))
        }
        "compressible_shock" => {
            let m = params["M"].as_f64().ok_or_else(|| MathError::Parse("Provide Mach number 'M'.".into()))?;
            let g = params["gamma"].as_f64().unwrap_or(1.4);
            if m <= 0.0 || g <= 1.0 {
                return Err(MathError::Domain("Requires M > 0 and gamma > 1.".into()));
            }
            let t_t0 = 1.0 / (1.0 + 0.5 * (g - 1.0) * m * m);
            let p_p0 = t_t0.powf(g / (g - 1.0));
            let rho_rho0 = t_t0.powf(1.0 / (g - 1.0));
            let a_astar = (1.0 / m) * ((2.0 / (g + 1.0)) * (1.0 + 0.5 * (g - 1.0) * m * m)).powf((g + 1.0) / (2.0 * (g - 1.0)));
            let mut out = json!({
                "M": m, "gamma": g,
                "isentropic": { "T_over_T0": t_t0, "P_over_P0": p_p0, "rho_over_rho0": rho_rho0, "A_over_Astar": a_astar },
            });
            if m > 1.0 {
                let m2 = ((1.0 + 0.5 * (g - 1.0) * m * m) / (g * m * m - 0.5 * (g - 1.0))).sqrt();
                let p2_p1 = 1.0 + 2.0 * g / (g + 1.0) * (m * m - 1.0);
                let rho2_rho1 = ((g + 1.0) * m * m) / (2.0 + (g - 1.0) * m * m);
                let t2_t1 = p2_p1 / rho2_rho1;
                out["normal_shock"] = json!({
                    "M2": m2, "P2_over_P1": p2_p1, "rho2_over_rho1": rho2_rho1, "T2_over_T1": t2_t1,
                });
            }
            Ok(out)
        }
        _ => Err(MathError::Unsupported(format!("Unknown thermo_fluids sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 5. Structural Mechanics (Stress Tensor & Euler-Bernoulli Beam)
// ============================================================

fn op_structural(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("stress_tensor").to_lowercase();
    match sub_op.as_str() {
        "stress_tensor" => {
            let s = parse_f64_matrix(params.get("stress").ok_or_else(|| MathError::Parse("Provide 2D or 3D 'stress' matrix.".into()))?)?;
            let n = s.nrows();
            if (n != 2 && n != 3) || s.ncols() != n {
                return Err(MathError::Dimension("Stress tensor must be 2x2 or 3x3.".into()));
            }
            let sym: DMatrix<f64> = 0.5 * (&s + s.transpose());
            let eig = sym.symmetric_eigen();
            let mut princ: Vec<f64> = eig.eigenvalues.iter().copied().collect();
            princ.sort_by(|a, b| b.total_cmp(a));
            let s1 = princ[0];
            let s3 = *princ.last().unwrap();
            let vm = if n == 3 {
                let s2 = princ[1];
                (0.5 * ((s1 - s2).powi(2) + (s2 - s3).powi(2) + (s3 - s1).powi(2))).sqrt()
            } else {
                (s1 * s1 - s1 * s3 + s3 * s3).sqrt()
            };
            Ok(json!({
                "principal_stresses": princ,
                "max_shear_stress": 0.5 * (s1 - s3),
                "von_mises_stress": vm,
                "tresca_stress": s1 - s3,
                "hydrostatic_stress": princ.iter().sum::<f64>() / (n as f64),
            }))
        }
        "beam_bending" => {
            let support = params["support"].as_str().unwrap_or("cantilever").to_lowercase();
            let len = params["length"].as_f64().ok_or_else(|| MathError::Parse("Provide 'length' L.".into()))?;
            let e_mod = params["E"].as_f64().ok_or_else(|| MathError::Parse("Provide Young's modulus 'E'.".into()))?;
            let inertia = params["I"].as_f64().ok_or_else(|| MathError::Parse("Provide moment of inertia 'I'.".into()))?;
            let p_load = params["point_load"].as_f64().unwrap_or(0.0);
            let a_pos = params["load_pos"].as_f64().unwrap_or(if support == "cantilever" { len } else { 0.5 * len });
            let w_udl = params["udl"].as_f64().unwrap_or(0.0);
            let ei = e_mod * inertia;
            match support.as_str() {
                "cantilever" => {
                    let m_max = p_load * a_pos + 0.5 * w_udl * len * len;
                    let v_max = p_load + w_udl * len;
                    let defl_p = p_load * a_pos * a_pos * (3.0 * len - a_pos) / (6.0 * ei);
                    let defl_w = w_udl * len.powi(4) / (8.0 * ei);
                    Ok(json!({
                        "support": "cantilever",
                        "reaction_force": v_max,
                        "fixed_end_moment": m_max,
                        "max_shear": v_max,
                        "max_moment": m_max,
                        "max_deflection": defl_p + defl_w,
                    }))
                }
                "simply_supported" => {
                    let b = len - a_pos;
                    let r_left = p_load * b / len + 0.5 * w_udl * len;
                    let r_right = p_load * a_pos / len + 0.5 * w_udl * len;
                    let m_max = p_load * a_pos * b / len + w_udl * len * len / 8.0;
                    let defl_p = if (a_pos - 0.5 * len).abs() < 1e-9 {
                        p_load * len.powi(3) / (48.0 * ei)
                    } else {
                        let d = a_pos.min(b);
                        p_load * d * (len * len - d * d).powf(1.5) / (9.0 * 3.0_f64.sqrt() * ei * len)
                    };
                    let defl_w = 5.0 * w_udl * len.powi(4) / (384.0 * ei);
                    Ok(json!({
                        "support": "simply_supported",
                        "reaction_left": r_left,
                        "reaction_right": r_right,
                        "max_shear": r_left.max(r_right),
                        "max_moment": m_max,
                        "max_deflection": defl_p + defl_w,
                    }))
                }
                _ => Err(MathError::Unsupported(format!("Unknown beam support '{support}'."))),
            }
        }
        _ => Err(MathError::Unsupported(format!("Unknown structural_mechanics sub_op '{sub_op}'."))),
    }
}
