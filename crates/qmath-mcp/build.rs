//! Embeds `assets/icon.ico` into the Windows `quantummath-mcp.exe` binary when Windows SDK `rc.exe` is available.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon_path = manifest_dir.join("..").join("..").join("assets").join("icon.ico");
    println!("cargo:rerun-if-changed={}", icon_path.display());
    if !icon_path.exists() {
        return;
    }

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=Windows SDK rc.exe not found; skipping exe icon embedding.");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_file = out_dir.join("quantummath_icon.rc");
    let res_file = out_dir.join("quantummath_icon.res");

    let abs_icon = fs::canonicalize(&icon_path).unwrap_or(icon_path);
    let icon_escaped = abs_icon
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "\\\\");
    let rc_content = format!("1 ICON \"{icon_escaped}\"\n");
    if fs::write(&rc_file, rc_content).is_err() {
        return;
    }

    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status();

    if let Ok(st) = status
        && st.success()
        && res_file.exists()
    {
        println!("cargo:rustc-link-arg-bin=quantummath-mcp={}", res_file.display());
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(kits_bin).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.exists())
        .collect();
    candidates.sort();
    candidates.pop()
}
