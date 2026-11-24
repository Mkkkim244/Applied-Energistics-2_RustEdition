//! Deterministic PNG synthesis encoder & parser, Deflate ZIP packager & wire verifier,
//! flat domain stager, and strict Horizon `9f42064` (MC `26.3`) `.hmod`/`.hnmod` validator.

use crate::horizon_schema::{
    BlockDecl, CreativeTabDecl, EntityTypeDecl, FluidDecl, ItemDecl, RENAMED_IN_1_21,
    contains_renamed_legacy_id, fluid_flowing_id, is_valid_mod_id, is_vanilla_id,
    validate_biome_modifier, validate_block_decl, validate_creative_tab_decl,
    validate_entity_type_decl, validate_fluid_decl, validate_item_decl, validate_loot_table_26_3,
    validate_menu_type_decl, validate_mob_effect_decl, validate_recipe_26_3, validate_sign_walls,
    validate_worldgen_feature_26_3, validate_worldgen_placed_feature,
    validate_worldgen_structure_set,
};
use flate2::Compression;
use flate2::read::{DeflateDecoder, ZlibDecoder};
use flate2::write::{DeflateEncoder, ZlibEncoder};
use mk_acl_domain::nbt::verify_gzip_nbt;
use mk_acl_domain::{HORIZON_BASELINE_REV, HORIZON_MIXINS_REV, NATIVE_HOOKS_API_BASELINE};
use mk_ae2_domain::{AE2_MOD_ID, AE2_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const HMOD_MANIFEST_FILENAME: &str = "horizon-mod.toml";
pub const HNMOD_MANIFEST_FILENAME: &str = "horizon-native.json";
pub const MAX_HMOD_MANIFEST_BYTES: usize = 1 << 20;
pub const MAX_HMOD_ENTRIES: usize = u16::MAX as usize;
pub const MAX_HMOD_FILE_BYTES: u64 = 16 << 20;
pub const MAX_HMOD_TOTAL_BYTES: u64 = 512 << 20;
pub const MAX_HNMOD_ENTRIES: usize = 512;
pub const MAX_HNMOD_UNCOMPRESSED_BYTES: u64 = 64 << 20;

pub const ZIP_FLAG_UTF8: u16 = 0x0800;
pub const ZIP_VERSION_NEEDED: u16 = 20;
pub const ZIP_VERSION_MADE_BY_UNIX: u16 = (3u16 << 8) | 20u16;
pub const ZIP_UNIX_REGULAR_FILE_ATTR: u32 = 0o100_644u32 << 16;

const RESERVED_NAMESPACES: [&str; 3] = ["minecraft", "c", "horizon"];

const ALL_CAPABILITIES: [&str; 12] = [
    "game-read",
    "chat",
    "hud",
    "storage",
    "command",
    "registries",
    "ui",
    "render",
    "input",
    "players",
    "world",
    "recipes",
];

const SERVER_ONLY_CAPABILITIES: [&str; 2] = ["players", "world"];
const EXPERIMENTAL_CAPABILITIES: [&str; 4] = ["ui", "render", "input", "recipes"];

const HORIZON_DECL_KINDS: [&str; 7] = [
    "block",
    "item",
    "mob_effect",
    "fluid",
    "creative_tab",
    "entity_type",
    "menu",
];

const ALLOWED_MIXIN_TOP_KEYS: [&str; 10] = [
    "mod",
    "compatibility",
    "api",
    "dependencies",
    "injection",
    "bridge",
    "module",
    "state",
    "crate",
    "post_build",
];

const LEGACY_CHAIN_AND_MODEL_REFS: [&str; 5] = [
    "minecraft:block/chain",
    "block/chain",
    "minecraft:item/chain",
    "item/chain",
    "minecraft:block/template_farmland",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HmodManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    pub api: String,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub namespaces: Vec<String>,
    #[serde(default)]
    pub experimental: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeManifest {
    pub schema: u32,
    pub id: String,
    pub version: String,
    pub game: String,
    pub horizon: String,
    pub mixins: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hooks: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntryMeta {
    pub name: String,
    pub local_flags: u16,
    pub central_flags: u16,
    pub version_made_by: u16,
    pub version_needed: u16,
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub external_file_attributes: u32,
}

impl ZipEntryMeta {
    pub fn unix_mode(&self) -> u32 {
        self.external_file_attributes >> 16
    }
}

pub fn validate_horizon_content_path_syntax(path: &str) -> Result<(), String> {
    if path == HMOD_MANIFEST_FILENAME {
        return Ok(());
    }
    if path == "mod.wasm" || path.ends_with("/mod.wasm") {
        return Err(format!(
            "forbidden WASM entry `{path}`: Horizon 9f42064 rejects `mod.wasm`"
        ));
    }
    let mut parts = path.split('/');
    if !matches!(parts.next(), Some("assets" | "data")) {
        return Err(format!(
            "invalid .hmod entry `{path}`: must be `horizon-mod.toml` or live under `assets/` or `data/`"
        ));
    }
    let mut count = 0usize;
    for part in parts {
        count += 1;
        let chars_ok = part
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b));
        if part.is_empty() || part == "." || part == ".." || !chars_ok {
            return Err(format!(
                "invalid .hmod path segment `{part}` in `{path}` (must be non-empty `[a-z0-9_.-]`)"
            ));
        }
    }
    if count < 2 {
        return Err(format!(
            "invalid .hmod path `{path}`: requires at least `<root>/<namespace>/<file>`"
        ));
    }
    Ok(())
}

pub fn validate_horizon_content_path(
    path: &str,
    mod_id: &str,
    extra_namespaces: &[String],
) -> Result<(), String> {
    validate_horizon_content_path_syntax(path)?;
    if path == HMOD_MANIFEST_FILENAME {
        return Ok(());
    }
    let mut parts = path.splitn(3, '/');
    let (top, namespace, rest) = (
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
    );

    let own = namespace == mod_id;
    let owned = own || extra_namespaces.iter().any(|n| n == namespace);
    let shared = matches!(namespace, "minecraft" | "c");
    let atlas = top == "assets" && namespace == "minecraft" && rest.starts_with("atlases/");
    let allowed = owned || (top == "data" && shared && rest.starts_with("tags/")) || atlas;
    if !allowed {
        return Err(format!(
            "`{path}` violates Horizon namespace fence for mod `{mod_id}`"
        ));
    }

    if !own && top == "data" && rest.starts_with("horizon/") {
        return Err(format!(
            "`{path}`: `horizon/` declarations may only live under `data/{mod_id}/horizon/`"
        ));
    }

    if own
        && top == "data"
        && let Some(decl) = rest.strip_prefix("horizon/")
    {
        let valid_kind = HORIZON_DECL_KINDS.iter().any(|kind| {
            decl.strip_prefix(kind)
                .and_then(|s| s.strip_prefix('/'))
                .and_then(|s| s.strip_suffix(".json"))
                .is_some_and(|stem| {
                    !stem.is_empty() && !stem.starts_with('/') && !stem.ends_with('/')
                })
        });
        if !valid_kind {
            return Err(format!(
                "`{path}`: `data/{mod_id}/horizon/` holds only block/, item/, mob_effect/, fluid/, creative_tab/, entity_type/, menu/*.json"
            ));
        }
    }

    if top == "data" {
        for &(legacy, modern) in &RENAMED_IN_1_21 {
            if rest
                .strip_prefix(legacy)
                .is_some_and(|after| after.starts_with('/'))
            {
                return Err(format!(
                    "`{path}` uses legacy 1.20 plural folder `data/{namespace}/{legacy}/` (MC 26.3 requires `data/{namespace}/{modern}/`)"
                ));
            }
        }
    }

    Ok(())
}

pub fn is_allowed_native_entry(rel: &str) -> bool {
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') || rel.contains(':') {
        return false;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
        return false;
    }
    if rel.ends_with(".rs") || rel.ends_with(".toml") {
        return true;
    }
    let in_data =
        parts.len() >= 2 && (parts[0] == "data" || (parts.len() >= 3 && parts[1] == "data"));
    if in_data {
        return true;
    }
    let name = parts[parts.len() - 1];
    parts.len() <= 2
        && (["README", "LICENSE", "LICENCE", "COPYING", "NOTICE"]
            .iter()
            .any(|p| name.starts_with(p))
            || name == ".gitignore")
}

