//! Declarative 54-screen JSON renderer, Horizon NativeScreen container slots & overlays,
//! lossless `u128` virtual ME Terminal grid, CraftAmount -> CraftConfirm -> CraftingCpuMonitor
//! wizard, rich item/screen tooltips, and `?` Guidebook helpTopic deep-links (`screen_renderer.rs`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use horizon_client::mod_api::{
    Flow, Host, ItemStack as HorizonItemStack, KeyCode, NativeScreen, ScreenCharTypedPreEvent,
    ScreenClickEvent, ScreenDrawEvent, ScreenEvent, ScreenKeyPressedPreEvent,
    ScreenMouseButtonPressedPreEvent, ScreenMouseScrolledPreEvent, ScreenRenderPostEvent,
    ScreenTooltipEvent, Text, TooltipEvent,
};

use crate::ctm_and_blocks::read_custom_u128;
use crate::domain::acl::engine::BlockPos;
use crate::domain::energy_grid::MAE_PER_AE;
use crate::domain::machines_world::GrowthAcceleratorState;
use crate::domain::native_bridge::{
    AE2_SYNC_CHANNEL, Ae2NetPacket, IncrementalTerminalDelta, ResolvedScreenStyle,
    TerminalEntryView, TerminalSortBy, TerminalSortDir, TerminalSubScreen, TerminalViewMode,
    VirtualTerminalState, ae_key_id_str, format_compact_u128, resolve_screen_stylesheet,
};
use crate::domain::spatial_io::SpatialAnchorState;
use crate::domain::storage_cells::{
    AeKey, CondenserMode, IoPortDirection, IoPortOperationMode,
};
use crate::domain::world_state::universe_lock;
use crate::grid_runtime::{arr_to_pos, current_dimension};
use crate::guideme_ui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveAe2Ui {
    None,
    Screen,
    Guide,
}

#[derive(Debug)]
pub struct Ae2UiSession {
    pub active: ActiveAe2Ui,
    pub screen_rel_path: String,
    pub terminal: VirtualTerminalState,
    pub styles_cache: BTreeMap<String, ResolvedScreenStyle>,
    pub pending_packets: Vec<Ae2NetPacket>,
}

impl Default for Ae2UiSession {
    fn default() -> Self {
        Self {
            active: ActiveAe2Ui::None,
            screen_rel_path: "terminals/terminal.json".to_owned(),
            terminal: VirtualTerminalState::new("ae2:me_terminal"),
            styles_cache: BTreeMap::new(),
            pending_packets: Vec::new(),
        }
    }
}

pub static AE2_SCREEN_OPEN_REQ: AtomicBool = AtomicBool::new(false);
pub static AE2_SCREEN_CLOSE_REQ: AtomicBool = AtomicBool::new(false);

pub fn ui_session() -> &'static Mutex<Ae2UiSession> {
    static SESSION: OnceLock<Mutex<Ae2UiSession>> = OnceLock::new();
    SESSION.get_or_init(|| Mutex::new(Ae2UiSession::default()))
}

pub fn menu_id_to_screen_rel(id: &str) -> &'static str {
    let bare = id.strip_prefix("ae2:").unwrap_or(id);
    if bare.ends_with("_crafting_storage") {
        return "crafting_cpu.json";
    }
    match bare {
        "crafting_term"
        | "crafting_terminal"
        | "wireless_crafting_term"
        | "wireless_crafting_terminal" => "terminals/crafting_terminal.json",
        "pattern_encoding_term" | "pattern_encoding_terminal" => {
            "terminals/pattern_encoding_terminal.json"
        }
        "pattern_access_term" | "pattern_access_terminal" => {
            "terminals/pattern_access_terminal.json"
        }
        "wireless_term" | "wireless_terminal" => "terminals/wireless_terminal.json",
        "portable_item_cell" => "terminals/portable_item_cell.json",
        "portable_fluid_cell" => "terminals/portable_fluid_cell.json",
        "inscriber" | "grindstone" => "inscriber.json",
        "drive" | "security_station" => "drive.json",
        "chest" | "me_chest" | "charger" => "me_chest.json",
        "interface" => "interface.json",
        "pattern_provider" => "pattern_provider.json",
        "molecular_assembler" => "molecular_assembler.json",
        "spatial_io_port" => "spatial_io_port.json",
        "spatial_anchor" => "spatial_anchor.json",
        "condenser" => "condenser.json",
        "io_port" => "io_port.json",
        "cell_workbench" => "cell_workbench.json",
        "import_bus" => "import_bus.json",
        "export_bus" => "export_bus.json",
        "storage_bus" => "storage_bus.json",
        "formation_plane" => "formation_plane.json",
        "annihilation_plane" => "annihilation_plane.json",
        "level_emitter" | "storage_emitter" => "level_emitter.json",
        "energy_level_emitter" | "energy_emitter" => "energy_level_emitter.json",
        "qnb" | "quantum_link" => "qnb.json",
        "vibration_chamber" => "vibration_chamber.json",
        "sky_chest" | "sky_stone_chest" | "smooth_sky_stone_chest" => "sky_chest.json",
        "network_status" => "network_status.json",
        "network_tool" => "network_tool.json",
        "craft_amount" => "craft_amount.json",
        "craft_confirm" => "craft_confirm.json",
        "crafting_cpu" | "crafting_unit" | "crafting_accelerator" | "crafting_monitor" => {
            "crafting_cpu.json"
        }
        "crafting_status" => "crafting_status.json",
        "wireless_access_point" => "wireless_access_point.json",
        "quartz_knife" => "quartz_knife.json",
        "priority" => "priority.json",
        _ => "terminals/terminal.json",
    }
}

fn block_has_native_screen(block: &str) -> bool {
    let Some(bare) = block.strip_prefix("ae2:") else {
        return false;
    };
    bare.ends_with("_crafting_storage")
        || matches!(
            bare,
            "drive"
                | "me_chest"
                | "chest"
                | "inscriber"
                | "charger"
                | "interface"
                | "pattern_provider"
                | "molecular_assembler"
                | "cell_workbench"
                | "io_port"
                | "condenser"
                | "spatial_io_port"
                | "spatial_anchor"
                | "quantum_link"
                | "vibration_chamber"
                | "sky_stone_chest"
                | "smooth_sky_stone_chest"
                | "sky_chest"
                | "wireless_access_point"
                | "security_station"
                | "grindstone"
                | "crafting_unit"
                | "crafting_accelerator"
                | "crafting_monitor"
        )
}

fn sprite_from_screen_tex(tex: &str) -> String {
    let no_ns = tex.strip_prefix("ae2:").unwrap_or(tex);
    let clean = no_ns.strip_suffix(".png").unwrap_or(no_ns);
    if let Some(rest) = clean.strip_prefix("guis/") {
        format!("ae2:gui/ae2_screens/{rest}")
    } else if let Some(rest) = clean.strip_prefix("guide/") {
        format!("ae2:gui/ae2_guide/{rest}")
    } else if clean.starts_with("gui/") {
        format!("ae2:{clean}")
    } else {
        format!("ae2:gui/ae2_screens/{clean}")
    }
}

/// Opens a declarative AE2 terminal or machine screen by `menu_id`.
pub fn open_terminal_screen(host: &mut dyn Host, menu_id: &str) {
    let screen_rel = menu_id_to_screen_rel(menu_id);
    if let Ok(mut s) = ui_session().lock() {
        s.active = ActiveAe2Ui::Screen;
        s.screen_rel_path = screen_rel.to_owned();
        s.terminal.menu_id = menu_id.to_owned();
        s.terminal.back_to_main();
        s.terminal.scroll_row = 0;
    }
    AE2_SCREEN_CLOSE_REQ.store(false, Ordering::Release);
    if !host.mod_screen_open("ae2") {
        AE2_SCREEN_OPEN_REQ.store(true, Ordering::Release);
    }
}

