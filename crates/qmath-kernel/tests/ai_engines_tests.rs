//! Comprehensive integration tests for the 4 new AI/ML/RL/Causal/NN-Verification engines
//! (Tools 37–40) and the 6 new Wolfram AI shortcuts.

use qmath_kernel::QuantumMathKernel;
use serde_json::{Value, json};

fn call(k: &QuantumMathKernel, tool: &str, args: Value) -> Value {
    let r = k.dispatch(tool, &args);
    assert!(r.ok, "tool {tool} failed with args {args}: {:?}", r.error);
    r.result.unwrap()
}

#[test]
fn test_deep_learning_math_engine() {
    let k = QuantumMathKernel::new();

    // 1. Causal multi-head attention + backward gradients
    let attn = call(&k, "deep_learning_math", json!({
        "operation": "attention_transformer",
        "q": [[1.0, 0.0, 0.5, 0.2], [0.0, 1.0, 0.1, 0.9]],
        "k": [[1.0, 0.2, 0.3, 0.1], [0.1, 0.9, 0.2, 0.8]],
        "v": [[2.0, 0.0, 1.0, 0.0], [0.0, 3.0, 0.0, 1.0]],
        "d_out": [[1.0, 0.5, 0.2, 0.1], [0.3, 1.0, 0.4, 0.2]],
        "causal_mask": true,
        "num_heads": 2
    }));
    assert_eq!(attn["num_heads"], 2);
    assert_eq!(attn["head_attention_weights"][0][0][1].as_f64().unwrap(), 0.0);
    assert!(attn["grad_q"].is_array() && attn["grad_k"].is_array() && attn["grad_v"].is_array());

    // 2. RoPE preserves vector norm
    let rope = call(&k, "deep_learning_math", json!({
        "operation": "attention_transformer",
        "sub_op": "rope",
        "x": [1.0, 2.0, 3.0, 4.0],
        "position": 17
    }));
    assert!(rope["norm_error"].as_f64().unwrap() < 1e-12, "rope: {rope}");

    // 3. Activations, RMSNorm, Cross-Entropy & DPO loss
    let sm = call(&k, "deep_learning_math", json!({
        "operation": "activations_norms_losses",
        "sub_op": "activation",
        "activation": "softmax",
        "x": [1.0, 2.0, 3.0]
    }));
    let sum_p: f64 = sm["output"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).sum();
    assert!((sum_p - 1.0).abs() < 1e-12);
    assert!(sm["jacobian"].is_array());

    let rn = call(&k, "deep_learning_math", json!({
        "operation": "activations_norms_losses",
        "sub_op": "norm",
        "norm": "rmsnorm",
        "x": [1.0, -2.0, 3.0, -4.0],
        "dy": [0.5, 0.5, -0.5, 1.0]
    }));
    assert!(rn["dx"].as_array().unwrap().len() == 4);

    let dpo = call(&k, "deep_learning_math", json!({
        "operation": "activations_norms_losses",
        "sub_op": "loss",
        "loss": "dpo_loss",
        "pi_chosen": -10.0,
        "pi_rejected": -15.0,
        "ref_chosen": -12.0,
        "ref_rejected": -12.0,
        "beta": 0.1
    }));
    assert_eq!(dpo["chosen_preferred"], true);
    assert!((dpo["reward_margin"].as_f64().unwrap() - 0.5).abs() < 1e-12);

    // 4. LLM Architecture, Chinchilla compute-optimal, LoRA
    let arch = call(&k, "deep_learning_math", json!({
        "operation": "llm_scaling_memory",
        "vocab_size": 32000,
        "d_model": 4096,
        "n_layers": 32,
        "n_heads": 32,
        "n_kv_heads": 8,
        "d_ff": 14336,
        "swiglu": true,
        "tokens": 1e12,
        "num_gpus": 64,
        "zero_stage": 3
    }));
    let tpb = arch["total_params_billions"].as_f64().unwrap();
    assert!((7.2..7.3).contains(&tpb), "expected ~7.24B for vocab=32k, got {tpb}");
    assert!(arch["kv_cache"]["bytes_per_token"].as_f64().unwrap() > 0.0);
    assert!(arch["estimated_train_gpu_hours"].as_f64().unwrap() > 0.0);

    let chin = call(&k, "deep_learning_math", json!({
        "operation": "llm_scaling_memory",
        "sub_op": "chinchilla",
        "params": 70e9,
        "tokens": 1.4e12,
        "flop_budget": 5.76e23
    }));
    assert!(chin["predicted_loss"].as_f64().unwrap() < 2.2);
    let opt = &chin["compute_optimal"];
    let n_opt = opt["optimal_params"].as_f64().unwrap();
    let d_opt = opt["optimal_tokens"].as_f64().unwrap();
    assert!((6.0 * n_opt * d_opt / 5.76e23 - 1.0).abs() < 1e-9, "6*N*D must equal flop budget");
    assert!(opt["predicted_loss"].as_f64().unwrap() < chin["predicted_loss"].as_f64().unwrap(), "optimal point must beat (70B, 1.4T) at same FLOP budget");

    let lora = call(&k, "deep_learning_math", json!({
        "operation": "llm_scaling_memory",
        "sub_op": "lora",
        "d_model": 4096,
        "n_layers": 32,
        "rank": 16
    }));
    assert!(lora["compression_ratio"].as_f64().unwrap() > 100.0);

    // 5. Autograd gradcheck & AdamW trajectory
    let ag = call(&k, "deep_learning_math", json!({
        "operation": "autograd_verify",
        "expression": "x^2 + 3*y^2 + x*y",
        "variables": ["x", "y"],
        "point": [2.0, -1.0],
        "optimizer": "adamw",
        "lr": 0.2,
        "steps": 30,
        "cosine_decay": true
    }));
    assert_eq!(ag["gradcheck_passed"], true, "ag: {ag}");
    assert_eq!(ag["curvature"], "strictly_convex");
    assert!(ag["optimizer_simulation"]["final_loss"].as_f64().unwrap() < ag["optimizer_simulation"]["initial_loss"].as_f64().unwrap());

    // 6. Quantization SQNR ordering: INT8 > INT4
    let q8 = call(&k, "deep_learning_math", json!({
        "operation": "quantization_numerics",
        "format": "int8_sym",
        "values": [-1.2, -0.5, 0.0, 0.25, 0.77, 1.35, 2.0, -1.9]
    }));
    let q4 = call(&k, "deep_learning_math", json!({
        "operation": "quantization_numerics",
        "format": "int4_group",
        "group_size": 4,
        "values": [-1.2, -0.5, 0.0, 0.25, 0.77, 1.35, 2.0, -1.9]
    }));
    assert!(q8["sqnr_db"].as_f64().unwrap() > q4["sqnr_db"].as_f64().unwrap());
    let fp8 = call(&k, "deep_learning_math", json!({
        "operation": "quantization_numerics",
        "format": "fp8_e4m3",
        "values": [-1.2, 0.3, 12.5, 500.0]
    }));
    assert!(fp8["clipping_ratio"].as_f64().unwrap() > 0.0);
}

