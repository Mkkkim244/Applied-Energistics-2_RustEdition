//! Isolated `cargo check` of `mods/ae2_native` against a local Horizon `9f42064`
//! `horizon-client` checkout.

use mk_acl_domain::HORIZON_BASELINE_REV;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let horizon = std::path::absolute(parse_horizon(args)?).map_err(|e| e.to_string())?;
    verify_horizon_rev(&horizon)?;
    let domain_dep = resolve_mk_acl_domain(root)?;
    let stage = root.join("target/native-check");
    stage_tree(root, &horizon, &domain_dep, &stage)?;
    cargo_check(&stage, args.iter().any(|a| a == "--offline"))
}

fn parse_horizon(args: &[String]) -> Result<PathBuf, String> {
    if args.last().map(String::as_str) == Some("--horizon") {
        return Err(
            "missing value for --horizon (expected path to a Horizon 9f42064 checkout)".into(),
        );
    }
    if let Some(pair) = args.windows(2).find(|w| w[0] == "--horizon") {
        return Ok(PathBuf::from(&pair[1]));
    }
    match std::env::var("HORIZON_SRC") {
        Ok(p) if !p.trim().is_empty() => Ok(PathBuf::from(p)),
        _ => Err(
            "missing Horizon checkout. Pass `--horizon /path/to/horizon` or set HORIZON_SRC."
                .into(),
        ),
    }
}

