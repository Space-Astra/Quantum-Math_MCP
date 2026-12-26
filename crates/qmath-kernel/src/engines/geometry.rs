//! 2D & 3D Analytic and Computational Geometry Engine.
//!
//! Includes triangle solver, polygon area/centroid/convex hull/point-in-polygon,
//! conic section classifier, line/plane/circle intersections, 2D/3D/quaternion transforms,
//! and coordinate system conversions (Cartesian <-> Polar / Cylindrical / Spherical).

use std::f64::consts::PI;

use nalgebra::{Matrix3, UnitQuaternion, Vector3};
use serde_json::{Value, json};

use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

fn parse_pt(v: &Value) -> MathResult<Vec<f64>> {
    v.as_array()
        .ok_or_else(|| MathError::Parse("Point/vector must be numeric array.".into()))?
        .iter()
        .map(|x| x.as_f64().ok_or_else(|| MathError::Parse("Non-numeric coordinate.".into())))
        .collect()
}

fn parse_pts2(v: &Value) -> MathResult<Vec<(f64, f64)>> {
    let arr = v.as_array().ok_or_else(|| MathError::Parse("Provide 'points' as array of [x, y].".into()))?;
    arr.iter()
        .map(|p| {
            let c = parse_pt(p)?;
            if c.len() != 2 {
                return Err(MathError::Dimension("Expected 2D point [x, y].".into()));
            }
            Ok((c[0], c[1]))
        })
        .collect()
}

/// Graham scan / Andrew monotone chain 2D convex hull.
fn convex_hull(pts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut p = pts.to_vec();
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    p.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12);
    if p.len() <= 2 {
        return p;
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower = Vec::new();
    for &pt in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], pt) <= 0.0 {
            lower.pop();
        }
        lower.push(pt);
    }
    let mut upper = Vec::new();
    for &pt in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], pt) <= 0.0 {
            upper.pop();
        }
        upper.push(pt);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

