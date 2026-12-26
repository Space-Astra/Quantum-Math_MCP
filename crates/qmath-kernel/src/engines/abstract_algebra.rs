//! Abstract Algebra, Finite Fields & Coding Theory Engine (Pure Rust).
//!
//! Operations:
//! - `permutation_ops`: S_n permutations, disjoint cycles, parity/sign, order, power, subgroup generation
//! - `group_analyze`: Finite group Cayley table verifier & structure analyzer (Z_n, D_n, S_3, V_4, Q_8 or custom)
//! - `gf_poly`: Polynomial arithmetic over GF(p)[x], GCD/ExtGCD, pow_mod, Rabin irreducibility test, roots
//! - `gf_field`: Extension field GF(p^n) = GF(p)[x]/(m(x)) arithmetic, inverse, power, order, primitivity
//! - `gf_matrix`: Exact linear algebra over GF(p) (RREF, det, rank, inverse, solve, nullspace)
//! - `linear_code`: Linear [n, k, d] codes over GF(p), parity-check H, exact min distance, syndrome/nearest decoding

use std::collections::{BTreeMap, HashSet, VecDeque};

use num_bigint::BigInt;
use num_traits::ToPrimitive;
use serde_json::{Value, json};

use crate::engines::number_theory::{factor_integer, is_prime};
use crate::safety::{MathError, MathResult};

const MAX_PERM_DEG: usize = 64;
const MAX_SUBGROUP_SIZE: usize = 720;
const MAX_GROUP_ORDER: usize = 64;
const MAX_GF_PRIME: u64 = 1_000_000_000_000;
const MAX_GF_MAT_DIM: usize = 64;
const MAX_CODEWORDS_ENUM: u128 = 65_536;

/// Master dispatcher for `abstract_algebra`.
pub fn dispatch_abstract_algebra(op: &str, params: &Value) -> MathResult<Value> {
    match op.to_lowercase().as_str() {
        "permutation_ops" => op_permutation_ops(params),
        "group_analyze" => op_group_analyze(params),
        "gf_poly" => op_gf_poly(params),
        "gf_field" => op_gf_field(params),
        "gf_matrix" => op_gf_matrix(params),
        "linear_code" => op_linear_code(params),
        _ => Err(MathError::Unsupported(format!(
            "Unknown abstract_algebra operation '{op}'. Supported: permutation_ops, group_analyze, gf_poly, gf_field, gf_matrix, linear_code."
        ))),
    }
}

// ============================================================
// Modular arithmetic helpers over GF(p)
// ============================================================

fn parse_prime(params: &Value, default: Option<u64>) -> MathResult<u64> {
    let p = match params.get("p").or_else(|| params.get("modulus")) {
        Some(v) => {
            if let Some(u) = v.as_u64() {
                u
            } else if let Some(s) = v.as_str() {
                s.trim()
                    .parse::<u64>()
                    .map_err(|_| MathError::Parse(format!("Invalid prime modulus '{s}'.")))?
            } else {
                return Err(MathError::Parse("Prime modulus 'p' must be an integer.".into()));
            }
        }
        None => default.ok_or_else(|| MathError::Parse("Provide prime modulus 'p'.".into()))?,
    };
    if !(2..=MAX_GF_PRIME).contains(&p) {
        return Err(MathError::Safety(format!(
            "Prime modulus p ({p}) must be in 2..={MAX_GF_PRIME}."
        )));
    }
    if !is_prime(&BigInt::from(p)) {
        return Err(MathError::Domain(format!("Modulus p = {p} is not prime.")));
    }
    Ok(p)
}

#[inline]
fn mod_norm(x: i64, p: u64) -> u64 {
    (x as i128).rem_euclid(p as i128) as u64
}

#[inline]
fn mod_add(a: u64, b: u64, p: u64) -> u64 {
    ((a as u128 + b as u128) % p as u128) as u64
}

#[inline]
fn mod_sub(a: u64, b: u64, p: u64) -> u64 {
    if a >= b { a - b } else { p - (b - a) }
}

#[inline]
fn mod_mul(a: u64, b: u64, p: u64) -> u64 {
    ((a as u128 * b as u128) % p as u128) as u64
}