#[test]
fn test_rl_control_ai_engine() {
    let k = QuantumMathKernel::new();

    // 1. MDP Policy Iteration vs Value Iteration exact agreement
    let mdp_base = json!({
        "operation": "mdp_solve",
        "n_states": 2,
        "n_actions": 2,
        "gamma": 0.9,
        "transitions": [
            [[0.8, 0.2], [0.1, 0.9]],
            [[0.2, 0.8], [0.0, 1.0]]
        ],
        "rewards": [
            [1.0, 0.5],
            [0.0, 2.0]
        ]
    });
    let mut pi_req = mdp_base.clone();
    pi_req["method"] = json!("policy_iteration");
    let mut vi_req = mdp_base;
    vi_req["method"] = json!("value_iteration");
    let pi = call(&k, "rl_control_ai", pi_req);
    let vi = call(&k, "rl_control_ai", vi_req);
    assert_eq!(pi["policy"], vi["policy"]);
    assert!((pi["values"][0].as_f64().unwrap() - vi["values"][0].as_f64().unwrap()).abs() < 1e-7);

    // 2. Bandits (UCB1, KL-UCB, Thompson)
    let ts = call(&k, "rl_control_ai", json!({
        "operation": "bandit_allocate",
        "algorithm": "thompson",
        "counts": [50, 50, 50],
        "successes": [5, 10, 40]
    }));
    assert_eq!(ts["selected_arm"], 2);
    let kl = call(&k, "rl_control_ai", json!({
        "operation": "bandit_allocate",
        "algorithm": "kl_ucb",
        "counts": [50, 50, 50],
        "successes": [5, 10, 40]
    }));
    assert_eq!(kl["selected_arm"], 2);

    // 3. GAE, PPO, GRPO
    let gae = call(&k, "rl_control_ai", json!({
        "operation": "policy_gradient_rlhf",
        "sub_op": "gae",
        "rewards": [1.0, 1.0, 1.0],
        "values": [0.5, 0.5, 0.5],
        "dones": [false, false, true],
        "gamma": 0.9,
        "lambda": 0.95
    }));
    assert_eq!(gae["advantages"].as_array().unwrap().len(), 3);

    let grpo = call(&k, "rl_control_ai", json!({
        "operation": "policy_gradient_rlhf",
        "sub_op": "grpo",
        "rewards": [0.0, 1.0, 2.0, 3.0],
        "log_probs": [-1.0, -1.0, -1.0, -1.0],
        "old_log_probs": [-1.0, -1.0, -1.0, -1.0],
        "ref_log_probs": [-1.2, -0.8, -1.1, -0.9]
    }));
    let adv_sum: f64 = grpo["advantages"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).sum();
    assert!(adv_sum.abs() < 1e-10, "GRPO advantages must be zero-mean: {grpo}");
    assert!(grpo["mean_kl_penalty"].as_f64().unwrap() >= 0.0);

    // 4. MCTS PUCT
    let puct = call(&k, "rl_control_ai", json!({
        "operation": "mcts_ucb",
        "q_values": [0.2, 0.5, 0.8],
        "visits": [10, 5, 2],
        "priors": [0.1, 0.7, 0.2]
    }));
    assert_eq!(puct["mode"], "puct");
    assert_eq!(puct["best_child_index"], 2); // 0.8 + sqrt(2)*0.2*sqrt(17)/3 ≈ 1.189 > 1.180

    // 5. Pass@k, Calibration/Temp scaling, McNemar, Bradley-Terry Elo
    let pk = call(&k, "rl_control_ai", json!({
        "operation": "calibration_eval_ai",
        "sub_op": "pass_at_k",
        "n": 10,
        "c": 3,
        "k": 1
    }));
    assert!((pk["pass_at_k"].as_f64().unwrap() - 0.3).abs() < 1e-12);

    let cal = call(&k, "rl_control_ai", json!({
        "operation": "calibration_eval_ai",
        "sub_op": "calibration",
        "logits": [[4.0, 0.0], [3.5, 0.0], [0.0, 4.0], [3.0, 0.0]],
        "labels": [0, 0, 1, 1]
    }));
    assert!(cal["temperature_scaling"]["nll_after"].as_f64().unwrap() <= cal["temperature_scaling"]["nll_before"].as_f64().unwrap() + 1e-9);

    let mc = call(&k, "rl_control_ai", json!({
        "operation": "calibration_eval_ai",
        "sub_op": "significance",
        "a": 50, "b": 20, "c": 4, "d": 26
    }));
    assert_eq!(mc["significant_0_05"], true);

    let elo = call(&k, "rl_control_ai", json!({
        "operation": "calibration_eval_ai",
        "sub_op": "elo_bt",
        "models": ["Strong", "Weak"],
        "win_matrix": [[0, 18], [2, 0]]
    }));
    assert_eq!(elo["ratings"][0]["model"], "Strong");
    assert!(elo["ratings"][0]["elo"].as_f64().unwrap() > elo["ratings"][1]["elo"].as_f64().unwrap());
}