fn copy_native_src_tree(src: &Path, dst: &Path, top_level: bool) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create dir {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read dir {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("read dir entry: {e}"))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if top_level && matches!(name_str.as_ref(), "domain" | "target" | "Cargo.lock") {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if from.is_dir() {
            copy_native_src_tree(&from, &to, false)?;
        } else {
            fs::copy(&from, &to)
                .map_err(|e| format!("copy {} -> {}: {e}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

fn verify_horizon_rev(horizon: &Path) -> Result<(), String> {
    let client = horizon.join("crates/horizon-client");
    if !client.is_dir() {
        return Err(format!(
            "Horizon checkout is missing crates/horizon-client: {}",
            client.display()
        ));
    }
    if !horizon.join(".git").exists() {
        let folder_name = horizon
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .or_else(|| {
                horizon
                    .canonicalize()
                    .ok()
                    .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(str::to_string))
            });
        let has_manifest_layout = horizon.join("Cargo.toml").is_file()
            && horizon.join("Cargo.lock").is_file()
            && client.join("Cargo.toml").is_file();
        if folder_name.as_deref() == Some(HORIZON_BASELINE_REV) && has_manifest_layout {
            return Ok(());
        }
        return Err(format!(
            "Horizon directory {} has no .git checkout and is not a recognized {HORIZON_BASELINE_REV} extracted source snapshot",
            horizon.display()
        ));
    }
    let output = Command::new("git")
        .args([
            "-C",
            horizon.to_str().ok_or("Horizon path is not valid UTF-8")?,
            "rev-parse",
            "HEAD",
        ])
        .output()
        .map_err(|e| format!("failed to run `git rev-parse` in {}: {e}", horizon.display()))?;
    if !output.status.success() {
        return Err(format!(
            "git rev-parse failed in {}: {}",
            horizon.display(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let rev = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if rev != HORIZON_BASELINE_REV {
        return Err(format!(
            "Horizon checkout HEAD is {rev}, expected pinned baseline {HORIZON_BASELINE_REV}"
        ));
    }
    Ok(())
}

enum MkAclDomainDep {
    Path(PathBuf),
    GitTag { url: String, tag: String },
}

impl MkAclDomainDep {
    fn toml_spec(&self) -> String {
        match self {
            Self::Path(path) => format!(
                "mk-acl-domain = {{ path = \"{}\" }}",
                escape_toml_path(path)
            ),
            Self::GitTag { url, tag } => {
                format!("mk-acl-domain = {{ git = \"{url}\", tag = \"{tag}\" }}")
            }
        }
    }
}

fn resolve_mk_acl_domain(root: &Path) -> Result<MkAclDomainDep, String> {
    if let Some(parent) = root.parent() {
        for rel in [
            "mk-acl/crates/mk-acl-domain",
            "botania/mk-acl/crates/mk-acl-domain",
        ] {
            let candidate = parent.join(rel);
            if candidate.join("Cargo.toml").is_file() {
                return Ok(MkAclDomainDep::Path(candidate));
            }
        }
    }
    Ok(MkAclDomainDep::GitTag {
        url: "https://github.com/Mkkkim244/mk-acl.git".into(),
        tag: "v0.1.1".into(),
    })
}

fn escape_toml_path(path: &Path) -> String {
    path.display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &target)?;
        } else if path.is_file() {
            fs::copy(&path, &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn stage_tree(
    root: &Path,
    horizon: &Path,
    domain_dep: &MkAclDomainDep,
    stage: &Path,
) -> Result<(), String> {
    let src_dir = stage.join("src/domain");
    let data_dir = stage.join("data");
    let shim_src = stage.join("mk-acl-shim/src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&shim_src).map_err(|e| e.to_string())?;

    let api_root = root.join("mods/ae2_native/api");
    copy_native_src_tree(&api_root.join("src"), &stage.join("src"), true)?;
    copy_tree(&api_root.join("data"), &data_dir)?;

    let staged_domain = crate::package::collect_staged_domain_files(
        &root.join("crates/mk-ae2-domain/src"),
    )?;
    for (fname, bytes) in staged_domain {
        fs::write(src_dir.join(fname), bytes).map_err(|e| e.to_string())?;
    }

    let horizon_client = horizon.join("crates/horizon-client");
    let mut cargo_toml = format!(
        "[package]\n\
         name = \"mod-ae2\"\n\
         version = \"0.1.0\"\n\
         edition = \"2024\"\n\
         \n\
         [workspace]\n\
         \n\
         [dependencies]\n\
         horizon-client = {{ path = \"{}\" }}\n\
         mk_acl = {{ path = \"./mk-acl-shim\" }}\n\
         glam = \"0.30\"\n\
         serde = {{ version = \"1\", features = [\"derive\"] }}\n\
         serde_json = \"1\"\n\
         sha2 = \"0.10\"\n\
         toml = \"1\"\n",
        escape_toml_path(&horizon_client)
    );

    let mut engine_manifest: toml::Table = fs::read_to_string(horizon.join("Cargo.toml"))
        .map_err(|e| e.to_string())?
        .parse()
        .map_err(|e: toml::de::Error| e.to_string())?;
    if let Some(toml::Value::Table(mut patches)) = engine_manifest.remove("patch") {
        for (_, registry) in patches.iter_mut() {
            let Some(registry) = registry.as_table_mut() else {
                continue;
            };
            for (_, dependency) in registry.iter_mut() {
                if let Some(path) = dependency.get_mut("path") {
                    let relative = path.as_str().ok_or("Horizon patch path must be a string")?;
                    *path = toml::Value::String(horizon.join(relative).display().to_string());
                }
            }
        }
        let mut section = toml::Table::new();
        section.insert("patch".into(), toml::Value::Table(patches));
        cargo_toml.push('\n');
        cargo_toml.push_str(&toml::to_string(&section).map_err(|e| e.to_string())?);
    }

    fs::write(stage.join("Cargo.toml"), cargo_toml).map_err(|e| e.to_string())?;
    fs::copy(horizon.join("Cargo.lock"), stage.join("Cargo.lock")).map_err(|e| e.to_string())?;

    let shim_manifest = format!(
        "[package]\n\
         name = \"mk_acl\"\n\
         version = \"0.1.1\"\n\
         edition = \"2024\"\n\
         \n\
         [dependencies]\n\
         {}\n",
        domain_dep.toml_spec()
    );
    fs::write(stage.join("mk-acl-shim/Cargo.toml"), shim_manifest).map_err(|e| e.to_string())?;
    fs::write(
        shim_src.join("lib.rs"),
        r#"//! Isolated-check shim only. Re-exports `mk_acl_domain` and the `bus()` singleton.
pub use mk_acl_domain as domain;

use mk_acl_domain::AclBus;
use std::sync::{OnceLock, RwLock};

static GLOBAL_BUS: OnceLock<RwLock<AclBus>> = OnceLock::new();

pub fn bus() -> &'static RwLock<AclBus> {
    GLOBAL_BUS.get_or_init(|| RwLock::new(AclBus::new()))
}
"#,
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

fn cargo_check(stage: &Path, offline: bool) -> Result<(), String> {
    let target_dir = stage.join("target");
    let mut cmd = Command::new("cargo");
    cmd.current_dir(stage)
        .env("CARGO_TARGET_DIR", &target_dir)
        .args(["check", "--lib"]);
    if offline {
        cmd.arg("--offline");
    }
    let status = cmd
        .status()
        .map_err(|e| format!("failed to spawn cargo check: {e}"))?;
    if !status.success() {
        return Err(format!(
            "isolated `cargo check --lib` of staged `mods/ae2_native` against horizon-client {HORIZON_BASELINE_REV} failed (exit {status})"
        ));
    }
    println!(
        "Isolated cargo check OK: staged mods/ae2_native --lib against horizon-client {HORIZON_BASELINE_REV} ({})",
        stage.display()
    );
    Ok(())
}
