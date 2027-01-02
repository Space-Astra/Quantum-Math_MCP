//! QuantumMath-MCP Native Rust Server Binary (`quantummath-mcp`).
//!
//! Speaks Model Context Protocol (JSON-RPC 2.0) over `stdio` (default), optional Streamable HTTP
//! (`--http 127.0.0.1:8765`), AND provides direct CLI evaluation (`--eval "..."`, `--list-tools`).

mod fast_mcp;
mod prompts;
mod resources;
mod tools;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use qmath_kernel::{KERNEL_VERSION, QuantumMathKernel};
use serde_json::{Value, json};

const SUPPORTED_PROTOCOL_VERSION: &str = "2024-11-05";
const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 4 * 1024 * 1024;

fn print_help() {
    println!(
        "quantummath-mcp {KERNEL_VERSION} — Pure-Rust Wolfram-Inspired Math Kernel & MCP Server

USAGE:
    quantummath-mcp [OPTIONS]

OPTIONS:
    (no args)               Start full 40-tool MCP JSON-RPC 2.0 server over stdio
    --fast-mcp              Start compact 4-tool plugin MCP server over stdio (LRU cache + batching + UI config app)
    --plugin-root <DIR>     Plugin root directory containing `mcp_config.json` (synced on path saves)
    --data-dir <DIR>        Persistent directory for fast-mcp config (`fast_config.json`)
    --http [ADDR]           Start HTTP JSON-RPC server (default: 127.0.0.1:8765)
    --eval, -e <EXPR>       Evaluate a Wolfram/LaTeX/math expression and print JSON Pods
    --list-tools            Print all MCP tool schemas as JSON
    --version, -V           Print version information
    --help, -h              Print this help message"
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return;
    }

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("quantummath-mcp {KERNEL_VERSION} (Pure-Rust Math Kernel)");
        return;
    }

    if args.iter().any(|a| a == "--list-tools") {
        let list = tools::list_tools_json();
        println!("{}", serde_json::to_string_pretty(&list).unwrap_or_default());
        return;
    }

    let kernel = Arc::new(QuantumMathKernel::new());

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

    if args.iter().any(|a| a == "--fast-mcp") {
        let workers = resolve_worker_count();
        let data_dir = parse_data_dir(&args);
        let plugin_root = parse_plugin_root(&args);
        let state = Arc::new(fast_mcp::FastMcpState::new(kernel, workers, data_dir, plugin_root));
        fast_mcp::run_fast_stdio_server(state);
        return;
    }

    // Default: MCP JSON-RPC 2.0 over stdio
    run_stdio_server(kernel);
}

fn parse_data_dir(args: &[String]) -> Option<std::path::PathBuf> {
    for (i, arg) in args.iter().enumerate() {
        if let Some(val) = arg.strip_prefix("--data-dir=") {
            let trimmed = val.trim();
            if !trimmed.is_empty() && !trimmed.contains("${PLUGIN_DATA}") {
                return Some(std::path::PathBuf::from(trimmed));
            }
        } else if arg == "--data-dir"
            && let Some(val) = args.get(i + 1)
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() && !trimmed.contains("${PLUGIN_DATA}") {
                return Some(std::path::PathBuf::from(trimmed));
            }
        }
    }
    std::env::var("QMATH_DATA_DIR")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.contains("${PLUGIN_DATA}"))
        .map(std::path::PathBuf::from)
}

fn parse_plugin_root(args: &[String]) -> Option<std::path::PathBuf> {
    for (i, arg) in args.iter().enumerate() {
        if let Some(val) = arg.strip_prefix("--plugin-root=") {
            let trimmed = val.trim();
            if !trimmed.is_empty() && !trimmed.contains("${PLUGIN_ROOT}") {
                return Some(std::path::PathBuf::from(trimmed));
            }
        } else if arg == "--plugin-root"
            && let Some(val) = args.get(i + 1)
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() && !trimmed.contains("${PLUGIN_ROOT}") {
                return Some(std::path::PathBuf::from(trimmed));
            }
        }
    }
    if let Some(env_root) = std::env::var("QMATH_PLUGIN_ROOT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.contains("${PLUGIN_ROOT}"))
    {
        return Some(std::path::PathBuf::from(env_root));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    if let Some(h) = home {
        let cand = std::path::PathBuf::from(h)
            .join(".gemini")
            .join("config")
            .join("plugins")
            .join("quantummath-fast");
        if cand.join("mcp_config.json").is_file() {
            return Some(cand);
        }
    }
    None
}

fn resolve_worker_count() -> usize {
    if let Ok(s) = std::env::var("QMATH_WORKERS")
        && let Ok(n) = s.parse::<usize>()
    {
        return n.clamp(1, 16);
    }
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 6)
}