fn mod_inv_u64(a: u64, p: u64) -> MathResult<u64> {
    let a = a % p;
    if a == 0 {
        return Err(MathError::Domain("Zero has no multiplicative inverse in GF(p).".into()));
    }
    // Extended Euclidean algorithm
    let (mut t, mut new_t) = (0i128, 1i128);
    let (mut r, mut new_r) = (p as i128, a as i128);
    while new_r != 0 {
        let q = r / new_r;
        (t, new_t) = (new_t, t - q * new_t);
        (r, new_r) = (new_r, r - q * new_r);
    }
    if r != 1 {
        return Err(MathError::Domain(format!("{a} is not invertible mod {p}.")));
    }
    Ok(t.rem_euclid(p as i128) as u64)
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn lcm_u64(a: u64, b: u64) -> u64 {
    if a == 0 || b == 0 {
        0
    } else {
        (a / gcd_u64(a, b)).saturating_mul(b)
    }
}

// ============================================================
// 1. Permutation Groups (S_n)
// ============================================================

fn validate_perm(p: &[usize]) -> MathResult<()> {
    let n = p.len();
    if n == 0 || n > MAX_PERM_DEG {
        return Err(MathError::Dimension(format!(
            "Permutation degree ({n}) must be in 1..={MAX_PERM_DEG}."
        )));
    }
    let mut seen = vec![false; n];
    for &x in p {
        if x < 1 || x > n || seen[x - 1] {
            return Err(MathError::Domain(format!(
                "Invalid permutation {p:?}: must be a bijection on 1..={n}."
            )));
        }
        seen[x - 1] = true;
    }
    Ok(())
}

fn parse_perm_value(v: &Value, degree_hint: Option<usize>) -> MathResult<Vec<usize>> {
    let arr = v
        .as_array()
        .ok_or_else(|| MathError::Parse("Permutation must be an integer array.".into()))?;
    if arr.is_empty() {
        return Err(MathError::Dimension("Permutation cannot be empty.".into()));
    }
    // Check if disjoint cycles (array of arrays)
    if arr[0].is_array() {
        let mut cycles: Vec<Vec<usize>> = Vec::with_capacity(arr.len());
        let mut max_elem = degree_hint.unwrap_or(1);
        for c in arr {
            let ca = c
                .as_array()
                .ok_or_else(|| MathError::Parse("Each cycle must be an integer array.".into()))?;
            let mut cyc = Vec::with_capacity(ca.len());
            for elem in ca {
                let x = elem
                    .as_u64()
                    .ok_or_else(|| MathError::Parse("Cycle entries must be positive integers.".into()))?
                    as usize;
                if x == 0 || x > MAX_PERM_DEG {
                    return Err(MathError::Domain(format!("Cycle entry {x} out of range 1..={MAX_PERM_DEG}.")));
                }
                max_elem = max_elem.max(x);
                cyc.push(x);
            }
            cycles.push(cyc);
        }
        let mut p: Vec<usize> = (1..=max_elem).collect();
        // Apply cycles right-to-left: compose(c1, compose(c2, ...))
        for cyc in cycles.iter().rev() {
            if cyc.len() <= 1 {
                continue;
            }
            let mut seen_c = HashSet::new();
            for &e in cyc {
                if !seen_c.insert(e) {
                    return Err(MathError::Domain(format!("Duplicate entry {e} inside cycle {cyc:?}.")));
                }
            }
            let mut q: Vec<usize> = (1..=max_elem).collect();
            for i in 0..cyc.len() {
                let from = cyc[i];
                let to = cyc[(i + 1) % cyc.len()];
                q[from - 1] = to;
            }
            p = perm_compose(&q, &p);
        }
        validate_perm(&p)?;
        return Ok(p);
    }

    let p: Vec<usize> = arr
        .iter()
        .map(|x| {
            x.as_u64()
                .map(|u| u as usize)
                .ok_or_else(|| MathError::Parse("Permutation entries must be positive integers.".into()))
        })
        .collect::<MathResult<_>>()?;
    validate_perm(&p)?;
    Ok(p)
}

fn perm_compose(p: &[usize], q: &[usize]) -> Vec<usize> {
    // (p o q)(i) = p(q(i)), 1-based entries
    let n = p.len().max(q.len());
    (1..=n)
        .map(|i| {
            let qi = if i <= q.len() { q[i - 1] } else { i };
            if qi <= p.len() { p[qi - 1] } else { qi }
        })
        .collect()
}

fn perm_inverse(p: &[usize]) -> Vec<usize> {
    let mut inv = vec![0usize; p.len()];
    for (i, &pi) in p.iter().enumerate() {
        inv[pi - 1] = i + 1;
    }
    inv
}

fn perm_power(p: &[usize], k: i64) -> Vec<usize> {
    let n = p.len();
    let mut res: Vec<usize> = (1..=n).collect();
    if k == 0 {
        return res;
    }
    let mut base = if k < 0 { perm_inverse(p) } else { p.to_vec() };
    let mut e = k.unsigned_abs();
    while e > 0 {
        if e & 1 == 1 {
            res = perm_compose(&base, &res);
        }
        e >>= 1;
        if e > 0 {
            base = perm_compose(&base, &base);
        }
    }
    res
}

fn perm_cycles(p: &[usize]) -> Vec<Vec<usize>> {
    let n = p.len();
    let mut visited = vec![false; n];
    let mut cycles = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        let mut cyc = Vec::new();
        let mut cur = start;
        while !visited[cur] {
            visited[cur] = true;
            cyc.push(cur + 1);
            cur = p[cur] - 1;
        }
        if cyc.len() > 1 {
            cycles.push(cyc);
        }
    }
    cycles
}

fn perm_inversions(p: &[usize]) -> usize {
    let mut inv = 0usize;
    for i in 0..p.len() {
        for j in (i + 1)..p.len() {
            if p[i] > p[j] {
                inv += 1;
            }
        }
    }
    inv
}

fn perm_order(p: &[usize]) -> u64 {
    let cycles = perm_cycles(p);
    cycles.iter().fold(1u64, |acc, c| lcm_u64(acc, c.len() as u64))
}

fn analyze_perm_json(p: &[usize]) -> Value {
    let cycles = perm_cycles(p);
    let mut cycle_type: Vec<usize> = cycles.iter().map(Vec::len).collect();
    // Include fixed points as 1-cycles in cycle_type (sorted descending)
    let moved: usize = cycle_type.iter().sum();
    cycle_type.extend(std::iter::repeat_n(1, p.len().saturating_sub(moved)));
    cycle_type.sort_unstable_by(|a, b| b.cmp(a));
    let invs = perm_inversions(p);
    let sign = if invs.is_multiple_of(2) { 1 } else { -1 };
    let order = perm_order(p);
    let cyc_notation = if cycles.is_empty() {
        "()".to_string()
    } else {
        cycles
            .iter()
            .map(|c| {
                format!(
                    "({})",
                    c.iter().map(usize::to_string).collect::<Vec<_>>().join(" ")
                )
            })
            .collect::<Vec<_>>()
            .join("")
    };
    json!({
        "perm": p,
        "degree": p.len(),
        "cycles": cycles,
        "cycle_notation": cyc_notation,
        "cycle_type": cycle_type,
        "order": order,
        "inversions": invs,
        "parity": if sign == 1 { "even" } else { "odd" },
        "sign": sign,
        "inverse": perm_inverse(p),
    })
}

