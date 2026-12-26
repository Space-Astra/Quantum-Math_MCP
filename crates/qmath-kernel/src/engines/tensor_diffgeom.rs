//! Tensor Calculus, Riemannian / Differential Geometry & ND-Tensor Operations (Pure Rust).
//!
//! Operations:
//! - `metric_geometry`: Symbolic inverse metric, det(g), Christoffel symbols, Riemann, Ricci tensor/scalar,
//!   Einstein tensor, and optional numeric Kretschmann scalar K = R^{abcd} R_{abcd}
//! - `curve_frenet`: Symbolic & numeric Frenet-Serret frame (T, N, B), curvature κ, torsion τ, arc length
//! - `surface_forms`: First (E, F, G) & Second (L, M, N) fundamental forms, Gaussian K, Mean H, principal curvatures
//! - `tensor_ops`: ND-tensor einsum contraction, outer product, axis trace, symmetrization & antisymmetrization

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use crate::cas::calculus::differentiate;
use crate::cas::expr::Expr;
use crate::cas::format::{to_latex, to_pretty};
use crate::cas::parser::parse_expr;
use crate::cas::simplify::{cancel, simplify, together};
use crate::engines::calculus_num::quad_adaptive;
use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

const MAX_TENSOR_ELEMS: usize = 100_000;
const MAX_EINSUM_ITERS: u64 = 5_000_000;
const MAX_SYM_RANK: usize = 6;

/// Master dispatcher for `tensor_diffgeom`.
pub fn dispatch_tensor_diffgeom(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "metric_geometry" => op_metric_geometry(params),
        "curve_frenet" => op_curve_frenet(params),
        "surface_forms" => op_surface_forms(params),
        "tensor_ops" => op_tensor_ops(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown tensor_diffgeom operation '{op}'. Supported: metric_geometry, curve_frenet, surface_forms, tensor_ops."
        ))),
    }
}

fn simp(e: &Expr) -> Expr {
    let s = simplify(e);
    if s.is_zero() || s.node_count() > 250 {
        return s;
    }
    let t = simplify(&together(&s));
    if t.node_count() > 400 {
        return s;
    }
    cancel(&t, None)
}

fn simp_fast(e: &Expr) -> Expr {
    let s = simplify(e);
    if s.is_zero() || s.node_count() > 200 {
        return s;
    }
    simplify(&cancel(&s, None))
}

fn parse_env_map(params: &Value) -> HashMap<String, f64> {
    let mut env = HashMap::new();
    if let Some(obj) = params.get("evaluate_at").and_then(Value::as_object) {
        for (k, v) in obj {
            if let Some(f) = v.as_f64() {
                env.insert(k.clone(), f);
            }
        }
    }
    env
}

// ============================================================
// Symbolic small-matrix determinant & inverse (1..=4)
// ============================================================

fn sym_det(m: &[Vec<Expr>]) -> Expr {
    let n = m.len();
    match n {
        1 => m[0][0].clone(),
        2 => simp(&Expr::sub(
            Expr::mul(m[0][0].clone(), m[1][1].clone()),
            Expr::mul(m[0][1].clone(), m[1][0].clone()),
        )),
        3 => {
            let t0 = Expr::mul(
                m[0][0].clone(),
                Expr::sub(
                    Expr::mul(m[1][1].clone(), m[2][2].clone()),
                    Expr::mul(m[1][2].clone(), m[2][1].clone()),
                ),
            );
            let t1 = Expr::mul(
                m[0][1].clone(),
                Expr::sub(
                    Expr::mul(m[1][0].clone(), m[2][2].clone()),
                    Expr::mul(m[1][2].clone(), m[2][0].clone()),
                ),
            );
            let t2 = Expr::mul(
                m[0][2].clone(),
                Expr::sub(
                    Expr::mul(m[1][0].clone(), m[2][1].clone()),
                    Expr::mul(m[1][1].clone(), m[2][0].clone()),
                ),
            );
            simp(&Expr::Add(vec![t0, Expr::neg(t1), t2]))
        }
        _ => {
            // Laplace expansion along row 0
            let mut terms = Vec::new();
            for j in 0..n {
                if m[0][j].is_zero() {
                    continue;
                }
                let minor = sym_minor(m, 0, j);
                let cof = sym_det(&minor);
                let t = Expr::mul(m[0][j].clone(), cof);
                terms.push(if j % 2 == 0 { t } else { Expr::neg(t) });
            }
            if terms.is_empty() {
                Expr::zero()
            } else {
                simp(&Expr::Add(terms))
            }
        }
    }
}

fn sym_minor(m: &[Vec<Expr>], skip_r: usize, skip_c: usize) -> Vec<Vec<Expr>> {
    m.iter()
        .enumerate()
        .filter(|(r, _)| *r != skip_r)
        .map(|(_, row)| {
            row.iter()
                .enumerate()
                .filter(|(c, _)| *c != skip_c)
                .map(|(_, e)| e.clone())
                .collect()
        })
        .collect()
}

