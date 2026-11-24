//! Mode A (`upstream-sync`, default): Shallow sparse-checkout of pinned upstream AE2 commits
//! (`e7103cec` native MC `26.3` + `5554ba90` `rv6-1.12` classic textures), byte-for-byte
//! texture/animation/screen/recipe/loot preservation, GuideME compilation, and `.hmod` packaging.

use crate::cleanroom_gen::{BuildReport, CLASSIC_BLOCKS, CLASSIC_ITEMS, build_base_horizon_scaffold};
use crate::guideme_compiler::compile_upstream_guidebook;
use crate::horizon_schema::mc26_3_block_self_drop_loot_table;
use crate::package::{encode_png_rgba, write_and_pack_hmod};
use crate::screen_pack::pack_screen_index;
use mk_ae2_domain::AE2_MOD_ID;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

pub const UPSTREAM_AE2_URL: &str = "https://github.com/AppliedEnergistics/Applied-Energistics-2.git";
pub const UPSTREAM_26_3_COMMIT: &str = "e7103ceccb3bcc75e9af6ad66fa83d683f811c4c";
pub const UPSTREAM_RV6_COMMIT: &str = "5554ba903e74c2980b2e395c78555b40fc379e80";

pub fn build_upstream_sync_to(workspace_root: &Path, out_dir: &Path) -> Result<BuildReport, String> {
    let cache_dir = workspace_root.join(".cache/upstream/ae2");
    ensure_pinned_sparse_checkout(
        workspace_root,
        &cache_dir,
        UPSTREAM_26_3_COMMIT,
        &[
            "src/main/resources",
            "src/generated/resources",
            "guidebook",
            "LICENSE",
            "NOTICE.md",
        ],
    )?;

    let rv6_dir = workspace_root.join(".cache/upstream/ae2-rv6");
    ensure_pinned_sparse_checkout(
        workspace_root,
        &rv6_dir,
        UPSTREAM_RV6_COMMIT,
        &[
            "src/main/resources/assets/appliedenergistics2/textures",
            "src/main/resources/assets/appliedenergistics2/models",
        ],
    )?;

    let mut files = build_base_horizon_scaffold()?;

    // Overlay ALL upstream MC 26.3 main + generated resources byte-for-byte first.
    let mut extra_en = Map::new();
    let mut extra_zh = Map::new();
    extra_en.insert("itemGroup.ae2.main".into(), Value::String("Applied Energistics 2".into()));
    extra_en.insert("itemGroup.ae2.facades".into(), Value::String("AE2 Cable Facades".into()));
    extra_en.insert("block.ae2.grindstone".into(), Value::String("Quartz Grindstone".into()));
    extra_en.insert("block.ae2.security_station".into(), Value::String("ME Security Terminal".into()));
    extra_en.insert("item.ae2.biometric_card".into(), Value::String("Biometric Card".into()));
    extra_en.insert("item.ae2.certus_crystal_seed".into(), Value::String("Certus Quartz Seed".into()));
    extra_en.insert("item.ae2.nether_crystal_seed".into(), Value::String("Nether Quartz Seed".into()));
    extra_en.insert("item.ae2.fluix_crystal_seed".into(), Value::String("Fluix Seed".into()));
    extra_en.insert("item.ae2.pure_certus_quartz_crystal".into(), Value::String("Pure Certus Quartz Crystal".into()));
    extra_en.insert("item.ae2.pure_nether_quartz_crystal".into(), Value::String("Pure Nether Quartz Crystal".into()));
    extra_en.insert("item.ae2.pure_fluix_crystal".into(), Value::String("Pure Fluix Crystal".into()));
    extra_en.insert("entity.ae2.fluix_researcher".into(), Value::String("Fluix Researcher".into()));
    extra_en.insert("entity.ae2.tiny_tnt_primed".into(), Value::String("Primed Tiny TNT".into()));

    extra_zh.insert("itemGroup.ae2.main".into(), Value::String("应用能源 2".into()));
    extra_zh.insert("itemGroup.ae2.facades".into(), Value::String("AE2 线缆伪装板".into()));
    extra_zh.insert("block.ae2.grindstone".into(), Value::String("石英磨粉机".into()));
    extra_zh.insert("block.ae2.security_station".into(), Value::String("ME 安全终端".into()));
    extra_zh.insert("item.ae2.biometric_card".into(), Value::String("生物特征卡".into()));
    extra_zh.insert("item.ae2.certus_crystal_seed".into(), Value::String("赛特斯石英种子".into()));
    extra_zh.insert("item.ae2.nether_crystal_seed".into(), Value::String("下界石英种子".into()));
    extra_zh.insert("item.ae2.fluix_crystal_seed".into(), Value::String("福鲁伊克斯种子".into()));
    extra_zh.insert("item.ae2.pure_certus_quartz_crystal".into(), Value::String("纯净赛特斯石英水晶".into()));
    extra_zh.insert("item.ae2.pure_nether_quartz_crystal".into(), Value::String("纯净下界石英".into()));
    extra_zh.insert("item.ae2.pure_fluix_crystal".into(), Value::String("纯净福鲁伊克斯水晶".into()));
    extra_zh.insert("entity.ae2.fluix_researcher".into(), Value::String("福鲁伊克斯研究员".into()));
    extra_zh.insert("entity.ae2.tiny_tnt_primed".into(), Value::String("点燃的迷你TNT".into()));
    extra_zh.insert(
        "gui.tooltips.ae2.CpuStatusSuspended".into(),
        Value::String("已暂停".into()),
    );

    for base in [
        cache_dir.join("src/main/resources"),
        cache_dir.join("src/generated/resources"),
    ] {
        overlay_upstream_resources(&base, &mut files)?;
    }

    // Overlay real classic rv6-1.12 textures & multi-face models BEFORE fallback seeding.
    overlay_classic_rv6_textures(&rv6_dir, &mut files)?;
    install_classic_models_and_tags(&mut files)?;

    // Fill ONLY missing classic rv6 fallbacks without overwriting real rv6 assets.
    install_classic_superset_fallbacks(&mut files)?;
    crate::cleanroom_gen::install_classic_superset_recipes(&mut files)?;
    crate::cleanroom_gen::install_common_and_classic_tags(&mut files)?;

    // Normalize custom NeoForge blockstate variants, chest/matrix_frame models, and item descriptors.
    normalize_ae2_custom_blockstates(&mut files)?;
    normalize_horizon_item_descriptors(&mut files)?;
    generate_baked_part_models(&mut files)?;
    install_optifine_ctm_rules(&mut files)?;

    // Mirror GUI textures into Horizon HudAtlas (`assets/ae2/textures/gui/ae2_screens/**`).
    mirror_texture_subtree(
        &mut files,
        "assets/ae2/textures/guis/",
        "assets/ae2/textures/gui/ae2_screens/",
    );

    // Preserve upstream attribution inside the content pack (Horizon allows assets/** and data/**).
    let notice_path = cache_dir.join("NOTICE.md");
    if notice_path.is_file() {
        files.insert(
            "assets/ae2/notice.txt".into(),
            fs::read(&notice_path).map_err(|e| e.to_string())?,
        );
    }

    // Ensure creative tab / classic keys + native UI/tooltip/chat bilingual tables exist in en_us.json and zh_cn.json.
    augment_lang(&mut files, "assets/ae2/lang/en_us.json", &extra_en)?;
    augment_lang(&mut files, "assets/ae2/lang/zh_cn.json", &extra_zh)?;
    let native_en = load_native_lang_table(workspace_root, "en_us.json")?;
    let native_zh = load_native_lang_table(workspace_root, "zh_cn.json")?;
    augment_lang(&mut files, "assets/ae2/lang/en_us.json", &native_en)?;
    overlay_lang_override(&mut files, "assets/ae2/lang/zh_cn.json", &native_zh)?;

    // Compile GuideME guidebook, mirror guide diagrams into HudAtlas, & validate all 54 screen stylesheets.
    compile_upstream_guidebook(&cache_dir.join("guidebook"), &mut files)?;
    mirror_texture_subtree(
        &mut files,
        "assets/ae2/textures/guide/",
        "assets/ae2/textures/gui/ae2_guide/",
    );
    pack_screen_index(&mut files)?;

    let out_zip = out_dir.join("ae2.hmod");
    let staged_dir = workspace_root.join("target/horizon-mod-staged");
    let count = write_and_pack_hmod(AE2_MOD_ID, &files, Some(&staged_dir), &out_zip)?;
    Ok(BuildReport {
        ae2_hmod: out_zip,
        ae2_entry_count: count,
    })
}

