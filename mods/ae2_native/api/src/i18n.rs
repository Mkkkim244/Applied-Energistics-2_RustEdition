//! Client/server localization helper for AE2 native UI, tooltips, guidebook chrome,
//! and `[AE2]` chat feedback.
//!
//! Resolves active Horizon resource-pack/language entries (`horizon_client::lang`) first
//! when aligned with the client language, falling back to embedded bilingual tables in
//! `api/data/lang/{en_us,zh_cn}.json` and supporting runtime overrides via `/ae2 lang`.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use horizon_client::mod_api::Text;

use crate::domain::contracts::AEColor;

const EN_US_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/lang/en_us.json"));
const ZH_CN_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/lang/zh_cn.json"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LangOverride {
    Auto = 0,
    ZhCn = 1,
    EnUs = 2,
}

impl LangOverride {
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::ZhCn => "zh_cn",
            Self::EnUs => "en_us",
        }
    }
}

static LANG_OVERRIDE: AtomicU8 = AtomicU8::new(LangOverride::Auto as u8);

fn en_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| serde_json::from_str(EN_US_JSON).unwrap_or_default())
}

fn zh_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| serde_json::from_str(ZH_CN_JSON).unwrap_or_default())
}

pub fn set_override(mode: LangOverride) {
    LANG_OVERRIDE.store(mode as u8, Ordering::Release);
}

pub fn current_override() -> LangOverride {
    match LANG_OVERRIDE.load(Ordering::Acquire) {
        1 => LangOverride::ZhCn,
        2 => LangOverride::EnUs,
        _ => LangOverride::Auto,
    }
}

pub fn parse_override(raw: &str) -> Option<LangOverride> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" | "default" | "自动" => Some(LangOverride::Auto),
        "zh_cn" | "zh" | "cn" | "chinese" | "中文" | "简体中文" => Some(LangOverride::ZhCn),
        "en_us" | "en" | "english" | "英文" => Some(LangOverride::EnUs),
        _ => None,
    }
}

pub fn game_lang_code() -> String {
    horizon_client::lang::code()
}

pub fn effective_lang_code() -> String {
    match current_override() {
        LangOverride::Auto => game_lang_code(),
        LangOverride::ZhCn => "zh_cn".to_owned(),
        LangOverride::EnUs => "en_us".to_owned(),
    }
}

pub fn is_zh() -> bool {
    effective_lang_code()
        .to_ascii_lowercase()
        .starts_with("zh")
}

fn game_is_zh_cn() -> bool {
    let code = game_lang_code().to_ascii_lowercase();
    code == "zh_cn" || code.starts_with("zh")
}

/// Returns the raw template string for `key` (before `%s` / `%1$s` substitution).
pub fn tr_template(key: &str) -> String {
    let current_lang = horizon_client::lang::current();
    match current_override() {
        LangOverride::Auto => {
            if let Some(found) = current_lang
                .as_ref()
                .and_then(|l| l.get(key))
                .map(str::to_owned)
            {
                return found;
            }
            if is_zh()
                && let Some(found) = zh_map().get(key)
            {
                return found.clone();
            }
            if let Some(found) = en_map().get(key) {
                return found.clone();
            }
            key.to_owned()
        }
        LangOverride::ZhCn => {
            if game_is_zh_cn()
                && let Some(found) = current_lang
                    .as_ref()
                    .and_then(|l| l.get(key))
                    .map(str::to_owned)
            {
                return found;
            }
            if let Some(found) = zh_map().get(key) {
                return found.clone();
            }
            if let Some(found) = current_lang
                .as_ref()
                .and_then(|l| l.get(key))
                .map(str::to_owned)
            {
                return found;
            }
            en_map().get(key).cloned().unwrap_or_else(|| key.to_owned())
        }
        LangOverride::EnUs => {
            if let Some(found) = en_map().get(key) {
                return found.clone();
            }
            if !game_is_zh_cn()
                && let Some(found) = current_lang
                    .as_ref()
                    .and_then(|l| l.get(key))
                    .map(str::to_owned)
            {
                return found;
            }
            key.to_owned()
        }
    }
}

pub fn tr(key: &str) -> String {
    tr_template(key)
}