fn op_permutation_ops(params: &Value) -> MathResult<Value> {
    let sub_op = params["sub_op"].as_str().unwrap_or("analyze").to_lowercase();
    let deg_hint = params["degree"].as_u64().map(|d| d as usize);

    if sub_op == "subgroup" {
        let gen_arr = params["generators"]
            .as_array()
            .ok_or_else(|| MathError::Parse("Provide 'generators' array of permutations.".into()))?;
        if gen_arr.is_empty() {
            return Err(MathError::Parse("Provide at least one generator.".into()));
        }
        let mut gens: Vec<Vec<usize>> = gen_arr
            .iter()
            .map(|g| parse_perm_value(g, deg_hint))
            .collect::<MathResult<_>>()?;
        let n = gens
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or(1)
            .max(deg_hint.unwrap_or(1));
        for g in &mut gens {
            while g.len() < n {
                g.push(g.len() + 1);
            }
        }
        let id: Vec<usize> = (1..=n).collect();
        let mut seen: HashSet<Vec<usize>> = HashSet::new();
        let mut queue: VecDeque<Vec<usize>> = VecDeque::new();
        seen.insert(id.clone());
        queue.push_back(id);
        let mut truncated = false;
        while let Some(cur) = queue.pop_front() {
            for g in &gens {
                let next = perm_compose(g, &cur);
                if seen.insert(next.clone()) {
                    if seen.len() >= MAX_SUBGROUP_SIZE {
                        truncated = true;
                        break;
                    }
                    queue.push_back(next);
                }
            }
            if truncated {
                break;
            }
        }
        let mut elements: Vec<Vec<usize>> = seen.into_iter().collect();
        elements.sort();
        let mut order_dist: BTreeMap<String, usize> = BTreeMap::new();
        for el in &elements {
            *order_dist.entry(perm_order(el).to_string()).or_insert(0) += 1;
        }
        let mut is_abelian = true;
        'outer: for i in 0..gens.len() {
            for j in (i + 1)..gens.len() {
                if perm_compose(&gens[i], &gens[j]) != perm_compose(&gens[j], &gens[i]) {
                    is_abelian = false;
                    break 'outer;
                }
            }
        }
        return Ok(json!({
            "degree": n,
            "order": elements.len(),
            "truncated": truncated,
            "is_abelian": is_abelian,
            "order_distribution": order_dist,
            "elements": if elements.len() <= 24 { json!(elements) } else { Value::Null },
        }));
    }

    let p = if let Some(pv) = params.get("perm") {
        parse_perm_value(pv, deg_hint)?
    } else if let Some(cv) = params.get("cycles") {
        parse_perm_value(cv, deg_hint)?
    } else {
        return Err(MathError::Parse("Provide 'perm' (1-based array) or 'cycles'.".into()));
    };

    match sub_op.as_str() {
        "analyze" => Ok(analyze_perm_json(&p)),
        "inverse" => Ok(analyze_perm_json(&perm_inverse(&p))),
        "power" => {
            let k = params["power"]
                .as_i64()
                .ok_or_else(|| MathError::Parse("Provide integer 'power'.".into()))?;
            let pk = perm_power(&p, k);
            let mut info = analyze_perm_json(&pk);
            info["power"] = json!(k);
            Ok(info)
        }
        "compose" => {
            let q = params
                .get("perm_b")
                .ok_or_else(|| MathError::Parse("Provide 'perm_b' for compose.".into()))?;
            let q = parse_perm_value(q, Some(p.len()))?;
            let n = p.len().max(q.len());
            let mut p_ext = p;
            let mut q_ext = q;
            while p_ext.len() < n {
                p_ext.push(p_ext.len() + 1);
            }
            while q_ext.len() < n {
                q_ext.push(q_ext.len() + 1);
            }
            Ok(analyze_perm_json(&perm_compose(&p_ext, &q_ext)))
        }
        _ => Err(MathError::Unsupported(format!("Unknown permutation_ops sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 2. Finite Group Analyzer (Cayley Table)
// ============================================================

fn build_standard_group(name: &str, n: usize) -> MathResult<(String, Vec<String>, Vec<Vec<usize>>)> {
    match name.to_uppercase().as_str() {
        "Z_N" | "ZN" | "C_N" | "CN" => {
            if n == 0 || n > MAX_GROUP_ORDER {
                return Err(MathError::Safety(format!("Z_n order ({n}) must be in 1..={MAX_GROUP_ORDER}.")));
            }
            let labels: Vec<String> = (0..n).map(|i| i.to_string()).collect();
            let table: Vec<Vec<usize>> = (0..n)
                .map(|i| (0..n).map(|j| (i + j) % n).collect())
                .collect();
            Ok((format!("Z_{n}"), labels, table))
        }
        "D_N" | "DN" => {
            if n < 2 || 2 * n > MAX_GROUP_ORDER {
                return Err(MathError::Safety(format!(
                    "Dihedral D_n requires n >= 2 and 2*n <= {MAX_GROUP_ORDER}."
                )));
            }
            // Elements: 0..n are rotations r^i; n..2n are reflections s*r^i
            // Relations: r^n = e, s^2 = e, r*s = s*r^(-1)
            let labels: Vec<String> = (0..n)
                .map(|i| if i == 0 { "e".into() } else { format!("r^{i}") })
                .chain((0..n).map(|i| if i == 0 { "s".into() } else { format!("sr^{i}") }))
                .collect();
            let m = 2 * n;
            let mul = |a: usize, b: usize| -> usize {
                let (sa, ia) = (a >= n, a % n);
                let (sb, ib) = (b >= n, b % n);
                match (sa, sb) {
                    (false, false) => (ia + ib) % n,
                    (false, true) => n + ((ib + n - ia) % n),
                    (true, false) => n + ((ia + ib) % n),
                    (true, true) => (ib + n - ia) % n,
                }
            };
            let table: Vec<Vec<usize>> = (0..m).map(|i| (0..m).map(|j| mul(i, j)).collect()).collect();
            Ok((format!("D_{n}"), labels, table))
        }
        "S_3" | "S3" => build_standard_group("D_n", 3).map(|(_, l, t)| ("S_3".into(), l, t)),
        "V_4" | "V4" => {
            let labels = vec!["e", "a", "b", "c"].into_iter().map(String::from).collect();
            let table = vec![
                vec![0, 1, 2, 3],
                vec![1, 0, 3, 2],
                vec![2, 3, 0, 1],
                vec![3, 2, 1, 0],
            ];
            Ok(("V_4".into(), labels, table))
        }
        "Q_8" | "Q8" => {
            // 0: 1, 1: -1, 2: i, 3: -i, 4: j, 5: -j, 6: k, 7: -k
            let labels = vec!["1", "-1", "i", "-i", "j", "-j", "k", "-k"]
                .into_iter()
                .map(String::from)
                .collect();
            let table = vec![
                vec![0, 1, 2, 3, 4, 5, 6, 7],
                vec![1, 0, 3, 2, 5, 4, 7, 6],
                vec![2, 3, 1, 0, 6, 7, 5, 4],
                vec![3, 2, 0, 1, 7, 6, 4, 5],
                vec![4, 5, 7, 6, 1, 0, 2, 3],
                vec![5, 4, 6, 7, 0, 1, 3, 2],
                vec![6, 7, 4, 5, 3, 2, 1, 0],
                vec![7, 6, 5, 4, 2, 3, 0, 1],
            ];
            Ok(("Q_8".into(), labels, table))
        }
        _ => Err(MathError::Unsupported(format!(
            "Unknown standard_group '{name}'. Supported: Z_n, D_n, S_3, V_4, Q_8."
        ))),
    }
}

fn op_group_analyze(params: &Value) -> MathResult<Value> {
    let (group_name, labels, table) = if let Some(gname) = params["standard_group"].as_str() {
        let n = params["n"].as_u64().unwrap_or(4) as usize;
        build_standard_group(gname, n)?
    } else if let Some(tval) = params.get("cayley_table") {
        let rows = tval
            .as_array()
            .ok_or_else(|| MathError::Parse("cayley_table must be a 2D array.".into()))?;
        let m = rows.len();
        if m == 0 || m > MAX_GROUP_ORDER {
            return Err(MathError::Dimension(format!("Group order ({m}) must be in 1..={MAX_GROUP_ORDER}.")));
        }
        let mut tbl = Vec::with_capacity(m);
        for r in rows {
            let ca = r
                .as_array()
                .ok_or_else(|| MathError::Parse("Each row of cayley_table must be an array.".into()))?;
            if ca.len() != m {
                return Err(MathError::Dimension("cayley_table must be square.".into()));
            }
            let row: Vec<usize> = ca
                .iter()
                .map(|x| {
                    x.as_u64()
                        .map(|u| u as usize)
                        .ok_or_else(|| MathError::Parse("cayley_table entries must be 0..m-1 integers.".into()))
                })
                .collect::<MathResult<_>>()?;
            tbl.push(row);
        }
        let labels: Vec<String> = params["labels"]
            .as_array()
            .filter(|a| a.len() == m)
            .map(|a| a.iter().map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).collect())
            .unwrap_or_else(|| (0..m).map(|i| i.to_string()).collect());
        ("custom".into(), labels, tbl)
    } else {
        return Err(MathError::Parse("Provide 'standard_group' or 'cayley_table'.".into()));
    };

    let m = table.len();
    let is_closed = table.iter().all(|row| row.iter().all(|&x| x < m));
    if !is_closed {
        return Ok(json!({
            "name": group_name,
            "order": m,
            "is_group": false,
            "axioms": { "closure": false },
            "reason": "Cayley table contains entry outside 0..m-1.",
        }));
    }

    // Identity
    let identities: Vec<usize> = (0..m)
        .filter(|&e| (0..m).all(|a| table[e][a] == a && table[a][e] == a))
        .collect();
    let identity = if identities.len() == 1 {
        Some(identities[0])
    } else {
        None
    };

    // Inverses
    let has_inverses = if let Some(e) = identity {
        (0..m).all(|a| (0..m).any(|b| table[a][b] == e && table[b][a] == e))
    } else {
        false
    };

    // Associativity: (a*b)*c == a*(b*c)
    let mut is_associative = true;
    'assoc: for a in 0..m {
        for b in 0..m {
            let ab = table[a][b];
            for c in 0..m {
                if table[ab][c] != table[a][table[b][c]] {
                    is_associative = false;
                    break 'assoc;
                }
            }
        }
    }

    let is_group = identity.is_some() && has_inverses && is_associative;
    let is_abelian = (0..m).all(|a| (a..m).all(|b| table[a][b] == table[b][a]));

    let mut element_orders: BTreeMap<String, usize> = BTreeMap::new();
    let mut generators = Vec::new();
    if let Some(e) = identity
        && is_group
    {
        for a in 0..m {
            let mut cur = a;
            let mut ord = 1usize;
            while cur != e && ord <= m {
                cur = table[cur][a];
                ord += 1;
            }
            element_orders.insert(labels[a].clone(), ord);
            if ord == m {
                generators.push(labels[a].clone());
            }
        }
    }

    let center: Vec<String> = (0..m)
        .filter(|&z| (0..m).all(|a| table[z][a] == table[a][z]))
        .map(|z| labels[z].clone())
        .collect();

    Ok(json!({
        "name": group_name,
        "order": m,
        "is_group": is_group,
        "axioms": {
            "closure": is_closed,
            "unique_identity": identity.is_some(),
            "inverses": has_inverses,
            "associativity": is_associative,
        },
        "identity": identity.map(|e| labels[e].clone()),
        "is_abelian": is_abelian,
        "is_cyclic": !generators.is_empty(),
        "generators": generators,
        "center": center,
        "center_order": center.len(),
        "element_orders": element_orders,
        "cayley_table": if m <= 16 { json!(table) } else { Value::Null },
    }))
}

// ============================================================
// 3. Polynomials over GF(p)[x] & 4. Extension Fields GF(p^n)
// ============================================================

fn gf_trim(a: &mut Vec<u64>) {
    while a.last() == Some(&0) {
        a.pop();
    }
}

fn parse_gf_poly(v: &Value, p: u64) -> MathResult<Vec<u64>> {
    let arr = v
        .as_array()
        .ok_or_else(|| MathError::Parse("Polynomial over GF(p) must be an ascending-degree coefficient array.".into()))?;
    let mut out = Vec::with_capacity(arr.len());
    for c in arr {
        let val = c
            .as_i64()
            .ok_or_else(|| MathError::Parse("Polynomial coefficients must be integers.".into()))?;
        out.push(mod_norm(val, p));
    }
    gf_trim(&mut out);
    Ok(out)
}

fn gf_poly_add(a: &[u64], b: &[u64], p: u64) -> Vec<u64> {
    let n = a.len().max(b.len());
    let mut out = vec![0u64; n];
    for (i, slot) in out.iter_mut().enumerate() {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        *slot = mod_add(av, bv, p);
    }
    gf_trim(&mut out);
    out
}

fn gf_poly_sub(a: &[u64], b: &[u64], p: u64) -> Vec<u64> {
    let n = a.len().max(b.len());
    let mut out = vec![0u64; n];
    for (i, slot) in out.iter_mut().enumerate() {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        *slot = mod_sub(av, bv, p);
    }
    gf_trim(&mut out);
    out
}

fn gf_poly_mul(a: &[u64], b: &[u64], p: u64) -> Vec<u64> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0u64; a.len() + b.len() - 1];
    for (i, &ai) in a.iter().enumerate() {
        if ai == 0 {
            continue;
        }
        for (j, &bj) in b.iter().enumerate() {
            out[i + j] = mod_add(out[i + j], mod_mul(ai, bj, p), p);
        }
    }
    gf_trim(&mut out);
    out
}

