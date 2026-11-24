//! GuideME-free compiler for upstream AE2 `guidebook/**/*.md` & `.snbt` 3D assemblies.
//!
//! Compiles upstream Markdown pages and `.snbt` multiblock/cable demos into:
//! - `assets/ae2/knowledge/guide.json` (`mk_acl::knowledge::KnowledgeBook`)
//! - `data/ae2/structure/guide/<slug>.nbt` (verified gzipped MC `26.3` `.nbt` structures)

use mk_acl_domain::engine::Identifier;
use mk_acl_domain::knowledge::{KnowledgeBook, KnowledgeCategory, KnowledgeEntry, KnowledgePage};
use mk_acl_domain::multiblock::{BlockMatcher, BlueprintCell, StructureBlueprint};
use mk_acl_domain::nbt::{encode_blueprint_to_structure_nbt, verify_gzip_nbt};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct GuideCompileReport {
    pub page_count: usize,
    pub structure_count: usize,
}

/// Compiles upstream `guidebook/` into `assets/ae2/knowledge/guide.json` and
/// `data/ae2/structure/guide/*.nbt`, copying non-`.md`/`.snbt` diagram PNGs under
/// `assets/ae2/textures/guide/`.
pub fn compile_upstream_guidebook(
    guidebook_dir: &Path,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<GuideCompileReport, String> {
    if !guidebook_dir.is_dir() {
        return Err(format!(
            "upstream guidebook directory missing: {}",
            guidebook_dir.display()
        ));
    }

    let mut md_files = Vec::new();
    let mut snbt_files = Vec::new();
    let mut png_files = Vec::new();
    walk_dir(guidebook_dir, &mut md_files, &mut snbt_files, &mut png_files)?;
    md_files.sort();
    snbt_files.sort();
    png_files.sort();

    // 1. Compile all `.snbt` assemblies into `data/ae2/structure/guide/<slug>.nbt` and `guide_scenes.json`
    let mut structure_id_by_rel: BTreeMap<String, String> = BTreeMap::new();
    let mut guide_scenes: BTreeMap<String, Vec<([i32; 3], String)>> = BTreeMap::new();
    let mut structure_count = 0usize;
    for snbt_path in &snbt_files {
        let rel = snbt_path
            .strip_prefix(guidebook_dir)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let slug = normalize_structure_slug(&rel);
        let text = fs::read_to_string(snbt_path)
            .map_err(|e| format!("read {}: {e}", snbt_path.display()))?;
        let (nbt_bytes, scene_blocks) = compile_snbt_to_structure_nbt(&slug, &text)
            .map_err(|e| format!("compile `{rel}`: {e}"))?;
        verify_gzip_nbt(&nbt_bytes).map_err(|e| format!("verify NBT `{rel}`: {e}"))?;
        let nbt_path = format!("data/ae2/structure/guide/{slug}.nbt");
        files.insert(nbt_path, nbt_bytes);
        let full_id = format!("ae2:guide/{slug}");
        structure_id_by_rel.insert(rel, full_id.clone());
        guide_scenes.insert(full_id, scene_blocks);
        structure_count += 1;
    }

    // 2. Copy guidebook diagram PNGs (already valid PNGs) under assets/ae2/textures/guide/
    for png_path in &png_files {
        let rel = png_path
            .strip_prefix(guidebook_dir)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let sanitized = rel.to_ascii_lowercase().replace('-', "_");
        let dest = format!("assets/ae2/textures/guide/{sanitized}");
        let bytes = fs::read(png_path).map_err(|e| e.to_string())?;
        files.insert(dest, bytes);
    }

    // 3. Index recipes by output item & build KnowledgeBook + guide_item_topics.json
    let recipe_by_output = index_recipes_by_output(files);
    let mut book = KnowledgeBook::new(
        Identifier::unchecked("ae2:guide"),
        "Applied Energistics 2 Guide",
        "GuideME-free KnowledgeBook compiled from upstream AE2 guidebook",
    );
    let mut categories_seen = BTreeSet::new();
    let mut guide_item_topics: BTreeMap<String, String> = BTreeMap::new();

    for (idx, md_path) in md_files.iter().enumerate() {
        let rel = md_path
            .strip_prefix(guidebook_dir)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let raw = fs::read_to_string(md_path)
            .map_err(|e| format!("read {}: {e}", md_path.display()))?;
        let (title, pos, item_ids, body) = parse_frontmatter_and_body(&raw);

        let cat_slug = rel
            .split('/')
            .next()
            .filter(|s| !s.ends_with(".md"))
            .unwrap_or("general")
            .to_ascii_lowercase()
            .replace('-', "_");
        let cat_id_str = format!("ae2:{cat_slug}");
        if categories_seen.insert(cat_id_str.clone()) {
            book.add_category(KnowledgeCategory {
                id: Identifier::parse(&cat_id_str)?,
                title: title_case_slug(&cat_slug),
                description: format!("AE2 Guidebook — {}", title_case_slug(&cat_slug)),
                icon: Identifier::unchecked("ae2:guide"),
                required_gate: None,
                sort_order: categories_seen.len() as i32,
            });
        }

        let entry_slug = rel
            .trim_end_matches(".md")
            .to_ascii_lowercase()
            .replace('-', "_");
        let entry_id = Identifier::parse(&format!("ae2:{entry_slug}"))?;
        let icon_id = item_ids
            .first()
            .and_then(|s| normalize_ae2_id(s))
            .unwrap_or_else(|| Identifier::unchecked("ae2:controller"));

        for raw_item in &item_ids {
            if let Some(norm_item) = normalize_ae2_id(raw_item) {
                guide_item_topics
                    .entry(norm_item.as_str().to_string())
                    .or_insert_with(|| entry_id.as_str().to_string());
            }
        }

        let mut pages = Vec::new();
        let md_dir = md_path.parent().unwrap_or(guidebook_dir);

        for imp in extract_attr_tags(&body, "ImportStructure", "src") {
            let resolved = resolve_guide_rel(guidebook_dir, md_dir, &imp);
            if let Some(struct_id) = structure_id_by_rel.get(&resolved) {
                pages.push(KnowledgePage::Multiblock3D {
                    structure_id: Identifier::parse(struct_id)?,
                    caption: Some(resolved),
                });
            }
        }
        let mut seen_recipes = BTreeSet::new();
        for item_target in extract_attr_tags(&body, "RecipeFor", "id") {
            let resolved = normalize_ae2_id(&item_target)
                .and_then(|id| recipe_by_output.get(id.as_str()))
                .and_then(|rid| Identifier::parse(rid).ok())
                .or_else(|| normalize_ae2_id(&item_target));
            if let Some(rec_id) = resolved
                && seen_recipes.insert(rec_id.as_str().to_string())
            {
                pages.push(KnowledgePage::Crafting {
                    recipe_id: rec_id,
                    caption: Some(item_target),
                });
            }
        }
        for rec in extract_attr_tags(&body, "Recipe", "id") {
            if let Some(rec_id) = normalize_ae2_id(&rec)
                && seen_recipes.insert(rec_id.as_str().to_string())
            {
                pages.push(KnowledgePage::Crafting {
                    recipe_id: rec_id,
                    caption: Some(rec),
                });
            }
        }

        let clean_text = strip_guide_markup(&body);
        pages.insert(
            0,
            KnowledgePage::Text {
                title: Some(title.clone().unwrap_or_else(|| title_case_slug(&entry_slug))),
                body: clean_text,
            },
        );

        book.add_entry(KnowledgeEntry {
            id: entry_id,
            category_id: Identifier::parse(&cat_id_str)?,
            title: title.unwrap_or_else(|| title_case_slug(&entry_slug)),
            icon: icon_id,
            required_gate: None,
            sort_order: pos.unwrap_or(idx as i32),
            pages,
        });
    }

    files.insert(
        "assets/ae2/knowledge/guide.json".into(),
        serde_json::to_vec_pretty(&book).map_err(|e| e.to_string())?,
    );
    files.insert(
        "assets/ae2/knowledge/guide_scenes.json".into(),
        serde_json::to_vec_pretty(&guide_scenes).map_err(|e| e.to_string())?,
    );
    files.insert(
        "assets/ae2/knowledge/guide_item_topics.json".into(),
        serde_json::to_vec_pretty(&guide_item_topics).map_err(|e| e.to_string())?,
    );

    Ok(GuideCompileReport {
        page_count: md_files.len(),
        structure_count,
    })
}

/// Installs a minimal cleanroom `assets/ae2/knowledge/guide.json` + starter 3D scene
/// when upstream `guidebook/` is absent (`--mode cleanroom`).
pub fn install_cleanroom_guide(files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let book = mk_ae2_domain::build_core_ae2_guide_book();
    files.insert(
        "assets/ae2/knowledge/guide.json".into(),
        serde_json::to_vec_pretty(&book).map_err(|e| e.to_string())?,
    );
    let starter_blocks = vec![
        ([0, 0, 0], "ae2:controller".to_string()),
        ([1, 0, 0], "ae2:fluix_smart_cable".to_string()),
        ([2, 0, 0], "ae2:drive".to_string()),
        ([1, 1, 0], "ae2:terminal".to_string()),
    ];
    let starter_cells: Vec<BlueprintCell> = starter_blocks
        .iter()
        .map(|([x, y, z], id)| BlueprintCell {
            dx: *x,
            dy: *y,
            dz: *z,
            matcher: BlockMatcher::Exact(Identifier::unchecked(id)),
            port_role: None,
        })
        .collect();
    let starter_bp = StructureBlueprint {
        id: Identifier::unchecked("ae2:guide/starter_me_network"),
        cells: starter_cells,
        allow_rotation: false,
    };
    files.insert(
        "data/ae2/structure/guide/starter_me_network.nbt".into(),
        encode_blueprint_to_structure_nbt(&starter_bp)?,
    );

    let mut starter: BTreeMap<String, Vec<([i32; 3], String)>> = BTreeMap::new();
    starter.insert("ae2:guide/starter_me_network".into(), starter_blocks);
    files.insert(
        "assets/ae2/knowledge/guide_scenes.json".into(),
        serde_json::to_vec_pretty(&starter).map_err(|e| e.to_string())?,
    );

    let mut topics: BTreeMap<String, String> = BTreeMap::new();
    for entry in book.entries.values() {
        topics
            .entry(entry.icon.as_str().to_string())
            .or_insert_with(|| entry.id.as_str().to_string());
    }
    if let Some(first_entry) = book.entries.keys().next() {
        for item in [
            "ae2:controller",
            "ae2:drive",
            "ae2:fluix_smart_cable",
            "ae2:terminal",
            "ae2:inscriber",
            "ae2:charger",
            "ae2:me_chest",
        ] {
            topics
                .entry(item.to_string())
                .or_insert_with(|| first_entry.as_str().to_string());
        }
    }
    files.insert(
        "assets/ae2/knowledge/guide_item_topics.json".into(),
        serde_json::to_vec_pretty(&topics).map_err(|e| e.to_string())?,
    );
    Ok(())
}

fn walk_dir(
    dir: &Path,
    mds: &mut Vec<PathBuf>,
    snbts: &mut Vec<PathBuf>,
    pngs: &mut Vec<PathBuf>,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            walk_dir(&path, mds, snbts, pngs)?;
        } else if path.is_file() {
            match path.extension().and_then(|s| s.to_str()) {
                Some("md") => mds.push(path),
                Some("snbt") => snbts.push(path),
                Some("png") => pngs.push(path),
                _ => {}
            }
        }
    }
    Ok(())
}

