//! Discrete Mathematics & Graph Theory Engine powered by `petgraph` + `nalgebra`.
//!
//! Supports directed & undirected weighted graphs: analysis (components, SCC, bipartite, DAG,
//! Eulerian), Dijkstra & Bellman-Ford shortest paths, Kruskal MST, Edmonds-Karp Max-Flow/Min-Cut,
//! Topological Sort, Welsh-Powell Coloring, PageRank/Centrality, and Adjacency/Laplacian Spectrum.

use std::collections::{BTreeMap, HashMap, VecDeque};

use nalgebra::DMatrix;
use petgraph::algo::{connected_components, is_cyclic_directed, kosaraju_scc, min_spanning_tree, toposort};
use petgraph::data::Element;
use petgraph::graph::{DiGraph, NodeIndex, UnGraph};
use serde_json::{Value, json};

use crate::response::f64_to_json;
use crate::safety::{MathError, MathResult};

#[derive(Debug, Clone)]
struct GraphSpec {
    nodes: Vec<String>,
    node_idx: HashMap<String, usize>,
    edges: Vec<(usize, usize, f64)>,
    directed: bool,
}

fn parse_graph(params: &Value) -> MathResult<GraphSpec> {
    let directed = params["directed"].as_bool().unwrap_or(false);
    let mut nodes: Vec<String> = Vec::new();
    let mut node_idx: HashMap<String, usize> = HashMap::new();

    let mut ensure_node = |name: String| -> usize {
        if let Some(&idx) = node_idx.get(&name) {
            idx
        } else {
            let idx = nodes.len();
            nodes.push(name.clone());
            node_idx.insert(name, idx);
            idx
        }
    };

    if let Some(narr) = params["nodes"].as_array() {
        for n in narr {
            let s = value_to_node_label(n);
            ensure_node(s);
        }
    }

    let edges_arr = params["edges"]
        .as_array()
        .ok_or_else(|| MathError::Parse("Provide 'edges' array like [[\"A\",\"B\",1.0], ...] or [{\"from\":\"A\",\"to\":\"B\",\"weight\":1}].".into()))?;
    let mut edges = Vec::with_capacity(edges_arr.len());

    for e in edges_arr {
        let (u_lbl, v_lbl, w) = if let Some(arr) = e.as_array() {
            if arr.len() < 2 {
                return Err(MathError::Parse("Each edge array needs at least [u, v].".into()));
            }
            let w = arr.get(2).and_then(Value::as_f64).unwrap_or(1.0);
            (value_to_node_label(&arr[0]), value_to_node_label(&arr[1]), w)
        } else if let Some(obj) = e.as_object() {
            let u = obj.get("from").or_else(|| obj.get("u")).ok_or_else(|| MathError::Parse("Edge missing 'from'/'u'.".into()))?;
            let v = obj.get("to").or_else(|| obj.get("v")).ok_or_else(|| MathError::Parse("Edge missing 'to'/'v'.".into()))?;
            let w = obj.get("weight").or_else(|| obj.get("capacity")).and_then(Value::as_f64).unwrap_or(1.0);
            (value_to_node_label(u), value_to_node_label(v), w)
        } else {
            return Err(MathError::Parse("Invalid edge format.".into()));
        };
        let u = ensure_node(u_lbl);
        let v = ensure_node(v_lbl);
        edges.push((u, v, w));
    }

    if nodes.len() > 2_000 {
        return Err(MathError::Safety("Graph node count capped at 2,000.".into()));
    }

    Ok(GraphSpec {
        nodes,
        node_idx,
        edges,
        directed,
    })
}

fn value_to_node_label(v: &Value) -> String {
    v.as_str()
        .map(String::from)
        .unwrap_or_else(|| v.to_string())
}

fn build_digraph(g: &GraphSpec) -> (DiGraph<usize, f64>, Vec<NodeIndex>) {
    let mut dg = DiGraph::new();
    let idxs: Vec<NodeIndex> = (0..g.nodes.len()).map(|i| dg.add_node(i)).collect();
    for &(u, v, w) in &g.edges {
        dg.add_edge(idxs[u], idxs[v], w);
        if !g.directed {
            dg.add_edge(idxs[v], idxs[u], w);
        }
    }
    (dg, idxs)
}

fn build_ungraph(g: &GraphSpec) -> (UnGraph<usize, f64>, Vec<NodeIndex>) {
    let mut ug = UnGraph::new_undirected();
    let idxs: Vec<NodeIndex> = (0..g.nodes.len()).map(|i| ug.add_node(i)).collect();
    for &(u, v, w) in &g.edges {
        ug.add_edge(idxs[u], idxs[v], w);
    }
    (ug, idxs)
}