/// Processes server-sent full-snapshot `u128` terminal inventory updates on the client.
pub fn apply_terminal_delta(
    menu_id: &str,
    entries: Vec<(AeKey, u128)>,
    active_cpu_jobs: u32,
) {
    let upserts: Vec<TerminalEntryView> = entries
        .into_iter()
        .map(|(key, stored_amount)| {
            let display_name = ae_key_id_str(&key).to_owned();
            TerminalEntryView {
                key,
                stored_amount,
                craftable: stored_amount == 0,
                display_name,
            }
        })
        .collect();
    if let Ok(mut s) = ui_session().lock() {
        s.terminal.menu_id = menu_id.to_owned();
        s.terminal.apply_delta(IncrementalTerminalDelta {
            full_sync: true,
            upserts,
            removals: Vec::new(),
            active_cpu_jobs,
        });
    }
}

/// Processes server-sent incremental `u128` terminal inventory deltas on the client.
pub fn apply_incremental_delta(menu_id: &str, delta: IncrementalTerminalDelta) {
    if let Ok(mut s) = ui_session().lock() {
        s.terminal.menu_id = menu_id.to_owned();
        s.terminal.apply_delta(delta);
    }
}

/// Processes client-queued screen open/close requests and outbound packets inside `Hooks::tick`.
pub fn poll_client_screen_requests(host: &mut dyn Host) {
    if AE2_SCREEN_CLOSE_REQ.swap(false, Ordering::AcqRel) {
        host.mod_screen_close("ae2");
    }
    if AE2_SCREEN_OPEN_REQ.swap(false, Ordering::AcqRel) {
        let _ = host.mod_screen_open("ae2");
    }
    let outbound = if let Ok(mut s) = ui_session().lock() {
        std::mem::take(&mut s.pending_packets)
    } else {
        Vec::new()
    };
    for pkt in outbound {
        if let Ok(bytes) = pkt.encode_bytes() {
            let _ = host.net_send_to_server(AE2_SYNC_CHANNEL, &bytes);
        }
    }
}

fn load_or_resolve_style(host: &dyn Host, rel_path: &str) -> ResolvedScreenStyle {
    if let Ok(guard) = ui_session().lock()
        && let Some(cached) = guard.styles_cache.get(rel_path)
    {
        return cached.clone();
    }

    let res = host.client_resources();
    let loader = |p: &str| -> Option<String> {
        let full = format!("assets/ae2/screens/{p}");
        res.read(&full)
            .and_then(|bytes| String::from_utf8(bytes).ok())
    };
    let resolved = resolve_screen_stylesheet(rel_path, &loader).unwrap_or_else(|_| {
        ResolvedScreenStyle {
            screen_path: rel_path.to_owned(),
            width: 176,
            height: 166,
            ..ResolvedScreenStyle::default()
        }
    });

    if let Ok(mut guard) = ui_session().lock() {
        guard.styles_cache.insert(rel_path.to_owned(), resolved.clone());
    }
    resolved
}

fn truncate_to_width(host: &dyn Host, s: &str, max_width: f32) -> String {
    if host.text_width(s) <= max_width {
        return s.to_owned();
    }
    let ellipsis = "...";
    let avail = (max_width - host.text_width(ellipsis)).max(0.0);
    let mut out = String::new();
    for ch in s.chars() {
        out.push(ch);
        if host.text_width(&out) > avail {
            out.pop();
            break;
        }
    }
    out.push_str(ellipsis);
    out
}

fn panel_bounds(screen_rect: [f32; 4], style: &ResolvedScreenStyle) -> [f32; 4] {
    let pw = (style.width.max(195)) as f32;
    let ph = (style.height.max(204)) as f32;
    let px = screen_rect[0] + (screen_rect[2] - pw) * 0.5;
    let py = screen_rect[1] + (screen_rect[3] - ph) * 0.5;
    [px.round(), py.round(), pw, ph]
}

fn draw_button_chip(
    host: &dyn Host,
    batch: &mut horizon_client::mod_api::HudBatch,
    rect: [f32; 4],
    label: &str,
    active: bool,
) {
    let bg = if active { 0xE8_2E_64_9E } else { 0xD8_3C_41_4D };
    host.fill(batch, rect, bg);
    host.fill(batch, [rect[0], rect[1], rect[2], 1.0], 0x90_C6_CE_DE);
    host.text(
        batch,
        label,
        [rect[0] + 4.0, rect[1] + 3.0],
        0xF2_F4_FF,
        true,
    );
}

fn slot_origin(style: &ResolvedScreenStyle, name: &str, def_x: f32, def_y: f32) -> [f32; 2] {
    style.slots.get(name).map_or([def_x, def_y], |s| {
        [
            s.left.unwrap_or(def_x as i32) as f32,
            s.top.unwrap_or(def_y as i32) as f32,
        ]
    })
}

fn grid_slots(origin: [f32; 2], count: usize, cols: usize) -> Vec<Option<[f32; 2]>> {
    (0..count)
        .map(|i| {
            let c = (i % cols) as f32;
            let r = (i / cols) as f32;
            Some([origin[0] + c * 18.0, origin[1] + r * 18.0])
        })
        .collect()
}

fn build_container_layout(
    block: &str,
    style: &ResolvedScreenStyle,
) -> (f32, f32, Vec<Option<[f32; 2]>>, f32, f32) {
    let pw = (style.width.max(176)) as f32;
    let ph = (style.height.max(166)) as f32;
    let inv_x = 8.0;
    let inv_y = (ph - 82.0).max(84.0);
    let bare = block.strip_prefix("ae2:").unwrap_or(block);
    let slots = match bare {
        "inscriber" => {
            let mut v = vec![
                Some(slot_origin(style, "INSCRIBER_PLATE_TOP", 39.0, 23.0)),
                Some(slot_origin(style, "MACHINE_INPUT", 63.0, 39.0)),
                Some(slot_origin(style, "INSCRIBER_PLATE_BOTTOM", 39.0, 55.0)),
                Some(slot_origin(style, "MACHINE_OUTPUT", 113.0, 40.0)),
            ];
            for i in 0..4 {
                v.push(Some([pw + 4.0, 8.0 + (i as f32) * 18.0]));
            }
            v
        }
        "drive" => grid_slots(slot_origin(style, "STORAGE_CELL", 71.0, 14.0), 10, 2),
        "me_chest" | "chest" => {
            vec![
                Some(slot_origin(style, "STORAGE_CELL", 80.0, 37.0)),
                Some([80.0, 55.0]),
            ]
        }
        "charger" => vec![Some([80.0, 37.0])],
        "interface" => {
            let mut v = grid_slots(slot_origin(style, "CONFIG", 8.0, 53.0), 9, 9);
            v.extend(grid_slots(slot_origin(style, "STORAGE", 8.0, 71.0), 9, 9));
            for i in 0..4 {
                v.push(Some([pw + 4.0, 8.0 + (i as f32) * 18.0]));
            }
            v
        }
        "pattern_provider" => {
            let mut v = grid_slots(slot_origin(style, "ENCODED_PATTERN", 8.0, 45.0), 9, 9);
            v.push(None);
            v
        }
        "molecular_assembler" => {
            let mut v = grid_slots(slot_origin(style, "MACHINE_CRAFTING_GRID", 29.0, 31.0), 9, 3);
            v.push(Some(slot_origin(style, "ENCODED_PATTERN", 126.0, 16.0)));
            v.push(Some(slot_origin(style, "MACHINE_OUTPUT", 126.0, 49.0)));
            for i in 0..4 {
                v.push(Some([pw + 4.0, 8.0 + (i as f32) * 18.0]));
            }
            v
        }
        "cell_workbench" => {
            let mut v = vec![Some(slot_origin(style, "STORAGE_CELL", 152.0, 8.0))];
            v.extend(grid_slots(slot_origin(style, "CONFIG", 8.0, 29.0), 63, 9));
            for i in 0..5 {
                v.push(Some([pw + 4.0, 8.0 + (i as f32) * 18.0]));
            }
            v
        }
        "io_port" => {
            let mut v = grid_slots(slot_origin(style, "MACHINE_INPUT", 19.0, 17.0), 6, 2);
            v.extend(grid_slots(slot_origin(style, "MACHINE_OUTPUT", 122.0, 17.0), 6, 2));
            for i in 0..5 {
                v.push(Some([pw + 4.0, 8.0 + (i as f32) * 18.0]));
            }
            v
        }
        "condenser" => vec![
            Some(slot_origin(style, "MACHINE_INPUT", 51.0, 52.0)),
            Some(slot_origin(style, "STORAGE_CELL", 101.0, 26.0)),
            Some(slot_origin(style, "MACHINE_OUTPUT", 105.0, 52.0)),
        ],
        "spatial_io_port" => vec![
            Some(slot_origin(style, "MACHINE_INPUT", 52.0, 48.0)),
            Some(slot_origin(style, "MACHINE_OUTPUT", 113.0, 48.0)),
        ],
        "vibration_chamber" => {
            let mut v = vec![Some(slot_origin(style, "MACHINE_INPUT", 80.0, 37.0))];
            for i in 0..4 {
                v.push(Some([pw + 4.0, 8.0 + (i as f32) * 18.0]));
            }
            v
        }
        "sky_chest" | "sky_stone_chest" | "smooth_sky_stone_chest" => {
            grid_slots(slot_origin(style, "STORAGE", 8.0, 18.0), 27, 9)
        }
        "wireless_access_point" => {
            vec![Some(slot_origin(style, "STORAGE", 80.0, 47.0))]
        }
        "grindstone" => vec![
            Some([12.0, 17.0]),
            Some([30.0, 17.0]),
            Some([48.0, 17.0]),
            Some([112.0, 53.0]),
            Some([130.0, 53.0]),
            Some([148.0, 53.0]),
            Some([48.0, 53.0]),
        ],
        "security_station" => {
            let mut v = vec![Some([80.0, 37.0])];
            v.extend(grid_slots([8.0, 59.0], 5, 5));
            v
        }
        _ => vec![None],
    };
    (pw, ph, slots, inv_x, inv_y)
}

