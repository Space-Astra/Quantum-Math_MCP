//! Built-in MCP Prompts guiding AI agents through rigorous mathematical workflows.

use std::sync::OnceLock;

use serde_json::{Value, json};

pub fn list_prompts_json() -> &'static [Value] {
    static PROMPTS: OnceLock<Vec<Value>> = OnceLock::new();
    PROMPTS.get_or_init(|| {
        vec![
        json!({
            "name": "solve-and-verify",
            "description": "Solve a math problem step-by-step using the Rust CAS kernel and rigorously verify every transition.",
            "arguments": [
                { "name": "problem", "description": "The mathematical problem statement.", "required": true }
            ]
        }),
        json!({
            "name": "quantum-circuit-lab",
            "description": "Design, simulate, analyze entanglement, and visualize a quantum circuit or state.",
            "arguments": [
                { "name": "goal", "description": "The quantum state, circuit, or operator task.", "required": true }
            ]
        }),
        json!({
            "name": "wolfram-research-notebook",
            "description": "Conduct a multi-step symbolic & numerical investigation in a named stateful session.",
            "arguments": [
                { "name": "topic", "description": "Research topic or mathematical conjecture.", "required": true },
                { "name": "session", "description": "Session name (default: 'research').", "required": false }
            ]
        }),
        json!({
            "name": "formal-verification-audit",
            "description": "Formally prove a mathematical theorem, algorithm invariant, bit-vector property, or finite-state protocol with machine-checked certificates.",
            "arguments": [
                { "name": "specification", "description": "Theorem, Hoare triple, inequality, or protocol specification to formally verify.", "required": true }
            ]
        }),
        json!({
            "name": "lean-interactive-proof",
            "description": "Prove a theorem interactively in Lean 4 style using dependent type checking, goal-directed tactics, undo backtracking, and .lean export.",
            "arguments": [
                { "name": "theorem", "description": "Lean 4 theorem statement to prove.", "required": true }
            ]
        }),
        json!({
            "name": "physics-and-engineering-lab",
            "description": "Solve differential geometry/GR, DSP/control systems, or PDE/dynamical chaos problems with symbolic & numerical verification.",
            "arguments": [
                { "name": "problem", "description": "The physics, engineering, geometry, or dynamical systems task.", "required": true }
            ]
        }),
        json!({
            "name": "cross-disciplinary-modeling",
            "description": "Model and solve problems across quantitative finance, cryptography/lattices, stochastic processes, ML math, operations research, computational geometry, applied physics/engineering, and biology/chemistry.",
            "arguments": [
                { "name": "domain", "description": "Target domain (e.g. finance, crypto, stochastic, ml, or, comp_geom, physics, bio_chem).", "required": true },
                { "name": "problem", "description": "The concrete mathematical modeling problem to solve and verify.", "required": true }
            ]
        }),
        ]
    })
}

