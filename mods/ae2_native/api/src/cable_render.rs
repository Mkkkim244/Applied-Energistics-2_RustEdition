//! CableBus dynamic multipart renderer (176 baked cable & P2P models + 54 upstream part models,
//! smart cable channel illumination strips, Mimic Facades in `draw_block`, Storage/Conversion Monitor
//! `draw_item` + `draw_text` `u128` counters, and Spatial Anchor/Pylon `WorldPrimitives` overlays)
//! (`cable_render.rs`).

use horizon_client::mod_api::{
    BlockEntityDraw, BlockEntityRenderBoundingBoxEvent, BlockEntitySubmitEvent, CubeFace,
    DisplayContext, Host, ItemStack as HorizonItemStack, StandaloneModelsEvent, Text,
    WorldPrimitivesEvent, WorldSubmitEvent,
};

use crate::domain::acl::engine::BlockPos;
use crate::domain::cable_bus::{CablePartKind, CableType, FacadeState};
use crate::domain::contracts::{AEColor, Facing};
use crate::domain::native_bridge::format_compact_u128;
use crate::domain::world_state::universe_lock;
use crate::grid_runtime::{arr_to_pos, current_dimension};

const WHITE_FACES: [Option<CubeFace<'static>>; 6] =
    [Some(CubeFace {
        sprite: "horizon/white",
        uv: None,
    }); 6];

const BAKED_CABLE_FAMILIES: [&str; 5] = [
    "cable_glass",
    "cable_covered",
    "cable_smart",
    "cable_dense_covered",
    "cable_dense_smart",
];

const STATIC_PART_MODELS: &[&str] = &[
    "ae2:part/baked/p2p_tunnel_me",
    "ae2:part/baked/p2p_tunnel_redstone",
    "ae2:part/baked/p2p_tunnel_item",
    "ae2:part/baked/p2p_tunnel_fluid",
    "ae2:part/baked/p2p_tunnel_fe",
    "ae2:part/baked/p2p_tunnel_light",
    "ae2:part/display_base",
    "ae2:part/display_off",
    "ae2:part/display_status_off",
    "ae2:part/display_status_on",
    "ae2:part/display_status_has_channel",
    "ae2:part/terminal_off",
    "ae2:part/terminal_on",
    "ae2:part/crafting_terminal_off",
    "ae2:part/crafting_terminal_on",
    "ae2:part/pattern_encoding_terminal_off",
    "ae2:part/pattern_encoding_terminal_on",
    "ae2:part/pattern_access_terminal_off",
    "ae2:part/pattern_access_terminal_on",
    "ae2:part/monitor_base",
    "ae2:part/monitor_bright_off",
    "ae2:part/monitor_bright_on",
    "ae2:part/monitor_medium_off",
    "ae2:part/monitor_medium_on",
    "ae2:part/monitor_dark_off",
    "ae2:part/monitor_dark_on",
    "ae2:part/storage_monitor_off",
    "ae2:part/storage_monitor_on",
    "ae2:part/storage_monitor_locked_off",
    "ae2:part/storage_monitor_locked_on",
    "ae2:part/conversion_monitor_off",
    "ae2:part/conversion_monitor_on",
    "ae2:part/conversion_monitor_locked_off",
    "ae2:part/conversion_monitor_locked_on",
    "ae2:part/import_bus_base",
    "ae2:part/import_bus_off",
    "ae2:part/import_bus_on",
    "ae2:part/import_bus_has_channel",
    "ae2:part/export_bus_base",
    "ae2:part/export_bus_off",
    "ae2:part/export_bus_on",
    "ae2:part/export_bus_has_channel",
    "ae2:part/storage_bus_base",
    "ae2:part/storage_bus_off",
    "ae2:part/storage_bus_on",
    "ae2:part/storage_bus_has_channel",
    "ae2:part/interface_base",
    "ae2:part/interface_off",
    "ae2:part/interface_on",
    "ae2:part/interface_has_channel",
    "ae2:part/pattern_provider_base",
    "ae2:part/quartz_fiber",
    "ae2:part/cable_anchor",
    "ae2:part/energy_acceptor",
    "ae2:part/level_emitter_base_off",
    "ae2:part/level_emitter_base_on",
    "ae2:part/level_emitter_status_off",
    "ae2:part/level_emitter_status_on",
    "ae2:part/level_emitter_status_has_channel",
    "ae2:part/toggle_bus_base",
    "ae2:part/inverted_toggle_bus_base",
    "ae2:part/toggle_bus_status_off",
    "ae2:part/toggle_bus_status_on",
    "ae2:part/toggle_bus_status_has_channel",
    "ae2:part/transition_plane_off",
    "ae2:part/transition_plane_on",
    "ae2:part/transition_plane_has_channel",
    "ae2:part/p2p_tunnel_status_off",
    "ae2:part/p2p_tunnel_status_on",
    "ae2:part/p2p_tunnel_status_has_channel",
];

/// Rotates a model authored facing `Facing::North` (`-Z`) onto `face`.
pub fn rotate_from_north(draw: &mut BlockEntityDraw, face: Facing) {
    match face {
        Facing::North => {}
        Facing::South => draw.rotate_about([0.0, 1.0, 0.0], 180.0, [0.5, 0.5, 0.5]),
        Facing::West => draw.rotate_about([0.0, 1.0, 0.0], 90.0, [0.5, 0.5, 0.5]),
        Facing::East => draw.rotate_about([0.0, 1.0, 0.0], -90.0, [0.5, 0.5, 0.5]),
        Facing::Up => draw.rotate_about([1.0, 0.0, 0.0], 90.0, [0.5, 0.5, 0.5]),
        Facing::Down => draw.rotate_about([1.0, 0.0, 0.0], -90.0, [0.5, 0.5, 0.5]),
    }
}

fn cable_family_prefix(ct: CableType) -> &'static str {
    match ct {
        CableType::Glass => "cable_glass",
        CableType::Covered => "cable_covered",
        CableType::Smart => "cable_smart",
        CableType::DenseCovered => "cable_dense_covered",
        CableType::DenseSmart => "cable_dense_smart",
    }
}

