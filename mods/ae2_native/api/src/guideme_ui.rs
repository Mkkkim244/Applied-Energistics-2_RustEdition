//! GuideME-free `AE2 Guide` client screen powered by `mk_acl::knowledge::KnowledgeBook`,
//! compiled `assets/ae2/knowledge/{guide,guide_scenes,guide_item_topics}.json`, word-wrapped
//! prose, recipe previews, and `Host::draw_scene` interactive 3D multiblock/cable previews
//! with mouse-drag rotation, multi-page navigation, and real-bounds Y-layer slicing (`guideme_ui.rs`).

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, RwLock};

use horizon_client::mod_api::{
    BlockStateId, BlockStates, Flow, Host, ItemStack as HorizonItemStack, NativeSceneBlock,
    NativeSceneView, ScreenCharTypedPreEvent, ScreenKeyPressedPreEvent,
    ScreenMouseButtonPressedPreEvent, ScreenMouseButtonReleasedPreEvent,
    ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent, ScreenRenderPostEvent,
};

use crate::domain::acl::knowledge::{
    KnowledgeBook, KnowledgeCategory, KnowledgeEntry, KnowledgePage,
};
use crate::domain::build_core_ae2_guide_book;
use crate::domain::native_bridge::{GuideBookUiModel, GuideView};
use crate::screen_renderer::{
    AE2_SCREEN_CLOSE_REQ, AE2_SCREEN_OPEN_REQ, ActiveAe2Ui, ui_session,
};

type SceneBlockList = Vec<([i32; 3], String)>;

#[derive(Default)]
struct GuideCache {
    book: Option<KnowledgeBook>,
    scenes: Option<BTreeMap<String, SceneBlockList>>,
    item_topics: Option<BTreeMap<String, String>>,
    recipe_cache: BTreeMap<String, Option<ParsedGuideRecipe>>,
    model: GuideBookUiModel,
    last_scene_rect: Option<[f32; 4]>,
    last_scene_y_bounds: (i32, i32),
    last_interactive_count: usize,
    dragging_scene: bool,
}

#[derive(Clone, Debug)]
struct ParsedGuideRecipe {
    slots: [Option<String>; 9],
    output: String,
    output_count: u32,
}

fn guide_cache() -> &'static Mutex<GuideCache> {
    static CACHE: OnceLock<Mutex<GuideCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(GuideCache::default()))
}

fn block_states_cache() -> &'static RwLock<Option<BlockStates>> {
    static STATES: OnceLock<RwLock<Option<BlockStates>>> = OnceLock::new();
    STATES.get_or_init(|| RwLock::new(None))
}

fn block_state_id_by_name(host: &dyn Host, name: &str) -> Option<BlockStateId> {
    let needs_load = block_states_cache()
        .read()
        .ok()
        .and_then(|t| t.as_ref().map(|_| ()))
        .is_none();
    if needs_load {
        let loaded = host.block_states();
        if let Ok(mut table) = block_states_cache().write() {
            *table = Some(loaded);
        }
    }
    block_states_cache().read().ok().and_then(|table| {
        table.as_ref().and_then(|states| {
            states
                .iter()
                .find_map(|(id, facts)| (facts.name.as_ref() == name).then_some(id))
        })
    })
}

fn ensure_loaded(host: &dyn Host) -> (KnowledgeBook, BTreeMap<String, SceneBlockList>) {
    if let Ok(g) = guide_cache().lock()
        && let (Some(b), Some(s)) = (&g.book, &g.scenes)
        && g.item_topics.is_some()
    {
        return (b.clone(), s.clone());
    }

    let res = host.client_resources();
    let book: KnowledgeBook = res
        .read("assets/ae2/knowledge/guide.json")
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(build_core_ae2_guide_book);
    let scenes: BTreeMap<String, SceneBlockList> = res
        .read("assets/ae2/knowledge/guide_scenes.json")
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let topics: BTreeMap<String, String> = res
        .read("assets/ae2/knowledge/guide_item_topics.json")
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();

    if let Ok(mut g) = guide_cache().lock() {
        g.book = Some(book.clone());
        g.scenes = Some(scenes.clone());
        g.item_topics = Some(topics);
    }
    (book, scenes)
}

pub fn guide_topic_for_item(host: &dyn Host, item_id: &str) -> Option<String> {
    let _ = ensure_loaded(host);
    guide_cache()
        .lock()
        .ok()
        .and_then(|g| g.item_topics.as_ref()?.get(item_id).cloned())
}

