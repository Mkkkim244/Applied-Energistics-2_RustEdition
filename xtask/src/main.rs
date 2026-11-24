//! Applied Energistics 2 Horizon Rust Edition (`mk-ae2`) build, asset sync, GuideME compiler,
//! and strict Horizon `9f42064` verification CLI.
//!
//! Usage:
//! - `cargo xtask build-all [--mode upstream-sync|cleanroom] [--out <dir>]`
//! - `cargo xtask build-hmod [--mode upstream-sync|cleanroom] [--out <dir>]`
//! - `cargo xtask build-hnmod [--out <dir>]`
//! - `cargo xtask build-zh-patch [--out <dir>]`
//! - `cargo xtask check [--out <dir>]`
//! - `cargo xtask verify [--mode upstream-sync|cleanroom] [--out <dir>]`
//! - `cargo xtask test-native --horizon <path> [--offline]`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use xtask::{check_native, cleanroom_gen, package, upstream_sync};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("verify");

    let mode = match flag_value(&args, "--mode") {
        Ok(Some(v)) => v,
        Ok(None) => "upstream-sync",
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let root = workspace_root();
    let out_dir = match flag_value(&args, "--out") {
        Ok(Some(v)) => resolve_out(&root, v),
        Ok(None) => root.join("target/horizon-mod"),
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let res = match cmd {
        "build-hmod" => build_hmod(&root, mode, &out_dir).map(|_| ()),
        "build-hnmod" => package::build_ae2_hnmod_to(&root, &out_dir).map(|(p, n)| {
            println!("Built {} ({n} entries, zero [[injection]])", p.display());
        }),
        "build-zh-patch" => build_zh_patch(&root, mode, &out_dir),
        "build-all" => build_all(&root, mode, &out_dir),
        "check" => check_archives(&out_dir),
        "verify" => build_all(&root, mode, &out_dir).and_then(|()| check_archives(&out_dir)),
        "test-native" | "check-native" => check_native::run(&root, &args),
        other => Err(format!(
            "unknown subcommand `{other}`. Usage: cargo xtask [build-all|build-hmod|build-hnmod|build-zh-patch|check|verify|test-native]"
        )),
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Result<Option<&'a str>, String> {
    if args.last().map(String::as_str) == Some(flag) {
        return Err(format!("missing value for `{flag}`"));
    }
    Ok(args.windows(2).find(|w| w[0] == flag).map(|w| w[1].as_str()))
}

fn resolve_out(root: &Path, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() { p } else { root.join(p) }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits under workspace root")
        .to_path_buf()
}

fn build_hmod(root: &Path, mode: &str, out_dir: &Path) -> Result<cleanroom_gen::BuildReport, String> {
    let report = match mode {
        "upstream-sync" => upstream_sync::build_upstream_sync_to(root, out_dir)?,
        "cleanroom" => cleanroom_gen::build_cleanroom_to(root, out_dir)?,
        other => {
            return Err(format!(
                "unknown --mode `{other}` (expected `upstream-sync` or `cleanroom`)"
            ));
        }
    };
    println!(
        "Built {} ({} entries, mode={mode})",
        report.ae2_hmod.display(),
        report.ae2_entry_count
    );
    Ok(report)
}

fn build_zh_patch(root: &Path, mode: &str, out_dir: &Path) -> Result<(), String> {
    let hmod_path = out_dir.join("ae2.hmod");
    if !hmod_path.is_file() {
        let _ = build_hmod(root, mode, out_dir)?;
    }
    let patch_zip = out_dir.join("ae2-zh_cn-patch.zip");
    let (p, keys) = package::build_zh_cn_patch_from_hmod(&hmod_path, &patch_zip)?;
    println!("Built {} ({keys} zh_cn keys)", p.display());
    Ok(())
}

fn build_all(root: &Path, mode: &str, out_dir: &Path) -> Result<(), String> {
    let report = build_hmod(root, mode, out_dir)?;
    let (hnmod_path, hnmod_entries) = package::build_ae2_hnmod_to(root, out_dir)?;
    println!(
        "Built {} ({hnmod_entries} entries, zero [[injection]])",
        hnmod_path.display()
    );
    let patch_zip = out_dir.join("ae2-zh_cn-patch.zip");
    let (patch_path, patch_keys) = package::build_zh_cn_patch_from_hmod(&report.ae2_hmod, &patch_zip)?;
    println!(
        "Built {} ({patch_keys} zh_cn keys)",
        patch_path.display()
    );
    Ok(())
}

fn check_archives(out_dir: &Path) -> Result<(), String> {
    let hmod_path = out_dir.join("ae2.hmod");
    let hnmod_path = out_dir.join("ae2.hnmod");
    let patch_path = out_dir.join("ae2-zh_cn-patch.zip");

    let hmod_raw = fs::read(&hmod_path)
        .map_err(|e| format!("failed to read {}: {e}", hmod_path.display()))?;
    let hmod_entries = package::validate_hmod_archive("ae2", &hmod_raw)?;

    let hnmod_raw = fs::read(&hnmod_path)
        .map_err(|e| format!("failed to read {}: {e}", hnmod_path.display()))?;
    let hnmod_entries = package::validate_hnmod_archive("ae2", &hnmod_raw)?;

    let patch_raw = fs::read(&patch_path)
        .map_err(|e| format!("failed to read {}: {e}", patch_path.display()))?;
    let (patch_entries, patch_keys) = package::validate_zh_cn_patch_archive(&patch_raw)?;

    println!(
        "Verified AE2 Horizon 9f42064 packages OK:\n  - {} ({hmod_entries} entries, {} bytes, ZIP UTF-8 0x0800 & Unix 0o100644)\n  - {} ({hnmod_entries} entries, {} bytes, zero [[injection]], depends on mk_acl ^0.1, ZIP UTF-8 0x0800 & Unix 0o100644)\n  - {} ({patch_entries} entries, {patch_keys} zh_cn keys, {} bytes, MC 26.3 resource pack format [65..=99])",
        hmod_path.display(),
        hmod_raw.len(),
        hnmod_path.display(),
        hnmod_raw.len(),
        patch_path.display(),
        patch_raw.len()
    );
    Ok(())
}