fn p2p_head_model(tunnel_type: &str) -> &'static str {
    if tunnel_type.contains("redstone") {
        "ae2:part/baked/p2p_tunnel_redstone"
    } else if tunnel_type.contains("item") {
        "ae2:part/baked/p2p_tunnel_item"
    } else if tunnel_type.contains("fluid") {
        "ae2:part/baked/p2p_tunnel_fluid"
    } else if tunnel_type.contains("fe") || tunnel_type.contains("energy") {
        "ae2:part/baked/p2p_tunnel_fe"
    } else if tunnel_type.contains("light") {
        "ae2:part/baked/p2p_tunnel_light"
    } else {
        "ae2:part/baked/p2p_tunnel_me"
    }
}

fn baked_cable_color_slug(color: AEColor) -> &'static str {
    match color {
        AEColor::Transparent => "transparent",
        _ => color.slug(),
    }
}

pub fn on_standalone_models(event: &mut StandaloneModelsEvent<'_>) {
    for fam in BAKED_CABLE_FAMILIES {
        for color in AEColor::ALL {
            let slug = baked_cable_color_slug(color);
            event.models.push(format!("ae2:part/baked/{fam}_{slug}_center"));
            event.models.push(format!("ae2:part/baked/{fam}_{slug}_connection"));
        }
    }
    for &model in STATIC_PART_MODELS {
        event.models.push(model.to_owned());
    }
    for block_model in [
        "ae2:block/charger",
        "ae2:block/inscriber",
        "ae2:block/spatial_pylon",
        "ae2:block/quantum_ring",
    ] {
        event.models.push(block_model.to_owned());
    }
}

pub fn on_block_entity_render_bounding_box(
    event: &mut BlockEntityRenderBoundingBoxEvent<'_>,
) {
    if event.block.starts_with("ae2:") {
        *event.bounds = [-0.1, -0.1, -0.1, 1.1, 1.1, 1.1];
    }
}