pub fn validate_hmod_manifest(
    manifest_toml: &str,
    expected_id: &str,
) -> Result<HmodManifest, String> {
    let manifest: HmodManifest = toml::from_str(manifest_toml)
        .map_err(|e| format!("invalid {HMOD_MANIFEST_FILENAME}: {e}"))?;

    if !is_valid_mod_id(&manifest.id) {
        return Err(format!(
            "{HMOD_MANIFEST_FILENAME} `id` `{}` must be `[a-z0-9_]{{1,64}}`",
            manifest.id
        ));
    }
    if manifest.id != expected_id {
        return Err(format!(
            "{HMOD_MANIFEST_FILENAME} `id` must be `{expected_id}`, got `{}`",
            manifest.id
        ));
    }
    if manifest.name.trim().is_empty() {
        return Err(format!("{HMOD_MANIFEST_FILENAME} `name` must not be empty"));
    }
    if manifest.version.trim().is_empty() {
        return Err(format!("{HMOD_MANIFEST_FILENAME} `version` must not be empty"));
    }
    if manifest.api != "0.2" {
        return Err(format!(
            "{HMOD_MANIFEST_FILENAME} `api` must be `0.2` for content mods, got `{}`",
            manifest.api
        ));
    }
    let side = manifest.side.as_deref().unwrap_or("client");
    if !matches!(side, "client" | "both") {
        return Err(format!(
            "{HMOD_MANIFEST_FILENAME} `side` `{side}` is invalid for API 0.2 (allowed: `client`, `both`)"
        ));
    }

    for exp in &manifest.experimental {
        if !ALL_CAPABILITIES.contains(&exp.as_str()) {
            return Err(format!(
                "{HMOD_MANIFEST_FILENAME}: unknown capability `{exp}` in `experimental`"
            ));
        }
    }
    let mut has_registries = false;
    for cap in &manifest.capabilities {
        if !ALL_CAPABILITIES.contains(&cap.as_str()) {
            return Err(format!("{HMOD_MANIFEST_FILENAME}: unknown capability `{cap}`"));
        }
        if SERVER_ONLY_CAPABILITIES.contains(&cap.as_str()) {
            return Err(format!(
                "{HMOD_MANIFEST_FILENAME}: server-only capability `{cap}` is forbidden for API 0.2 content mods"
            ));
        }
        if EXPERIMENTAL_CAPABILITIES.contains(&cap.as_str())
            && !manifest.experimental.iter().any(|e| e == cap)
        {
            return Err(format!(
                "{HMOD_MANIFEST_FILENAME}: experimental capability `{cap}` must also be listed in `experimental`"
            ));
        }
        if cap == "registries" {
            has_registries = true;
        }
    }
    if !has_registries {
        return Err(format!(
            "{HMOD_MANIFEST_FILENAME}: content mods must include `\"registries\"` in `capabilities`"
        ));
    }

    let mut seen_ns = BTreeSet::new();
    for ns in &manifest.namespaces {
        let valid_ns = (1..=64).contains(&ns.len())
            && ns
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b));
        if !valid_ns {
            return Err(format!(
                "{HMOD_MANIFEST_FILENAME}: invalid namespace `{ns}`"
            ));
        }
        if RESERVED_NAMESPACES.contains(&ns.as_str()) {
            return Err(format!(
                "{HMOD_MANIFEST_FILENAME}: reserved namespace `{ns}` cannot be claimed"
            ));
        }
        if ns == &manifest.id {
            return Err(format!(
                "{HMOD_MANIFEST_FILENAME}: namespace `{ns}` duplicates mod `id`"
            ));
        }
        if !seen_ns.insert(ns.as_str()) {
            return Err(format!(
                "{HMOD_MANIFEST_FILENAME}: duplicate namespace `{ns}`"
            ));
        }
    }
    Ok(manifest)
}

const MAX_PNG_DECOMPRESSED_BYTES: usize = 128 << 20;

fn png_pass_layout(
    pass_w: usize,
    pass_h: usize,
    channels: usize,
    bit_depth: usize,
) -> Result<Option<(usize, usize)>, String> {
    if pass_w == 0 || pass_h == 0 {
        return Ok(None);
    }
    let bits_per_row = pass_w
        .checked_mul(channels)
        .and_then(|v| v.checked_mul(bit_depth))
        .ok_or_else(|| "PNG scanline width overflow".to_string())?;
    let row_bytes = bits_per_row.div_ceil(8);
    let scanline_bytes = row_bytes
        .checked_add(1)
        .ok_or_else(|| "PNG scanline stride overflow".to_string())?;
    Ok(Some((pass_h, scanline_bytes)))
}

pub fn parse_png_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    const MAGIC: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.len() < 33 || bytes[0..8] != MAGIC {
        return Err("invalid PNG magic header".into());
    }
    let ihdr_len = u32::from_be_bytes(bytes[8..12].try_into().unwrap());
    if ihdr_len != 13 || &bytes[12..16] != b"IHDR" {
        return Err("PNG missing valid 13-byte IHDR chunk".into());
    }
    let expected_crc = u32::from_be_bytes(bytes[29..33].try_into().unwrap());
    let actual_crc = crc32fast::hash(&bytes[12..29]);
    if expected_crc != actual_crc {
        return Err(format!(
            "PNG IHDR CRC mismatch (expected 0x{expected_crc:08x}, got 0x{actual_crc:08x})"
        ));
    }

    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    if width == 0 || height == 0 || width > 0x7fff_ffff || height > 0x7fff_ffff {
        return Err(format!("invalid PNG dimensions {width}x{height}"));
    }

    let bit_depth = bytes[24];
    let color_type = bytes[25];
    let compression = bytes[26];
    let filter = bytes[27];
    let interlace = bytes[28];

    let channels: usize = match (color_type, bit_depth) {
        (0, 1 | 2 | 4 | 8 | 16) => 1,
        (2, 8 | 16) => 3,
        (3, 1 | 2 | 4 | 8) => 1,
        (4, 8 | 16) => 2,
        (6, 8 | 16) => 4,
        _ => {
            return Err(format!(
                "invalid PNG IHDR parameters (depth={bit_depth}, color={color_type})"
            ));
        }
    };
    if compression != 0 || filter != 0 || interlace > 1 {
        return Err("invalid PNG compression/filter/interlace parameters".into());
    }

    let mut pos = 33usize;
    let mut seen_idat = false;
    let mut seen_iend = false;
    let mut idat_data = Vec::new();

    while pos < bytes.len() {
        if pos + 12 > bytes.len() {
            return Err("truncated PNG chunk header".into());
        }
        let chunk_len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let tag = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(chunk_len)
            .ok_or_else(|| "PNG chunk length overflow".to_string())?;
        let crc_end = data_end
            .checked_add(4)
            .ok_or_else(|| "PNG chunk CRC overflow".to_string())?;
        if crc_end > bytes.len() {
            return Err(format!("truncated PNG chunk `{}`", String::from_utf8_lossy(tag)));
        }
        let chunk_crc = u32::from_be_bytes(bytes[data_end..crc_end].try_into().unwrap());
        let computed = crc32fast::hash(&bytes[pos + 4..data_end]);
        if chunk_crc != computed {
            return Err(format!("PNG chunk `{}` CRC mismatch", String::from_utf8_lossy(tag)));
        }
        if tag == b"IDAT" {
            seen_idat = true;
            idat_data.extend_from_slice(&bytes[data_start..data_end]);
        } else if tag == b"IEND" {
            if chunk_len != 0 {
                return Err("PNG IEND chunk must have length 0".into());
            }
            seen_iend = true;
            pos = crc_end;
            if pos != bytes.len() {
                return Err("trailing bytes after PNG IEND chunk".into());
            }
            break;
        }
        pos = crc_end;
    }

    if !seen_idat || !seen_iend || idat_data.is_empty() {
        return Err("PNG missing IDAT/IEND chunk".into());
    }

    let w = usize::try_from(width).map_err(|_| "PNG width exceeds usize".to_string())?;
    let h = usize::try_from(height).map_err(|_| "PNG height exceeds usize".to_string())?;
    let mut passes: Vec<(usize, usize)> = Vec::new();
    if interlace == 0 {
        if let Some(layout) = png_pass_layout(w, h, channels, bit_depth as usize)? {
            passes.push(layout);
        }
    } else {
        const ADAM7: [(usize, usize, usize, usize); 7] = [
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ];
        for (x0, y0, dx, dy) in ADAM7 {
            let pass_w = if w > x0 { (w - x0).div_ceil(dx) } else { 0 };
            let pass_h = if h > y0 { (h - y0).div_ceil(dy) } else { 0 };
            if let Some(layout) = png_pass_layout(pass_w, pass_h, channels, bit_depth as usize)? {
                passes.push(layout);
            }
        }
    }

    let mut expected_len = 0usize;
    for &(rows, scanline_bytes) in &passes {
        let pass_bytes = rows
            .checked_mul(scanline_bytes)
            .ok_or_else(|| "PNG decompressed size overflow".to_string())?;
        expected_len = expected_len
            .checked_add(pass_bytes)
            .ok_or_else(|| "PNG total decompressed size overflow".to_string())?;
    }
    if expected_len > MAX_PNG_DECOMPRESSED_BYTES {
        return Err("PNG decoded scanline size exceeds limit".into());
    }

    let mut decoder = ZlibDecoder::new(idat_data.as_slice()).take(expected_len as u64 + 1);
    let mut decompressed = Vec::with_capacity(expected_len);
    decoder
        .read_to_end(&mut decompressed)
        .map_err(|e| format!("PNG IDAT zlib decompression error: {e}"))?;
    if decompressed.len() != expected_len {
        return Err(format!(
            "PNG IDAT decoded length {} != expected {expected_len}",
            decompressed.len()
        ));
    }

    let mut offset = 0usize;
    for (rows, scanline_bytes) in passes {
        for _ in 0..rows {
            if decompressed[offset] > 4 {
                return Err(format!("PNG scanline invalid filter {}", decompressed[offset]));
            }
            offset += scanline_bytes;
        }
    }

    Ok((width, height))
}