fn gf_poly_scale(a: &[u64], s: u64, p: u64) -> Vec<u64> {
    let s = s % p;
    if s == 0 {
        return Vec::new();
    }
    let mut out: Vec<u64> = a.iter().map(|&c| mod_mul(c, s, p)).collect();
    gf_trim(&mut out);
    out
}

fn gf_poly_monic(a: &[u64], p: u64) -> MathResult<Vec<u64>> {
    if let Some(&lc) = a.last() {
        let inv = mod_inv_u64(lc, p)?;
        Ok(gf_poly_scale(a, inv, p))
    } else {
        Ok(Vec::new())
    }
}

fn gf_poly_div_rem(a: &[u64], b: &[u64], p: u64) -> MathResult<(Vec<u64>, Vec<u64>)> {
    if b.is_empty() {
        return Err(MathError::Domain("Polynomial division by zero in GF(p)[x].".into()));
    }
    let mut r = a.to_vec();
    gf_trim(&mut r);
    let db = b.len() - 1;
    if r.len() < b.len() {
        return Ok((Vec::new(), r));
    }
    let inv_lc = mod_inv_u64(b[db], p)?;
    let mut q = vec![0u64; r.len() - b.len() + 1];
    while r.len() >= b.len() {
        let deg_diff = r.len() - b.len();
        let coeff = mod_mul(*r.last().unwrap(), inv_lc, p);
        q[deg_diff] = coeff;
        for (i, &bi) in b.iter().enumerate() {
            let sub = mod_mul(coeff, bi, p);
            r[deg_diff + i] = mod_sub(r[deg_diff + i], sub, p);
        }
        gf_trim(&mut r);
    }
    gf_trim(&mut q);
    Ok((q, r))
}