fn draw_smart_channel_bars_north_arm(
    host: &dyn Host,
    draw: &mut BlockEntityDraw,
    used: u32,
    dense: bool,
    color: AEColor,
) {
    let prev = draw.light;
    draw.light = 0x00F0_00F0;
    let tint = color.white_variant();
    if dense {
        let active_strips = (used / 8).min(4) + u32::from(used > 0 && used % 8 != 0);
        let lo = 4.2;
        let hi = 11.8;
        if active_strips >= 1 {
            let _ = host.draw_cube(draw, [lo, 11.6, 0.5], [hi, 12.1, 5.5], WHITE_FACES, tint);
        }
        if active_strips >= 2 {
            let _ = host.draw_cube(draw, [lo, 3.9, 0.5], [hi, 4.4, 5.5], WHITE_FACES, tint);
        }
        if active_strips >= 3 {
            let _ = host.draw_cube(draw, [3.9, lo, 0.5], [4.4, hi, 5.5], WHITE_FACES, 0xFF_FFFF);
        }
        if active_strips >= 4 {
            let _ = host.draw_cube(draw, [11.6, lo, 0.5], [12.1, hi, 5.5], WHITE_FACES, 0xFF_FFFF);
        }
    } else {
        let low_bars = used.min(4);
        let high_bars = used.saturating_sub(4).min(4);
        for i in 0..low_bars {
            let z0 = 0.8 + (i as f32) * 1.1;
            let _ = host.draw_cube(draw, [5.7, 9.9, z0], [10.3, 10.3, z0 + 0.65], WHITE_FACES, tint);
        }
        for i in 0..high_bars {
            let z0 = 0.8 + (i as f32) * 1.1;
            let _ = host.draw_cube(
                draw,
                [5.7, 5.7, z0],
                [10.3, 6.1, z0 + 0.65],
                WHITE_FACES,
                0xFF_FFFF,
            );
        }
    }
    draw.light = prev;
}

fn scale_rgb(rgb: u32, factor: f32) -> u32 {
    let r = (((rgb >> 16) & 0xFF) as f32 * factor).round().clamp(0.0, 255.0) as u32;
    let g = (((rgb >> 8) & 0xFF) as f32 * factor).round().clamp(0.0, 255.0) as u32;
    let b = ((rgb & 0xFF) as f32 * factor).round().clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | b
}

fn draw_north_display_layer(
    host: &dyn Host,
    draw: &mut BlockEntityDraw,
    z_texels: f32,
    sprite: &str,
    tint: u32,
) -> bool {
    let faces = [
        None,
        None,
        Some(CubeFace {
            sprite,
            uv: Some([2.0, 2.0, 14.0, 14.0]),
        }),
        None,
        None,
        None,
    ];
    host.draw_cube(draw, [2.0, 2.0, z_texels], [14.0, 14.0, 2.0], faces, tint)
}