pub fn dispatch_geometry(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "triangle_solve" => {
            let a_opt = params["a"].as_f64();
            let b_opt = params["b"].as_f64();
            let c_opt = params["c"].as_f64();
            let deg = params["degrees"].as_bool().unwrap_or(true);
            let to_rad = |x: f64| if deg { x * PI / 180.0 } else { x };
            let ang_a = params["A"].as_f64().map(to_rad);
            let ang_b = params["B"].as_f64().map(to_rad);
            let ang_c = params["C"].as_f64().map(to_rad);

            let (a, b, c, ra, rb, rc) = match (a_opt, b_opt, c_opt, ang_a, ang_b, ang_c) {
                // SSS
                (Some(a), Some(b), Some(c), _, _, _) => {
                    if a + b <= c || a + c <= b || b + c <= a {
                        return Err(MathError::Domain("Sides violate the triangle inequality.".into()));
                    }
                    let ra = ((b * b + c * c - a * a) / (2.0 * b * c)).clamp(-1.0, 1.0).acos();
                    let rb = ((a * a + c * c - b * b) / (2.0 * a * c)).clamp(-1.0, 1.0).acos();
                    let rc = PI - ra - rb;
                    (a, b, c, ra, rb, rc)
                }
                // SAS (a, b, C)
                (Some(a), Some(b), None, _, _, Some(rc)) => {
                    let c = (a * a + b * b - 2.0 * a * b * rc.cos()).sqrt();
                    let ra = ((b * b + c * c - a * a) / (2.0 * b * c)).clamp(-1.0, 1.0).acos();
                    let rb = PI - ra - rc;
                    (a, b, c, ra, rb, rc)
                }
                // SAS (a, c, B)
                (Some(a), None, Some(c), _, Some(rb), _) => {
                    let b = (a * a + c * c - 2.0 * a * c * rb.cos()).sqrt();
                    let ra = ((b * b + c * c - a * a) / (2.0 * b * c)).clamp(-1.0, 1.0).acos();
                    let rc = PI - ra - rb;
                    (a, b, c, ra, rb, rc)
                }
                // SAS (b, c, A)
                (None, Some(b), Some(c), Some(ra), _, _) => {
                    let a = (b * b + c * c - 2.0 * b * c * ra.cos()).sqrt();
                    let rb = ((a * a + c * c - b * b) / (2.0 * a * c)).clamp(-1.0, 1.0).acos();
                    let rc = PI - ra - rb;
                    (a, b, c, ra, rb, rc)
                }
                // ASA / AAS (two angles + one side)
                (a_o, b_o, c_o, ra_o, rb_o, rc_o)
                    if [ra_o.is_some(), rb_o.is_some(), rc_o.is_some()].iter().filter(|&&x| x).count() >= 2 =>
                {
                    let (ra, rb, rc) = match (ra_o, rb_o, rc_o) {
                        (Some(x), Some(y), _) => (x, y, PI - x - y),
                        (Some(x), None, Some(z)) => (x, PI - x - z, z),
                        (None, Some(y), Some(z)) => (PI - y - z, y, z),
                        _ => unreachable!(),
                    };
                    if ra <= 0.0 || rb <= 0.0 || rc <= 0.0 {
                        return Err(MathError::Domain("Triangle angles must sum to < 180 deg and be positive.".into()));
                    }
                    let k = if let Some(a) = a_o {
                        a / ra.sin()
                    } else if let Some(b) = b_o {
                        b / rb.sin()
                    } else if let Some(c) = c_o {
                        c / rc.sin()
                    } else {
                        return Err(MathError::Parse("Provide at least one side length.".into()));
                    };
                    (k * ra.sin(), k * rb.sin(), k * rc.sin(), ra, rb, rc)
                }
                _ => return Err(MathError::Parse("Provide SSS (a,b,c), SAS, or ASA/AAS triangle parameters.".into())),
            };

            let p = a + b + c;
            let s = 0.5 * p;
            let area = (s * (s - a) * (s - b) * (s - c)).max(0.0).sqrt();
            let inradius = area / s;
            let circumradius = (a * b * c) / (4.0 * area);
            Ok(json!({
                "sides": { "a": a, "b": b, "c": c },
                "angles_deg": { "A": ra * 180.0 / PI, "B": rb * 180.0 / PI, "C": rc * 180.0 / PI },
                "angles_rad": { "A": ra, "B": rb, "C": rc },
                "perimeter": p,
                "area": area,
                "inradius": inradius,
                "circumradius": circumradius,
                "altitudes": { "h_a": 2.0 * area / a, "h_b": 2.0 * area / b, "h_c": 2.0 * area / c },
            }))
        }
        "polygon_metrics" => {
            let pts = parse_pts2(&params["points"])?;
            if pts.len() < 3 {
                return Err(MathError::Dimension("Polygon requires at least 3 vertices.".into()));
            }
            let n = pts.len();
            let mut signed_area2 = 0.0;
            let mut perimeter = 0.0;
            let mut cx = 0.0;
            let mut cy = 0.0;
            for i in 0..n {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % n];
                let cross = x0 * y1 - x1 * y0;
                signed_area2 += cross;
                cx += (x0 + x1) * cross;
                cy += (y0 + y1) * cross;
                perimeter += (x1 - x0).hypot(y1 - y0);
            }
            let area = 0.5 * signed_area2.abs();
            let centroid = if signed_area2.abs() > 1e-12 {
                [cx / (3.0 * signed_area2), cy / (3.0 * signed_area2)]
            } else {
                [
                    pts.iter().map(|p| p.0).sum::<f64>() / (n as f64),
                    pts.iter().map(|p| p.1).sum::<f64>() / (n as f64),
                ]
            };
            let hull = convex_hull(&pts);
            let test_pt = params.get("test_point").and_then(|v| parse_pt(v).ok());
            let inside = test_pt.map(|tp| {
                let (tx, ty) = (tp[0], tp[1]);
                let mut inside = false;
                let mut j = n - 1;
                for i in 0..n {
                    let (xi, yi) = pts[i];
                    let (xj, yj) = pts[j];
                    if ((yi > ty) != (yj > ty)) && (tx < (xj - xi) * (ty - yi) / (yj - yi) + xi) {
                        inside = !inside;
                    }
                    j = i;
                }
                inside
            });
            Ok(json!({
                "vertex_count": n,
                "area": area,
                "perimeter": perimeter,
                "centroid": centroid,
                "is_convex": hull.len() == n,
                "convex_hull": hull.iter().map(|&(x, y)| json!([x, y])).collect::<Vec<_>>(),
                "test_point_inside": inside,
            }))
        }
        "conic_analysis" => {
            // A*x^2 + B*x*y + C*y^2 + D*x + E*y + F = 0
            let a = params["A"].as_f64().unwrap_or(0.0);
            let b = params["B"].as_f64().unwrap_or(0.0);
            let c = params["C"].as_f64().unwrap_or(0.0);
            let d = params["D"].as_f64().unwrap_or(0.0);
            let e = params["E"].as_f64().unwrap_or(0.0);
            let f = params["F"].as_f64().unwrap_or(0.0);
            let disc = b * b - 4.0 * a * c;
            let det3 = Matrix3::new(a, b / 2.0, d / 2.0, b / 2.0, c, e / 2.0, d / 2.0, e / 2.0, f).determinant();
            let kind = if det3.abs() < 1e-11 {
                "Degenerate conic"
            } else if disc.abs() < 1e-11 {
                "Parabola"
            } else if disc < 0.0 {
                if (a - c).abs() < 1e-11 && b.abs() < 1e-11 { "Circle" } else { "Ellipse" }
            } else {
                "Hyperbola"
            };
            let theta_rad = if b.abs() < 1e-12 { 0.0 } else { 0.5 * b.atan2(a - c) };
            let center = if disc.abs() > 1e-11 {
                let cx = (2.0 * c * d - b * e) / disc;
                let cy = (2.0 * a * e - b * d) / disc;
                Some([cx, cy])
            } else {
                None
            };
            Ok(json!({
                "type": kind,
                "discriminant_B2_minus_4AC": disc,
                "rotation_angle_deg": theta_rad * 180.0 / PI,
                "center": center,
                "determinant": det3,
            }))
        }
        "coord_convert" => {
            let from = params["from"].as_str().unwrap_or("cartesian").to_lowercase();
            let to = params["to"].as_str().unwrap_or("spherical").to_lowercase();
            let coords = parse_pt(&params["coords"])?;
            let (x, y, z) = match from.as_str() {
                "cartesian" => (coords[0], coords.get(1).copied().unwrap_or(0.0), coords.get(2).copied().unwrap_or(0.0)),
                "polar" => (coords[0] * coords[1].cos(), coords[0] * coords[1].sin(), 0.0),
                "cylindrical" => (coords[0] * coords[1].cos(), coords[0] * coords[1].sin(), coords.get(2).copied().unwrap_or(0.0)),
                "spherical" => {
                    // physics convention: (r, theta=polar from +z, phi=azimuth from +x)
                    let (r, th, ph) = (coords[0], coords[1], coords.get(2).copied().unwrap_or(0.0));
                    (r * th.sin() * ph.cos(), r * th.sin() * ph.sin(), r * th.cos())
                }
                _ => return Err(MathError::Unsupported(format!("Unknown source coord system '{from}'."))),
            };
            let out = match to.as_str() {
                "cartesian" => json!({ "x": x, "y": y, "z": z }),
                "polar" => json!({ "r": x.hypot(y), "theta_rad": y.atan2(x), "theta_deg": y.atan2(x) * 180.0 / PI }),
                "cylindrical" => json!({ "rho": x.hypot(y), "phi_rad": y.atan2(x), "z": z }),
                "spherical" => {
                    let r = (x * x + y * y + z * z).sqrt();
                    let theta = if r > 1e-15 { (z / r).clamp(-1.0, 1.0).acos() } else { 0.0 };
                    let phi = y.atan2(x);
                    json!({ "r": r, "theta_polar_rad": theta, "phi_azimuth_rad": phi, "theta_deg": theta * 180.0 / PI, "phi_deg": phi * 180.0 / PI })
                }
                _ => return Err(MathError::Unsupported(format!("Unknown target coord system '{to}'."))),
            };
            Ok(json!({ "from": from, "to": to, "result": out }))
        }
        "transform_3d" | "rotate_3d" => {
            let p = parse_pt(&params["point"])?;
            let axis = parse_pt(&params["axis"])?;
            if p.len() != 3 || axis.len() != 3 {
                return Err(MathError::Dimension("3D rotation requires 3D 'point' and 'axis'.".into()));
            }
            let angle = params["angle_rad"]
                .as_f64()
                .or_else(|| params["angle_deg"].as_f64().map(|d| d * PI / 180.0))
                .ok_or_else(|| MathError::Parse("Provide 'angle_rad' or 'angle_deg'.".into()))?;
            let v = Vector3::new(p[0], p[1], p[2]);
            let ax = nalgebra::Unit::new_normalize(Vector3::new(axis[0], axis[1], axis[2]));
            let q = UnitQuaternion::from_axis_angle(&ax, angle);
            let rot_v = q * v;
            let mat = q.to_rotation_matrix();
            let m = mat.matrix();
            Ok(json!({
                "rotated_point": [f64_to_json(rot_v.x), f64_to_json(rot_v.y), f64_to_json(rot_v.z)],
                "quaternion_wxyz": [q.w, q.i, q.j, q.k],
                "rotation_matrix": [
                    [m[(0, 0)], m[(0, 1)], m[(0, 2)]],
                    [m[(1, 0)], m[(1, 1)], m[(1, 2)]],
                    [m[(2, 0)], m[(2, 1)], m[(2, 2)]],
                ]
            }))
        }
        "distance_intersection" => {
            let p1 = parse_pt(&params["p1"])?;
            let p2 = parse_pt(&params["p2"])?;
            if let (Some(q1v), Some(q2v)) = (params.get("q1"), params.get("q2")) {
                let q1 = parse_pt(q1v)?;
                let q2 = parse_pt(q2v)?;
                if p1.len() == 2 && p2.len() == 2 && q1.len() == 2 && q2.len() == 2 {
                    let (dx1, dy1) = (p2[0] - p1[0], p2[1] - p1[1]);
                    let (dx2, dy2) = (q2[0] - q1[0], q2[1] - q1[1]);
                    let det = dx1 * dy2 - dy1 * dx2;
                    if det.abs() < 1e-12 {
                        return Ok(json!({ "parallel": true, "intersection": null }));
                    }
                    let t = ((q1[0] - p1[0]) * dy2 - (q1[1] - p1[1]) * dx2) / det;
                    let ix = p1[0] + t * dx1;
                    let iy = p1[1] + t * dy1;
                    return Ok(json!({ "parallel": false, "intersection": [ix, iy] }));
                }
            }
            if p1.len() != p2.len() {
                return Err(MathError::Dimension("Points must have equal dimension.".into()));
            }
            let dist = p1.iter().zip(p2.iter()).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
            let mid: Vec<f64> = p1.iter().zip(p2.iter()).map(|(a, b)| 0.5 * (a + b)).collect();
            Ok(json!({ "euclidean_distance": dist, "midpoint": mid }))
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown geometry_coords operation '{op}'. Supported: triangle_solve, polygon_metrics, conic_analysis, coord_convert, transform_3d, distance_intersection."
        ))),
    }
}
