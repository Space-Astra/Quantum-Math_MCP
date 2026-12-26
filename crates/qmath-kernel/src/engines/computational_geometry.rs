//! Computational Geometry, CAD Curves & 3D Mesh Topology Engine (Pure Rust).
//!
//! Operations:
//! - `delaunay_voronoi`: Bowyer-Watson Delaunay triangulation & dual Voronoi diagram edges
//! - `closest_farthest_pair`: Closest pair, farthest pair (diameter), bbox & exact 2D Minimum Enclosing Circle
//! - `polygon_ops`: Ear-clipping triangulation (concave OK), Sutherland-Hodgman clipping & convex Minkowski sum
//! - `bezier_bspline`: De Casteljau Bézier curves (eval/derivative/arc length) & Cox-de Boor B-splines
//! - `mesh_topology`: 3D triangle mesh V/E/F, Euler characteristic χ, genus, closed manifold, area & signed volume

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::safety::{MathError, MathResult};

/// Master dispatcher for `computational_geometry`.
pub fn dispatch_comp_geom(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "delaunay_voronoi" => op_delaunay_voronoi(params),
        "closest_farthest_pair" => op_closest_farthest(params),
        "polygon_ops" => op_polygon_ops(params),
        "bezier_bspline" => op_bezier_bspline(params),
        "mesh_topology" => op_mesh_topology(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown computational_geometry operation '{op}'. Supported: delaunay_voronoi, closest_farthest_pair, polygon_ops, bezier_bspline, mesh_topology."
        ))),
    }
}

fn parse_pts2(v: &Value) -> MathResult<Vec<[f64; 2]>> {
    let arr = v.as_array().ok_or_else(|| MathError::Parse("Provide 2D points array [[x,y], ...].".into()))?;
    arr.iter()
        .map(|p| {
            let pa = p.as_array().filter(|a| a.len() >= 2).ok_or_else(|| MathError::Parse("Each point must be [x, y].".into()))?;
            Ok([
                pa[0].as_f64().ok_or_else(|| MathError::Parse("Numeric coord required.".into()))?,
                pa[1].as_f64().ok_or_else(|| MathError::Parse("Numeric coord required.".into()))?,
            ])
        })
        .collect()
}

fn parse_pts_nd(v: &Value) -> MathResult<(Vec<Vec<f64>>, usize)> {
    let arr = v.as_array().ok_or_else(|| MathError::Parse("Provide points array.".into()))?;
    if arr.is_empty() {
        return Err(MathError::Dimension("Points array cannot be empty.".into()));
    }
    let dim = arr[0].as_array().ok_or_else(|| MathError::Parse("Point must be array.".into()))?.len();
    if !(2..=3).contains(&dim) {
        return Err(MathError::Dimension("Points must be 2D or 3D.".into()));
    }
    let pts: Vec<Vec<f64>> = arr
        .iter()
        .map(|p| {
            let pa = p.as_array().ok_or_else(|| MathError::Parse("Point must be array.".into()))?;
            if pa.len() != dim {
                return Err(MathError::Dimension("Inconsistent point dimensions.".into()));
            }
            pa.iter()
                .map(|c| c.as_f64().ok_or_else(|| MathError::Parse("Numeric coord required.".into())))
                .collect::<MathResult<_>>()
        })
        .collect::<MathResult<_>>()?;
    Ok((pts, dim))
}

fn circumcircle(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<([f64; 2], f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-14 {
        return None;
    }
    let a2 = a[0] * a[0] + a[1] * a[1];
    let b2 = b[0] * b[0] + b[1] * b[1];
    let c2 = c[0] * c[0] + c[1] * c[1];
    let ux = (a2 * (b[1] - c[1]) + b2 * (c[1] - a[1]) + c2 * (a[1] - b[1])) / d;
    let uy = (a2 * (c[0] - b[0]) + b2 * (a[0] - c[0]) + c2 * (b[0] - a[0])) / d;
    let r2 = (a[0] - ux).powi(2) + (a[1] - uy).powi(2);
    Some(([ux, uy], r2))
}

fn tri_area2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs()
}