#[derive(Clone, Debug)]
enum MachineScreenInfo {
    Inscriber {
        progress: u32,
        max_progress: u32,
        buffer_ae: u128,
        auto_export: bool,
        separate_sides: bool,
    },
    Condenser {
        stored_progress: u64,
        mode: CondenserMode,
    },
    IoPort {
        direction: IoPortDirection,
        op_mode: IoPortOperationMode,
    },
    VibrationChamber {
        burn_rem: u32,
        burn_tot: u32,
        gen_ae_t: u128,
        speed: u32,
    },
    SpatialAnchor {
        chunks: usize,
        drain_ae_t: u128,
        active: bool,
        overlay_visible: bool,
    },
    MolecularAssembler {
        progress_bps: u16,
    },
    Drive {
        powered: bool,
        populated: usize,
    },
    WirelessAp {
        boosters: u8,
        range: f64,
        drain_ae_t: u128,
    },
    GrowthAccelerator {
        powered: bool,
    },
    None,
}

fn read_machine_screen_info(host: &dyn Host, block: &str, pos_opt: Option<BlockPos>) -> MachineScreenInfo {
    let Some(pos) = pos_opt else {
        return MachineScreenInfo::None;
    };
    let dim = current_dimension(host);
    let Ok(guard) = universe_lock().try_read() else {
        return MachineScreenInfo::None;
    };
    let Some(ds) = guard.dim(&dim) else {
        return MachineScreenInfo::None;
    };
    let power_cfg = &guard.server_config.power;
    match block.strip_prefix("ae2:").unwrap_or(block) {
        "inscriber" => ds.inscribers.get(&pos).map_or(MachineScreenInfo::None, |ins| {
            MachineScreenInfo::Inscriber {
                progress: ins.progress,
                max_progress: ins.max_progress.max(1),
                buffer_ae: ins.internal_buffer_mae / MAE_PER_AE,
                auto_export: ins.auto_export,
                separate_sides: ins.separate_sides,
            }
        }),
        "drive" => ds.drives.get(&pos).map_or(MachineScreenInfo::None, |d| {
            MachineScreenInfo::Drive {
                powered: d.powered,
                populated: d.populated_slot_count(),
            }
        }),
        "molecular_assembler" => ds
            .molecular_assemblers
            .get(&pos)
            .map_or(MachineScreenInfo::None, |ma| MachineScreenInfo::MolecularAssembler {
                progress_bps: ma.progress_bps,
            }),
        "spatial_anchor" => ds
            .spatial_anchors
            .get(&pos)
            .map_or(MachineScreenInfo::None, |anc| {
                let c = anc.active_chunks.len();
                MachineScreenInfo::SpatialAnchor {
                    chunks: c,
                    drain_ae_t: SpatialAnchorState::power_drain_mae_per_tick(c, power_cfg)
                        / MAE_PER_AE,
                    active: anc.active,
                    overlay_visible: anc.overlay_visible,
                }
            }),
        "wireless_access_point" => ds
            .wireless_aps
            .get(&pos)
            .map_or(MachineScreenInfo::None, |wap| MachineScreenInfo::WirelessAp {
                boosters: wap.clamped_boosters(),
                range: wap.range_blocks(),
                drain_ae_t: wap.idle_power_mae_per_tick(power_cfg) / MAE_PER_AE,
            }),
        "growth_accelerator" => ds
            .growth_accelerators
            .get(&pos)
            .map_or(MachineScreenInfo::None, |ga| MachineScreenInfo::GrowthAccelerator {
                powered: ga.powered,
            }),
        "condenser" => ds.condensers.get(&pos).map_or(MachineScreenInfo::None, |c| {
            MachineScreenInfo::Condenser {
                stored_progress: c.stored_progress,
                mode: c.mode,
            }
        }),
        "io_port" => ds.io_ports.get(&pos).map_or(MachineScreenInfo::None, |io| {
            MachineScreenInfo::IoPort {
                direction: io.direction,
                op_mode: io.operation_mode,
            }
        }),
        "vibration_chamber" => ds
            .node_positions
            .get(&pos)
            .and_then(|nid| {
                let n = ds.grid_graph.node(*nid)?;
                ds.energy_grids
                    .get(&n.grid_id)?
                    .vibration_chambers
                    .get(nid)
            })
            .or_else(|| ds.vibration_chambers.get(&pos))
            .map_or(MachineScreenInfo::None, |vc| MachineScreenInfo::VibrationChamber {
                burn_rem: vc.fuel_burn_remaining,
                burn_tot: vc.fuel_burn_total.max(1),
                gen_ae_t: vc.current_generation_mae_per_tick() / MAE_PER_AE,
                speed: vc.speed,
            }),
        _ => MachineScreenInfo::None,
    }
}

pub fn on_screen(host: &dyn Host, event: &mut ScreenEvent<'_>) -> Option<NativeScreen> {
    if !block_has_native_screen(event.block) {
        return None;
    }
    let rel = menu_id_to_screen_rel(event.block);
    let style = load_or_resolve_style(host, rel);
    let (pw, ph, slots, inventory_x, inventory_y) = build_container_layout(event.block, &style);
    Some(NativeScreen {
        width: pw,
        height: ph,
        slots,
        inventory_x,
        inventory_y,
        own_labels: true,
        own_background: true,
    })
}