pub fn open_guide(host: &mut dyn Host) {
    if let Ok(mut s) = ui_session().lock() {
        s.active = ActiveAe2Ui::Guide;
    }
    AE2_SCREEN_CLOSE_REQ.store(false, std::sync::atomic::Ordering::Release);
    if !host.mod_screen_open("ae2") {
        AE2_SCREEN_OPEN_REQ.store(true, std::sync::atomic::Ordering::Release);
    }
}

pub fn open_guide_topic(host: &dyn Host, help_topic: &str) {
    let (book, _scenes) = ensure_loaded(host);
    if let Ok(mut g) = guide_cache().lock() {
        let _ = g.model.open_help_topic(&book, help_topic);
    }
    if let Ok(mut s) = ui_session().lock() {
        s.active = ActiveAe2Ui::Guide;
    }
    AE2_SCREEN_CLOSE_REQ.store(false, std::sync::atomic::Ordering::Release);
    AE2_SCREEN_OPEN_REQ.store(true, std::sync::atomic::Ordering::Release);
}

pub fn open_guide_for_item(host: &dyn Host, item_id: &str) -> bool {
    let Some(topic) = guide_topic_for_item(host, item_id) else {
        return false;
    };
    open_guide_topic(host, &topic);
    true
}

fn ingredient_id(v: &serde_json::Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(s.trim_start_matches('#').to_owned());
    }
    if let Some(arr) = v.as_array() {
        return arr.first().and_then(ingredient_id);
    }
    v.get("id")
        .or_else(|| v.get("item"))
        .or_else(|| v.get("tag"))
        .and_then(|x| x.as_str())
        .map(|s| s.trim_start_matches('#').to_owned())
}

fn load_recipe_preview(host: &dyn Host, recipe_id: &str) -> Option<ParsedGuideRecipe> {
    if let Ok(g) = guide_cache().lock()
        && let Some(cached) = g.recipe_cache.get(recipe_id)
    {
        return cached.clone();
    }

    let parsed = (|| {
        let (ns, path) = recipe_id.split_once(':')?;
        let res = host.client_resources();
        let bytes = res
            .read(&format!("data/{ns}/recipe/{path}.json"))
            .or_else(|| res.read(&format!("data/{ns}/recipes/{path}.json")))?;
        let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let rtype = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let mut slots: [Option<String>; 9] = std::array::from_fn(|_| None);

        match rtype {
            "minecraft:crafting_shaped" => {
                let pattern = val.get("pattern")?.as_array()?;
                let keys = val.get("key")?.as_object()?;
                for (row, line_v) in pattern.iter().take(3).enumerate() {
                    let Some(line) = line_v.as_str() else { continue };
                    for (col, ch) in line.chars().take(3).enumerate() {
                        if ch == ' ' {
                            continue;
                        }
                        let ch_s = ch.to_string();
                        if let Some(kv) = keys.get(&ch_s) {
                            slots[row * 3 + col] = ingredient_id(kv);
                        }
                    }
                }
            }
            "minecraft:crafting_shapeless" | "ae2:transform" => {
                if let Some(ings) = val.get("ingredients").and_then(|v| v.as_array()) {
                    for (i, ing) in ings.iter().take(9).enumerate() {
                        slots[i] = ingredient_id(ing);
                    }
                }
            }
            "ae2:inscriber" => {
                if let Some(ings) = val.get("ingredients") {
                    slots[1] = ings.get("top").and_then(ingredient_id);
                    slots[4] = ings.get("middle").and_then(ingredient_id);
                    slots[7] = ings.get("bottom").and_then(ingredient_id);
                }
            }
            "ae2:charger" => {
                slots[4] = val.get("ingredient").and_then(ingredient_id);
            }
            _ => {}
        }

        let res_obj = val.get("result")?;
        let output = ingredient_id(res_obj)?;
        let output_count = res_obj
            .get("count")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1) as u32;
        Some(ParsedGuideRecipe {
            slots,
            output,
            output_count,
        })
    })();

    if let Ok(mut g) = guide_cache().lock() {
        g.recipe_cache.insert(recipe_id.to_owned(), parsed.clone());
    }
    parsed
}

fn is_cjk_breakable(c: char) -> bool {
    matches!(
        c as u32,
        0x3000..=0x303F
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
    )
}