/// Validates a `.png.mcmeta` metadata object (supports BOTH `animation` strips and `gui.scaling`
/// nine-slice/tile/stretch GUI sprites used by AE2).
fn validate_png_mcmeta(
    rel: &str,
    val: &Value,
    png_dims: &BTreeMap<&str, (u32, u32)>,
) -> Result<(), String> {
    let Some(png_path) = rel.strip_suffix(".mcmeta") else {
        return Ok(());
    };
    if !png_path.ends_with(".png") {
        return Ok(());
    }
    let obj = val
        .as_object()
        .ok_or_else(|| format!("`{rel}` must be a JSON object"))?;
    let dims = png_dims.get(png_path).copied();

    if let Some(anim) = obj.get("animation").and_then(Value::as_object) {
        if let Some(ft) = anim.get("frametime")
            && !ft.as_u64().is_some_and(|v| v >= 1)
        {
            return Err(format!("`{rel}`: `animation.frametime` must be >= 1"));
        }
        if let Some((w, h)) = dims {
            let frame_w = anim
                .get("width")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .unwrap_or(w);
            let frame_h = anim
                .get("height")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .unwrap_or(frame_w);
            if frame_w == 0 || frame_h == 0 || w % frame_w != 0 || h % frame_h != 0 {
                return Err(format!(
                    "`{rel}` backing PNG `{png_path}` dimensions {w}x{h} do not divide by frame {frame_w}x{frame_h}"
                ));
            }
            let frame_count = (w / frame_w) * (h / frame_h);
            if anim.get("interpolate").and_then(Value::as_bool) == Some(true) && frame_count < 2 {
                return Err(format!(
                    "`{rel}` sets `interpolate: true` on single-frame {w}x{h} PNG `{png_path}`"
                ));
            }
        }
        return Ok(());
    }

    if let Some(gui) = obj.get("gui").and_then(Value::as_object) {
        let scaling = gui
            .get("scaling")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("`{rel}`: `gui` metadata missing `scaling` object"))?;
        let stype = scaling
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("`{rel}`: `gui.scaling` missing string `type`"))?;
        if !matches!(stype, "stretch" | "tile" | "nine_slice") {
            return Err(format!(
                "`{rel}`: unsupported `gui.scaling.type` `{stype}`"
            ));
        }
        return Ok(());
    }

    Err(format!(
        "`{rel}` must contain an `animation` or `gui` JSON metadata object"
    ))
}