fn normalize_structure_slug(rel: &str) -> String {
    let stem = rel.strip_suffix(".snbt").unwrap_or(rel);
    let stem = stem.strip_prefix("assets/assemblies/").unwrap_or(stem);
    stem.to_ascii_lowercase()
        .replace('/', "__")
        .replace('-', "_")
}

fn resolve_guide_rel(guidebook_dir: &Path, md_dir: &Path, target: &str) -> String {
    let raw = if let Some(stripped) = target.strip_prefix('/') {
        guidebook_dir.join(stripped)
    } else {
        md_dir.join(target)
    };
    let normalized = lexical_normalize(&raw);
    normalized
        .strip_prefix(guidebook_dir)
        .unwrap_or(&normalized)
        .to_string_lossy()
        .replace('\\', "/")
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut stack = Vec::new();
    for comp in path.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    stack.into_iter().collect()
}

fn parse_frontmatter_and_body(raw: &str) -> (Option<String>, Option<i32>, Vec<String>, String) {
    let normalized = raw.replace("\r\n", "\n");
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return (None, None, Vec::new(), normalized);
    };
    let Some((fm, body)) = rest.split_once("\n---\n") else {
        return (None, None, Vec::new(), normalized);
    };
    let mut title = None;
    let mut pos = None;
    let mut item_ids = Vec::new();
    let mut in_items = false;
    for line in fm.lines() {
        let trimmed = line.trim();
        if let Some(val) = trimmed.strip_prefix("title:") {
            in_items = false;
            let t = val.trim().trim_matches('"').trim_matches('\'').to_string();
            if !t.is_empty() {
                title = Some(t);
            }
        } else if let Some(val) = trimmed.strip_prefix("position:") {
            in_items = false;
            pos = val.trim().parse::<i32>().ok();
        } else if trimmed.starts_with("item_ids:") {
            in_items = true;
        } else if in_items {
            if let Some(item) = trimmed.strip_prefix("- ") {
                let id = item.trim().trim_matches('"').trim_matches('\'').to_string();
                if !id.is_empty() {
                    item_ids.push(id);
                }
            } else if !trimmed.is_empty() {
                in_items = false;
            }
        }
    }
    (title, pos, item_ids, body.to_string())
}