fn sym_inverse(m: &[Vec<Expr>]) -> MathResult<(Expr, Vec<Vec<Expr>>)> {
    let n = m.len();
    // Fast path: diagonal metric
    let is_diag = (0..n).all(|i| (0..n).all(|j| i == j || m[i][j].is_zero()));
    if is_diag {
        let mut det = Expr::one();
        let mut inv = vec![vec![Expr::zero(); n]; n];
        for i in 0..n {
            if m[i][i].is_zero() {
                return Err(MathError::Domain("Metric tensor is singular (zero diagonal entry).".into()));
            }
            det = Expr::mul(det, m[i][i].clone());
            inv[i][i] = simp(&Expr::div(Expr::one(), m[i][i].clone()));
        }
        return Ok((simp(&det), inv));
    }

    if n == 1 {
        if m[0][0].is_zero() {
            return Err(MathError::Domain("Metric tensor is singular.".into()));
        }
        return Ok((m[0][0].clone(), vec![vec![simp(&Expr::div(Expr::one(), m[0][0].clone()))]]));
    }

    let det = sym_det(m);
    if det.is_zero() {
        return Err(MathError::Domain("Metric tensor is singular (det g = 0).".into()));
    }

    let mut inv = vec![vec![Expr::zero(); n]; n];
    for (i, inv_row) in inv.iter_mut().enumerate().take(n) {
        for (j, slot) in inv_row.iter_mut().enumerate().take(n) {
            let minor = sym_minor(m, j, i); // transposed for adjugate
            let cof = sym_det(&minor);
            if cof.is_zero() {
                continue;
            }
            let signed = if (i + j) % 2 == 0 { cof } else { Expr::neg(cof) };
            *slot = simp(&Expr::div(signed, det.clone()));
        }
    }
    Ok((det, inv))
}

// ============================================================
// 1. Metric Geometry (Christoffel, Riemann, Ricci, Einstein, Kretschmann)
// ============================================================

