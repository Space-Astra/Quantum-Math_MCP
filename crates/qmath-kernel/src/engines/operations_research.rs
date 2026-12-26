//! Operations Research, Combinatorial Optimization & Supply Chain Engine (Pure Rust).
//!
//! Operations:
//! - `assignment_hungarian`: Exact O(n^3) Kuhn-Munkres Hungarian algorithm (min or max, rectangular OK)
//! - `knapsack_dp`: Exact 0/1 & unbounded integer DP with backtracking + fractional greedy knapsack
//! - `tsp_solve`: Exact Held-Karp bitmask DP (n <= 16) and Nearest-Neighbor + 2-Opt (n <= 120)
//! - `scheduling_cpm`: Critical Path Method (ES/EF/LS/LF/slack) + PERT variance & deadline probability
//! - `transportation_eoq`: Transportation LP, Economic Order Quantity (EOQ) & Newsvendor model

use std::collections::{HashMap, VecDeque};

use serde_json::{Value, json};
use statrs::distribution::{ContinuousCDF, Normal};

use crate::engines::optimization::solve_lp;
use crate::safety::{MathError, MathResult};

/// Master dispatcher for `operations_research`.
pub fn dispatch_or(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "assignment_hungarian" => op_hungarian(params),
        "knapsack_dp" => op_knapsack(params),
        "tsp_solve" => op_tsp(params),
        "scheduling_cpm" => op_cpm(params),
        "transportation_eoq" => op_transport_eoq(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown operations_research operation '{op}'. Supported: assignment_hungarian, knapsack_dp, tsp_solve, scheduling_cpm, transportation_eoq."
        ))),
    }
}