fn gf_poly_gcd(mut a: Vec<u64>, mut b: Vec<u64>, p: u64) -> MathResult<Vec<u64>> {
    gf_trim(&mut a);
    gf_trim(&mut b);
    while !b.is_empty() {
        let (_, r) = gf_poly_div_rem(&a, &b, p)?;
        a = b;
        b = r;
    }
    gf_poly_monic(&a, p)
}

fn gf_poly_ext_gcd(a: &[u64], b: &[u64], p: u64) -> MathResult<(Vec<u64>, Vec<u64>, Vec<u64>)> {
    let (mut old_r, mut r) = (a.to_vec(), b.to_vec());
    gf_trim(&mut old_r);
    gf_trim(&mut r);
    let (mut old_s, mut s) = (vec![1u64], Vec::new());
    let (mut old_t, mut t) = (Vec::new(), vec![1u64]);

    while !r.is_empty() {
        let (q, rem) = gf_poly_div_rem(&old_r, &r, p)?;
        let next_s = gf_poly_sub(&old_s, &gf_poly_mul(&q, &s, p), p);
        let next_t = gf_poly_sub(&old_t, &gf_poly_mul(&q, &t, p), p);
        old_r = r;
        r = rem;
        old_s = s;
        s = next_s;
        old_t = t;
        t = next_t;
    }

    if let Some(&lc) = old_r.last() {
        let inv = mod_inv_u64(lc, p)?;
        Ok((
            gf_poly_scale(&old_r, inv, p),
            gf_poly_scale(&old_s, inv, p),
            gf_poly_scale(&old_t, inv, p),
        ))
    } else {
        Ok((Vec::new(), Vec::new(), Vec::new()))
    }
}

fn gf_poly_pow_mod(mut base: Vec<u64>, mut exp: u128, modulus: &[u64], p: u64) -> MathResult<Vec<u64>> {
    let (_, mut base_r) = gf_poly_div_rem(&base, modulus, p)?;
    base = base_r;
    let mut acc = vec![1u64];
    while exp > 0 {
        if exp & 1 == 1 {
            let prod = gf_poly_mul(&acc, &base, p);
            acc = gf_poly_div_rem(&prod, modulus, p)?.1;
        }
        exp >>= 1;
        if exp > 0 {
            let sq = gf_poly_mul(&base, &base, p);
            base_r = gf_poly_div_rem(&sq, modulus, p)?.1;
            base = base_r;
        }
    }
    Ok(acc)
}

/// Rabin's irreducibility test for f in GF(p)[x].
fn gf_poly_is_irreducible(f: &[u64], p: u64) -> MathResult<bool> {
    if f.len() <= 1 {
        return Ok(false);
    }
    let deg = f.len() - 1;
    if deg == 1 {
        return Ok(true);
    }
    let fm = gf_poly_monic(f, p)?;
    if fm[0] == 0 {
        return Ok(false);
    }

    // Factor deg to get distinct prime divisors
    let deg_facs = factor_integer(&BigInt::from(deg))?;
    let mut prime_divs: Vec<usize> = deg_facs
        .keys()
        .filter_map(ToPrimitive::to_usize)
        .collect();
    prime_divs.sort_unstable();

    let x_poly = vec![0u64, 1u64];
    // Compute x^(p^k) mod fm iteratively for k = 1..=deg
    let mut xpk = x_poly.clone();
    let check_ks: HashSet<usize> = prime_divs.iter().map(|&q| deg / q).collect();

    for k in 1..=deg {
        xpk = gf_poly_pow_mod(xpk, p as u128, &fm, p)?;
        if check_ks.contains(&k) {
            let diff = gf_poly_sub(&xpk, &x_poly, p);
            let g = gf_poly_gcd(fm.clone(), diff, p)?;
            if g.len() > 1 {
                return Ok(false);
            }
        }
    }
    Ok(xpk == x_poly)
}

fn gf_poly_eval(f: &[u64], x: u64, p: u64) -> u64 {
    let mut acc = 0u64;
    for &c in f.iter().rev() {
        acc = mod_add(mod_mul(acc, x, p), c, p);
    }
    acc
}

fn gf_poly_to_string(f: &[u64]) -> String {
    if f.is_empty() {
        return "0".into();
    }
    let mut parts = Vec::new();
    for (deg, &c) in f.iter().enumerate().rev() {
        if c == 0 {
            continue;
        }
        let s = match deg {
            0 => c.to_string(),
            1 if c == 1 => "x".into(),
            1 => format!("{c}*x"),
            _ if c == 1 => format!("x^{deg}"),
            _ => format!("{c}*x^{deg}"),
        };
        parts.push(s);
    }
    parts.join(" + ")
}