pub fn on_screen_draw(host: &dyn Host, event: &mut ScreenDrawEvent<'_>) {
    if !block_has_native_screen(event.block) {
        return;
    }
    let rel = menu_id_to_screen_rel(event.block);
    let style = load_or_resolve_style(host, rel);
    let (pw, ph, _, _, inv_y) = build_container_layout(event.block, &style);
    let [ox, oy] = event.origin;
    let text_col = style.palette_color("DEFAULT_TEXT_COLOR", 0xFF_413F54) & 0x00FF_FFFF;

    // Background sprite (using mirrored `ae2:gui/ae2_screens/...` sprites in HudAtlas)
    let drew_bg = if event.block == "ae2:grindstone" {
        host.sprite(
            event.batch,
            "ae2:gui/ae2_screens/grinder",
            [0.0, 0.0, 176.0, 176.0],
            [ox, oy, pw, ph],
        )
    } else if let Some(bg) = &style.background {
        let src = bg.src_rect.map(|v| v as f32);
        host.sprite(
            event.batch,
            &sprite_from_screen_tex(&bg.texture),
            src,
            [ox, oy, pw, ph],
        )
    } else {
        false
    };
    if !drew_bg {
        host.fill(event.batch, [ox, oy, pw, ph], 0xF0_C6_C6_C6);
        host.fill(
            event.batch,
            [ox + 2.0, oy + 2.0, pw - 4.0, ph - 4.0],
            0xF0_DB_DE_E4,
        );
    }

    let title = truncate_to_width(host, &crate::i18n::menu_title(event.block), pw - 34.0);
    host.text(event.batch, &title, [ox + 8.0, oy + 6.0], text_col, false);
    let inv_label = crate::i18n::tr("ae2.ui.inventory");
    host.text(
        event.batch,
        &inv_label,
        [ox + 8.0, oy + inv_y - 10.0],
        text_col,
        false,
    );

    if style.help_topic.is_some() {
        draw_button_chip(host, event.batch, [ox + pw - 20.0, oy + 4.0, 14.0, 12.0], "?", true);
    }

    let pos_opt = host.screen_pos().map(arr_to_pos);
    let info = read_machine_screen_info(host, event.block, pos_opt);

    match info {
        MachineScreenInfo::Inscriber {
            progress,
            max_progress,
            buffer_ae,
            auto_export,
            separate_sides,
        } => {
            let frac = (progress as f32 / max_progress as f32).clamp(0.0, 1.0);
            host.fill(event.batch, [ox + 135.0, oy + 40.0, 6.0, 18.0], 0xFF_20_24_2C);
            host.fill(
                event.batch,
                [ox + 135.0, oy + 58.0 - 18.0 * frac, 6.0, 18.0 * frac],
                0xFF_38_E8_FF,
            );
            host.text(
                event.batch,
                &format!("{buffer_ae} AE"),
                [ox + 8.0, oy + 74.0],
                text_col,
                false,
            );
            let export_lbl = crate::i18n::tr(if auto_export {
                "ae2.ui.inscriber.auto_export"
            } else {
                "ae2.ui.inscriber.manual"
            });
            let sides_lbl = crate::i18n::tr(if separate_sides {
                "ae2.ui.inscriber.separate"
            } else {
                "ae2.ui.inscriber.shared"
            });
            draw_button_chip(
                host,
                event.batch,
                [ox + 8.0, oy + 22.0, 26.0, 12.0],
                &export_lbl,
                auto_export,
            );
            draw_button_chip(
                host,
                event.batch,
                [ox + 8.0, oy + 36.0, 26.0, 12.0],
                &sides_lbl,
                separate_sides,
            );
        }
        MachineScreenInfo::Condenser {
            stored_progress,
            mode,
        } => {
            let denom = match mode {
                CondenserMode::Trash => 1.0,
                CondenserMode::MatterBalls => 256.0,
                CondenserMode::Singularity => 256_000.0,
            };
            let frac = (stored_progress as f32 / denom).clamp(0.0, 1.0);
            host.fill(event.batch, [ox + 122.0, oy + 26.0, 6.0, 18.0], 0xFF_20_24_2C);
            host.fill(
                event.batch,
                [ox + 122.0, oy + 44.0 - 18.0 * frac, 6.0, 18.0 * frac],
                0xFF_9B_68_FF,
            );
            let lbl = crate::i18n::tr(match mode {
                CondenserMode::Trash => "ae2.ui.condenser.trash",
                CondenserMode::MatterBalls => "ae2.ui.condenser.matter_balls",
                CondenserMode::Singularity => "ae2.ui.condenser.singularity",
            });
            draw_button_chip(host, event.batch, [ox + 126.0, oy + 52.0, 40.0, 14.0], &lbl, true);
        }
        MachineScreenInfo::IoPort { direction, op_mode } => {
            let dir_lbl = match direction {
                IoPortDirection::CellToNetwork => "-> ME",
                IoPortDirection::NetworkToCell => "ME ->",
            };
            let op_lbl = crate::i18n::tr(match op_mode {
                IoPortOperationMode::Empty => "ae2.ui.io_port.empty",
                IoPortOperationMode::Full => "ae2.ui.io_port.full",
                IoPortOperationMode::Work => "ae2.ui.io_port.work",
            });
            draw_button_chip(host, event.batch, [ox + 68.0, oy + 22.0, 40.0, 14.0], dir_lbl, true);
            draw_button_chip(host, event.batch, [ox + 68.0, oy + 40.0, 40.0, 14.0], &op_lbl, false);
        }
        MachineScreenInfo::VibrationChamber {
            burn_rem,
            burn_tot,
            gen_ae_t,
            speed,
        } => {
            let frac = (burn_rem as f32 / burn_tot as f32).clamp(0.0, 1.0);
            host.fill(event.batch, [ox + 104.0, oy + 26.0, 6.0, 26.0], 0xFF_20_24_2C);
            host.fill(
                event.batch,
                [ox + 104.0, oy + 52.0 - 26.0 * frac, 6.0, 26.0 * frac],
                0xFF_FF_9B_24,
            );
            let gen_s = gen_ae_t.to_string();
            let spd_s = speed.to_string();
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.vibration.status", &[&gen_s, &spd_s]),
                [ox + 12.0, oy + 64.0],
                text_col,
                false,
            );
        }
        MachineScreenInfo::SpatialAnchor {
            chunks,
            drain_ae_t,
            active,
            overlay_visible,
        } => {
            let chunks_s = chunks.to_string();
            let drain_s = drain_ae_t.to_string();
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.spatial_anchor.chunks", &[&chunks_s, &drain_s]),
                [ox + 12.0, oy + 28.0],
                if active { 0x1E_6E_2A } else { 0xA8_24_24 },
                false,
            );
            let ov_lbl = crate::i18n::tr(if overlay_visible {
                "ae2.ui.spatial_anchor.overlay_on"
            } else {
                "ae2.ui.spatial_anchor.overlay_off"
            });
            draw_button_chip(
                host,
                event.batch,
                [ox + 12.0, oy + 44.0, 74.0, 14.0],
                &ov_lbl,
                overlay_visible,
            );
        }
        MachineScreenInfo::MolecularAssembler { progress_bps } => {
            let frac = (progress_bps as f32 / 10_000.0).clamp(0.0, 1.0);
            host.fill(event.batch, [ox + 92.0, oy + 54.0, 24.0, 6.0], 0xFF_20_24_2C);
            host.fill(
                event.batch,
                [ox + 92.0, oy + 54.0, 24.0 * frac, 6.0],
                0xFF_4C_C8_FF,
            );
        }
        MachineScreenInfo::Drive { powered, populated } => {
            let pop_s = populated.to_string();
            let status_s = crate::i18n::tr(if powered {
                "ae2.ui.status.online"
            } else {
                "ae2.ui.status.offline"
            });
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.drive.status", &[&pop_s, &status_s]),
                [ox + 12.0, oy + 68.0],
                text_col,
                false,
            );
        }
        MachineScreenInfo::WirelessAp {
            boosters,
            range,
            drain_ae_t,
        } => {
            let range_s = format!("{range:.0}");
            let b_s = boosters.to_string();
            let d_s = drain_ae_t.to_string();
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.wireless_ap.range", &[&range_s, &b_s, &d_s]),
                [ox + 12.0, oy + 26.0],
                text_col,
                false,
            );
        }
        MachineScreenInfo::GrowthAccelerator { powered } => {
            let cost_ae = (GrowthAcceleratorState::ENERGY_DRAIN_MAE_PER_TICK / MAE_PER_AE).to_string();
            let key = if powered {
                "ae2.ui.growth.accelerating"
            } else {
                "ae2.ui.growth.unpowered"
            };
            host.text(
                event.batch,
                &crate::i18n::tr_fmt(key, &[&cost_ae]),
                [ox + 12.0, oy + 28.0],
                text_col,
                false,
            );
        }
        MachineScreenInfo::None => {
            // Fall back to server container `event.data` slots when provided (progress/max_progress)
            if let (Some(&prog), Some(&max_p)) = (event.data.first(), event.data.get(1))
                && max_p > 0
            {
                let frac = (prog as f32 / max_p as f32).clamp(0.0, 1.0);
                host.fill(event.batch, [ox + 88.0, oy + 40.0, 22.0, 6.0], 0xFF_20_24_2C);
                host.fill(
                    event.batch,
                    [ox + 88.0, oy + 40.0, 22.0 * frac, 6.0],
                    0xFF_38_E8_FF,
                );
            }
            if event.block == "ae2:spatial_io_port" {
                let swap_lbl = crate::i18n::tr("ae2.ui.btn.swap");
                draw_button_chip(host, event.batch, [ox + 72.0, oy + 28.0, 44.0, 14.0], &swap_lbl, true);
            }
        }
    }
}