fn draw_part_on_north(
    host: &dyn Host,
    draw: &mut BlockEntityDraw,
    pos: BlockPos,
    part: &CablePartKind,
    powered: bool,
    has_channel: bool,
) -> bool {
    let status_suffix = if !powered {
        "off"
    } else if has_channel {
        "has_channel"
    } else {
        "on"
    };
    let on_off = if powered { "on" } else { "off" };

    match part {
        CablePartKind::QuartzFiber => host.draw_model(draw, "ae2:part/quartz_fiber", 0xFF_FFFF),
        CablePartKind::CableAnchor => host.draw_model(draw, "ae2:part/cable_anchor", 0xFF_FFFF),
        CablePartKind::EnergyAcceptorPart => {
            host.draw_model(draw, "ae2:part/energy_acceptor", 0xFF_FFFF)
        }
        CablePartKind::ToggleBus {
            inverted,
            powered: active_redstone,
        } => {
            let base = if *inverted {
                "ae2:part/inverted_toggle_bus_base"
            } else {
                "ae2:part/toggle_bus_base"
            };
            let ok = host.draw_model(draw, base, 0xFF_FFFF);
            let st = if !powered {
                "ae2:part/toggle_bus_status_off"
            } else if *active_redstone ^ *inverted {
                "ae2:part/toggle_bus_status_has_channel"
            } else {
                "ae2:part/toggle_bus_status_on"
            };
            let _ = host.draw_model(draw, st, 0xFF_FFFF);
            ok
        }
        CablePartKind::IlluminatedPanel { tier, color } => {
            let ok = host.draw_model(draw, "ae2:part/monitor_base", 0xFF_FFFF);
            let factor = if powered { 1.0 } else { 0.35 };
            let base_rgb = match tier {
                crate::domain::cable_bus::IlluminatedPanelTier::Bright => color.white_variant(),
                crate::domain::cable_bus::IlluminatedPanelTier::SemiDark => color.medium_variant(),
                crate::domain::cable_bus::IlluminatedPanelTier::Dark => color.black_variant(),
            };
            let prev = draw.light;
            if powered {
                draw.light = 0x00F0_00F0;
            }
            if !draw_north_display_layer(
                host,
                draw,
                -0.02,
                "ae2:part/monitor_light",
                scale_rgb(base_rgb, factor),
            ) {
                let panel_model = match tier {
                    crate::domain::cable_bus::IlluminatedPanelTier::Bright => {
                        format!("ae2:part/monitor_bright_{on_off}")
                    }
                    crate::domain::cable_bus::IlluminatedPanelTier::SemiDark => {
                        format!("ae2:part/monitor_medium_{on_off}")
                    }
                    crate::domain::cable_bus::IlluminatedPanelTier::Dark => {
                        format!("ae2:part/monitor_dark_{on_off}")
                    }
                };
                let _ = host.draw_model(draw, &panel_model, color.white_variant());
            }
            draw.light = prev;
            ok
        }
        CablePartKind::Terminal { color }
        | CablePartKind::CraftingTerminal { color }
        | CablePartKind::PatternEncodingTerminal { color }
        | CablePartKind::PatternAccessTerminal { color } => {
            let ok = host.draw_model(draw, "ae2:part/display_base", 0xFF_FFFF);
            let face_prefix = match part {
                CablePartKind::Terminal { .. } => "terminal",
                CablePartKind::CraftingTerminal { .. } => "crafting_terminal",
                CablePartKind::PatternEncodingTerminal { .. } => "pattern_encoding_terminal",
                CablePartKind::PatternAccessTerminal { .. } => "pattern_access_terminal",
                _ => "terminal",
            };
            let prev = draw.light;
            if powered {
                draw.light = 0x00F0_00F0;
            }
            let factor = if powered { 1.0 } else { 0.35 };
            let ok_d = draw_north_display_layer(
                host,
                draw,
                -0.02,
                &format!("ae2:part/{face_prefix}_dark"),
                scale_rgb(color.black_variant(), factor),
            );
            let ok_m = draw_north_display_layer(
                host,
                draw,
                -0.04,
                &format!("ae2:part/{face_prefix}_medium"),
                scale_rgb(color.medium_variant(), factor),
            );
            let ok_b = draw_north_display_layer(
                host,
                draw,
                -0.06,
                &format!("ae2:part/{face_prefix}_bright"),
                scale_rgb(color.white_variant(), factor),
            );
            if !(ok_d | ok_m | ok_b) {
                let _ = host.draw_model(
                    draw,
                    &format!("ae2:part/{face_prefix}_{on_off}"),
                    color.white_variant(),
                );
            }
            let _ = host.draw_model(draw, &format!("ae2:part/display_status_{status_suffix}"), 0xFF_FFFF);
            draw.light = prev;
            ok
        }
        CablePartKind::StorageMonitor {
            color,
            locked,
            displayed_item,
            displayed_count,
        }
        | CablePartKind::ConversionMonitor {
            color,
            locked,
            displayed_item,
            displayed_count,
        } => {
            let is_conv = matches!(part, CablePartKind::ConversionMonitor { .. });
            let kind_name = if is_conv {
                "conversion_monitor"
            } else {
                "storage_monitor"
            };
            let lock_suffix = if *locked { "_locked" } else { "" };
            let ok = host.draw_model(draw, "ae2:part/display_base", 0xFF_FFFF);
            let prev = draw.light;
            if powered {
                draw.light = 0x00F0_00F0;
            }
            let factor = if powered { 1.0 } else { 0.35 };
            let ok_d = if *locked {
                draw_north_display_layer(
                    host,
                    draw,
                    -0.02,
                    &format!("ae2:part/{kind_name}_dark_locked"),
                    scale_rgb(color.black_variant(), factor),
                )
            } else {
                false
            };
            let ok_m = draw_north_display_layer(
                host,
                draw,
                -0.04,
                &format!("ae2:part/{kind_name}_medium"),
                scale_rgb(color.medium_variant(), factor),
            );
            let ok_b = draw_north_display_layer(
                host,
                draw,
                -0.06,
                &format!("ae2:part/{kind_name}_bright"),
                scale_rgb(color.white_variant(), factor),
            );
            if !(ok_d | ok_m | ok_b) {
                let _ = host.draw_model(
                    draw,
                    &format!("ae2:part/{kind_name}{lock_suffix}_{on_off}"),
                    color.white_variant(),
                );
            }
            let _ = host.draw_model(draw, &format!("ae2:part/display_status_{status_suffix}"), 0xFF_FFFF);

            if let Some(item_id) = displayed_item {
                let seed = pos.x.wrapping_mul(73856093) ^ pos.y.wrapping_mul(19349663) ^ pos.z;
                draw.push();
                draw.translate([0.5, 0.56, -0.025]);
                draw.rotate_about([0.0, 1.0, 0.0], 180.0, [0.0, 0.0, 0.0]);
                draw.scale([0.36, 0.36, 0.04]);
                let _ = host.draw_item(
                    draw,
                    &HorizonItemStack::new(item_id.as_str(), 1),
                    DisplayContext::Fixed,
                    None,
                    seed,
                );
                draw.pop();

                let label = format_compact_u128(*displayed_count);
                let text_w = host.text_width(&label);
                draw.push();
                draw.translate([0.5, 0.30, -0.015]);
                draw.rotate_about([0.0, 1.0, 0.0], 180.0, [0.0, 0.0, 0.0]);
                draw.scale([1.0 / 64.0, -1.0 / 64.0, 1.0 / 64.0]);
                let _ = host.draw_text(
                    draw,
                    &Text::legacy(&label),
                    [-text_w * 0.5, 0.0],
                    0xFF_FFFF,
                    true,
                    0x10_1018,
                );
                draw.pop();
            }
            draw.light = prev;
            ok
        }
        CablePartKind::ImportBus => {
            let ok = host.draw_model(draw, "ae2:part/import_bus_base", 0xFF_FFFF);
            let _ = host.draw_model(draw, &format!("ae2:part/import_bus_{status_suffix}"), 0xFF_FFFF);
            ok
        }
        CablePartKind::ExportBus => {
            let ok = host.draw_model(draw, "ae2:part/export_bus_base", 0xFF_FFFF);
            let _ = host.draw_model(draw, &format!("ae2:part/export_bus_{status_suffix}"), 0xFF_FFFF);
            ok
        }
        CablePartKind::StorageBus => {
            let ok = host.draw_model(draw, "ae2:part/storage_bus_base", 0xFF_FFFF);
            let _ = host.draw_model(draw, &format!("ae2:part/storage_bus_{status_suffix}"), 0xFF_FFFF);
            ok
        }
        CablePartKind::InterfacePart => {
            let ok = host.draw_model(draw, "ae2:part/interface_base", 0xFF_FFFF);
            let _ = host.draw_model(draw, &format!("ae2:part/interface_{status_suffix}"), 0xFF_FFFF);
            ok
        }
        CablePartKind::PatternProviderPart => {
            host.draw_model(draw, "ae2:part/pattern_provider_base", 0xFF_FFFF)
        }
        CablePartKind::StorageLevelEmitter | CablePartKind::EnergyLevelEmitter => {
            let ok = host.draw_model(draw, &format!("ae2:part/level_emitter_base_{on_off}"), 0xFF_FFFF);
            let _ = host.draw_model(
                draw,
                &format!("ae2:part/level_emitter_status_{status_suffix}"),
                0xFF_FFFF,
            );
            ok
        }
        CablePartKind::AnnihilationPlane | CablePartKind::FormationPlane => {
            host.draw_model(draw, &format!("ae2:part/transition_plane_{status_suffix}"), 0xFF_FFFF)
        }
        CablePartKind::P2pTunnel { tunnel_type, .. } => {
            let ok = host.draw_model(draw, p2p_head_model(tunnel_type.as_str()), 0xFF_FFFF);
            let _ = host.draw_model(draw, &format!("ae2:part/p2p_tunnel_status_{status_suffix}"), 0xFF_FFFF);
            ok
        }
        CablePartKind::CustomPart { .. } => false,
    }
}

