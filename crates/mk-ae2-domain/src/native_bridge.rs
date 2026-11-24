//! Bridge helpers translating pure-Rust AE2 domain models onto Horizon `9f42064` static
//! `1,024`-state CableBus properties, sub-voxel interaction routing, ME Drive LED projections,
//! and binary/JSON `"ae2:sync"` packets (`native_bridge.rs`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::acl::engine::{BlockPos, ChunkPos, Identifier};
use super::acl::knowledge::{KnowledgeBook, KnowledgePage};
use super::acl::resource::ResourceKey;
use super::cable_bus::{CableBusState, CablePartKind, SubVoxelHit};
use super::contracts::{AEColor, ChannelMode, Facing};
use super::storage_cells::{AeKey, CellLedState, MeDriveState};

pub const AE2_SYNC_CHANNEL: &str = "ae2:sync";

/// Projects a [`CableBusState`] onto the exact 9 Horizon blockstate properties declared in `.hmod`:
/// `(north, south, east, west, up, down, solid_facade, waterlogged, light_tier)` (`1,024` states).
pub fn cable_bus_state_properties(bus: &CableBusState) -> [(&'static str, &'static str); 9] {
    let key = bus.blockstate_key();
    let b = |v: bool| if v { "true" } else { "false" };
    let light = match key.light_tier {
        0 => "0",
        5 => "5",
        11 => "11",
        _ => "15",
    };
    [
        ("north", b(key.north)),
        ("south", b(key.south)),
        ("east", b(key.east)),
        ("west", b(key.west)),
        ("up", b(key.up)),
        ("down", b(key.down)),
        ("solid_facade", b(key.solid_facade)),
        ("waterlogged", b(key.waterlogged)),
        ("light_tier", light),
    ]
}

/// High-level interaction result returned when acting on a specific [`SubVoxelHit`] of `ae2:cable_bus`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CableBusInteractionOutcome {
    Rotated(Facing),
    RemovedPart {
        face: Facing,
        part: CablePartKind,
    },
    RemovedFacade {
        face: Facing,
        mimic_block_id: Identifier,
    },
    RemovedCoreCable,
    OpenedTerminal {
        menu_id: &'static str,
    },
    Painted(AEColor),
    NoOp,
}

fn is_wrench(item_id: Option<&str>) -> bool {
    matches!(
        item_id,
        Some("ae2:certus_quartz_wrench" | "ae2:nether_quartz_wrench" | "ae2:network_tool")
    )
}

fn part_menu_id(part: &CablePartKind) -> Option<&'static str> {
    match part {
        CablePartKind::Terminal { .. } => Some("ae2:me_terminal"),
        CablePartKind::CraftingTerminal { .. } => Some("ae2:crafting_term"),
        CablePartKind::PatternEncodingTerminal { .. } => Some("ae2:pattern_encoding_term"),
        CablePartKind::PatternAccessTerminal { .. } => Some("ae2:pattern_access_term"),
        CablePartKind::InterfacePart => Some("ae2:interface"),
        CablePartKind::PatternProviderPart => Some("ae2:pattern_provider"),
        CablePartKind::ImportBus => Some("ae2:import_bus"),
        CablePartKind::ExportBus => Some("ae2:export_bus"),
        CablePartKind::StorageBus => Some("ae2:storage_bus"),
        CablePartKind::FormationPlane => Some("ae2:formation_plane"),
        CablePartKind::StorageLevelEmitter => Some("ae2:storage_emitter"),
        CablePartKind::EnergyLevelEmitter => Some("ae2:energy_emitter"),
        _ => None,
    }
}