pub fn validate_hmod_contents(
    expected_id: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    for path in files.keys() {
        if path == "mod.wasm" || path.ends_with("/mod.wasm") {
            return Err(format!(
                "forbidden WASM entry `{path}` in `.hmod` `{expected_id}`"
            ));
        }
    }
    let manifest_bytes = files
        .get(HMOD_MANIFEST_FILENAME)
        .ok_or_else(|| format!("missing `{HMOD_MANIFEST_FILENAME}`"))?;
    if manifest_bytes.len() > MAX_HMOD_MANIFEST_BYTES {
        return Err(format!(
            "`{HMOD_MANIFEST_FILENAME}` exceeds {MAX_HMOD_MANIFEST_BYTES} bytes"
        ));
    }
    let manifest_str = std::str::from_utf8(manifest_bytes)
        .map_err(|e| format!("invalid UTF-8 in `{HMOD_MANIFEST_FILENAME}`: {e}"))?;
    let manifest = validate_hmod_manifest(manifest_str, expected_id)?;

    if files.len() > MAX_HMOD_ENTRIES {
        return Err(format!(
            "`.hmod` entry count {} exceeds ZIP32 limit {MAX_HMOD_ENTRIES}",
            files.len()
        ));
    }
    let mut total_content_bytes = 0u64;
    for (rel, bytes) in files {
        validate_horizon_content_path(rel, expected_id, &manifest.namespaces)?;
        if rel != HMOD_MANIFEST_FILENAME {
            let len = bytes.len() as u64;
            if len > MAX_HMOD_FILE_BYTES {
                return Err(format!(
                    "`{rel}` size {len} exceeds per-file limit {MAX_HMOD_FILE_BYTES}"
                ));
            }
            total_content_bytes = total_content_bytes
                .checked_add(len)
                .ok_or_else(|| "`.hmod` total byte size overflow".to_string())?;
            if total_content_bytes > MAX_HMOD_TOTAL_BYTES {
                return Err(format!(
                    "`.hmod` total content bytes {total_content_bytes} exceeds limit {MAX_HMOD_TOTAL_BYTES}"
                ));
            }
        }
    }

    let mut parsed_json: BTreeMap<&str, Value> = BTreeMap::new();
    let mut png_dims: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    let mut own_en_us: Option<Map<String, Value>> = None;
    let mut own_zh_cn: Option<Map<String, Value>> = None;

    for (rel, bytes) in files {
        if rel.ends_with(".json") || rel.ends_with(".mcmeta") {
            let val: Value = serde_json::from_slice(bytes)
                .map_err(|e| format!("invalid JSON in `{rel}`: {e}"))?;
            parsed_json.insert(rel.as_str(), val);
        } else if rel.ends_with(".png") {
            let dims =
                parse_png_dimensions(bytes).map_err(|e| format!("invalid PNG `{rel}`: {e}"))?;
            png_dims.insert(rel.as_str(), dims);
        } else if rel.ends_with(".nbt") && is_under_data_subfolder(rel, "structure") {
            verify_gzip_nbt(bytes).map_err(|e| format!("invalid NBT structure `{rel}`: {e}"))?;
        }
    }

    for (&rel, val) in &parsed_json {
        if rel.ends_with(".png.mcmeta") {
            validate_png_mcmeta(rel, val, &png_dims)?;
        }
    }

    let own_en_path = format!("assets/{expected_id}/lang/en_us.json");
    let own_zh_path = format!("assets/{expected_id}/lang/zh_cn.json");
    for (&rel, val) in &parsed_json {
        if is_under_assets_subfolder(rel, "lang") {
            let obj = val
                .as_object()
                .ok_or_else(|| format!("lang file `{rel}` must be a JSON object"))?;
            for (k, v) in obj {
                if !v.is_string() {
                    return Err(format!(
                        "lang file `{rel}` key `{k}` value must be a string"
                    ));
                }
            }
            if rel == own_en_path {
                own_en_us = Some(obj.clone());
            } else if rel == own_zh_path {
                own_zh_cn = Some(obj.clone());
            }
        } else if is_under_assets_subfolder(rel, "blockstates") {
            validate_blockstate_26_3(rel, val)?;
        } else if is_under_assets_subfolder(rel, "models") {
            validate_model_26_3(rel, val)?;
        } else if is_under_data_subfolder(rel, "advancement") {
            validate_advancement_26_3(rel, val)?;
        }
    }

    let horizon_prefix = format!("data/{expected_id}/horizon/");
    let mut block_entries: Vec<(String, &str, &[u8])> = Vec::new();
    let mut item_entries: Vec<(String, &str, &[u8])> = Vec::new();
    let mut mob_effect_entries: Vec<(String, String, &str, &[u8])> = Vec::new();
    let mut fluid_entries: Vec<(String, &str, &[u8])> = Vec::new();
    let mut creative_tab_entries: Vec<(String, &str, &[u8])> = Vec::new();
    let mut entity_type_entries: Vec<(String, &str, &[u8])> = Vec::new();
    let mut menu_entries: Vec<(String, &str, &[u8])> = Vec::new();

    for (rel, bytes) in files {
        let Some(sub) = rel.strip_prefix(&horizon_prefix) else {
            continue;
        };
        if let Some(stem) = sub.strip_prefix("block/").and_then(|s| s.strip_suffix(".json")) {
            block_entries.push((format!("{expected_id}:{stem}"), rel.as_str(), bytes));
        } else if let Some(stem) = sub.strip_prefix("item/").and_then(|s| s.strip_suffix(".json")) {
            item_entries.push((format!("{expected_id}:{stem}"), rel.as_str(), bytes));
        } else if let Some(stem) = sub
            .strip_prefix("mob_effect/")
            .and_then(|s| s.strip_suffix(".json"))
        {
            mob_effect_entries.push((
                format!("{expected_id}:{stem}"),
                stem.to_string(),
                rel.as_str(),
                bytes,
            ));
        } else if let Some(stem) = sub.strip_prefix("fluid/").and_then(|s| s.strip_suffix(".json")) {
            fluid_entries.push((format!("{expected_id}:{stem}"), rel.as_str(), bytes));
        } else if let Some(stem) = sub
            .strip_prefix("creative_tab/")
            .and_then(|s| s.strip_suffix(".json"))
        {
            creative_tab_entries.push((format!("{expected_id}:{stem}"), rel.as_str(), bytes));
        } else if let Some(stem) = sub
            .strip_prefix("entity_type/")
            .and_then(|s| s.strip_suffix(".json"))
        {
            entity_type_entries.push((format!("{expected_id}:{stem}"), rel.as_str(), bytes));
        } else if let Some(stem) = sub.strip_prefix("menu/").and_then(|s| s.strip_suffix(".json")) {
            menu_entries.push((format!("{expected_id}:{stem}"), rel.as_str(), bytes));
        }
    }

    let mut declared_blocks: BTreeMap<String, BlockDecl> = BTreeMap::new();
    let mut declared_items: BTreeSet<String> = BTreeSet::new();
    let mut standalone_items: BTreeMap<String, ItemDecl> = BTreeMap::new();
    let mut declared_fluids: BTreeMap<String, FluidDecl> = BTreeMap::new();
    let mut declared_tabs: Vec<(String, CreativeTabDecl)> = Vec::new();
    let mut declared_entities: Vec<(String, EntityTypeDecl)> = Vec::new();
    let mut declared_mob_effect_stems: Vec<(String, String)> = Vec::new();

    for (id, rel, bytes) in block_entries {
        let decl = validate_block_decl(&id, bytes).map_err(|e| format!("`{rel}`: {e}"))?;
        if decl.item {
            declared_items.insert(id.clone());
        }
        declared_blocks.insert(id, decl);
    }

    for (id, rel, bytes) in item_entries {
        let decl = validate_item_decl(&id, bytes).map_err(|e| format!("`{rel}`: {e}"))?;
        if !declared_items.insert(id.clone()) {
            return Err(format!(
                "`{rel}`: item `{id}` collides with block `{id}` (which already generates a block-item with `item: true`)"
            ));
        }
        standalone_items.insert(id, decl);
    }

    for (id, stem, rel, bytes) in mob_effect_entries {
        validate_mob_effect_decl(&id, bytes).map_err(|e| format!("`{rel}`: {e}"))?;
        declared_mob_effect_stems.push((stem, rel.to_string()));
    }

    for (id, rel, bytes) in fluid_entries {
        let decl = validate_fluid_decl(&id, bytes).map_err(|e| format!("`{rel}`: {e}"))?;
        declared_fluids.insert(id, decl);
    }

    for (id, rel, bytes) in creative_tab_entries {
        let decl = validate_creative_tab_decl(&id, bytes).map_err(|e| format!("`{rel}`: {e}"))?;
        declared_tabs.push((rel.to_string(), decl));
    }

    for (id, rel, bytes) in entity_type_entries {
        let decl = validate_entity_type_decl(&id, bytes).map_err(|e| format!("`{rel}`: {e}"))?;
        declared_entities.push((rel.to_string(), decl));
    }

    for (id, rel, bytes) in menu_entries {
        validate_menu_type_decl(&id, bytes).map_err(|e| format!("`{rel}`: {e}"))?;
    }

    let own_ns_prefix = format!("{expected_id}:");
    validate_sign_walls(&declared_blocks)?;

    for (id, item) in &standalone_items {
        if let Some(pb) = &item.place_block
            && pb.starts_with(&own_ns_prefix)
            && !declared_blocks.contains_key(pb)
        {
            return Err(format!(
                "item `{id}`: `place_block` `{pb}` is not a declared block of `{expected_id}`"
            ));
        }
        if let Some(rem) = &item.crafting_remainder
            && !is_vanilla_id(rem)
            && !declared_items.contains(rem)
        {
            return Err(format!(
                "item `{id}`: `crafting_remainder` `{rem}` is neither vanilla nor a declared item"
            ));
        }
    }

    let mut fluid_ids_seen: BTreeSet<String> = BTreeSet::new();
    for (id, fluid) in &declared_fluids {
        let flowing = fluid_flowing_id(id);
        if !fluid_ids_seen.insert(id.clone()) || !fluid_ids_seen.insert(flowing) {
            return Err(format!("duplicate fluid id around `{id}`"));
        }
        if let Some(bucket) = &fluid.bucket {
            if !declared_items.contains(bucket) {
                return Err(format!(
                    "fluid `{id}`: `bucket` `{bucket}` is not a declared item"
                ));
            }
            if fluid.block.is_none() {
                return Err(format!(
                    "fluid `{id}`: `bucket` requires `block` to also be specified"
                ));
            }
        }
        if let Some(blk_id) = &fluid.block {
            let blk = declared_blocks.get(blk_id).ok_or_else(|| {
                format!("fluid `{id}`: `block` `{blk_id}` is not a declared block")
            })?;
            if blk.template != fluid.template {
                return Err(format!(
                    "fluid `{id}`: `block` template must match fluid template `{}`",
                    fluid.template
                ));
            }
        }
    }

    let item_desc_prefix = format!("assets/{expected_id}/items/");
    let has_item_descriptors = parsed_json
        .keys()
        .any(|rel| rel.starts_with(&item_desc_prefix) && rel.ends_with(".json"));
    if has_item_descriptors {
        for (&rel, val) in &parsed_json {
            if rel.starts_with(&item_desc_prefix)
                && rel.ends_with(".json")
                && let Some(bad) = contains_unsupported_ae2_item_feature(val)
            {
                return Err(format!(
                    "`{rel}` contains unsupported foreign item descriptor feature `{bad}`"
                ));
            }
        }
    }

    for (rel, tab) in &declared_tabs {
        if tab.icon.starts_with(&own_ns_prefix) && !declared_items.contains(&tab.icon) {
            return Err(format!(
                "`{rel}`: creative_tab `icon` `{}` is not a declared item of `{expected_id}`",
                tab.icon
            ));
        }
        if let Some(en) = &own_en_us
            && !en.get(&tab.title).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
        {
            return Err(format!(
                "`{rel}`: `{own_en_path}` missing non-empty creative_tab title `{}`",
                tab.title
            ));
        }
        if let Some(zh) = &own_zh_cn
            && !zh.get(&tab.title).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
        {
            return Err(format!(
                "`{rel}`: `{own_zh_path}` missing non-empty creative_tab title `{}`",
                tab.title
            ));
        }
        for item in &tab.items {
            if item.starts_with(&own_ns_prefix) && !declared_items.contains(item) {
                return Err(format!(
                    "`{rel}`: creative_tab item `{item}` is not a declared item of `{expected_id}`"
                ));
            }
            if has_item_descriptors
                && let Some(stem) = item.strip_prefix(&own_ns_prefix)
            {
                let desc_path = format!("{item_desc_prefix}{stem}.json");
                let Some(desc_val) = parsed_json.get(desc_path.as_str()) else {
                    return Err(format!(
                        "`{rel}`: creative_tab item `{item}` missing descriptor `{desc_path}`"
                    ));
                };
                if desc_val
                    .get("model")
                    .and_then(|m| m.get("type"))
                    .and_then(Value::as_str)
                    == Some("minecraft:empty")
                {
                    return Err(format!(
                        "`{rel}`: creative_tab item `{item}` uses invisible `minecraft:empty` model in `{desc_path}`"
                    ));
                }
            }
        }
    }

    let mut thrown_items_seen: BTreeSet<&str> = BTreeSet::new();
    for (rel, ent) in &declared_entities {
        if !ent.is_living() {
            let item = ent
                .item
                .as_deref()
                .ok_or_else(|| format!("`{rel}`: thrown entity_type missing `item`"))?;
            if !declared_items.contains(item) {
                return Err(format!(
                    "`{rel}`: thrown entity_type `item` `{item}` is not a declared item"
                ));
            }
            if !thrown_items_seen.insert(item) {
                return Err(format!(
                    "`{rel}`: thrown entity_type `item` `{item}` is already claimed (must be 1:1 unique)"
                ));
            }
        }
    }

    for (stem, rel) in &declared_mob_effect_stems {
        let icon_path = format!("assets/{expected_id}/textures/mob_effect/{stem}.png");
        let &(w, h) = png_dims
            .get(icon_path.as_str())
            .ok_or_else(|| format!("`{rel}`: missing mob_effect icon `{icon_path}`"))?;
        if (w, h) != (18, 18) {
            return Err(format!(
                "`{rel}`: mob_effect icon `{icon_path}` must be 18x18 PNG"
            ));
        }
        let lang_key = format!("effect.{expected_id}.{stem}");
        let en = own_en_us.as_ref().ok_or_else(|| {
            format!("`{rel}`: missing `{own_en_path}` for lang key `{lang_key}`")
        })?;
        if !en.get(&lang_key).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()) {
            return Err(format!(
                "`{rel}`: `{own_en_path}` missing non-empty lang key `{lang_key}`"
            ));
        }
        if let Some(zh) = &own_zh_cn
            && !zh.get(&lang_key).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
        {
            return Err(format!(
                "`{rel}`: `{own_zh_path}` missing non-empty lang key `{lang_key}`"
            ));
        }
    }

    for (&rel, val) in &parsed_json {
        if is_under_data_subfolder(rel, "loot_table") {
            validate_loot_table_26_3(rel, val)?;
        } else if is_under_data_subfolder(rel, "recipe") {
            validate_recipe_26_3(rel, val)?;
        } else if is_under_data_nested(rel, "worldgen/feature")
            || is_under_data_nested(rel, "worldgen/configured_feature")
        {
            validate_worldgen_feature_26_3(rel, val)?;
        } else if is_under_data_nested(rel, "worldgen/placed_feature") {
            validate_worldgen_placed_feature(rel, val)?;
        } else if is_under_data_nested(rel, "neoforge/biome_modifier")
            || is_under_data_nested(rel, "forge/biome_modifier")
        {
            validate_biome_modifier(rel, val)?;
        } else if is_under_data_nested(rel, "worldgen/structure_set") {
            validate_worldgen_structure_set(rel, val)?;
        } else if is_under_data_subfolder(rel, "tags") {
            validate_tag_file(rel, val)?;
        }
    }

    Ok(())
}

