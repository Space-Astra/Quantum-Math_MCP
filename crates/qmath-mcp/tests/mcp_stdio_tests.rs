//! End-to-end MCP JSON-RPC 2.0 protocol test spawning the real `quantummath-mcp` stdio binary.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

#[test]
fn test_mcp_stdio_handshake_tools_resources_prompts_and_plot_image() {
    let bin = env!("CARGO_BIN_EXE_quantummath-mcp");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn quantummath-mcp");

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);

    fn send(stdin: &mut std::process::ChildStdin, reader: &mut BufReader<std::process::ChildStdout>, msg: Value) -> Value {
        writeln!(stdin, "{}", msg).unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect("valid json-rpc response")
    }

    // 1. Initialize
    let init = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": { "name": "test", "version": "1.0" } }
    }));
    assert_eq!(init["result"]["serverInfo"]["name"], "QuantumMath-MCP");

    // Send initialized notification (no response expected)
    writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).unwrap();
    stdin.flush().unwrap();

    // 2. List tools -> verify all 40 tools registered (including AI/DL/RL/Causal/NN-Verify engines!)
    let tools = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }));
    let tool_arr = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tool_arr.len(), 40);

    // 2g. Call the 4 new AI tools over MCP stdio!
    let dl = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 30,
        "method": "tools/call",
        "params": {
            "name": "deep_learning_math",
            "arguments": { "operation": "attention_transformer", "sub_op": "rope", "x": [1.0, 2.0, 3.0, 4.0], "position": 5 }
        }
    }));
    assert_eq!(dl["result"]["isError"], false);

    let rl = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 31,
        "method": "tools/call",
        "params": {
            "name": "rl_control_ai",
            "arguments": { "operation": "calibration_eval_ai", "sub_op": "pass_at_k", "n": 10, "c": 3, "k": 1 }
        }
    }));
    assert_eq!(rl["result"]["isError"], false);

    let bc = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 32,
        "method": "tools/call",
        "params": {
            "name": "bayesian_causal_ai",
            "arguments": { "operation": "optimal_transport", "sub_op": "wasserstein_1d", "u": [0.0, 1.0], "v": [2.0, 3.0] }
        }
    }));
    assert_eq!(bc["result"]["isError"], false);

    let nv = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 33,
        "method": "tools/call",
        "params": {
            "name": "nn_verify",
            "arguments": {
                "operation": "exact_relu_smt",
                "layers": [
                    { "weights": [[1.0, 1.0], [-1.0, 1.0]], "biases": [0.5, 0.5], "activation": "relu" },
                    { "weights": [[2.0, 1.0], [-1.0, -1.0]], "biases": [1.0, -2.0], "activation": "linear" }
                ],
                "center": [0.5, 0.5],
                "epsilon": 0.2,
                "true_label": 0
            }
        }
    }));
    assert_eq!(nv["result"]["isError"], false);
    let nv_payload: Value = serde_json::from_str(nv["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(nv_payload["result"]["status"], "SAFE_PROVED");

    // 2f. Call math_verify (36th tool) and lean_prove.auto_prove over MCP stdio!
    let mv = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 28,
        "method": "tools/call",
        "params": {
            "name": "math_verify",
            "arguments": {
                "operation": "verify_ode",
                "ode": "y'' + y == 0",
                "solution": "cos(x)",
                "initial_conditions": [{ "x": 0, "y": 1, "yp": 0 }]
            }
        }
    }));
    assert_eq!(mv["result"]["isError"], false);
    let mv_payload: Value = serde_json::from_str(mv["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(mv_payload["result"]["status"], "PROVED");

    let ap = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 29,
        "method": "tools/call",
        "params": {
            "name": "lean_prove",
            "arguments": {
                "operation": "auto_prove",
                "goal": "∀ (P Q : Prop), P ∧ Q → Q ∧ P"
            }
        }
    }));
    assert_eq!(ap["result"]["isError"], false);
    let ap_payload: Value = serde_json::from_str(ap["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(ap_payload["result"]["status"], "QED");

    // 2e. Call financial_actuarial and bio_chem_math over MCP stdio!
    let fin = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 26,
        "method": "tools/call",
        "params": {
            "name": "financial_actuarial",
            "arguments": { "operation": "option_pricing", "spot": 100.0, "strike": 100.0, "time": 1.0, "rate": 0.05, "volatility": 0.2 }
        }
    }));
    assert_eq!(fin["result"]["isError"], false);
    let fin_payload: Value = serde_json::from_str(fin["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(fin_payload["result"]["put_call_parity_error"].as_f64().unwrap().abs() < 1e-11);

    let chem = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 27,
        "method": "tools/call",
        "params": {
            "name": "bio_chem_math",
            "arguments": { "operation": "stoichiometry_balance", "equation": "KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2" }
        }
    }));
    assert_eq!(chem["result"]["isError"], false);
    let chem_payload: Value = serde_json::from_str(chem["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(chem_payload["result"]["coefficients"], json!(["2", "16", "2", "2", "8", "5"]));

    // 2d. Call abstract_algebra and tensor_diffgeom over MCP stdio!
    let aa = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 24,
        "method": "tools/call",
        "params": {
            "name": "abstract_algebra",
            "arguments": { "operation": "gf_poly", "sub_op": "is_irreducible", "p": 2, "a": [1, 1, 0, 1] }
        }
    }));
    assert_eq!(aa["result"]["isError"], false);
    let aa_payload: Value = serde_json::from_str(aa["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(aa_payload["result"]["is_irreducible"], true);

    let td = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 25,
        "method": "tools/call",
        "params": {
            "name": "tensor_diffgeom",
            "arguments": {
                "operation": "metric_geometry",
                "coords": ["theta", "phi"],
                "metric": [["r^2", "0"], ["0", "r^2*sin(theta)^2"]],
                "evaluate_at": { "r": 2.0, "theta": 1.0, "phi": 0.0 }
            }
        }
    }));
    assert_eq!(td["result"]["isError"], false);
    let td_payload: Value = serde_json::from_str(td["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let r_val = td_payload["result"]["numeric_eval"]["ricci_scalar"].as_f64().unwrap();
    assert!((r_val - 0.5).abs() < 1e-10);

    // 2c. Call lean_prove over MCP stdio!
    let lp = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 23,
        "method": "tools/call",
        "params": {
            "name": "lean_prove",
            "arguments": {
                "operation": "check_script",
                "script": "theorem demo (x y : Real) (h1 : x + y <= 10) (h2 : x >= 3) : y <= 7 := by linarith"
            }
        }
    }));
    assert_eq!(lp["result"]["isError"], false);
    let lp_payload: Value = serde_json::from_str(lp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(lp_payload["result"]["status"], "ALL_VERIFIED");

    // 2b. Call formal_verify over MCP stdio (Exact SMT + Sturm/SOS!)
    let fv = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 22,
        "method": "tools/call",
        "params": {
            "name": "formal_verify",
            "arguments": {
                "operation": "prove_inequality",
                "inequality": "x^2 + y^2 - 2*x*y >= 0"
            }
        }
    }));
    assert_eq!(fv["result"]["isError"], false);
    let fv_payload: Value = serde_json::from_str(fv["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(fv_payload["result"]["status"], "PROVED");

    // 3. Call wolfram_eval over MCP stdio
    let call = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "wolfram_eval",
            "arguments": { "expression": "Integrate[Exp[-x^2], {x, -Infinity, Infinity}]" }
        }
    }));
    assert_eq!(call["result"]["isError"], false);
    let payload_text = call["result"]["content"][0]["text"].as_str().unwrap();
    let payload: Value = serde_json::from_str(payload_text).unwrap();
    assert_eq!(payload["exact"], "sqrt(pi)");

    // 4. Call math_plot and verify BOTH text + base64 PNG image content returned!
    let plot = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "math_plot",
            "arguments": { "operation": "plot_2d", "expression": "sin(x)", "width": 320, "height": 240 }
        }
    }));
    let content_arr = plot["result"]["content"].as_array().unwrap();
    assert_eq!(content_arr.len(), 2);
    assert_eq!(content_arr[1]["type"], "image");
    assert_eq!(content_arr[1]["mimeType"], "image/png");
    assert!(content_arr[1]["data"].as_str().unwrap().len() > 200);

    // 5. Resources & Prompts
    let res_list = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list" }));
    assert_eq!(res_list["result"]["resources"].as_array().unwrap().len(), 8);

    let res_read = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 6, "method": "resources/read", "params": { "uri": "qmath://guide/wolfram-syntax" } }));
    assert!(res_read["result"]["contents"][0]["text"].as_str().unwrap().contains("Integrate"));

    let p_list = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 7, "method": "prompts/list" }));
    assert_eq!(p_list["result"]["prompts"].as_array().unwrap().len(), 7);

    // 6. Resource templates & dynamic named session resource
    let tpl_list = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 8, "method": "resources/templates/list" }));
    let tpls = tpl_list["result"]["resourceTemplates"].as_array().unwrap();
    assert!(tpls.iter().any(|t| t["uriTemplate"] == "qmath://session/{name}"));

    let set_lab = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 9,
        "method": "tools/call",
        "params": {
            "name": "session_manage",
            "arguments": { "operation": "define_var", "session": "lab", "name": "k_val", "value": "42" }
        }
    }));
    assert_eq!(set_lab["result"]["isError"], false);

    let lab_res = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 10,
        "method": "resources/read",
        "params": { "uri": "qmath://session/lab" }
    }));
    let lab_json: Value = serde_json::from_str(lab_res["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(lab_json["session"], "lab");
    assert_eq!(lab_json["variables"]["k_val"]["expr"], "42");

    // 7. JSON-RPC 2.0 batch array support
    let batch = send(&mut stdin, &mut reader, json!([
        { "jsonrpc": "2.0", "id": 11, "method": "ping" },
        { "jsonrpc": "2.0", "id": 12, "method": "tools/list", "params": {} }
    ]));
    let batch_arr = batch.as_array().expect("batch response array");
    assert_eq!(batch_arr.len(), 2);
    assert_eq!(batch_arr[0]["id"], 11);
    assert_eq!(batch_arr[1]["id"], 12);
    assert_eq!(batch_arr[1]["result"]["tools"].as_array().unwrap().len(), 40);

    drop(stdin);
    let _ = child.wait();
}

#[test]
fn test_mcp_http_server_framing_and_routing() {
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    let port = {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        l.local_addr().unwrap().port()
    };
    let addr = format!("127.0.0.1:{port}");
    let bin = env!("CARGO_BIN_EXE_quantummath-mcp");

    let mut child = Command::new(bin)
        .args(["--http", &addr])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn quantummath-mcp --http");

    // Wait briefly for listener to bind
    let mut connected = false;
    for _ in 0..40 {
        if TcpStream::connect(&addr).is_ok() {
            connected = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if !connected {
        let _ = child.kill();
        let _ = child.wait();
        panic!("HTTP server did not become ready at {addr}");
    }

    fn http_request(addr: &str, raw: &[u8]) -> (String, String) {
        let mut s = TcpStream::connect(addr).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(raw).unwrap();
        s.flush().unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        let (hdr, body) = resp.split_once("\r\n\r\n").unwrap_or((&resp, ""));
        (hdr.to_string(), body.to_string())
    }

    // 1. GET /health
    let (h, b) = http_request(&addr, b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(h.starts_with("HTTP/1.1 200 OK"), "hdr: {h}");
    let hj: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(hj["status"], "ok");

    // 2. OPTIONS /mcp
    let (h, _) = http_request(&addr, b"OPTIONS /mcp HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(h.starts_with("HTTP/1.1 204 No Content"), "hdr: {h}");

    // 3. POST /mcp initialize (2025-06-18)
    let init_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "http-test", "version": "1.0" } }
    }).to_string();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        init_body.len(),
        init_body
    );
    let (h, b) = http_request(&addr, req.as_bytes());
    assert!(h.starts_with("HTTP/1.1 200 OK"), "hdr: {h}");
    let ij: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(ij["result"]["protocolVersion"], "2025-06-18");

    // 4. POST /mcp wolfram_eval
    let eval_body = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": { "name": "wolfram_eval", "arguments": { "expression": "2 + 3" } }
    }).to_string();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        eval_body.len(),
        eval_body
    );
    let (h, b) = http_request(&addr, req.as_bytes());
    assert!(h.starts_with("HTTP/1.1 200 OK"), "hdr: {h}");
    let ej: Value = serde_json::from_str(&b).unwrap();
    let inner: Value = serde_json::from_str(ej["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(inner["exact"], "5");

    // 5. POST /mcp notification -> 202 Accepted
    let notif_body = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        notif_body.len(),
        notif_body
    );
    let (h, _) = http_request(&addr, req.as_bytes());
    assert!(h.starts_with("HTTP/1.1 202 Accepted"), "hdr: {h}");

    // 6. GET /unknown -> 404 Not Found
    let (h, _) = http_request(&addr, b"GET /unknown HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(h.starts_with("HTTP/1.1 404 Not Found"), "hdr: {h}");

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn test_mcp_stdio_concurrent_dispatch_no_head_of_line_blocking() {
    use std::collections::HashMap;

    let bin = env!("CARGO_BIN_EXE_quantummath-mcp");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn quantummath-mcp");

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);

    // Send 4 requests back-to-back without waiting between writes
    let reqs = [
        json!({
            "jsonrpc": "2.0", "id": 101, "method": "tools/call",
            "params": {
                "name": "formal_verify",
                "arguments": { "operation": "smt_bv", "bit_width": 16, "theorem": "(x + y) + z == x + (y + z)" }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 102, "method": "tools/call",
            "params": {
                "name": "formal_verify",
                "arguments": { "operation": "smt_bv", "bit_width": 16, "theorem": "x + y == y + x" }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 103, "method": "tools/call",
            "params": { "name": "wolfram_eval", "arguments": { "expression": "1 + 1" } }
        }),
        json!({ "jsonrpc": "2.0", "id": 104, "method": "ping" }),
    ];
    for req in &reqs {
        writeln!(stdin, "{req}").unwrap();
    }
    stdin.flush().unwrap();

    let mut replies = HashMap::new();
    for _ in 0..reqs.len() {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let val: Value = serde_json::from_str(&line).expect("atomic valid JSON-RPC line");
        let id = val["id"].as_i64().unwrap();
        replies.insert(id, val);
    }

    assert_eq!(replies.len(), 4);
    assert!(replies.contains_key(&104));
    let r101: Value = serde_json::from_str(replies[&101]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(r101["result"]["status"], "PROVED");
    let r102: Value = serde_json::from_str(replies[&102]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(r102["result"]["status"], "PROVED");
    let r103: Value = serde_json::from_str(replies[&103]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(r103["exact"], "2");

    drop(stdin);
    let _ = child.wait();
}

#[test]
fn test_mcp_stdio_fast_mcp_mode() {
    let bin = env!("CARGO_BIN_EXE_quantummath-mcp");
    let data_dir = std::env::temp_dir().join(format!("qmath_fast_cfg_{}", std::process::id()));
    let new_data_dir = std::env::temp_dir().join(format!("qmath_fast_cfg2_{}", std::process::id()));
    let plot_dir = std::env::temp_dir().join(format!("qmath_fast_plot_{}", std::process::id()));
    let plugin_root = std::env::temp_dir().join(format!("qmath_fast_plug_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    let _ = std::fs::remove_dir_all(&new_data_dir);
    let _ = std::fs::remove_dir_all(&plot_dir);
    let _ = std::fs::remove_dir_all(&plugin_root);
    std::fs::create_dir_all(&plugin_root).unwrap();
    std::fs::write(
        plugin_root.join("mcp_config.json"),
        serde_json::to_string_pretty(&json!({
            "mcpServers": { "quantummath-fast": { "command": bin, "args": ["--fast-mcp"] } }
        })).unwrap(),
    ).unwrap();
    let mut child = Command::new(bin)
        .args([
            "--fast-mcp",
            &format!("--plugin-root={}", plugin_root.display()),
            &format!("--data-dir={}", data_dir.display()),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn quantummath-mcp --fast-mcp");

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);

    fn send(stdin: &mut std::process::ChildStdin, reader: &mut BufReader<std::process::ChildStdout>, msg: Value) -> Value {
        writeln!(stdin, "{}", msg).unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect("valid json-rpc response")
    }

    let init = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1.0" } }
    }));
    assert_eq!(init["result"]["serverInfo"]["name"], "quantummath-fast");

    let tools = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }));
    let tool_arr = tools["result"]["tools"].as_array().unwrap();
    let model_names: Vec<&str> = tool_arr
        .iter()
        .filter(|t| t["_meta"]["ui"]["visibility"].as_array().is_none_or(|v| v.iter().any(|x| x == "model")))
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(model_names, vec!["qm_eval", "qm_batch", "qm_call", "qm_status", "qm_config"]);
    let app_only_names: Vec<&str> = tool_arr
        .iter()
        .filter(|t| t["_meta"]["ui"]["visibility"].as_array().is_some_and(|v| !v.iter().any(|x| x == "model")))
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(app_only_names, vec!["qm_app_get_config", "qm_app_save_config", "qm_app_action"]);

    // Verify MCP App config resource + live persistence
    let res = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 7, "method": "resources/list", "params": {} }));
    assert_eq!(res["result"]["resources"].as_array().unwrap().len(), 9);
    let ui_read = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 8,
        "method": "resources/read",
        "params": { "uri": "ui://quantummath/config.html" }
    }));
    assert_eq!(ui_read["result"]["contents"][0]["mimeType"], "text/html;profile=mcp-app");
    assert!(ui_read["result"]["contents"][0]["text"].as_str().unwrap().contains("<!DOCTYPE html>"));

    let bad_save = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 91,
        "method": "tools/call",
        "params": {
            "name": "qm_app_save_config",
            "arguments": { "config": { "binary_path": "Z:\\__nonexistent__\\quantummath-mcp.exe" } }
        }
    }));
    assert_eq!(bad_save["result"]["isError"], true);

    let cfg_save = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 9,
        "method": "tools/call",
        "params": {
            "name": "qm_app_save_config",
            "arguments": {
                "config": {
                    "binary_path": bin,
                    "data_dir": new_data_dir.display().to_string(),
                    "plot_output_dir": plot_dir.display().to_string(),
                    "default_timeout_ms": 14000,
                    "cache_max_entries": 128
                }
            }
        }
    }));
    assert_eq!(cfg_save["result"]["structuredContent"]["persisted"], true);
    assert_eq!(cfg_save["result"]["structuredContent"]["mcp_config_updated"], true);
    assert_eq!(cfg_save["result"]["structuredContent"]["config"]["default_timeout_ms"], 14000);
    assert!(new_data_dir.join("fast_config.json").is_file());
    let synced_mcp: Value = serde_json::from_str(&std::fs::read_to_string(plugin_root.join("mcp_config.json")).unwrap()).unwrap();
    assert_eq!(synced_mcp["mcpServers"]["quantummath-fast"]["command"], bin);
    assert_eq!(synced_mcp["mcpServers"]["quantummath-fast"]["env"]["QMATH_PLOT_DIR"], plot_dir.display().to_string());

    let browse = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 92,
        "method": "tools/call",
        "params": { "name": "qm_app_action", "arguments": { "action": "browse_fs", "path": "", "kind": "dir" } }
    }));
    assert_eq!(browse["result"]["isError"], false);
    assert!(!browse["result"]["structuredContent"]["action_result"]["entries"].as_array().unwrap().is_empty());

    let cfg_open = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 10,
        "method": "tools/call",
        "params": { "name": "qm_config", "arguments": {} }
    }));
    assert_eq!(cfg_open["result"]["structuredContent"]["config"]["cache_max_entries"], 128);

    // Miss then cache hit strips stale session_ref
    let r1_rpc = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": "qm_eval", "arguments": { "expression": "Integrate[Sin[x]^2, {x, 0, Pi}]" } }
    }));
    let r1: Value = serde_json::from_str(r1_rpc["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(r1["ok"], true);
    assert_eq!(r1["cached"], false);
    assert_eq!(r1["exact"], "pi/2");

    let r2_rpc = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": { "name": "qm_eval", "arguments": { "expression": "Integrate[Sin[x]^2, {x, 0, Pi}]" } }
    }));
    let r2: Value = serde_json::from_str(r2_rpc["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(r2["ok"], true);
    assert_eq!(r2["cached"], true);
    assert!(r2.get("session_ref").is_none(), "cache hit must strip session_ref: {r2}");

    // Parallel batch with Sin[x]/x
    let batch_rpc = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": {
            "name": "qm_batch",
            "arguments": {
                "mode": "parallel",
                "calls": [
                    { "id": "lim", "tool": "calculus_limits_series", "operation": "limit", "args": { "expression": "Sin[x]/x", "variable": "x", "point": 0 } },
                    { "id": "bv64", "tool": "formal_verify", "operation": "smt_bv", "args": { "bit_width": 64, "theorem": "x * y == y * x" } }
                ]
            }
        }
    }));
    let batch: Value = serde_json::from_str(batch_rpc["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(batch["ok"], true, "{batch}");
    assert_eq!(batch["results"][0]["data"]["exact"], "1");
    assert_eq!(batch["results"][1]["data"]["result"]["status"], "PROVED");

    // Status
    let st_rpc = send(&mut stdin, &mut reader, json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "tools/call",
        "params": { "name": "qm_status", "arguments": {} }
    }));
    let st: Value = serde_json::from_str(st_rpc["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(st["stats"]["toolCount"], 40);
    assert_eq!(st["stats"]["mode"], "native_rust_fast_mcp");

    drop(stdin);
    let status = child.wait().expect("wait --fast-mcp");
    let _ = std::fs::remove_dir_all(&data_dir);
    let _ = std::fs::remove_dir_all(&new_data_dir);
    let _ = std::fs::remove_dir_all(&plot_dir);
    let _ = std::fs::remove_dir_all(&plugin_root);
    assert!(status.success(), "expected clean exit 0, got {status}");
}
