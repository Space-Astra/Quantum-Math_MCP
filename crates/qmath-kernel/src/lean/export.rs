//! Clean Lean 4 (`.lean`) Source Exporter, Lake/Mathlib Project Bridge & External Verifier.
//!
//! Pure-Rust (std-only, zero new crates):
//! - Auto-discovers `lean`, `lake`, and `elan` via `QMATH_LEAN_BIN`/`QMATH_LAKE_BIN`/`QMATH_ELAN_BIN`,
//!   `PATH`, and standard `elan` home (`%USERPROFILE%\.elan\bin` or `~/.elan/bin`).
//! - Detects Lake/Mathlib projects (`lakefile.toml` / `lakefile.lean` / `lean-toolchain` / `mathlib`).
//! - Runs `lake env lean` (inside Lake/Mathlib workspaces), `lake build <target>`, or `lean --stdin` / `lean <file>`
//!   with deadlock-free stdout/stderr draining, wall-clock `timeout_ms`, and child kill on timeout.
//! - Parses Lean 4 diagnostics into structured `{ file, line, col, severity, message }` entries (Windows-path safe).
//! - Exports authentic Lean 4 / Mathlib proof scripts and scaffolds complete Lake projects (`export_lake_project`).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use serde_json::{Value, json};

use crate::lean::tactics::ProofState;
use crate::safety::{MathError, MathResult};

const DEFAULT_LEAN_TOOLCHAIN: &str = "leanprover/lean4:v4.14.0";
const DEFAULT_MATHLIB_REV: &str = "v4.14.0";
const DEFAULT_TIMEOUT_MS: u64 = 15_000;

/// Runtime overrides for Lean 4 toolchain discovery (configurable live from MCP config UI, zero `unsafe`).
#[derive(Debug, Clone, Default)]
pub struct LeanRuntimeOverrides {
    pub lean_bin: Option<String>,
    pub lake_bin: Option<String>,
    pub elan_bin: Option<String>,
    pub default_project_dir: Option<String>,
}

fn lean_overrides_cell() -> &'static RwLock<LeanRuntimeOverrides> {
    static CELL: OnceLock<RwLock<LeanRuntimeOverrides>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(LeanRuntimeOverrides::default()))
}

fn clean_opt(opt: Option<String>) -> Option<String> {
    opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Update process-wide Lean 4 binary/project runtime overrides safely.
pub fn set_lean_runtime_overrides(overrides: LeanRuntimeOverrides) {
    let mut guard = lean_overrides_cell().write();
    *guard = LeanRuntimeOverrides {
        lean_bin: clean_opt(overrides.lean_bin),
        lake_bin: clean_opt(overrides.lake_bin),
        elan_bin: clean_opt(overrides.elan_bin),
        default_project_dir: clean_opt(overrides.default_project_dir),
    };
}

/// Read current Lean 4 runtime overrides.
pub fn get_lean_runtime_overrides() -> LeanRuntimeOverrides {
    lean_overrides_cell().read().clone()
}

/// Options for invoking an external Lean 4 / Lake toolchain.
#[derive(Debug, Clone, Default)]
pub struct ExternalLeanOpts<'a> {
    pub code: Option<&'a str>,
    pub file_path: Option<&'a str>,
    pub project_dir: Option<&'a str>,
    pub timeout_ms: u64,
    pub lake_build_target: Option<&'a str>,
}

fn install_guide() -> Value {
    json!({
        "windows_winget": "winget install --id Leanprover.elan",
        "windows_url": "https://elan.lean-lang.org",
        "unix": "curl https://elan.lean-lang.org/elan-init.sh -sSf | sh",
        "env_overrides": ["QMATH_LEAN_BIN", "QMATH_LAKE_BIN", "QMATH_ELAN_BIN", "ELAN_HOME"],
        "notes": "After installing elan, `lean_status`, `run_external_lean`, `check_lean_file`, and `verify_with_lean4` automatically discover `~/.elan/bin` (even without restarting the host shell) and run `lake env lean` inside Lake/Mathlib projects."
    })
}

fn candidate_bin_names(name: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![format!("{name}.exe"), name.to_string()]
    } else {
        vec![name.to_string()]
    }
}