pub fn on_screen_click(host: &dyn Host, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
    if !block_has_native_screen(event.block) {
        return None;
    }
    let rel = menu_id_to_screen_rel(event.block);
    let style = load_or_resolve_style(host, rel);
    let (pw, _, _, _, _) = build_container_layout(event.block, &style);
    let [mx, my] = event.at;

    if let Some(topic) = &style.help_topic
        && point_in(mx, my, [pw - 20.0, 4.0, 14.0, 12.0])
    {
        guideme_ui::open_guide_topic(host, topic);
        return Some(100);
    }

    let bare = event.block.strip_prefix("ae2:").unwrap_or(event.block);
    let btn_id = match bare {
        "inscriber" if point_in(mx, my, [8.0, 22.0, 26.0, 12.0]) => Some(1),
        "inscriber" if point_in(mx, my, [8.0, 36.0, 26.0, 12.0]) => Some(2),
        "condenser" if point_in(mx, my, [126.0, 52.0, 40.0, 14.0]) => Some(3),
        "io_port" if point_in(mx, my, [68.0, 22.0, 40.0, 14.0]) => Some(4),
        "io_port" if point_in(mx, my, [68.0, 40.0, 40.0, 14.0]) => Some(5),
        "spatial_anchor" if point_in(mx, my, [12.0, 44.0, 74.0, 14.0]) => Some(6),
        "spatial_io_port" if point_in(mx, my, [72.0, 28.0, 44.0, 14.0]) => Some(7),
        _ => None,
    };

    // Returning `Some(btn_id)` routes `ContainerButtonClick` directly to server `Hooks::menu_button`
    // (avoiding duplicate toggling via `MachineConfigUpdate`).
    btn_id
}

pub fn on_screen_tooltip(host: &dyn Host, event: &mut ScreenTooltipEvent<'_>) {
    if !block_has_native_screen(event.block) {
        return;
    }
    let rel = menu_id_to_screen_rel(event.block);
    let style = load_or_resolve_style(host, rel);
    let (pw, _, _, _, _) = build_container_layout(event.block, &style);
    let [mx, my] = event.at;

    if style.help_topic.is_some() && point_in(mx, my, [pw - 20.0, 4.0, 14.0, 12.0]) {
        event.lines.push(crate::i18n::tr("ae2.ui.help_tooltip"));
        return;
    }

    let pos_opt = host.screen_pos().map(arr_to_pos);
    match read_machine_screen_info(host, event.block, pos_opt) {
        MachineScreenInfo::Inscriber {
            progress,
            max_progress,
            buffer_ae,
            ..
        } if point_in(mx, my, [134.0, 38.0, 10.0, 22.0]) => {
            let pct = ((progress.saturating_mul(100)) / max_progress.max(1)).to_string();
            let buf_s = buffer_ae.to_string();
            event
                .lines
                .push(crate::i18n::tr_fmt("ae2.ui.inscriber.tooltip", &[&pct, &buf_s]));
        }
        MachineScreenInfo::SpatialAnchor {
            chunks, drain_ae_t, ..
        } if point_in(mx, my, [12.0, 44.0, 74.0, 14.0]) => {
            let chunks_s = chunks.to_string();
            let drain_s = drain_ae_t.to_string();
            event.lines.push(crate::i18n::tr_fmt(
                "ae2.ui.spatial_anchor.tooltip",
                &[&chunks_s, &drain_s],
            ));
        }
        _ => {}
    }
}

