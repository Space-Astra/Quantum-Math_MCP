//! Ground-truth integration tests for the 8 cross-domain mathematical engines (Tools 28..=35)
//! and the 5 new Wolfram Language built-in shortcuts.

use qmath_kernel::QuantumMathKernel;
use serde_json::{Value, json};

fn call(kernel: &QuantumMathKernel, tool: &str, args: Value) -> Value {
    let resp = kernel.dispatch(tool, &args);
    assert!(resp.ok, "Tool '{tool}' failed for {args}: {:?}", resp.error);
    resp.result.expect("missing result payload")
}

#[test]
fn test_financial_actuarial() {
    let k = QuantumMathKernel::new();

    // BSM pricing + put-call parity + Greeks
    let opt = call(&k, "financial_actuarial", json!({
        "operation": "option_pricing",
        "spot": 100.0, "strike": 100.0, "time": 1.0, "rate": 0.05, "volatility": 0.2
    }));
    let c = opt["call"].as_f64().unwrap();
    let p = opt["put"].as_f64().unwrap();
    let parity = (c - p) - (100.0 - 100.0 * (-0.05_f64).exp());
    assert!(parity.abs() < 1e-11, "put-call parity error: {parity}");

    // Implied volatility recovery
    let iv_res = call(&k, "financial_actuarial", json!({
        "operation": "option_pricing",
        "spot": 100.0, "strike": 100.0, "time": 1.0, "rate": 0.05,
        "market_price": c, "option_type": "call"
    }));
    assert!((iv_res["implied_volatility"].as_f64().unwrap() - 0.2).abs() < 1e-7);

    // CRR American Put >= European Put
    let am_put = call(&k, "financial_actuarial", json!({
        "operation": "option_pricing",
        "spot": 90.0, "strike": 100.0, "time": 1.0, "rate": 0.05, "volatility": 0.25,
        "style": "american", "steps": 200
    }));
    let eu_put = call(&k, "financial_actuarial", json!({
        "operation": "option_pricing",
        "spot": 90.0, "strike": 100.0, "time": 1.0, "rate": 0.05, "volatility": 0.25,
        "style": "european", "steps": 200
    }));
    assert!(am_put["crr_binomial_put"].as_f64().unwrap() >= eu_put["crr_binomial_put"].as_f64().unwrap() - 1e-12);

    // Bond price <-> YTM roundtrip
    let b1 = call(&k, "financial_actuarial", json!({
        "operation": "bond_pricing",
        "face": 1000.0, "coupon_rate": 0.06, "maturity_years": 5.0, "freq": 2, "ytm": 0.05
    }));
    let price = b1["price"].as_f64().unwrap();
    let b2 = call(&k, "financial_actuarial", json!({
        "operation": "bond_pricing",
        "face": 1000.0, "coupon_rate": 0.06, "maturity_years": 5.0, "freq": 2, "price": price
    }));
    assert!((b2["ytm"].as_f64().unwrap() - 0.05).abs() < 1e-8);

    // Markowitz GMV weights sum to 1
    let pf = call(&k, "financial_actuarial", json!({
        "operation": "portfolio_risk",
        "expected_returns": [0.10, 0.14],
        "covariance": [[0.04, 0.01], [0.01, 0.09]],
        "risk_free_rate": 0.03
    }));
    let gmv_w = pf["gmv_portfolio"]["weights"].as_array().unwrap();
    let w_sum: f64 = gmv_w.iter().filter_map(Value::as_f64).sum();
    assert!((w_sum - 1.0).abs() < 1e-10);

    // Actuarial identity A_x + d * a_due_x = 1 for whole-life table ending at q=1
    let act = call(&k, "financial_actuarial", json!({
        "operation": "actuarial_life",
        "age": 0,
        "interest_rate": 0.04,
        "mortality_rates": [0.1, 0.2, 0.4, 1.0]
    }));
    let res = act["identity_Ax_plus_d_adue_minus_1"].as_f64().unwrap();
    assert!(res.abs() < 1e-12, "actuarial identity residual: {res}");
}