fn extract_attr_tags(body: &str, tag: &str, attr: &str) -> Vec<String> {
    let mut results = Vec::new();
    let needle = format!("<{tag}");
    let attr_needle = format!("{attr}=\"");
    let mut search = body;
    while let Some(start) = search.find(&needle) {
        let after = &search[start + needle.len()..];
        let end = after.find('>').unwrap_or(after.len());
        let fragment = &after[..end];
        if let Some(a_idx) = fragment.find(&attr_needle) {
            let val_start = &fragment[a_idx + attr_needle.len()..];
            if let Some(q_end) = val_start.find('"') {
                results.push(val_start[..q_end].to_string());
            }
        }
        search = &after[end..];
    }
    results
}

fn index_recipes_by_output(files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (path, raw) in files {
        let Some(rel) = path
            .strip_prefix("data/ae2/recipe/")
            .and_then(|s| s.strip_suffix(".json"))
        else {
            continue;
        };
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(raw) else {
            continue;
        };
        let output_id = val
            .get("result")
            .and_then(|r| {
                r.get("id")
                    .and_then(serde_json::Value::as_str)
                    .or_else(|| r.as_str())
            })
            .or_else(|| {
                val.get("output").and_then(|o| {
                    o.get("id")
                        .and_then(serde_json::Value::as_str)
                        .or_else(|| o.as_str())
                })
            });
        let Some(raw_out) = output_id else {
            continue;
        };
        let Some(norm_out) = normalize_ae2_id(raw_out) else {
            continue;
        };
        let recipe_id = format!("ae2:{}", rel.to_ascii_lowercase());
        if let Some(prev) = out.get(norm_out.as_str()) {
            if prev.contains("_alt") && !recipe_id.contains("_alt") {
                out.insert(norm_out.as_str().to_string(), recipe_id);
            }
        } else {
            out.insert(norm_out.as_str().to_string(), recipe_id);
        }
    }
    out
}