fn is_closing_punct(c: char) -> bool {
    matches!(
        c,
        '，' | '。' | '、' | '；' | '：' | '！' | '？' | '）' | '》' | '】' | '」' | '”'
            | '’' | ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}'
    )
}

fn wrap_paragraph_into(host: &dyn Host, trimmed: &str, max_width: f32, out: &mut Vec<String>) {
    let mut tokens: Vec<String> = Vec::new();
    let mut ascii_buf = String::new();
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !ascii_buf.is_empty() {
                tokens.push(std::mem::take(&mut ascii_buf));
            }
            if let Some(last) = tokens.last_mut()
                && !last.ends_with(' ')
            {
                last.push(' ');
            }
        } else if is_cjk_breakable(ch) {
            if !ascii_buf.is_empty() {
                tokens.push(std::mem::take(&mut ascii_buf));
            }
            if is_closing_punct(ch)
                && let Some(prev) = tokens.last_mut()
            {
                prev.push(ch);
            } else {
                tokens.push(ch.to_string());
            }
        } else if is_closing_punct(ch) && ascii_buf.is_empty()
            && let Some(prev) = tokens.last_mut()
        {
            prev.push(ch);
        } else {
            ascii_buf.push(ch);
        }
    }
    if !ascii_buf.is_empty() {
        tokens.push(ascii_buf);
    }

    let mut current = String::new();
    for tok in tokens {
        let trimmed_tok = tok.trim_end();
        let cand_trim = if current.is_empty() {
            trimmed_tok.to_owned()
        } else {
            format!("{current}{trimmed_tok}")
        };
        if host.text_width(&cand_trim) <= max_width || current.is_empty() {
            if current.is_empty() {
                current = tok;
            } else {
                current.push_str(&tok);
            }
        } else {
            out.push(current.trim_end().to_owned());
            current = tok;
        }
    }
    if !current.trim().is_empty() {
        out.push(current.trim_end().to_owned());
    }
}

fn localized_category_title(cat: &KnowledgeCategory) -> String {
    let bare = cat.id.as_str().strip_prefix("ae2:").unwrap_or(cat.id.as_str());
    let key = format!("ae2.guide.category.{bare}");
    let resolved = crate::i18n::tr(&key);
    if resolved != key {
        resolved
    } else {
        cat.title.clone()
    }
}

fn localized_entry_title(ent: &KnowledgeEntry) -> String {
    if crate::i18n::is_zh() {
        let icon_id = ent.icon.as_str();
        let is_generic = icon_id == "ae2:guide"
            || (icon_id == "ae2:controller" && !ent.id.as_str().contains("controller"));
        if !is_generic {
            let resolved = crate::i18n::item_or_block_name(icon_id);
            if resolved != icon_id {
                return resolved;
            }
        }
        if let Some(leaf) = ent.id.as_str().rsplit('/').next() {
            let guess = format!("ae2:{leaf}");
            let resolved = crate::i18n::item_or_block_name(&guess);
            if resolved != guess {
                return resolved;
            }
        }
    }
    ent.title.clone()
}

fn word_wrap_lines(host: &dyn Host, pages: &[KnowledgePage], max_width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for page in pages {
        if let KnowledgePage::Text { title, body } = page {
            if let Some(t) = title {
                out.push(t.clone());
            }
            for raw_line in body.lines() {
                let trimmed = raw_line.trim();
                if trimmed.is_empty() {
                    if !out.last().is_some_and(String::is_empty) {
                        out.push(String::new());
                    }
                    continue;
                }
                wrap_paragraph_into(host, trimmed, max_width, &mut out);
            }
        }
    }
    out
}

fn wrap_plain_text(host: &dyn Host, text: &str, max_width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if !trimmed.is_empty() {
            wrap_paragraph_into(host, trimmed, max_width, &mut out);
        }
    }
    out
}

fn point_in(mx: f32, my: f32, r: [f32; 4]) -> bool {
    mx >= r[0] && mx <= r[0] + r[2] && my >= r[1] && my <= r[1] + r[3]
}

fn spread_layout(screen_rect: [f32; 4]) -> [f32; 4] {
    let bw = (screen_rect[2] - 32.0).clamp(280.0, 420.0);
    let bh = (screen_rect[3] - 32.0).clamp(200.0, 270.0);
    let bx = screen_rect[0] + (screen_rect[2] - bw) * 0.5;
    let by = screen_rect[1] + (screen_rect[3] - bh) * 0.5;
    [bx.round(), by.round(), bw.round(), bh.round()]
}