/// Routes a sub-voxel click or wrench dismantle onto [`CableBusState`] without touching Horizon APIs.
pub fn interact_cable_bus(
    bus: &mut CableBusState,
    hit: SubVoxelHit,
    held_item: Option<&str>,
    sneaking: bool,
    paint_color: Option<AEColor>,
) -> CableBusInteractionOutcome {
    if let Some(color) = paint_color
        && matches!(hit, SubVoxelHit::CoreCable | SubVoxelHit::CableArm(_))
        && let Some(core) = bus.core.as_mut()
    {
        core.color = color;
        return CableBusInteractionOutcome::Painted(color);
    }

    if is_wrench(held_item) && sneaking {
        return match hit {
            SubVoxelHit::Facade(face) => match bus.remove_facade(face) {
                Some(fac) => CableBusInteractionOutcome::RemovedFacade {
                    face,
                    mimic_block_id: fac.mimic_block_id,
                },
                None => CableBusInteractionOutcome::NoOp,
            },
            SubVoxelHit::Part(face) => match bus.remove_part(face) {
                Some(part) => CableBusInteractionOutcome::RemovedPart { face, part },
                None => CableBusInteractionOutcome::NoOp,
            },
            SubVoxelHit::CoreCable | SubVoxelHit::CableArm(_) => {
                if bus.remove_core_cable().is_some() {
                    CableBusInteractionOutcome::RemovedCoreCable
                } else {
                    CableBusInteractionOutcome::NoOp
                }
            }
        };
    }

    if is_wrench(held_item) && !sneaking {
        if let SubVoxelHit::Part(face) = hit {
            return CableBusInteractionOutcome::Rotated(face.opposite());
        }
        if let SubVoxelHit::CableArm(face) = hit
            && let Some(core) = bus.core.as_mut()
        {
            let next = !core.is_connected(face);
            core.set_connected(face, next);
            return CableBusInteractionOutcome::Rotated(face);
        }
    }

    if let SubVoxelHit::Part(face) = hit
        && let Some(part) = &bus.parts[face.bit_index() as usize]
        && let Some(menu_id) = part_menu_id(part)
    {
        return CableBusInteractionOutcome::OpenedTerminal { menu_id };
    }

    CableBusInteractionOutcome::NoOp
}

/// Physical front LED color of an ME Drive bay (`Off` when unpowered or slot empty).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriveLedColor {
    Off,
    Green,
    LightBlue,
    Orange,
    Red,
}

impl DriveLedColor {
    pub const fn argb(self) -> u32 {
        match self {
            Self::Off => 0xFF_20242C,
            Self::Green => 0xFF_38FF7A,
            Self::LightBlue => 0xFF_4CC8FF,
            Self::Orange => 0xFF_FFB32E,
            Self::Red => 0xFF_FF364A,
        }
    }
}

/// Computes the 10-bay LED colors of an [`MeDriveState`], matching AE2 Drive bay order.
pub fn drive_slot_led_colors(drive: &MeDriveState, powered: bool) -> [DriveLedColor; 10] {
    if !powered || !drive.powered {
        return [DriveLedColor::Off; 10];
    }
    let leds = drive.cell_leds();
    std::array::from_fn(|idx| match leds[idx] {
        None => DriveLedColor::Off,
        Some(CellLedState::Empty) => DriveLedColor::Green,
        Some(CellLedState::NotEmpty) => DriveLedColor::LightBlue,
        Some(CellLedState::TypesFull) => DriveLedColor::Orange,
        Some(CellLedState::Full) => DriveLedColor::Red,
    })
}

/// Custom-payload sync packets sent over `"ae2:sync"`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ae2NetPacket {
    CableBusSync {
        pos: BlockPos,
        state: CableBusState,
    },
    DriveLedSync {
        pos: BlockPos,
        leds: [DriveLedColor; 10],
    },
    TerminalDelta {
        menu_id: String,
        entries: Vec<(AeKey, u128)>,
        total_bytes_used: u64,
    },
    IncrementalTerminalDelta {
        menu_id: String,
        delta: IncrementalTerminalDelta,
    },
    SpatialAnchorOverlay {
        pos: BlockPos,
        chunks: Vec<ChunkPos>,
        visible: bool,
    },
    ConfigSync {
        channel_mode: ChannelMode,
    },
    OpenScreenRequest {
        menu_id: String,
        pos: Option<BlockPos>,
    },
    CraftOrderRequest {
        target_key: AeKey,
        amount: u128,
        auto_start: bool,
    },
    TerminalAction {
        menu_id: String,
        action: String,
        key: Option<AeKey>,
        amount: u128,
    },
    MachineConfigUpdate {
        pos: BlockPos,
        key: String,
        value: String,
    },
    GuideOpenTopic {
        topic: String,
    },
}