fn extract_tag_attr(tag_body: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let idx = tag_body.find(&needle)?;
    let rest = &tag_body[idx + needle.len()..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn strip_guide_markup(body: &str) -> String {
    let normalized = body.replace("\r\n", "\n");
    let mut out = String::with_capacity(normalized.len());
    let mut rest = normalized.as_str();
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after_lt = &rest[lt + 1..];
        if let Some(gt) = after_lt.find('>') {
            let tag_inner = &after_lt[..gt];
            let trimmed = tag_inner.trim();
            let self_closing = trimmed.ends_with('/');
            if self_closing
                && (trimmed.starts_with("ItemLink")
                    || trimmed.starts_with("ItemImage")
                    || trimmed.starts_with("BlockImage"))
                && let Some(id) = extract_tag_attr(trimmed, "id")
            {
                let stem = id.split(':').next_back().unwrap_or(&id);
                out.push('[');
                out.push_str(&title_case_slug(stem));
                out.push(']');
            }
            rest = &after_lt[gt + 1..];
        } else {
            break;
        }
    }
    out.push_str(rest);

    let mut collapsed = String::with_capacity(out.len());
    let mut blank_run = 0usize;
    for line in out.lines() {
        let t = line.trim_end();
        if t.is_empty() {
            blank_run += 1;
            if blank_run <= 1 {
                collapsed.push('\n');
            }
        } else {
            blank_run = 0;
            collapsed.push_str(t);
            collapsed.push('\n');
        }
    }
    collapsed.trim().to_string()
}

fn normalize_ae2_id(raw: &str) -> Option<Identifier> {
    let lower = raw.trim().to_ascii_lowercase();
    let full = if lower.contains(':') {
        lower
    } else {
        format!("ae2:{lower}")
    };
    Identifier::parse(&full).ok()
}

fn title_case_slug(slug: &str) -> String {
    slug.rsplit('/')
        .next()
        .unwrap_or(slug)
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug)]
enum SnbtVal {
    Compound(BTreeMap<String, SnbtVal>),
    List(Vec<SnbtVal>),
    Str(String),
    Int(i64),
    Other,
}