#[test]
fn test_bayesian_causal_ai_engine() {
    let k = QuantumMathKernel::new();

    // 1. Gaussian Process regression + BO acquisitions
    let gp = call(&k, "bayesian_causal_ai", json!({
        "operation": "gaussian_process",
        "kernel": "matern52",
        "x_train": [[0.0], [1.0], [2.0]],
        "y_train": [0.0, 1.0, 0.0],
        "x_test": [[1.0], [1.5], [4.0]],
        "noise_var": 1e-6
    }));
    assert!((gp["mean"][0].as_f64().unwrap() - 1.0).abs() < 1e-4);
    assert!(gp["std"][2].as_f64().unwrap() > gp["std"][0].as_f64().unwrap());

    // 2. Causal DAG: chain d-separation vs collider opening + Backdoor + Linear SEM
    let dsep_chain = call(&k, "bayesian_causal_ai", json!({
        "operation": "causal_dag",
        "sub_op": "d_separation",
        "nodes": ["X", "M", "Y"],
        "edges": [["X", "M"], ["M", "Y"]],
        "x": "X", "y": "Y", "z": ["M"]
    }));
    assert_eq!(dsep_chain["d_separated"], true);

    let dsep_collider = call(&k, "bayesian_causal_ai", json!({
        "operation": "causal_dag",
        "sub_op": "d_separation",
        "nodes": ["X", "C", "Y"],
        "edges": [["X", "C"], ["Y", "C"]],
        "x": "X", "y": "Y", "z": ["C"]
    }));
    assert_eq!(dsep_collider["d_separated"], false);

    let bd = call(&k, "bayesian_causal_ai", json!({
        "operation": "causal_dag",
        "sub_op": "backdoor",
        "nodes": ["Z", "X", "Y"],
        "edges": [["Z", "X"], ["Z", "Y"], ["X", "Y"]],
        "treatment": "X",
        "outcome": "Y"
    }));
    assert_eq!(bd["minimal_backdoor_sets"], json!([["Z"]]));

    let sem = call(&k, "bayesian_causal_ai", json!({
        "operation": "causal_dag",
        "sub_op": "linear_sem",
        "nodes": ["X", "M", "Y"],
        "edges": [["X", "M"], ["M", "Y"], ["X", "Y"]],
        "weight_matrix": [
            [0.0, 2.0, 1.0],
            [0.0, 0.0, 3.0],
            [0.0, 0.0, 0.0]
        ]
    }));
    assert!((sem["total_effects"][0][2].as_f64().unwrap() - 7.0).abs() < 1e-12);

    // 3. Conjugate Beta-Binomial & Metropolis-Hastings MCMC
    let bb = call(&k, "bayesian_causal_ai", json!({
        "operation": "conjugate_vi_mcmc",
        "sub_op": "beta_binomial",
        "alpha": 2, "beta": 2, "successes": 8, "trials": 10
    }));
    assert!((bb["mean"].as_f64().unwrap() - 10.0 / 14.0).abs() < 1e-12);

    let mcmc = call(&k, "bayesian_causal_ai", json!({
        "operation": "conjugate_vi_mcmc",
        "sub_op": "mh_mcmc",
        "log_density": "-(x - 3)^2 / 2",
        "variable": "x",
        "initial": 0.0,
        "step_size": 1.5,
        "n_samples": 4000,
        "burn_in": 1000,
        "seed": 7
    }));
    assert!((mcmc["mean"].as_f64().unwrap() - 3.0).abs() < 0.25, "mcmc: {mcmc}");

    // 4. Optimal Transport: 1D Wasserstein & Sinkhorn
    let w1 = call(&k, "bayesian_causal_ai", json!({
        "operation": "optimal_transport",
        "sub_op": "wasserstein_1d",
        "u": [0.0, 1.0],
        "v": [2.0, 3.0]
    }));
    assert!((w1["wasserstein_1"].as_f64().unwrap() - 2.0).abs() < 1e-12);

    let sk = call(&k, "bayesian_causal_ai", json!({
        "operation": "optimal_transport",
        "sub_op": "sinkhorn",
        "a": [0.4, 0.6],
        "b": [0.7, 0.3],
        "cost_matrix": [[0.0, 1.0], [1.0, 0.0]],
        "reg": 0.05
    }));
    assert!(sk["marginal_error"].as_f64().unwrap() < 1e-6, "sk: {sk}");
}