#[test]
fn test_crypto_lattice() {
    let k = QuantumMathKernel::new();

    // E(F_97): y^2 = x^3 + 2x + 3, point (3, 6): 36 == 27+6+3 = 36
    let chk = call(&k, "crypto_lattice", json!({
        "operation": "elliptic_curve_fp", "sub_op": "point_check",
        "p": 97, "a": 2, "b": 3, "P": [3, 6]
    }));
    assert_eq!(chk["on_curve"], true);

    let add = call(&k, "crypto_lattice", json!({
        "operation": "elliptic_curve_fp", "sub_op": "add",
        "p": 97, "a": 2, "b": 3, "P": [3, 6], "Q": [3, 6]
    }));
    let dbl = call(&k, "crypto_lattice", json!({
        "operation": "elliptic_curve_fp", "sub_op": "scalar_mul",
        "p": 97, "a": 2, "b": 3, "P": [3, 6], "k": 2
    }));
    assert_eq!(add["result"], dbl["result"]);

    let ecdh = call(&k, "crypto_lattice", json!({
        "operation": "elliptic_curve_fp", "sub_op": "ecdh",
        "p": 97, "a": 2, "b": 3, "G": [3, 6], "priv_a": 19, "priv_b": 37
    }));
    assert_eq!(ecdh["match"], true);

    let ord = call(&k, "crypto_lattice", json!({
        "operation": "elliptic_curve_fp", "sub_op": "group_order",
        "p": 97, "a": 2, "b": 3
    }));
    assert_eq!(ord["hasse_satisfied"], true);

    // LLL basis reduction shortens vector and preserves volume
    let lll = call(&k, "crypto_lattice", json!({
        "operation": "lattice_lll",
        "basis": [[1, 1, 1], [-1, 0, 2], [3, 5, 6]],
        "delta": 0.75
    }));
    let vol = lll["lattice_volume"].as_f64().unwrap();
    // |det([[1,1,1],[-1,0,2],[3,5,6]])| = |-10 + 12 - 5| = 3
    assert!((vol - 3.0).abs() < 1e-9, "LLL volume changed: {vol}");
    assert!(lll["shortest_norm"].as_f64().unwrap() < 2.0);

    // RSA roundtrip
    let rsa = call(&k, "crypto_lattice", json!({
        "operation": "rsa_math", "p": 61, "q": 53, "e": 17, "message": 65
    }));
    assert_eq!(rsa["roundtrip"]["verified"], true);
    assert_eq!(rsa["roundtrip"]["decrypted"], "65");

    // Shamir (3, 5) split & reconstruct
    let split = call(&k, "crypto_lattice", json!({
        "operation": "shamir_secret", "sub_op": "split",
        "p": 257, "secret": 123, "threshold": 3, "shares": 5, "seed": 7
    }));
    let shares = split["shares"].as_array().unwrap();
    let rec = call(&k, "crypto_lattice", json!({
        "operation": "shamir_secret", "sub_op": "reconstruct",
        "p": 257, "shares": [shares[0], shares[2], shares[4]]
    }));
    assert_eq!(rec["reconstructed_secret"], "123");

    // Tonelli-Shanks: 10 mod 13 => 6^2 = 36 = 10 (mod 13), 7^2 = 49 = 10 (mod 13)
    let qr = call(&k, "crypto_lattice", json!({
        "operation": "quadratic_residues", "a": 10, "p": 13, "find_primitive_root": true
    }));
    assert_eq!(qr["legendre_symbol"], 1);
    assert!(qr["sqrt_mod_p"].as_array().unwrap().contains(&json!("6")));
}