struct SnbtParser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> SnbtParser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            src: s.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.get(self.pos).copied()
    }

    fn parse_val(&mut self) -> Result<SnbtVal, String> {
        match self.peek() {
            Some(b'{') => self.parse_compound(),
            Some(b'[') => self.parse_list(),
            Some(q @ (b'"' | b'\'')) => Ok(SnbtVal::Str(self.parse_quoted(q)?)),
            Some(_) => self.parse_scalar(),
            None => Err("unexpected EOF in SNBT".into()),
        }
    }

    fn parse_compound(&mut self) -> Result<SnbtVal, String> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        loop {
            match self.peek() {
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                Some(b',') => {
                    self.pos += 1;
                }
                Some(_) => {
                    let key = self.parse_key()?;
                    if self.peek() != Some(b':') {
                        return Err(format!("expected `:` after SNBT key `{key}`"));
                    }
                    self.pos += 1;
                    let val = self.parse_val()?;
                    map.insert(key, val);
                }
                None => return Err("unterminated SNBT compound".into()),
            }
        }
        Ok(SnbtVal::Compound(map))
    }

    fn parse_list(&mut self) -> Result<SnbtVal, String> {
        self.pos += 1; // '['
        // Handle typed array prefix `[B;`, `[I;`, `[L;`
        if self.pos + 1 < self.src.len()
            && matches!(self.src[self.pos], b'B' | b'I' | b'L')
            && self.src[self.pos + 1] == b';'
        {
            self.pos += 2;
        }
        let mut items = Vec::new();
        loop {
            match self.peek() {
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                Some(b',') => {
                    self.pos += 1;
                }
                Some(_) => items.push(self.parse_val()?),
                None => return Err("unterminated SNBT list".into()),
            }
        }
        Ok(SnbtVal::List(items))
    }

    fn parse_key(&mut self) -> Result<String, String> {
        match self.peek() {
            Some(q @ (b'"' | b'\'')) => self.parse_quoted(q),
            Some(_) => {
                let start = self.pos;
                while self.pos < self.src.len() {
                    let b = self.src[self.pos];
                    if b == b':' || b.is_ascii_whitespace() {
                        break;
                    }
                    self.pos += 1;
                }
                Ok(String::from_utf8_lossy(&self.src[start..self.pos]).into_owned())
            }
            None => Err("unexpected EOF reading SNBT key".into()),
        }
    }

    fn parse_quoted(&mut self, quote: u8) -> Result<String, String> {
        self.pos += 1;
        let mut bytes: Vec<u8> = Vec::new();
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            self.pos += 1;
            if b == b'\\' && self.pos < self.src.len() {
                let esc = self.src[self.pos];
                self.pos += 1;
                match esc {
                    b'n' => bytes.push(b'\n'),
                    b't' => bytes.push(b'\t'),
                    _ => bytes.push(esc),
                }
            } else if b == quote {
                return String::from_utf8(bytes)
                    .map_err(|e| format!("invalid UTF-8 SNBT string: {e}"));
            } else {
                bytes.push(b);
            }
        }
        Err("unterminated SNBT string".into())
    }

    fn parse_scalar(&mut self) -> Result<SnbtVal, String> {
        let start = self.pos;
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            if matches!(b, b',' | b'}' | b']') || b.is_ascii_whitespace() {
                break;
            }
            self.pos += 1;
        }
        let token = std::str::from_utf8(&self.src[start..self.pos])
            .map_err(|e| format!("invalid UTF-8 SNBT token: {e}"))?;
        let trimmed_num = token.trim_end_matches(['b', 'B', 's', 'S', 'l', 'L']);
        if let Ok(n) = trimmed_num.parse::<i64>() {
            Ok(SnbtVal::Int(n))
        } else {
            Ok(SnbtVal::Other)
        }
    }
}