// ============================================================
// 1. Bowyer-Watson Delaunay Triangulation & Voronoi Dual
// ============================================================

fn op_delaunay_voronoi(params: &Value) -> MathResult<Value> {
    let orig = parse_pts2(params.get("points").ok_or_else(|| MathError::Parse("Provide 'points'.".into()))?)?;
    let n = orig.len();
    if !(3..=300).contains(&n) {
        return Err(MathError::Domain("Delaunay requires 3..=300 2D points.".into()));
    }
    let min_x = orig.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let max_x = orig.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
    let min_y = orig.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let max_y = orig.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    let dx = max_x - min_x;
    let dy = max_y - min_y;
    let dmax = dx.max(dy).max(1.0);
    let mid_x = 0.5 * (min_x + max_x);
    let mid_y = 0.5 * (min_y + max_y);

    let mut pts = orig.clone();
    pts.push([mid_x - 20.0 * dmax, mid_y - dmax]);
    pts.push([mid_x, mid_y + 20.0 * dmax]);
    pts.push([mid_x + 20.0 * dmax, mid_y - dmax]);

    let mut tris: Vec<[usize; 3]> = vec![[n, n + 1, n + 2]];

    for i in 0..n {
        let p = pts[i];
        let mut bad = Vec::new();
        for (ti, &t) in tris.iter().enumerate() {
            if let Some((cc, r2)) = circumcircle(pts[t[0]], pts[t[1]], pts[t[2]]) {
                let dp2 = (p[0] - cc[0]).powi(2) + (p[1] - cc[1]).powi(2);
                if dp2 <= r2 + 1e-12 {
                    bad.push(ti);
                }
            }
        }
        let mut edge_count: HashMap<(usize, usize), usize> = HashMap::new();
        for &ti in &bad {
            let t = tris[ti];
            for e in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let key = if e.0 < e.1 { e } else { (e.1, e.0) };
                *edge_count.entry(key).or_insert(0) += 1;
            }
        }
        let bad_set: HashSet<usize> = bad.into_iter().collect();
        tris = tris
            .into_iter()
            .enumerate()
            .filter(|(ti, _)| !bad_set.contains(ti))
            .map(|(_, t)| t)
            .collect();
        for ((u, v), cnt) in edge_count {
            if cnt == 1 {
                tris.push([u, v, i]);
            }
        }
    }

    // Remove triangles touching super-triangle
    tris.retain(|t| t[0] < n && t[1] < n && t[2] < n);
    let mut edge_tris: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let mut circumcenters = Vec::with_capacity(tris.len());
    let mut total_area = 0.0;
    for (ti, &t) in tris.iter().enumerate() {
        total_area += tri_area2(orig[t[0]], orig[t[1]], orig[t[2]]);
        circumcenters.push(circumcircle(orig[t[0]], orig[t[1]], orig[t[2]]).map(|(c, _)| c));
        for e in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let key = if e.0 < e.1 { e } else { (e.1, e.0) };
            edge_tris.entry(key).or_default().push(ti);
        }
    }
    let edges: Vec<[usize; 2]> = edge_tris.keys().map(|&(u, v)| [u, v]).collect();
    let mut voronoi_edges = Vec::new();
    for t_list in edge_tris.values() {
        if t_list.len() == 2
            && let (Some(c1), Some(c2)) = (circumcenters[t_list[0]], circumcenters[t_list[1]])
        {
            voronoi_edges.push(json!([c1, c2]));
        }
    }
    let euler = (n as i64) - (edges.len() as i64) + (tris.len() as i64);

    Ok(json!({
        "vertices": n,
        "triangles": tris,
        "edges": edges,
        "circumcenters": circumcenters,
        "voronoi_edges": voronoi_edges,
        "total_area": total_area,
        "euler_characteristic_v_e_f": euler,
    }))
}

// ============================================================
// 2. Closest/Farthest Pair & Minimum Enclosing Circle
// ============================================================

fn circle_from_2(a: [f64; 2], b: [f64; 2]) -> ([f64; 2], f64) {
    let c = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
    let r = (a[0] - c[0]).hypot(a[1] - c[1]);
    (c, r)
}