pub fn on_screen_render_post(host: &dyn Host, event: &mut ScreenRenderPostEvent<'_>) {
    if host.mod_screen() != Some("ae2") || AE2_SCREEN_CLOSE_REQ.load(Ordering::Acquire) {
        return;
    }

    let (active, rel_path, term_snap) = {
        let Ok(guard) = ui_session().lock() else {
            return;
        };
        (
            guard.active,
            guard.screen_rel_path.clone(),
            guard.terminal.clone(),
        )
    };

    match active {
        ActiveAe2Ui::None => return,
        ActiveAe2Ui::Guide => {
            guideme_ui::render_guide_screen(host, event);
            return;
        }
        ActiveAe2Ui::Screen => {}
    }

    let style = load_or_resolve_style(host, &rel_path);
    let [_, _, rw, rh] = event.screen.rect;
    host.fill(event.batch, [0.0, 0.0, rw, rh], 0x72_08_0B_12);

    let panel = panel_bounds(event.screen.rect, &style);
    let [px, py, pw, ph] = panel;
    let text_col = style.palette_color("DEFAULT_TEXT_COLOR", 0xFF_413F54) & 0x00FF_FFFF;

    // Draw background from resolved AE2 screen JSON stylesheet (terminalStyle or static background)
    if let Some(ts) = &style.terminal_style {
        let h_src = ts.header.src_rect.map(|v| v as f32);
        let f_src = ts.first_row.src_rect.map(|v| v as f32);
        let r_src = ts.row.src_rect.map(|v| v as f32);
        let l_src = ts.last_row.src_rect.map(|v| v as f32);
        let b_src = ts.bottom.src_rect.map(|v| v as f32);
        let mut cy = py;
        host.sprite(event.batch, &sprite_from_screen_tex(&ts.header.texture), h_src, [px, cy, pw, h_src[3]]);
        cy += h_src[3];
        host.sprite(event.batch, &sprite_from_screen_tex(&ts.first_row.texture), f_src, [px, cy, pw, f_src[3]]);
        cy += f_src[3];
        for _ in 0..4 {
            host.sprite(event.batch, &sprite_from_screen_tex(&ts.row.texture), r_src, [px, cy, pw, r_src[3]]);
            cy += r_src[3];
        }
        host.sprite(event.batch, &sprite_from_screen_tex(&ts.last_row.texture), l_src, [px, cy, pw, l_src[3]]);
        cy += l_src[3];
        host.sprite(event.batch, &sprite_from_screen_tex(&ts.bottom.texture), b_src, [px, cy, pw, b_src[3]]);
    } else if let Some(bg) = &style.background {
        let src = bg.src_rect.map(|v| v as f32);
        host.sprite(event.batch, &sprite_from_screen_tex(&bg.texture), src, panel);
    } else {
        host.fill(event.batch, panel, 0xF0_C6_C6_C6);
        host.fill(event.batch, [px + 2.0, py + 2.0, pw - 4.0, ph - 4.0], 0xF0_DB_DE_E4);
    }

    // Header title + Help `?` + Close `X`
    let max_title_w = if matches!(term_snap.sub_screen, TerminalSubScreen::Main) {
        68.0
    } else {
        (pw - 50.0).max(60.0)
    };
    let header_title = truncate_to_width(host, &crate::i18n::menu_title(&term_snap.menu_id), max_title_w);
    host.text(
        event.batch,
        &header_title,
        [px + 8.0, py + 6.0],
        text_col,
        false,
    );
    draw_button_chip(host, event.batch, [px + pw - 38.0, py + 3.0, 16.0, 13.0], "?", style.help_topic.is_some());
    draw_button_chip(host, event.batch, [px + pw - 20.0, py + 3.0, 16.0, 13.0], "X", false);

    match &term_snap.sub_screen {
        TerminalSubScreen::Main => {
            // Search input bar
            host.fill(event.batch, [px + 80.0, py + 4.0, 72.0, 12.0], 0xE8_1C_20_28);
            let search_placeholder = crate::i18n::tr("ae2.ui.search_placeholder");
            let q_disp = if term_snap.search_query.is_empty() {
                search_placeholder.as_str()
            } else {
                term_snap.search_query.as_str()
            };
            host.text(event.batch, q_disp, [px + 83.0, py + 6.0], 0xF2_F2_F2, false);

            // Side utility controls (Sort-By / Sort-Dir / View / CPUs)
            let sort_lbl = crate::i18n::tr(match term_snap.sort_by {
                TerminalSortBy::Quantity => "ae2.ui.sort.qty",
                TerminalSortBy::Name => "ae2.ui.sort.name",
                TerminalSortBy::ModId => "ae2.ui.sort.mod",
            });
            let dir_lbl = match term_snap.sort_dir {
                TerminalSortDir::Asc => "^",
                TerminalSortDir::Desc => "v",
            };
            let view_lbl = crate::i18n::tr(match term_snap.view_mode {
                TerminalViewMode::All => "ae2.ui.view.all",
                TerminalViewMode::StoredOnly => "ae2.ui.view.stored",
                TerminalViewMode::CraftableOnly => "ae2.ui.view.craftable",
            });
            draw_button_chip(host, event.batch, [px - 44.0, py + 18.0, 26.0, 14.0], &sort_lbl, false);
            draw_button_chip(host, event.batch, [px - 16.0, py + 18.0, 14.0, 14.0], dir_lbl, false);
            draw_button_chip(host, event.batch, [px - 30.0, py + 34.0, 28.0, 14.0], &view_lbl, false);
            draw_button_chip(
                host,
                event.batch,
                [px - 30.0, py + 50.0, 28.0, 14.0],
                &format!("C:{}", term_snap.active_cpu_jobs),
                term_snap.active_cpu_jobs > 0,
            );
            let dep_lbl = crate::i18n::tr("ae2.ui.btn.deposit");
            draw_button_chip(
                host,
                event.batch,
                [px - 30.0, py + 66.0, 28.0, 14.0],
                &dep_lbl,
                false,
            );
            if term_snap.menu_id.contains("pattern_encoding") {
                let enc_lbl = crate::i18n::tr("ae2.ui.btn.encode");
                draw_button_chip(
                    host,
                    event.batch,
                    [px - 30.0, py + 82.0, 28.0, 14.0],
                    &enc_lbl,
                    false,
                );
            }

            // 9xN u128 Virtual Item Grid
            let list = term_snap.filtered_sorted_entries();
            let total_rows = list.len().div_ceil(9);
            let max_scroll = total_rows.saturating_sub(term_snap.visible_rows);
            let start = term_snap.scroll_row.min(max_scroll) * 9;
            let mouse = event.screen.mouse;
            let mut hovered: Option<&TerminalEntryView> = None;

            for slot_idx in 0..(9 * term_snap.visible_rows) {
                let col = (slot_idx % 9) as f32;
                let row = (slot_idx / 9) as f32;
                let sx = px + 9.0 + col * 18.0;
                let sy = py + 18.0 + row * 18.0;

                if let Some(entry) = list.get(start + slot_idx).copied() {
                    let hstack = HorizonItemStack::new(ae_key_id_str(&entry.key), 1);
                    let count_str = if entry.stored_amount > 0 {
                        Some(format_compact_u128(entry.stored_amount))
                    } else if entry.craftable {
                        Some(crate::i18n::tr("ae2.ui.btn.craft"))
                    } else {
                        None
                    };
                    host.gui_draw_item_with(event.batch, &hstack, [sx, sy], count_str.as_deref());

                    if mouse[0] >= sx && mouse[0] < sx + 18.0 && mouse[1] >= sy && mouse[1] < sy + 18.0 {
                        host.fill(event.batch, [sx, sy, 16.0, 16.0], 0x55_AC_E9_FF);
                        hovered = Some(entry);
                    }
                }
            }

            // Visual scrollbar beside the grid
            let track_h = (term_snap.visible_rows as f32) * 18.0 - 2.0;
            host.fill(event.batch, [px + pw - 16.0, py + 18.0, 8.0, track_h], 0x90_20_24_2E);
            let thumb_h = if total_rows <= term_snap.visible_rows {
                track_h
            } else {
                (track_h * (term_snap.visible_rows as f32 / total_rows as f32)).max(12.0)
            };
            let thumb_t = if max_scroll == 0 {
                0.0
            } else {
                (term_snap.scroll_row.min(max_scroll) as f32) / (max_scroll as f32)
            };
            let thumb_y = py + 18.0 + thumb_t * (track_h - thumb_h);
            host.fill(event.batch, [px + pw - 15.0, thumb_y, 6.0, thumb_h], 0xE8_70_A8_FF);

            if let Some(h) = hovered {
                let key_id = ae_key_id_str(&h.key);
                let localized = crate::i18n::item_or_block_name(key_id);
                let disp = if localized != key_id {
                    localized
                } else {
                    h.display_name.clone()
                };
                let stored_s = h.stored_amount.to_string();
                host.gui_tooltip(
                    event.batch,
                    &[
                        Text::legacy(&disp),
                        crate::i18n::text_fmt("ae2.ui.terminal.entry_hint", &[&stored_s]),
                    ],
                    mouse,
                );
            }
        }
        TerminalSubScreen::CraftAmount { target, amount } => {
            let target_name = crate::i18n::item_or_block_name(ae_key_id_str(target));
            let amt_s = amount.to_string();
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.craft.target", &[&target_name]),
                [px + 12.0, py + 28.0],
                text_col,
                false,
            );
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.craft.amount", &[&amt_s]),
                [px + 12.0, py + 44.0],
                0x2B_4D_8C,
                false,
            );
            draw_button_chip(host, event.batch, [px + 12.0, py + 62.0, 32.0, 15.0], "+1", false);
            draw_button_chip(host, event.batch, [px + 48.0, py + 62.0, 36.0, 15.0], "+10", false);
            draw_button_chip(host, event.batch, [px + 88.0, py + 62.0, 40.0, 15.0], "+100", false);
            draw_button_chip(host, event.batch, [px + 12.0, py + 81.0, 32.0, 15.0], "-1", false);
            draw_button_chip(host, event.batch, [px + 48.0, py + 81.0, 36.0, 15.0], "-10", false);
            draw_button_chip(host, event.batch, [px + 88.0, py + 81.0, 40.0, 15.0], "-100", false);
            let next_lbl = crate::i18n::tr("ae2.ui.btn.next");
            let cancel_lbl = crate::i18n::tr("ae2.ui.btn.cancel");
            draw_button_chip(host, event.batch, [px + 12.0, py + 104.0, 64.0, 16.0], &next_lbl, true);
            draw_button_chip(host, event.batch, [px + 84.0, py + 104.0, 64.0, 16.0], &cancel_lbl, false);
        }
        TerminalSubScreen::CraftConfirm {
            target,
            amount,
            bytes_required,
            missing_count,
            step_count,
        } => {
            let target_name = crate::i18n::item_or_block_name(ae_key_id_str(target));
            let amt_s = amount.to_string();
            let bytes_s = bytes_required.to_string();
            let steps_s = step_count.to_string();
            let missing_s = missing_count.to_string();
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.craft.plan", &[&target_name, &amt_s]),
                [px + 12.0, py + 30.0],
                text_col,
                false,
            );
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.craft.bytes_steps", &[&bytes_s, &steps_s]),
                [px + 12.0, py + 46.0],
                text_col,
                false,
            );
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.craft.missing", &[&missing_s]),
                [px + 12.0, py + 62.0],
                if *missing_count > 0 { 0xCE_24_01 } else { 0x1E_6E_2A },
                false,
            );
            let start_lbl = crate::i18n::tr("ae2.ui.btn.start");
            let back_lbl = crate::i18n::tr("ae2.ui.btn.back");
            draw_button_chip(
                host,
                event.batch,
                [px + 12.0, py + 98.0, 68.0, 16.0],
                &start_lbl,
                *missing_count == 0,
            );
            draw_button_chip(host, event.batch, [px + 88.0, py + 98.0, 64.0, 16.0], &back_lbl, false);
        }
        TerminalSubScreen::CraftingCpuMonitor { active_jobs } => {
            let jobs_s = active_jobs.to_string();
            host.text(
                event.batch,
                &crate::i18n::tr_fmt("ae2.ui.craft.cpu_jobs", &[&jobs_s]),
                [px + 12.0, py + 34.0],
                text_col,
                false,
            );
            let back_lbl = crate::i18n::tr("ae2.ui.btn.back");
            draw_button_chip(host, event.batch, [px + 12.0, py + 98.0, 64.0, 16.0], &back_lbl, false);
        }
    }
}

