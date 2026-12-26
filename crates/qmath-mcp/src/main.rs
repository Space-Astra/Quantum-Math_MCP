//! QuantumMath-MCP Native Rust Server Binary (`quantummath-mcp`).
//!
//! Speaks Model Context Protocol (JSON-RPC 2.0) over `stdio` (default), optional Streamable HTTP
//! (`--http 127.0.0.1:8765`), AND provides direct CLI evaluation (`--eval "..."`, `--list-tools`).

mod prompts;
mod resources;
mod tools;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use qmath_kernel::{KERNEL_VERSION, QuantumMathKernel};
use serde_json::{Value, json};

const SUPPORTED_PROTOCOL_VERSION: &str = "2024-11-05";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kernel = Arc::new(QuantumMathKernel::new());

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("quantummath-mcp {KERNEL_VERSION} (Pure-Rust Math Kernel)");
        return;
    }

    if args.iter().any(|a| a == "--list-tools") {
        let list = tools::list_tools_json();
        println!("{}", serde_json::to_string_pretty(&list).unwrap_or_default());
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--eval" || a == "-e") {
        let expr = args.get(pos + 1).map(String::as_str).unwrap_or("");
        let resp = kernel.dispatch("wolfram_eval", &json!({ "expression": expr, "include_pods": true }));
        println!("{}", serde_json::to_string_pretty(&resp.to_mcp_text_json()).unwrap_or_default());
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--http") {
        let addr = args.get(pos + 1).map(String::as_str).unwrap_or("127.0.0.1:8765");
        run_http_server(kernel, addr);
        return;
    }

    // Default: MCP JSON-RPC 2.0 over stdio
    run_stdio_server(kernel);
}

fn handle_jsonrpc(kernel: &QuantumMathKernel, req: &Value) -> Option<Value> {
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let id = req.get("id").cloned();

    // JSON-RPC notifications have no `id` and expect no response
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id = id.unwrap();
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    let resp = match method {
        "initialize" => {
            let client_ver = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(SUPPORTED_PROTOCOL_VERSION);
            let negotiated = if client_ver == "2025-03-26" || client_ver == "2024-11-05" {
                client_ver
            } else {
                SUPPORTED_PROTOCOL_VERSION
            };
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false },
                        "prompts": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "QuantumMath-MCP",
                        "version": KERNEL_VERSION
                    },
                    "instructions": "QuantumMath-MCP is a Pure-Rust Wolfram-inspired mathematical computation kernel. Prefer `wolfram_eval` for Wolfram Language / LaTeX / quick multi-Pod evaluation, `session_manage` for persistent Mathematica-style variables & functions, domain tools for specialized linear algebra/optimization/statistics/quantum/plotting tasks, and `logic_theorem_prover` to verify algebraic identities and derivation steps."
                }
            })
        }
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tools::list_tools_json() }
        }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let tool_args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            // Catch panics defensively so a single exotic input can never crash the MCP server
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                kernel.dispatch(name, &tool_args)
            }));
            match result {
                Ok(kresp) => {
                    let is_err = !kresp.ok;
                    let text_payload = serde_json::to_string_pretty(&kresp.to_mcp_text_json())
                        .unwrap_or_else(|_| "{\"ok\":false}".into());
                    let mut content = vec![json!({
                        "type": "text",
                        "text": text_payload
                    })];
                    if let Some(b64) = kresp.image_png_base64 {
                        content.push(json!({
                            "type": "image",
                            "data": b64,
                            "mimeType": "image/png"
                        }));
                    }
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": content,
                            "isError": is_err
                        }
                    })
                }
                Err(_) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": "{\"ok\":false,\"error\":\"Internal kernel panic caught safely.\"}"
                        }],
                        "isError": true
                    }
                }),
            }
        }
        "resources/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "resources": resources::list_resources_json() }
        }),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            match resources::read_resource(kernel, uri) {
                Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": msg }
                }),
            }
        }
        "prompts/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "prompts": prompts::list_prompts_json() }
        }),
        "prompts/get" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let pargs = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match prompts::get_prompt(name, &pargs) {
                Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": msg }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: '{method}'") }
        }),
    };
    Some(resp)
}

fn run_stdio_server(kernel: Arc<QuantumMathKernel>) {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let reader = BufReader::new(stdin.lock());

    for line in reader.lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => {
                if let Some(resp) = handle_jsonrpc(&kernel, &req)
                    && let Ok(serialized) = serde_json::to_string(&resp)
                {
                    let _ = writeln!(out, "{serialized}");
                    let _ = out.flush();
                }
            }
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("JSON parse error: {e}") }
                });
                let _ = writeln!(out, "{err}");
                let _ = out.flush();
            }
        }
    }
}

/// Lightweight zero-dependency Streamable HTTP JSON-RPC MCP endpoint (`POST /mcp`, `GET /health`).
fn run_http_server(kernel: Arc<QuantumMathKernel>, addr: &str) {
    let listener = match TcpListener::bind(addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Failed to bind HTTP MCP server at {addr}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("QuantumMath-MCP (Rust Kernel v{KERNEL_VERSION}) listening on http://{addr}/mcp");

    for stream in listener.incoming().flatten() {
        let k = Arc::clone(&kernel);
        std::thread::spawn(move || {
            let mut stream = stream;
            let mut buf = [0u8; 65536];
            let Ok(n) = stream.read(&mut buf) else { return };
            let req_str = String::from_utf8_lossy(&buf[..n]);
            let first_line = req_str.lines().next().unwrap_or("");
            if first_line.starts_with("GET /health") {
                let body = json!({"status": "ok", "server": "QuantumMath-MCP", "version": KERNEL_VERSION}).to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                return;
            }
            if let Some((_, body_part)) = req_str.split_once("\r\n\r\n") {
                let body_trimmed = body_part.trim();
                let reply = match serde_json::from_str::<Value>(body_trimmed) {
                    Ok(req_json) => handle_jsonrpc(&k, &req_json)
                        .unwrap_or_else(|| json!({"jsonrpc": "2.0", "result": "accepted"}))
                        .to_string(),
                    Err(e) => json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}}).to_string(),
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\n\r\n{}",
                    reply.len(),
                    reply
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
    }
}