impl Ae2NetPacket {
    pub fn encode_bytes(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self).map_err(|e| format!("failed to encode ae2 net packet: {e}"))
    }

    pub fn decode_bytes(data: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(data).map_err(|e| format!("failed to decode ae2 net packet: {e}"))
    }
}

// ================================================================================================
// Phase 7: Declarative 54-Screen Stylesheet Resolver, Virtual u128 Terminal & Guidebook Model
// ================================================================================================

/// Texture source rect for backgrounds, images, or modular terminal strips (`guis/*.png`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenBlitDef {
    pub texture: String,
    pub src_rect: [i32; 4],
}

/// Slot coordinate definition parsed from AE2 `screens/*.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenSlotDef {
    pub name: String,
    pub left: Option<i32>,
    pub right: Option<i32>,
    pub top: Option<i32>,
    pub bottom: Option<i32>,
    pub grid: Option<String>,
}

/// Localized label definition parsed from `screens/*.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenTextDef {
    pub name: String,
    pub translate_key: String,
    pub left: Option<i32>,
    pub top: Option<i32>,
    pub bottom: Option<i32>,
    pub color_key: Option<String>,
}

/// Interactive button / search bar / progress bar widget anchor parsed from `screens/*.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenWidgetDef {
    pub name: String,
    pub left: Option<i32>,
    pub right: Option<i32>,
    pub top: Option<i32>,
    pub bottom: Option<i32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

/// Modular variable-height terminal strips (`header` + `firstRow` + repeated `row` + `lastRow` + `bottom`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalStyleDef {
    pub header: ScreenBlitDef,
    pub first_row: ScreenBlitDef,
    pub row: ScreenBlitDef,
    pub last_row: ScreenBlitDef,
    pub bottom: ScreenBlitDef,
}

/// Flattened, include-resolved screen layout ready for Horizon client rendering.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedScreenStyle {
    pub screen_path: String,
    pub help_topic: Option<String>,
    pub palette: BTreeMap<String, u32>,
    pub background: Option<ScreenBlitDef>,
    pub terminal_style: Option<TerminalStyleDef>,
    pub slots: BTreeMap<String, ScreenSlotDef>,
    pub texts: BTreeMap<String, ScreenTextDef>,
    pub images: BTreeMap<String, ScreenBlitDef>,
    pub widgets: BTreeMap<String, ScreenWidgetDef>,
    pub width: i32,
    pub height: i32,
}

impl ResolvedScreenStyle {
    pub fn palette_color(&self, key: &str, default: u32) -> u32 {
        self.palette
            .get(key)
            .copied()
            .or_else(|| parse_hex_argb(key))
            .unwrap_or(default)
    }
}

/// Parses `#RRGGBB` -> `0xFF_RRGGBB` or `#AARRGGBB` hex colors used in `common/palette.json`.
pub fn parse_hex_argb(s: &str) -> Option<u32> {
    let hex = s.trim().strip_prefix('#')?;
    let val = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(0xFF00_0000 | val),
        8 => Some(val),
        _ => None,
    }
}

