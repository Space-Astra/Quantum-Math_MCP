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

    // 2. List tools -> verify all 22 tools registered (including formal_verify & lean_prove!)
    let tools = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }));
    let tool_arr = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tool_arr.len(), 22);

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
    assert_eq!(res_list["result"]["resources"].as_array().unwrap().len(), 5);

    let res_read = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 6, "method": "resources/read", "params": { "uri": "qmath://guide/wolfram-syntax" } }));
    assert!(res_read["result"]["contents"][0]["text"].as_str().unwrap().contains("Integrate"));

    let p_list = send(&mut stdin, &mut reader, json!({ "jsonrpc": "2.0", "id": 7, "method": "prompts/list" }));
    assert_eq!(p_list["result"]["prompts"].as_array().unwrap().len(), 5);

    drop(stdin);
    let _ = child.wait();
}