pub fn build_upstream_sync(workspace_root: &Path) -> Result<BuildReport, String> {
    build_upstream_sync_to(workspace_root, &workspace_root.join("target/horizon-mod"))
}

fn ensure_pinned_sparse_checkout(
    workspace_root: &Path,
    cache_dir: &Path,
    commit: &str,
    sparse_paths: &[&str],
) -> Result<(), String> {
    if cache_dir.join(".git").exists() {
        let head = git_stdout(cache_dir, &["rev-parse", "HEAD"])?;
        if head.trim() == commit {
            return Ok(());
        }
        run_git(cache_dir, &["fetch", "--depth=1", "origin", commit])?;
        run_git(cache_dir, &["checkout", commit])?;
        return Ok(());
    }

    if let Some(parent) = cache_dir.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let dir_str = cache_dir.to_str().ok_or("non-UTF-8 cache path")?;
    run_git(
        workspace_root,
        &[
            "clone",
            "--filter=blob:none",
            "--no-checkout",
            "--sparse",
            UPSTREAM_AE2_URL,
            dir_str,
        ],
    )?;
    run_git(cache_dir, &["fetch", "--depth=1", "origin", commit])?;
    run_git(cache_dir, &["checkout", commit])?;
    let mut sparse_args = vec!["sparse-checkout", "set", "--no-cone"];
    sparse_args.extend_from_slice(sparse_paths);
    run_git(cache_dir, &sparse_args)
}