fn normalize_screen_rel_path(raw: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn parse_blit_def(val: &serde_json::Value) -> Option<ScreenBlitDef> {
    let obj = val.as_object()?;
    let tex = obj.get("texture")?.as_str()?.to_owned();
    let arr = obj.get("srcRect").and_then(|v| v.as_array())?;
    if arr.len() < 4 {
        return None;
    }
    Some(ScreenBlitDef {
        texture: tex,
        src_rect: [
            arr[0].as_i64()? as i32,
            arr[1].as_i64()? as i32,
            arr[2].as_i64()? as i32,
            arr[3].as_i64()? as i32,
        ],
    })
}

fn resolve_screen_recursive(
    rel_path: &str,
    loader: &dyn Fn(&str) -> Option<String>,
    visiting: &mut BTreeSet<String>,
    out: &mut ResolvedScreenStyle,
) -> Result<(), String> {
    let norm = normalize_screen_rel_path(rel_path);
    if !visiting.insert(norm.clone()) {
        return Ok(());
    }

    let raw = loader(&norm).ok_or_else(|| format!("missing AE2 screen stylesheet `{norm}`"))?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("invalid screen JSON `{norm}`: {e}"))?;
    let Some(obj) = val.as_object() else {
        visiting.remove(&norm);
        return Err(format!("screen stylesheet `{norm}` is not a JSON object"));
    };

    if let Some(includes) = obj.get("includes").and_then(|v| v.as_array()) {
        let dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        for inc in includes {
            let Some(inc_str) = inc.as_str() else {
                continue;
            };
            let rel_cand = if dir.is_empty() {
                normalize_screen_rel_path(inc_str)
            } else {
                normalize_screen_rel_path(&format!("{dir}/{inc_str}"))
            };
            let root_cand = normalize_screen_rel_path(inc_str);
            if loader(&rel_cand).is_some() {
                resolve_screen_recursive(&rel_cand, loader, visiting, out)?;
            } else {
                resolve_screen_recursive(&root_cand, loader, visiting, out)?;
            }
        }
    }

    if let Some(topic) = obj.get("helpTopic").and_then(|v| v.as_str()) {
        out.help_topic = Some(topic.to_owned());
    }

    if let Some(pal) = obj.get("palette").and_then(|v| v.as_object()) {
        for (k, v) in pal {
            if let Some(hex_str) = v.as_str()
                && let Some(argb) = parse_hex_argb(hex_str)
            {
                out.palette.insert(k.clone(), argb);
            }
        }
    }

    if let Some(bg) = obj.get("background").and_then(parse_blit_def) {
        out.background = Some(bg);
    }

    if let Some(ts) = obj.get("terminalStyle").and_then(|v| v.as_object())
        && let (Some(header), Some(first_row), Some(row), Some(last_row), Some(bottom)) = (
            ts.get("header").and_then(parse_blit_def),
            ts.get("firstRow").and_then(parse_blit_def),
            ts.get("row").and_then(parse_blit_def),
            ts.get("lastRow").and_then(parse_blit_def),
            ts.get("bottom").and_then(parse_blit_def),
        )
    {
        out.terminal_style = Some(TerminalStyleDef {
            header,
            first_row,
            row,
            last_row,
            bottom,
        });
    }

    if let Some(slots) = obj.get("slots").and_then(|v| v.as_object()) {
        for (name, s_val) in slots {
            if let Some(s_obj) = s_val.as_object() {
                out.slots.insert(
                    name.clone(),
                    ScreenSlotDef {
                        name: name.clone(),
                        left: s_obj.get("left").and_then(|v| v.as_i64()).map(|n| n as i32),
                        right: s_obj.get("right").and_then(|v| v.as_i64()).map(|n| n as i32),
                        top: s_obj.get("top").and_then(|v| v.as_i64()).map(|n| n as i32),
                        bottom: s_obj.get("bottom").and_then(|v| v.as_i64()).map(|n| n as i32),
                        grid: s_obj.get("grid").and_then(|v| v.as_str()).map(str::to_owned),
                    },
                );
            }
        }
    }

    if let Some(texts) = obj.get("text").and_then(|v| v.as_object()) {
        for (name, t_val) in texts {
            if let Some(t_obj) = t_val.as_object() {
                let translate_key = match t_obj.get("text") {
                    Some(serde_json::Value::String(s)) => s.clone(),
                    Some(serde_json::Value::Object(m)) => m
                        .get("translate")
                        .or_else(|| m.get("text"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    _ => String::new(),
                };
                let pos = t_obj.get("position").and_then(|v| v.as_object());
                out.texts.insert(
                    name.clone(),
                    ScreenTextDef {
                        name: name.clone(),
                        translate_key,
                        left: pos.and_then(|p| p.get("left")).and_then(|v| v.as_i64()).map(|n| n as i32),
                        top: pos.and_then(|p| p.get("top")).and_then(|v| v.as_i64()).map(|n| n as i32),
                        bottom: pos.and_then(|p| p.get("bottom")).and_then(|v| v.as_i64()).map(|n| n as i32),
                        color_key: t_obj.get("color").and_then(|v| v.as_str()).map(str::to_owned),
                    },
                );
            }
        }
    }

    if let Some(images) = obj.get("images").and_then(|v| v.as_object()) {
        for (name, img_val) in images {
            if let Some(blit) = parse_blit_def(img_val) {
                out.images.insert(name.clone(), blit);
            }
        }
    }

    if let Some(widgets) = obj.get("widgets").and_then(|v| v.as_object()) {
        for (name, w_val) in widgets {
            if let Some(w_obj) = w_val.as_object() {
                out.widgets.insert(
                    name.clone(),
                    ScreenWidgetDef {
                        name: name.clone(),
                        left: w_obj.get("left").and_then(|v| v.as_i64()).map(|n| n as i32),
                        right: w_obj.get("right").and_then(|v| v.as_i64()).map(|n| n as i32),
                        top: w_obj.get("top").and_then(|v| v.as_i64()).map(|n| n as i32),
                        bottom: w_obj.get("bottom").and_then(|v| v.as_i64()).map(|n| n as i32),
                        width: w_obj.get("width").and_then(|v| v.as_i64()).map(|n| n as i32),
                        height: w_obj.get("height").and_then(|v| v.as_i64()).map(|n| n as i32),
                    },
                );
            }
        }
    }

    visiting.remove(&norm);
    Ok(())
}

fn canonical_help_topic(screen_path: &str) -> Option<&'static str> {
    match screen_path {
        "inscriber.json" => Some("items-blocks-machines/inscriber.md"),
        "drive.json" => Some("items-blocks-machines/drive.md"),
        "me_chest.json" => Some("items-blocks-machines/chest.md"),
        "condenser.json" => Some("items-blocks-machines/condenser.md"),
        "cell_workbench.json" => Some("items-blocks-machines/cell_workbench.md"),
        "io_port.json" => Some("items-blocks-machines/io_port.md"),
        "interface.json" => Some("items-blocks-machines/interface.md"),
        "pattern_provider.json" => Some("items-blocks-machines/pattern_provider.md"),
        "molecular_assembler.json" => Some("items-blocks-machines/molecular_assembler.md"),
        "import_bus.json" => Some("items-blocks-machines/import_bus.md"),
        "export_bus.json" => Some("items-blocks-machines/export_bus.md"),
        "storage_bus.json" => Some("items-blocks-machines/storage_bus.md"),
        "formation_plane.json" => Some("items-blocks-machines/formation_plane.md"),
        "annihilation_plane.json" => Some("items-blocks-machines/annihilation_plane.md"),
        "level_emitter.json" | "energy_level_emitter.json" => {
            Some("items-blocks-machines/level_emitter.md")
        }
        "spatial_io_port.json" => Some("items-blocks-machines/spatial_io_port.md"),
        "spatial_anchor.json" => Some("items-blocks-machines/spatial_anchor.md"),
        "qnb.json" => Some("items-blocks-machines/quantum_bridge.md"),
        "vibration_chamber.json" => Some("items-blocks-machines/vibration_chamber.md"),
        "wireless_access_point.json" => Some("items-blocks-machines/wireless_access_point.md"),
        "network_tool.json" | "network_status.json" => Some("items-blocks-machines/network_tool.md"),
        "crafting_cpu.json"
        | "crafting_status.json"
        | "craft_amount.json"
        | "craft_confirm.json"
        | "craft_error.json" => Some("items-blocks-machines/crafting_cpu_multiblock.md"),
        "quartz_knife.json" => Some("items-blocks-machines/cutting_knives.md"),
        "terminals/wireless_terminal.json" => {
            Some("items-blocks-machines/wireless_terminals.md")
        }
        "terminals/terminal.json"
        | "terminals/base_terminal.json"
        | "terminals/terminal_settings.json" => Some("items-blocks-machines/terminals.md"),
        "terminals/portable_item_cell.json" | "terminals/portable_fluid_cell.json" => {
            Some("items-blocks-machines/storage_cells.md")
        }
        "sky_chest.json" => Some("items-blocks-machines/sky_stone.md"),
        _ => None,
    }
}

/// Resolves an AE2 `assets/ae2/screens/<rel_path>` stylesheet and all `includes` recursively.
pub fn resolve_screen_stylesheet(
    rel_path: &str,
    loader: &dyn Fn(&str) -> Option<String>,
) -> Result<ResolvedScreenStyle, String> {
    let mut out = ResolvedScreenStyle {
        screen_path: normalize_screen_rel_path(rel_path),
        ..ResolvedScreenStyle::default()
    };
    let mut visiting = BTreeSet::new();
    resolve_screen_recursive(rel_path, loader, &mut visiting, &mut out)?;

    if out.help_topic.is_none()
        && let Some(fallback) = canonical_help_topic(&out.screen_path)
    {
        out.help_topic = Some(fallback.to_owned());
    }

    if let Some(ts) = &out.terminal_style {
        out.width = ts.header.src_rect[2].max(176);
        out.height =
            (ts.header.src_rect[3] + ts.first_row.src_rect[3] + ts.row.src_rect[3] * 4 + ts.last_row.src_rect[3] + ts.bottom.src_rect[3])
                .max(180);
    } else if let Some(bg) = &out.background {
        out.width = bg.src_rect[2].max(120);
        out.height = bg.src_rect[3].max(120);
    } else {
        out.width = 176;
        out.height = 166;
    }

    Ok(out)
}

/// Canonical string identifier underlying any [`AeKey`] for terminal display & `@modid` search.
pub fn ae_key_id_str(key: &AeKey) -> &str {
    match &key.resource {
        ResourceKey::Item(id) | ResourceKey::Fluid(id) | ResourceKey::Gas(id) => id.as_str(),
        ResourceKey::Energy(_) => "ae2:energy",
        ResourceKey::Arcane(_) => "mk_acl:arcane",
    }
}

/// Formats arbitrary `u128` item/fluid quantities cleanly into AE2's compact stack notation
/// (`0..=999`, `1.0K`..`999K`, `1.0M`, `1.0G`, `1.0T`, `1.0P`, `1.0E`).
pub fn format_compact_u128(n: u128) -> String {
    const SUFFIXES: &[(u128, &str)] = &[
        (1_000_000_000_000_000_000, "E"),
        (1_000_000_000_000_000, "P"),
        (1_000_000_000_000, "T"),
        (1_000_000_000, "G"),
        (1_000_000, "M"),
        (1_000, "K"),
    ];
    if n < 1_000 {
        return n.to_string();
    }
    for &(unit, suffix) in SUFFIXES {
        if n >= unit {
            let scaled = (n as f64) / (unit as f64);
            if scaled >= 100.0 {
                return format!("{}{suffix}", scaled.floor() as u128);
            }
            return format!("{scaled:.1}{suffix}");
        }
    }
    n.to_string()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalSortBy {
    #[default]
    Quantity,
    Name,
    ModId,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalSortDir {
    #[default]
    Desc,
    Asc,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalViewMode {
    #[default]
    All,
    StoredOnly,
    CraftableOnly,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalEntryView {
    pub key: AeKey,
    pub stored_amount: u128,
    pub craftable: bool,
    pub display_name: String,
}

/// Incremental packet delta updating `VirtualTerminalState` with zero flicker.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncrementalTerminalDelta {
    pub full_sync: bool,
    pub upserts: Vec<TerminalEntryView>,
    pub removals: Vec<AeKey>,
    pub active_cpu_jobs: u32,
}

/// Active sub-view inside the virtual ME terminal screen (`Main` -> `CraftAmount` -> `CraftConfirm` -> `CraftingCpuMonitor`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalSubScreen {
    #[default]
    Main,
    CraftAmount {
        target: AeKey,
        amount: u128,
    },
    CraftConfirm {
        target: AeKey,
        amount: u128,
        bytes_required: u64,
        missing_count: usize,
        step_count: usize,
    },
    CraftingCpuMonitor {
        active_jobs: u32,
    },
}

/// Client-side lossless `u128` terminal inventory, filter/sort state, and crafting flow state machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualTerminalState {
    pub menu_id: String,
    pub search_query: String,
    pub sort_by: TerminalSortBy,
    pub sort_dir: TerminalSortDir,
    pub view_mode: TerminalViewMode,
    pub scroll_row: usize,
    pub visible_rows: usize,
    #[serde(with = "super::contracts::serde_pairs")]
    pub entries: BTreeMap<AeKey, TerminalEntryView>,
    pub sub_screen: TerminalSubScreen,
    pub selected_key: Option<AeKey>,
    pub active_cpu_jobs: u32,
}

impl Default for VirtualTerminalState {
    fn default() -> Self {
        Self::new("ae2:me_terminal")
    }
}

impl VirtualTerminalState {
    pub fn new(menu_id: impl Into<String>) -> Self {
        Self {
            menu_id: menu_id.into(),
            search_query: String::new(),
            sort_by: TerminalSortBy::Quantity,
            sort_dir: TerminalSortDir::Desc,
            view_mode: TerminalViewMode::All,
            scroll_row: 0,
            visible_rows: 6,
            entries: BTreeMap::new(),
            sub_screen: TerminalSubScreen::Main,
            selected_key: None,
            active_cpu_jobs: 0,
        }
    }

    pub fn apply_delta(&mut self, delta: IncrementalTerminalDelta) {
        if delta.full_sync {
            self.entries.clear();
        }
        for rem in delta.removals {
            self.entries.remove(&rem);
        }
        for entry in delta.upserts {
            if entry.stored_amount == 0 && !entry.craftable {
                self.entries.remove(&entry.key);
            } else {
                self.entries.insert(entry.key.clone(), entry);
            }
        }
        self.active_cpu_jobs = delta.active_cpu_jobs;
    }

    /// Filters entries by `view_mode`, `@modid` token, and case-insensitive substring, then sorts cleanly.
    pub fn filtered_sorted_entries(&self) -> Vec<&TerminalEntryView> {
        let q = self.search_query.trim().to_ascii_lowercase();
        let (mod_filter, name_filter) = if let Some(rest) = q.strip_prefix('@') {
            match rest.split_once(' ') {
                Some((m, n)) => (Some(m.trim()), n.trim()),
                None => (Some(rest.trim()), ""),
            }
        } else {
            (None, q.as_str())
        };

        let mut list: Vec<&TerminalEntryView> = self
            .entries
            .values()
            .filter(|e| match self.view_mode {
                TerminalViewMode::All => true,
                TerminalViewMode::StoredOnly => e.stored_amount > 0,
                TerminalViewMode::CraftableOnly => e.craftable,
            })
            .filter(|e| {
                let id_str = ae_key_id_str(&e.key);
                if let Some(mf) = mod_filter
                    && !mf.is_empty()
                    && !id_str
                        .split_once(':')
                        .map(|(ns, _)| ns)
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(mf)
                {
                    return false;
                }
                if name_filter.is_empty() {
                    true
                } else {
                    e.display_name.to_ascii_lowercase().contains(name_filter)
                        || id_str.to_ascii_lowercase().contains(name_filter)
                }
            })
            .collect();

        list.sort_by(|a, b| {
            let ord = match self.sort_by {
                TerminalSortBy::Quantity => a
                    .stored_amount
                    .cmp(&b.stored_amount)
                    .then_with(|| a.display_name.cmp(&b.display_name)),
                TerminalSortBy::Name => a.display_name.cmp(&b.display_name),
                TerminalSortBy::ModId => {
                    let ns_a = ae_key_id_str(&a.key).split(':').next().unwrap_or("");
                    let ns_b = ae_key_id_str(&b.key).split(':').next().unwrap_or("");
                    ns_a.cmp(ns_b).then_with(|| a.display_name.cmp(&b.display_name))
                }
            };
            match self.sort_dir {
                TerminalSortDir::Asc => ord,
                TerminalSortDir::Desc => ord.reverse(),
            }
        });
        list
    }

    pub fn open_craft_amount(&mut self, target: AeKey) {
        self.selected_key = Some(target.clone());
        self.sub_screen = TerminalSubScreen::CraftAmount { target, amount: 1 };
    }

    pub fn adjust_craft_amount(&mut self, delta: i64) {
        if let TerminalSubScreen::CraftAmount { amount, .. } = &mut self.sub_screen {
            let abs = delta.unsigned_abs() as u128;
            if delta >= 0 {
                *amount = amount.saturating_add(abs).max(1);
            } else {
                *amount = amount.saturating_sub(abs).max(1);
            }
        }
    }

    pub fn advance_to_confirm(&mut self, bytes_required: u64, missing_count: usize, step_count: usize) {
        if let TerminalSubScreen::CraftAmount { target, amount } = &self.sub_screen {
            self.sub_screen = TerminalSubScreen::CraftConfirm {
                target: target.clone(),
                amount: *amount,
                bytes_required,
                missing_count,
                step_count,
            };
        }
    }

    pub fn open_cpu_monitor(&mut self) {
        self.sub_screen = TerminalSubScreen::CraftingCpuMonitor {
            active_jobs: self.active_cpu_jobs,
        };
    }

    pub fn back_to_main(&mut self) {
        self.sub_screen = TerminalSubScreen::Main;
    }
}

/// Active view inside the GuideME-free `AE2 Guide` (`mk_acl::knowledge`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuideView {
    Index,
    Category(String),
    Entry {
        cat_id: String,
        entry_id: String,
        page_idx: usize,
    },
    Search,
}

/// Pure-Rust UI navigation model driving `ae2:guide` + interactive 3D structure rotation & Y-slicing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GuideBookUiModel {
    pub view: GuideView,
    pub history: Vec<GuideView>,
    pub search_query: String,
    pub list_scroll: usize,
    pub scene_yaw: f32,
    pub scene_pitch: f32,
    pub slice_y: Option<i32>,
}

