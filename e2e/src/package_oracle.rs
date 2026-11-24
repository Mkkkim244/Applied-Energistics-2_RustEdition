//! Independent Horizon `9f42064` (MC `26.3`, Content API `0.2`, `NATIVE_HOOKS_API = 415`)
//! `.hmod` / `.hnmod` package & 4-mod co-load oracle.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::zip_oracle::ZipOracle;

pub const EXPECTED_HORIZON_REV: &str = "9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0";
pub const EXPECTED_MIXINS_REV: &str = "e59da9094f0c2fdda6c627fe9eff22dec6a906f0";
pub const EXPECTED_HOOKS_API: u32 = 415;

#[derive(Clone, Debug, Deserialize)]
pub struct HmodManifest {
    pub id: String,
    pub name: Option<String>,
    pub version: String,
    pub api: String,
    pub side: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct NativeJsonManifest {
    pub schema: u32,
    pub id: String,
    pub version: String,
    pub game: String,
    pub horizon: String,
    pub mixins: String,
    pub hooks: u32,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct MixinModSection {
    pub id: String,
    pub version: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct MixinCompatSection {
    pub horizon_revision: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct MixinCrateEntry {
    pub id: String,
    pub path: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct MixinInjectionEntry {
    pub id: String,
    pub kind: Option<String>,
    pub target: Option<String>,
    pub hook: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct MixinManifest {
    #[serde(rename = "mod")]
    pub mod_info: MixinModSection,
    pub compatibility: MixinCompatSection,
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
    #[serde(rename = "crate", default)]
    pub crates: Vec<MixinCrateEntry>,
    #[serde(default)]
    pub injection: Vec<MixinInjectionEntry>,
    #[serde(default)]
    pub shader_asset: Vec<Value>,
}

#[derive(Clone, Debug)]
pub struct HmodAuditReport {
    pub mod_id: String,
    pub entry_count: usize,
    pub blocks: usize,
    pub items: usize,
    pub item_assets: usize,
    pub recipes: usize,
    pub loot_tables: usize,
    pub screens: usize,
    pub pngs: usize,
    pub mcmetas: usize,
    pub guide_entries: usize,
    pub guide_scenes: usize,
    pub cable_bus_states: usize,
}

#[derive(Clone, Debug)]
pub struct HnmodAuditReport {
    pub mod_id: String,
    pub entry_count: usize,
    pub raw_bytes: usize,
    pub domain_rs_count: usize,
    pub shader_count: usize,
    pub injection_count: usize,
    pub crate_count: usize,
}

#[derive(Clone, Debug)]
pub struct FourModColoadReport {
    pub mod_ids: Vec<String>,
    pub asset_collision_count: usize,
    pub horizon_data_collision_count: usize,
    pub injection_total_astral: usize,
    pub injection_non_astral: usize,
}

pub fn validate_hmod(
    zip: &ZipOracle,
    expected_mod_id: &str,
    expect_upstream_counts: bool,
) -> Result<HmodAuditReport, String> {
    if zip.has("mod.wasm") {
        return Err("legacy `mod.wasm` forbidden inside `.hmod`".into());
    }
    let manifest_txt = zip.get_text("horizon-mod.toml")?;
    let manifest: HmodManifest =
        toml::from_str(&manifest_txt).map_err(|e| format!("horizon-mod.toml: {e}"))?;
    if manifest.id != expected_mod_id {
        return Err(format!(
            "mod id mismatch: got `{}`, expected `{expected_mod_id}`",
            manifest.id
        ));
    }
    if manifest.api != "0.2" {
        return Err(format!("expected api = \"0.2\", got `{}`", manifest.api));
    }
    if manifest.side != "both" {
        return Err(format!("expected side = \"both\", got `{}`", manifest.side));
    }

    for entry in zip.entries() {
        if !entry.name.ends_with('/') {
            if !entry.has_utf8_flag() {
                return Err(format!("missing UTF-8 flag 0x0800 on `{}`", entry.name));
            }
            if entry.unix_mode() != 0o10_0644 {
                return Err(format!(
                    "expected Unix mode 0o100644 on `{}`, got {:#o}",
                    entry.name,
                    entry.unix_mode()
                ));
            }
        }
        // Namespace fence: only allowed namespaces for data/ and assets/
        let parts: Vec<&str> = entry.name.split('/').collect();
        if (parts[0] == "assets" || parts[0] == "data")
            && parts.len() >= 2
            && !matches!(parts[1], "ae2" | "c" | "minecraft" | "curios" | "neoforge" | "")
            && parts[1] != expected_mod_id
        {
            return Err(format!("unexpected namespace `{}` in `{}`", parts[1], entry.name));
        }
    }

    let ns_data = format!("data/{expected_mod_id}/horizon/");
    let ns_assets = format!("assets/{expected_mod_id}/");
    let blocks = zip.count_prefix_suffix(&format!("{ns_data}block/"), ".json");
    let items = zip.count_prefix_suffix(&format!("{ns_data}item/"), ".json");
    let item_assets = zip.count_prefix_suffix(&format!("{ns_assets}items/"), ".json");
    let recipes = zip.count_prefix_suffix(&format!("data/{expected_mod_id}/recipe/"), ".json");
    let loot_tables =
        zip.count_prefix_suffix(&format!("data/{expected_mod_id}/loot_table/"), ".json");
    let screens = zip.count_prefix_suffix(&format!("{ns_assets}screens/"), ".json");
    let pngs = zip.count_prefix_suffix(&format!("{ns_assets}textures/"), ".png");
    let mcmetas = zip.count_prefix_suffix(&format!("{ns_assets}textures/"), ".png.mcmeta");

    let guide_txt = zip.get_text(&format!("{ns_assets}knowledge/guide.json"))?;
    let guide_val: Value =
        serde_json::from_str(&guide_txt).map_err(|e| format!("guide.json: {e}"))?;
    let guide_entries = guide_val["entries"]
        .as_object()
        .map_or(0, |m| m.len());

    let scenes_txt = zip.get_text(&format!("{ns_assets}knowledge/guide_scenes.json"))?;
    let scenes_val: Value =
        serde_json::from_str(&scenes_txt).map_err(|e| format!("guide_scenes.json: {e}"))?;
    let guide_scenes = scenes_val.as_object().map_or(0, |m| m.len());

    let cb_txt = zip.get_text(&format!("{ns_data}block/cable_bus.json"))?;
    let cb_val: Value =
        serde_json::from_str(&cb_txt).map_err(|e| format!("cable_bus.json: {e}"))?;
    let cable_bus_states = cb_val["state_properties"]
        .as_object()
        .map(|props| {
            props
                .values()
                .filter_map(|v| {
                    if let Some(arr) = v.as_array() {
                        Some(arr.len().max(1))
                    } else if let Some(obj) = v.as_object() {
                        match obj.get("type").and_then(Value::as_str) {
                            Some("boolean") => Some(2),
                            Some("enum") => Some(
                                obj.get("values")
                                    .and_then(Value::as_array)
                                    .map(|a| a.len().max(1))
                                    .unwrap_or(1),
                            ),
                            _ => None,
                        }
                    } else {
                        None
                    }
                })
                .product::<usize>()
        })
        .unwrap_or(0);
    if cable_bus_states == 0 || cable_bus_states > 1024 {
        return Err(format!(
            "cable_bus state space {cable_bus_states} out of (0, 1024]"
        ));
    }
    if cb_val["properties"]["occludes"] != Value::Bool(false)
        || cb_val["properties"]["render_shape"] != Value::String("ENTITYBLOCK_ANIMATED".into())
    {
        return Err("cable_bus properties missing occludes=false or ENTITYBLOCK_ANIMATED".into());
    }

    if expect_upstream_counts {
        if pngs < 615 {
            return Err(format!("expected >= 615 PNGs in upstream-sync, got {pngs}"));
        }
        if mcmetas < 41 {
            return Err(format!("expected >= 41 mcmetas, got {mcmetas}"));
        }
        if screens != 54 {
            return Err(format!("expected 54 screen stylesheets, got {screens}"));
        }
        if recipes < 556 {
            return Err(format!("expected >= 556 recipes, got {recipes}"));
        }
        if blocks < 102 {
            return Err(format!("expected >= 102 blocks, got {blocks}"));
        }
        if item_assets < 364 {
            return Err(format!(
                "expected >= 364 item descriptors, got {item_assets}"
            ));
        }
        if guide_entries < 100 || guide_scenes < 100 {
            return Err(format!(
                "expected compiled upstream guidebook, got entries={guide_entries}, scenes={guide_scenes}"
            ));
        }
    } else if blocks < 80 || recipes < 20 || guide_entries == 0 || guide_scenes == 0 {
        return Err(format!(
            "cleanroom hmod incomplete: blocks={blocks}, recipes={recipes}, entries={guide_entries}, scenes={guide_scenes}"
        ));
    }

    Ok(HmodAuditReport {
        mod_id: manifest.id,
        entry_count: zip.entry_count(),
        blocks,
        items,
        item_assets,
        recipes,
        loot_tables,
        screens,
        pngs,
        mcmetas,
        guide_entries,
        guide_scenes,
        cable_bus_states,
    })
}

pub fn validate_hnmod(
    zip: &ZipOracle,
    expected_mod_id: &str,
    strict_ae2: bool,
) -> Result<HnmodAuditReport, String> {
    let native_json = zip.get_text("horizon-native.json")?;
    let native: NativeJsonManifest =
        serde_json::from_str(&native_json).map_err(|e| format!("horizon-native.json: {e}"))?;
    let mixins_ok = if strict_ae2 {
        native.mixins == EXPECTED_MIXINS_REV
    } else {
        native.mixins.len() == 40 && native.mixins.bytes().all(|b| b.is_ascii_hexdigit())
    };
    if native.id != expected_mod_id
        || native.game != "26.3"
        || native.horizon != EXPECTED_HORIZON_REV
        || !mixins_ok
        || native.hooks != EXPECTED_HOOKS_API
    {
        return Err(format!("horizon-native.json mismatch: {native:?}"));
    }

    let mixin_path = format!("mixins/{expected_mod_id}/horizon-mixin.toml");
    let mixin_txt = zip.get_text(&mixin_path)?;
    let mixin: MixinManifest =
        toml::from_str(&mixin_txt).map_err(|e| format!("{mixin_path}: {e}"))?;
    if mixin.mod_info.id != expected_mod_id {
        return Err(format!("mixin mod.id mismatch: `{}`", mixin.mod_info.id));
    }
    if mixin.compatibility.horizon_revision != EXPECTED_HORIZON_REV {
        return Err(format!(
            "horizon_revision mismatch: `{}`",
            mixin.compatibility.horizon_revision
        ));
    }

    let domain_prefix = format!("mixins/{expected_mod_id}/api/src/domain/");
    let shader_prefix = format!("mixins/{expected_mod_id}/api/data/shaders/");
    let mut domain_rs_count = 0usize;
    let mut shader_count = 0usize;

    if strict_ae2 {
        if !mixin.injection.is_empty() {
            return Err(format!(
                "strict_ae2 forbids [[injection]], found {}",
                mixin.injection.len()
            ));
        }
        if !mixin.crates.is_empty() {
            return Err(format!(
                "strict_ae2 forbids [[crate]], found {}",
                mixin.crates.len()
            ));
        }
        if !mixin.shader_asset.is_empty() {
            return Err("strict_ae2 forbids [[shader_asset]]".into());
        }
        if mixin.dependencies.get("mk_acl").map(String::as_str) != Some("^0.1") {
            return Err("strict_ae2 requires dependencies.mk_acl = \"^0.1\"".into());
        }
        let cargo_txt = zip.get_text(&format!("mixins/{expected_mod_id}/api/Cargo.toml"))?;
        if !cargo_txt.contains("toml = \"1\"") {
            return Err("api/Cargo.toml must pin toml = \"1\"".into());
        }
        let cargo_toml: toml::Value =
            toml::from_str(&cargo_txt).map_err(|e| format!("api/Cargo.toml: {e}"))?;
        if cargo_toml
            .get("dependencies")
            .and_then(|d| d.get("mk_acl"))
            .is_some()
        {
            return Err("api/Cargo.toml must not manually declare mk_acl crate dep".into());
        }

        for entry in zip.entries() {
            if entry.name.starts_with(&domain_prefix) && entry.name.ends_with(".rs") {
                let rel = &entry.name[domain_prefix.len()..];
                if rel.contains('/') {
                    return Err(format!("nested domain file forbidden: `{}`", entry.name));
                }
                domain_rs_count += 1;
                let src = String::from_utf8_lossy(&entry.data);
                if rel == "lib.rs" {
                    let lines: Vec<&str> = src.lines().collect();
                    if lines.get(8).copied() != Some("pub use mk_acl::domain as acl;") {
                        return Err(format!(
                            "staged lib.rs line 9 mismatch: {:?}",
                            lines.get(8)
                        ));
                    }
                } else {
                    for (idx, line) in src.lines().enumerate() {
                        let t = line.trim();
                        if t.starts_with("//") {
                            continue;
                        }
                        if line.contains("crate::") || line.contains("mk_acl_domain::") {
                            return Err(format!(
                                "forbidden non-comment path in `{}:{}`: {line}",
                                rel,
                                idx + 1
                            ));
                        }
                    }
                }
            }
            if entry.name.starts_with(&shader_prefix) && entry.name.ends_with(".wgsl") {
                shader_count += 1;
                let wgsl = String::from_utf8_lossy(&entry.data);
                if !wgsl.contains("@vertex") || !wgsl.contains("@fragment") {
                    return Err(format!(
                        "WGSL `{}` missing @vertex or @fragment stage",
                        entry.name
                    ));
                }
            }
        }
        if domain_rs_count != 20 {
            return Err(format!("expected 20 domain files, got {domain_rs_count}"));
        }
        if shader_count < 2 {
            return Err(format!("expected >= 2 WGSL shaders, got {shader_count}"));
        }
    }

    Ok(HnmodAuditReport {
        mod_id: mixin.mod_info.id,
        entry_count: zip.entry_count(),
        raw_bytes: zip.raw_len(),
        domain_rs_count,
        shader_count,
        injection_count: mixin.injection.len(),
        crate_count: mixin.crates.len(),
    })
}

/// Validates that the real built packages of `mk_acl`, `ae2`, `botania`, and `astralsorcery`
/// satisfy co-load invariants with zero conflicting IDs, paths, or injections.
pub fn validate_four_mod_coload(
    ae2_dir: &Path,
    botania_dir: &Path,
    astral_dir: &Path,
) -> Result<FourModColoadReport, String> {
    let mods = [
        ("mk_acl", astral_dir.join("mk_acl.hmod"), astral_dir.join("mk_acl.hnmod")),
        ("ae2", ae2_dir.join("ae2.hmod"), ae2_dir.join("ae2.hnmod")),
        ("botania", botania_dir.join("botania.hmod"), botania_dir.join("botania.hnmod")),
        (
            "astralsorcery",
            astral_dir.join("astralsorcery.hmod"),
            astral_dir.join("astralsorcery.hnmod"),
        ),
    ];

    let mut seen_ids = BTreeSet::new();
    let mut seen_crates = BTreeSet::new();
    let mut seen_inj_ids = BTreeSet::new();
    let mut seen_inj_targets = BTreeSet::new();
    let mut seen_assets: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_horizon_data: BTreeMap<String, String> = BTreeMap::new();
    let mut injection_total_astral = 0usize;
    let mut injection_non_astral = 0usize;

    let mut mk_acl_version = String::new();

    for (expected_id, hmod_path, hnmod_path) in &mods {
        let hmod = ZipOracle::open(hmod_path)?;
        let hmod_manifest: HmodManifest = toml::from_str(&hmod.get_text("horizon-mod.toml")?)
            .map_err(|e| format!("{}: {e}", hmod_path.display()))?;
        if hmod_manifest.id != *expected_id {
            return Err(format!(
                "{} declared id `{}`",
                hmod_path.display(),
                hmod_manifest.id
            ));
        }
        if !seen_ids.insert(hmod_manifest.id.clone()) {
            return Err(format!("duplicate mod id `{}`", hmod_manifest.id));
        }
        if *expected_id == "mk_acl" {
            mk_acl_version = hmod_manifest.version.clone();
        }

        for e in hmod.entries() {
            if e.name.ends_with('/') {
                continue;
            }
            let parts: Vec<&str> = e.name.split('/').collect();
            if parts[0] == "assets" && parts.len() >= 3 {
                if let Some(prev) = seen_assets.insert(e.name.clone(), (*expected_id).to_owned()) {
                    return Err(format!(
                        "asset collision on `{}` between `{prev}` and `{expected_id}`",
                        e.name
                    ));
                }
            } else if parts[0] == "data" && parts.len() >= 4 && parts[2] == "horizon" {
                if let Some(prev) =
                    seen_horizon_data.insert(e.name.clone(), (*expected_id).to_owned())
                {
                    return Err(format!(
                        "horizon registry collision on `{}` between `{prev}` and `{expected_id}`",
                        e.name
                    ));
                }
            }
        }

        let hnmod = ZipOracle::open(hnmod_path)?;
        let report = validate_hnmod(&hnmod, expected_id, *expected_id == "ae2")?;
        let mixin_txt = hnmod.get_text(&format!("mixins/{expected_id}/horizon-mixin.toml"))?;
        let mixin: MixinManifest = toml::from_str(&mixin_txt).map_err(|e| e.to_string())?;

        if *expected_id != "mk_acl"
            && mixin.dependencies.get("mk_acl").map(String::as_str) != Some("^0.1")
        {
            return Err(format!("{expected_id} does not depend on mk_acl = \"^0.1\""));
        }

        for c in &mixin.crates {
            if !seen_crates.insert(c.id.clone()) {
                return Err(format!("duplicate [[crate]] id `{}` across 4-mod bundle", c.id));
            }
        }

        if *expected_id == "astralsorcery" {
            injection_total_astral += report.injection_count;
        } else {
            injection_non_astral += report.injection_count;
            if report.injection_count != 0 {
                return Err(format!(
                    "`{expected_id}` must have 0 [[injection]], found {}",
                    report.injection_count
                ));
            }
        }
        for inj in &mixin.injection {
            if !seen_inj_ids.insert(inj.id.clone()) {
                return Err(format!("duplicate [[injection]] id `{}`", inj.id));
            }
            let key = format!(
                "{}:{}:{}",
                inj.kind.as_deref().unwrap_or(""),
                inj.target.as_deref().unwrap_or(""),
                inj.hook.as_deref().unwrap_or("")
            );
            if !seen_inj_targets.insert(key.clone()) {
                return Err(format!("colliding injection target `{key}`"));
            }
        }
    }

    if !mk_acl_version.starts_with("0.1.") {
        return Err(format!(
            "mk_acl version `{mk_acl_version}` does not satisfy ^0.1"
        ));
    }

    Ok(FourModColoadReport {
        mod_ids: seen_ids.into_iter().collect(),
        asset_collision_count: 0,
        horizon_data_collision_count: 0,
        injection_total_astral,
        injection_non_astral,
    })
}