fn op_metric_geometry(params: &Value) -> MathResult<Value> {
    let coords: Vec<String> = params["coords"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'coords' string array e.g. [\"r\",\"theta\"].".into()))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(String::from)
                .ok_or_else(|| MathError::Parse("Each coordinate must be a string.".into()))
        })
        .collect::<MathResult<_>>()?;
    let n = coords.len();
    if n == 0 || n > 4 {
        return Err(MathError::Dimension(format!("Metric dimension ({n}) must be in 1..=4.")));
    }

    let m_rows = params["metric"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'metric' 2D array of expressions.".into()))?;
    if m_rows.len() != n {
        return Err(MathError::Dimension("Metric rows must match coords length.".into()));
    }
    let mut g = Vec::with_capacity(n);
    for r in m_rows {
        let ca = r
            .as_array()
            .ok_or_else(|| MathError::Parse("Each metric row must be an array.".into()))?;
        if ca.len() != n {
            return Err(MathError::Dimension("Metric must be square.".into()));
        }
        let mut row = Vec::with_capacity(n);
        for cell in ca {
            let s = cell
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| cell.to_string());
            row.push(simp(&parse_expr(&s)?));
        }
        g.push(row);
    }

    let (det_g, g_inv) = sym_inverse(&g)?;
    let compute_riemann = params["compute_riemann"].as_bool().unwrap_or(true);

    // Precompute partial derivatives dg[sigma][mu][nu] = d(g_{mu,nu})/dx^sigma
    let mut dg = vec![vec![vec![Expr::zero(); n]; n]; n];
    for sigma in 0..n {
        for mu in 0..n {
            for nu in 0..n {
                if g[mu][nu].contains_var(&coords[sigma]) {
                    dg[sigma][mu][nu] = simp_fast(&differentiate(&g[mu][nu], &coords[sigma])?);
                }
            }
        }
    }

    // Christoffel symbols Γ^λ_{μν} = 1/2 * Σ_σ g^{λσ} (∂_μ g_{νσ} + ∂_ν g_{μσ} - ∂_σ g_{μν})
    let mut gamma = vec![vec![vec![Expr::zero(); n]; n]; n];
    let mut christoffel_nonzero = Vec::new();
    let half = Expr::rat(1, 2);
    for lam in 0..n {
        for mu in 0..n {
            for nu in mu..n {
                let mut sum_terms = Vec::new();
                for sigma in 0..n {
                    if g_inv[lam][sigma].is_zero() {
                        continue;
                    }
                    let bracket = simp_fast(&Expr::Add(vec![
                        dg[mu][nu][sigma].clone(),
                        dg[nu][mu][sigma].clone(),
                        Expr::neg(dg[sigma][mu][nu].clone()),
                    ]));
                    if !bracket.is_zero() {
                        sum_terms.push(Expr::mul(g_inv[lam][sigma].clone(), bracket));
                    }
                }
                if !sum_terms.is_empty() {
                    let val = simp(&Expr::mul(half.clone(), Expr::Add(sum_terms)));
                    if !val.is_zero() {
                        gamma[lam][mu][nu] = val.clone();
                        gamma[lam][nu][mu] = val.clone();
                        christoffel_nonzero.push(json!({
                            "indices": format!("Gamma^{}_{{{},{}}}", coords[lam], coords[mu], coords[nu]),
                            "upper": lam,
                            "lower": [mu, nu],
                            "expr": to_pretty(&val),
                            "latex": to_latex(&val),
                        }));
                    }
                }
            }
        }
    }

    let mut out = json!({
        "coords": coords,
        "dimension": n,
        "det_g": to_pretty(&det_g),
        "det_g_latex": to_latex(&det_g),
        "inverse_metric": g_inv.iter().map(|r| r.iter().map(to_pretty).collect::<Vec<_>>()).collect::<Vec<_>>(),
        "christoffel": christoffel_nonzero,
    });

    if compute_riemann {
        // R^ρ_{σμν} = ∂_μ Γ^ρ_{νσ} - ∂_ν Γ^ρ_{μσ} + Σ_λ (Γ^ρ_{μλ} Γ^λ_{νσ} - Γ^ρ_{νλ} Γ^λ_{μσ})
        let mut riemann = vec![vec![vec![vec![Expr::zero(); n]; n]; n]; n];
        let mut riemann_nonzero = Vec::new();
        for rho in 0..n {
            for sigma in 0..n {
                for mu in 0..n {
                    for nu in (mu + 1)..n {
                        let mut terms = Vec::new();
                        if gamma[rho][nu][sigma].contains_var(&coords[mu]) {
                            terms.push(differentiate(&gamma[rho][nu][sigma], &coords[mu])?);
                        }
                        if gamma[rho][mu][sigma].contains_var(&coords[nu]) {
                            terms.push(Expr::neg(differentiate(&gamma[rho][mu][sigma], &coords[nu])?));
                        }
                        for lam in 0..n {
                            if !gamma[rho][mu][lam].is_zero() && !gamma[lam][nu][sigma].is_zero() {
                                terms.push(Expr::mul(
                                    gamma[rho][mu][lam].clone(),
                                    gamma[lam][nu][sigma].clone(),
                                ));
                            }
                            if !gamma[rho][nu][lam].is_zero() && !gamma[lam][mu][sigma].is_zero() {
                                terms.push(Expr::neg(Expr::mul(
                                    gamma[rho][nu][lam].clone(),
                                    gamma[lam][mu][sigma].clone(),
                                )));
                            }
                        }
                        if !terms.is_empty() {
                            let val = simp(&Expr::Add(terms));
                            if !val.is_zero() {
                                riemann[rho][sigma][mu][nu] = val.clone();
                                riemann[rho][sigma][nu][mu] = simp_fast(&Expr::neg(val.clone()));
                                riemann_nonzero.push(json!({
                                    "indices": format!("R^{}_{{{},{},{}}}", coords[rho], coords[sigma], coords[mu], coords[nu]),
                                    "expr": to_pretty(&val),
                                    "latex": to_latex(&val),
                                }));
                            }
                        }
                    }
                }
            }
        }

        // Ricci tensor R_{μν} = Σ_ρ R^ρ_{μρν}
        let mut ricci = vec![vec![Expr::zero(); n]; n];
        for mu in 0..n {
            for nu in 0..n {
                let terms: Vec<Expr> = (0..n)
                    .filter_map(|rho| {
                        let e = &riemann[rho][mu][rho][nu];
                        if e.is_zero() { None } else { Some(e.clone()) }
                    })
                    .collect();
                if !terms.is_empty() {
                    ricci[mu][nu] = simp(&Expr::Add(terms));
                }
            }
        }

        // Ricci scalar R = Σ_{μ,ν} g^{μν} R_{μν}
        let mut r_scalar_terms = Vec::new();
        for mu in 0..n {
            for nu in 0..n {
                if !g_inv[mu][nu].is_zero() && !ricci[mu][nu].is_zero() {
                    r_scalar_terms.push(Expr::mul(g_inv[mu][nu].clone(), ricci[mu][nu].clone()));
                }
            }
        }
        let r_scalar = if r_scalar_terms.is_empty() {
            Expr::zero()
        } else {
            simp(&Expr::Add(r_scalar_terms))
        };

        // Einstein tensor G_{μν} = R_{μν} - 1/2 R g_{μν}
        let mut einstein = vec![vec![Expr::zero(); n]; n];
        for mu in 0..n {
            for nu in 0..n {
                einstein[mu][nu] = simp(&Expr::sub(
                    ricci[mu][nu].clone(),
                    Expr::Mul(vec![half.clone(), r_scalar.clone(), g[mu][nu].clone()]),
                ));
            }
        }

        out["riemann"] = json!(riemann_nonzero);
        out["ricci_tensor"] = json!(ricci.iter().map(|r| r.iter().map(to_pretty).collect::<Vec<_>>()).collect::<Vec<_>>());
        out["ricci_scalar"] = json!(to_pretty(&r_scalar));
        out["ricci_scalar_latex"] = json!(to_latex(&r_scalar));
        out["einstein_tensor"] = json!(einstein.iter().map(|r| r.iter().map(to_pretty).collect::<Vec<_>>()).collect::<Vec<_>>());

        let env = parse_env_map(params);
        if !env.is_empty() {
            let eval_opt = |e: &Expr| e.eval_f64(&env).unwrap_or(f64::NAN);
            let g_num: Vec<Vec<f64>> = g.iter().map(|r| r.iter().map(eval_opt).collect()).collect();
            let ginv_num: Vec<Vec<f64>> = g_inv.iter().map(|r| r.iter().map(eval_opt).collect()).collect();
            let ric_num: Vec<Vec<Value>> = ricci.iter().map(|r| r.iter().map(|e| f64_to_json(eval_opt(e))).collect()).collect();
            let ein_num: Vec<Vec<Value>> = einstein.iter().map(|r| r.iter().map(|e| f64_to_json(eval_opt(e))).collect()).collect();
            let r_num = eval_opt(&r_scalar);

            // Compute numeric Riemann R^rho_{sigma mu nu} and Kretschmann K = R^{abcd} R_{abcd}
            let mut r_up_ddd = vec![vec![vec![vec![0.0f64; n]; n]; n]; n];
            for a in 0..n {
                for b in 0..n {
                    for c in 0..n {
                        for d in 0..n {
                            r_up_ddd[a][b][c][d] = eval_opt(&riemann[a][b][c][d]);
                        }
                    }
                }
            }
            // Lower first index: R_{abcd} = sum_e g_{ae} R^e_{bcd}
            let mut r_down = vec![vec![vec![vec![0.0f64; n]; n]; n]; n];
            for a in 0..n {
                for b in 0..n {
                    for c in 0..n {
                        for d in 0..n {
                            let mut s = 0.0;
                            for e in 0..n {
                                s += g_num[a][e] * r_up_ddd[e][b][c][d];
                            }
                            r_down[a][b][c][d] = s;
                        }
                    }
                }
            }
            // Raise all indices via K = sum_{a..d, e..h} g^{ae} g^{bf} g^{cg} g^{dh} R_{abcd} R_{efgh}
            // Optimize using two-step contraction: first raise b,c,d? Actually n <= 4 -> 4^8 is 65k max, do sequential index raising!
            let mut t1 = vec![vec![vec![vec![0.0f64; n]; n]; n]; n];
            for a in 0..n {
                for b in 0..n {
                    for c in 0..n {
                        for d in 0..n {
                            let mut s = 0.0;
                            for e in 0..n {
                                s += ginv_num[a][e] * r_down[e][b][c][d];
                            }
                            t1[a][b][c][d] = s;
                        }
                    }
                }
            }
            let mut t2 = vec![vec![vec![vec![0.0f64; n]; n]; n]; n];
            for a in 0..n {
                for b in 0..n {
                    for c in 0..n {
                        for d in 0..n {
                            let mut s = 0.0;
                            for e in 0..n {
                                s += ginv_num[b][e] * t1[a][e][c][d];
                            }
                            t2[a][b][c][d] = s;
                        }
                    }
                }
            }
            let mut t3 = vec![vec![vec![vec![0.0f64; n]; n]; n]; n];
            for a in 0..n {
                for b in 0..n {
                    for c in 0..n {
                        for d in 0..n {
                            let mut s = 0.0;
                            for e in 0..n {
                                s += ginv_num[c][e] * t2[a][b][e][d];
                            }
                            t3[a][b][c][d] = s;
                        }
                    }
                }
            }
            let mut kretsch = 0.0;
            for a in 0..n {
                for b in 0..n {
                    for c in 0..n {
                        for d in 0..n {
                            let mut r_up_d = 0.0;
                            for e in 0..n {
                                r_up_d += ginv_num[d][e] * t3[a][b][c][e];
                            }
                            kretsch += r_up_d * r_down[a][b][c][d];
                        }
                    }
                }
            }

            out["numeric_eval"] = json!({
                "point": env,
                "ricci_tensor": ric_num,
                "ricci_scalar": f64_to_json(r_num),
                "einstein_tensor": ein_num,
                "kretschmann_scalar": f64_to_json(kretsch),
            });
        }
    }

    Ok(out)
}

