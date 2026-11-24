use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use xtask::horizon_schema::{validate_block_decl, validate_menu_type_decl, validate_recipe_26_3};
use xtask::package::{
    HMOD_MANIFEST_FILENAME, HNMOD_MANIFEST_FILENAME, build_zh_cn_patch_from_hmod, build_zip,
    collect_staged_domain_files, encode_png_rgba, is_allowed_native_entry, read_zip_entries,
    validate_hmod_archive, validate_hmod_contents, validate_hnmod_files,
    validate_zh_cn_patch_archive, verify_zip_wire_format,
};

fn minimal_valid_hmod_map() -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    files.insert(
        HMOD_MANIFEST_FILENAME.into(),
        b"id = \"ae2\"\nname = \"AE2\"\nversion = \"0.1.0\"\napi = \"0.2\"\nside = \"both\"\ncapabilities = [\"registries\"]\n"
            .to_vec(),
    );
    files
}

#[test]
fn hmod_rejects_mod_wasm_and_namespace_fence_violations() {
    let mut wasm_map = minimal_valid_hmod_map();
    wasm_map.insert("mod.wasm".into(), b"wasm".to_vec());
    assert!(validate_hmod_contents("ae2", &wasm_map).is_err());

    let mut curios_map = minimal_valid_hmod_map();
    curios_map.insert(
        "data/curios/tags/item/curio.json".into(),
        br#"{"values": []}"#.to_vec(),
    );
    let err = validate_hmod_contents("ae2", &curios_map).unwrap_err();
    assert!(err.contains("namespace fence"), "{err}");

    let mut plural_map = minimal_valid_hmod_map();
    plural_map.insert(
        "data/ae2/recipes/bad.json".into(),
        br#"{"type": "minecraft:crafting_shapeless"}"#.to_vec(),
    );
    let err = validate_hmod_contents("ae2", &plural_map).unwrap_err();
    assert!(err.contains("legacy 1.20 plural folder"), "{err}");
}

#[test]
fn hmod_accepts_both_animation_and_gui_nine_slice_mcmeta() {
    let mut map = minimal_valid_hmod_map();
    let strip = encode_png_rgba(16, 32, &vec![255u8; 16 * 32 * 4]).unwrap();
    let btn = encode_png_rgba(200, 20, &vec![255u8; 200 * 20 * 4]).unwrap();
    map.insert("assets/ae2/textures/block/anim.png".into(), strip);
    map.insert(
        "assets/ae2/textures/block/anim.png.mcmeta".into(),
        br#"{"animation": {"frametime": 5, "interpolate": true}}"#.to_vec(),
    );
    map.insert("assets/ae2/textures/gui/sprites/btn.png".into(), btn);
    map.insert(
        "assets/ae2/textures/gui/sprites/btn.png.mcmeta".into(),
        br#"{"gui": {"scaling": {"type": "nine_slice", "width": 200, "height": 20, "border": 3}}}"#.to_vec(),
    );
    validate_hmod_contents("ae2", &map).expect("both animation and gui.scaling mcmeta should pass");
}

#[test]
fn hnmod_forbids_injection_crate_shader_asset_and_depth2_data() {
    assert!(is_allowed_native_entry("api/data/shaders/ae2_emissive.wgsl"));
    assert!(!is_allowed_native_entry("api/src/data/shaders/bad.wgsl"));

    let mut files = BTreeMap::new();
    files.insert(
        HNMOD_MANIFEST_FILENAME.into(),
        serde_json::to_vec(&json!({
            "schema": 1,
            "id": "ae2",
            "version": "0.1.0",
            "game": "26.3",
            "horizon": "9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0",
            "mixins": "e59da9094f0c2fdda6c627fe9eff22dec6a906f0",
            "hooks": 415
        }))
        .unwrap(),
    );
    files.insert(
        "mixins/ae2/api/Cargo.toml".into(),
        b"[package]\nname = \"mod-ae2\"\nversion = \"0.1.0\"\nedition = \"2024\"\n".to_vec(),
    );
    files.insert("mixins/ae2/api/src/lib.rs".into(), b"pub mod domain;".to_vec());

    // Valid zero-injection manifest
    files.insert(
        "mixins/ae2/horizon-mixin.toml".into(),
        b"[mod]\nid = \"ae2\"\nversion = \"0.1.0\"\n[compatibility]\nhorizon_revision = \"9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0\"\n[dependencies]\nmk_acl = \"^0.1\"\n[api]\npath = \"api\"\n".to_vec(),
    );
    validate_hnmod_files("ae2", &files).expect("clean zero-injection hnmod should pass");

    // [[injection]] MUST fail
    files.insert(
        "mixins/ae2/horizon-mixin.toml".into(),
        b"[mod]\nid = \"ae2\"\nversion = \"0.1.0\"\n[compatibility]\nhorizon_revision = \"9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0\"\n[dependencies]\nmk_acl = \"^0.1\"\n[api]\npath = \"api\"\n[[injection]]\nid = \"bad\"\n".to_vec(),
    );
    assert!(validate_hnmod_files("ae2", &files).is_err());

    // [[crate]] MUST fail
    files.insert(
        "mixins/ae2/horizon-mixin.toml".into(),
        b"[mod]\nid = \"ae2\"\nversion = \"0.1.0\"\n[compatibility]\nhorizon_revision = \"9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0\"\n[dependencies]\nmk_acl = \"^0.1\"\n[api]\npath = \"api\"\n[[crate]]\nname = \"bad\"\n".to_vec(),
    );
    assert!(validate_hnmod_files("ae2", &files).is_err());
}