fn handle_jsonrpc_payload(kernel: &QuantumMathKernel, payload: &Value) -> Option<Value> {
    match payload {
        Value::Array(items) => {
            if items.is_empty() {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32600, "message": "Invalid Request: empty batch array" }
                }));
            }
            let responses: Vec<Value> = items
                .iter()
                .filter_map(|item| handle_jsonrpc(kernel, item))
                .collect();
            if responses.is_empty() {
                None
            } else {
                Some(Value::Array(responses))
            }
        }
        other => handle_jsonrpc(kernel, other),
    }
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
            let negotiated = match client_ver {
                "2025-06-18" | "2025-03-26" | "2024-11-05" => client_ver,
                _ => SUPPORTED_PROTOCOL_VERSION,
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
                    "instructions": "QuantumMath-MCP is a Pure-Rust Wolfram-inspired mathematical computation kernel (40 MCP tools). Prefer `wolfram_eval` for Wolfram Language / LaTeX / quick multi-Pod evaluation, `session_manage` for persistent Mathematica-style variables & functions, domain tools for specialized linear algebra/optimization/statistics/quantum/plotting tasks, `logic_theorem_prover` & `math_verify` to verify algebraic identities, integrals, ODEs, eigenpairs and derivation steps, `formal_verify` for exact SMT (QF_LRA/QF_LIA/QF_BV/QF_EUF), Sturm/SOS inequalities, induction, Hoare WP, and CTL model checking, `lean_prove` for Lean 4 dependent type checking (37 tactics + Lake/Mathlib bridge), AI engines (`deep_learning_math`, `rl_control_ai`, `bayesian_causal_ai`, `nn_verify`), expanded math tools (`abstract_algebra`, `tensor_diffgeom`, `game_information`, `signal_control`, `pde_dynamical`), and cross-domain engines (`financial_actuarial`, `crypto_lattice`, `stochastic_processes`, `ml_math`, `operations_research`, `computational_geometry`, `physics_engineering`, `bio_chem_math`)."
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
        "resources/templates/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "resourceTemplates": resources::list_resource_templates_json() }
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

fn write_stdio_json(stdout: &Arc<Mutex<io::Stdout>>, value: &Value) {
    if let Ok(serialized) = serde_json::to_string(value)
        && let Ok(mut out) = stdout.lock()
    {
        let _ = writeln!(out, "{serialized}");
        let _ = out.flush();
    }
}

fn run_stdio_server(kernel: Arc<QuantumMathKernel>) {
    let worker_count = resolve_worker_count();

    let stdout = Arc::new(Mutex::new(io::stdout()));
    let (tx, rx) = mpsc::channel::<Value>();
    let rx = Arc::new(Mutex::new(rx));

    let mut workers = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let k = Arc::clone(&kernel);
        let out = Arc::clone(&stdout);
        let rx_clone = Arc::clone(&rx);
        workers.push(std::thread::spawn(move || {
            loop {
                let job = {
                    let guard = match rx_clone.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    guard.recv()
                };
                match job {
                    Ok(req) => {
                        if let Some(resp) = handle_jsonrpc_payload(&k, &req) {
                            write_stdio_json(&out, &resp);
                        }
                    }
                    Err(_) => break,
                }
            }
        }));
    }

    let stdin = io::stdin();
    let reader = BufReader::new(stdin.lock());

    for line in reader.lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => {
                // Dispatch `tools/call` and batch arrays to the worker pool so heavy calls never
                // head-of-line block `ping`, `tools/list`, `resources/*`, or `initialize`.
                let is_tool_call = req
                    .get("method")
                    .and_then(Value::as_str)
                    .is_some_and(|m| m == "tools/call");
                if req.is_array() || is_tool_call {
                    if tx.send(req).is_err() {
                        break;
                    }
                } else if let Some(resp) = handle_jsonrpc_payload(&kernel, &req) {
                    write_stdio_json(&stdout, &resp);
                }
            }
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("JSON parse error: {e}") }
                });
                write_stdio_json(&stdout, &err);
            }
        }
    }

    drop(tx);
    for w in workers {
        let _ = w.join();
    }
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: Option<&str>,
    body: &[u8],
) {
    let mut header = format!(
        "HTTP/1.1 {status}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Accept, Mcp-Session-Id\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n",
        body.len()
    );
    if let Some(ct) = content_type {
        header.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    header.push_str("\r\n");
    let _ = stream.write_all(header.as_bytes());
    if !body.is_empty() {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

fn handle_http_connection(kernel: &QuantumMathKernel, stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut reader = match stream.try_clone() {
        Ok(cloned) => BufReader::new(cloned),
        Err(_) => return,
    };
    let mut writer = stream;

    // 1. Read request line
    let mut req_line = String::new();
    match reader.read_line(&mut req_line) {
        Ok(0) | Err(_) => return,
        Ok(_) => {}
    }
    let mut header_bytes = req_line.len();
    if header_bytes > MAX_HTTP_HEADER_BYTES {
        write_http_response(&mut writer, "431 Request Header Fields Too Large", Some("text/plain"), b"Header too large");
        return;
    }

    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() < 2 {
        write_http_response(&mut writer, "400 Bad Request", Some("text/plain"), b"Malformed request line");
        return;
    }
    let method = parts[0];
    let raw_target = parts[1];
    let path = raw_target.split('?').next().unwrap_or(raw_target);

    // 2. Read headers until blank line
    let mut content_length: usize = 0;
    let mut has_content_length = false;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                header_bytes += n;
                if header_bytes > MAX_HTTP_HEADER_BYTES {
                    write_http_response(&mut writer, "431 Request Header Fields Too Large", Some("text/plain"), b"Headers too large");
                    return;
                }
            }
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, val)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            match val.trim().parse::<usize>() {
                Ok(len) => {
                    content_length = len;
                    has_content_length = true;
                }
                Err(_) => {
                    write_http_response(&mut writer, "400 Bad Request", Some("text/plain"), b"Invalid Content-Length");
                    return;
                }
            }
        }
    }

    // 3. Route request
    if method == "OPTIONS" {
        write_http_response(&mut writer, "204 No Content", None, b"");
        return;
    }

    if path == "/health" {
        if method != "GET" {
            write_http_response(&mut writer, "405 Method Not Allowed", Some("text/plain"), b"Method Not Allowed");
            return;
        }
        let body = json!({"status": "ok", "server": "QuantumMath-MCP", "version": KERNEL_VERSION}).to_string();
        write_http_response(&mut writer, "200 OK", Some("application/json"), body.as_bytes());
        return;
    }

    if path != "/mcp" && path != "/" {
        write_http_response(&mut writer, "404 Not Found", Some("text/plain"), b"Not Found");
        return;
    }

    if method != "POST" {
        write_http_response(&mut writer, "405 Method Not Allowed", Some("text/plain"), b"Method Not Allowed");
        return;
    }

    if content_length > MAX_HTTP_BODY_BYTES {
        write_http_response(&mut writer, "413 Payload Too Large", Some("text/plain"), b"Payload Too Large");
        return;
    }

    if !has_content_length {
        write_http_response(&mut writer, "411 Length Required", Some("text/plain"), b"Content-Length required");
        return;
    }

    let mut body_buf = vec![0u8; content_length];
    if reader.read_exact(&mut body_buf).is_err() {
        write_http_response(&mut writer, "400 Bad Request", Some("text/plain"), b"Incomplete request body");
        return;
    }

    match serde_json::from_slice::<Value>(&body_buf) {
        Ok(req_json) => match handle_jsonrpc_payload(kernel, &req_json) {
            Some(reply) => {
                let bytes = reply.to_string();
                write_http_response(&mut writer, "200 OK", Some("application/json"), bytes.as_bytes());
            }
            None => {
                write_http_response(&mut writer, "202 Accepted", None, b"");
            }
        },
        Err(e) => {
            let err = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("JSON parse error: {e}")}}).to_string();
            write_http_response(&mut writer, "200 OK", Some("application/json"), err.as_bytes());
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
        std::thread::spawn(move || handle_http_connection(&k, stream));
    }
}