impl Default for GuideBookUiModel {
    fn default() -> Self {
        Self {
            view: GuideView::Index,
            history: Vec::new(),
            search_query: String::new(),
            list_scroll: 0,
            scene_yaw: -35.0,
            scene_pitch: 28.0,
            slice_y: None,
        }
    }
}

impl GuideBookUiModel {
    pub fn navigate_to(&mut self, next: GuideView) {
        if self.view != next {
            self.history.push(self.view.clone());
            self.view = next;
            self.list_scroll = 0;
            self.slice_y = None;
        }
    }

    pub fn go_back(&mut self) -> bool {
        if let Some(prev) = self.history.pop() {
            self.view = prev;
            self.list_scroll = 0;
            true
        } else {
            false
        }
    }

    /// Deep-links directly from a terminal `?` help button (`helpTopic`, e.g. `"items-blocks-machines/terminals.md#crafting-terminal-ui"`)
    /// into the matching `KnowledgeBook` entry.
    pub fn open_help_topic(&mut self, book: &KnowledgeBook, help_topic: &str) -> bool {
        let topic_file = help_topic.split('#').next().unwrap_or(help_topic).trim();
        let slug = topic_file
            .trim_end_matches(".md")
            .to_ascii_lowercase()
            .replace('-', "_");
        let target_id = format!("ae2:{slug}");
        if let Some(entry) = book.entries.values().find(|e| {
            e.id.as_str() == target_id || e.id.as_str().ends_with(&slug)
        }) {
            self.navigate_to(GuideView::Entry {
                cat_id: entry.category_id.as_str().to_owned(),
                entry_id: entry.id.as_str().to_owned(),
                page_idx: 0,
            });
            return true;
        }
        false
    }