fn is_under_assets_subfolder(rel: &str, folder: &str) -> bool {
    let mut parts = rel.splitn(3, '/');
    let (Some("assets"), Some(_ns), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    rest.strip_prefix(folder)
        .is_some_and(|after| after.starts_with('/'))
}

fn is_under_data_subfolder(rel: &str, folder: &str) -> bool {
    let mut parts = rel.splitn(3, '/');
    let (Some("data"), Some(_ns), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    rest.strip_prefix(folder)
        .is_some_and(|after| after.starts_with('/'))
}

fn is_under_data_nested(rel: &str, nested: &str) -> bool {
    let mut parts = rel.splitn(3, '/');
    let (Some("data"), Some(_ns), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    rest.strip_prefix(nested)
        .is_some_and(|after| after.starts_with('/'))
}

fn contains_legacy_asset_ref(val: &Value) -> Option<&'static str> {
    match val {
        Value::String(s) => LEGACY_CHAIN_AND_MODEL_REFS
            .iter()
            .find_map(|&old| (s == old).then_some(old)),
        Value::Array(arr) => arr.iter().find_map(contains_legacy_asset_ref),
        Value::Object(map) => map.values().find_map(contains_legacy_asset_ref),
        _ => None,
    }
}

fn contains_unsupported_ae2_item_feature(val: &Value) -> Option<&'static str> {
    const UNSUPPORTED: &[&str] = &[
        "ae2:facade",
        "ae2:color_applicator",
        "ae2:memory_card_identity",
        "ae2:meteorite_compass",
        "ae2:color",
        "ae2:storage_cell_state",
        "ae2:portable_cell_color",
        "ae2:energy_fill_level",
    ];
    match val {
        Value::Object(map) => {
            for key in ["type", "property"] {
                if let Some(s) = map.get(key).and_then(Value::as_str)
                    && let Some(&found) = UNSUPPORTED.iter().find(|&&u| u == s)
                {
                    return Some(found);
                }
            }
            map.values()
                .find_map(contains_unsupported_ae2_item_feature)
        }
        Value::Array(arr) => arr
            .iter()
            .find_map(contains_unsupported_ae2_item_feature),
        _ => None,
    }
}

fn validate_blockstate_apply(rel: &str, val: &Value) -> Result<(), String> {
    match val {
        Value::Array(arr) => {
            for item in arr {
                validate_blockstate_apply(rel, item)?;
            }
            Ok(())
        }
        Value::Object(obj) => {
            for axis in ["x", "y", "z"] {
                if let Some(rot) = obj.get(axis)
                    && !(rot.is_i64() || rot.is_u64())
                {
                    return Err(format!(
                        "blockstate `{rel}`: `{axis}` rotation must be a JSON integer"
                    ));
                }
            }
            if let Some(w) = obj.get("weight")
                && !w.as_u64().is_some_and(|n| n >= 1)
            {
                return Err(format!(
                    "blockstate `{rel}`: `weight` must be a positive JSON integer"
                ));
            }
            if let Some(uv) = obj.get("uvlock")
                && !uv.is_boolean()
            {
                return Err(format!(
                    "blockstate `{rel}`: `uvlock` must be a JSON boolean"
                ));
            }
            Ok(())
        }
        _ => Err(format!(
            "blockstate `{rel}`: variant/apply entry must be an object or array"
        )),
    }
}

fn validate_blockstate_26_3(rel: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val).or_else(|| contains_legacy_asset_ref(val)) {
        return Err(format!(
            "blockstate `{rel}` contains legacy MC 1.20/1.21 reference `{old}`"
        ));
    }
    let obj = val
        .as_object()
        .ok_or_else(|| format!("blockstate `{rel}` must be a JSON object"))?;
    if let Some(variants) = obj.get("variants").and_then(Value::as_object) {
        for apply in variants.values() {
            validate_blockstate_apply(rel, apply)?;
        }
    }
    if let Some(multipart) = obj.get("multipart").and_then(Value::as_array) {
        for part in multipart {
            if let Some(apply) = part.get("apply") {
                validate_blockstate_apply(rel, apply)?;
            }
        }
    }
    Ok(())
}

fn validate_model_26_3(rel: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val).or_else(|| contains_legacy_asset_ref(val)) {
        return Err(format!(
            "model `{rel}` contains legacy MC 1.20/1.21 reference `{old}`"
        ));
    }
    if !val.is_object() {
        return Err(format!("model `{rel}` must be a JSON object"));
    }
    Ok(())
}

fn validate_advancement_26_3(rel: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val) {
        return Err(format!(
            "advancement `{rel}` contains renamed legacy id `{old}`"
        ));
    }
    if let Some(criteria) = val.get("criteria").and_then(Value::as_object) {
        for (name, crit) in criteria {
            if crit.get("trigger").and_then(Value::as_str) == Some("minecraft:enter_block")
                && crit
                    .get("conditions")
                    .and_then(Value::as_object)
                    .is_some_and(|c| c.contains_key("block"))
            {
                return Err(format!(
                    "advancement `{rel}` criterion `{name}`: `minecraft:enter_block` uses legacy `block` (requires `blocks`)"
                ));
            }
        }
    }
    Ok(())
}

fn validate_tag_file(rel: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val) {
        return Err(format!("tag `{rel}` contains renamed legacy id `{old}`"));
    }
    let obj = val
        .as_object()
        .ok_or_else(|| format!("tag `{rel}` must be a JSON object"))?;
    if let Some(replace) = obj.get("replace")
        && !replace.is_boolean()
    {
        return Err(format!("tag `{rel}`: `replace` must be a boolean"));
    }
    let values = obj
        .get("values")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("tag `{rel}` missing `values` array"))?;
    for entry in values {
        let valid = match entry {
            Value::String(s) => !s.is_empty(),
            Value::Object(m) => m
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty()),
            _ => false,
        };
        if !valid {
            return Err(format!(
                "tag `{rel}`: invalid tag value entry (expected string or object with `id`)"
            ));
        }
    }
    Ok(())
}