fn check_bipartite(g: &GraphSpec) -> (bool, Vec<Vec<String>>) {
    let n = g.nodes.len();
    let mut adj = vec![Vec::new(); n];
    for &(u, v, _) in &g.edges {
        adj[u].push(v);
        adj[v].push(u);
    }
    let mut color = vec![-1i8; n];
    for start in 0..n {
        if color[start] != -1 {
            continue;
        }
        color[start] = 0;
        let mut q = VecDeque::new();
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            for &v in &adj[u] {
                if color[v] == -1 {
                    color[v] = 1 - color[u];
                    q.push_back(v);
                } else if color[v] == color[u] {
                    return (false, vec![]);
                }
            }
        }
    }
    let p0: Vec<String> = (0..n).filter(|&i| color[i] == 0).map(|i| g.nodes[i].clone()).collect();
    let p1: Vec<String> = (0..n).filter(|&i| color[i] == 1).map(|i| g.nodes[i].clone()).collect();
    (true, vec![p0, p1])
}

/// Shortest path via Bellman-Ford (handles negative weights & detects negative cycles) or Dijkstra.
fn shortest_path_bf(g: &GraphSpec, src: usize, dst: Option<usize>) -> MathResult<Value> {
    let n = g.nodes.len();
    let mut dist = vec![f64::INFINITY; n];
    let mut parent: Vec<Option<usize>> = vec![None; n];
    dist[src] = 0.0;

    let mut all_edges = g.edges.clone();
    if !g.directed {
        for &(u, v, w) in &g.edges {
            all_edges.push((v, u, w));
        }
    }

    for _ in 0..n.saturating_sub(1) {
        let mut changed = false;
        for &(u, v, w) in &all_edges {
            if dist[u].is_finite() && dist[u] + w < dist[v] - 1e-12 {
                dist[v] = dist[u] + w;
                parent[v] = Some(u);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for &(u, v, w) in &all_edges {
        if dist[u].is_finite() && dist[u] + w < dist[v] - 1e-12 {
            return Err(MathError::Domain("Graph contains a negative-weight cycle.".into()));
        }
    }

    if let Some(target) = dst {
        if !dist[target].is_finite() {
            return Ok(json!({ "reachable": false, "distance": "Infinity", "path": [] }));
        }
        let mut path = Vec::new();
        let mut cur = Some(target);
        while let Some(c) = cur {
            path.push(g.nodes[c].clone());
            cur = parent[c];
        }
        path.reverse();
        return Ok(json!({
            "reachable": true,
            "source": g.nodes[src],
            "target": g.nodes[target],
            "distance": dist[target],
            "path": path,
        }));
    }

    let dists: BTreeMap<String, Value> = (0..n)
        .map(|i| (g.nodes[i].clone(), f64_to_json(dist[i])))
        .collect();
    Ok(json!({ "source": g.nodes[src], "distances": dists }))
}

/// Edmonds-Karp Max-Flow & Min-Cut (BFS augmenting paths).
fn max_flow_edmonds_karp(g: &GraphSpec, s: usize, t: usize) -> MathResult<Value> {
    let n = g.nodes.len();
    let mut cap = vec![vec![0.0_f64; n]; n];
    for &(u, v, w) in &g.edges {
        if w < 0.0 {
            return Err(MathError::Domain("Edge capacities for max_flow must be non-negative.".into()));
        }
        cap[u][v] += w;
        if !g.directed {
            cap[v][u] += w;
        }
    }
    let orig_cap = cap.clone();
    let mut total_flow = 0.0_f64;

    loop {
        let mut parent = vec![None; n];
        let mut visited = vec![false; n];
        visited[s] = true;
        let mut q = VecDeque::new();
        q.push_back(s);
        while let Some(u) = q.pop_front() {
            for v in 0..n {
                if !visited[v] && cap[u][v] > 1e-12 {
                    visited[v] = true;
                    parent[v] = Some(u);
                    q.push_back(v);
                }
            }
        }
        if !visited[t] {
            break;
        }
        let mut push = f64::INFINITY;
        let mut v = t;
        while let Some(u) = parent[v] {
            push = push.min(cap[u][v]);
            v = u;
        }
        let mut v = t;
        while let Some(u) = parent[v] {
            cap[u][v] -= push;
            cap[v][u] += push;
            v = u;
        }
        total_flow += push;
    }

    // Min-cut: nodes reachable from s in residual graph
    let mut reachable = vec![false; n];
    reachable[s] = true;
    let mut q = VecDeque::new();
    q.push_back(s);
    while let Some(u) = q.pop_front() {
        for v in 0..n {
            if !reachable[v] && cap[u][v] > 1e-12 {
                reachable[v] = true;
                q.push_back(v);
            }
        }
    }
    let mut cut_edges = Vec::new();
    for u in 0..n {
        for v in 0..n {
            if reachable[u] && !reachable[v] && orig_cap[u][v] > 1e-12 {
                cut_edges.push(json!([g.nodes[u], g.nodes[v], orig_cap[u][v]]));
            }
        }
    }

    Ok(json!({
        "source": g.nodes[s],
        "sink": g.nodes[t],
        "max_flow": total_flow,
        "min_cut_edges": cut_edges,
        "source_partition": (0..n).filter(|&i| reachable[i]).map(|i| g.nodes[i].clone()).collect::<Vec<_>>(),
        "sink_partition": (0..n).filter(|&i| !reachable[i]).map(|i| g.nodes[i].clone()).collect::<Vec<_>>(),
    }))
}

/// Welsh-Powell greedy graph coloring.
fn greedy_coloring(g: &GraphSpec) -> Value {
    let n = g.nodes.len();
    let mut adj = vec![Vec::new(); n];
    for &(u, v, _) in &g.edges {
        if u != v {
            adj[u].push(v);
            adj[v].push(u);
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| adj[b].len().cmp(&adj[a].len()));
    let mut color = vec![None::<usize>; n];
    let mut max_c = 0usize;
    for u in order {
        let mut used = vec![false; n + 1];
        for &v in &adj[u] {
            if let Some(c) = color[v] {
                used[c] = true;
            }
        }
        let c = (0..=n).find(|&i| !used[i]).unwrap_or(0);
        color[u] = Some(c);
        max_c = max_c.max(c + 1);
    }
    let mapping: BTreeMap<String, usize> = (0..n)
        .map(|i| (g.nodes[i].clone(), color[i].unwrap_or(0)))
        .collect();
    json!({ "chromatic_upper_bound": max_c, "coloring": mapping })
}

/// PageRank + Degree centrality.
fn centrality(g: &GraphSpec) -> Value {
    let n = g.nodes.len();
    if n == 0 {
        return json!({});
    }
    let mut out_adj = vec![Vec::new(); n];
    let mut deg = vec![0usize; n];
    for &(u, v, _) in &g.edges {
        out_adj[u].push(v);
        deg[u] += 1;
        deg[v] += 1;
        if !g.directed {
            out_adj[v].push(u);
        }
    }
    let d = 0.85_f64;
    let mut pr = vec![1.0 / (n as f64); n];
    for _ in 0..80 {
        let mut next = vec![(1.0 - d) / (n as f64); n];
        let mut dangling = 0.0;
        for u in 0..n {
            if out_adj[u].is_empty() {
                dangling += pr[u];
            } else {
                let share = d * pr[u] / (out_adj[u].len() as f64);
                for &v in &out_adj[u] {
                    next[v] += share;
                }
            }
        }
        let d_share = d * dangling / (n as f64);
        for val in &mut next {
            *val += d_share;
        }
        pr = next;
    }

    let pagerank: BTreeMap<String, f64> = (0..n).map(|i| (g.nodes[i].clone(), pr[i])).collect();
    let deg_cent: BTreeMap<String, f64> = (0..n)
        .map(|i| {
            let norm = if n > 1 { (n - 1) as f64 } else { 1.0 };
            (g.nodes[i].clone(), (deg[i] as f64) / norm)
        })
        .collect();
    json!({ "pagerank": pagerank, "degree_centrality": deg_cent })
}

/// Master dispatcher for `discrete_graph` tool.
pub fn dispatch_graph(op: &str, params: &Value) -> MathResult<Value> {
    let g = parse_graph(params)?;
    let n = g.nodes.len();
    match op.to_lowercase().as_str() {
        "analyze" => {
            let (ug, _) = build_ungraph(&g);
            let (dg, _) = build_digraph(&g);
            let num_cc = connected_components(&ug);
            let sccs: Vec<Vec<String>> = kosaraju_scc(&dg)
                .into_iter()
                .map(|comp| comp.into_iter().map(|ni| g.nodes[dg[ni]].clone()).collect())
                .collect();
            let (is_bip, bip_parts) = check_bipartite(&g);
            let is_dag = g.directed && !is_cyclic_directed(&dg);
            let mut degrees: BTreeMap<String, usize> = g.nodes.iter().map(|s| (s.clone(), 0)).collect();
            for &(u, v, _) in &g.edges {
                *degrees.get_mut(&g.nodes[u]).unwrap() += 1;
                if !g.directed || u != v {
                    *degrees.get_mut(&g.nodes[v]).unwrap() += 1;
                }
            }
            let odd_deg = degrees.values().filter(|&&d| d % 2 == 1).count();
            let eulerian = !g.directed && num_cc == 1 && (odd_deg == 0 || odd_deg == 2);
            let max_edges = if g.directed { n * n.saturating_sub(1) } else { n * n.saturating_sub(1) / 2 };
            let density = if max_edges > 0 { (g.edges.len() as f64) / (max_edges as f64) } else { 0.0 };

            Ok(json!({
                "directed": g.directed,
                "node_count": n,
                "edge_count": g.edges.len(),
                "density": density,
                "connected_components": num_cc,
                "strongly_connected_components": if g.directed { Some(sccs) } else { None },
                "is_bipartite": is_bip,
                "bipartite_partitions": if is_bip { Some(bip_parts) } else { None },
                "is_dag": is_dag,
                "has_eulerian_trail": eulerian,
                "degrees": degrees,
            }))
        }
        "shortest_path" => {
            let src_lbl = value_to_node_label(&params["source"]);
            let &src = g.node_idx.get(&src_lbl).ok_or_else(|| MathError::Parse(format!("Unknown source node '{src_lbl}'.")))?;
            let dst = if !params["target"].is_null() {
                let dst_lbl = value_to_node_label(&params["target"]);
                Some(*g.node_idx.get(&dst_lbl).ok_or_else(|| MathError::Parse(format!("Unknown target node '{dst_lbl}'.")))?)
            } else {
                None
            };
            shortest_path_bf(&g, src, dst)
        }
        "mst" => {
            let (ug, _) = build_ungraph(&g);
            let mut total_w = 0.0;
            let mut tree_edges = Vec::new();
            for el in min_spanning_tree(&ug) {
                if let Element::Edge { source, target, weight } = el {
                    total_w += weight;
                    tree_edges.push(json!([g.nodes[source], g.nodes[target], weight]));
                }
            }
            Ok(json!({ "total_weight": total_w, "edges": tree_edges }))
        }
        "max_flow" | "min_cut" => {
            let s_lbl = value_to_node_label(&params["source"]);
            let t_lbl = value_to_node_label(&params["target"]);
            let &s = g.node_idx.get(&s_lbl).ok_or_else(|| MathError::Parse(format!("Unknown source '{s_lbl}'.")))?;
            let &t = g.node_idx.get(&t_lbl).ok_or_else(|| MathError::Parse(format!("Unknown sink '{t_lbl}'.")))?;
            max_flow_edmonds_karp(&g, s, t)
        }
        "topological_sort" => {
            let (dg, _) = build_digraph(&g);
            let order = toposort(&dg, None)
                .map_err(|_| MathError::Domain("Graph contains a cycle; no topological ordering exists.".into()))?;
            let labels: Vec<String> = order.into_iter().map(|ni| g.nodes[dg[ni]].clone()).collect();
            Ok(json!({ "order": labels }))
        }
        "coloring" => Ok(greedy_coloring(&g)),
        "centrality" | "pagerank" => Ok(centrality(&g)),
        "spectral" => {
            if n > 200 {
                return Err(MathError::Safety("Graph spectral eigendecomposition capped at 200 nodes.".into()));
            }
            let mut adj = DMatrix::<f64>::zeros(n, n);
            for &(u, v, w) in &g.edges {
                adj[(u, v)] += w;
                if !g.directed {
                    adj[(v, u)] += w;
                }
            }
            let mut lap = DMatrix::<f64>::zeros(n, n);
            for i in 0..n {
                let deg_i: f64 = (0..n).map(|j| adj[(i, j)]).sum();
                lap[(i, i)] = deg_i;
                for j in 0..n {
                    lap[(i, j)] -= adj[(i, j)];
                }
            }
            let adj_eigs: Vec<f64> = adj.symmetric_eigenvalues().iter().copied().collect();
            let mut lap_eigs: Vec<f64> = lap.symmetric_eigenvalues().iter().copied().collect();
            lap_eigs.sort_by(|a, b| a.total_cmp(b));
            let fiedler = lap_eigs.get(1).copied();
            Ok(json!({
                "adjacency_eigenvalues": adj_eigs.iter().map(|&v| f64_to_json(if v.abs() < 1e-12 { 0.0 } else { v })).collect::<Vec<_>>(),
                "laplacian_eigenvalues": lap_eigs.iter().map(|&v| f64_to_json(if v.abs() < 1e-12 { 0.0 } else { v })).collect::<Vec<_>>(),
                "algebraic_connectivity_fiedler": fiedler.map(f64_to_json),
            }))
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown discrete_graph operation '{op}'. Supported: analyze, shortest_path, mst, max_flow, min_cut, topological_sort, coloring, centrality, pagerank, spectral."
        ))),
    }
}