pub fn render_guide_screen(host: &dyn Host, event: &mut ScreenRenderPostEvent<'_>) {
    let (book, scenes) = ensure_loaded(host);
    let model = guide_cache()
        .lock()
        .map(|g| g.model.clone())
        .unwrap_or_default();

    let [_, _, rw, rh] = event.screen.rect;
    host.fill(event.batch, [0.0, 0.0, rw, rh], 0x7A_06_09_14);

    let [bx, by, bw, bh] = spread_layout(event.screen.rect);
    let half = (bw - 18.0) * 0.5;
    let left_x = bx + 8.0;
    let right_x = bx + half + 10.0;
    let body_y = by + 26.0;

    // Stylized Fluix-trimmed Guide book panel
    host.fill(event.batch, [bx, by, bw, bh], 0xF5_28_2B_38);
    host.fill(event.batch, [bx + 3.0, by + 3.0, bw - 6.0, bh - 6.0], 0xF5_EC_EA_E4);
    host.fill(event.batch, [bx + half + 7.0, by + 6.0, 2.0, bh - 12.0], 0xD0_9C_98_90);

    // Header: Title, Back, Search, Close
    let guide_title = crate::i18n::tr("ae2.guide.title");
    let back_lbl = crate::i18n::tr("ae2.guide.back");
    let search_placeholder = crate::i18n::tr("ae2.guide.search_placeholder");
    host.text(event.batch, &guide_title, [left_x, by + 8.0], 0x35_2D_64, false);
    host.fill(event.batch, [bx + bw - 56.0, by + 6.0, 24.0, 13.0], 0xE8_48_50_7A);
    host.text(event.batch, &back_lbl, [bx + bw - 53.0, by + 9.0], 0xF5_F5_FA, false);
    host.fill(event.batch, [bx + bw - 26.0, by + 6.0, 18.0, 13.0], 0xE8_9A_2C_38);
    host.text(event.batch, "X", [bx + bw - 20.0, by + 9.0], 0xF5_F5_FA, false);

    // Search field
    host.fill(event.batch, [right_x, by + 6.0, half - 64.0, 13.0], 0xE8_D4_D2_CA);
    let s_label = if model.search_query.is_empty() {
        search_placeholder.as_str()
    } else {
        model.search_query.as_str()
    };
    host.text(event.batch, s_label, [right_x + 4.0, by + 9.0], 0x30_30_40, false);

    let mut scene_rect_opt: Option<[f32; 4]> = None;
    let mut y_bounds = (0i32, 0i32);
    let mut interactive_len = 0usize;

    match &model.view {
        GuideView::Index => {
            if !model.search_query.trim().is_empty() {
                let hits = model.search_entries(&book);
                for (i, (_cat, eid, title)) in
                    hits.into_iter().skip(model.list_scroll).take(12).enumerate()
                {
                    let disp = book
                        .entries
                        .values()
                        .find(|e| e.id.as_str() == eid)
                        .map(localized_entry_title)
                        .unwrap_or_else(|| title.to_owned());
                    host.text(
                        event.batch,
                        &disp,
                        [left_x + 4.0, body_y + (i as f32) * 14.0],
                        0x26_48_7A,
                        false,
                    );
                }
            } else {
                let mut cats: Vec<_> = book.categories.values().collect();
                cats.sort_by_key(|c| c.sort_order);
                for (i, cat) in cats.into_iter().skip(model.list_scroll).take(12).enumerate() {
                    let y = body_y + (i as f32) * 16.0;
                    let icon = HorizonItemStack::new(cat.icon.as_str(), 1);
                    host.gui_draw_item(event.batch, &icon, [left_x, y - 2.0]);
                    let cat_title = localized_category_title(cat);
                    host.text(event.batch, &cat_title, [left_x + 20.0, y + 2.0], 0x2A_2E_44, false);
                }
                let subtitle = crate::i18n::tr("ae2.guide.subtitle");
                for (i, line) in wrap_plain_text(host, &subtitle, half - 16.0)
                    .into_iter()
                    .enumerate()
                {
                    host.text(
                        event.batch,
                        &line,
                        [right_x + 4.0, body_y + 4.0 + (i as f32) * 11.0],
                        0x50_54_68,
                        false,
                    );
                }
            }
        }
        GuideView::Category(cat_id) => {
            let mut entries: Vec<_> = book
                .entries
                .values()
                .filter(|e| e.category_id.as_str() == cat_id)
                .collect();
            entries.sort_by_key(|e| e.sort_order);
            for (i, ent) in entries.into_iter().skip(model.list_scroll).take(12).enumerate() {
                let y = body_y + (i as f32) * 16.0;
                let icon = HorizonItemStack::new(ent.icon.as_str(), 1);
                host.gui_draw_item(event.batch, &icon, [left_x, y - 2.0]);
                let ent_title = localized_entry_title(ent);
                host.text(event.batch, &ent_title, [left_x + 20.0, y + 2.0], 0x2A_2E_44, false);
            }
        }
        GuideView::Search => {
            for (i, (_cat, eid, title)) in model
                .search_entries(&book)
                .into_iter()
                .skip(model.list_scroll)
                .take(12)
                .enumerate()
            {
                let disp = book
                    .entries
                    .values()
                    .find(|e| e.id.as_str() == eid)
                    .map(localized_entry_title)
                    .unwrap_or_else(|| title.to_owned());
                host.text(
                    event.batch,
                    &disp,
                    [left_x + 4.0, body_y + (i as f32) * 14.0],
                    0x26_48_7A,
                    false,
                );
            }
        }
        GuideView::Entry {
            cat_id: _,
            entry_id,
            page_idx,
        } => {
            if let Some(entry) = book.entries.values().find(|e| e.id.as_str() == entry_id) {
                let ent_title = localized_entry_title(entry);
                host.text(event.batch, &ent_title, [left_x, body_y], 0x35_2D_64, false);

                // Left page: cleanly word-wrapped prose across all Text pages (scrollable)
                let wrapped = word_wrap_lines(host, &entry.pages, (half - 10.0).max(80.0));
                let max_lines = ((bh - 58.0) / 11.0).floor().max(8.0) as usize;
                for (li, line) in wrapped
                    .iter()
                    .skip(model.list_scroll)
                    .take(max_lines)
                    .enumerate()
                {
                    if !line.is_empty() {
                        host.text(
                            event.batch,
                            line,
                            [left_x, body_y + 18.0 + (li as f32) * 11.0],
                            0x38_38_42,
                            false,
                        );
                    }
                }

                // Right page: active 3D assembly / Crafting recipe preview + pagination
                let interactive: Vec<&KnowledgePage> = entry
                    .pages
                    .iter()
                    .filter(|p| {
                        matches!(
                            p,
                            KnowledgePage::Multiblock3D { .. } | KnowledgePage::Crafting { .. }
                        )
                    })
                    .collect();
                interactive_len = interactive.len();
                let active_inter_idx = if interactive.is_empty() {
                    0
                } else {
                    (*page_idx).min(interactive.len() - 1)
                };

                match interactive.get(active_inter_idx).copied() {
                    Some(KnowledgePage::Multiblock3D {
                        structure_id,
                        caption,
                    }) => {
                        let cap = caption.as_deref().unwrap_or(structure_id.as_str());
                        host.text(event.batch, cap, [right_x, body_y], 0x35_2D_64, false);
                        let srect = [right_x, body_y + 14.0, right_x + half - 6.0, by + bh - 34.0];
                        scene_rect_opt = Some(srect);
                        host.fill(
                            event.batch,
                            [srect[0], srect[1], half - 6.0, (bh - 66.0).max(60.0)],
                            0x38_14_16_24,
                        );

                        if let Some(raw_blocks) = scenes.get(structure_id.as_str()) {
                            let min_y = raw_blocks.iter().map(|(p, _)| p[1]).min().unwrap_or(0);
                            let max_y = raw_blocks.iter().map(|(p, _)| p[1]).max().unwrap_or(0);
                            y_bounds = (min_y, max_y);

                            let mut native_blocks: Vec<NativeSceneBlock<'_>> = Vec::new();
                            let (mut min_c, mut max_c) = ([f32::MAX; 3], [f32::MIN; 3]);
                            for ([x, y, z], bid) in raw_blocks {
                                if let Some(slice) = model.slice_y
                                    && *y != slice
                                {
                                    continue;
                                }
                                if let Some(state) = block_state_id_by_name(host, bid) {
                                    min_c[0] = min_c[0].min(*x as f32);
                                    min_c[1] = min_c[1].min(*y as f32);
                                    min_c[2] = min_c[2].min(*z as f32);
                                    max_c[0] = max_c[0].max(*x as f32 + 1.0);
                                    max_c[1] = max_c[1].max(*y as f32 + 1.0);
                                    max_c[2] = max_c[2].max(*z as f32 + 1.0);
                                    native_blocks.push(NativeSceneBlock {
                                        pos: [*x, *y, *z],
                                        state,
                                        entity: None,
                                    });
                                }
                            }
                            if !native_blocks.is_empty() {
                                let center = [
                                    (min_c[0] + max_c[0]) * 0.5,
                                    (min_c[1] + max_c[1]) * 0.5,
                                    (min_c[2] + max_c[2]) * 0.5,
                                ];
                                let span = (max_c[0] - min_c[0])
                                    .max(max_c[1] - min_c[1])
                                    .max(max_c[2] - min_c[2])
                                    .max(2.0);
                                let scale = ((half - 24.0) / (span * 1.85)).clamp(8.0, 28.0);
                                host.draw_scene(
                                    event.batch,
                                    srect,
                                    &native_blocks,
                                    NativeSceneView {
                                        center,
                                        yaw: model.scene_yaw,
                                        pitch: model.scene_pitch,
                                        scale,
                                    },
                                );
                            }
                        }

                        // Y-layer slice controls (-Y / Layer: All / +Y)
                        let ctrl_y = by + bh - 26.0;
                        host.fill(event.batch, [right_x, ctrl_y, 18.0, 14.0], 0xD8_44_4A_68);
                        host.text(event.batch, "-Y", [right_x + 3.0, ctrl_y + 3.0], 0xF5_F5_FA, false);
                        let slice_txt = match model.slice_y {
                            Some(y) => format!("Y={y}"),
                            None => crate::i18n::tr("ae2.guide.layer_all"),
                        };
                        host.fill(event.batch, [right_x + 21.0, ctrl_y, 44.0, 14.0], 0xD8_44_4A_68);
                        host.text(
                            event.batch,
                            &slice_txt,
                            [right_x + 25.0, ctrl_y + 3.0],
                            0xF5_F5_FA,
                            false,
                        );
                        host.fill(event.batch, [right_x + 68.0, ctrl_y, 18.0, 14.0], 0xD8_44_4A_68);
                        host.text(event.batch, "+Y", [right_x + 71.0, ctrl_y + 3.0], 0xF5_F5_FA, false);
                    }
                    Some(KnowledgePage::Crafting { recipe_id, caption }) => {
                        let cap = caption.as_deref().unwrap_or(recipe_id.as_str());
                        let recipe_hdr = crate::i18n::tr("ae2.guide.recipe");
                        host.text(event.batch, &recipe_hdr, [right_x, body_y], 0x35_2D_64, false);
                        host.text(event.batch, cap, [right_x, body_y + 14.0], 0x45_48_5A, false);
                        if let Some(parsed) = load_recipe_preview(host, recipe_id.as_str()) {
                            let gx = right_x + 8.0;
                            let gy = body_y + 36.0;
                            for r in 0..3 {
                                for c in 0..3 {
                                    let sx = gx + (c as f32) * 20.0;
                                    let sy = gy + (r as f32) * 20.0;
                                    host.fill(event.batch, [sx, sy, 18.0, 18.0], 0xD8_B8_B6_AE);
                                    if let Some(item) = &parsed.slots[r * 3 + c] {
                                        let st = HorizonItemStack::new(item, 1);
                                        host.gui_draw_item(event.batch, &st, [sx + 1.0, sy + 1.0]);
                                    }
                                }
                            }
                            host.text(event.batch, "->", [gx + 66.0, gy + 24.0], 0x35_2D_64, false);
                            host.fill(event.batch, [gx + 82.0, gy + 18.0, 22.0, 22.0], 0xD8_B8_B6_AE);
                            let out_st =
                                HorizonItemStack::new(&parsed.output, parsed.output_count);
                            host.gui_draw_item(event.batch, &out_st, [gx + 85.0, gy + 21.0]);
                        } else {
                            let stack = HorizonItemStack::new(entry.icon.as_str(), 1);
                            host.gui_draw_item(event.batch, &stack, [right_x + 24.0, body_y + 42.0]);
                        }
                    }
                    _ => {}
                }

                if interactive.len() > 1 {
                    let ctrl_y = by + bh - 26.0;
                    let pg_x = right_x + half - 56.0;
                    host.fill(event.batch, [pg_x, ctrl_y, 14.0, 14.0], 0xD8_48_50_7A);
                    host.text(event.batch, "<", [pg_x + 4.0, ctrl_y + 3.0], 0xF5_F5_FA, false);
                    host.text(
                        event.batch,
                        &format!("{}/{}", active_inter_idx + 1, interactive.len()),
                        [pg_x + 17.0, ctrl_y + 3.0],
                        0x35_2D_64,
                        false,
                    );
                    host.fill(event.batch, [pg_x + 38.0, ctrl_y, 14.0, 14.0], 0xD8_48_50_7A);
                    host.text(event.batch, ">", [pg_x + 42.0, ctrl_y + 3.0], 0xF5_F5_FA, false);
                }
            }
        }
    }

    if let Ok(mut g) = guide_cache().lock() {
        g.last_scene_rect = scene_rect_opt;
        g.last_scene_y_bounds = y_bounds;
        g.last_interactive_count = interactive_len;
    }
}