pub fn write_and_pack_hmod(
    expected_id: &str,
    files: &BTreeMap<String, Vec<u8>>,
    out_content_dir: Option<&Path>,
    out_zip: &Path,
) -> Result<usize, String> {
    validate_hmod_contents(expected_id, files)?;
    let zip_bytes = build_zip(files)?;

    if let Some(content_dir) = out_content_dir {
        if content_dir.exists() {
            fs::remove_dir_all(content_dir).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(content_dir).map_err(|e| e.to_string())?;
        for (rel, bytes) in files {
            let dest = content_dir.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(&dest, bytes).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
    }

    if let Some(parent) = out_zip.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(out_zip, zip_bytes).map_err(|e| e.to_string())?;
    Ok(files.len())
}

fn is_40_char_lower_hex(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn validate_hnmod_files(
    expected_id: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    if files.len() > MAX_HNMOD_ENTRIES {
        return Err(format!(
            "native bundle has {} entries, exceeding Horizon limit {MAX_HNMOD_ENTRIES}",
            files.len()
        ));
    }

    let mut total_uncompressed = 0u64;
    for (path, bytes) in files {
        if path == "mod.wasm" || path.ends_with("/mod.wasm") {
            return Err(format!(
                "forbidden WASM entry `{path}` in native bundle `{expected_id}`"
            ));
        }
        if path.is_empty()
            || path.starts_with('/')
            || path.contains('\\')
            || path.contains(':')
            || path
                .split('/')
                .any(|seg| seg.is_empty() || seg == "." || seg == "..")
        {
            return Err(format!("unsafe path `{path}` in native bundle"));
        }
        total_uncompressed = total_uncompressed
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| "native bundle uncompressed byte count overflow".to_string())?;
        if total_uncompressed > MAX_HNMOD_UNCOMPRESSED_BYTES {
            return Err(format!(
                "native bundle expands to {total_uncompressed} bytes, exceeding 64 MiB"
            ));
        }
    }

    let manifest_bytes = files
        .get(HNMOD_MANIFEST_FILENAME)
        .ok_or_else(|| format!("missing `{HNMOD_MANIFEST_FILENAME}`"))?;
    let native: NativeManifest = serde_json::from_slice(manifest_bytes)
        .map_err(|e| format!("invalid `{HNMOD_MANIFEST_FILENAME}`: {e}"))?;

    if native.schema != 1
        || !is_valid_mod_id(&native.id)
        || native.id != expected_id
        || native.version.trim().is_empty()
        || native.game.trim().is_empty()
        || !is_40_char_lower_hex(&native.horizon)
        || !is_40_char_lower_hex(&native.mixins)
        || native.hooks == Some(0)
    {
        return Err(format!("invalid `{HNMOD_MANIFEST_FILENAME}` fields"));
    }

    let expected_prefix = format!("mixins/{expected_id}/");
    for path in files.keys() {
        if path == HNMOD_MANIFEST_FILENAME {
            continue;
        }
        let rest = path.strip_prefix(&expected_prefix).ok_or_else(|| {
            format!("unexpected native entry `{path}` (expected under `{expected_prefix}`)")
        })?;
        if !is_allowed_native_entry(rest) {
            return Err(format!(
                "disallowed entry in `{expected_id}.hnmod`: `{path}`"
            ));
        }
    }

    let mixin_toml_path = format!("mixins/{expected_id}/horizon-mixin.toml");
    let mixin_bytes = files
        .get(&mixin_toml_path)
        .ok_or_else(|| format!("missing `{mixin_toml_path}`"))?;
    let mixin_str = std::str::from_utf8(mixin_bytes)
        .map_err(|e| format!("invalid UTF-8 in `{mixin_toml_path}`: {e}"))?;
    let mixin_val: toml::Value =
        toml::from_str(mixin_str).map_err(|e| format!("invalid `{mixin_toml_path}`: {e}"))?;
    let mixin_tbl = mixin_val
        .as_table()
        .ok_or_else(|| format!("`{mixin_toml_path}` must be a TOML table"))?;

    if mixin_tbl.contains_key("injection") {
        return Err(format!(
            "ARCHITECTURE VIOLATION: `{mixin_toml_path}` MUST have ZERO `[[injection]]` entries!"
        ));
    }
    if mixin_tbl.contains_key("crate") {
        return Err(format!(
            "ARCHITECTURE VIOLATION: `{mixin_toml_path}` MUST have ZERO `[[crate]]` entries!"
        ));
    }
    if mixin_tbl.contains_key("shader_asset") {
        return Err(format!(
            "ARCHITECTURE VIOLATION: `{mixin_toml_path}` MUST have ZERO `[[shader_asset]]` entries!"
        ));
    }
    for key in mixin_tbl.keys() {
        if !ALLOWED_MIXIN_TOP_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "`{mixin_toml_path}` contains forbidden/unknown top-level key `{key}`"
            ));
        }
    }

    let mod_tbl = mixin_tbl
        .get("mod")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("`{mixin_toml_path}` missing `[mod]` table"))?;
    if mod_tbl.get("id").and_then(toml::Value::as_str) != Some(native.id.as_str())
        || mod_tbl.get("version").and_then(toml::Value::as_str) != Some(native.version.as_str())
    {
        return Err(format!(
            "`{mixin_toml_path}` `[mod]` must match `{HNMOD_MANIFEST_FILENAME}` id/version"
        ));
    }

    let compat_tbl = mixin_tbl
        .get("compatibility")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("`{mixin_toml_path}` missing `[compatibility]` table"))?;
    if compat_tbl
        .get("horizon_revision")
        .and_then(toml::Value::as_str)
        != Some(native.horizon.as_str())
    {
        return Err(format!(
            "`{mixin_toml_path}` `[compatibility].horizon_revision` must match `{HNMOD_MANIFEST_FILENAME}` horizon"
        ));
    }

    let api_tbl = mixin_tbl
        .get("api")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("`{mixin_toml_path}` missing `[api]` table"))?;
    if api_tbl.len() != 1 || api_tbl.get("path").and_then(toml::Value::as_str) != Some("api") {
        return Err(format!(
            "`{mixin_toml_path}` `[api]` must contain ONLY `path = \"api\"`"
        ));
    }

    if expected_id == AE2_MOD_ID {
        let mk_acl_dep = mixin_tbl
            .get("dependencies")
            .and_then(toml::Value::as_table)
            .and_then(|d| d.get("mk_acl"))
            .and_then(toml::Value::as_str);
        if mk_acl_dep != Some("^0.1") {
            return Err(format!(
                "`{mixin_toml_path}` must declare `[dependencies] mk_acl = \"^0.1\"`"
            ));
        }
    }

    Ok(())
}

/// Checks flat `crates/mk-ae2-domain/src/*.rs` staging invariants and returns the staged files
/// (`mod.rs` + sibling `*.rs` files).
pub fn collect_staged_domain_files(domain_src_dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut domain_entries: Vec<_> = fs::read_dir(domain_src_dir)
        .map_err(|e| format!("{}: {e}", domain_src_dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    domain_entries.sort_by_key(|e| e.file_name());

    let mut staged = BTreeMap::new();
    for entry in domain_entries {
        let path = entry.path();
        if path.is_dir() {
            return Err(format!(
                "STAGING INVARIANT VIOLATION: subdirectory `{}` is forbidden inside `crates/mk-ae2-domain/src/`",
                path.display()
            ));
        }
        if !path.is_file() || path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().into_owned();
        let src = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        if fname == "lib.rs" {
            if src.lines().nth(8) != Some("pub use mk_acl_domain as acl;") {
                return Err(
                    "mk-ae2-domain/src/lib.rs line 9 must be verbatim `pub use mk_acl_domain as acl;`"
                        .into(),
                );
            }
            let bridged = src.replace(
                "pub use mk_acl_domain as acl;",
                "pub use mk_acl::domain as acl;",
            );
            staged.insert("mod.rs".to_string(), bridged.into_bytes());
        } else {
            for (lineno, line) in src.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if code.contains("crate::") || code.contains("mk_acl_domain::") {
                    return Err(format!(
                        "STAGING INVARIANT VIOLATION in `{}:{}`: use `super::acl::...` or `super::<sibling>::...`, never `crate::` or `mk_acl_domain::`",
                        fname,
                        lineno + 1
                    ));
                }
            }
            staged.insert(fname, src.into_bytes());
        }
    }
    if !staged.contains_key("mod.rs") {
        return Err("crates/mk-ae2-domain/src/lib.rs not found".into());
    }
    Ok(staged)
}

pub fn build_ae2_hnmod_to(workspace_root: &Path, out_dir: &Path) -> Result<(PathBuf, usize), String> {
    let native_dir = workspace_root.join("mods/ae2_native");
    let domain_src_dir = workspace_root.join("crates/mk-ae2-domain/src");
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    let native_manifest = NativeManifest {
        schema: 1,
        id: AE2_MOD_ID.to_string(),
        version: AE2_VERSION.to_string(),
        game: "26.3".to_string(),
        horizon: HORIZON_BASELINE_REV.to_string(),
        mixins: HORIZON_MIXINS_REV.to_string(),
        hooks: Some(NATIVE_HOOKS_API_BASELINE),
    };
    files.insert(
        HNMOD_MANIFEST_FILENAME.into(),
        serde_json::to_vec_pretty(&native_manifest).map_err(|e| e.to_string())?,
    );

    collect_dir(&native_dir, &native_dir, "mixins/ae2", &mut files)?;

    for (fname, bytes) in collect_staged_domain_files(&domain_src_dir)? {
        files.insert(format!("mixins/ae2/api/src/domain/{fname}"), bytes);
    }

    validate_hnmod_files(AE2_MOD_ID, &files)?;

    let zip_bytes = build_zip(&files)?;
    fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let out_path = out_dir.join("ae2.hnmod");
    fs::write(&out_path, zip_bytes).map_err(|e| e.to_string())?;
    Ok((out_path, files.len()))
}

pub fn build_ae2_hnmod(workspace_root: &Path) -> Result<(PathBuf, usize), String> {
    build_ae2_hnmod_to(workspace_root, &workspace_root.join("target/horizon-mod"))
}

fn collect_dir(
    dir: &Path,
    base: &Path,
    prefix: &str,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == "target" || name_str == "Cargo.lock" || name_str == "domain" {
            continue;
        }
        if path.is_dir() {
            collect_dir(&path, base, prefix, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            out.insert(format!("{prefix}/{rel}"), bytes);
        }
    }
    Ok(())
}

pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > 0x7fff_ffff || height > 0x7fff_ffff {
        return Err(format!("invalid PNG dimensions {width}x{height}"));
    }
    let expected_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "PNG RGBA buffer overflow".to_string())?;
    if rgba.len() != expected_len {
        return Err(format!(
            "invalid RGBA buffer length: expected {expected_len}, got {}",
            rgba.len()
        ));
    }

    let mut out = Vec::new();
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8);
    ihdr.push(6);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    write_png_chunk(&mut out, b"IHDR", &ihdr);

    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((height as usize) * (1 + row_bytes));
    for y in 0..height as usize {
        raw.push(0);
        let row = y * row_bytes;
        raw.extend_from_slice(&rgba[row..row + row_bytes]);
    }
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::best());
    zlib.write_all(&raw).map_err(|e| e.to_string())?;
    let idat = zlib.finish().map_err(|e| e.to_string())?;
    write_png_chunk(&mut out, b"IDAT", &idat);
    write_png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