pub fn submit_cable_bus(host: &dyn Host, event: &mut BlockEntitySubmitEvent<'_>) {
    let dim = current_dimension(host);
    let pos = arr_to_pos(event.pos);

    let snapshot = {
        let Ok(guard) = universe_lock().try_read() else {
            return;
        };
        guard.dim(&dim).and_then(|d| {
            let bus = d.cable_buses.get(&pos)?.clone();
            let node = d.node_positions.get(&pos).and_then(|nid| d.grid_graph.node(*nid));
            Some((
                bus,
                node.map(|n| n.active).unwrap_or(false),
                node.map(|n| n.assigned_channel).unwrap_or(false),
            ))
        })
    };
    let Some((bus, node_active, node_assigned)) = snapshot else {
        return;
    };

    let core_powered = bus.core.as_ref().is_some_and(|c| c.powered);
    let powered = core_powered || node_active;
    let has_channel = node_assigned
        || (core_powered && bus.core.as_ref().is_some_and(|c| c.used_channels > 0));

    // 1. Center Cable & Connected Arms via baked AE2 models + Smart cable channel strips
    if let Some(core) = &bus.core {
        let fam = cable_family_prefix(core.cable_type);
        let slug = baked_cable_color_slug(core.color);
        let center_model = format!("ae2:part/baked/{fam}_{slug}_center");
        let conn_model = format!("ae2:part/baked/{fam}_{slug}_connection");

        if !host.draw_model(event.draw, &center_model, 0xFF_FFFF) {
            let hw_t = (core.cable_type.core_half_width() as f32) * 16.0;
            let _ = host.draw_cube(
                event.draw,
                [8.0 - hw_t, 8.0 - hw_t, 8.0 - hw_t],
                [8.0 + hw_t, 8.0 + hw_t, 8.0 + hw_t],
                WHITE_FACES,
                core.color.medium_variant(),
            );
        }

        for face in Facing::ALL {
            let connected = core.is_connected(face);
            let attached_part = bus.parts[face.bit_index() as usize].as_ref();
            if connected {
                event.draw.push();
                rotate_from_north(event.draw, face);
                if !host.draw_model(event.draw, &conn_model, 0xFF_FFFF) {
                    let hw_t = (core.cable_type.core_half_width() as f32) * 16.0;
                    let _ = host.draw_cube(
                        event.draw,
                        [8.0 - hw_t, 8.0 - hw_t, 0.0],
                        [8.0 + hw_t, 8.0 + hw_t, 8.0 - hw_t],
                        WHITE_FACES,
                        core.color.medium_variant(),
                    );
                }
                if core.cable_type.is_smart() && core.powered && core.used_channels > 0 {
                    draw_smart_channel_bars_north_arm(
                        host,
                        event.draw,
                        core.used_channels,
                        core.cable_type.is_dense(),
                        core.color,
                    );
                }
                event.draw.pop();
            } else if let Some(part) = attached_part {
                let part_back = (part.aabb_on_face(Facing::North).max[2] as f32)
                    .max(3.0 / 16.0)
                    .min(0.42);
                let z_scale = (0.5 - part_back) / 0.5;
                event.draw.push();
                rotate_from_north(event.draw, face);
                event.draw.translate([0.0, 0.0, part_back]);
                event.draw.scale([1.0, 1.0, z_scale]);
                if !host.draw_model(event.draw, &conn_model, 0xFF_FFFF) {
                    let hw_t = (core.cable_type.core_half_width() as f32) * 16.0;
                    let _ = host.draw_cube(
                        event.draw,
                        [8.0 - hw_t, 8.0 - hw_t, 0.0],
                        [8.0 + hw_t, 8.0 + hw_t, 8.0 - hw_t],
                        WHITE_FACES,
                        core.color.medium_variant(),
                    );
                }
                event.draw.pop();
            }
        }
    }

    // 2. Directional Sub-parts & Mimic Facades
    for face in Facing::ALL {
        let idx = face.bit_index() as usize;
        if let Some(part) = &bus.parts[idx] {
            event.draw.push();
            rotate_from_north(event.draw, face);
            let prev = event.draw.light;
            if part.emits_light() > 0 && powered {
                event.draw.light = 0x00F0_00F0;
            }
            if !draw_part_on_north(host, event.draw, pos, part, powered, has_channel) {
                let aabb = part.aabb_on_face(Facing::North);
                let _ = host.draw_cube(
                    event.draw,
                    [
                        (aabb.min[0] as f32) * 16.0,
                        (aabb.min[1] as f32) * 16.0,
                        (aabb.min[2] as f32) * 16.0,
                    ],
                    [
                        (aabb.max[0] as f32) * 16.0,
                        (aabb.max[1] as f32) * 16.0,
                        (aabb.max[2] as f32) * 16.0,
                    ],
                    WHITE_FACES,
                    0x8A98A8,
                );
            }
            event.draw.light = prev;
            event.draw.pop();
        }

        if !bus.hide_facades
            && let Some(facade) = &bus.facades[idx]
        {
            event.draw.push();
            rotate_from_north(event.draw, face);
            event.draw.translate([0.001, 0.001, 0.0]);
            event.draw.scale([0.998, 0.998, 2.0 / 16.0]);
            let prev = event.draw.light;
            if facade.mimic_light_level > 0 {
                let lv = (facade.mimic_light_level as u32) * 16;
                event.draw.light = lv | (lv << 16);
            }
            if !host.draw_block(event.draw, facade.mimic_block_id.as_str(), &[]) {
                event.draw.pop();
                event.draw.push();
                let aabb = FacadeState::aabb_on_face(face);
                let _ = host.draw_cube(
                    event.draw,
                    [
                        (aabb.min[0] as f32) * 16.0,
                        (aabb.min[1] as f32) * 16.0,
                        (aabb.min[2] as f32) * 16.0,
                    ],
                    [
                        (aabb.max[0] as f32) * 16.0,
                        (aabb.max[1] as f32) * 16.0,
                        (aabb.max[2] as f32) * 16.0,
                    ],
                    WHITE_FACES,
                    0xC8CDD6,
                );
            }
            event.draw.light = prev;
            event.draw.pop();
        }
    }
}