    pub fn search_entries<'a>(&self, book: &'a KnowledgeBook) -> Vec<(&'a str, &'a str, &'a str)> {
        let q = self.search_query.trim().to_ascii_lowercase();
        let mut out = Vec::new();
        for entry in book.entries.values() {
            let text_match = !q.is_empty()
                && entry.pages.iter().any(|page| match page {
                    KnowledgePage::Text { title, body } => {
                        title
                            .as_ref()
                            .is_some_and(|t| t.to_ascii_lowercase().contains(&q))
                            || body.to_ascii_lowercase().contains(&q)
                    }
                    _ => false,
                });
            if q.is_empty()
                || entry.title.to_ascii_lowercase().contains(&q)
                || entry.id.as_str().to_ascii_lowercase().contains(&q)
                || text_match
            {
                out.push((
                    entry.category_id.as_str(),
                    entry.id.as_str(),
                    entry.title.as_str(),
                ));
            }
        }
        out
    }

    pub fn step_slice_y(&mut self, min_y: i32, max_y: i32, delta: i32) {
        if min_y > max_y {
            self.slice_y = None;
            return;
        }
        self.slice_y = match (self.slice_y, delta) {
            (None, d) if d > 0 => Some(min_y),
            (None, d) if d < 0 => Some(max_y),
            (Some(cur), d) => {
                let next = cur + d;
                if next < min_y || next > max_y {
                    None
                } else {
                    Some(next)
                }
            }
            (cur, _) => cur,
        };
    }
}