fn op_gf_poly(params: &Value) -> MathResult<Value> {
    let p = parse_prime(params, Some(2))?;
    let sub_op = params["sub_op"].as_str().unwrap_or("is_irreducible").to_lowercase();
    let a = parse_gf_poly(
        params
            .get("a")
            .or_else(|| params.get("poly"))
            .or_else(|| params.get("poly_a"))
            .ok_or_else(|| MathError::Parse("Provide polynomial 'a' (ascending coeff array).".into()))?,
        p,
    )?;

    match sub_op.as_str() {
        "add" | "sub" | "mul" | "div_rem" | "gcd" | "extended_gcd" => {
            let b = parse_gf_poly(
                params
                    .get("b")
                    .or_else(|| params.get("poly_b"))
                    .ok_or_else(|| MathError::Parse("Provide second polynomial 'b'.".into()))?,
                p,
            )?;
            match sub_op.as_str() {
                "add" => {
                    let r = gf_poly_add(&a, &b, p);
                    Ok(json!({ "p": p, "result": r, "pretty": gf_poly_to_string(&r) }))
                }
                "sub" => {
                    let r = gf_poly_sub(&a, &b, p);
                    Ok(json!({ "p": p, "result": r, "pretty": gf_poly_to_string(&r) }))
                }
                "mul" => {
                    let r = gf_poly_mul(&a, &b, p);
                    Ok(json!({ "p": p, "result": r, "pretty": gf_poly_to_string(&r) }))
                }
                "div_rem" => {
                    let (q, r) = gf_poly_div_rem(&a, &b, p)?;
                    Ok(json!({
                        "p": p,
                        "quotient": q,
                        "remainder": r,
                        "quotient_pretty": gf_poly_to_string(&q),
                        "remainder_pretty": gf_poly_to_string(&r),
                    }))
                }
                "gcd" => {
                    let g = gf_poly_gcd(a, b, p)?;
                    Ok(json!({ "p": p, "gcd": g, "pretty": gf_poly_to_string(&g) }))
                }
                _ => {
                    let (g, s, t) = gf_poly_ext_gcd(&a, &b, p)?;
                    Ok(json!({
                        "p": p,
                        "gcd": g,
                        "s": s,
                        "t": t,
                        "gcd_pretty": gf_poly_to_string(&g),
                        "bezout_check": gf_poly_add(&gf_poly_mul(&s, &a, p), &gf_poly_mul(&t, &b, p), p) == g,
                    }))
                }
            }
        }
        "pow_mod" => {
            let m = parse_gf_poly(
                params
                    .get("poly_mod")
                    .or_else(|| params.get("modulus_poly"))
                    .ok_or_else(|| MathError::Parse("Provide 'poly_mod'.".into()))?,
                p,
            )?;
            let exp = params["exp"]
                .as_u64()
                .ok_or_else(|| MathError::Parse("Provide non-negative integer 'exp'.".into()))?;
            let r = gf_poly_pow_mod(a, exp as u128, &m, p)?;
            Ok(json!({ "p": p, "result": r, "pretty": gf_poly_to_string(&r) }))
        }
        "is_irreducible" => {
            let irred = gf_poly_is_irreducible(&a, p)?;
            Ok(json!({
                "p": p,
                "poly": a,
                "pretty": gf_poly_to_string(&a),
                "degree": a.len().saturating_sub(1),
                "is_irreducible": irred,
                "method": "Rabin's irreducibility test",
            }))
        }
        "roots" => {
            if p > 100_000 {
                return Err(MathError::Safety("Exhaustive root search limited to p <= 100,000.".into()));
            }
            let roots: Vec<u64> = (0..p).filter(|&x| gf_poly_eval(&a, x, p) == 0).collect();
            Ok(json!({ "p": p, "poly": a, "pretty": gf_poly_to_string(&a), "roots": roots }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown gf_poly sub_op '{sub_op}'."))),
    }
}

fn op_gf_field(params: &Value) -> MathResult<Value> {
    let p = parse_prime(params, Some(2))?;
    let m = parse_gf_poly(
        params
            .get("modulus_poly")
            .or_else(|| params.get("poly_mod"))
            .ok_or_else(|| MathError::Parse("Provide irreducible 'modulus_poly'.".into()))?,
        p,
    )?;
    if m.len() < 2 || !gf_poly_is_irreducible(&m, p)? {
        return Err(MathError::Domain(format!(
            "Modulus polynomial {} is not irreducible over GF({p}).",
            gf_poly_to_string(&m)
        )));
    }
    let ext_deg = m.len() - 1;
    let sub_op = params["sub_op"].as_str().unwrap_or("mul").to_lowercase();
    let a_raw = parse_gf_poly(
        params.get("a").ok_or_else(|| MathError::Parse("Provide field element 'a'.".into()))?,
        p,
    )?;
    let a = gf_poly_div_rem(&a_raw, &m, p)?.1;

    let gf_inv = |elem: &[u64]| -> MathResult<Vec<u64>> {
        if elem.is_empty() {
            return Err(MathError::Domain("Zero has no multiplicative inverse in GF(p^n).".into()));
        }
        let (g, s, _) = gf_poly_ext_gcd(elem, &m, p)?;
        if g != vec![1u64] {
            return Err(MathError::Domain("Element is not invertible modulo polynomial.".into()));
        }
        Ok(gf_poly_div_rem(&s, &m, p)?.1)
    };

    match sub_op.as_str() {
        "add" | "sub" | "mul" => {
            let b_raw = parse_gf_poly(
                params.get("b").ok_or_else(|| MathError::Parse("Provide field element 'b'.".into()))?,
                p,
            )?;
            let b = gf_poly_div_rem(&b_raw, &m, p)?.1;
            let r = match sub_op.as_str() {
                "add" => gf_poly_add(&a, &b, p),
                "sub" => gf_poly_sub(&a, &b, p),
                _ => gf_poly_div_rem(&gf_poly_mul(&a, &b, p), &m, p)?.1,
            };
            Ok(json!({ "field": format!("GF({p}^{ext_deg})"), "result": r, "pretty": gf_poly_to_string(&r) }))
        }
        "inv" => {
            let inv = gf_inv(&a)?;
            Ok(json!({ "field": format!("GF({p}^{ext_deg})"), "inverse": inv, "pretty": gf_poly_to_string(&inv) }))
        }
        "pow" => {
            let exp = params["exp"]
                .as_i64()
                .ok_or_else(|| MathError::Parse("Provide integer 'exp'.".into()))?;
            let base = if exp < 0 { gf_inv(&a)? } else { a };
            let r = gf_poly_pow_mod(base, exp.unsigned_abs() as u128, &m, p)?;
            Ok(json!({ "field": format!("GF({p}^{ext_deg})"), "result": r, "pretty": gf_poly_to_string(&r) }))
        }
        "order" | "is_primitive" => {
            if a.is_empty() {
                return Err(MathError::Domain("Zero has no multiplicative order.".into()));
            }
            let pn = (p as u128).checked_pow(ext_deg as u32).ok_or_else(|| {
                MathError::Safety("Field size p^n exceeds 10^12 limit for multiplicative order.".into())
            })?;
            if pn > MAX_GF_PRIME as u128 {
                return Err(MathError::Safety("Field size p^n exceeds 10^12 limit for multiplicative order.".into()));
            }
            let group_ord = (pn - 1) as u64;
            let facs = factor_integer(&BigInt::from(group_ord))?;
            let mut ord = group_ord;
            for (q_big, &e) in &facs {
                let q = q_big.to_u64().unwrap_or(1);
                for _ in 0..e {
                    let cand = ord / q;
                    if gf_poly_pow_mod(a.clone(), cand as u128, &m, p)? == vec![1u64] {
                        ord = cand;
                    } else {
                        break;
                    }
                }
            }
            Ok(json!({
                "field": format!("GF({p}^{ext_deg})"),
                "field_size": pn.to_string(),
                "multiplicative_group_order": group_ord,
                "element": a,
                "order": ord,
                "is_primitive": ord == group_ord,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown gf_field sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 5. Linear Algebra over GF(p)
// ============================================================

fn parse_gf_matrix(v: &Value, p: u64) -> MathResult<Vec<Vec<u64>>> {
    let rows = v
        .as_array()
        .ok_or_else(|| MathError::Parse("Matrix over GF(p) must be a 2D integer array.".into()))?;
    let m = rows.len();
    if m == 0 || m > MAX_GF_MAT_DIM {
        return Err(MathError::Dimension(format!("Matrix row count ({m}) must be in 1..={MAX_GF_MAT_DIM}.")));
    }
    let n = rows[0]
        .as_array()
        .ok_or_else(|| MathError::Parse("Matrix row must be an array.".into()))?
        .len();
    if n == 0 || n > MAX_GF_MAT_DIM {
        return Err(MathError::Dimension(format!("Matrix column count ({n}) must be in 1..={MAX_GF_MAT_DIM}.")));
    }
    let mut mat = Vec::with_capacity(m);
    for r in rows {
        let ca = r
            .as_array()
            .ok_or_else(|| MathError::Parse("Matrix row must be an array.".into()))?;
        if ca.len() != n {
            return Err(MathError::Dimension("Ragged matrix.".into()));
        }
        let mut row = Vec::with_capacity(n);
        for c in ca {
            let x = c
                .as_i64()
                .ok_or_else(|| MathError::Parse("GF(p) matrix entries must be integers.".into()))?;
            row.push(mod_norm(x, p));
        }
        mat.push(row);
    }
    Ok(mat)
}

fn gf_rref(mat: &[Vec<u64>], p: u64) -> (Vec<Vec<u64>>, Vec<usize>) {
    let mut a = mat.to_vec();
    let m = a.len();
    let n = if m == 0 { 0 } else { a[0].len() };
    let mut pivots = Vec::new();
    let mut row = 0usize;
    for col in 0..n {
        if row >= m {
            break;
        }
        let Some(piv) = (row..m).find(|&r| a[r][col] != 0) else {
            continue;
        };
        a.swap(row, piv);
        let inv = mod_inv_u64(a[row][col], p).unwrap_or(1);
        for cell in &mut a[row][col..n] {
            *cell = mod_mul(*cell, inv, p);
        }
        for r in 0..m {
            if r != row && a[r][col] != 0 {
                let factor = a[r][col];
                for c in col..n {
                    let sub = mod_mul(factor, a[row][c], p);
                    a[r][c] = mod_sub(a[r][c], sub, p);
                }
            }
        }
        pivots.push(col);
        row += 1;
    }
    (a, pivots)
}

fn gf_det(mat: &[Vec<u64>], p: u64) -> MathResult<u64> {
    let n = mat.len();
    if n == 0 || mat[0].len() != n {
        return Err(MathError::Dimension("Determinant requires a square matrix.".into()));
    }
    let mut a = mat.to_vec();
    let mut det = 1u64;
    for col in 0..n {
        let Some(piv) = (col..n).find(|&r| a[r][col] != 0) else {
            return Ok(0);
        };
        if piv != col {
            a.swap(col, piv);
            det = if det == 0 { 0 } else { p - det };
        }
        let pv = a[col][col];
        det = mod_mul(det, pv, p);
        let inv = mod_inv_u64(pv, p)?;
        for r in (col + 1)..n {
            if a[r][col] != 0 {
                let factor = mod_mul(a[r][col], inv, p);
                for c in col..n {
                    let sub = mod_mul(factor, a[col][c], p);
                    a[r][c] = mod_sub(a[r][c], sub, p);
                }
            }
        }
    }
    Ok(det)
}

fn gf_inverse(mat: &[Vec<u64>], p: u64) -> MathResult<Vec<Vec<u64>>> {
    let n = mat.len();
    if n == 0 || mat[0].len() != n {
        return Err(MathError::Dimension("Inverse requires a square matrix.".into()));
    }
    let mut aug: Vec<Vec<u64>> = (0..n)
        .map(|i| {
            let mut row = Vec::with_capacity(2 * n);
            row.extend_from_slice(&mat[i]);
            for j in 0..n {
                row.push(if i == j { 1 } else { 0 });
            }
            row
        })
        .collect();
    let (rref, pivots) = gf_rref(&aug, p);
    if pivots.len() < n || pivots[n - 1] >= n {
        return Err(MathError::Domain(format!("Matrix is singular over GF({p}).")));
    }
    aug = rref;
    Ok(aug.into_iter().map(|r| r[n..].to_vec()).collect())
}

fn gf_nullspace(mat: &[Vec<u64>], p: u64) -> Vec<Vec<u64>> {
    let n = mat[0].len();
    let (rref, pivots) = gf_rref(mat, p);
    let piv_set: HashSet<usize> = pivots.iter().copied().collect();
    let mut basis = Vec::new();
    for free_col in 0..n {
        if piv_set.contains(&free_col) {
            continue;
        }
        let mut v = vec![0u64; n];
        v[free_col] = 1;
        for (r, &pc) in pivots.iter().enumerate() {
            let entry = rref[r][free_col];
            if entry != 0 {
                v[pc] = p - entry;
            }
        }
        basis.push(v);
    }
    basis
}

fn op_gf_matrix(params: &Value) -> MathResult<Value> {
    let p = parse_prime(params, Some(2))?;
    let sub_op = params["sub_op"].as_str().unwrap_or("rref").to_lowercase();
    let mat = parse_gf_matrix(
        params.get("matrix").ok_or_else(|| MathError::Parse("Provide 'matrix'.".into()))?,
        p,
    )?;

    match sub_op.as_str() {
        "rref" => {
            let (r, pivots) = gf_rref(&mat, p);
            Ok(json!({ "p": p, "rref": r, "rank": pivots.len(), "pivot_cols": pivots }))
        }
        "rank" => {
            let (_, pivots) = gf_rref(&mat, p);
            Ok(json!({ "p": p, "rank": pivots.len() }))
        }
        "det" => Ok(json!({ "p": p, "determinant": gf_det(&mat, p)? })),
        "inverse" => Ok(json!({ "p": p, "inverse": gf_inverse(&mat, p)? })),
        "nullspace" => Ok(json!({ "p": p, "nullspace": gf_nullspace(&mat, p) })),
        "solve" => {
            let b_val = params
                .get("vector")
                .and_then(Value::as_array)
                .ok_or_else(|| MathError::Parse("Provide RHS 'vector'.".into()))?;
            if b_val.len() != mat.len() {
                return Err(MathError::Dimension("Vector length must match matrix row count.".into()));
            }
            let n = mat[0].len();
            let mut aug: Vec<Vec<u64>> = mat
                .iter()
                .zip(b_val.iter())
                .map(|(row, bv)| {
                    let mut r = row.clone();
                    let bi = bv
                        .as_i64()
                        .ok_or_else(|| MathError::Parse("Vector entries must be integers.".into()))?;
                    r.push(mod_norm(bi, p));
                    Ok(r)
                })
                .collect::<MathResult<_>>()?;
            let (rref, pivots) = gf_rref(&aug, p);
            if pivots.contains(&n) {
                return Ok(json!({ "p": p, "consistent": false, "solution": Value::Null }));
            }
            aug = rref;
            let mut x = vec![0u64; n];
            for (r, &pc) in pivots.iter().enumerate() {
                x[pc] = aug[r][n];
            }
            let ns = gf_nullspace(&mat, p);
            Ok(json!({
                "p": p,
                "consistent": true,
                "solution": x,
                "nullspace_basis": ns,
            }))
        }
        _ => Err(MathError::Unsupported(format!("Unknown gf_matrix sub_op '{sub_op}'."))),
    }
}

// ============================================================
// 6. Linear Error-Correcting Codes over GF(p)
// ============================================================

fn op_linear_code(params: &Value) -> MathResult<Value> {
    let p = parse_prime(params, Some(2))?;
    let g_raw = parse_gf_matrix(
        params
            .get("generator_matrix")
            .or_else(|| params.get("matrix"))
            .ok_or_else(|| MathError::Parse("Provide 'generator_matrix'.".into()))?,
        p,
    )?;
    let n = g_raw[0].len();
    let (rref, pivots) = gf_rref(&g_raw, p);
    let k = pivots.len();
    let g_basis: Vec<Vec<u64>> = rref.into_iter().take(k).collect();

    // Parity check H is the nullspace basis of G so G * H^T = 0 (mod p)
    let h = gf_nullspace(&g_basis, p);
    let rate = (k as f64) / (n as f64);

    let total_cw = (p as u128).checked_pow(k as u32);
    let can_enum = total_cw.is_some_and(|c| c <= MAX_CODEWORDS_ENUM);
    let mut min_dist: Option<usize> = None;
    let mut weight_dist: BTreeMap<String, usize> = BTreeMap::new();
    let mut codewords: Vec<Vec<u64>> = Vec::new();

    if can_enum {
        let count = total_cw.unwrap() as usize;
        codewords.reserve(count);
        let mut msg = vec![0u64; k];
        let mut d_min = n + 1;
        for _ in 0..count {
            let mut cw = vec![0u64; n];
            for (r, &mr) in msg.iter().enumerate() {
                if mr == 0 {
                    continue;
                }
                for (c, &grc) in g_basis[r].iter().enumerate() {
                    cw[c] = mod_add(cw[c], mod_mul(mr, grc, p), p);
                }
            }
            let wt = cw.iter().filter(|&&x| x != 0).count();
            *weight_dist.entry(wt.to_string()).or_insert(0) += 1;
            if wt > 0 && wt < d_min {
                d_min = wt;
            }
            codewords.push(cw);
            // Increment base-p counter
            for digit in &mut msg {
                *digit += 1;
                if *digit < p {
                    break;
                }
                *digit = 0;
            }
        }
        if k > 0 && d_min <= n {
            min_dist = Some(d_min);
        }
    }

    let mut out = json!({
        "p": p,
        "n": n,
        "k": k,
        "rate": rate,
        "systematic_generator": g_basis,
        "parity_check_matrix": h,
        "min_distance": min_dist,
        "error_detect_capability": min_dist.map(|d| d.saturating_sub(1)),
        "error_correct_capability": min_dist.map(|d| d.saturating_sub(1) / 2),
        "weight_distribution": if can_enum { json!(weight_dist) } else { Value::Null },
    });

    if let Some(rec_v) = params.get("received").and_then(Value::as_array) {
        if rec_v.len() != n {
            return Err(MathError::Dimension(format!(
                "Received vector length ({}) must equal block length n ({n}).",
                rec_v.len()
            )));
        }
        let received: Vec<u64> = rec_v
            .iter()
            .map(|x| {
                x.as_i64()
                    .map(|i| mod_norm(i, p))
                    .ok_or_else(|| MathError::Parse("Received vector entries must be integers.".into()))
            })
            .collect::<MathResult<_>>()?;
        let syndrome: Vec<u64> = h
            .iter()
            .map(|row| {
                row.iter()
                    .zip(received.iter())
                    .fold(0u64, |acc, (&a, &b)| mod_add(acc, mod_mul(a, b, p), p))
            })
            .collect();
        let is_valid = syndrome.iter().all(|&s| s == 0);
        let (decoded, error_vec, decode_method) = if is_valid {
            (Some(received.clone()), Some(vec![0u64; n]), "syndrome_zero")
        } else if let Some((pos, val)) = find_single_error(&h, &syndrome, n, p) {
            let mut err = vec![0u64; n];
            err[pos] = val;
            let corr: Vec<u64> = received
                .iter()
                .zip(err.iter())
                .map(|(&r, &e)| mod_sub(r, e, p))
                .collect();
            (Some(corr), Some(err), "single_symbol_syndrome")
        } else if can_enum && !codewords.is_empty() {
            let best = codewords
                .iter()
                .min_by_key(|cw| {
                    cw.iter()
                        .zip(received.iter())
                        .filter(|(a, b)| a != b)
                        .count()
                })
                .unwrap();
            let err: Vec<u64> = received
                .iter()
                .zip(best.iter())
                .map(|(&r, &c)| mod_sub(r, c, p))
                .collect();
            (Some(best.clone()), Some(err), "nearest_codeword_ml")
        } else {
            (None, None, "undecoded")
        };

        out["decoding"] = json!({
            "received": received,
            "syndrome": syndrome,
            "is_valid_codeword": is_valid,
            "decoded": decoded,
            "error_vector": error_vec,
            "method": decode_method,
        });
    }

    Ok(out)
}

fn find_single_error(h: &[Vec<u64>], syndrome: &[u64], n: usize, p: u64) -> Option<(usize, u64)> {
    for col in 0..n {
        // Find first nonzero entry in (syndrome, column)
        if let Some(r0) = (0..h.len()).find(|&r| h[r][col] != 0)
            && let Ok(inv) = mod_inv_u64(h[r0][col], p)
        {
            let e_val = mod_mul(syndrome[r0], inv, p);
            if e_val != 0
                && (0..h.len()).all(|r| mod_mul(e_val, h[r][col], p) == syndrome[r])
            {
                return Some((col, e_val));
            }
        }
    }
    None
}