fn write_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(tag);
    hasher.update(data);
    out.extend_from_slice(&hasher.finalize().to_be_bytes());
}

pub fn build_zip(files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    if files.len() > MAX_HMOD_ENTRIES {
        return Err(format!(
            "ZIP entry count {} exceeds ZIP32 limit {MAX_HMOD_ENTRIES}",
            files.len()
        ));
    }

    let mut buf = Vec::new();
    let mut central = Vec::new();

    for (name, data) in files {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| format!("ZIP entry name too long: `{name}`"))?;
        let uncomp_len = u32::try_from(data.len())
            .map_err(|_| format!("ZIP entry `{name}` exceeds 4 GiB ZIP32 limit"))?;

        let crc = crc32fast::hash(data);
        let mut deflater = DeflateEncoder::new(Vec::new(), Compression::default());
        deflater.write_all(data).map_err(|e| e.to_string())?;
        let compressed = deflater.finish().map_err(|e| e.to_string())?;
        let (method, payload): (u16, &[u8]) = if compressed.len() < data.len() {
            (8, &compressed)
        } else {
            (0, data)
        };
        let comp_len = u32::try_from(payload.len())
            .map_err(|_| format!("ZIP compressed entry `{name}` exceeds 4 GiB"))?;
        let local_offset = u32::try_from(buf.len())
            .map_err(|_| "ZIP local header offset exceeds 4 GiB".to_string())?;

        buf.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        buf.extend_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        buf.extend_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
        buf.extend_from_slice(&method.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0x5421u16.to_le_bytes());
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&comp_len.to_le_bytes());
        buf.extend_from_slice(&uncomp_len.to_le_bytes());
        buf.extend_from_slice(&name_len.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(payload);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&ZIP_VERSION_MADE_BY_UNIX.to_le_bytes());
        central.extend_from_slice(&ZIP_VERSION_NEEDED.to_le_bytes());
        central.extend_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x5421u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&comp_len.to_le_bytes());
        central.extend_from_slice(&uncomp_len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&ZIP_UNIX_REGULAR_FILE_ATTR.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = u32::try_from(buf.len())
        .map_err(|_| "ZIP central directory offset exceeds 4 GiB".to_string())?;
    let cd_size = u32::try_from(central.len())
        .map_err(|_| "ZIP central directory size exceeds 4 GiB".to_string())?;
    let count =
        u16::try_from(files.len()).map_err(|_| "ZIP entry count exceeds u16::MAX".to_string())?;
    buf.extend_from_slice(&central);

    buf.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&cd_size.to_le_bytes());
    buf.extend_from_slice(&cd_offset.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    Ok(buf)
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, String> {
    let slice = buf
        .get(off..off + 2)
        .ok_or_else(|| format!("ZIP truncated reading u16 at offset {off}"))?;
    Ok(u16::from_le_bytes(slice.try_into().unwrap()))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, String> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| format!("ZIP truncated reading u32 at offset {off}"))?;
    Ok(u32::from_le_bytes(slice.try_into().unwrap()))
}

fn parse_zip_inner(archive: &[u8], extract_payloads: bool) -> Result<(Vec<ZipEntryMeta>, BTreeMap<String, Vec<u8>>), String> {
    if archive.len() < 22 {
        return Err("ZIP archive shorter than 22-byte EOCD".into());
    }
    let search_start = archive.len().saturating_sub(22 + 65_535);
    let mut eocd_off = None;
    for off in (search_start..=archive.len() - 22).rev() {
        if read_u32_le(archive, off)? == 0x0605_4b50 {
            let comment_len = read_u16_le(archive, off + 20)? as usize;
            if off + 22 + comment_len == archive.len() {
                eocd_off = Some(off);
                break;
            }
        }
    }
    let eocd_off =
        eocd_off.ok_or_else(|| "ZIP missing End of Central Directory record".to_string())?;

    let disk_num = read_u16_le(archive, eocd_off + 4)?;
    let cd_disk = read_u16_le(archive, eocd_off + 6)?;
    let disk_entries = read_u16_le(archive, eocd_off + 8)?;
    let total_entries = read_u16_le(archive, eocd_off + 10)?;
    if disk_num != 0 || cd_disk != 0 || disk_entries != total_entries {
        return Err("multi-disk ZIP archives are unsupported".into());
    }
    let cd_size = read_u32_le(archive, eocd_off + 12)? as usize;
    let cd_offset = read_u32_le(archive, eocd_off + 16)? as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| "ZIP central directory bounds overflow".to_string())?;
    if cd_end != eocd_off {
        return Err("ZIP central directory does not end immediately at EOCD".into());
    }

    let mut pos = cd_offset;
    let mut entries = Vec::with_capacity(total_entries as usize);
    let mut seen_names = BTreeSet::new();
    let mut payloads = BTreeMap::new();

    for idx in 0..total_entries {
        if pos + 46 > cd_end || read_u32_le(archive, pos)? != 0x0201_4b50 {
            return Err(format!("ZIP invalid central directory header #{idx}"));
        }
        let version_made_by = read_u16_le(archive, pos + 4)?;
        let version_needed = read_u16_le(archive, pos + 6)?;
        let central_flags = read_u16_le(archive, pos + 8)?;
        let method = read_u16_le(archive, pos + 10)?;
        let crc32 = read_u32_le(archive, pos + 16)?;
        let compressed_size = read_u32_le(archive, pos + 20)?;
        let uncompressed_size = read_u32_le(archive, pos + 24)?;
        let name_len = read_u16_le(archive, pos + 28)? as usize;
        let extra_len = read_u16_le(archive, pos + 30)? as usize;
        let comment_len = read_u16_le(archive, pos + 32)? as usize;
        let external_file_attributes = read_u32_le(archive, pos + 38)?;
        let local_offset = read_u32_le(archive, pos + 42)? as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > cd_end {
            return Err(format!("ZIP central directory entry #{idx} overflows CD"));
        }
        let name = std::str::from_utf8(&archive[name_start..name_end])
            .map_err(|e| format!("ZIP entry #{idx} non-UTF-8 name: {e}"))?
            .to_string();
        if !seen_names.insert(name.clone()) {
            return Err(format!("ZIP archive contains duplicate entry `{name}`"));
        }

        if local_offset + 30 > cd_offset || read_u32_le(archive, local_offset)? != 0x0403_4b50 {
            return Err(format!("ZIP entry `{name}` invalid local header"));
        }
        let local_flags = read_u16_le(archive, local_offset + 6)?;
        let local_method = read_u16_le(archive, local_offset + 8)?;
        let local_crc = read_u32_le(archive, local_offset + 14)?;
        let local_comp = read_u32_le(archive, local_offset + 18)?;
        let local_uncomp = read_u32_le(archive, local_offset + 22)?;
        let local_name_len = read_u16_le(archive, local_offset + 26)? as usize;
        let local_extra_len = read_u16_le(archive, local_offset + 28)? as usize;

        let local_name_start = local_offset + 30;
        let local_name_end = local_name_start + local_name_len;
        let payload_start = local_name_end + local_extra_len;
        let payload_end = payload_start
            .checked_add(local_comp as usize)
            .ok_or_else(|| format!("ZIP entry `{name}` payload size overflow"))?;
        if payload_end > cd_offset {
            return Err(format!("ZIP entry `{name}` payload overflows central directory"));
        }
        let local_name = std::str::from_utf8(&archive[local_name_start..local_name_end])
            .map_err(|e| format!("ZIP local entry non-UTF-8 name: {e}"))?;
        if local_name != name
            || local_method != method
            || local_crc != crc32
            || local_comp != compressed_size
            || local_uncomp != uncompressed_size
        {
            return Err(format!("ZIP local/central header mismatch on `{name}`"));
        }

        let payload = &archive[payload_start..payload_end];
        let decompressed: Vec<u8> = match method {
            0 => {
                if payload.len() != uncompressed_size as usize {
                    return Err(format!("ZIP stored entry `{name}` size mismatch"));
                }
                payload.to_vec()
            }
            8 => {
                let mut decoder = DeflateDecoder::new(payload);
                let mut out = Vec::with_capacity(uncompressed_size as usize);
                decoder
                    .read_to_end(&mut out)
                    .map_err(|e| format!("ZIP deflate error on `{name}`: {e}"))?;
                if out.len() != uncompressed_size as usize {
                    return Err(format!("ZIP deflated entry `{name}` length mismatch"));
                }
                out
            }
            other => {
                return Err(format!("ZIP entry `{name}` unsupported method {other}"));
            }
        };
        let actual_crc = crc32fast::hash(&decompressed);
        if actual_crc != crc32 {
            return Err(format!(
                "ZIP entry `{name}` CRC32 mismatch (expected 0x{crc32:08x}, got 0x{actual_crc:08x})"
            ));
        }
        if extract_payloads {
            payloads.insert(name.clone(), decompressed);
        }

        entries.push(ZipEntryMeta {
            name,
            local_flags,
            central_flags,
            version_made_by,
            version_needed,
            method,
            crc32,
            compressed_size,
            uncompressed_size,
            external_file_attributes,
        });
        pos = next_pos;
    }

    if pos != cd_end {
        return Err("ZIP central directory has trailing unparsed bytes".into());
    }
    Ok((entries, payloads))
}