// ============================================================
// 2. Frenet-Serret Frame for Curves in R^2 / R^3
// ============================================================

fn vec3_dot(a: &[Expr; 3], b: &[Expr; 3]) -> Expr {
    simp_fast(&Expr::Add(vec![
        Expr::mul(a[0].clone(), b[0].clone()),
        Expr::mul(a[1].clone(), b[1].clone()),
        Expr::mul(a[2].clone(), b[2].clone()),
    ]))
}

fn vec3_cross(a: &[Expr; 3], b: &[Expr; 3]) -> [Expr; 3] {
    [
        simp_fast(&Expr::sub(
            Expr::mul(a[1].clone(), b[2].clone()),
            Expr::mul(a[2].clone(), b[1].clone()),
        )),
        simp_fast(&Expr::sub(
            Expr::mul(a[2].clone(), b[0].clone()),
            Expr::mul(a[0].clone(), b[2].clone()),
        )),
        simp_fast(&Expr::sub(
            Expr::mul(a[0].clone(), b[1].clone()),
            Expr::mul(a[1].clone(), b[0].clone()),
        )),
    ]
}

fn op_curve_frenet(params: &Value) -> MathResult<Value> {
    let arr = params["curve"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'curve' array of 2 or 3 component expressions.".into()))?;
    if arr.len() != 2 && arr.len() != 3 {
        return Err(MathError::Dimension("Curve must have 2 or 3 components.".into()));
    }
    let t = params["parameter"].as_str().unwrap_or("t");
    let parse_comp = |i: usize| -> MathResult<Expr> {
        if i >= arr.len() {
            return Ok(Expr::zero());
        }
        let s = arr[i].as_str().map(String::from).unwrap_or_else(|| arr[i].to_string());
        Ok(simp(&parse_expr(&s)?))
    };
    let r = [parse_comp(0)?, parse_comp(1)?, parse_comp(2)?];
    let r1 = [
        simp_fast(&differentiate(&r[0], t)?),
        simp_fast(&differentiate(&r[1], t)?),
        simp_fast(&differentiate(&r[2], t)?),
    ];
    let r2 = [
        simp_fast(&differentiate(&r1[0], t)?),
        simp_fast(&differentiate(&r1[1], t)?),
        simp_fast(&differentiate(&r1[2], t)?),
    ];
    let r3 = [
        simp_fast(&differentiate(&r2[0], t)?),
        simp_fast(&differentiate(&r2[1], t)?),
        simp_fast(&differentiate(&r2[2], t)?),
    ];

    let speed_sq = simp(&vec3_dot(&r1, &r1));
    let speed = simp(&Expr::sqrt(speed_sq.clone()));
    let cross12 = vec3_cross(&r1, &r2);
    let cross_sq = simp(&vec3_dot(&cross12, &cross12));
    let cross_norm = simp(&Expr::sqrt(cross_sq.clone()));
    let kappa = simp(&Expr::div(
        cross_norm,
        Expr::pow(speed_sq.clone(), Expr::rat(3, 2)),
    ));
    let tau = if cross_sq.is_zero() {
        Expr::zero()
    } else {
        simp(&Expr::div(vec3_dot(&cross12, &r3), cross_sq))
    };

    let mut out = json!({
        "parameter": t,
        "velocity": r1.iter().map(to_pretty).collect::<Vec<_>>(),
        "acceleration": r2.iter().map(to_pretty).collect::<Vec<_>>(),
        "jerk": r3.iter().map(to_pretty).collect::<Vec<_>>(),
        "speed": to_pretty(&speed),
        "speed_latex": to_latex(&speed),
        "curvature": to_pretty(&kappa),
        "curvature_latex": to_latex(&kappa),
        "torsion": to_pretty(&tau),
        "torsion_latex": to_latex(&tau),
    });

    if let Some(t0) = params["evaluate_at"].as_f64() {
        let eval_v3 = |v: &[Expr; 3]| -> [f64; 3] {
            [
                v[0].eval_at(t, t0).unwrap_or(0.0),
                v[1].eval_at(t, t0).unwrap_or(0.0),
                v[2].eval_at(t, t0).unwrap_or(0.0),
            ]
        };
        let norm3 = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let cross3 = |a: [f64; 3], b: [f64; 3]| [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let dot3 = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let scale3 = |v: [f64; 3], s: f64| [v[0] * s, v[1] * s, v[2] * s];

        let v1 = eval_v3(&r1);
        let v2 = eval_v3(&r2);
        let v3 = eval_v3(&r3);
        let sp = norm3(v1);
        let c12 = cross3(v1, v2);
        let cn = norm3(c12);
        let t_vec = if sp > 1e-14 { scale3(v1, 1.0 / sp) } else { [0.0; 3] };
        let b_vec = if cn > 1e-14 { scale3(c12, 1.0 / cn) } else { [0.0; 3] };
        let n_vec = cross3(b_vec, t_vec);
        let k_val = if sp > 1e-14 { cn / (sp * sp * sp) } else { 0.0 };
        let tau_val = if cn > 1e-14 { dot3(c12, v3) / (cn * cn) } else { 0.0 };

        out["frenet_at"] = json!({
            "t": t0,
            "speed": f64_to_json(sp),
            "curvature": f64_to_json(k_val),
            "torsion": f64_to_json(tau_val),
            "T": t_vec.map(f64_to_json),
            "N": n_vec.map(f64_to_json),
            "B": b_vec.map(f64_to_json),
        });
    }

    if let Some(range) = params["arc_length_range"].as_array()
        && range.len() == 2
        && let (Some(a), Some(b)) = (range[0].as_f64(), range[1].as_f64())
    {
        let (len, err) = quad_adaptive(&|x| speed.eval_at(t, x), a, b, 1e-9)?;
        out["arc_length"] = json!({ "interval": [a, b], "value": len, "error_estimate": err });
    }

    Ok(out)
}

// ============================================================
// 3. Parametric Surface Fundamental Forms & Curvatures
// ============================================================

fn op_surface_forms(params: &Value) -> MathResult<Value> {
    let arr = params["surface"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'surface' array [x(u,v), y(u,v), z(u,v)].".into()))?;
    if arr.len() != 3 {
        return Err(MathError::Dimension("Surface must have exactly 3 components [x, y, z].".into()));
    }
    let u = params["u_var"].as_str().unwrap_or("u");
    let v = params["v_var"].as_str().unwrap_or("v");
    let r = [
        simp(&parse_expr(&arr[0].as_str().map(String::from).unwrap_or_else(|| arr[0].to_string()))?),
        simp(&parse_expr(&arr[1].as_str().map(String::from).unwrap_or_else(|| arr[1].to_string()))?),
        simp(&parse_expr(&arr[2].as_str().map(String::from).unwrap_or_else(|| arr[2].to_string()))?),
    ];
    let ru = [
        simp_fast(&differentiate(&r[0], u)?),
        simp_fast(&differentiate(&r[1], u)?),
        simp_fast(&differentiate(&r[2], u)?),
    ];
    let rv = [
        simp_fast(&differentiate(&r[0], v)?),
        simp_fast(&differentiate(&r[1], v)?),
        simp_fast(&differentiate(&r[2], v)?),
    ];
    let ruu = [
        simp_fast(&differentiate(&ru[0], u)?),
        simp_fast(&differentiate(&ru[1], u)?),
        simp_fast(&differentiate(&ru[2], u)?),
    ];
    let ruv = [
        simp_fast(&differentiate(&ru[0], v)?),
        simp_fast(&differentiate(&ru[1], v)?),
        simp_fast(&differentiate(&ru[2], v)?),
    ];
    let rvv = [
        simp_fast(&differentiate(&rv[0], v)?),
        simp_fast(&differentiate(&rv[1], v)?),
        simp_fast(&differentiate(&rv[2], v)?),
    ];

    let e_ff = simp(&vec3_dot(&ru, &ru));
    let f_ff = simp(&vec3_dot(&ru, &rv));
    let g_ff = simp(&vec3_dot(&rv, &rv));
    let eg_f2 = simp(&Expr::sub(
        Expr::mul(e_ff.clone(), g_ff.clone()),
        Expr::pow(f_ff.clone(), Expr::int(2)),
    ));
    let n_unnorm = vec3_cross(&ru, &rv);
    let n_len = simp(&Expr::sqrt(eg_f2.clone()));

    let l_num = simp(&vec3_dot(&ruu, &n_unnorm));
    let m_num = simp(&vec3_dot(&ruv, &n_unnorm));
    let n_num = simp(&vec3_dot(&rvv, &n_unnorm));

    let l_ff = simp(&Expr::div(l_num.clone(), n_len.clone()));
    let m_ff = simp(&Expr::div(m_num.clone(), n_len.clone()));
    let n_ff = simp(&Expr::div(n_num.clone(), n_len));

    let k_gauss = simp(&Expr::div(
        Expr::sub(
            Expr::mul(l_num.clone(), n_num.clone()),
            Expr::pow(m_num.clone(), Expr::int(2)),
        ),
        Expr::pow(eg_f2.clone(), Expr::int(2)),
    ));
    let h_mean = simp(&Expr::div(
        Expr::Add(vec![
            Expr::mul(e_ff.clone(), n_num),
            Expr::neg(Expr::Mul(vec![Expr::int(2), f_ff.clone(), m_num])),
            Expr::mul(g_ff.clone(), l_num),
        ]),
        Expr::Mul(vec![Expr::int(2), Expr::pow(eg_f2.clone(), Expr::rat(3, 2))]),
    ));

    let mut out = json!({
        "params": [u, v],
        "first_fundamental_form": {
            "E": to_pretty(&e_ff),
            "F": to_pretty(&f_ff),
            "G": to_pretty(&g_ff),
            "EG_minus_F2": to_pretty(&eg_f2),
        },
        "second_fundamental_form": {
            "L": to_pretty(&l_ff),
            "M": to_pretty(&m_ff),
            "N": to_pretty(&n_ff),
        },
        "gaussian_curvature": to_pretty(&k_gauss),
        "gaussian_curvature_latex": to_latex(&k_gauss),
        "mean_curvature": to_pretty(&h_mean),
        "mean_curvature_latex": to_latex(&h_mean),
    });

    let env = parse_env_map(params);
    if !env.is_empty() {
        let ev = |e: &Expr| e.eval_f64(&env).unwrap_or(f64::NAN);
        let k_val = ev(&k_gauss);
        let h_val = ev(&h_mean);
        let disc = (h_val * h_val - k_val).max(0.0).sqrt();
        out["numeric_eval"] = json!({
            "point": env,
            "E": f64_to_json(ev(&e_ff)),
            "F": f64_to_json(ev(&f_ff)),
            "G": f64_to_json(ev(&g_ff)),
            "L": f64_to_json(ev(&l_ff)),
            "M": f64_to_json(ev(&m_ff)),
            "N": f64_to_json(ev(&n_ff)),
            "gaussian_curvature": f64_to_json(k_val),
            "mean_curvature": f64_to_json(h_val),
            "principal_curvatures": [f64_to_json(h_val + disc), f64_to_json(h_val - disc)],
        });
    }

    Ok(out)
}

// ============================================================
// 4. ND-Tensor Operations (einsum, outer, contract, symmetrize)
// ============================================================

#[derive(Debug, Clone)]
struct Tensor {
    shape: Vec<usize>,
    data: Vec<f64>,
}

impl Tensor {
    fn from_json(v: &Value) -> MathResult<Self> {
        let mut shape = Vec::new();
        let mut data = Vec::new();
        fn walk(val: &Value, depth: usize, shape: &mut Vec<usize>, data: &mut Vec<f64>) -> MathResult<()> {
            if let Some(f) = val.as_f64() {
                if depth < shape.len() {
                    return Err(MathError::Dimension("Ragged tensor nesting.".into()));
                }
                data.push(f);
                if data.len() > MAX_TENSOR_ELEMS {
                    return Err(MathError::Safety(format!("Tensor exceeds max element limit ({MAX_TENSOR_ELEMS}).")));
                }
                return Ok(());
            }
            let arr = val
                .as_array()
                .ok_or_else(|| MathError::Parse("Tensor entries must be nested numeric arrays.".into()))?;
            if arr.is_empty() {
                return Err(MathError::Dimension("Tensor dimensions cannot be empty.".into()));
            }
            if depth == shape.len() {
                shape.push(arr.len());
            } else if shape[depth] != arr.len() {
                return Err(MathError::Dimension("Ragged tensor shape.".into()));
            }
            for item in arr {
                walk(item, depth + 1, shape, data)?;
            }
            Ok(())
        }
        walk(v, 0, &mut shape, &mut data)?;
        let expected: usize = shape.iter().product();
        if expected != data.len() {
            return Err(MathError::Dimension("Inconsistent tensor dimensions.".into()));
        }
        Ok(Self { shape, data })
    }

    fn strides(&self) -> Vec<usize> {
        let mut s = vec![1usize; self.shape.len()];
        for i in (0..self.shape.len()).rev().skip(1) {
            s[i] = s[i + 1] * self.shape[i + 1];
        }
        s
    }

    fn to_json(&self) -> Value {
        if self.shape.is_empty() {
            return f64_to_json(self.data[0]);
        }
        fn build(shape: &[usize], data: &[f64]) -> Value {
            if shape.len() == 1 {
                return Value::Array(data.iter().map(|&x| f64_to_json(x)).collect());
            }
            let chunk: usize = shape[1..].iter().product();
            Value::Array(
                (0..shape[0])
                    .map(|i| build(&shape[1..], &data[i * chunk..(i + 1) * chunk]))
                    .collect(),
            )
        }
        build(&self.shape, &self.data)
    }
}

fn op_tensor_ops(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("einsum").to_lowercase();
    match sub_op.as_str() {
        "einsum" => {
            let eq = params["equation"]
                .as_str()
                .ok_or_else(|| MathError::Parse("Provide einsum 'equation' e.g. 'ij,jk->ik'.".into()))?
                .replace(' ', "");
            let t_arr = params["tensors"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'tensors' array.".into()))?;
            let tensors: Vec<Tensor> = t_arr.iter().map(Tensor::from_json).collect::<MathResult<_>>()?;
            let (lhs_s, rhs_s) = if let Some((l, r)) = eq.split_once("->") {
                (l, Some(r))
            } else {
                (eq.as_str(), None)
            };
            let in_subs: Vec<Vec<char>> = lhs_s
                .split(',')
                .map(|s| s.chars().collect())
                .collect();
            if in_subs.len() != tensors.len() {
                return Err(MathError::Dimension(format!(
                    "Einsum specifies {} operand(s) but {} tensor(s) provided.",
                    in_subs.len(),
                    tensors.len()
                )));
            }
            let mut dim_map: BTreeMap<char, usize> = BTreeMap::new();
            let mut freq: BTreeMap<char, usize> = BTreeMap::new();
            for (subs, t) in in_subs.iter().zip(tensors.iter()) {
                if subs.len() != t.shape.len() {
                    return Err(MathError::Dimension(format!(
                        "Subscript {:?} length does not match tensor rank {}.",
                        subs,
                        t.shape.len()
                    )));
                }
                for (&ch, &d) in subs.iter().zip(t.shape.iter()) {
                    if !ch.is_ascii_alphabetic() {
                        return Err(MathError::Parse(format!("Invalid einsum index '{ch}'.")));
                    }
                    *freq.entry(ch).or_insert(0) += 1;
                    if let Some(&prev) = dim_map.get(&ch) {
                        if prev != d {
                            return Err(MathError::Dimension(format!(
                                "Einsum index '{ch}' has conflicting dimensions {prev} vs {d}."
                            )));
                        }
                    } else {
                        dim_map.insert(ch, d);
                    }
                }
            }
            let out_subs: Vec<char> = match rhs_s {
                Some(r) => {
                    let cs: Vec<char> = r.chars().collect();
                    let mut seen_r = HashSet::new();
                    for &c in &cs {
                        if !dim_map.contains_key(&c) {
                            return Err(MathError::Parse(format!("Output index '{c}' does not appear on LHS.")));
                        }
                        if !seen_r.insert(c) {
                            return Err(MathError::Parse(format!("Duplicate output index '{c}'.")));
                        }
                    }
                    cs
                }
                None => freq
                    .iter()
                    .filter(|(_, count)| **count == 1)
                    .map(|(&c, _)| c)
                    .collect(),
            };
            let all_idx: Vec<char> = dim_map.keys().copied().collect();
            let idx_pos: HashMap<char, usize> = all_idx.iter().enumerate().map(|(i, &c)| (c, i)).collect();
            let idx_dims: Vec<usize> = all_idx.iter().map(|c| dim_map[c]).collect();
            let total_iters: u64 = idx_dims.iter().try_fold(1u64, |acc, &d| acc.checked_mul(d as u64)).ok_or_else(|| {
                MathError::Safety("Einsum iteration space overflows u64.".into())
            })?;
            if total_iters > MAX_EINSUM_ITERS {
                return Err(MathError::Safety(format!(
                    "Einsum requires {total_iters} iterations (limit {MAX_EINSUM_ITERS})."
                )));
            }

            let out_shape: Vec<usize> = out_subs.iter().map(|c| dim_map[c]).collect();
            let out_len: usize = out_shape.iter().product();
            let mut out_data = vec![0.0f64; out_len];
            let out_tensor = Tensor { shape: out_shape.clone(), data: Vec::new() };
            let out_strides = out_tensor.strides();
            let in_strides: Vec<Vec<usize>> = tensors.iter().map(Tensor::strides).collect();
            let in_pos_maps: Vec<Vec<usize>> = in_subs
                .iter()
                .map(|subs| subs.iter().map(|c| idx_pos[c]).collect())
                .collect();
            let out_pos_map: Vec<usize> = out_subs.iter().map(|c| idx_pos[c]).collect();

            let mut cur = vec![0usize; all_idx.len()];
            for _ in 0..total_iters {
                let mut prod = 1.0;
                for (ti, t) in tensors.iter().enumerate() {
                    let mut offset = 0usize;
                    for (&pos, &st) in in_pos_maps[ti].iter().zip(in_strides[ti].iter()) {
                        offset += cur[pos] * st;
                    }
                    prod *= t.data[offset];
                }
                let mut out_off = 0usize;
                for (&pos, &st) in out_pos_map.iter().zip(out_strides.iter()) {
                    out_off += cur[pos] * st;
                }
                out_data[out_off] += prod;

                // Increment multi-index
                for k in (0..cur.len()).rev() {
                    cur[k] += 1;
                    if cur[k] < idx_dims[k] {
                        break;
                    }
                    cur[k] = 0;
                }
            }
            let res = Tensor { shape: out_shape.clone(), data: out_data };
            Ok(json!({ "equation": eq, "shape": out_shape, "result": res.to_json() }))
        }
        "outer" => {
            let t_arr = params["tensors"]
                .as_array()
                .filter(|a| a.len() == 2)
                .ok_or_else(|| MathError::Parse("Provide 'tensors': [A, B] for outer product.".into()))?;
            let a = Tensor::from_json(&t_arr[0])?;
            let b = Tensor::from_json(&t_arr[1])?;
            let mut shape = a.shape.clone();
            shape.extend_from_slice(&b.shape);
            let total: usize = shape.iter().product();
            if total > MAX_TENSOR_ELEMS {
                return Err(MathError::Safety("Outer product exceeds element limit.".into()));
            }
            let mut data = Vec::with_capacity(total);
            for &x in &a.data {
                for &y in &b.data {
                    data.push(x * y);
                }
            }
            let res = Tensor { shape: shape.clone(), data };
            Ok(json!({ "shape": shape, "result": res.to_json() }))
        }
        "contract" => {
            let t = Tensor::from_json(
                params.get("tensor").ok_or_else(|| MathError::Parse("Provide 'tensor'.".into()))?,
            )?;
            let axes = params["axes"]
                .as_array()
                .filter(|a| a.len() == 2)
                .ok_or_else(|| MathError::Parse("Provide 'axes': [axis1, axis2].".into()))?;
            let a1 = axes[0].as_u64().ok_or_else(|| MathError::Parse("Axis must be integer.".into()))? as usize;
            let a2 = axes[1].as_u64().ok_or_else(|| MathError::Parse("Axis must be integer.".into()))? as usize;
            if a1 == a2 || a1 >= t.shape.len() || a2 >= t.shape.len() {
                return Err(MathError::Dimension("Invalid contraction axes.".into()));
            }
            if t.shape[a1] != t.shape[a2] {
                return Err(MathError::Dimension("Contracted axes must have equal dimension.".into()));
            }
            let out_shape: Vec<usize> = t
                .shape
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != a1 && i != a2)
                .map(|(_, &d)| d)
                .collect();
            let out_len: usize = out_shape.iter().product();
            let mut out_data = vec![0.0f64; out_len];
            let strides = t.strides();
            let trace_dim = t.shape[a1];
            let rem_axes: Vec<usize> = (0..t.shape.len()).filter(|&i| i != a1 && i != a2).collect();
            let mut cur = vec![0usize; out_shape.len()];
            for out_slot in &mut out_data {
                let mut base = 0usize;
                for (&ax, &idx) in rem_axes.iter().zip(cur.iter()) {
                    base += idx * strides[ax];
                }
                let mut sum = 0.0;
                for k in 0..trace_dim {
                    sum += t.data[base + k * (strides[a1] + strides[a2])];
                }
                *out_slot = sum;
                for p in (0..cur.len()).rev() {
                    cur[p] += 1;
                    if cur[p] < out_shape[p] {
                        break;
                    }
                    cur[p] = 0;
                }
            }
            let res = Tensor { shape: out_shape.clone(), data: out_data };
            Ok(json!({ "axes": [a1, a2], "shape": out_shape, "result": res.to_json() }))
        }
        "symmetrize" | "antisymmetrize" => {
            let t = Tensor::from_json(
                params.get("tensor").ok_or_else(|| MathError::Parse("Provide 'tensor'.".into()))?,
            )?;
            let r = t.shape.len();
            if r == 0 || r > MAX_SYM_RANK {
                return Err(MathError::Safety(format!("(Anti)symmetrization supports rank 1..={MAX_SYM_RANK}.")));
            }
            let d = t.shape[0];
            if !t.shape.iter().all(|&x| x == d) {
                return Err(MathError::Dimension("All axes must have equal dimension for (anti)symmetrization.".into()));
            }
            let anti = sub_op == "antisymmetrize";
            let perms = all_perms(r);
            let inv_fact = 1.0 / (perms.len() as f64);
            let strides = t.strides();
            let mut out_data = vec![0.0f64; t.data.len()];
            let mut cur = vec![0usize; r];
            for slot in &mut out_data {
                let mut acc = 0.0;
                for (perm, sign) in &perms {
                    let mut off = 0usize;
                    for (ax, &p_idx) in perm.iter().enumerate() {
                        off += cur[p_idx] * strides[ax];
                    }
                    acc += if anti { *sign * t.data[off] } else { t.data[off] };
                }
                *slot = acc * inv_fact;
                for k in (0..r).rev() {
                    cur[k] += 1;
                    if cur[k] < d {
                        break;
                    }
                    cur[k] = 0;
                }
            }
            let res = Tensor { shape: t.shape.clone(), data: out_data };
            Ok(json!({ "mode": sub_op, "shape": t.shape, "result": res.to_json() }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown tensor_ops sub_op '{sub_op}'."))),
    }
}

fn all_perms(n: usize) -> Vec<(Vec<usize>, f64)> {
    let mut out = Vec::new();
    let mut cur: Vec<usize> = (0..n).collect();
    fn generate(k: usize, cur: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, f64)>) {
        if k == cur.len() {
            let mut inv = 0usize;
            for i in 0..cur.len() {
                for j in (i + 1)..cur.len() {
                    if cur[i] > cur[j] {
                        inv += 1;
                    }
                }
            }
            out.push((cur.clone(), if inv.is_multiple_of(2) { 1.0 } else { -1.0 }));
            return;
        }
        for i in k..cur.len() {
            cur.swap(k, i);
            generate(k + 1, cur, out);
            cur.swap(k, i);
        }
    }
    generate(0, &mut cur, &mut out);
    out
}