#[test]
fn schema_checks_strict_limits_and_neoforge_difference() {
    assert!(validate_menu_type_decl("ae2:bad", br#"{"slots": 257}"#).is_err());
    assert!(
        validate_block_decl(
            "ae2:bad",
            br#"{"template": "minecraft:stone", "unknown_key": 1}"#
        )
        .is_err()
    );
    let diff_recipe = json!({
        "type": "minecraft:crafting_shapeless",
        "ingredients": [{
            "neoforge:ingredient_type": "neoforge:difference",
            "base": "#ae2:glass_cable",
            "subtracted": "ae2:fluix_glass_cable"
        }],
        "result": { "id": "ae2:fluix_glass_cable", "count": 1 }
    });
    validate_recipe_26_3("data/ae2/recipe/clean.json", &diff_recipe)
        .expect("neoforge:difference should be accepted");

    let legacy_chain = json!({
        "type": "minecraft:crafting_shapeless",
        "ingredients": ["minecraft:chain"],
        "result": { "id": "ae2:cable_anchor" }
    });
    assert!(validate_recipe_26_3("data/ae2/recipe/bad_chain.json", &legacy_chain).is_err());
}

#[test]
fn zip_wire_format_and_flat_domain_staging_invariants() {
    let map = minimal_valid_hmod_map();
    let zip = build_zip(&map).unwrap();
    assert_eq!(verify_zip_wire_format(&zip).unwrap(), 1);
    assert_eq!(validate_hmod_archive("ae2", &zip).unwrap(), 1);

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let staged = collect_staged_domain_files(&root.join("crates/mk-ae2-domain/src")).unwrap();
    let mod_rs = std::str::from_utf8(staged.get("mod.rs").unwrap()).unwrap();
    assert!(mod_rs.contains("pub use mk_acl::domain as acl;"));
    assert!(!mod_rs.contains("pub use mk_acl_domain as acl;"));

    // Simulate broken temp directory with crate:: violation -> must reject
    let tmp = std::env::temp_dir().join("ae2_flat_stage_check_test");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    fs::write(
        tmp.join("lib.rs"),
        "// 1\n// 2\n// 3\n// 4\n// 5\n// 6\n// 7\n// 8\npub use mk_acl_domain as acl;\npub mod bad;\n",
    )
    .unwrap();
    fs::write(tmp.join("bad.rs"), "use crate::acl::AclBus;\n").unwrap();
    assert!(collect_staged_domain_files(&tmp).is_err());
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn zh_cn_localization_patch_invariants() {
    assert!(is_allowed_native_entry("api/data/lang/en_us.json"));
    assert!(is_allowed_native_entry("api/data/lang/zh_cn.json"));

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    let en_raw = fs::read_to_string(root.join("mods/ae2_native/api/data/lang/en_us.json")).unwrap();
    let zh_raw = fs::read_to_string(root.join("mods/ae2_native/api/data/lang/zh_cn.json")).unwrap();
    let en_val: serde_json::Value = serde_json::from_str(&en_raw).unwrap();
    let zh_val: serde_json::Value = serde_json::from_str(&zh_raw).unwrap();
    let en_obj = en_val.as_object().unwrap();
    let zh_obj = zh_val.as_object().unwrap();

    assert_eq!(en_obj.len(), zh_obj.len(), "en_us and zh_cn key counts must match");
    for (k, ev) in en_obj {
        let es = ev.as_str().unwrap();
        assert!(!es.trim().is_empty(), "en_us key `{k}` is empty");
        let zs = zh_obj
            .get(k)
            .and_then(|v| v.as_str())
            .unwrap_or_else(|| panic!("zh_cn missing key `{k}`"));
        assert!(!zs.trim().is_empty(), "zh_cn key `{k}` is empty");
        assert!(
            zs.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
            "zh_cn key `{k}` = `{zs}` must contain Simplified Chinese characters"
        );
    }

    let tmp = std::env::temp_dir().join("ae2_zh_cn_patch_test");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let mut hmod_map = minimal_valid_hmod_map();
    hmod_map.insert("assets/ae2/lang/zh_cn.json".into(), zh_raw.into_bytes());
    let hmod_path = tmp.join("ae2.hmod");
    fs::write(&hmod_path, build_zip(&hmod_map).unwrap()).unwrap();

    let patch_zip = tmp.join("ae2-zh_cn-patch.zip");
    let (built_path, key_count) = build_zh_cn_patch_from_hmod(&hmod_path, &patch_zip).unwrap();
    assert_eq!(key_count, zh_obj.len());

    let raw_patch = fs::read(&built_path).unwrap();
    let (entry_count, verified_keys) = validate_zh_cn_patch_archive(&raw_patch).unwrap();
    assert_eq!(entry_count, 3);
    assert_eq!(verified_keys, zh_obj.len());

    let entries = read_zip_entries(&raw_patch).unwrap();
    let meta: serde_json::Value = serde_json::from_slice(&entries["pack.mcmeta"]).unwrap();
    assert_eq!(meta["pack"]["min_format"], json!([65, 0]));
    assert_eq!(meta["pack"]["max_format"], json!([99, 99]));
    assert!(meta["pack"].get("supported_formats").is_none());

    let _ = fs::remove_dir_all(&tmp);
}