pub fn on_mouse_pressed(
    host: &dyn Host,
    event: &mut ScreenMouseButtonPressedPreEvent<'_>,
) -> Flow {
    let [bx, by, bw, bh] = spread_layout(event.screen.rect);
    let [mx, my] = event.screen.mouse;
    let half = (bw - 18.0) * 0.5;
    let left_x = bx + 8.0;
    let right_x = bx + half + 10.0;
    let body_y = by + 26.0;

    if point_in(mx, my, [bx + bw - 26.0, by + 6.0, 18.0, 13.0]) {
        if let Ok(mut s) = ui_session().lock() {
            s.active = ActiveAe2Ui::None;
        }
        AE2_SCREEN_CLOSE_REQ.store(true, std::sync::atomic::Ordering::Release);
        return Flow::Cancel;
    }

    let (book, _scenes) = ensure_loaded(host);
    let Ok(mut g) = guide_cache().lock() else {
        return Flow::Cancel;
    };

    if point_in(mx, my, [bx + bw - 56.0, by + 6.0, 24.0, 13.0]) {
        let _ = g.model.go_back();
        return Flow::Cancel;
    }

    // Entry page controls (`<` / `>` interactive switch + Y-slice `-Y` / `All` / `+Y` + 3D orbit drag)
    if let GuideView::Entry {
        cat_id,
        entry_id,
        page_idx,
    } = g.model.view.clone()
    {
        let ctrl_y = by + bh - 26.0;
        let max_p = g.last_interactive_count;
        if max_p > 1 {
            let pg_x = right_x + half - 56.0;
            if point_in(mx, my, [pg_x, ctrl_y, 14.0, 14.0]) {
                let next = page_idx.checked_sub(1).unwrap_or(max_p - 1);
                g.model.view = GuideView::Entry {
                    cat_id,
                    entry_id,
                    page_idx: next,
                };
                g.model.slice_y = None;
                return Flow::Cancel;
            }
            if point_in(mx, my, [pg_x + 38.0, ctrl_y, 14.0, 14.0]) {
                let next = (page_idx + 1) % max_p;
                g.model.view = GuideView::Entry {
                    cat_id,
                    entry_id,
                    page_idx: next,
                };
                g.model.slice_y = None;
                return Flow::Cancel;
            }
        }

        if let Some(srect) = g.last_scene_rect {
            let (min_y, max_y) = g.last_scene_y_bounds;
            if point_in(mx, my, [right_x, ctrl_y, 18.0, 14.0]) {
                g.model.step_slice_y(min_y, max_y, -1);
                return Flow::Cancel;
            }
            if point_in(mx, my, [right_x + 21.0, ctrl_y, 44.0, 14.0]) {
                g.model.slice_y = None;
                return Flow::Cancel;
            }
            if point_in(mx, my, [right_x + 68.0, ctrl_y, 18.0, 14.0]) {
                g.model.step_slice_y(min_y, max_y, 1);
                return Flow::Cancel;
            }
            if mx >= srect[0] && mx <= srect[2] && my >= srect[1] && my <= srect[3] {
                g.dragging_scene = true;
                return Flow::Cancel;
            }
        }
    }

    // List item click on Index / Category / Search views
    match g.model.view.clone() {
        GuideView::Index if g.model.search_query.trim().is_empty() => {
            let mut cats: Vec<_> = book.categories.values().collect();
            cats.sort_by_key(|c| c.sort_order);
            for (i, cat) in cats.into_iter().skip(g.model.list_scroll).take(12).enumerate() {
                if point_in(mx, my, [left_x, body_y + (i as f32) * 16.0 - 2.0, half, 15.0]) {
                    g.model
                        .navigate_to(GuideView::Category(cat.id.as_str().to_owned()));
                    break;
                }
            }
        }
        GuideView::Index | GuideView::Search => {
            let hits = g.model.search_entries(&book);
            for (i, (cat, eid, _title)) in hits.into_iter().skip(g.model.list_scroll).take(12).enumerate() {
                if point_in(mx, my, [left_x, body_y + (i as f32) * 14.0, half, 13.0]) {
                    g.model.navigate_to(GuideView::Entry {
                        cat_id: cat.to_owned(),
                        entry_id: eid.to_owned(),
                        page_idx: 0,
                    });
                    break;
                }
            }
        }
        GuideView::Category(cat_id) => {
            let mut entries: Vec<_> = book
                .entries
                .values()
                .filter(|e| e.category_id.as_str() == cat_id)
                .collect();
            entries.sort_by_key(|e| e.sort_order);
            for (i, ent) in entries.into_iter().skip(g.model.list_scroll).take(12).enumerate() {
                if point_in(mx, my, [left_x, body_y + (i as f32) * 16.0 - 2.0, half, 15.0]) {
                    g.model.navigate_to(GuideView::Entry {
                        cat_id: cat_id.clone(),
                        entry_id: ent.id.as_str().to_owned(),
                        page_idx: 0,
                    });
                    break;
                }
            }
        }
        GuideView::Entry { .. } => {}
    }

    Flow::Cancel
}