#[test]
fn test_stochastic_processes() {
    let k = QuantumMathKernel::new();

    // GBM mean ≈ S0 * exp(mu * T)
    let gbm = call(&k, "stochastic_processes", json!({
        "operation": "sde_simulate", "model": "gbm", "x0": 100.0,
        "mu": 0.05, "sigma": 0.15, "t_final": 1.0, "steps": 100, "paths": 2000, "seed": 42
    }));
    let expected_mean = 100.0 * 0.05_f64.exp();
    let sim_mean = gbm["terminal_mean"].as_f64().unwrap();
    assert!((sim_mean - expected_mean).abs() < 3.0, "GBM mean {sim_mean} vs {expected_mean}");

    // M/M/1 exact L = rho / (1 - rho)
    let mm1 = call(&k, "stochastic_processes", json!({
        "operation": "queueing_theory", "model": "mm1", "lambda": 3.0, "mu": 5.0
    }));
    assert!((mm1["L"].as_f64().unwrap() - 1.5).abs() < 1e-12);

    // M/M/c/c Erlang-B
    let mmcc = call(&k, "stochastic_processes", json!({
        "operation": "queueing_theory", "model": "mmcc", "lambda": 2.0, "mu": 1.0, "servers": 2
    }));
    // Erlang-B(a=2, c=2) = (2^2/2)/(1+2+2) = 2/5 = 0.4
    assert!((mmcc["erlang_b_block_prob"].as_f64().unwrap() - 0.4).abs() < 1e-12);

    // CTMC pi Q = 0 & P(t) row sums == 1
    let ctmc = call(&k, "stochastic_processes", json!({
        "operation": "ctmc_analyze",
        "Q": [[-2.0, 2.0], [3.0, -3.0]],
        "t": 0.5
    }));
    let pi = ctmc["stationary_distribution"].as_array().unwrap();
    assert!((pi[0].as_f64().unwrap() - 0.6).abs() < 1e-10);
    assert!((pi[1].as_f64().unwrap() - 0.4).abs() < 1e-10);
    let pt_row0 = ctmc["transition_matrix_Pt"][0].as_array().unwrap();
    let rs: f64 = pt_row0.iter().filter_map(Value::as_f64).sum();
    assert!((rs - 1.0).abs() < 1e-10);

    // Gambler's Ruin fair coin: P(win) = k/N, E[T] = k*(N-k)
    let gr = call(&k, "stochastic_processes", json!({
        "operation": "random_walk_gambler", "start_wealth": 3, "target_wealth": 10, "win_prob": 0.5
    }));
    assert!((gr["win_probability"].as_f64().unwrap() - 0.3).abs() < 1e-12);
    assert!((gr["expected_duration"].as_f64().unwrap() - 21.0).abs() < 1e-12);

    // HMM Forward-Backward + Viterbi
    let hmm = call(&k, "stochastic_processes", json!({
        "operation": "hmm_inference",
        "transition": [[0.7, 0.3], [0.4, 0.6]],
        "emission": [[0.9, 0.1], [0.2, 0.8]],
        "initial": [0.6, 0.4],
        "observations": [0, 0, 1, 1]
    }));
    assert!(hmm["log_likelihood"].as_f64().unwrap() < 0.0);
    assert_eq!(hmm["viterbi_path"].as_array().unwrap().len(), 4);
}