fn run_git(cwd: &Path, args: &[&str]) -> Result<(), String> {
    let out = Command::new("git")
        .current_dir(cwd)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run `git {}`: {e}", args.join(" ")))?;
    if !out.status.success() {
        return Err(format!(
            "`git {}` failed in {}: {}",
            args.join(" "),
            cwd.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

fn git_stdout(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(cwd)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run `git {}`: {e}", args.join(" ")))?;
    if !out.status.success() {
        return Err(format!(
            "`git {}` failed in {}: {}",
            args.join(" "),
            cwd.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn overlay_upstream_resources(
    res_root: &Path,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    if !res_root.is_dir() {
        return Ok(());
    }
    let mut paths = Vec::new();
    collect_files_sorted(res_root, &mut paths)?;
    for path in paths {
        let rel = path
            .strip_prefix(res_root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");

        if rel.ends_with(".etag") {
            continue;
        }
        if rel == "data/curios/tags/item/curio.json" {
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            files.insert("data/ae2/tags/item/curio_accessories.json".into(), bytes);
            continue;
        }
        let keep = rel.starts_with("assets/ae2/")
            || rel == "assets/minecraft/atlases/blocks.json"
            || rel.starts_with("data/ae2/")
            || rel.starts_with("data/minecraft/tags/")
            || rel.starts_with("data/c/tags/");
        if !keep {
            continue;
        }

        let bytes = fs::read(&path).map_err(|e| e.to_string())?;
        files.insert(rel, bytes);
    }
    Ok(())
}

fn collect_files_sorted(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let p = entry.path();
        if p.is_dir() {
            collect_files_sorted(&p, out)?;
        } else if p.is_file() {
            out.push(p);
        }
    }
    Ok(())
}

fn overlay_classic_rv6_textures(
    rv6_dir: &Path,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let tex_root = rv6_dir.join("src/main/resources/assets/appliedenergistics2/textures");
    if !tex_root.is_dir() {
        return Ok(());
    }
    let mappings: &[(&str, &str)] = &[
        ("blocks/grindstone.png", "assets/ae2/textures/block/grindstone.png"),
        ("blocks/grindstone_bottom.png", "assets/ae2/textures/block/grindstone_bottom.png"),
        ("blocks/grindstone_front.png", "assets/ae2/textures/block/grindstone_front.png"),
        ("blocks/grindstone_side.png", "assets/ae2/textures/block/grindstone_side.png"),
        ("blocks/security_station_top.png", "assets/ae2/textures/block/security_station.png"),
        ("blocks/security_station_bottom.png", "assets/ae2/textures/block/security_station_bottom.png"),
        ("blocks/security_station_side.png", "assets/ae2/textures/block/security_station_side.png"),
        ("blocks/security_station_top.png", "assets/ae2/textures/block/security_station_top.png"),
        ("blocks/security_station_light_bright.png", "assets/ae2/textures/block/security_station_light_bright.png"),
        ("blocks/security_station_light_medium.png", "assets/ae2/textures/block/security_station_light_medium.png"),
        ("blocks/security_station_light_dark.png", "assets/ae2/textures/block/security_station_light_dark.png"),
        ("guis/grinder.png", "assets/ae2/textures/guis/grinder.png"),
        ("guis/security_station.png", "assets/ae2/textures/guis/security_station.png"),
        ("items/biometric_card.png", "assets/ae2/textures/item/biometric_card.png"),
        ("items/biometric_card_hash.png", "assets/ae2/textures/item/biometric_card_hash.png"),
        ("items/crystal_seed_certus.png", "assets/ae2/textures/item/certus_crystal_seed.png"),
        ("items/crystal_seed_certus2.png", "assets/ae2/textures/item/certus_crystal_seed_2.png"),
        ("items/crystal_seed_certus3.png", "assets/ae2/textures/item/certus_crystal_seed_3.png"),
        ("items/crystal_seed_nether.png", "assets/ae2/textures/item/nether_crystal_seed.png"),
        ("items/crystal_seed_nether2.png", "assets/ae2/textures/item/nether_crystal_seed_2.png"),
        ("items/crystal_seed_nether3.png", "assets/ae2/textures/item/nether_crystal_seed_3.png"),
        ("items/crystal_seed_fluix.png", "assets/ae2/textures/item/fluix_crystal_seed.png"),
        ("items/crystal_seed_fluix2.png", "assets/ae2/textures/item/fluix_crystal_seed_2.png"),
        ("items/crystal_seed_fluix3.png", "assets/ae2/textures/item/fluix_crystal_seed_3.png"),
        (
            "items/material_purified_certus_quartz_crystal.png",
            "assets/ae2/textures/item/pure_certus_quartz_crystal.png",
        ),
        (
            "items/material_purified_nether_quartz_crystal.png",
            "assets/ae2/textures/item/pure_nether_quartz_crystal.png",
        ),
        (
            "items/material_purified_fluix_crystal.png",
            "assets/ae2/textures/item/pure_fluix_crystal.png",
        ),
    ];
    for &(src_rel, dst_rel) in mappings {
        if files.contains_key(dst_rel) {
            continue;
        }
        let src = tex_root.join(src_rel);
        if src.is_file() {
            files.insert(dst_rel.into(), fs::read(&src).map_err(|e| e.to_string())?);
        }
    }
    Ok(())
}

fn install_classic_models_and_tags(files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    // Grindstone multi-face rotatable block & item
    files.entry("assets/ae2/models/block/grindstone.json".into()).or_insert_with(|| {
        serde_json::to_vec_pretty(&json!({
            "parent": "minecraft:block/cube",
            "textures": {
                "down": "ae2:block/grindstone_bottom",
                "up": "ae2:block/grindstone",
                "north": "ae2:block/grindstone_front",
                "south": "ae2:block/grindstone_side",
                "east": "ae2:block/grindstone_side",
                "west": "ae2:block/grindstone_side",
                "particle": "ae2:block/grindstone_front"
            }
        }))
        .unwrap()
    });
    files.entry("assets/ae2/blockstates/grindstone.json".into()).or_insert_with(|| {
        serde_json::to_vec_pretty(&json!({
            "variants": {
                "facing=north": { "model": "ae2:block/grindstone" },
                "facing=east": { "model": "ae2:block/grindstone", "y": 90 },
                "facing=south": { "model": "ae2:block/grindstone", "y": 180 },
                "facing=west": { "model": "ae2:block/grindstone", "y": 270 }
            }
        }))
        .unwrap()
    });

    // Security Station multi-face rotatable block (off + powered lights)
    files.entry("assets/ae2/models/block/security_station.json".into()).or_insert_with(|| {
        serde_json::to_vec_pretty(&json!({
            "parent": "minecraft:block/cube",
            "textures": {
                "down": "ae2:block/security_station_bottom",
                "up": "ae2:block/security_station_top",
                "north": "ae2:block/security_station_side",
                "south": "ae2:block/security_station_side",
                "east": "ae2:block/security_station_side",
                "west": "ae2:block/security_station_side",
                "particle": "ae2:block/security_station_side"
            }
        }))
        .unwrap()
    });
    files.entry("assets/ae2/models/block/security_station_on.json".into()).or_insert_with(|| {
        serde_json::to_vec_pretty(&json!({
            "parent": "minecraft:block/block",
            "textures": {
                "bottom": "ae2:block/security_station_bottom",
                "top": "ae2:block/security_station_top",
                "side": "ae2:block/security_station_side",
                "lightsBright": "ae2:block/security_station_light_bright",
                "lightsMedium": "ae2:block/security_station_light_medium",
                "lightsDark": "ae2:block/security_station_light_dark",
                "particle": "ae2:block/security_station_side"
            },
            "elements": [
                {
                    "from": [0, 0, 0],
                    "to": [16, 16, 16],
                    "faces": {
                        "down": { "uv": [0, 0, 16, 16], "texture": "#bottom", "cullface": "down" },
                        "up": { "uv": [0, 0, 16, 16], "texture": "#top", "cullface": "up" },
                        "north": { "uv": [0, 0, 16, 16], "texture": "#side", "cullface": "north" },
                        "south": { "uv": [0, 0, 16, 16], "texture": "#side", "cullface": "south" },
                        "west": { "uv": [0, 0, 16, 16], "texture": "#side", "cullface": "west" },
                        "east": { "uv": [0, 0, 16, 16], "texture": "#side", "cullface": "east" }
                    }
                },
                {
                    "from": [0, 0, 0],
                    "to": [16, 16, 16],
                    "shade": false,
                    "faces": {
                        "up": { "uv": [0, 0, 16, 16], "texture": "#lightsBright", "cullface": "up" },
                        "north": { "uv": [0, 0, 16, 16], "texture": "#lightsMedium", "cullface": "north" },
                        "south": { "uv": [0, 0, 16, 16], "texture": "#lightsDark", "cullface": "south" }
                    }
                }
            ]
        }))
        .unwrap()
    });
    files.entry("assets/ae2/blockstates/security_station.json".into()).or_insert_with(|| {
        serde_json::to_vec_pretty(&json!({
            "variants": {
                "facing=north,powered=false": { "model": "ae2:block/security_station" },
                "facing=east,powered=false": { "model": "ae2:block/security_station", "y": 90 },
                "facing=south,powered=false": { "model": "ae2:block/security_station", "y": 180 },
                "facing=west,powered=false": { "model": "ae2:block/security_station", "y": 270 },
                "facing=north,powered=true": { "model": "ae2:block/security_station_on" },
                "facing=east,powered=true": { "model": "ae2:block/security_station_on", "y": 90 },
                "facing=south,powered=true": { "model": "ae2:block/security_station_on", "y": 180 },
                "facing=west,powered=true": { "model": "ae2:block/security_station_on", "y": 270 }
            }
        }))
        .unwrap()
    });

    // Merge classic blocks into `data/minecraft/tags/block/mineable/pickaxe.json`
    let pickaxe_path = "data/minecraft/tags/block/mineable/pickaxe.json";
    let mut tag_val: Value = match files.get(pickaxe_path) {
        Some(raw) => serde_json::from_slice(raw).map_err(|e| format!("invalid `{pickaxe_path}`: {e}"))?,
        None => json!({ "replace": false, "values": [] }),
    };
    if let Some(arr) = tag_val.get_mut("values").and_then(Value::as_array_mut) {
        for req in ["ae2:grindstone", "ae2:security_station"] {
            if !arr.iter().any(|v| v.as_str() == Some(req)) {
                arr.push(Value::String(req.to_string()));
            }
        }
    }
    files.insert(
        pickaxe_path.into(),
        serde_json::to_vec_pretty(&tag_val).map_err(|e| e.to_string())?,
    );
    Ok(())
}

fn install_classic_superset_fallbacks(files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let fallback_png = encode_png_rgba(16, 16, &vec![200u8; 16 * 16 * 4])?;
    for &b in CLASSIC_BLOCKS {
        files
            .entry(format!("assets/ae2/textures/block/{b}.png"))
            .or_insert_with(|| fallback_png.clone());
        files
            .entry(format!("assets/ae2/blockstates/{b}.json"))
            .or_insert_with(|| {
                serde_json::to_vec_pretty(&json!({
                    "variants": { "": { "model": format!("ae2:block/{b}") } }
                }))
                .unwrap()
            });
        files
            .entry(format!("assets/ae2/models/block/{b}.json"))
            .or_insert_with(|| {
                serde_json::to_vec_pretty(&json!({
                    "parent": "minecraft:block/cube_all",
                    "textures": { "all": format!("ae2:block/{b}") }
                }))
                .unwrap()
            });
        files
            .entry(format!("assets/ae2/items/{b}.json"))
            .or_insert_with(|| {
                serde_json::to_vec_pretty(&json!({
                    "model": { "type": "minecraft:model", "model": format!("ae2:block/{b}") }
                }))
                .unwrap()
            });
        files
            .entry(format!("data/ae2/loot_table/blocks/{b}.json"))
            .or_insert_with(|| {
                serde_json::to_vec_pretty(&mc26_3_block_self_drop_loot_table(&format!("ae2:{b}")))
                    .unwrap()
            });
    }
    for &i in CLASSIC_ITEMS {
        files
            .entry(format!("assets/ae2/textures/item/{i}.png"))
            .or_insert_with(|| fallback_png.clone());
        files
            .entry(format!("assets/ae2/models/item/{i}.json"))
            .or_insert_with(|| {
                serde_json::to_vec_pretty(&json!({
                    "parent": "minecraft:item/generated",
                    "textures": { "layer0": format!("ae2:item/{i}") }
                }))
                .unwrap()
            });
        files
            .entry(format!("assets/ae2/items/{i}.json"))
            .or_insert_with(|| {
                serde_json::to_vec_pretty(&json!({
                    "model": { "type": "minecraft:model", "model": format!("ae2:item/{i}") }
                }))
                .unwrap()
            });
    }
    Ok(())
}

/// Normalizes ONLY the 16 custom NeoForge blockstate definitions so Horizon's
/// `BlockStateDefinition::from_json` finds a valid `"model"` field on every variant.
fn normalize_ae2_custom_blockstates(files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    files.entry("assets/ae2/models/block/empty.json".into()).or_insert_with(|| b"{}\n".to_vec());
    files
        .entry("assets/ae2/models/block/quartz_glass.json".into())
        .or_insert_with(|| {
            serde_json::to_vec_pretty(&json!({
                "parent": "minecraft:block/cube_all",
                "textures": { "all": "ae2:block/glass/quartz_glass_item" }
            }))
            .unwrap()
        });
    files
        .entry("assets/ae2/models/block/quartz_vibrant_glass.json".into())
        .or_insert_with(|| {
            serde_json::to_vec_pretty(&json!({
                "parent": "minecraft:block/cube_all",
                "textures": { "all": "ae2:block/glass/quartz_glass_item" }
            }))
            .unwrap()
        });
    files
        .entry("assets/ae2/models/block/spatial_pylon.json".into())
        .or_insert_with(|| {
            serde_json::to_vec_pretty(&json!({
                "parent": "minecraft:block/cube_all",
                "textures": { "all": "ae2:block/spatial_pylon/base" }
            }))
            .unwrap()
        });

    // Replace empty Sky Stone Chest block models with authentic 3D chest geometry + 4-way facing blockstates.
    if let Some(chest_item_raw) = files.get("assets/ae2/models/item/sky_stone_chest.json")
        && let Ok(chest_item_val) = serde_json::from_slice::<Value>(chest_item_raw)
        && let Some(elems) = chest_item_val.get("elements")
    {
        files.insert(
            "assets/ae2/models/block/sky_stone_chest.json".into(),
            serde_json::to_vec_pretty(&json!({
                "parent": "minecraft:block/block",
                "textures": {
                    "0": "ae2:block/skychest",
                    "particle": "ae2:block/sky_stone_block"
                },
                "elements": elems.clone()
            }))
            .map_err(|e| e.to_string())?,
        );
        files.insert(
            "assets/ae2/models/block/smooth_sky_stone_chest.json".into(),
            serde_json::to_vec_pretty(&json!({
                "parent": "ae2:block/sky_stone_chest",
                "textures": {
                    "0": "ae2:block/skyblockchest",
                    "particle": "ae2:block/smooth_sky_stone_block"
                }
            }))
            .map_err(|e| e.to_string())?,
        );
    }
    for chest in ["sky_stone_chest", "smooth_sky_stone_chest"] {
        let model = format!("ae2:block/{chest}");
        files.insert(
            format!("assets/ae2/blockstates/{chest}.json"),
            serde_json::to_vec_pretty(&json!({
                "variants": {
                    "facing=north": { "model": model },
                    "facing=east": { "model": model, "y": 90 },
                    "facing=south": { "model": model, "y": 180 },
                    "facing=west": { "model": model, "y": 270 }
                }
            }))
            .map_err(|e| e.to_string())?,
        );
    }

    // Replace 0-element `matrix_frame.json` with a visible cube model.
    files.insert(
        "assets/ae2/models/block/matrix_frame.json".into(),
        serde_json::to_vec_pretty(&json!({
            "parent": "minecraft:block/cube_all",
            "textures": { "all": "ae2:block/spatial_pylon/base" }
        }))
        .map_err(|e| e.to_string())?,
    );

    let blockstate_keys: Vec<String> = files
        .keys()
        .filter(|k| k.starts_with("assets/ae2/blockstates/") && k.ends_with(".json"))
        .cloned()
        .collect();

    for path in blockstate_keys {
        let stem = path
            .trim_start_matches("assets/ae2/blockstates/")
            .trim_end_matches(".json")
            .to_string();
        let raw = files.get(&path).expect("exists");
        let mut val: Value =
            serde_json::from_slice(raw).map_err(|e| format!("invalid `{path}`: {e}"))?;
        let mut changed = false;

        if let Some(variants) = val.get_mut("variants").and_then(Value::as_object_mut) {
            for (k, v) in variants.iter_mut() {
                changed |= normalize_apply_node(&stem, v);
                if stem == "crafting_monitor"
                    && k.contains("formed=true")
                    && let Some(obj) = v.as_object_mut()
                    && !obj.contains_key("x")
                    && !obj.contains_key("y")
                {
                    if k.contains("facing=down") {
                        obj.insert("x".into(), json!(90));
                        changed = true;
                    } else if k.contains("facing=up") {
                        obj.insert("x".into(), json!(270));
                        changed = true;
                    } else if k.contains("facing=east") {
                        obj.insert("y".into(), json!(90));
                        changed = true;
                    } else if k.contains("facing=south") {
                        obj.insert("y".into(), json!(180));
                        changed = true;
                    } else if k.contains("facing=west") {
                        obj.insert("y".into(), json!(270));
                        changed = true;
                    }
                }
            }
        }
        if let Some(multipart) = val.get_mut("multipart").and_then(Value::as_array_mut) {
            for sel in multipart.iter_mut() {
                if let Some(apply) = sel.get_mut("apply") {
                    changed |= normalize_apply_node(&stem, apply);
                }
            }
        }

        if changed {
            files.insert(
                path,
                serde_json::to_vec_pretty(&val).map_err(|e| e.to_string())?,
            );
        }
    }
    Ok(())
}

fn normalize_apply_node(block_stem: &str, node: &mut Value) -> bool {
    match node {
        Value::Array(arr) => arr
            .iter_mut()
            .fold(false, |acc, item| acc | normalize_apply_node(block_stem, item)),
        Value::Object(map) => {
            let mut changed = false;
            if let Some(Value::String(m)) = map.get_mut("model")
                && m == "ae2:drive_base"
            {
                *m = "ae2:block/drive_base".into();
                changed = true;
            }
            if !map.contains_key("model") {
                let model = match map.get("type").and_then(Value::as_str) {
                    Some("ae2:cable_bus") | Some("ae2:paint") => "ae2:block/empty".to_string(),
                    Some("ae2:quartz_glass") => format!("ae2:block/{block_stem}"),
                    Some("ae2:spatial_pylon") => "ae2:block/spatial_pylon".to_string(),
                    Some("ae2:qnb_formed") => format!("ae2:block/{block_stem}"),
                    Some("ae2:crafting_cube") => {
                        let unit = map.get("unit_type").and_then(Value::as_str).unwrap_or("unit");
                        let m = match unit {
                            "storage_1k" => "1k_storage",
                            "storage_4k" => "4k_storage",
                            "storage_16k" => "16k_storage",
                            "storage_64k" => "64k_storage",
                            "storage_256k" => "256k_storage",
                            "accelerator" => "accelerator",
                            "monitor" => "monitor",
                            _ => "unit",
                        };
                        format!("ae2:block/crafting/{m}")
                    }
                    _ => format!("ae2:block/{block_stem}"),
                };
                map.insert("model".into(), Value::String(model));
                changed = true;
            }
            changed
        }
        _ => false,
    }
}

fn load_native_lang_table(workspace_root: &Path, filename: &str) -> Result<Map<String, Value>, String> {
    let path = workspace_root
        .join("mods/ae2_native/api/data/lang")
        .join(filename);
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let val: Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
    val.as_object()
        .cloned()
        .ok_or_else(|| format!("{} must be a JSON object", path.display()))
}

fn augment_lang(
    files: &mut BTreeMap<String, Vec<u8>>,
    path: &str,
    extras: &Map<String, Value>,
) -> Result<(), String> {
    let mut map: Map<String, Value> = match files.get(path) {
        Some(raw) => serde_json::from_slice(raw).map_err(|e| format!("invalid `{path}`: {e}"))?,
        None => Map::new(),
    };
    for (k, v) in extras {
        map.entry(k.clone()).or_insert_with(|| v.clone());
    }
    files.insert(
        path.to_string(),
        serde_json::to_vec_pretty(&Value::Object(map)).map_err(|e| e.to_string())?,
    );
    Ok(())
}

fn overlay_lang_override(
    files: &mut BTreeMap<String, Vec<u8>>,
    path: &str,
    overrides: &Map<String, Value>,
) -> Result<(), String> {
    let mut map: Map<String, Value> = match files.get(path) {
        Some(raw) => serde_json::from_slice(raw).map_err(|e| format!("invalid `{path}`: {e}"))?,
        None => Map::new(),
    };
    for (k, v) in overrides {
        map.insert(k.clone(), v.clone());
    }
    files.insert(
        path.to_string(),
        serde_json::to_vec_pretty(&Value::Object(map)).map_err(|e| e.to_string())?,
    );
    Ok(())
}

fn resolve_ae_color_argb(color_slug: &str, variant: &str) -> i32 {
    let color = if color_slug == "transparent" || color_slug == "fluix" {
        mk_ae2_domain::contracts::AEColor::Transparent
    } else {
        mk_ae2_domain::contracts::AEColor::ALL
            .iter()
            .copied()
            .find(|c| c.slug() == color_slug)
            .unwrap_or(mk_ae2_domain::contracts::AEColor::Transparent)
    };
    let rgb24 = match variant {
        "dark" => color.black_variant(),
        "bright" => color.white_variant(),
        "medium_bright" => {
            let [mr, mg, mb] = mk_ae2_domain::contracts::AEColor::unpack_rgb(color.medium_variant());
            let [wr, wg, wb] = mk_ae2_domain::contracts::AEColor::unpack_rgb(color.white_variant());
            let r = ((u32::from(mr) + u32::from(wr)) / 2) << 16;
            let g = ((u32::from(mg) + u32::from(wg)) / 2) << 8;
            let b = (u32::from(mb) + u32::from(wb)) / 2;
            r | g | b
        }
        _ => color.medium_variant(),
    };
    (0xFF00_0000u32 | rgb24) as i32
}

fn rewrite_horizon_item_node(val: &mut Value) {
    match val {
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                rewrite_horizon_item_node(item);
            }
        }
        Value::Object(map) => {
            match map.get("type").and_then(Value::as_str) {
                Some("ae2:meteorite_compass") => {
                    *val = json!({
                        "type": "minecraft:model",
                        "model": "ae2:item/meteorite_compass_pointer"
                    });
                    return;
                }
                Some("ae2:storage_cell_state") => {
                    *val = json!({
                        "type": "minecraft:constant",
                        "value": (0xFF00_FF00u32 as i32)
                    });
                    return;
                }
                Some("ae2:portable_cell_color") => {
                    let argb = resolve_ae_color_argb("fluix", "medium");
                    *val = json!({
                        "type": "minecraft:constant",
                        "value": argb
                    });
                    return;
                }
                Some("ae2:color") => {
                    let color = map.get("color").and_then(Value::as_str).unwrap_or("fluix");
                    let variant = map.get("variant").and_then(Value::as_str).unwrap_or("medium");
                    let argb = resolve_ae_color_argb(color, variant);
                    *val = json!({
                        "type": "minecraft:constant",
                        "value": argb
                    });
                    return;
                }
                _ => {}
            }
            if map.get("property").and_then(Value::as_str) == Some("ae2:energy_fill_level") {
                map.insert(
                    "property".into(),
                    Value::String("minecraft:custom_model_data".into()),
                );
            }
            for v in map.values_mut() {
                rewrite_horizon_item_node(v);
            }
        }
        _ => {}
    }
}

/// Converts upstream custom item model nodes, dynamic predicates, and `ae2:*` tints
/// into Horizon-native MC `26.3` descriptors so every item renders visibly in-game.
fn normalize_horizon_item_descriptors(files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    files.insert(
        "assets/ae2/models/item/facade_item.json".into(),
        serde_json::to_vec_pretty(&json!({
            "parent": "block/block",
            "textures": {
                "block": "minecraft:block/stone",
                "anchor": "ae2:part/cable_anchor",
                "particle": "minecraft:block/stone"
            },
            "display": {
                "gui": {
                    "rotation": [30, 225, 0],
                    "translation": [0, 0, 0],
                    "scale": [0.625, 0.625, 0.625]
                }
            },
            "elements": [
                {
                    "from": [0.0, 0.0, 0.0],
                    "to": [16.0, 16.0, 2.0],
                    "faces": {
                        "north": { "uv": [0, 0, 16, 16], "texture": "#block" },
                        "south": { "uv": [0, 0, 16, 16], "texture": "#block" },
                        "east": { "uv": [0, 0, 2, 16], "texture": "#block" },
                        "west": { "uv": [0, 0, 2, 16], "texture": "#block" },
                        "up": { "uv": [0, 0, 16, 2], "texture": "#block" },
                        "down": { "uv": [0, 0, 16, 2], "texture": "#block" }
                    }
                },
                {
                    "from": [7.0, 7.0, 2.0],
                    "to": [9.0, 9.0, 10.0],
                    "faces": {
                        "north": { "texture": "#anchor" },
                        "east": { "texture": "#anchor" },
                        "south": { "texture": "#anchor" },
                        "west": { "texture": "#anchor" },
                        "up": { "texture": "#anchor" },
                        "down": { "texture": "#anchor" }
                    }
                }
            ]
        }))
        .map_err(|e| e.to_string())?,
    );
    files.insert(
        "assets/ae2/items/facade.json".into(),
        serde_json::to_vec_pretty(&json!({
            "model": { "type": "minecraft:model", "model": "ae2:item/facade_item" }
        }))
        .map_err(|e| e.to_string())?,
    );
    files.insert(
        "assets/ae2/items/color_applicator.json".into(),
        serde_json::to_vec_pretty(&json!({
            "model": { "type": "minecraft:model", "model": "ae2:item/color_applicator" }
        }))
        .map_err(|e| e.to_string())?,
    );
    let fluix_argb = resolve_ae_color_argb("fluix", "medium");
    files.insert(
        "assets/ae2/items/memory_card.json".into(),
        serde_json::to_vec_pretty(&json!({
            "model": {
                "type": "minecraft:model",
                "model": "ae2:item/memory_card_base",
                "tints": [
                    { "type": "minecraft:constant", "value": -1 },
                    { "type": "minecraft:constant", "value": fluix_argb }
                ]
            }
        }))
        .map_err(|e| e.to_string())?,
    );
    files.insert(
        "assets/ae2/items/wrapped_generic_stack.json".into(),
        serde_json::to_vec_pretty(&json!({
            "model": { "type": "minecraft:model", "model": "ae2:item/matter_ball" }
        }))
        .map_err(|e| e.to_string())?,
    );

    let item_keys: Vec<String> = files
        .keys()
        .filter(|k| k.starts_with("assets/ae2/items/") && k.ends_with(".json"))
        .cloned()
        .collect();
    for path in item_keys {
        let raw = files.get(&path).expect("exists");
        let mut val: Value =
            serde_json::from_slice(raw).map_err(|e| format!("invalid `{path}`: {e}"))?;
        let before = val.clone();
        rewrite_horizon_item_node(&mut val);
        if val != before {
            files.insert(
                path,
                serde_json::to_vec_pretty(&val).map_err(|e| e.to_string())?,
            );
        }
    }
    Ok(())
}

/// Copies all PNG / `.png.mcmeta` files from `src_prefix` into `dst_prefix`
/// without mutating or deleting the original upstream files.
fn mirror_texture_subtree(
    files: &mut BTreeMap<String, Vec<u8>>,
    src_prefix: &str,
    dst_prefix: &str,
) {
    let pairs: Vec<(String, Vec<u8>)> = files
        .iter()
        .filter(|(k, _)| k.starts_with(src_prefix))
        .map(|(k, v)| {
            let rel = &k[src_prefix.len()..];
            (format!("{dst_prefix}{rel}"), v.clone())
        })
        .collect();
    for (dst, bytes) in pairs {
        files.insert(dst, bytes);
    }
}

/// Materializes standalone baked part models (all 5 cable tiers × 17 colors × center/connection +
/// 6 P2P tunnel variants) with concrete textures and zero `_color_`/`_channels_`/`_type_` placeholders.
fn generate_baked_part_models(files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    for tier in ["glass", "covered", "smart", "dense_covered", "dense_smart"] {
        for shape in ["center", "connection"] {
            let tmpl_path = format!("assets/ae2/models/part/cable/{tier}/{shape}.json");
            let Some(raw) = files.get(&tmpl_path) else {
                continue;
            };
            let tmpl: Value =
                serde_json::from_slice(raw).map_err(|e| format!("invalid `{tmpl_path}`: {e}"))?;
            for color in mk_ae2_domain::contracts::AEColor::ALL {
                let color_tex = if color == mk_ae2_domain::contracts::AEColor::Transparent {
                    "transparent"
                } else {
                    color.slug()
                };
                let mut baked = tmpl.clone();
                if let Some(tex) = baked.get_mut("textures").and_then(Value::as_object_mut) {
                    let base_sprite = format!("ae2:part/cable/{tier}/{color_tex}");
                    tex.insert("base".into(), Value::String(base_sprite.clone()));
                    tex.insert("particle".into(), Value::String(base_sprite));
                    if tex.contains_key("channels") {
                        let ch_sprite = if tier == "dense_smart" {
                            "ae2:part/cable/dense_smart/0"
                        } else {
                            "ae2:part/cable/smart/channels_00"
                        };
                        tex.insert("channels".into(), Value::String(ch_sprite.into()));
                    }
                }
                let out_path =
                    format!("assets/ae2/models/part/baked/cable_{tier}_{color_tex}_{shape}.json");
                files.insert(
                    out_path,
                    serde_json::to_vec_pretty(&baked).map_err(|e| e.to_string())?,
                );
            }
        }
    }

    if let Some(raw) = files.get("assets/ae2/models/part/p2p_tunnel_base.json").cloned() {
        let tmpl: Value = serde_json::from_slice(&raw)
            .map_err(|e| format!("invalid `assets/ae2/models/part/p2p_tunnel_base.json`: {e}"))?;
        for kind in ["me", "redstone", "item", "fluid", "fe", "light"] {
            let mut baked = tmpl.clone();
            if let Some(tex) = baked.get_mut("textures").and_then(Value::as_object_mut) {
                tex.insert("type".into(), Value::String(format!("ae2:part/p2p_tunnel_{kind}")));
            }
            files.insert(
                format!("assets/ae2/models/part/baked/p2p_tunnel_{kind}.json"),
                serde_json::to_vec_pretty(&baked).map_err(|e| e.to_string())?,
            );
        }
    }
    Ok(())
}

fn install_optifine_ctm_rules(files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    files.insert(
        "assets/ae2/optifine/ctm/fluix_block/fluix_block.properties".into(),
        b"matchBlocks=ae2:fluix_block\nmethod=ctm_compact\ntiles=ae2:block/fluix_block ae2:block/fluix_block_empty ae2:block/fluix_block_v ae2:block/fluix_block_h ae2:block/fluix_block_center\n"
            .to_vec(),
    );
    Ok(())
}