pub fn on_screen_mouse_button_released_pre(
    host: &dyn Host,
    _event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some("ae2") {
        return Flow::Continue;
    }
    let active = ui_session().lock().map(|g| g.active).unwrap_or(ActiveAe2Ui::None);
    if active != ActiveAe2Ui::Guide {
        return Flow::Continue;
    }
    if let Ok(mut g) = guide_cache().lock()
        && g.dragging_scene
    {
        g.dragging_scene = false;
        return Flow::Cancel;
    }
    Flow::Continue
}

pub fn on_screen_mouse_dragged_pre(
    host: &dyn Host,
    event: &mut ScreenMouseDraggedPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some("ae2") {
        return Flow::Continue;
    }
    let active = ui_session().lock().map(|g| g.active).unwrap_or(ActiveAe2Ui::None);
    if active != ActiveAe2Ui::Guide {
        return Flow::Continue;
    }
    if let Ok(mut g) = guide_cache().lock()
        && g.dragging_scene
    {
        g.model.scene_yaw = (g.model.scene_yaw + event.delta[0] * 0.8).rem_euclid(360.0);
        g.model.scene_pitch = (g.model.scene_pitch + event.delta[1] * 0.6).clamp(-85.0, 85.0);
        return Flow::Cancel;
    }
    Flow::Continue
}

pub fn on_mouse_scrolled(
    _host: &dyn Host,
    event: &mut ScreenMouseScrolledPreEvent<'_>,
) -> Flow {
    if let Ok(mut g) = guide_cache().lock() {
        if event.scroll[1] > 0.0 {
            g.model.list_scroll = g.model.list_scroll.saturating_sub(1);
        } else if event.scroll[1] < 0.0 {
            g.model.list_scroll = g.model.list_scroll.saturating_add(1);
        }
    }
    Flow::Cancel
}

pub fn on_key_pressed(_host: &dyn Host, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
    if event.key == "key.keyboard.backspace"
        && let Ok(mut g) = guide_cache().lock()
    {
        g.model.search_query.pop();
    }
    Flow::Cancel
}

pub fn on_char_typed(_host: &dyn Host, event: &mut ScreenCharTypedPreEvent<'_>) -> Flow {
    if !event.c.is_control()
        && let Ok(mut g) = guide_cache().lock()
    {
        g.model.search_query.push(event.c);
        g.model.list_scroll = 0;
    }
    Flow::Cancel
}