fn elan_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(eh) = std::env::var_os("ELAN_HOME") {
        dirs.push(PathBuf::from(eh).join("bin"));
    }
    if let Some(up) = std::env::var_os("USERPROFILE") {
        dirs.push(PathBuf::from(up).join(".elan").join("bin"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".elan").join("bin"));
    }
    dirs
}

/// Locate a Lean toolchain binary via runtime override, explicit env override, `PATH`, or standard `elan` bin dirs.
pub fn find_binary(env_var: &str, name: &str) -> Option<PathBuf> {
    let ov = get_lean_runtime_overrides();
    let runtime_path = match env_var {
        "QMATH_LEAN_BIN" => ov.lean_bin,
        "QMATH_LAKE_BIN" => ov.lake_bin,
        "QMATH_ELAN_BIN" => ov.elan_bin,
        _ => None,
    };
    if let Some(rp) = runtime_path {
        let p = PathBuf::from(rp);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(val) = std::env::var_os(env_var) {
        let p = PathBuf::from(val);
        if p.is_file() {
            return Some(p);
        }
    }
    let names = candidate_bin_names(name);
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for nm in &names {
                let cand = dir.join(nm);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    for dir in elan_bin_dirs() {
        for nm in &names {
            let cand = dir.join(nm);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn run_command_bounded(
    mut cmd: Command,
    stdin_data: Option<&[u8]>,
    timeout_ms: u64,
) -> std::io::Result<(Option<i32>, bool, String, String, f64)> {
    let t0 = Instant::now();
    cmd.stdin(if stdin_data.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn()?;
    if let Some(bytes) = stdin_data
        && let Some(mut stdin) = child.stdin.take()
    {
        let _ = stdin.write_all(bytes);
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let out_handle = thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = stdout_pipe {
            let _ = r.read_to_string(&mut s);
        }
        s
    });
    let err_handle = thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = stderr_pipe {
            let _ = r.read_to_string(&mut s);
        }
        s
    });

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut timed_out = false;
    let exit_code = loop {
        match child.try_wait()? {
            Some(status) => break status.code(),
            None => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let status = child.wait().ok();
                    break status.and_then(|s| s.code());
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    let elapsed_ms = (t0.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
    Ok((exit_code, timed_out, stdout, stderr, elapsed_ms))
}

fn probe_output(bin: &Path, args: &[&str], timeout_ms: u64) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    let (code, timed_out, stdout, stderr, _) = run_command_bounded(cmd, None, timeout_ms).ok()?;
    if timed_out || code != Some(0) {
        return None;
    }
    let text = if stdout.trim().is_empty() { stderr } else { stdout };
    let trimmed = text.trim();
    if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
}

/// Walk up to 12 ancestor directories from `start` to locate a Lake project root.
pub fn find_ancestor_lake_root(start: &Path) -> Option<PathBuf> {
    let origin = if start.is_dir() {
        start
    } else {
        start.parent()?
    };
    for anc in origin.ancestors().take(12) {
        if anc.join("lakefile.toml").is_file() || anc.join("lakefile.lean").is_file() {
            return Some(anc.to_path_buf());
        }
    }
    None
}

fn inspect_lake_project(dir: &Path) -> Value {
    let exists = dir.exists();
    let lakefile = if dir.join("lakefile.toml").is_file() {
        Some("lakefile.toml")
    } else if dir.join("lakefile.lean").is_file() {
        Some("lakefile.lean")
    } else {
        None
    };
    let lean_toolchain = std::fs::read_to_string(dir.join("lean-toolchain"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mathlib_present = dir.join(".lake").join("packages").join("mathlib").is_dir()
        || dir.join("lake-packages").join("mathlib").is_dir();

    json!({
        "path": dir.display().to_string(),
        "exists": exists,
        "is_lake_project": lakefile.is_some(),
        "lakefile": lakefile,
        "lean_toolchain": lean_toolchain,
        "mathlib_present": mathlib_present,
    })
}

/// Probe installed `lean`, `lake`, `elan` binaries, versions, toolchains, and optional Lake project directory.
pub fn detect_lean_toolchain(project_dir: Option<&str>) -> Value {
    let lean_bin = find_binary("QMATH_LEAN_BIN", "lean");
    let lake_bin = find_binary("QMATH_LAKE_BIN", "lake");
    let elan_bin = find_binary("QMATH_ELAN_BIN", "elan");

    let lean_version = lean_bin.as_deref().and_then(|p| probe_output(p, &["--version"], 2500));
    let lake_version = lake_bin.as_deref().and_then(|p| probe_output(p, &["--version"], 2500));
    let elan_version = elan_bin.as_deref().and_then(|p| probe_output(p, &["--version"], 2500));
    let toolchains: Vec<String> = elan_bin
        .as_deref()
        .and_then(|p| probe_output(p, &["toolchain", "list"], 2500))
        .map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
        .unwrap_or_default();

    let default_proj = get_lean_runtime_overrides().default_project_dir;
    let effective_dir = project_dir
        .filter(|s| !s.trim().is_empty())
        .or(default_proj.as_deref());
    let project = effective_dir.map(|d| inspect_lake_project(Path::new(d)));

    json!({
        "lean_available": lean_bin.is_some(),
        "lake_available": lake_bin.is_some(),
        "elan_available": elan_bin.is_some(),
        "lean_path": lean_bin.map(|p| p.display().to_string()),
        "lake_path": lake_bin.map(|p| p.display().to_string()),
        "elan_path": elan_bin.map(|p| p.display().to_string()),
        "lean_version": lean_version,
        "lake_version": lake_version,
        "elan_version": elan_version,
        "toolchains": toolchains,
        "project": project,
        "install_guide": install_guide(),
    })
}

fn parse_diag_header(line: &str) -> Option<(String, u64, u64, &'static str, String)> {
    let markers = [
        (": error: ", "error"),
        (": warning: ", "warning"),
        (": information: ", "info"),
        (": info: ", "info"),
    ];
    let mut best: Option<(usize, &str, &'static str)> = None;
    for (pat, sev) in markers {
        if let Some(pos) = line.find(pat)
            && best.is_none_or(|(bp, _, _)| pos < bp)
        {
            best = Some((pos, pat, sev));
        }
    }
    let (pos, pat, severity) = best?;
    let loc = &line[..pos];
    let msg = line[pos + pat.len()..].to_string();

    // Parse `<file>:<line>:<col>` from the right so Windows drive colons (`F:\...`) work cleanly!
    let (rest, col_s) = loc.rsplit_once(':')?;
    let col = col_s.trim().parse::<u64>().ok()?;
    let (file, line_s) = rest.rsplit_once(':')?;
    let line_no = line_s.trim().parse::<u64>().ok()?;
    if file.is_empty() {
        return None;
    }
    Some((file.to_string(), line_no, col, severity, msg))
}

/// Parse Lean 4 compiler stdout/stderr into structured diagnostics `{ file, line, col, severity, message }`.
pub fn parse_lean_diagnostics(output: &str) -> Vec<Value> {
    struct Diag {
        file: String,
        line: u64,
        col: u64,
        severity: &'static str,
        message: String,
    }
    let mut diags: Vec<Diag> = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some((file, ln, col, sev, msg)) = parse_diag_header(line) {
            diags.push(Diag { file, line: ln, col, severity: sev, message: msg });
        } else if let Some(last) = diags.last_mut() {
            if !last.message.is_empty() {
                last.message.push('\n');
            }
            last.message.push_str(line);
        }
    }
    diags
        .into_iter()
        .map(|d| {
            json!({
                "file": d.file,
                "line": d.line,
                "col": d.col,
                "severity": d.severity,
                "message": d.message.trim_end(),
            })
        })
        .collect()
}

/// Export a completed (or in-progress) QuantumMath interactive proof state as valid Lean 4 / Mathlib source code.
pub fn export_proof_state_to_lean4(state: &ProofState) -> String {
    let mut out = String::new();
    let goal_str = state.original_goal.pretty();
    let params_str: String = state
        .params
        .iter()
        .map(|(n, ty)| format!("({n} : {})", ty.pretty()))
        .collect::<Vec<_>>()
        .join(" ");

    let uses_real = goal_str.contains("Real")
        || goal_str.contains('ℝ')
        || params_str.contains("Real")
        || params_str.contains('ℝ');
    let uses_mathlib_tactic = state.tactic_log.iter().any(|t| {
        let h = t.split_whitespace().next().unwrap_or("");
        matches!(
            h,
            "ring" | "ring_nf" | "linarith" | "nlinarith" | "positivity" | "tauto" | "use"
                | "norm_num" | "field_simp" | "push_neg" | "by_contra" | "obtain" | "rcases"
                | "aesop" | "auto" | "cc" | "split_ifs"
        )
    });

    out.push_str("-- Generated by QuantumMath-MCP Pure-Rust Lean 4 Kernel\n");
    if uses_real {
        out.push_str("-- Note: uses Real / Mathlib definitions\n");
        out.push_str("import Mathlib\n\n");
    } else if uses_mathlib_tactic {
        out.push_str("-- Note: uses Mathlib tactics (ring / linarith / nlinarith / tauto / use / aesop)\n");
        out.push_str("import Mathlib.Tactic\n\n");
    }

    let header = if state.theorem_name == "_example" {
        if params_str.is_empty() {
            format!("example : {goal_str} := by")
        } else {
            format!("example {params_str} : {goal_str} := by")
        }
    } else if params_str.is_empty() {
        format!("theorem {} : {goal_str} := by", state.theorem_name)
    } else {
        format!("theorem {} {params_str} : {goal_str} := by", state.theorem_name)
    };
    out.push_str(&header);
    out.push('\n');

    if state.tactic_log.is_empty() {
        out.push_str("  sorry\n");
    } else {
        for tac in &state.tactic_log {
            let trimmed = tac.trim();
            if trimmed == "auto" {
                out.push_str("  aesop\n");
            } else if let Some(rest) = trimmed.strip_prefix("calc ") {
                let steps: Vec<&str> = rest.split('|').map(str::trim).filter(|s| !s.is_empty()).collect();
                if let Some((first, tail)) = steps.split_first() {
                    out.push_str(&format!("  calc {first}\n"));
                    for st in tail {
                        out.push_str(&format!("    {st}\n"));
                    }
                } else {
                    out.push_str(&format!("  {trimmed}\n"));
                }
            } else {
                out.push_str(&format!("  {trimmed}\n"));
            }
        }
        if !state.goals.is_empty() {
            out.push_str("  sorry -- remaining unproved goals\n");
        }
    }
    out
}

/// Optional external `lean --stdin` verifier bridge (backwards-compatible wrapper).
pub fn run_external_lean4(code: &str) -> MathResult<Value> {
    run_external_lean4_opts(ExternalLeanOpts {
        code: Some(code),
        timeout_ms: DEFAULT_TIMEOUT_MS,
        ..Default::default()
    })
}

/// Invoke external Lean 4 / Lake (`lake env lean`, `lake build`, or `lean`) with timeout and structured diagnostics.
pub fn run_external_lean4_opts(opts: ExternalLeanOpts<'_>) -> MathResult<Value> {
    let timeout_ms = if opts.timeout_ms == 0 {
        DEFAULT_TIMEOUT_MS
    } else {
        opts.timeout_ms.clamp(500, 120_000)
    };

    if opts.code.is_none() && opts.file_path.is_none() && opts.lake_build_target.is_none() {
        return Err(MathError::Parse(
            "Provide 'code', 'file_path', or 'lake_build_target' for external Lean 4 verification.".into(),
        ));
    }

    if let Some(target) = opts.lake_build_target
        && (target.is_empty()
            || !target.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
    {
        return Err(MathError::Parse(format!(
            "Invalid lake_build_target '{target}'. Allowed characters: ASCII letters, digits, '_', '-', '.'."
        )));
    }

    let lean_bin = find_binary("QMATH_LEAN_BIN", "lean");
    let lake_bin = find_binary("QMATH_LAKE_BIN", "lake");

    let default_proj = get_lean_runtime_overrides().default_project_dir;
    let effective_project: Option<PathBuf> = if let Some(pd) = opts.project_dir.filter(|s| !s.trim().is_empty()) {
        Some(PathBuf::from(pd))
    } else if let Some(fp_root) = opts.file_path.and_then(|fp| find_ancestor_lake_root(Path::new(fp))) {
        Some(fp_root)
    } else {
        default_proj.map(PathBuf::from)
    };
    let is_lake_project = effective_project
        .as_deref()
        .is_some_and(|d| d.join("lakefile.toml").is_file() || d.join("lakefile.lean").is_file());

    let (mut cmd, mode, binary_path, stdin_data): (Command, &'static str, PathBuf, Option<&[u8]>) =
        if let Some(target) = opts.lake_build_target {
            let Some(lb) = lake_bin else {
                return Ok(json!({
                    "external_lean_available": false,
                    "reason": "lake_not_installed",
                    "verified": false,
                    "install_guide": install_guide(),
                    "message": "`lake` binary was not found in PATH or elan home. Install Lean 4 via elan."
                }));
            };
            if !is_lake_project {
                return Err(MathError::Eval(
                    "lake_build_target requires 'project_dir' containing lakefile.toml or lakefile.lean.".into(),
                ));
            }
            let proj = effective_project.as_ref().unwrap();
            let mut c = Command::new(&lb);
            c.arg("build").arg(target).current_dir(proj);
            (c, "lake_build", lb, None)
        } else if is_lake_project && let Some(lb) = lake_bin {
            let proj = effective_project.as_ref().unwrap();
            let mut c = Command::new(&lb);
            c.arg("env").arg("lean").current_dir(proj);
            if let Some(fp) = opts.file_path {
                c.arg(fp);
                (c, "lake_env_lean_file", lb, None)
            } else {
                c.arg("--stdin");
                (c, "lake_env_lean_stdin", lb, opts.code.map(str::as_bytes))
            }
        } else if let Some(ln) = lean_bin {
            let mut c = Command::new(&ln);
            if let Some(proj) = effective_project.as_deref().filter(|d| d.is_dir()) {
                c.current_dir(proj);
            }
            if let Some(fp) = opts.file_path {
                c.arg(fp);
                (c, "lean_file", ln, None)
            } else {
                c.arg("--stdin");
                (c, "lean_stdin", ln, opts.code.map(str::as_bytes))
            }
        } else {
            return Ok(json!({
                "external_lean_available": false,
                "reason": "lean_not_installed",
                "verified": false,
                "install_guide": install_guide(),
                "message": "Official `lean` CLI binary is not installed in PATH or `~/.elan/bin`. Use `check_script` or interactive tactics (`start_proof`/`apply_tactic`) to verify natively inside QuantumMath's built-in Pure-Rust Lean 4 kernel, or install Lean 4 via elan."
            }));
        };

    // Pass timeout hint only via bounded Rust watchdog (portable across all Lean 4 versions).
    let _ = &mut cmd;
    let (exit_code, timed_out, stdout, stderr, elapsed_ms) =
        run_command_bounded(cmd, stdin_data, timeout_ms)
            .map_err(|e| MathError::Eval(format!("Failed running external Lean ({mode}): {e}")))?;

    let mut combined = String::with_capacity(stdout.len() + stderr.len() + 1);
    combined.push_str(&stdout);
    if !stdout.is_empty() && !stderr.is_empty() && !stdout.ends_with('\n') {
        combined.push('\n');
    }
    combined.push_str(&stderr);

    let diagnostics = parse_lean_diagnostics(&combined);
    let error_count = diagnostics.iter().filter(|d| d["severity"] == "error").count();
    let warning_count = diagnostics.iter().filter(|d| d["severity"] == "warning").count();
    let verified = !timed_out && exit_code == Some(0) && error_count == 0;

    Ok(json!({
        "external_lean_available": true,
        "mode": mode,
        "binary": binary_path.display().to_string(),
        "project_dir": effective_project.map(|p| p.display().to_string()),
        "verified": verified,
        "exit_code": exit_code,
        "timed_out": timed_out,
        "timeout_ms": timeout_ms,
        "elapsed_ms": elapsed_ms,
        "error_count": error_count,
        "warning_count": warning_count,
        "diagnostics": diagnostics,
        "stdout": stdout,
        "stderr": stderr,
    }))
}

fn detect_toolchain_string(explicit: Option<&str>) -> String {
    if let Some(v) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        if v.contains(':') || v.contains('/') {
            return v.to_string();
        }
        let ver = v.trim_start_matches('v');
        return format!("leanprover/lean4:v{ver}");
    }
    if let Some(lean_bin) = find_binary("QMATH_LEAN_BIN", "lean")
        && let Some(ver_line) = probe_output(&lean_bin, &["--version"], 2000)
        && let Some(tok) = ver_line.split_whitespace().find(|t| {
            t.starts_with("4.") && t.chars().all(|c| c.is_ascii_digit() || c == '.')
        })
    {
        return format!("leanprover/lean4:v{tok}");
    }
    DEFAULT_LEAN_TOOLCHAIN.to_string()
}

fn code_uses_mathlib(code: &str) -> bool {
    let markers = [
        "import Mathlib", "Real", "ℝ", "ring", "linarith", "nlinarith",
        "positivity", "tauto", "norm_num", "field_simp", "push_neg", "aesop",
    ];
    markers.iter().any(|m| code.contains(m))
}

/// Generate a valid Lean 4 Lake project (`lean-toolchain`, `lakefile.toml`, `<Name>.lean`),
/// optionally writing the files to disk when `output_dir` is explicitly provided.
pub fn scaffold_lake_project(
    project_name: &str,
    code: &str,
    lean_version: Option<&str>,
    use_mathlib: Option<bool>,
    output_dir: Option<&str>,
) -> MathResult<Value> {
    let name = if project_name.trim().is_empty() {
        "QuantumProofs"
    } else {
        project_name.trim()
    };
    let mut chars = name.chars();
    let valid_name = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid_name {
        return Err(MathError::Parse(format!(
            "Invalid project_name '{name}'. Use an identifier matching [A-Za-z][A-Za-z0-9_]*."
        )));
    }

    let mathlib = use_mathlib.unwrap_or_else(|| code_uses_mathlib(code));
    let toolchain = detect_toolchain_string(lean_version);
    let mathlib_rev = toolchain
        .rsplit_once(':')
        .map(|(_, r)| r)
        .filter(|r| r.starts_with("v4."))
        .unwrap_or(DEFAULT_MATHLIB_REV);

    let mut lakefile = format!(
        "name = \"{name}\"\ndefaultTargets = [\"{name}\"]\n\n"
    );
    if mathlib {
        lakefile.push_str(&format!(
            "[[require]]\nname = \"mathlib\"\ngit = \"https://github.com/leanprover-community/mathlib4.git\"\nrev = \"{mathlib_rev}\"\n\n"
        ));
    }
    lakefile.push_str(&format!("[[lean_lib]]\nname = \"{name}\"\n"));

    let lean_file_name = format!("{name}.lean");
    let has_import = code.lines().any(|l| l.trim_start().starts_with("import "));
    let lean_source = if mathlib && !has_import {
        format!("import Mathlib\n\n{}\n", code.trim())
    } else {
        format!("{}\n", code.trim())
    };
    let toolchain_content = format!("{toolchain}\n");

    let mut written_paths: Vec<String> = Vec::new();
    if let Some(dir_s) = output_dir.map(str::trim).filter(|s| !s.is_empty()) {
        let dir = Path::new(dir_s);
        std::fs::create_dir_all(dir)
            .map_err(|e| MathError::Eval(format!("Failed creating output_dir '{dir_s}': {e}")))?;
        let entries = [
            ("lean-toolchain", toolchain_content.as_str()),
            ("lakefile.toml", lakefile.as_str()),
            (lean_file_name.as_str(), lean_source.as_str()),
        ];
        for (fname, content) in entries {
            let full = dir.join(fname);
            std::fs::write(&full, content)
                .map_err(|e| MathError::Eval(format!("Failed writing '{}': {e}", full.display())))?;
            written_paths.push(full.display().to_string());
        }
    }

    Ok(json!({
        "project_name": name,
        "lean_toolchain": toolchain,
        "uses_mathlib": mathlib,
        "files": {
            "lean-toolchain": toolchain_content,
            "lakefile.toml": lakefile,
            lean_file_name: lean_source,
        },
        "written_paths": written_paths,
        "next_steps": if mathlib {
            vec!["lake update", "lake exe cache get", &format!("lake build {name}")].into_iter().map(String::from).collect::<Vec<_>>()
        } else {
            vec![format!("lake build {name}")]
        },
    }))
}