/// Formats `%s`, `%1$s`..`%N$s`, `%d`, `%1$d`, and `%%` placeholders cleanly.
pub fn format_template(template: &str, args: &[&str]) -> String {
    let chars: Vec<char> = template.chars().collect();
    let mut out = String::with_capacity(template.len() + args.len() * 8);
    let mut next_arg = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] != '%' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let digits_start = j;
        while j < chars.len() && chars[j].is_ascii_digit() {
            j += 1;
        }
        let mut explicit: Option<usize> = None;
        if j > digits_start && j < chars.len() && chars[j] == '$' {
            explicit = chars[digits_start..j]
                .iter()
                .collect::<String>()
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1));
            j += 1;
        } else {
            j = digits_start;
        }
        match chars.get(j).copied() {
            Some('%') if explicit.is_none() => {
                out.push('%');
                i = j + 1;
            }
            Some('s' | 'd') => {
                let idx = explicit.unwrap_or_else(|| {
                    let cur = next_arg;
                    next_arg += 1;
                    cur
                });
                if let Some(val) = args.get(idx) {
                    out.push_str(val);
                }
                i = j + 1;
            }
            _ => {
                out.push('%');
                i += 1;
            }
        }
    }
    out
}

pub fn tr_fmt(key: &str, args: &[&str]) -> String {
    format_template(&tr_template(key), args)
}

pub fn text(key: &str) -> Text {
    if current_override() == LangOverride::Auto {
        Text::translate_with_fallback(key, &tr_template(key), &[])
    } else {
        Text::literal(tr(key))
    }
}

pub fn text_fmt(key: &str, args: &[&str]) -> Text {
    if current_override() == LangOverride::Auto {
        let fallback = tr_template(key);
        let t_args: Vec<Text> = args.iter().map(|s| Text::literal(*s)).collect();
        Text::translate_with_fallback(key, &fallback, &t_args)
    } else {
        Text::literal(tr_fmt(key, args))
    }
}

/// Resolves an item or block identifier (`ae2:controller`, `minecraft:stone`, etc.)
/// into its localized display name when available.
pub fn item_or_block_name(id: &str) -> String {
    let (ns, path) = id.split_once(':').unwrap_or(("ae2", id));
    let item_key = format!("item.{ns}.{path}");
    let block_key = format!("block.{ns}.{path}");

    let current_lang = horizon_client::lang::current();
    let allow_horizon_lang = match current_override() {
        LangOverride::Auto => true,
        LangOverride::ZhCn => game_is_zh_cn(),
        LangOverride::EnUs => !game_is_zh_cn(),
    };

    if allow_horizon_lang && let Some(ref lang) = current_lang {
        if let Some(name) = lang.get(&item_key).or_else(|| lang.get(&block_key)) {
            return name.to_owned();
        }
    }
    if ns == "ae2" {
        let screen_key = format!("ae2.ui.screen.{path}");
        let resolved = tr(&screen_key);
        if resolved != screen_key {
            return resolved;
        }
    }
    if is_zh() {
        if let Some(name) = zh_map().get(&item_key).or_else(|| zh_map().get(&block_key)) {
            return name.clone();
        }
    } else if let Some(name) = en_map().get(&item_key).or_else(|| en_map().get(&block_key)) {
        return name.clone();
    }
    id.to_owned()
}

/// Maps an AE2 menu/block id (`ae2:crafting_term`, `ae2:inscriber`,
/// `ae2:portable_item_cell_1k`, `ae2:64k_crafting_storage`, etc.) to a clean localized title.
pub fn menu_title(menu_id: &str) -> String {
    let bare = menu_id.strip_prefix("ae2:").unwrap_or(menu_id);
    if bare.ends_with("_crafting_storage") {
        let specific = item_or_block_name(&format!("ae2:{bare}"));
        if !specific.starts_with("ae2:") {
            return specific;
        }
        return tr("ae2.ui.screen.crafting_cpu");
    }
    if bare.starts_with("portable_item_cell_") || bare.starts_with("portable_fluid_cell_") {
        let specific = item_or_block_name(&format!("ae2:{bare}"));
        if !specific.starts_with("ae2:") {
            return specific;
        }
    }
    let norm = match bare {
        "crafting_term" | "crafting_terminal" => "crafting_terminal",
        "pattern_encoding_term" | "pattern_encoding_terminal" => "pattern_encoding_terminal",
        "pattern_access_term" | "pattern_access_terminal" => "pattern_access_terminal",
        "wireless_term" | "wireless_terminal" => "wireless_terminal",
        "wireless_crafting_term" | "wireless_crafting_terminal" => "wireless_crafting_terminal",
        "chest" | "me_chest" => "me_chest",
        other => other,
    };
    let key = format!("ae2.ui.screen.{norm}");
    let localized = tr(&key);
    if localized != key {
        return localized;
    }
    item_or_block_name(menu_id)
}

pub fn color_name(color: AEColor) -> &'static str {
    if is_zh() {
        color.zh_name()
    } else {
        color.en_name()
    }
}

pub fn color_name_by_slug(slug: &str) -> &str {
    if slug == "fluix" || slug == "transparent" {
        return color_name(AEColor::Transparent);
    }
    if let Some(color) = AEColor::ALL.iter().copied().find(|c| c.slug() == slug) {
        return color_name(color);
    }
    slug
}