#[test]
fn test_nn_verify_engine_and_wolfram_ai_shortcuts() {
    let k = QuantumMathKernel::new();

    // 1. IBP vs tighter CROWN certification on a 2-layer ReLU MLP
    let safe_mlp = json!({
        "layers": [
            { "weights": [[1.0, 1.0], [-1.0, 1.0]], "biases": [0.5, 0.5], "activation": "relu" },
            { "weights": [[2.0, 1.0], [-1.0, -1.0]], "biases": [1.0, -2.0], "activation": "linear" }
        ],
        "center": [0.5, 0.5],
        "epsilon": 0.2,
        "true_label": 0
    });
    let mut crown_req = safe_mlp.clone();
    crown_req["operation"] = json!("ibp_crown_bounds");
    let cr = call(&k, "nn_verify", crown_req);
    assert_eq!(cr["status"], "CERTIFIED_ROBUST", "cr: {cr}");
    assert_eq!(cr["certified"], true);
    assert!(cr["crown_lower"][0].as_f64().unwrap() >= cr["ibp_lower"][0].as_f64().unwrap() - 1e-12);

    // 2. Lipschitz spectral norm & certified L2 radius
    let mut lip_req = safe_mlp.clone();
    lip_req["operation"] = json!("lipschitz_spectral");
    lip_req["x0"] = json!([0.5, 0.5]);
    let lip = call(&k, "nn_verify", lip_req);
    assert!(lip["global_lipschitz_upper_bound"].as_f64().unwrap() > 0.0);
    assert!(lip["robustness_certificate"]["certified_l2_radius"].as_f64().unwrap() > 0.0);

    // 3. Exact ReLU SMT: SAFE_PROVED and UNSAFE_COUNTEREXAMPLE
    let mut smt_safe = safe_mlp;
    smt_safe["operation"] = json!("exact_relu_smt");
    let ss = call(&k, "nn_verify", smt_safe);
    assert_eq!(ss["status"], "SAFE_PROVED", "ss: {ss}");
    assert_eq!(ss["safe"], true);

    let smt_unsafe = call(&k, "nn_verify", json!({
        "operation": "exact_relu_smt",
        "layers": [
            { "weights": [[1.0], [-1.0]], "biases": [0.0, 0.0], "activation": "relu" },
            { "weights": [[1.0, -1.0], [-1.0, 1.0]], "biases": [0.0, 0.0], "activation": "linear" }
        ],
        "lower": [-1.0],
        "upper": [1.0],
        "true_label": 0
    }));
    assert_eq!(smt_unsafe["status"], "UNSAFE_COUNTEREXAMPLE", "smt_unsafe: {smt_unsafe}");
    assert_eq!(smt_unsafe["safe"], false);
    assert!(smt_unsafe["counterexample"][0].as_f64().unwrap() <= 1e-9);

    // 4. DP-SGD RDP Accountant, Balle-Wang Gaussian DP, & Fairness audit
    let dp = call(&k, "nn_verify", json!({
        "operation": "fairness_privacy_dp",
        "sub_op": "dp_accountant",
        "steps": 1000,
        "sampling_rate": 0.01,
        "noise_multiplier": 1.1,
        "delta": 1e-5
    }));
    assert!(dp["epsilon"].as_f64().unwrap() > 0.0 && dp["epsilon"].as_f64().unwrap() < 20.0, "dp: {dp}");

    let fair = call(&k, "nn_verify", json!({
        "operation": "fairness_privacy_dp",
        "sub_op": "fairness",
        "groups": [
            { "name": "A", "tp": 40, "fp": 10, "tn": 40, "fn": 10 },
            { "name": "B", "tp": 20, "fp": 5, "tn": 55, "fn": 20 }
        ]
    }));
    assert_eq!(fair["passes_80_percent_rule"], false);

    // 5. Wolfram AI shortcuts
    let w_sm = call(&k, "wolfram_eval", json!({ "expression": "Softmax[{0, 0}]", "include_pods": false }));
    assert!(w_sm.to_string().contains("0.5"));
    let w_pk = k.dispatch("wolfram_eval", &json!({ "expression": "PassAtK[10, 3, 1]", "include_pods": false }));
    assert!(w_pk.ok && format!("{:?} {:?}", w_pk.approx, w_pk.exact).contains("0.3"));
    let w_g = k.dispatch("wolfram_eval", &json!({ "expression": "GELU[0]", "include_pods": false }));
    assert!(w_g.ok);
    let w_s = k.dispatch("wolfram_eval", &json!({ "expression": "SiLU[0]", "include_pods": false }));
    assert!(w_s.ok);
    let w_c = k.dispatch("wolfram_eval", &json!({ "expression": "ChinchillaLoss[70000000000, 1400000000000]", "include_pods": false }));
    assert!(w_c.ok);
    let w_w = k.dispatch("wolfram_eval", &json!({ "expression": "Wasserstein1D[{0, 1}, {2, 3}]", "include_pods": false }));
    assert!(w_w.ok && w_w.result.unwrap()["wasserstein_1"].as_f64().unwrap() == 2.0);
}