fn point_in(mx: f32, my: f32, r: [f32; 4]) -> bool {
    mx >= r[0] && mx <= r[0] + r[2] && my >= r[1] && my <= r[1] + r[3]
}

pub fn on_screen_mouse_button_pressed_pre(
    host: &dyn Host,
    event: &mut ScreenMouseButtonPressedPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some("ae2") {
        return Flow::Continue;
    }

    let (active, rel_path) = {
        let Ok(guard) = ui_session().lock() else {
            return Flow::Continue;
        };
        (guard.active, guard.screen_rel_path.clone())
    };
    match active {
        ActiveAe2Ui::None => return Flow::Continue,
        ActiveAe2Ui::Guide => return guideme_ui::on_mouse_pressed(host, event),
        ActiveAe2Ui::Screen => {}
    }

    let style = load_or_resolve_style(host, &rel_path);
    let [px, py, pw, _ph] = panel_bounds(event.screen.rect, &style);
    let [mx, my] = event.screen.mouse;

    // Close (`X`)
    if point_in(mx, my, [px + pw - 20.0, py + 3.0, 16.0, 13.0]) {
        if let Ok(mut s) = ui_session().lock() {
            s.active = ActiveAe2Ui::None;
        }
        AE2_SCREEN_CLOSE_REQ.store(true, Ordering::Release);
        return Flow::Cancel;
    }

    // Help (`?`) -> Jump directly into AE2 Guidebook topic!
    if point_in(mx, my, [px + pw - 38.0, py + 3.0, 16.0, 13.0]) {
        let topic = style.help_topic.as_deref().unwrap_or("index.md");
        guideme_ui::open_guide_topic(host, topic);
        return Flow::Cancel;
    }

    let shift_down = host.has_shift_down() || (event.modifiers & 1) != 0;
    let ctrl_down = host.has_control_down() || (event.modifiers & 2) != 0;

    if let Ok(mut s) = ui_session().lock() {
        match s.terminal.sub_screen.clone() {
            TerminalSubScreen::Main => {
                if point_in(mx, my, [px - 44.0, py + 18.0, 26.0, 14.0]) {
                    s.terminal.sort_by = match s.terminal.sort_by {
                        TerminalSortBy::Quantity => TerminalSortBy::Name,
                        TerminalSortBy::Name => TerminalSortBy::ModId,
                        TerminalSortBy::ModId => TerminalSortBy::Quantity,
                    };
                    return Flow::Cancel;
                }
                if point_in(mx, my, [px - 16.0, py + 18.0, 14.0, 14.0]) {
                    s.terminal.sort_dir = match s.terminal.sort_dir {
                        TerminalSortDir::Asc => TerminalSortDir::Desc,
                        TerminalSortDir::Desc => TerminalSortDir::Asc,
                    };
                    return Flow::Cancel;
                }
                if point_in(mx, my, [px - 30.0, py + 34.0, 28.0, 14.0]) {
                    s.terminal.view_mode = match s.terminal.view_mode {
                        TerminalViewMode::All => TerminalViewMode::StoredOnly,
                        TerminalViewMode::StoredOnly => TerminalViewMode::CraftableOnly,
                        TerminalViewMode::CraftableOnly => TerminalViewMode::All,
                    };
                    return Flow::Cancel;
                }
                if point_in(mx, my, [px - 30.0, py + 50.0, 28.0, 14.0]) {
                    s.terminal.open_cpu_monitor();
                    return Flow::Cancel;
                }
                if point_in(mx, my, [px - 30.0, py + 66.0, 28.0, 14.0]) {
                    let menu_id = s.terminal.menu_id.clone();
                    s.pending_packets.push(Ae2NetPacket::TerminalAction {
                        menu_id,
                        action: "deposit_hand".into(),
                        key: None,
                        amount: 64,
                    });
                    return Flow::Cancel;
                }
                if s.terminal.menu_id.contains("pattern_encoding")
                    && point_in(mx, my, [px - 30.0, py + 82.0, 28.0, 14.0])
                {
                    let menu_id = s.terminal.menu_id.clone();
                    let target_key = s
                        .terminal
                        .filtered_sorted_entries()
                        .first()
                        .map(|e| e.key.clone());
                    s.pending_packets.push(Ae2NetPacket::TerminalAction {
                        menu_id,
                        action: "encode_pattern".into(),
                        key: target_key,
                        amount: 1,
                    });
                    return Flow::Cancel;
                }

                // Grid click -> Ctrl/Middle click or Craftable-only entry opens CraftAmount;
                // normal Left/Right/Shift click extracts from network storage.
                let start = s.terminal.scroll_row * 9;
                let clicked = {
                    let list = s.terminal.filtered_sorted_entries();
                    let mut hit = None;
                    for slot_idx in 0..(9 * s.terminal.visible_rows) {
                        let col = (slot_idx % 9) as f32;
                        let row = (slot_idx / 9) as f32;
                        let sx = px + 9.0 + col * 18.0;
                        let sy = py + 18.0 + row * 18.0;
                        if point_in(mx, my, [sx, sy, 16.0, 16.0])
                            && let Some(e) = list.get(start + slot_idx).copied()
                        {
                            hit = Some((e.key.clone(), e.stored_amount, e.craftable));
                            break;
                        }
                    }
                    hit
                };
                if let Some((key, stored, craftable)) = clicked {
                    let wants_craft =
                        (craftable && stored == 0) || event.button == 2 || ctrl_down;
                    if wants_craft {
                        s.terminal.open_craft_amount(key);
                    } else if stored > 0 {
                        let action = if shift_down {
                            "extract_quick"
                        } else if event.button == 1 {
                            "extract_half"
                        } else {
                            "extract_stack"
                        };
                        let menu_id = s.terminal.menu_id.clone();
                        s.pending_packets.push(Ae2NetPacket::TerminalAction {
                            menu_id,
                            action: action.to_owned(),
                            key: Some(key),
                            amount: stored.min(64),
                        });
                    }
                }
            }
            TerminalSubScreen::CraftAmount { .. } => {
                if point_in(mx, my, [px + 12.0, py + 62.0, 32.0, 15.0]) {
                    s.terminal.adjust_craft_amount(1);
                } else if point_in(mx, my, [px + 48.0, py + 62.0, 36.0, 15.0]) {
                    s.terminal.adjust_craft_amount(10);
                } else if point_in(mx, my, [px + 88.0, py + 62.0, 40.0, 15.0]) {
                    s.terminal.adjust_craft_amount(100);
                } else if point_in(mx, my, [px + 12.0, py + 81.0, 32.0, 15.0]) {
                    s.terminal.adjust_craft_amount(-1);
                } else if point_in(mx, my, [px + 48.0, py + 81.0, 36.0, 15.0]) {
                    s.terminal.adjust_craft_amount(-10);
                } else if point_in(mx, my, [px + 88.0, py + 81.0, 40.0, 15.0]) {
                    s.terminal.adjust_craft_amount(-100);
                } else if point_in(mx, my, [px + 12.0, py + 104.0, 64.0, 16.0]) {
                    s.terminal.advance_to_confirm(128, 0, 1);
                } else if point_in(mx, my, [px + 84.0, py + 104.0, 64.0, 16.0]) {
                    s.terminal.back_to_main();
                }
            }
            TerminalSubScreen::CraftConfirm {
                target,
                amount,
                missing_count,
                ..
            } => {
                if point_in(mx, my, [px + 12.0, py + 98.0, 68.0, 16.0]) && missing_count == 0 {
                    s.pending_packets.push(Ae2NetPacket::CraftOrderRequest {
                        target_key: target,
                        amount,
                        auto_start: true,
                    });
                    s.terminal.open_cpu_monitor();
                } else if point_in(mx, my, [px + 88.0, py + 98.0, 64.0, 16.0]) {
                    s.terminal.back_to_main();
                }
            }
            TerminalSubScreen::CraftingCpuMonitor { .. } => {
                if point_in(mx, my, [px + 12.0, py + 98.0, 64.0, 16.0]) {
                    s.terminal.back_to_main();
                }
            }
        }
    }

    Flow::Cancel
}