#[test]
fn test_ml_math() {
    let k = QuantumMathKernel::new();

    // PCA on collinear data: PC1 captures ~100% variance
    let pca = call(&k, "ml_math", json!({
        "operation": "pca_svd",
        "data": [[1.0, 2.0], [2.0, 4.0], [3.0, 6.0], [4.0, 8.0]]
    }));
    assert!(pca["explained_variance_ratio"][0].as_f64().unwrap() > 0.999999);

    // K-Means++ on 2 well-separated clusters: Silhouette > 0.8
    let km = call(&k, "ml_math", json!({
        "operation": "kmeans_cluster", "k": 2, "seed": 42,
        "data": [[0.0, 0.0], [0.1, 0.2], [-0.1, 0.1], [10.0, 10.0], [10.1, 9.9], [9.9, 10.2]]
    }));
    assert!(km["silhouette_score"].as_f64().unwrap() > 0.8);

    // GMM EM finds 2 modes
    let gmm = call(&k, "ml_math", json!({
        "operation": "gmm_em", "k": 2, "seed": 42,
        "data": [[0.0], [0.1], [-0.1], [0.05], [10.0], [10.1], [9.9], [10.05]]
    }));
    assert!(gmm["bic"].as_f64().unwrap().is_finite());
    assert_eq!(gmm["means"].as_array().unwrap().len(), 2);

    // Logistic regression on linearly separable data: accuracy = 1.0, AUC = 1.0
    let log = call(&k, "ml_math", json!({
        "operation": "regularized_regression", "model": "logistic", "lambda": 0.01,
        "X": [[-3.0], [-2.0], [-1.0], [1.0], [2.0], [3.0]],
        "y": [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
    }));
    assert!((log["accuracy"].as_f64().unwrap() - 1.0).abs() < 1e-12);
    assert!((log["roc_auc"].as_f64().unwrap() - 1.0).abs() < 1e-12);

    // Ridge regression
    let ridge = call(&k, "ml_math", json!({
        "operation": "regularized_regression", "model": "ridge", "lambda": 0.001,
        "X": [[1.0], [2.0], [3.0], [4.0]],
        "y": [3.0, 5.0, 7.0, 9.0]
    }));
    assert!((ridge["weights"][0].as_f64().unwrap() - 2.0).abs() < 1e-2);

    // RBF kernel symmetry and diagonal = 1
    let rbf = call(&k, "ml_math", json!({
        "operation": "kernel_metrics", "metric": "rbf", "gamma": 0.5,
        "data": [[0.0, 0.0], [1.0, 0.0], [0.0, 2.0]]
    }));
    let km_mat = rbf["matrix"].as_array().unwrap();
    assert!((km_mat[0][0].as_f64().unwrap() - 1.0).abs() < 1e-12);
    assert!((km_mat[0][2].as_f64().unwrap() - km_mat[2][0].as_f64().unwrap()).abs() < 1e-12);
}

#[test]
fn test_operations_research() {
    let k = QuantumMathKernel::new();

    // Hungarian exact min cost
    let hung = call(&k, "operations_research", json!({
        "operation": "assignment_hungarian",
        "cost_matrix": [[9, 2, 7, 8], [6, 4, 3, 7], [5, 8, 1, 8], [7, 6, 9, 4]]
    }));
    assert!((hung["total_cost"].as_f64().unwrap() - 13.0).abs() < 1e-9);

    // Knapsack 0/1 & fractional
    let ks01 = call(&k, "operations_research", json!({
        "operation": "knapsack_dp", "kind": "01",
        "weights": [2, 3, 4, 5], "values": [3, 4, 5, 6], "capacity": 5
    }));
    assert!((ks01["total_value"].as_f64().unwrap() - 7.0).abs() < 1e-9);

    let ksfr = call(&k, "operations_research", json!({
        "operation": "knapsack_dp", "kind": "fractional",
        "weights": [10, 20, 30], "values": [60, 100, 120], "capacity": 50
    }));
    assert!((ksfr["total_value"].as_f64().unwrap() - 240.0).abs() < 1e-9);

    // Held-Karp 4-city TSP
    let tsp = call(&k, "operations_research", json!({
        "operation": "tsp_solve",
        "distance_matrix": [[0, 10, 15, 20], [10, 0, 35, 25], [15, 35, 0, 30], [20, 25, 30, 0]]
    }));
    assert!((tsp["total_distance"].as_f64().unwrap() - 80.0).abs() < 1e-9);

    // CPM critical path
    let cpm = call(&k, "operations_research", json!({
        "operation": "scheduling_cpm",
        "tasks": [
            { "id": "A", "duration": 3, "predecessors": [] },
            { "id": "B", "duration": 4, "predecessors": ["A"] },
            { "id": "C", "duration": 2, "predecessors": ["A"] },
            { "id": "D", "duration": 5, "predecessors": ["B", "C"] }
        ]
    }));
    assert!((cpm["project_duration"].as_f64().unwrap() - 12.0).abs() < 1e-9);
    let cp: Vec<&str> = cpm["critical_path"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(cp, vec!["A", "B", "D"]);

    // EOQ: sqrt(2*D*S/H)
    let eoq = call(&k, "operations_research", json!({
        "operation": "transportation_eoq", "sub_op": "eoq",
        "annual_demand": 1000.0, "order_cost": 50.0, "holding_cost": 4.0
    }));
    assert!((eoq["eoq"].as_f64().unwrap() - (25000.0_f64).sqrt()).abs() < 1e-9);
}

#[test]
fn test_computational_geometry() {
    let k = QuantumMathKernel::new();

    // Delaunay 5 pts inside square -> 4 triangles
    let del = call(&k, "computational_geometry", json!({
        "operation": "delaunay_voronoi",
        "points": [[0, 0], [2, 0], [2, 2], [0, 2], [1, 1]]
    }));
    assert_eq!(del["triangles"].as_array().unwrap().len(), 4);

    // Minimum enclosing circle of unit square -> radius = sqrt(2)/2
    let mec = call(&k, "computational_geometry", json!({
        "operation": "closest_farthest_pair",
        "points": [[0, 0], [1, 0], [1, 1], [0, 1]]
    }));
    let r = mec["min_enclosing_circle"]["radius"].as_f64().unwrap();
    assert!((r - 2.0_f64.sqrt() / 2.0).abs() < 1e-9);

    // Concave L-shape ear clipping area: 4 - 1 = 3
    let poly = call(&k, "computational_geometry", json!({
        "operation": "polygon_ops", "sub_op": "triangulate",
        "polygon": [[0, 0], [2, 0], [2, 1], [1, 1], [1, 2], [0, 2]]
    }));
    assert!((poly["area"].as_f64().unwrap() - 3.0).abs() < 1e-9);

    // Sutherland-Hodgman overlap area of [0,2]^2 and [1,3]^2 = 1.0
    let clip = call(&k, "computational_geometry", json!({
        "operation": "polygon_ops", "sub_op": "clip_convex",
        "subject": [[0, 0], [2, 0], [2, 2], [0, 2]],
        "clip": [[1, 1], [3, 1], [3, 3], [1, 3]]
    }));
    assert!((clip["area"].as_f64().unwrap() - 1.0).abs() < 1e-9);

    // Quadratic Bézier midpoint of (0,0)-(1,2)-(2,0) = (1, 1)
    let bez = call(&k, "computational_geometry", json!({
        "operation": "bezier_bspline", "sub_op": "bezier",
        "control_points": [[0, 0], [1, 2], [2, 0]], "t": 0.5
    }));
    let pt = bez["point"].as_array().unwrap();
    assert!((pt[0].as_f64().unwrap() - 1.0).abs() < 1e-9);
    assert!((pt[1].as_f64().unwrap() - 1.0).abs() < 1e-9);

    // Unit cube triangle mesh: V=8, E=18, F=12, chi=2, genus=0, area=6, volume=1
    let mesh = call(&k, "computational_geometry", json!({
        "operation": "mesh_topology",
        "vertices": [
            [0,0,0], [1,0,0], [1,1,0], [0,1,0],
            [0,0,1], [1,0,1], [1,1,1], [0,1,1]
        ],
        "faces": [
            [0,2,1], [0,3,2], [4,5,6], [4,6,7],
            [0,1,5], [0,5,4], [2,3,7], [2,7,6],
            [0,4,7], [0,7,3], [1,2,6], [1,6,5]
        ]
    }));
    assert_eq!(mesh["euler_characteristic"], 2);
    assert_eq!(mesh["genus"], 0);
    assert_eq!(mesh["is_closed_manifold"], true);
    assert!((mesh["surface_area"].as_f64().unwrap() - 6.0).abs() < 1e-9);
    assert!((mesh["volume_abs"].as_f64().unwrap() - 1.0).abs() < 1e-9);
}

#[test]
fn test_physics_engineering() {
    let k = QuantumMathKernel::new();

    // Special relativity beta=0.6 -> gamma=1.25 & Lorentz invariant conserved
    let sr = call(&k, "physics_engineering", json!({
        "operation": "special_relativity", "beta": 0.6,
        "four_vector": [5.0, 3.0, 0.0, 0.0]
    }));
    assert!((sr["gamma"].as_f64().unwrap() - 1.25).abs() < 1e-12);
    let s2 = sr["lorentz_boost"]["invariant_s2"].as_f64().unwrap();
    let s2p = sr["lorentz_boost"]["boosted_invariant_s2"].as_f64().unwrap();
    assert!((s2 - s2p).abs() < 1e-12);

    // Kepler equation residual < 1e-13
    let kep = call(&k, "physics_engineering", json!({
        "operation": "orbital_mechanics", "sub_op": "kepler_solve",
        "mean_anomaly": 1.2, "eccentricity": 0.5
    }));
    assert!(kep["residual"].as_f64().unwrap() < 1e-13);

    // Hohmann transfer LEO -> GEO
    let hoh = call(&k, "physics_engineering", json!({
        "operation": "orbital_mechanics", "sub_op": "hohmann_transfer",
        "r1": 6.678e6, "r2": 4.2164e7
    }));
    assert!(hoh["delta_v_total"].as_f64().unwrap() > 3500.0);

    // Fresnel energy conservation R_s + T_s = 1
    let fr = call(&k, "physics_engineering", json!({
        "operation": "em_optics", "sub_op": "fresnel_snell",
        "n1": 1.0, "n2": 1.5, "angle_deg": 30.0
    }));
    let sum_s = fr["R_s"].as_f64().unwrap() + fr["T_s"].as_f64().unwrap();
    assert!((sum_s - 1.0).abs() < 1e-12);

    // Cantilever beam max deflection = P L^3 / (3 E I)
    let beam = call(&k, "physics_engineering", json!({
        "operation": "structural_mechanics", "sub_op": "beam_bending",
        "support": "cantilever", "point_load": 100.0, "length": 2.0, "E": 200e9, "I": 1e-5
    }));
    let expected = 100.0 * 8.0 / (3.0 * 200e9 * 1e-5);
    assert!((beam["max_deflection"].as_f64().unwrap() - expected).abs() < 1e-15);
}

#[test]
fn test_bio_chem_math() {
    let k = QuantumMathKernel::new();

    // KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2 => [2, 16, 2, 2, 8, 5]
    let eq1 = call(&k, "bio_chem_math", json!({
        "operation": "stoichiometry_balance",
        "equation": "KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2"
    }));
    assert_eq!(eq1["coefficients"], json!(["2", "16", "2", "2", "8", "5"]));

    // Ca(OH)2 + H3PO4 -> Ca3(PO4)2 + H2O => [3, 2, 1, 6]
    let eq2 = call(&k, "bio_chem_math", json!({
        "operation": "stoichiometry_balance",
        "equation": "Ca(OH)2 + H3PO4 -> Ca3(PO4)2 + H2O"
    }));
    assert_eq!(eq2["coefficients"], json!(["3", "2", "1", "6"]));

    // 0.1 M acetic acid (Ka = 1.8e-5) -> pH ≈ 2.87
    let ph = call(&k, "bio_chem_math", json!({
        "operation": "chemical_kinetics_eq", "sub_op": "acid_base_ph",
        "Ka": 1.8e-5, "conc": 0.1
    }));
    assert!((ph["pH"].as_f64().unwrap() - 2.872).abs() < 0.01);

    // SIR conservation & R0
    let sir = call(&k, "bio_chem_math", json!({
        "operation": "epidemiology_sir", "model": "sir",
        "s0": 990.0, "i0": 10.0, "r0": 0.0,
        "beta": 0.3, "gamma": 0.1, "t_final": 100.0, "steps": 500
    }));
    assert!((sir["R0"].as_f64().unwrap() - 3.0).abs() < 1e-12);
    assert!(sir["population_conservation_error"].as_f64().unwrap() < 1e-8);

    // Hardy-Weinberg exact equilibrium -> chi_square = 0
    let hw = call(&k, "bio_chem_math", json!({
        "operation": "population_genetics", "sub_op": "hardy_weinberg",
        "counts": [25, 50, 25]
    }));
    assert!(hw["chi2"].as_f64().unwrap() < 1e-12);

    // Needleman-Wunsch exact alignment score for identical strings
    let nw = call(&k, "bio_chem_math", json!({
        "operation": "sequence_alignment", "mode": "global",
        "seq_a": "ACGT", "seq_b": "ACGT", "match_score": 2, "mismatch_penalty": -1, "gap_penalty": -2
    }));
    assert_eq!(nw["score"], 8);
}

#[test]
fn test_wolfram_cross_domain_builtins() {
    let k = QuantumMathKernel::new();

    let bs = call(&k, "wolfram_eval", json!({ "expression": "BlackScholes[100, 100, 1, 0.05, 0.2]" }));
    assert!(bs["call"].as_f64().unwrap() > 10.0);

    let chem = call(&k, "wolfram_eval", json!({ "expression": "BalanceEquation[\"Fe + O2 -> Fe2O3\"]" }));
    assert_eq!(chem["coefficients"], json!(["4", "3", "2"]));

    let lll = call(&k, "wolfram_eval", json!({ "expression": "LLLReduce[{{1, 1, 1}, {-1, 0, 2}, {3, 5, 6}}]" }));
    assert!(lll["shortest_norm"].as_f64().unwrap() < 2.0);

    let hung = call(&k, "wolfram_eval", json!({ "expression": "HungarianAssignment[{{9, 2, 7}, {6, 4, 3}, {5, 8, 1}}]" }));
    assert!((hung["total_cost"].as_f64().unwrap() - 9.0).abs() < 1e-9);

    let lf = call(&k, "wolfram_eval", json!({ "expression": "LorentzFactor[0.6]" }));
    assert!((lf["gamma"].as_f64().unwrap() - 1.25).abs() < 1e-12);
}
