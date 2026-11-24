//! Validator and index builder for AE2's `assets/ae2/screens/**/*.json` UI stylesheets.
//!
//! Verifies JSON syntax, `includes` chains, `common/palette.json`, and that every referenced
//! `guis/*.png` or `gui/sprites/*.png` exists in the `.hmod` bundle, while emitting a
//! consolidated `assets/ae2/screen_index.json` without mutating any upstream `screens/*.json`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScreenIndex {
    pub screen_count: usize,
    pub screens: Vec<String>,
    pub referenced_textures: Vec<String>,
    pub palette_keys: Vec<String>,
}

/// Validates all `assets/ae2/screens/**/*.json` entries in `files` and writes
/// `assets/ae2/screen_index.json`.
pub fn pack_screen_index(files: &mut BTreeMap<String, Vec<u8>>) -> Result<ScreenIndex, String> {
    let prefix = "assets/ae2/screens/";
    let screen_paths: Vec<String> = files
        .keys()
        .filter(|p| p.starts_with(prefix) && p.ends_with(".json"))
        .cloned()
        .collect();

    if screen_paths.is_empty() {
        return Err("missing `assets/ae2/screens/**/*.json` UI stylesheets".into());
    }

    let mut palette_keys = Vec::new();
    let palette_path = "assets/ae2/screens/common/palette.json";
    let palette_bytes = files
        .get(palette_path)
        .ok_or_else(|| format!("missing `{palette_path}`"))?;
    let palette_val: Value = serde_json::from_slice(palette_bytes)
        .map_err(|e| format!("invalid `{palette_path}`: {e}"))?;
    if let Some(obj) = palette_val.get("palette").and_then(Value::as_object) {
        palette_keys.extend(obj.keys().cloned());
    }

    let mut referenced_textures = BTreeSet::new();

    for path in &screen_paths {
        let bytes = files.get(path).expect("path exists");
        let val: Value =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid screen `{path}`: {e}"))?;
        let obj = val
            .as_object()
            .ok_or_else(|| format!("screen `{path}` must be a JSON object"))?;

        if path.ends_with("/schema.json") {
            continue;
        }

        if let Some(includes) = obj.get("includes").and_then(Value::as_array) {
            let parent_rel = path
                .strip_prefix(prefix)
                .and_then(|s| s.rsplit_once('/').map(|(d, _)| d))
                .unwrap_or("");
            for inc in includes {
                let inc_str = inc.as_str().ok_or_else(|| {
                    format!("screen `{path}`: `includes` entry must be string")
                })?;
                let candidate_rel = normalize_screen_path(&if parent_rel.is_empty() {
                    format!("{prefix}{inc_str}")
                } else {
                    format!("{prefix}{parent_rel}/{inc_str}")
                });
                let candidate_root = normalize_screen_path(&format!("{prefix}{inc_str}"));
                if !files.contains_key(&candidate_rel) && !files.contains_key(&candidate_root) {
                    return Err(format!(
                        "screen `{path}` includes missing stylesheet `{inc_str}` (checked `{candidate_rel}` and `{candidate_root}`)"
                    ));
                }
            }
        }

        collect_texture_refs(&val, &mut referenced_textures);
    }

    for tex in &referenced_textures {
        let clean = tex.strip_prefix("ae2:").unwrap_or(tex.as_str());
        let tex_path = format!("assets/ae2/textures/{clean}");
        if !files.contains_key(&tex_path) {
            return Err(format!(
                "screen stylesheet references missing texture `{tex_path}`"
            ));
        }
    }

    let index = ScreenIndex {
        screen_count: screen_paths.len(),
        screens: screen_paths,
        referenced_textures: referenced_textures.into_iter().collect(),
        palette_keys,
    };
    files.insert(
        "assets/ae2/screen_index.json".into(),
        serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?,
    );
    Ok(index)
}

fn normalize_screen_path(raw: &str) -> String {
    let mut stack: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    stack.join("/")
}

fn collect_texture_refs(val: &Value, out: &mut BTreeSet<String>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if k == "texture"
                    && let Some(s) = v.as_str()
                    && !s.is_empty()
                {
                    out.insert(s.to_string());
                } else {
                    collect_texture_refs(v, out);
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_texture_refs(v, out);
            }
        }
        _ => {}
    }
}