fn compile_snbt_to_structure_nbt(
    slug: &str,
    snbt: &str,
) -> Result<(Vec<u8>, Vec<([i32; 3], String)>), String> {
    let root = SnbtParser::new(snbt).parse_val()?;
    let SnbtVal::Compound(map) = root else {
        return Err("SNBT root is not a compound".into());
    };
    let Some(SnbtVal::List(entries)) = map.get("data") else {
        return Err("SNBT missing `data` list".into());
    };

    let mut cells = Vec::new();
    let mut scene_blocks = Vec::new();
    for entry in entries {
        let SnbtVal::Compound(block_map) = entry else {
            continue;
        };
        let Some(SnbtVal::List(pos)) = block_map.get("pos") else {
            continue;
        };
        if pos.len() != 3 {
            continue;
        }
        let (SnbtVal::Int(x), SnbtVal::Int(y), SnbtVal::Int(z)) = (&pos[0], &pos[1], &pos[2]) else {
            continue;
        };
        let Some(SnbtVal::Str(state_str)) = block_map.get("state") else {
            continue;
        };
        let raw_id = state_str.split('{').next().unwrap_or(state_str).trim();
        let norm_id = match raw_id {
            "minecraft:chain" => "minecraft:iron_chain",
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | "" => continue,
            other => other,
        };
        if let Ok(id) = Identifier::parse(norm_id) {
            scene_blocks.push(([*x as i32, *y as i32, *z as i32], id.as_str().to_owned()));
            cells.push(BlueprintCell {
                dx: *x as i32,
                dy: *y as i32,
                dz: *z as i32,
                matcher: BlockMatcher::Exact(id),
                port_role: None,
            });
        }
    }

    let bp = StructureBlueprint {
        id: Identifier::parse(&format!("ae2:guide/{slug}"))?,
        cells,
        allow_rotation: false,
    };
    let nbt = encode_blueprint_to_structure_nbt(&bp)?;
    Ok((nbt, scene_blocks))
}