fn in_circle(p: [f64; 2], c: [f64; 2], r: f64) -> bool {
    (p[0] - c[0]).hypot(p[1] - c[1]) <= r + 1e-12
}

fn min_enclosing_circle(pts: &[[f64; 2]]) -> ([f64; 2], f64) {
    // Deterministic incremental O(n) expected / exact 3-boundary algorithm
    let mut c = pts[0];
    let mut r = 0.0;
    for i in 1..pts.len() {
        if !in_circle(pts[i], c, r) {
            c = pts[i];
            r = 0.0;
            for j in 0..i {
                if !in_circle(pts[j], c, r) {
                    (c, r) = circle_from_2(pts[i], pts[j]);
                    for &pk in &pts[..j] {
                        if !in_circle(pk, c, r)
                            && let Some((cc, r2)) = circumcircle(pts[i], pts[j], pk)
                        {
                            c = cc;
                            r = r2.sqrt();
                        }
                    }
                }
            }
        }
    }
    (c, r)
}

fn op_closest_farthest(params: &Value) -> MathResult<Value> {
    let (pts, dim) = parse_pts_nd(params.get("points").ok_or_else(|| MathError::Parse("Provide 'points'.".into()))?)?;
    let n = pts.len();
    if !(2..=2000).contains(&n) {
        return Err(MathError::Domain("Requires 2..=2000 points.".into()));
    }
    let mut min_d = f64::INFINITY;
    let mut max_d = -1.0_f64;
    let (mut ci, mut cj) = (0, 1);
    let (mut fi, mut fj) = (0, 1);
    for i in 0..n {
        for j in (i + 1)..n {
            let d = pts[i]
                .iter()
                .zip(&pts[j])
                .map(|(a, b)| (a - b) * (a - b))
                .sum::<f64>()
                .sqrt();
            if d < min_d {
                min_d = d;
                ci = i;
                cj = j;
            }
            if d > max_d {
                max_d = d;
                fi = i;
                fj = j;
            }
        }
    }
    let bbox_min: Vec<f64> = (0..dim).map(|k| pts.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min)).collect();
    let bbox_max: Vec<f64> = (0..dim).map(|k| pts.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max)).collect();
    let centroid: Vec<f64> = (0..dim).map(|k| pts.iter().map(|p| p[k]).sum::<f64>() / (n as f64)).collect();

    let mut out = json!({
        "dimension": dim,
        "closest_pair": { "indices": [ci, cj], "distance": min_d },
        "farthest_pair": { "indices": [fi, fj], "diameter": max_d },
        "bounding_box": { "min": bbox_min, "max": bbox_max },
        "centroid": centroid,
    });
    if dim == 2 {
        let p2: Vec<[f64; 2]> = pts.iter().map(|p| [p[0], p[1]]).collect();
        let (center, radius) = min_enclosing_circle(&p2);
        out["min_enclosing_circle"] = json!({ "center": center, "radius": radius });
    }
    Ok(out)
}

// ============================================================
// 3. Polygon Ops (Ear-Clipping, Sutherland-Hodgman, Minkowski Sum)
// ============================================================

fn signed_area(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    let mut s = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        s += poly[i][0] * poly[j][1] - poly[j][0] * poly[i][1];
    }
    0.5 * s
}