pub fn get_prompt(name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "solve-and-verify" => {
            let problem = args["problem"].as_str().unwrap_or("<problem>");
            Ok(json!({
                "description": "Step-by-step verified mathematical solution",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Solve the following mathematical problem rigorously using the QuantumMath Rust MCP tools:\n\n{problem}\n\nRequirements:\n1. Use `wolfram_eval`, `algebra_transform`, `equation_solve`, or `calculus_*` to compute exact symbolic results (never guess arithmetic).\n2. Verify the final result or derivation transitions using `logic_theorem_prover` (`verify_identity` or `verify_steps`).\n3. Present the exact form, LaTeX, decimal approximation, and verification summary cleanly."
                        )
                    }
                }]
            }))
        }
        "quantum-circuit-lab" => {
            let goal = args["goal"].as_str().unwrap_or("<quantum task>");
            Ok(json!({
                "description": "Quantum circuit simulation & entanglement analysis",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Analyze this quantum mechanics / quantum computing task using `quantum_math` and `math_plot`:\n\n{goal}\n\nSteps:\n1. Simulate the circuit or inspect the state via `quantum_math` (`apply_circuit` / `state_info`).\n2. If multi-qubit, compute entanglement entropy, Schmidt coefficients, and concurrence via `quantum_math` (`entanglement`).\n3. If single-qubit, visualize the Bloch vector using `math_plot` (`bloch_sphere`)."
                        )
                    }
                }]
            }))
        }
        "wolfram-research-notebook" => {
            let topic = args["topic"].as_str().unwrap_or("<topic>");
            let session = args["session"].as_str().unwrap_or("research");
            Ok(json!({
                "description": "Stateful Mathematica-style research session",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Open a stateful notebook in session `{session}` to investigate:\n\n{topic}\n\nUse `session_manage` to define key symbols/functions, `wolfram_eval` (with `session: \"{session}\"`) for symbolic & high-precision derivations, `math_plot` to visualize behavior, and export the transcript via `session_manage(operation='export_notebook')` when complete."
                        )
                    }
                }]
            }))
        }
        "formal-verification-audit" => {
            let spec = args["specification"].as_str().unwrap_or("<specification>");
            Ok(json!({
                "description": "Rigorous formal verification audit with certificates/counterexamples",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Formally verify the following specification using `formal_verify`:\n\n{spec}\n\nInstructions:\n1. Select the exact formal verification engine (`smt_prove` for QF_LRA/QF_LIA, `smt_bv` for bit-vectors/overflow, `prove_inequality` for Sturm/SOS polynomials, `prove_induction` for N-induction, `verify_hoare` for imperative programs, `model_check` for CTL state machines, `check_proof` for auditing step-by-step proofs).\n2. Report whether the claim is PROVED/VERIFIED (including the formal proof certificate / SOS / Sturm / VC discharge) or REFUTED/VIOLATED (including the exact counterexample or shortest counterexample trace)."
                        )
                    }
                }]
            }))
        }
        "lean-interactive-proof" => {
            let thm = args["theorem"].as_str().unwrap_or("<theorem>");
            Ok(json!({
                "description": "Interactive Lean 4 tactic proof workflow",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Prove the following theorem interactively using `lean_prove`:\n\n{thm}\n\nWorkflow:\n1. Call `lean_prove(operation='start_proof', goal=...)` to inspect the Lean 4 Infoview goal state.\n2. Advance step-by-step with `apply_tactic` (`intro`, `cases`, `induction`, `constructor`, `rw`, `simp`, `ring`, `linarith`, `omega`, `nlinarith`, `tauto`, `exact`, `rfl`, etc.). Use `undo_tactic` to backtrack if a tactic fails.\n3. Never use `sorry`. Once status reaches `QED`, call `export_lean4` to present the clean standalone Lean 4 proof."
                        )
                    }
                }]
            }))
        }
        "physics-and-engineering-lab" => {
            let problem = args["problem"].as_str().unwrap_or("<problem>");
            Ok(json!({
                "description": "Physics, engineering, differential geometry, and dynamical systems lab",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Analyze and solve this physics/engineering/geometry problem using QuantumMath-MCP:\n\n{problem}\n\nGuidelines:\n1. Use `tensor_diffgeom` for metrics/Christoffel/Riemann/Ricci/Einstein tensors, Frenet curves, surface forms, or ND-tensor einsum.\n2. Use `signal_control` for convolution/ACF/PACF, Welch PSD, FIR/Butterworth filters, Routh-Hurwitz, Bode/state-space, or Kalman filtering.\n3. Use `pde_dynamical` for 1D heat/wave, 2D Poisson/Laplace, fixed-point stability, Lyapunov exponents, or bifurcation sweeps.\n4. Cross-check closed forms symbolically with `wolfram_eval` and report exact/numeric metrics clearly."
                        )
                    }
                }]
            }))
        }
        "cross-disciplinary-modeling" => {
            let domain = args["domain"].as_str().unwrap_or("general");
            let problem = args["problem"].as_str().unwrap_or("<problem>");
            Ok(json!({
                "description": "Cross-disciplinary mathematical modeling workflow",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Model and solve this {domain} problem using QuantumMath-MCP's cross-domain pure-Rust tools:\n\n{problem}\n\nChoose the matching engine (`financial_actuarial`, `crypto_lattice`, `stochastic_processes`, `ml_math`, `operations_research`, `computational_geometry`, `physics_engineering`, or `bio_chem_math`), cross-check exact identities or units with `wolfram_eval` / `units_constants`, and clearly report exact vs numerical results and residuals."
                        )
                    }
                }]
            }))
        }
        other => Err(format!("Unknown prompt '{other}'.")),
    }
}