pub fn inspect_zip_entries(archive: &[u8]) -> Result<Vec<ZipEntryMeta>, String> {
    Ok(parse_zip_inner(archive, false)?.0)
}

pub fn read_zip_entries(archive: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    Ok(parse_zip_inner(archive, true)?.1)
}

pub fn verify_zip_wire_format(archive: &[u8]) -> Result<usize, String> {
    let entries = inspect_zip_entries(archive)?;
    for entry in &entries {
        if entry.local_flags != ZIP_FLAG_UTF8 || entry.central_flags != ZIP_FLAG_UTF8 {
            return Err(format!(
                "ZIP entry `{}` flags missing UTF-8 bit 0x{:04x}",
                entry.name, ZIP_FLAG_UTF8
            ));
        }
        if entry.version_made_by != ZIP_VERSION_MADE_BY_UNIX {
            return Err(format!(
                "ZIP entry `{}` version_made_by 0x{:04x} != 0x{:04x}",
                entry.name, entry.version_made_by, ZIP_VERSION_MADE_BY_UNIX
            ));
        }
        if entry.external_file_attributes != ZIP_UNIX_REGULAR_FILE_ATTR {
            return Err(format!(
                "ZIP entry `{}` external_file_attributes != Unix 0o100644",
                entry.name
            ));
        }
    }
    Ok(entries.len())
}

/// Validates a packed `.hmod` ZIP archive on disk for wire format and Horizon Content API 0.2 rules.
pub fn validate_hmod_archive(expected_id: &str, archive_bytes: &[u8]) -> Result<usize, String> {
    let verified_count = verify_zip_wire_format(archive_bytes)?;
    let files = read_zip_entries(archive_bytes)?;
    validate_hmod_contents(expected_id, &files)?;
    Ok(verified_count)
}

/// Validates a packed `.hnmod` ZIP archive on disk for wire format and Horizon native rules.
pub fn validate_hnmod_archive(expected_id: &str, archive_bytes: &[u8]) -> Result<usize, String> {
    let verified_count = verify_zip_wire_format(archive_bytes)?;
    let files = read_zip_entries(archive_bytes)?;
    validate_hnmod_files(expected_id, &files)?;
    Ok(verified_count)
}

/// Builds standalone Simplified Chinese resource-pack patch `ae2-zh_cn-patch.zip`
/// from the merged `assets/ae2/lang/zh_cn.json` inside `ae2.hmod`.
pub fn build_zh_cn_patch_from_hmod(
    hmod_path: &Path,
    out_zip: &Path,
) -> Result<(PathBuf, usize), String> {
    let hmod_raw = fs::read(hmod_path)
        .map_err(|e| format!("failed to read {}: {e}", hmod_path.display()))?;
    let hmod_files = read_zip_entries(&hmod_raw)?;
    let lang_bytes = hmod_files
        .get("assets/ae2/lang/zh_cn.json")
        .ok_or_else(|| {
            format!(
                "{} is missing assets/ae2/lang/zh_cn.json",
                hmod_path.display()
            )
        })?;
    let lang_val: Value = serde_json::from_slice(lang_bytes)
        .map_err(|e| format!("invalid assets/ae2/lang/zh_cn.json in hmod: {e}"))?;
    let lang_obj = lang_val
        .as_object()
        .ok_or_else(|| "assets/ae2/lang/zh_cn.json must be a JSON object".to_string())?;
    let key_count = lang_obj.len();
    let pretty_lang =
        serde_json::to_vec_pretty(&Value::Object(lang_obj.clone())).map_err(|e| e.to_string())?;

    let pack_meta = serde_json::json!({
        "pack": {
            "min_format": [65, 0],
            "max_format": [99, 99],
            "description": "Applied Energistics 2 简体中文汉化补丁 (Horizon Rust Edition)"
        }
    });
    let pack_meta_bytes = serde_json::to_vec_pretty(&pack_meta).map_err(|e| e.to_string())?;
    let readme = concat!(
        "Applied Energistics 2 (应用能源 2) Horizon Rust Edition 简体中文汉化补丁\n",
        "===================================================================\n\n",
        "1. 将 ae2-zh_cn-patch.zip 放入游戏目录 resourcepacks/ 文件夹。\n",
        "2. 启动游戏并在「选项 -> 资源包」中启用本补丁包（或在 options.txt 加入 resourcePacks:[\"vanilla\",\"file/ae2-zh_cn-patch.zip\"]）。\n",
        "3. 在「选项 -> 语言」中选择「简体中文（中国大陆）」，或确保 options.txt 中为 lang:zh_cn（无引号）。\n",
        "4. 进入游戏后亦可使用指令 /ae2 lang zh_cn | en_us | auto 随时切换 AE2 界面、工具提示、指南书与聊天提示语言。\n",
    );

    let mut patch_files = BTreeMap::new();
    patch_files.insert("pack.mcmeta".to_string(), pack_meta_bytes);
    patch_files.insert("assets/ae2/lang/zh_cn.json".to_string(), pretty_lang);
    patch_files.insert("README_zh_cn.txt".to_string(), readme.as_bytes().to_vec());

    let zip_bytes = build_zip(&patch_files)?;
    if let Some(parent) = out_zip.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(out_zip, zip_bytes).map_err(|e| e.to_string())?;
    Ok((out_zip.to_path_buf(), key_count))
}

/// Validates standalone Simplified Chinese resource pack `ae2-zh_cn-patch.zip`
/// against Horizon 26.3 (`RESOURCE_PACK_FORMAT = (97, 1)`) rules and JSON invariants.
/// Returns `(zip_entry_count, lang_key_count)`.
pub fn validate_zh_cn_patch_archive(archive_bytes: &[u8]) -> Result<(usize, usize), String> {
    let entry_count = verify_zip_wire_format(archive_bytes)?;
    let files = read_zip_entries(archive_bytes)?;

    let meta_bytes = files
        .get("pack.mcmeta")
        .ok_or_else(|| "zh_cn patch archive missing pack.mcmeta".to_string())?;
    let meta: Value = serde_json::from_slice(meta_bytes)
        .map_err(|e| format!("invalid pack.mcmeta JSON: {e}"))?;
    let pack = meta
        .get("pack")
        .and_then(Value::as_object)
        .ok_or_else(|| "pack.mcmeta missing `pack` object".to_string())?;
    if pack.contains_key("supported_formats") {
        return Err("pack.mcmeta must not declare deprecated `supported_formats` for format > 64".into());
    }
    let min_fmt = pack
        .get("min_format")
        .and_then(Value::as_array)
        .ok_or_else(|| "pack.mcmeta missing `pack.min_format` array".to_string())?;
    let max_fmt = pack
        .get("max_format")
        .and_then(Value::as_array)
        .ok_or_else(|| "pack.mcmeta missing `pack.max_format` array".to_string())?;
    let parse_pair = |arr: &[Value], field: &str| -> Result<(i64, i64), String> {
        let major = arr.first().and_then(Value::as_i64).ok_or_else(|| format!("{field}[0] invalid"))?;
        let minor = arr.get(1).and_then(Value::as_i64).unwrap_or(0);
        Ok((major, minor))
    };
    let min_pair = parse_pair(min_fmt, "min_format")?;
    let max_pair = parse_pair(max_fmt, "max_format")?;
    if min_pair.0 < 65 || min_pair > (97, 1) || max_pair < (97, 1) {
        return Err(format!(
            "pack.mcmeta format range {min_pair:?}..={max_pair:?} incompatible with MC 26.3 (97, 1)"
        ));
    }

    let lang_bytes = files
        .get("assets/ae2/lang/zh_cn.json")
        .ok_or_else(|| "zh_cn patch archive missing assets/ae2/lang/zh_cn.json".to_string())?;
    let lang_val: Value = serde_json::from_slice(lang_bytes)
        .map_err(|e| format!("invalid assets/ae2/lang/zh_cn.json: {e}"))?;
    let lang_obj = lang_val
        .as_object()
        .ok_or_else(|| "assets/ae2/lang/zh_cn.json must be a JSON object".to_string())?;
    for (k, v) in lang_obj {
        let Some(s) = v.as_str() else {
            return Err(format!("zh_cn.json key `{k}` value must be a string"));
        };
        if s.trim().is_empty() {
            return Err(format!("zh_cn.json key `{k}` must be non-empty"));
        }
    }

    let readme_bytes = files
        .get("README_zh_cn.txt")
        .ok_or_else(|| "zh_cn patch archive missing README_zh_cn.txt".to_string())?;
    let readme = std::str::from_utf8(readme_bytes)
        .map_err(|e| format!("README_zh_cn.txt is not valid UTF-8: {e}"))?;
    if readme.trim().is_empty() {
        return Err("README_zh_cn.txt must not be empty".into());
    }

    Ok((entry_count, lang_obj.len()))
}