fn cross2(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn point_in_tri(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let c1 = cross2(a, b, p);
    let c2 = cross2(b, c, p);
    let c3 = cross2(c, a, p);
    c1 >= -1e-12 && c2 >= -1e-12 && c3 >= -1e-12
}

fn convex_hull(mut pts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross2(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-12 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross2(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-12 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn sutherland_hodgman(subject: &[[f64; 2]], clip_in: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut clip = clip_in.to_vec();
    if signed_area(&clip) < 0.0 {
        clip.reverse();
    }
    let mut output = subject.to_vec();
    for i in 0..clip.len() {
        if output.is_empty() {
            break;
        }
        let a = clip[i];
        let b = clip[(i + 1) % clip.len()];
        let input = output;
        output = Vec::new();
        let inside = |p: [f64; 2]| cross2(a, b, p) >= -1e-12;
        let intersect = |p1: [f64; 2], p2: [f64; 2]| -> [f64; 2] {
            let dc = [b[0] - a[0], b[1] - a[1]];
            let dp = [p2[0] - p1[0], p2[1] - p1[1]];
            let den = dc[0] * dp[1] - dc[1] * dp[0];
            if den.abs() < 1e-15 {
                return p1;
            }
            let t = ((a[0] - p1[0]) * dc[1] - (a[1] - p1[1]) * dc[0]) / (-den);
            [p1[0] + t * dp[0], p1[1] + t * dp[1]]
        };
        let mut s = *input.last().unwrap();
        for &e in &input {
            if inside(e) {
                if !inside(s) {
                    output.push(intersect(s, e));
                }
                output.push(e);
            } else if inside(s) {
                output.push(intersect(s, e));
            }
            s = e;
        }
    }
    output
}

fn op_polygon_ops(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("triangulate").to_lowercase();
    match sub_op.as_str() {
        "triangulate" => {
            let pts = parse_pts2(params.get("polygon").or_else(|| params.get("points")).ok_or_else(|| MathError::Parse("Provide 'polygon'.".into()))?)?;
            if pts.len() < 3 {
                return Err(MathError::Dimension("Polygon requires >= 3 vertices.".into()));
            }
            let area = signed_area(&pts);
            let mut idx: Vec<usize> = (0..pts.len()).collect();
            if area < 0.0 {
                idx.reverse();
            }
            let mut tris = Vec::new();
            let mut guard = 0usize;
            while idx.len() > 3 && guard < pts.len() * pts.len() + 10 {
                let m = idx.len();
                let mut clipped = false;
                for i in 0..m {
                    let prev = idx[(i + m - 1) % m];
                    let curr = idx[i];
                    let next = idx[(i + 1) % m];
                    if cross2(pts[prev], pts[curr], pts[next]) <= 1e-12 {
                        continue;
                    }
                    let has_inside = idx
                        .iter()
                        .any(|&k| k != prev && k != curr && k != next && point_in_tri(pts[k], pts[prev], pts[curr], pts[next]));
                    if !has_inside {
                        tris.push([prev, curr, next]);
                        idx.remove(i);
                        clipped = true;
                        break;
                    }
                }
                if !clipped {
                    break;
                }
                guard += 1;
            }
            if idx.len() == 3 {
                tris.push([idx[0], idx[1], idx[2]]);
            }
            Ok(json!({ "triangles": tris, "area": area.abs() }))
        }
        "clip_convex" => {
            let subj = parse_pts2(params.get("subject").ok_or_else(|| MathError::Parse("Provide 'subject' polygon.".into()))?)?;
            let clip = parse_pts2(params.get("clip").ok_or_else(|| MathError::Parse("Provide convex 'clip' polygon.".into()))?)?;
            let res = sutherland_hodgman(&subj, &clip);
            let area = if res.len() >= 3 { signed_area(&res).abs() } else { 0.0 };
            Ok(json!({ "clipped_polygon": res, "area": area }))
        }
        "minkowski_sum" => {
            let a = parse_pts2(params.get("polygon_a").ok_or_else(|| MathError::Parse("Provide 'polygon_a'.".into()))?)?;
            let b = parse_pts2(params.get("polygon_b").ok_or_else(|| MathError::Parse("Provide 'polygon_b'.".into()))?)?;
            let mut sums = Vec::with_capacity(a.len() * b.len());
            for &pa in &a {
                for &pb in &b {
                    sums.push([pa[0] + pb[0], pa[1] + pb[1]]);
                }
            }
            let hull = convex_hull(sums);
            let area = if hull.len() >= 3 { signed_area(&hull).abs() } else { 0.0 };
            Ok(json!({ "vertices": hull, "area": area }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown polygon_ops sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 4. Bézier (De Casteljau) & B-Spline (Cox-de Boor) Curves
// ============================================================

fn de_casteljau(pts: &[Vec<f64>], t: f64) -> Vec<f64> {
    let mut work = pts.to_vec();
    let d = work[0].len();
    for r in 1..pts.len() {
        for i in 0..(pts.len() - r) {
            for c in 0..d {
                work[i][c] = (1.0 - t) * work[i][c] + t * work[i + 1][c];
            }
        }
    }
    work[0].clone()
}

fn bspline_basis(i: usize, p: usize, u: f64, knots: &[f64]) -> f64 {
    if p == 0 {
        let last = knots.len() - 1;
        let in_span = (knots[i] <= u && u < knots[i + 1])
            || ((u - knots[last]).abs() < 1e-12 && (knots[i + 1] - knots[last]).abs() < 1e-12 && knots[i] < knots[i + 1]);
        return if in_span { 1.0 } else { 0.0 };
    }
    let d1 = knots[i + p] - knots[i];
    let d2 = knots[i + p + 1] - knots[i + 1];
    let t1 = if d1.abs() > 1e-14 { ((u - knots[i]) / d1) * bspline_basis(i, p - 1, u, knots) } else { 0.0 };
    let t2 = if d2.abs() > 1e-14 { ((knots[i + p + 1] - u) / d2) * bspline_basis(i + 1, p - 1, u, knots) } else { 0.0 };
    t1 + t2
}

fn op_bezier_bspline(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("bezier").to_lowercase();
    let (ctrl, dim) = parse_pts_nd(params.get("control_points").ok_or_else(|| MathError::Parse("Provide 'control_points'.".into()))?)?;
    if ctrl.len() < 2 {
        return Err(MathError::Dimension("Need at least 2 control points.".into()));
    }
    let n_samples = params["n_samples"].as_u64().unwrap_or(50).clamp(2, 500) as usize;

    match sub_op.as_str() {
        "bezier" => {
            let deg = ctrl.len() - 1;
            let deriv_ctrl: Vec<Vec<f64>> = (0..deg)
                .map(|i| (0..dim).map(|c| (deg as f64) * (ctrl[i + 1][c] - ctrl[i][c])).collect())
                .collect();
            if let Some(t) = params["t"].as_f64() {
                let pt = de_casteljau(&ctrl, t);
                let deriv = de_casteljau(&deriv_ctrl, t);
                return Ok(json!({ "curve": "bezier", "degree": deg, "t": t, "point": pt, "derivative": deriv }));
            }
            let samples: Vec<Vec<f64>> = (0..n_samples)
                .map(|i| de_casteljau(&ctrl, (i as f64) / ((n_samples - 1) as f64)))
                .collect();
            let arc_len: f64 = samples
                .windows(2)
                .map(|w| w[0].iter().zip(&w[1]).map(|(a, b)| (b - a).powi(2)).sum::<f64>().sqrt())
                .sum();
            Ok(json!({ "curve": "bezier", "degree": deg, "arc_length": arc_len, "samples": samples }))
        }
        "bspline" => {
            let n = ctrl.len();
            let p = params["degree"].as_u64().unwrap_or(3.min(n as u64 - 1)) as usize;
            if p >= n {
                return Err(MathError::Domain("B-spline degree must be < number of control points.".into()));
            }
            let knots: Vec<f64> = if let Some(ka) = params.get("knots").and_then(Value::as_array) {
                ka.iter().filter_map(Value::as_f64).collect()
            } else {
                let m = n + p + 1;
                let inner = m - 2 * (p + 1);
                let mut kv = vec![0.0; p + 1];
                for i in 1..=inner {
                    kv.push((i as f64) / ((inner + 1) as f64));
                }
                kv.extend(std::iter::repeat_n(1.0, p + 1));
                kv
            };
            if knots.len() != n + p + 1 {
                return Err(MathError::Dimension("knots length must equal n_ctrl + degree + 1.".into()));
            }
            let u_min = knots[p];
            let u_max = knots[n];
            let samples: Vec<Vec<f64>> = (0..n_samples)
                .map(|s| {
                    let u = u_min + (u_max - u_min) * (s as f64) / ((n_samples - 1) as f64);
                    let mut pt = vec![0.0; dim];
                    for (i, cp) in ctrl.iter().enumerate() {
                        let bi = bspline_basis(i, p, u, &knots);
                        for c in 0..dim {
                            pt[c] += bi * cp[c];
                        }
                    }
                    pt
                })
                .collect();
            Ok(json!({ "curve": "bspline", "degree": p, "knots": knots, "samples": samples }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown bezier_bspline sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 5. 3D Triangle Mesh Topology (Euler, Genus, Area, Signed Volume)
// ============================================================

fn op_mesh_topology(params: &Value) -> MathResult<Value> {
    let v_arr = params["vertices"].as_array().ok_or_else(|| MathError::Parse("Provide 'vertices' [[x,y,z], ...].".into()))?;
    let f_arr = params["faces"].as_array().ok_or_else(|| MathError::Parse("Provide 'faces' [[i,j,k], ...].".into()))?;
    let verts: Vec<[f64; 3]> = v_arr
        .iter()
        .map(|v| {
            let va = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| MathError::Parse("Each vertex must be [x,y,z].".into()))?;
            Ok([
                va[0].as_f64().ok_or_else(|| MathError::Parse("Numeric vertex required.".into()))?,
                va[1].as_f64().ok_or_else(|| MathError::Parse("Numeric vertex required.".into()))?,
                va[2].as_f64().ok_or_else(|| MathError::Parse("Numeric vertex required.".into()))?,
            ])
        })
        .collect::<MathResult<_>>()?;
    let n_v = verts.len();
    let mut edge_count: HashMap<(usize, usize), usize> = HashMap::new();
    let mut area = 0.0;
    let mut vol6 = 0.0;

    for f in f_arr {
        let fa = f.as_array().filter(|a| a.len() == 3).ok_or_else(|| MathError::Parse("Each face must be [i,j,k].".into()))?;
        let i0 = fa[0].as_u64().ok_or_else(|| MathError::Parse("Face index must be integer.".into()))? as usize;
        let i1 = fa[1].as_u64().ok_or_else(|| MathError::Parse("Face index must be integer.".into()))? as usize;
        let i2 = fa[2].as_u64().ok_or_else(|| MathError::Parse("Face index must be integer.".into()))? as usize;
        if i0 >= n_v || i1 >= n_v || i2 >= n_v {
            return Err(MathError::Domain("Face index out of bounds.".into()));
        }
        let (a, b, c) = (verts[i0], verts[i1], verts[i2]);
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cr = [ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0]];
        area += 0.5 * (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
        let bc = [b[1] * c[2] - b[2] * c[1], b[2] * c[0] - b[0] * c[2], b[0] * c[1] - b[1] * c[0]];
        vol6 += a[0] * bc[0] + a[1] * bc[1] + a[2] * bc[2];
        for e in [(i0, i1), (i1, i2), (i2, i0)] {
            let key = if e.0 < e.1 { e } else { (e.1, e.0) };
            *edge_count.entry(key).or_insert(0) += 1;
        }
    }
    let n_e = edge_count.len();
    let n_f = f_arr.len();
    let boundary_edges = edge_count.values().filter(|&&c| c == 1).count();
    let non_manifold_edges = edge_count.values().filter(|&&c| c > 2).count();
    let closed_manifold = boundary_edges == 0 && non_manifold_edges == 0 && n_f > 0;
    let euler = (n_v as i64) - (n_e as i64) + (n_f as i64);
    let genus = if closed_manifold && euler <= 2 && (2 - euler) % 2 == 0 {
        Some((2 - euler) / 2)
    } else {
        None
    };

    Ok(json!({
        "V": n_v,
        "E": n_e,
        "F": n_f,
        "euler_characteristic": euler,
        "boundary_edges": boundary_edges,
        "non_manifold_edges": non_manifold_edges,
        "is_closed_manifold": closed_manifold,
        "genus": genus,
        "surface_area": area,
        "signed_volume": vol6 / 6.0,
        "volume_abs": (vol6 / 6.0).abs(),
    }))
}