fn parse_cost_matrix(v: &Value) -> MathResult<Vec<Vec<f64>>> {
    let rows = v
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 2D numeric matrix.".into()))?;
    let m = rows.len();
    if m == 0 {
        return Err(MathError::Dimension("Matrix cannot be empty.".into()));
    }
    let n = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Rows must be arrays.".into()))?
        .len();
    if n == 0 {
        return Err(MathError::Dimension("Matrix cannot have 0 columns.".into()));
    }
    let mut out = Vec::with_capacity(m);
    for r in rows {
        let ca = r.as_array().ok_or_else(|| MathError::Parse("Rows must be arrays.".into()))?;
        if ca.len() != n {
            return Err(MathError::Dimension("Ragged matrix.".into()));
        }
        out.push(
            ca.iter()
                .map(|c| {
                    c.as_f64()
                        .or_else(|| c.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
                        .ok_or_else(|| MathError::Parse("Entries must be numeric.".into()))
                })
                .collect::<MathResult<_>>()?,
        );
    }
    Ok(out)
}

// ============================================================
// 1. Hungarian (Kuhn-Munkres) Assignment Algorithm
// ============================================================

fn op_hungarian(params: &Value) -> MathResult<Value> {
    let orig = parse_cost_matrix(
        params
            .get("cost_matrix")
            .or_else(|| params.get("matrix"))
            .ok_or_else(|| MathError::Parse("Provide 'cost_matrix'.".into()))?,
    )?;
    let maximize = params["maximize"].as_bool().unwrap_or(false);
    let m = orig.len();
    let k = orig[0].len();
    let n = m.max(k);
    if n > 200 {
        return Err(MathError::Safety("Hungarian algorithm capped at 200x200.".into()));
    }

    let mut cost = vec![vec![0.0; n]; n];
    for (i, row) in orig.iter().enumerate() {
        for (j, &c) in row.iter().enumerate() {
            cost[i][j] = if maximize { -c } else { c };
        }
    }

    // Standard 1-indexed Kuhn-Munkres O(n^3)
    let mut u = vec![0.0; n + 1];
    let mut v = vec![0.0; n + 1];
    let mut p = vec![0usize; n + 1];
    let mut way = vec![0usize; n + 1];

    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0usize;
        let mut minv = vec![f64::INFINITY; n + 1];
        let mut used = vec![false; n + 1];
        loop {
            used[j0] = true;
            let i0 = p[j0];
            let mut delta = f64::INFINITY;
            let mut j1 = 0usize;
            for j in 1..=n {
                if !used[j] {
                    let cur = cost[i0 - 1][j - 1] - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=n {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }

    let mut assignments = Vec::new();
    let mut total_cost = 0.0;
    for j in 1..=n {
        let i = p[j];
        if i >= 1 && i <= m && j <= k {
            let c = orig[i - 1][j - 1];
            total_cost += c;
            assignments.push((i - 1, j - 1, c));
        }
    }
    assignments.sort_by_key(|a| a.0);

    Ok(json!({
        "optimal": true,
        "maximize": maximize,
        "total_cost": total_cost,
        "assignments": assignments.into_iter().map(|(r, c, val)| json!({ "row": r, "col": c, "cost": val })).collect::<Vec<_>>(),
    }))
}

// ============================================================
// 2. Knapsack (0/1 DP, Unbounded DP, Fractional Greedy)
// ============================================================

fn op_knapsack(params: &Value) -> MathResult<Value> {
    let kind = params["kind"].as_str().unwrap_or("01").to_lowercase();
    let weights_v = params["weights"].as_array().ok_or_else(|| MathError::Parse("Provide 'weights' array.".into()))?;
    let values_v = params["values"].as_array().ok_or_else(|| MathError::Parse("Provide 'values' array.".into()))?;
    let n = weights_v.len();
    if n == 0 || values_v.len() != n {
        return Err(MathError::Dimension("weights and values must be non-empty and equal length.".into()));
    }

    if kind == "fractional" {
        let cap = params["capacity"].as_f64().ok_or_else(|| MathError::Parse("Provide 'capacity'.".into()))?;
        if cap < 0.0 {
            return Err(MathError::Domain("capacity must be >= 0.".into()));
        }
        let mut items: Vec<(usize, f64, f64)> = weights_v
            .iter()
            .zip(values_v.iter())
            .enumerate()
            .map(|(i, (w, v))| Ok((i, w.as_f64().ok_or_else(|| MathError::Parse("Numeric weight required.".into()))?, v.as_f64().ok_or_else(|| MathError::Parse("Numeric value required.".into()))?)))
            .collect::<MathResult<_>>()?;
        items.sort_by(|a, b| (b.2 / b.1.max(1e-15)).total_cmp(&(a.2 / a.1.max(1e-15))));
        let mut rem = cap;
        let mut total_val = 0.0;
        let mut taken = Vec::new();
        for (idx, w, v) in items {
            if rem <= 0.0 {
                break;
            }
            let frac = if w <= rem { 1.0 } else { rem / w };
            total_val += frac * v;
            rem -= frac * w;
            taken.push(json!({ "item": idx, "fraction": frac, "weight_taken": frac * w, "value_taken": frac * v }));
        }
        return Ok(json!({ "kind": "fractional", "capacity": cap, "total_value": total_val, "items": taken }));
    }

    let cap = params["capacity"].as_u64().ok_or_else(|| MathError::Parse("Provide integer 'capacity'.".into()))? as usize;
    if cap > 50_000 || n > 500 {
        return Err(MathError::Safety("Integer knapsack DP capped at capacity <= 50,000 and items <= 500.".into()));
    }
    let wts: Vec<usize> = weights_v
        .iter()
        .map(|w| w.as_u64().map(|u| u as usize).ok_or_else(|| MathError::Parse("Integer weights required for DP.".into())))
        .collect::<MathResult<_>>()?;
    let vals: Vec<f64> = values_v
        .iter()
        .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("Numeric values required.".into())))
        .collect::<MathResult<_>>()?;

    if kind == "unbounded" {
        let mut dp = vec![0.0; cap + 1];
        let mut choice = vec![None::<usize>; cap + 1];
        for c in 1..=cap {
            for i in 0..n {
                if wts[i] > 0 && wts[i] <= c {
                    let cand = dp[c - wts[i]] + vals[i];
                    if cand > dp[c] {
                        dp[c] = cand;
                        choice[c] = Some(i);
                    }
                }
            }
        }
        let mut counts = vec![0usize; n];
        let mut cur = cap;
        while let Some(idx) = choice[cur] {
            counts[idx] += 1;
            cur -= wts[idx];
        }
        let selected: Vec<Value> = counts
            .iter()
            .enumerate()
            .filter(|(_, c)| **c > 0)
            .map(|(i, &c)| json!({ "item": i, "count": c }))
            .collect();
        let total_w: usize = counts.iter().enumerate().map(|(i, &c)| c * wts[i]).sum();
        return Ok(json!({ "kind": "unbounded", "total_value": dp[cap], "total_weight": total_w, "selected": selected }));
    }

    // 0/1 Knapsack DP with exact backtracking
    let mut dp = vec![vec![0.0_f64; cap + 1]; n + 1];
    for i in 1..=n {
        for c in 0..=cap {
            dp[i][c] = dp[i - 1][c];
            if wts[i - 1] <= c {
                dp[i][c] = dp[i][c].max(dp[i - 1][c - wts[i - 1]] + vals[i - 1]);
            }
        }
    }
    let mut selected = Vec::new();
    let mut c = cap;
    for i in (1..=n).rev() {
        if (dp[i][c] - dp[i - 1][c]).abs() > 1e-12 {
            selected.push(i - 1);
            c -= wts[i - 1];
        }
    }
    selected.reverse();
    let total_w: usize = selected.iter().map(|&i| wts[i]).sum();
    Ok(json!({ "kind": "01", "total_value": dp[n][cap], "total_weight": total_w, "selected_indices": selected }))
}

// ============================================================
// 3. Traveling Salesman Problem (Held-Karp exact / 2-Opt)
// ============================================================

fn tour_len(dist: &[Vec<f64>], tour: &[usize]) -> f64 {
    tour.windows(2).map(|w| dist[w[0]][w[1]]).sum()
}

fn op_tsp(params: &Value) -> MathResult<Value> {
    let dist = parse_cost_matrix(params.get("distance_matrix").ok_or_else(|| MathError::Parse("Provide 'distance_matrix'.".into()))?)?;
    let n = dist.len();
    if n < 2 || dist[0].len() != n {
        return Err(MathError::Dimension("TSP requires square distance matrix of size >= 2.".into()));
    }
    if n <= 16 {
        let full = 1usize << n;
        let mut dp = vec![vec![f64::INFINITY; n]; full];
        let mut parent = vec![vec![n; n]; full];
        dp[1][0] = 0.0;
        for mask in 1..full {
            if mask & 1 == 0 {
                continue;
            }
            for u in 0..n {
                if (mask >> u) & 1 == 0 || !dp[mask][u].is_finite() {
                    continue;
                }
                for v in 0..n {
                    if (mask >> v) & 1 != 0 {
                        continue;
                    }
                    let nm = mask | (1 << v);
                    let cand = dp[mask][u] + dist[u][v];
                    if cand < dp[nm][v] {
                        dp[nm][v] = cand;
                        parent[nm][v] = u;
                    }
                }
            }
        }
        let end_mask = full - 1;
        let mut best_last = 1usize;
        let mut best_cost = f64::INFINITY;
        for u in 1..n {
            let cand = dp[end_mask][u] + dist[u][0];
            if cand < best_cost {
                best_cost = cand;
                best_last = u;
            }
        }
        let mut tour = Vec::with_capacity(n + 1);
        let mut cur = best_last;
        let mut mask = end_mask;
        while cur != 0 && cur < n {
            tour.push(cur);
            let prev = parent[mask][cur];
            mask ^= 1 << cur;
            cur = prev;
        }
        tour.push(0);
        tour.reverse();
        tour.push(0);
        return Ok(json!({
            "method": "exact_held_karp",
            "optimal": true,
            "cities": n,
            "tour": tour,
            "total_distance": best_cost,
        }));
    }

    if n > 120 {
        return Err(MathError::Safety("TSP capped at 120 cities.".into()));
    }
    // Nearest-neighbor + exhaustive 2-Opt
    let mut visited = vec![false; n];
    visited[0] = true;
    let mut tour = vec![0usize];
    for _ in 1..n {
        let cur = *tour.last().unwrap();
        let next = (0..n)
            .filter(|&j| !visited[j])
            .min_by(|&a, &b| dist[cur][a].total_cmp(&dist[cur][b]))
            .unwrap();
        visited[next] = true;
        tour.push(next);
    }
    tour.push(0);

    let mut improved = true;
    while improved {
        improved = false;
        for i in 1..(n - 1) {
            for j in (i + 1)..n {
                let mut cand = tour.clone();
                cand[i..=j].reverse();
                if tour_len(&dist, &cand) + 1e-12 < tour_len(&dist, &tour) {
                    tour = cand;
                    improved = true;
                }
            }
        }
    }
    let total = tour_len(&dist, &tour);
    Ok(json!({
        "method": "nearest_neighbor_2opt",
        "optimal": false,
        "cities": n,
        "tour": tour,
        "total_distance": total,
    }))
}

// ============================================================
// 4. Critical Path Method (CPM) & PERT
// ============================================================

fn op_cpm(params: &Value) -> MathResult<Value> {
    let arr = params["tasks"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'tasks' array.".into()))?;
    if arr.is_empty() {
        return Err(MathError::Dimension("tasks cannot be empty.".into()));
    }
    let n = arr.len();
    let mut ids = Vec::with_capacity(n);
    let mut id_map = HashMap::new();
    let mut dur = Vec::with_capacity(n);
    let mut var = Vec::with_capacity(n);
    let mut has_pert = false;
    let mut raw_preds = Vec::with_capacity(n);

    for (i, t) in arr.iter().enumerate() {
        let id = t["id"].as_str().ok_or_else(|| MathError::Parse("Each task needs string 'id'.".into()))?.to_string();
        id_map.insert(id.clone(), i);
        ids.push(id);
        if let (Some(o), Some(m), Some(p)) = (t["optimistic"].as_f64(), t["most_likely"].as_f64(), t["pessimistic"].as_f64()) {
            has_pert = true;
            dur.push((o + 4.0 * m + p) / 6.0);
            var.push(((p - o) / 6.0).powi(2));
        } else {
            let d = t["duration"].as_f64().ok_or_else(|| MathError::Parse("Provide 'duration' or PERT (optimistic, most_likely, pessimistic).".into()))?;
            dur.push(d);
            var.push(0.0);
        }
        let ps: Vec<String> = t["predecessors"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        raw_preds.push(ps);
    }

    let mut preds = vec![Vec::new(); n];
    let mut succs = vec![Vec::new(); n];
    let mut indeg = vec![0usize; n];
    for (i, p_list) in raw_preds.iter().enumerate() {
        for pname in p_list {
            let &pi = id_map.get(pname).ok_or_else(|| MathError::Parse(format!("Unknown predecessor '{pname}'.")))?;
            preds[i].push(pi);
            succs[pi].push(i);
            indeg[i] += 1;
        }
    }

    // Kahn's topological sort
    let mut q: VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut topo = Vec::with_capacity(n);
    while let Some(u) = q.pop_front() {
        topo.push(u);
        for &v in &succs[u] {
            indeg[v] -= 1;
            if indeg[v] == 0 {
                q.push_back(v);
            }
        }
    }
    if topo.len() != n {
        return Err(MathError::Domain("Task dependency graph contains a cycle.".into()));
    }

    let mut es = vec![0.0; n];
    let mut ef = vec![0.0; n];
    for &u in &topo {
        es[u] = preds[u].iter().map(|&p| ef[p]).fold(0.0_f64, f64::max);
        ef[u] = es[u] + dur[u];
    }
    let proj_dur = ef.iter().copied().fold(0.0_f64, f64::max);

    let mut ls = vec![proj_dur; n];
    let mut lf = vec![proj_dur; n];
    for &u in topo.iter().rev() {
        lf[u] = if succs[u].is_empty() {
            proj_dur
        } else {
            succs[u].iter().map(|&s| ls[s]).fold(f64::INFINITY, f64::min)
        };
        ls[u] = lf[u] - dur[u];
    }

    let critical_path: Vec<String> = topo
        .iter()
        .copied()
        .filter(|&u| (ls[u] - es[u]).abs() < 1e-9)
        .map(|u| ids[u].clone())
        .collect();
    let schedule: Vec<Value> = (0..n)
        .map(|u| {
            json!({
                "id": ids[u],
                "duration": dur[u],
                "ES": es[u], "EF": ef[u],
                "LS": ls[u], "LF": lf[u],
                "slack": ls[u] - es[u],
                "critical": (ls[u] - es[u]).abs() < 1e-9,
            })
        })
        .collect();

    let mut out = json!({
        "project_duration": proj_dur,
        "critical_path": critical_path,
        "schedule": schedule,
    });
    if has_pert {
        let p_var: f64 = topo
            .iter()
            .filter(|&&u| (ls[u] - es[u]).abs() < 1e-9)
            .map(|&u| var[u])
            .sum();
        let p_std = p_var.sqrt();
        out["pert_variance"] = json!(p_var);
        out["pert_std"] = json!(p_std);
        if let Some(dl) = params["deadline"].as_f64()
            && p_std > 0.0
        {
            let norm = Normal::new(proj_dur, p_std).unwrap();
            out["deadline"] = json!(dl);
            out["deadline_probability"] = json!(norm.cdf(dl));
        }
    }
    Ok(out)
}

// ============================================================
// 5. Transportation LP, EOQ & Newsvendor Inventory Models
// ============================================================

fn op_transport_eoq(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("eoq").to_lowercase();
    match sub_op.as_str() {
        "eoq" => {
            let d = params["annual_demand"].as_f64().ok_or_else(|| MathError::Parse("Provide 'annual_demand' D.".into()))?;
            let s = params["order_cost"].as_f64().ok_or_else(|| MathError::Parse("Provide 'order_cost' S.".into()))?;
            let h = params["holding_cost"].as_f64().ok_or_else(|| MathError::Parse("Provide 'holding_cost' H.".into()))?;
            if d <= 0.0 || s <= 0.0 || h <= 0.0 {
                return Err(MathError::Domain("D, S, H must be > 0.".into()));
            }
            let q = (2.0 * d * s / h).sqrt();
            let orders_per_year = d / q;
            let total_cost = orders_per_year * s + 0.5 * q * h;
            let mut out = json!({
                "eoq": q,
                "orders_per_year": orders_per_year,
                "cycle_days": 365.0 / orders_per_year,
                "total_annual_cost": total_cost,
            });
            if let Some(lt) = params["lead_time_days"].as_f64() {
                let daily_d = d / 365.0;
                let daily_std = params["daily_std"].as_f64().unwrap_or(0.0);
                let sl = params["service_level"].as_f64().unwrap_or(0.95).clamp(0.5, 0.9999);
                let z = Normal::new(0.0, 1.0).unwrap().inverse_cdf(sl);
                let safety_stock = z * daily_std * lt.sqrt();
                out["reorder_point"] = json!(daily_d * lt + safety_stock);
                out["safety_stock"] = json!(safety_stock);
            }
            Ok(out)
        }
        "newsvendor" => {
            let cu = params["underage_cost"].as_f64().ok_or_else(|| MathError::Parse("Provide 'underage_cost'.".into()))?;
            let co = params["overage_cost"].as_f64().ok_or_else(|| MathError::Parse("Provide 'overage_cost'.".into()))?;
            let mu = params["demand_mean"].as_f64().ok_or_else(|| MathError::Parse("Provide 'demand_mean'.".into()))?;
            let sigma = params["demand_std"].as_f64().ok_or_else(|| MathError::Parse("Provide 'demand_std'.".into()))?;
            let fractile = cu / (cu + co);
            let q_opt = mu + sigma * Normal::new(0.0, 1.0).unwrap().inverse_cdf(fractile);
            Ok(json!({
                "critical_fractile": fractile,
                "optimal_order_quantity": q_opt,
            }))
        }
        "transportation" => {
            let mut supply: Vec<f64> = params["supply"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'supply'.".into()))?
                .iter()
                .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("supply must be numeric.".into())))
                .collect::<MathResult<_>>()?;
            let mut demand: Vec<f64> = params["demand"]
                .as_array()
                .ok_or_else(|| MathError::Parse("Provide 'demand'.".into()))?
                .iter()
                .map(|v| v.as_f64().ok_or_else(|| MathError::Parse("demand must be numeric.".into())))
                .collect::<MathResult<_>>()?;
            let mut costs = parse_cost_matrix(params.get("costs").ok_or_else(|| MathError::Parse("Provide 'costs'.".into()))?)?;
            if costs.len() != supply.len() || costs[0].len() != demand.len() {
                return Err(MathError::Dimension("costs shape must match (len(supply), len(demand)).".into()));
            }
            let sum_s: f64 = supply.iter().sum();
            let sum_d: f64 = demand.iter().sum();
            if sum_s > sum_d + 1e-9 {
                demand.push(sum_s - sum_d);
                for r in &mut costs {
                    r.push(0.0);
                }
            } else if sum_d > sum_s + 1e-9 {
                supply.push(sum_d - sum_s);
                costs.push(vec![0.0; demand.len()]);
            }
            let m = supply.len();
            let n = demand.len();
            let nvars = m * n;
            let c: Vec<f64> = costs.iter().flat_map(|r| r.iter().copied()).collect();
            let mut a_eq = Vec::with_capacity(m + n);
            let mut b_eq = Vec::with_capacity(m + n);
            for (i, &si) in supply.iter().enumerate() {
                let mut row = vec![0.0; nvars];
                for j in 0..n {
                    row[i * n + j] = 1.0;
                }
                a_eq.push(row);
                b_eq.push(si);
            }
            // Drop last redundant demand equality row
            for (j, &dj) in demand.iter().enumerate().take(n - 1) {
                let mut row = vec![0.0; nvars];
                for i in 0..m {
                    row[i * n + j] = 1.0;
                }
                a_eq.push(row);
                b_eq.push(dj);
            }
            let (x_sol, total_cost) = solve_lp(&c, &[], &[], &a_eq, &b_eq, false)?;
            let shipments: Vec<Vec<f64>> = (0..m).map(|i| x_sol[i * n..(i + 1) * n].to_vec()).collect();
            Ok(json!({
                "total_cost": total_cost,
                "shipments": shipments,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown transportation_eoq sub_op '{sub_op}'."))),
    }
}