pub fn on_world_submit(_host: &dyn Host, _event: &mut WorldSubmitEvent<'_>) {
    // Monitor items and counts are rendered cleanly in-face inside `submit_cable_bus`.
}

pub fn on_world_primitives(host: &dyn Host, event: &mut WorldPrimitivesEvent<'_>) {
    let dim = current_dimension(host);
    let (anchors, pylons): (Vec<(BlockPos, bool, Vec<_>)>, Vec<BlockPos>) = {
        let Ok(guard) = universe_lock().try_read() else {
            return;
        };
        let Some(ds) = guard.dim(&dim) else {
            return;
        };
        let anc = ds
            .spatial_anchors
            .iter()
            .filter(|(_, a)| a.overlay_visible)
            .map(|(&p, a)| (p, a.active, a.active_chunks.iter().cloned().collect()))
            .collect();
        let pyl = ds.spatial_pylons.iter().copied().collect();
        (anc, pyl)
    };

    for (_pos, active, chunks) in anchors {
        let color = if active { 0xFF_38E8FF } else { 0xFF_FF4848 };
        for (cdim, ch) in chunks {
            if cdim != dim {
                continue;
            }
            let x0 = f64::from(ch.x * 16);
            let z0 = f64::from(ch.z * 16);
            event
                .primitives
                .box_outline([x0, 62.0, z0], [x0 + 16.0, 72.0, z0 + 16.0], color, 2.0);
        }
    }

    for pylon in pylons {
        event.primitives.box_outline(
            [
                f64::from(pylon.x) - 0.02,
                f64::from(pylon.y) - 0.02,
                f64::from(pylon.z) - 0.02,
            ],
            [
                f64::from(pylon.x) + 1.02,
                f64::from(pylon.y) + 1.02,
                f64::from(pylon.z) + 1.02,
            ],
            0xFF_7A66FF,
            2.0,
        );
    }
}