pub fn on_screen_mouse_scrolled_pre(
    host: &dyn Host,
    event: &mut ScreenMouseScrolledPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some("ae2") {
        return Flow::Continue;
    }
    let active = ui_session().lock().map(|g| g.active).unwrap_or(ActiveAe2Ui::None);
    if active == ActiveAe2Ui::Guide {
        return guideme_ui::on_mouse_scrolled(host, event);
    }
    if active == ActiveAe2Ui::Screen
        && let Ok(mut s) = ui_session().lock()
    {
        if event.scroll[1] > 0.0 {
            s.terminal.scroll_row = s.terminal.scroll_row.saturating_sub(1);
        } else if event.scroll[1] < 0.0 {
            s.terminal.scroll_row = s.terminal.scroll_row.saturating_add(1);
        }
        return Flow::Cancel;
    }
    Flow::Continue
}

pub fn on_screen_key_pressed_pre(
    host: &dyn Host,
    event: &mut ScreenKeyPressedPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some("ae2") {
        return Flow::Continue;
    }
    let active = ui_session().lock().map(|g| g.active).unwrap_or(ActiveAe2Ui::None);
    if event.key == "key.keyboard.escape" {
        if active == ActiveAe2Ui::Screen
            && let Ok(mut s) = ui_session().lock()
            && s.terminal.sub_screen != TerminalSubScreen::Main
        {
            s.terminal.back_to_main();
            return Flow::Cancel;
        }
        if let Ok(mut s) = ui_session().lock() {
            s.active = ActiveAe2Ui::None;
        }
        AE2_SCREEN_CLOSE_REQ.store(true, Ordering::Release);
        return Flow::Cancel;
    }
    if active == ActiveAe2Ui::Guide {
        return guideme_ui::on_key_pressed(host, event);
    }
    if active == ActiveAe2Ui::Screen
        && let Ok(mut s) = ui_session().lock()
    {
        if event.key == "key.keyboard.backspace" {
            s.terminal.search_query.pop();
            return Flow::Cancel;
        }
        if event.key == "key.keyboard.enter" || event.key == "key.keyboard.kp_enter" {
            match s.terminal.sub_screen.clone() {
                TerminalSubScreen::CraftAmount { .. } => s.terminal.advance_to_confirm(128, 0, 1),
                TerminalSubScreen::CraftConfirm {
                    target,
                    amount,
                    missing_count,
                    ..
                } if missing_count == 0 => {
                    s.pending_packets.push(Ae2NetPacket::CraftOrderRequest {
                        target_key: target,
                        amount,
                        auto_start: true,
                    });
                    s.terminal.open_cpu_monitor();
                }
                _ => {}
            }
            return Flow::Cancel;
        }
    }
    let _ = KeyCode::Escape;
    Flow::Continue
}

pub fn on_screen_char_typed_pre(
    host: &dyn Host,
    event: &mut ScreenCharTypedPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some("ae2") {
        return Flow::Continue;
    }
    let active = ui_session().lock().map(|g| g.active).unwrap_or(ActiveAe2Ui::None);
    if active == ActiveAe2Ui::Guide {
        return guideme_ui::on_char_typed(host, event);
    }
    if active == ActiveAe2Ui::Screen
        && !event.c.is_control()
        && let Ok(mut s) = ui_session().lock()
    {
        s.terminal.search_query.push(event.c);
        s.terminal.scroll_row = 0;
        return Flow::Cancel;
    }
    Flow::Continue
}

/// Enriches AE2 items/cells/tools/patterns with live storage, energy, and guidebook tooltips.
pub fn on_tooltip(host: &dyn Host, event: &mut TooltipEvent<'_>) {
    let id = event.stack.item.as_ref();
    if !id.starts_with("ae2:") {
        return;
    }

    if id == "ae2:guide" {
        event.lines.push((
            crate::i18n::text("ae2.tooltip.guide"),
            0xFF_87_8F_A5,
        ));
    } else if id.starts_with("ae2:item_storage_cell_") || id.starts_with("ae2:fluid_storage_cell_") {
        let used = read_custom_u128(event.stack, "used_bytes");
        let total = read_custom_u128(event.stack, "total_bytes");
        let types = read_custom_u128(event.stack, "used_types");
        let max_types = if id.starts_with("ae2:fluid_storage_cell_") {
            5
        } else {
            63
        };
        if let (Some(u), Some(t)) = (used, total) {
            let u_s = u.to_string();
            let t_s = t.to_string();
            event.lines.push((
                crate::i18n::text_fmt("ae2.tooltip.cell_bytes", &[&u_s, &t_s]),
                0xFF_AC_E9_FF,
            ));
        } else {
            let max_s = max_types.to_string();
            event.lines.push((
                crate::i18n::text_fmt("ae2.tooltip.cell_capacity_hint", &[&max_s]),
                0xFF_AC_E9_FF,
            ));
        }
        if let Some(tp) = types {
            let tp_s = tp.to_string();
            let max_s = max_types.to_string();
            event.lines.push((
                crate::i18n::text_fmt("ae2.tooltip.cell_types", &[&tp_s, &max_s]),
                0xFF_70_D2_FF,
            ));
        }
    } else if let Some(cur_mae) = read_custom_u128(event.stack, "energy_mae") {
        let cur_ae = (cur_mae / MAE_PER_AE).to_string();
        if let Some(max_mae) = read_custom_u128(event.stack, "max_energy_mae") {
            let max_ae = (max_mae / MAE_PER_AE).to_string();
            event.lines.push((
                crate::i18n::text_fmt("ae2.tooltip.stored_energy_max", &[&cur_ae, &max_ae]),
                0xFF_69_B9_FF,
            ));
        } else {
            event.lines.push((
                crate::i18n::text_fmt("ae2.tooltip.stored_energy", &[&cur_ae]),
                0xFF_69_B9_FF,
            ));
        }
    } else if id == "ae2:crafting_pattern" || id == "ae2:processing_pattern" || id == "ae2:smithing_table_pattern" || id == "ae2:stonecutting_pattern" {
        event.lines.push((
            crate::i18n::text("ae2.tooltip.encoded_pattern"),
            0xFF_9B_B8_E8,
        ));
    } else if id == "ae2:memory_card" {
        event.lines.push((
            crate::i18n::text("ae2.tooltip.memory_card"),
            0xFF_B0_C4_DE,
        ));
    } else if id == "ae2:facade" {
        event.lines.push((
            crate::i18n::text("ae2.tooltip.facade"),
            0xFF_B0_C4_DE,
        ));
    }

    if guideme_ui::guide_topic_for_item(host, id).is_some() {
        event.lines.push((
            crate::i18n::text("ae2.tooltip.guide_available"),
            0xFF_7A_8A_A6,
        ));
    }
}
