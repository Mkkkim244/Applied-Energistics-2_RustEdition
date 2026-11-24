//! Sub-voxel CableBus raycasting, 1,024-state blockstate sync, Quartz Wrench / Color
//! Applicator / Wireless Terminal tool actions, and Level Emitter / comparator Redstone signals
//! (`cable_raycast.rs`).

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use horizon_client::mod_api::{
    AnalogOutputEvent, BlockSignalEvent, BlockStateId, DestroyBlockEvent, Direction,
    EquipmentSlot, Flow, Hand, HasAnalogOutputEvent, Host, IsSignalSourceEvent,
    ItemStack as HorizonItemStack, LevelHost, ParticleOptions, ParticleType, RightClickBlockV2Event,
    StateForPlacementEvent, Tag, UseItemEvent, UseItemOnEvent,
};

use crate::acl_interop::{domain_stack_to_horizon_stack, horizon_stack_to_domain_stack};
use crate::ctm_and_blocks::{
    cell_slot_from_horizon_stack, read_custom_u128, read_item_energy_mae, write_item_energy_mae,
};
use crate::domain::acl::engine::{BlockPos, Identifier, PlayerId, Vec3};
use crate::domain::cable_bus::{
    CableBusState, CablePartKind, CableType, CoreCableState, FacadeState, IlluminatedPanelTier,
    SubVoxelHit,
};
use crate::domain::classic_superset::SecurityPermission;
use crate::domain::contracts::{AEColor, Ae2Effect, Actionable, DeterministicRng, Facing};
use crate::domain::energy_grid::MAE_PER_AE;
use crate::domain::machines_world::{EntropyMode, create_quantum_entangled_pair};
use crate::domain::native_bridge::{
    AE2_SYNC_CHANNEL, CableBusInteractionOutcome, cable_bus_state_properties, interact_cable_bus,
};
use crate::domain::p2p_qnb::{MemoryCardState, P2pTunnelKind};
use crate::domain::storage_cells::{AeKey, CellSlot, CondenserMode};
use crate::domain::tools_wireless::{
    ChargedStaffState, ColorApplicatorState, EntropyManipulatorState, MatterCannonState,
    QuartzCuttingKnifeState, WirelessTerminalKind, WirelessTerminalState, dismantle_ae2_block,
};
use crate::domain::world_state::universe_lock;
use crate::grid_runtime::{
    ActiveTerminalTarget, arr_to_pos, block_name_for_state, build_portable_cell_delta,
    build_terminal_delta_for_player, check_grid_security, current_dimension, dimension_from_level,
    flush_effects, on_destroy_ae2_node_at, set_player_equipment_stack, set_player_terminal_target,
    spawn_horizon_item,
};

fn player_memory_cards() -> &'static Mutex<BTreeMap<u128, MemoryCardState>> {
    static CARDS: OnceLock<Mutex<BTreeMap<u128, MemoryCardState>>> = OnceLock::new();
    CARDS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn recent_bus_attach() -> &'static Mutex<BTreeMap<u128, (u64, BlockPos)>> {
    static ATTACH: OnceLock<Mutex<BTreeMap<u128, (u64, BlockPos)>>> = OnceLock::new();
    ATTACH.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn record_recent_bus_attach(player_uuid: Option<u128>, tick: u64, pos: BlockPos) {
    if let Some(uuid) = player_uuid
        && let Ok(mut recent) = recent_bus_attach().lock()
    {
        recent.insert(uuid, (tick, pos));
    }
}

fn recent_panel_open() -> &'static Mutex<BTreeMap<u128, (u64, BlockPos)>> {
    static OPENED: OnceLock<Mutex<BTreeMap<u128, (u64, BlockPos)>>> = OnceLock::new();
    OPENED.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn is_cable_bus_mainhand_tool(id: &str) -> bool {
    part_from_item_id(id).is_some()
        || attune_p2p_type(id).is_some()
        || matches!(
            id,
            "ae2:facade"
                | "ae2:color_applicator"
                | "ae2:memory_card"
                | "ae2:certus_quartz_wrench"
                | "ae2:nether_quartz_wrench"
                | "ae2:network_tool"
        )
}

fn is_acting_player_sneaking(host: &dyn Host, player_uuid: u128) -> bool {
    if let Some(p) = host.acting_player()
        && p.uuid == player_uuid
    {
        return p.sneaking;
    }
    host.find_entity_by_uuid(player_uuid)
        .and_then(|(_, eid, _)| host.entity(eid))
        .and_then(|eref| host.entity_is_shift_key_down(eref))
        .unwrap_or_else(|| host.sneaking())
}

fn give_or_drop_item(host: &mut dyn Host, player_uuid: Option<u128>, dim: &str, pos: BlockPos, item_id: &str) {
    let stack = HorizonItemStack::new(item_id, 1);
    if let Some(uuid) = player_uuid {
        if let Some(rem) = host.give_stack(uuid, stack.clone()) {
            if rem.count > 0 {
                let _ = spawn_horizon_item(host, dim, pos.center(), &rem);
            }
        }
    } else {
        let _ = spawn_horizon_item(host, dim, pos.center(), &stack);
    }
}

fn read_custom_str(stack: &HorizonItemStack, key: &str) -> Option<String> {
    let custom = stack.custom_data()?;
    for (k, v) in custom {
        if k.to_string_lossy() == key
            && let Tag::String(s) = v
        {
            return Some(s.to_string_lossy());
        }
    }
    None
}

fn write_custom_str(stack: &mut HorizonItemStack, key: &str, val: &str) {
    let mut map = stack.custom_data().cloned().unwrap_or_default();
    map.insert(key.into(), Tag::String(val.into()));
    stack
        .data_mut()
        .set_other("minecraft:custom_data", Some(Tag::Compound(map)));
    stack.tidy();
}

fn write_custom_u128(stack: &mut HorizonItemStack, key: &str, val: u128) {
    let mut map = stack.custom_data().cloned().unwrap_or_default();
    map.insert(key.into(), Tag::Long(val.min(i64::MAX as u128) as i64));
    stack
        .data_mut()
        .set_other("minecraft:custom_data", Some(Tag::Compound(map)));
    stack.tidy();
}

fn eq_slot_for_item(host: &dyn Host, player_uuid: u128, item_id: &str) -> EquipmentSlot {
    let main_matches = host
        .player_equipment(player_uuid, EquipmentSlot::MainHand)
        .as_ref()
        .is_some_and(|s| s.item.as_ref() == item_id);
    if main_matches {
        return EquipmentSlot::MainHand;
    }
    let off_matches = host
        .player_equipment(player_uuid, EquipmentSlot::OffHand)
        .as_ref()
        .is_some_and(|s| s.item.as_ref() == item_id);
    if off_matches {
        EquipmentSlot::OffHand
    } else {
        EquipmentSlot::MainHand
    }
}

fn face_vec_to_facing(face: [i32; 3]) -> Facing {
    match face {
        [0, -1, 0] => Facing::Down,
        [0, 1, 0] => Facing::Up,
        [0, 0, -1] => Facing::North,
        [0, 0, 1] => Facing::South,
        [-1, 0, 0] => Facing::West,
        _ => Facing::East,
    }
}

fn cable_from_item_id(id: &str) -> Option<(CableType, AEColor)> {
    let path = id.strip_prefix("ae2:")?;
    let (tier_str, color_str) = if let Some(rest) = path.strip_suffix("_glass_cable") {
        ("glass", rest)
    } else if let Some(rest) = path.strip_suffix("_covered_dense_cable") {
        ("dense_covered", rest)
    } else if let Some(rest) = path.strip_suffix("_smart_dense_cable") {
        ("dense_smart", rest)
    } else if let Some(rest) = path.strip_suffix("_dense_covered_cable") {
        ("dense_covered", rest)
    } else if let Some(rest) = path.strip_suffix("_dense_smart_cable") {
        ("dense_smart", rest)
    } else if let Some(rest) = path.strip_suffix("_covered_cable") {
        ("covered", rest)
    } else if let Some(rest) = path.strip_suffix("_smart_cable") {
        ("smart", rest)
    } else {
        return None;
    };

    let cable_type = match tier_str {
        "glass" => CableType::Glass,
        "covered" => CableType::Covered,
        "smart" => CableType::Smart,
        "dense_covered" => CableType::DenseCovered,
        "dense_smart" => CableType::DenseSmart,
        _ => return None,
    };

    let color = AEColor::ALL
        .iter()
        .copied()
        .find(|c| c.slug() == color_str)
        .unwrap_or(AEColor::Transparent);
    Some((cable_type, color))
}

fn core_cable_to_item_id(core: &CoreCableState) -> String {
    let fam = match core.cable_type {
        CableType::Glass => "glass_cable",
        CableType::Covered => "covered_cable",
        CableType::Smart => "smart_cable",
        CableType::DenseCovered => "covered_dense_cable",
        CableType::DenseSmart => "smart_dense_cable",
    };
    format!("ae2:{}_{}", core.color.slug(), fam)
}

fn p2p_kind_from_id(id: &str) -> Option<P2pTunnelKind> {
    match id {
        "ae2:me_p2p_tunnel" => Some(P2pTunnelKind::Me),
        "ae2:redstone_p2p_tunnel" => Some(P2pTunnelKind::Redstone),
        "ae2:item_p2p_tunnel" => Some(P2pTunnelKind::Item),
        "ae2:fluid_p2p_tunnel" => Some(P2pTunnelKind::Fluid),
        "ae2:fe_p2p_tunnel" => Some(P2pTunnelKind::Fe),
        "ae2:light_p2p_tunnel" => Some(P2pTunnelKind::Light),
        _ => None,
    }
}

fn part_from_item_id(id: &str) -> Option<CablePartKind> {
    match id {
        "ae2:quartz_fiber" => Some(CablePartKind::QuartzFiber),
        "ae2:toggle_bus" => Some(CablePartKind::ToggleBus {
            inverted: false,
            powered: false,
        }),
        "ae2:inverted_toggle_bus" => Some(CablePartKind::ToggleBus {
            inverted: true,
            powered: false,
        }),
        "ae2:cable_anchor" => Some(CablePartKind::CableAnchor),
        "ae2:monitor" => Some(CablePartKind::IlluminatedPanel {
            tier: IlluminatedPanelTier::Bright,
            color: AEColor::Transparent,
        }),
        "ae2:semi_dark_monitor" => Some(CablePartKind::IlluminatedPanel {
            tier: IlluminatedPanelTier::SemiDark,
            color: AEColor::Transparent,
        }),
        "ae2:dark_monitor" => Some(CablePartKind::IlluminatedPanel {
            tier: IlluminatedPanelTier::Dark,
            color: AEColor::Transparent,
        }),
        "ae2:terminal" => Some(CablePartKind::Terminal {
            color: AEColor::Transparent,
        }),
        "ae2:crafting_terminal" => Some(CablePartKind::CraftingTerminal {
            color: AEColor::Transparent,
        }),
        "ae2:pattern_encoding_terminal" => Some(CablePartKind::PatternEncodingTerminal {
            color: AEColor::Transparent,
        }),
        "ae2:pattern_access_terminal" => Some(CablePartKind::PatternAccessTerminal {
            color: AEColor::Transparent,
        }),
        "ae2:storage_monitor" => Some(CablePartKind::StorageMonitor {
            color: AEColor::Transparent,
            locked: false,
            displayed_item: None,
            displayed_count: 0,
        }),
        "ae2:conversion_monitor" => Some(CablePartKind::ConversionMonitor {
            color: AEColor::Transparent,
            locked: false,
            displayed_item: None,
            displayed_count: 0,
        }),
        "ae2:import_bus" => Some(CablePartKind::ImportBus),
        "ae2:export_bus" => Some(CablePartKind::ExportBus),
        "ae2:storage_bus" => Some(CablePartKind::StorageBus),
        "ae2:level_emitter" => Some(CablePartKind::StorageLevelEmitter),
        "ae2:energy_level_emitter" => Some(CablePartKind::EnergyLevelEmitter),
        "ae2:annihilation_plane" => Some(CablePartKind::AnnihilationPlane),
        "ae2:formation_plane" => Some(CablePartKind::FormationPlane),
        "ae2:cable_energy_acceptor" => Some(CablePartKind::EnergyAcceptorPart),
        "ae2:cable_interface" | "ae2:interface" => Some(CablePartKind::InterfacePart),
        "ae2:cable_pattern_provider" | "ae2:pattern_provider" => {
            Some(CablePartKind::PatternProviderPart)
        }
        "ae2:me_p2p_tunnel"
        | "ae2:redstone_p2p_tunnel"
        | "ae2:item_p2p_tunnel"
        | "ae2:fluid_p2p_tunnel"
        | "ae2:fe_p2p_tunnel"
        | "ae2:light_p2p_tunnel" => Some(CablePartKind::P2pTunnel {
            tunnel_type: Identifier::unchecked(id),
            frequency: 0,
            is_input: true,
        }),
        _ => None,
    }
}

fn part_to_item_id(part: &CablePartKind) -> String {
    match part {
        CablePartKind::QuartzFiber => "ae2:quartz_fiber".to_owned(),
        CablePartKind::ToggleBus { inverted: false, .. } => "ae2:toggle_bus".to_owned(),
        CablePartKind::ToggleBus { inverted: true, .. } => "ae2:inverted_toggle_bus".to_owned(),
        CablePartKind::CableAnchor => "ae2:cable_anchor".to_owned(),
        CablePartKind::IlluminatedPanel {
            tier: IlluminatedPanelTier::Bright,
            ..
        } => "ae2:monitor".to_owned(),
        CablePartKind::IlluminatedPanel {
            tier: IlluminatedPanelTier::SemiDark,
            ..
        } => "ae2:semi_dark_monitor".to_owned(),
        CablePartKind::IlluminatedPanel {
            tier: IlluminatedPanelTier::Dark,
            ..
        } => "ae2:dark_monitor".to_owned(),
        CablePartKind::Terminal { .. } => "ae2:terminal".to_owned(),
        CablePartKind::CraftingTerminal { .. } => "ae2:crafting_terminal".to_owned(),
        CablePartKind::PatternEncodingTerminal { .. } => "ae2:pattern_encoding_terminal".to_owned(),
        CablePartKind::PatternAccessTerminal { .. } => "ae2:pattern_access_terminal".to_owned(),
        CablePartKind::StorageMonitor { .. } => "ae2:storage_monitor".to_owned(),
        CablePartKind::ConversionMonitor { .. } => "ae2:conversion_monitor".to_owned(),
        CablePartKind::ImportBus => "ae2:import_bus".to_owned(),
        CablePartKind::ExportBus => "ae2:export_bus".to_owned(),
        CablePartKind::StorageBus => "ae2:storage_bus".to_owned(),
        CablePartKind::StorageLevelEmitter => "ae2:level_emitter".to_owned(),
        CablePartKind::EnergyLevelEmitter => "ae2:energy_level_emitter".to_owned(),
        CablePartKind::AnnihilationPlane => "ae2:annihilation_plane".to_owned(),
        CablePartKind::FormationPlane => "ae2:formation_plane".to_owned(),
        CablePartKind::EnergyAcceptorPart => "ae2:cable_energy_acceptor".to_owned(),
        CablePartKind::InterfacePart => "ae2:cable_interface".to_owned(),
        CablePartKind::PatternProviderPart => "ae2:cable_pattern_provider".to_owned(),
        CablePartKind::P2pTunnel { tunnel_type, .. } => tunnel_type.as_str().to_owned(),
        CablePartKind::CustomPart { part_id, .. } => part_id.as_str().to_owned(),
    }
}

fn attune_p2p_type(item_id: &str) -> Option<&'static str> {
    match item_id {
        "minecraft:redstone"
        | "minecraft:repeater"
        | "minecraft:comparator"
        | "minecraft:lever"
        | "minecraft:redstone_block"
        | "minecraft:redstone_torch" => Some("ae2:redstone_p2p_tunnel"),
        "minecraft:hopper"
        | "minecraft:chest"
        | "minecraft:trapped_chest"
        | "ae2:import_bus"
        | "ae2:export_bus"
        | "ae2:storage_bus"
        | "ae2:interface" => Some("ae2:item_p2p_tunnel"),
        "minecraft:bucket"
        | "minecraft:water_bucket"
        | "minecraft:lava_bucket"
        | "minecraft:milk_bucket" => Some("ae2:fluid_p2p_tunnel"),
        "ae2:energy_acceptor"
        | "ae2:energy_cell"
        | "ae2:dense_energy_cell"
        | "ae2:creative_energy_cell" => Some("ae2:fe_p2p_tunnel"),
        "minecraft:torch" | "minecraft:glowstone" => Some("ae2:light_p2p_tunnel"),
        "ae2:fluix_glass_cable" | "ae2:fluix_covered_cable" | "ae2:fluix_smart_cable" => {
            Some("ae2:me_p2p_tunnel")
        }
        _ => None,
    }
}

fn sync_cable_bus_blockstate(host: &mut dyn Host, pos: [i32; 3], props: [(&'static str, &'static str); 9]) {
    for (k, v) in props {
        let _ = host.set_block_property(pos, k, v);
    }
}

/// Computes block-local origin & unit direction for sub-voxel ray intersection.
fn local_ray_for_block(host: &dyn Host, block_pos: [i32; 3], fallback_face: [i32; 3]) -> ([f64; 3], [f64; 3]) {
    if let Some(hit) = host.raycast(6.0)
        && [hit.block_x, hit.block_y, hit.block_z] == block_pos
    {
        if let Some(player) = host.acting_player() {
            let eye = [
                player.position[0],
                player.position[1] + 1.62,
                player.position[2],
            ];
            let raw = [hit.x - eye[0], hit.y - eye[1], hit.z - eye[2]];
            let len = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt().max(1e-6);
            let dir = [raw[0] / len, raw[1] / len, raw[2] / len];
            let local = [
                eye[0] - f64::from(block_pos[0]),
                eye[1] - f64::from(block_pos[1]),
                eye[2] - f64::from(block_pos[2]),
            ];
            return (local, dir);
        }
    }
    let dir = [
        -f64::from(fallback_face[0]),
        -f64::from(fallback_face[1]),
        -f64::from(fallback_face[2]),
    ];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt().max(1.0);
    let ndir = [dir[0] / len, dir[1] / len, dir[2] / len];
    let origin = [0.5 - ndir[0] * 0.6, 0.5 - ndir[1] * 0.6, 0.5 - ndir[2] * 0.6];
    (origin, ndir)
}

pub fn on_right_click_block_v2(host: &mut dyn Host, event: &mut RightClickBlockV2Event) -> Flow {
    let target_id = host.block(event.pos);
    let dim = current_dimension(host);
    let pos = arr_to_pos(event.pos);
    let face = face_vec_to_facing(event.face);
    let acting = host.acting_player();
    let player_uuid = acting.as_ref().map(|p| p.uuid);
    let sneaking = player_uuid.is_some_and(|uuid| is_acting_player_sneaking(host, uuid));

    let held_stack = acting.as_ref().and_then(|p| {
        let slot = match event.hand {
            Hand::Main => EquipmentSlot::MainHand,
            Hand::Off => EquipmentSlot::OffHand,
        };
        host.player_equipment(p.uuid, slot)
    });
    let held_item = held_stack.as_ref().map(|s| s.item.as_ref().to_owned());

    // Guidebook shift-click on any AE2 block opens its specific topic page
    if held_item.as_deref() == Some("ae2:guide")
        && sneaking
        && let Some(slug) = target_id.strip_prefix("ae2:")
    {
        crate::guideme_ui::open_guide_topic(host, slug);
        return Flow::Cancel;
    }

    // Entropy Manipulator in-world heat/cool block transformation
    if held_item.as_deref() == Some("ae2:entropy_manipulator")
        && let Some(stack) = held_stack.as_ref()
    {
        let max_mae = read_custom_u128(stack, "max_energy_mae").unwrap_or(200_000 * MAE_PER_AE);
        let energy_mae = read_item_energy_mae(stack, max_mae);
        let mut tool = EntropyManipulatorState {
            mode: if sneaking {
                EntropyMode::Cool
            } else {
                EntropyMode::Heat
            },
            energy_mae,
            max_energy_mae: max_mae,
        };
        let target_ident = Identifier::parse(&target_id)
            .unwrap_or_else(|_| Identifier::unchecked("minecraft:stone"));
        let res = {
            let Ok(guard) = universe_lock().read() else {
                return Flow::Continue;
            };
            tool.apply_on_block(&dim, pos, &target_ident, &guard.recipes, &guard.server_config.power)
        };
        match res {
            Ok(effects) => {
                if let Some(uuid) = player_uuid {
                    let mut next = stack.clone();
                    write_item_energy_mae(&mut next, tool.energy_mae, tool.max_energy_mae);
                    let eq_slot = match event.hand {
                        Hand::Main => EquipmentSlot::MainHand,
                        Hand::Off => EquipmentSlot::OffHand,
                    };
                    let _ = set_player_equipment_stack(host, uuid, eq_slot, Some(next));
                }
                flush_effects(host, effects);
                return Flow::Cancel;
            }
            Err(err) if err.contains("power") => {
                if let Some(uuid) = player_uuid {
                    let _ = host.tell(uuid, crate::i18n::text("ae2.chat.out_of_power"));
                }
                return Flow::Cancel;
            }
            Err(_) => {}
        }
    }

    // Quartz Wrench / Network Tool on non-cable AE2 blocks
    if target_id.starts_with("ae2:") && target_id != "ae2:cable_bus" {
        if matches!(
            held_item.as_deref(),
            Some("ae2:certus_quartz_wrench" | "ae2:nether_quartz_wrench")
        ) {
            if let Some(uuid) = player_uuid {
                let sec_ok = universe_lock().read().ok().is_none_or(|g| {
                    let Some(ds) = g.dim(&dim) else {
                        return true;
                    };
                    let Some(&nid) = ds.node_positions.get(&pos) else {
                        return true;
                    };
                    let Some(node) = ds.grid_graph.node(nid) else {
                        return true;
                    };
                    check_grid_security(
                        ds,
                        node.grid_id,
                        PlayerId::from_u128(uuid),
                        SecurityPermission::Build,
                        &g.server_config.classic_superset,
                    )
                });
                if !sec_ok {
                    let _ = host.tell(uuid, crate::i18n::text("ae2.chat.security_denied"));
                    return Flow::Cancel;
                }
            }
            if sneaking {
                on_destroy_ae2_node_at(&dim, pos);
                let (_stk, fx) =
                    dismantle_ae2_block(&dim, pos, Identifier::unchecked(&target_id), None);
                flush_effects(host, fx);
            } else {
                let cur_prop = host.block_property(event.pos, "facing");
                let cur = cur_prop.as_deref().unwrap_or("north");
                let next = match cur {
                    "north" => "east",
                    "east" => "south",
                    "south" => "west",
                    "west" => "up",
                    "up" => "down",
                    _ => "north",
                };
                let _ = host.set_block_property(event.pos, "facing", next);
            }
            return Flow::Cancel;
        }
        if held_item.as_deref() == Some("ae2:network_tool") && !sneaking {
            if let Some(uuid) = player_uuid {
                let msg = {
                    let Ok(guard) = universe_lock().read() else {
                        return Flow::Cancel;
                    };
                    if let Some(ds) = guard.dim(&dim)
                        && let Some(&nid) = ds.node_positions.get(&pos)
                        && let Some(node) = ds.grid_graph.node(nid)
                        && let Some(status) = ds.grid_graph.network_status(node.grid_id)
                    {
                        let stored_ae = ds
                            .energy_grids
                            .get(&node.grid_id)
                            .map_or(0, |e| e.total_stored_mae() / MAE_PER_AE);
                        let gid_s = node.grid_id.0.to_string();
                        let on_s = status.online_nodes.to_string();
                        let tot_s = status.total_nodes.to_string();
                        let ch_s = status.total_channels_used.to_string();
                        let ae_s = stored_ae.to_string();
                        let idle_s = (status.idle_power_mae / (MAE_PER_AE as u64)).to_string();
                        crate::i18n::text_fmt(
                            "ae2.chat.network_tool_grid",
                            &[&gid_s, &on_s, &tot_s, &ch_s, &ae_s, &idle_s],
                        )
                    } else {
                        let target_name = crate::i18n::item_or_block_name(&target_id);
                        crate::i18n::text_fmt("ae2.chat.network_tool_unattached", &[&target_name])
                    }
                };
                let _ = host.tell(uuid, msg);
            }
            return Flow::Cancel;
        }
    }

    // Classic/Modern Tiny TNT detonation & Quantum Entangled Singularity forging
    if target_id == "ae2:tiny_tnt"
        && matches!(
            held_item.as_deref(),
            Some("minecraft:flint_and_steel" | "minecraft:fire_charge")
        )
    {
        if let Some(air_id) = host.default_state("minecraft:air") {
            let _ = host.set_block(dim.0.as_str(), event.pos, air_id, 3);
        }
        let center = pos.center();
        let _ = host.play_sound(
            "minecraft:entity.generic.explode",
            [center.x, center.y, center.z],
            1,
            0.8,
            1.2,
        );
        let _ = host.send_particles(
            &ParticleOptions::simple(ParticleType::Explosion),
            None,
            [center.x, center.y, center.z],
            [0.4, 0.4, 0.4],
            0.05,
            8,
        );

        let min = [center.x - 4.0, center.y - 4.0, center.z - 4.0];
        let max = [center.x + 4.0, center.y + 4.0, center.z + 4.0];
        let ents = host.item_entities(dim.0.as_str(), min, max);
        let domain_inputs: Vec<_> = ents
            .iter()
            .map(|e| horizon_stack_to_domain_stack(&e.stack))
            .collect();
        let pair_seed = universe_lock()
            .read()
            .map_or(1, |g| g.tick_counter ^ (pos.x as u64).wrapping_mul(31));
        if let Some((stack_a, stack_b)) =
            create_quantum_entangled_pair(&domain_inputs, true, pair_seed)
        {
            let mut need_singularity = true;
            let mut need_ender = true;
            for mut ent in ents {
                let id = ent.stack.item.as_ref().to_owned();
                if need_singularity && id == "ae2:singularity" && ent.stack.count > 0 {
                    need_singularity = false;
                    if ent.stack.count <= 1 {
                        let _ = host.remove_entity(dim.0.as_str(), ent.id);
                    } else {
                        ent.stack.count -= 1;
                        let _ = host.set_item_entity(dim.0.as_str(), ent.id, ent.stack);
                    }
                } else if need_ender
                    && matches!(id.as_str(), "ae2:ender_dust" | "minecraft:ender_pearl")
                    && ent.stack.count > 0
                {
                    need_ender = false;
                    if ent.stack.count <= 1 {
                        let _ = host.remove_entity(dim.0.as_str(), ent.id);
                    } else {
                        ent.stack.count -= 1;
                        let _ = host.set_item_entity(dim.0.as_str(), ent.id, ent.stack);
                    }
                }
            }
            let ha = domain_stack_to_horizon_stack(&stack_a);
            let hb = domain_stack_to_horizon_stack(&stack_b);
            let _ = spawn_horizon_item(host, dim.0.as_str(), center, &ha);
            let _ = spawn_horizon_item(host, dim.0.as_str(), center, &hb);
        }
        if held_item.as_deref() == Some("minecraft:fire_charge") {
            let _ = host.take_items("minecraft:fire_charge", 1);
        }
        return Flow::Cancel;
    }

    if target_id == "ae2:cable_bus" {
        if event.hand == Hand::Off
            && let Some(uuid) = player_uuid
        {
            let current_tick = universe_lock()
                .read()
                .ok()
                .map(|g| g.tick_counter)
                .unwrap_or(0);
            let recently_attached = recent_bus_attach()
                .lock()
                .ok()
                .and_then(|m| m.get(&uuid).copied())
                .is_some_and(|(last_tick, last_pos)| {
                    last_pos == pos && current_tick <= last_tick.saturating_add(1)
                });
            let mainhand_holds_bus_tool = held_item.is_none()
                && host
                    .player_equipment(uuid, EquipmentSlot::MainHand)
                    .is_some_and(|s| is_cable_bus_mainhand_tool(s.item.as_ref()));
            if recently_attached || mainhand_holds_bus_tool {
                return Flow::Cancel;
            }
        }
        let (ray_origin, ray_dir) = local_ray_for_block(host, event.pos, event.face);
        let applicator_state = held_stack
            .as_ref()
            .filter(|s| s.item.as_ref() == "ae2:color_applicator")
            .map(|s| {
                let color = read_custom_str(s, "color")
                    .and_then(|slug| AEColor::ALL.iter().copied().find(|c| c.slug() == slug))
                    .unwrap_or(AEColor::Transparent);
                let slug = color.slug();
                let charge_key = format!("charge_{slug}");
                let stored_charges = read_custom_u128(s, &charge_key).unwrap_or(0);
                let energy_mae = read_item_energy_mae(s, 200_000 * MAE_PER_AE);
                (color, charge_key, stored_charges, energy_mae)
            });
        let mut consumed_inv_paint: Option<String> = None;
        if let Some((color, _charge_key, stored_charges, energy_mae)) = &applicator_state {
            if *energy_mae < ColorApplicatorState::PAINT_COST_MAE {
                if let Some(uuid) = player_uuid {
                    let _ = host.tell(uuid, crate::i18n::text("ae2.chat.color_no_power"));
                }
                return Flow::Cancel;
            }
            if *stored_charges == 0 {
                let cands: Vec<String> = if *color == AEColor::Transparent {
                    vec!["minecraft:snowball".to_owned()]
                } else {
                    let slug = color.slug();
                    vec![
                        format!("ae2:{slug}_paint_ball"),
                        format!("ae2:{slug}_lumen_paint_ball"),
                        format!("minecraft:{slug}_dye"),
                    ]
                };
                for cand in cands {
                    if host.take_items(&cand, 1) > 0 {
                        consumed_inv_paint = Some(cand);
                        break;
                    }
                }
                if consumed_inv_paint.is_none() {
                    if let Some(uuid) = player_uuid {
                        let _ = host.tell(
                            uuid,
                            crate::i18n::text_fmt(
                                "ae2.chat.color_need_paint",
                                &[crate::i18n::color_name(*color)],
                            ),
                        );
                    }
                    return Flow::Cancel;
                }
            }
        }
        let paint_color = applicator_state.as_ref().map(|(c, ..)| *c);

        // Memory Card P2P copy / paste on P2P tunnel parts
        if held_item.as_deref() == Some("ae2:memory_card")
            && let Some(uuid) = player_uuid
        {
            let p2p_msg = {
                let Ok(mut guard) = universe_lock().write() else {
                    return Flow::Cancel;
                };
                let mut p2p_dirty = false;
                let msg = {
                    let ds = guard.dim_mut(&dim);
                    if let Some(bus) = ds.cable_buses.get_mut(&pos)
                        && let Some((crate::domain::cable_bus::SubVoxelHit::Part(hit_face), _)) =
                            bus.raycast_subvoxel(ray_origin, ray_dir, 8.0)
                        && let Some(CablePartKind::P2pTunnel {
                            tunnel_type,
                            frequency,
                            is_input,
                        }) = &mut bus.parts[hit_face.bit_index() as usize]
                        && let Some(kind) = p2p_kind_from_id(tunnel_type.as_str())
                    {
                        let tunnel_name = crate::i18n::item_or_block_name(tunnel_type.as_str());
                        let mut cards = player_memory_cards().lock().unwrap_or_else(|e| e.into_inner());
                        let card = cards.entry(uuid).or_default();
                        if sneaking {
                            if *frequency == 0 {
                                *frequency = ds.p2p_router.allocate_frequency();
                            }
                            *is_input = true;
                            card.copy_p2p_input(kind, *frequency);
                            p2p_dirty = true;
                            let freq_hex = format!("{:04X}", *frequency);
                            Some(crate::i18n::text_fmt(
                                "ae2.chat.memory_copied_p2p",
                                &[&tunnel_name, &freq_hex],
                            ))
                        } else if let Some(freq) = card.paste_p2p_output(kind) {
                            *frequency = freq;
                            *is_input = false;
                            p2p_dirty = true;
                            let freq_hex = format!("{freq:04X}");
                            Some(crate::i18n::text_fmt(
                                "ae2.chat.memory_pasted_p2p",
                                &[&tunnel_name, &freq_hex],
                            ))
                        } else {
                            Some(crate::i18n::text("ae2.chat.memory_no_p2p"))
                        }
                    } else {
                        None
                    }
                };
                if p2p_dirty {
                    guard.dirty = true;
                }
                msg
            };
            if let Some(msg) = p2p_msg {
                let _ = host.tell(uuid, msg);
                return Flow::Cancel;
            }
        }

        // Storage Monitor / Conversion Monitor binding, lock toggle, and deposit/extract
        if !matches!(
            held_item.as_deref(),
            Some(
                "ae2:certus_quartz_wrench"
                    | "ae2:nether_quartz_wrench"
                    | "ae2:memory_card"
                    | "ae2:color_applicator"
                    | "ae2:facade"
            )
        ) {
            enum MonitorFollowUp {
                None,
                Tell(horizon_client::mod_api::Text),
                ConversionDeposit {
                    bound_id: String,
                    hit_face: Facing,
                },
                ConversionExtract {
                    bound_id: String,
                    hit_face: Facing,
                },
            }

            let follow_up = {
                let Ok(mut guard) = universe_lock().write() else {
                    return Flow::Cancel;
                };
                let mut dirty_mon = false;
                let res = {
                    let ds = guard.dim_mut(&dim);
                    let gid_opt = ds
                        .node_positions
                        .get(&pos)
                        .and_then(|nid| ds.grid_graph.node(*nid))
                        .map(|n| n.grid_id);
                    let net_opt = gid_opt.and_then(|gid| ds.storage_networks.get(&gid));
                    if let Some(bus) = ds.cable_buses.get_mut(&pos)
                        && let Some((crate::domain::cable_bus::SubVoxelHit::Part(hit_face), _)) =
                            bus.raycast_subvoxel(ray_origin, ray_dir, 8.0)
                        && let Some(
                            part @ (CablePartKind::StorageMonitor { .. }
                            | CablePartKind::ConversionMonitor { .. }),
                        ) = &mut bus.parts[hit_face.bit_index() as usize]
                    {
                        let is_conv = matches!(part, CablePartKind::ConversionMonitor { .. });
                        let (locked, displayed_item, displayed_count) = match part {
                            CablePartKind::StorageMonitor {
                                locked,
                                displayed_item,
                                displayed_count,
                                ..
                            }
                            | CablePartKind::ConversionMonitor {
                                locked,
                                displayed_item,
                                displayed_count,
                                ..
                            } => (locked, displayed_item, displayed_count),
                            _ => unreachable!(),
                        };
                        let refresh_count = |item: &Option<Identifier>| -> u128 {
                            item.as_ref().map_or(0, |id| {
                                net_opt.map_or(0, |net| {
                                    net.snapshot_counter().get(&AeKey::item(id.as_str()))
                                })
                            })
                        };
                        let item_label = |item: &Option<Identifier>| -> String {
                            item.as_ref().map_or_else(
                                || crate::i18n::tr("ae2.chat.monitor_empty"),
                                |i| crate::i18n::item_or_block_name(i.as_str()),
                            )
                        };
                        if sneaking && held_item.is_none() {
                            *locked = !*locked;
                            *displayed_count = refresh_count(displayed_item);
                            dirty_mon = true;
                            let label = item_label(displayed_item);
                            let locked_s = (*locked).to_string();
                            MonitorFollowUp::Tell(crate::i18n::text_fmt(
                                "ae2.chat.monitor_locked",
                                &[&label, &locked_s],
                            ))
                        } else if !*locked
                            && let Some(ref hid) = held_item
                        {
                            *displayed_item = Some(Identifier::unchecked(hid));
                            *displayed_count = refresh_count(displayed_item);
                            dirty_mon = true;
                            let h_name = crate::i18n::item_or_block_name(hid);
                            let cnt_s = (*displayed_count).to_string();
                            MonitorFollowUp::Tell(crate::i18n::text_fmt(
                                "ae2.chat.monitor_bound",
                                &[&h_name, &cnt_s],
                            ))
                        } else if *locked
                            && is_conv
                            && let Some(ref bound) = *displayed_item
                        {
                            if held_item.as_deref() == Some(bound.as_str()) {
                                MonitorFollowUp::ConversionDeposit {
                                    bound_id: bound.as_str().to_owned(),
                                    hit_face,
                                }
                            } else if held_item.is_none() {
                                MonitorFollowUp::ConversionExtract {
                                    bound_id: bound.as_str().to_owned(),
                                    hit_face,
                                }
                            } else {
                                *displayed_count = refresh_count(displayed_item);
                                let b_name = crate::i18n::item_or_block_name(bound.as_str());
                                let cnt_s = (*displayed_count).to_string();
                                MonitorFollowUp::Tell(crate::i18n::text_fmt(
                                    "ae2.chat.conversion_monitor",
                                    &[&b_name, &cnt_s],
                                ))
                            }
                        } else {
                            let updated = refresh_count(displayed_item);
                            if *displayed_count != updated {
                                *displayed_count = updated;
                                dirty_mon = true;
                            }
                            let label = item_label(displayed_item);
                            let cnt_s = (*displayed_count).to_string();
                            let locked_s = (*locked).to_string();
                            MonitorFollowUp::Tell(crate::i18n::text_fmt(
                                "ae2.chat.monitor_status",
                                &[&label, &cnt_s, &locked_s],
                            ))
                        }
                    } else {
                        MonitorFollowUp::None
                    }
                };
                if dirty_mon {
                    guard.dirty = true;
                }
                res
            };

            match follow_up {
                MonitorFollowUp::Tell(msg) => {
                    if let Some(uuid) = player_uuid {
                        let _ = host.tell(uuid, msg);
                    }
                    return Flow::Cancel;
                }
                MonitorFollowUp::ConversionDeposit { bound_id, hit_face } => {
                    if let Some(uuid) = player_uuid
                        && let Some(mut hand) = held_stack.clone()
                        && hand.count > 0
                    {
                        let accepted = {
                            let Ok(mut guard) = universe_lock().write() else {
                                return Flow::Cancel;
                            };
                            let ds = guard.dim_mut(&dim);
                            let gid_opt = ds
                                .node_positions
                                .get(&pos)
                                .and_then(|nid| ds.grid_graph.node(*nid))
                                .map(|n| n.grid_id);
                            let acc = gid_opt
                                .and_then(|gid| ds.storage_networks.get_mut(&gid))
                                .map_or(0, |net| {
                                    net.insert_ae(
                                        AeKey::item(&bound_id),
                                        u128::from(hand.count),
                                        Actionable::Modulate,
                                    )
                                });
                            if acc > 0 {
                                ds.sync_storage_to_dimension_blocks();
                                if let Some(gid) = gid_opt
                                    && let Some(cnt) = ds
                                        .storage_networks
                                        .get(&gid)
                                        .map(|n| n.snapshot_counter().get(&AeKey::item(&bound_id)))
                                    && let Some(bus) = ds.cable_buses.get_mut(&pos)
                                    && let Some(CablePartKind::ConversionMonitor {
                                        displayed_count,
                                        ..
                                    }) = &mut bus.parts[hit_face.bit_index() as usize]
                                {
                                    *displayed_count = cnt;
                                }
                                guard.dirty = true;
                            }
                            acc
                        };
                        if accepted > 0 {
                            let taken = accepted.min(u128::from(hand.count)) as u32;
                            let next_slot = if taken >= hand.count {
                                None
                            } else {
                                hand.count -= taken;
                                Some(hand)
                            };
                            let eq_slot = match event.hand {
                                Hand::Main => EquipmentSlot::MainHand,
                                Hand::Off => EquipmentSlot::OffHand,
                            };
                            let _ = set_player_equipment_stack(host, uuid, eq_slot, next_slot);
                        }
                    }
                    return Flow::Cancel;
                }
                MonitorFollowUp::ConversionExtract { bound_id, hit_face } => {
                    if let Some(uuid) = player_uuid {
                        let taken = {
                            let Ok(mut guard) = universe_lock().write() else {
                                return Flow::Cancel;
                            };
                            let ds = guard.dim_mut(&dim);
                            let gid_opt = ds
                                .node_positions
                                .get(&pos)
                                .and_then(|nid| ds.grid_graph.node(*nid))
                                .map(|n| n.grid_id);
                            let got = gid_opt
                                .and_then(|gid| ds.storage_networks.get_mut(&gid))
                                .map_or(0, |net| {
                                    net.extract_ae(
                                        &AeKey::item(&bound_id),
                                        64,
                                        Actionable::Modulate,
                                    )
                                });
                            if got > 0 {
                                ds.sync_storage_to_dimension_blocks();
                                if let Some(gid) = gid_opt
                                    && let Some(cnt) = ds
                                        .storage_networks
                                        .get(&gid)
                                        .map(|n| n.snapshot_counter().get(&AeKey::item(&bound_id)))
                                    && let Some(bus) = ds.cable_buses.get_mut(&pos)
                                    && let Some(CablePartKind::ConversionMonitor {
                                        displayed_count,
                                        ..
                                    }) = &mut bus.parts[hit_face.bit_index() as usize]
                                {
                                    *displayed_count = cnt;
                                }
                                guard.dirty = true;
                            }
                            got
                        };
                        if taken > 0 {
                            let give = HorizonItemStack::new(&bound_id, taken as u32);
                            if let Some(left) = host.give_stack(uuid, give)
                                && left.count > 0
                                && let Ok(mut guard) = universe_lock().write()
                            {
                                let ds = guard.dim_mut(&dim);
                                if let Some(gid) = ds
                                    .node_positions
                                    .get(&pos)
                                    .and_then(|nid| ds.grid_graph.node(*nid))
                                    .map(|n| n.grid_id)
                                    && let Some(net) = ds.storage_networks.get_mut(&gid)
                                {
                                    let _ = net.insert_ae(
                                        AeKey::item(&bound_id),
                                        u128::from(left.count),
                                        Actionable::Modulate,
                                    );
                                    ds.sync_storage_to_dimension_blocks();
                                    guard.dirty = true;
                                }
                            }
                        }
                    }
                    return Flow::Cancel;
                }
                MonitorFollowUp::None => {}
            }
        }

        enum PendingAction {
            UpdateProps([(&'static str, &'static str); 9]),
            Painted {
                props: [(&'static str, &'static str); 9],
                color: AEColor,
            },
            OpenMenu(PlayerId, &'static str),
            SpawnEffects(Vec<Ae2Effect>),
            ReturnAndUpdate {
                drop_item: String,
                props: [(&'static str, &'static str); 9],
            },
            Tell(horizon_client::mod_api::Text),
            None,
        }

        let action = {
            let Ok(mut guard) = universe_lock().write() else {
                return Flow::Continue;
            };
            let mode = guard.server_config.channels.channel_mode;
            let cfg_sec = guard.server_config.classic_superset.clone();
            let attach_tick = guard.tick_counter;
            let ds = guard.dim_mut(&dim);

            let mut pre_check_action: Option<PendingAction> = None;
            let mut pre_dirty = false;
            if held_item.as_deref().is_some_and(|id| {
                matches!(
                    id,
                    "ae2:certus_quartz_wrench" | "ae2:nether_quartz_wrench" | "ae2:network_tool"
                )
            }) && let Some(uuid) = player_uuid
                && let Some(gid) = ds
                    .node_positions
                    .get(&pos)
                    .and_then(|nid| ds.grid_graph.node(*nid))
                    .map(|n| n.grid_id)
                && !check_grid_security(
                    ds,
                    gid,
                    PlayerId::from_u128(uuid),
                    SecurityPermission::Build,
                    &cfg_sec,
                )
            {
                pre_check_action = Some(PendingAction::Tell(crate::i18n::text(
                    "ae2.chat.security_denied",
                )));
            } else if !sneaking
                && let Some(ref hid) = held_item
                && let Some(new_type) = attune_p2p_type(hid)
                && let Some(bus) = ds.cable_buses.get_mut(&pos)
                && let Some((SubVoxelHit::Part(hit_face), _)) =
                    bus.raycast_subvoxel(ray_origin, ray_dir, 8.0)
                && let Some(CablePartKind::P2pTunnel { tunnel_type, .. }) =
                    &mut bus.parts[hit_face.bit_index() as usize]
                && tunnel_type.as_str() != new_type
            {
                *tunnel_type = Identifier::unchecked(new_type);
                pre_dirty = true;
                let p2p_name = crate::i18n::item_or_block_name(new_type);
                pre_check_action = Some(PendingAction::Tell(crate::i18n::text_fmt(
                    "ae2.chat.p2p_attuned",
                    &[&p2p_name],
                )));
            }

            if let Some(act) = pre_check_action {
                if pre_dirty {
                    guard.dirty = true;
                }
                act
            } else if held_item.as_deref() == Some("ae2:facade")
                && let Some(bus) = ds.cable_buses.get_mut(&pos)
            {
                let mimic = held_stack
                    .as_ref()
                    .and_then(|s| {
                        read_custom_str(s, "item").or_else(|| read_custom_str(s, "mimic_block"))
                    })
                    .unwrap_or_else(|| "ae2:sky_stone_block".to_owned());
                let facade = FacadeState::new(
                    Identifier::parse(&mimic)
                        .unwrap_or_else(|_| Identifier::unchecked("ae2:sky_stone_block")),
                    0,
                    true,
                );
                if bus.attach_facade(face, facade).is_ok() {
                    let props = cable_bus_state_properties(bus);
                    let cloned = bus.clone();
                    ds.place_or_update_cable_bus(&dim, pos, cloned, mode);
                    guard.dirty = true;
                    record_recent_bus_attach(player_uuid, attach_tick, pos);
                    PendingAction::UpdateProps(props)
                } else {
                    PendingAction::None
                }
            } else if let Some(ref item_id) = held_item
                && let Some(part) = part_from_item_id(item_id)
                && let Some(bus) = ds.cable_buses.get_mut(&pos)
                && bus.attach_part(face, part).is_ok()
            {
                let props = cable_bus_state_properties(bus);
                let cloned = bus.clone();
                ds.place_or_update_cable_bus(&dim, pos, cloned, mode);
                guard.dirty = true;
                record_recent_bus_attach(player_uuid, attach_tick, pos);
                PendingAction::UpdateProps(props)
            } else if let Some(bus) = ds.cable_buses.get_mut(&pos)
                && let Some((hit, _)) = bus.raycast_subvoxel(ray_origin, ray_dir, 8.0)
            {
                let prev_core_item = bus.core.as_ref().map(core_cable_to_item_id);
                let outcome = interact_cable_bus(
                    bus,
                    hit,
                    held_item.as_deref(),
                    sneaking,
                    paint_color,
                );
                let props = cable_bus_state_properties(bus);
                let empty = bus.is_empty();
                let cloned = bus.clone();
                if empty {
                    let drop_id = match &outcome {
                        CableBusInteractionOutcome::RemovedPart { part, .. } => part_to_item_id(part),
                        CableBusInteractionOutcome::RemovedFacade { .. } => "ae2:facade".to_owned(),
                        CableBusInteractionOutcome::RemovedCoreCable => {
                            prev_core_item.unwrap_or_else(|| "ae2:fluix_glass_cable".to_owned())
                        }
                        _ => "ae2:cable_bus".to_owned(),
                    };
                    ds.remove_block_node(pos, mode);
                    let (_stk, fx) = dismantle_ae2_block(
                        &dim,
                        pos,
                        Identifier::unchecked(&drop_id),
                        None,
                    );
                    guard.dirty = true;
                    PendingAction::SpawnEffects(fx)
                } else {
                    ds.place_or_update_cable_bus(&dim, pos, cloned, mode);
                    guard.dirty = true;
                    match outcome {
                        CableBusInteractionOutcome::OpenedTerminal { menu_id } => {
                            if let Some(p) = &acting {
                                PendingAction::OpenMenu(PlayerId::from_u128(p.uuid), menu_id)
                            } else {
                                PendingAction::UpdateProps(props)
                            }
                        }
                        CableBusInteractionOutcome::RemovedPart { part, .. } => {
                            PendingAction::ReturnAndUpdate {
                                drop_item: part_to_item_id(&part),
                                props,
                            }
                        }
                        CableBusInteractionOutcome::RemovedFacade { .. } => {
                            PendingAction::ReturnAndUpdate {
                                drop_item: "ae2:facade".to_owned(),
                                props,
                            }
                        }
                        CableBusInteractionOutcome::RemovedCoreCable => {
                            PendingAction::ReturnAndUpdate {
                                drop_item: prev_core_item
                                    .unwrap_or_else(|| "ae2:fluix_glass_cable".to_owned()),
                                props,
                            }
                        }
                        CableBusInteractionOutcome::Painted(col) => PendingAction::Painted {
                            props,
                            color: col,
                        },
                        CableBusInteractionOutcome::Rotated(_) => {
                            PendingAction::UpdateProps(props)
                        }
                        CableBusInteractionOutcome::NoOp => PendingAction::None,
                    }
                }
            } else {
                PendingAction::None
            }
        };

        if !matches!(action, PendingAction::Painted { .. })
            && let Some(ref inv_item) = consumed_inv_paint
            && let Some(uuid) = player_uuid
            && let Some(rem) = host.give_stack(uuid, HorizonItemStack::new(inv_item, 1))
            && rem.count > 0
        {
            let _ = spawn_horizon_item(host, dim.0.as_str(), pos.center(), &rem);
        }

        match action {
            PendingAction::UpdateProps(props) => {
                sync_cable_bus_blockstate(host, event.pos, props);
                return Flow::Cancel;
            }
            PendingAction::Painted { props, color } => {
                if let Some((_col, charge_key, stored_charges, energy_mae)) = applicator_state
                    && let Some(uuid) = player_uuid
                    && let Some(mut next) = held_stack.clone()
                {
                    let next_energy = energy_mae.saturating_sub(ColorApplicatorState::PAINT_COST_MAE);
                    write_item_energy_mae(&mut next, next_energy, 200_000 * MAE_PER_AE);
                    if consumed_inv_paint.is_none() {
                        let dec = stored_charges.saturating_sub(1);
                        let alt_key = format!("charge_{}", color.slug());
                        if charge_key == alt_key {
                            write_custom_u128(&mut next, &charge_key, dec);
                        } else {
                            let alt_val = read_custom_u128(&next, &alt_key).unwrap_or(0).saturating_sub(1);
                            write_custom_u128(&mut next, &alt_key, alt_val);
                        }
                    }
                    let eq_slot = match event.hand {
                        Hand::Main => EquipmentSlot::MainHand,
                        Hand::Off => EquipmentSlot::OffHand,
                    };
                    let _ = set_player_equipment_stack(host, uuid, eq_slot, Some(next));
                }
                sync_cable_bus_blockstate(host, event.pos, props);
                return Flow::Cancel;
            }
            PendingAction::ReturnAndUpdate { drop_item, props } => {
                give_or_drop_item(host, player_uuid, dim.0.as_str(), pos, &drop_item);
                sync_cable_bus_blockstate(host, event.pos, props);
                return Flow::Cancel;
            }
            PendingAction::OpenMenu(player, menu_id) => {
                let open_tick = universe_lock()
                    .read()
                    .ok()
                    .map(|g| g.tick_counter)
                    .unwrap_or(0);
                let duplicate_open = event.hand == Hand::Off
                    && recent_panel_open()
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&player.0).copied())
                        .is_some_and(|(last_tick, last_pos)| {
                            last_pos == pos && open_tick <= last_tick.saturating_add(1)
                        });
                if duplicate_open {
                    return Flow::Cancel;
                }
                if let Ok(mut recent) = recent_panel_open().lock() {
                    recent.insert(player.0, (open_tick, pos));
                }
                set_player_terminal_target(
                    player.0,
                    ActiveTerminalTarget::Grid {
                        dim: dim.clone(),
                        pos,
                    },
                );
                let delta = build_terminal_delta_for_player(&dim, menu_id, Some(pos));
                if let Ok(bytes) = delta.encode_bytes() {
                    let _ = host.net_send_to_player(player.0, AE2_SYNC_CHANNEL, &bytes);
                }
                let panel_title = crate::i18n::menu_title(menu_id);
                let px_s = pos.x.to_string();
                let py_s = pos.y.to_string();
                let pz_s = pos.z.to_string();
                let _ = host.tell(
                    player.0,
                    crate::i18n::text_fmt("ae2.chat.opening_panel", &[&panel_title, &px_s, &py_s, &pz_s]),
                );
                crate::screen_renderer::open_terminal_screen(host, menu_id);
                return Flow::Cancel;
            }
            PendingAction::SpawnEffects(fx) => {
                flush_effects(host, fx);
                return Flow::Cancel;
            }
            PendingAction::Tell(msg) => {
                if let Some(uuid) = player_uuid {
                    let _ = host.tell(uuid, msg);
                }
                return Flow::Cancel;
            }
            PendingAction::None => {}
        }
    }

    // Wooden Crank rotation on attached `ae2:crank` or direct right-click on `charger` / `grindstone`
    let crank_target = if target_id == "ae2:crank" {
        let below = pos.offset(0, -1, 0);
        let below_id = host.block([below.x, below.y, below.z]);
        if matches!(below_id.as_str(), "ae2:charger" | "ae2:grindstone") {
            Some((below, below_id))
        } else {
            None
        }
    } else if matches!(target_id.as_str(), "ae2:charger" | "ae2:grindstone")
        && held_item.as_deref() == Some("ae2:crank")
        && !sneaking
    {
        Some((pos, target_id.clone()))
    } else if target_id == "ae2:charger" && !sneaking && held_item.as_deref() != Some("ae2:crank") {
        Some((pos, target_id.clone()))
    } else {
        None
    };

    if let Some((machine_pos, machine_id)) = crank_target {
        let mut notify_effects = Vec::new();
        if let Ok(mut guard) = universe_lock().write() {
            let classic_cfg = guard.server_config.classic_superset.clone();
            let mut rng = DeterministicRng::new(guard.tick_counter ^ (machine_pos.x as u64));
            let ds = guard.dim_mut(&dim);
            if machine_id == "ae2:charger" {
                let chg = ds.chargers.entry(machine_pos).or_default();
                let added = chg.crank_turn();
                if added > 0 {
                    guard.dirty = true;
                    notify_effects.push(Ae2Effect::SyncBlockEntity {
                        dim: dim.clone(),
                        pos: machine_pos,
                    });
                }
            } else if machine_id == "ae2:grindstone" {
                let gs = ds.grindstones.entry(machine_pos).or_default();
                let gs_recipes = crate::domain::classic_superset::GrindstoneRecipe::core_defaults();
                if let Ok(_completed) = gs.crank_turn(&gs_recipes, &mut rng, &classic_cfg) {
                    guard.dirty = true;
                    notify_effects.push(Ae2Effect::SyncBlockEntity {
                        dim: dim.clone(),
                        pos: machine_pos,
                    });
                    notify_effects.push(Ae2Effect::PlaySound {
                        dim: dim.clone(),
                        pos: machine_pos.center(),
                        sound_id: Identifier::unchecked("minecraft:block.wood_button.click_on"),
                        volume: 0.6,
                        pitch: 1.0,
                    });
                }
            }
        }
        if !notify_effects.is_empty() {
            flush_effects(host, notify_effects);
            if target_id == "ae2:crank" {
                return Flow::Cancel;
            }
        }
    }

    Flow::Continue
}

pub fn on_use_item_on(host: &mut dyn Host, event: &mut UseItemOnEvent<'_>) -> Flow {
    let item_id = event.stack.item.as_ref();
    let dim = current_dimension(host);

    if let Some((cable_type, color)) = cable_from_item_id(item_id) {
        let place_pos = BlockPos::new(
            event.pos[0] + event.face[0],
            event.pos[1] + event.face[1],
            event.pos[2] + event.face[2],
        );
        let place_arr = [place_pos.x, place_pos.y, place_pos.z];
        let existing_block = host.block(place_arr);
        if existing_block == "minecraft:air" || existing_block == "minecraft:cave_air" {
            let props = {
                let Ok(mut guard) = universe_lock().write() else {
                    return Flow::Continue;
                };
                let mode = guard.server_config.channels.channel_mode;
                let mut bus = CableBusState::new();
                let _ = bus.set_core_cable(CoreCableState::new(cable_type, color));
                let props = cable_bus_state_properties(&bus);
                guard
                    .dim_mut(&dim)
                    .place_or_update_cable_bus(&dim, place_pos, bus, mode);
                guard.dirty = true;
                props
            };
            if let Some(state_id) = host.default_state("ae2:cable_bus") {
                let _ = host.set_block(dim.0.as_str(), place_arr, state_id, 3);
                sync_cable_bus_blockstate(host, place_arr, props);
                return Flow::Cancel;
            }
        }
    }

    // Block registration is handled authoritatively by `Hooks::place_block`.
    let _ = item_id;
    Flow::Continue
}

pub fn on_use_item(host: &mut dyn Host, event: &mut UseItemEvent<'_>) -> Flow {
    let item_id = event.stack.item.as_ref();
    if item_id == "ae2:guide" {
        crate::guideme_ui::open_guide(host);
        return Flow::Cancel;
    }

    let Some(player) = host.acting_player() else {
        return Flow::Continue;
    };
    let dim = current_dimension(host);

    if item_id == "ae2:meteorite_compass" {
        let player_pos = BlockPos::new(
            player.position[0].floor() as i32,
            player.position[1].floor() as i32,
            player.position[2].floor() as i32,
        );
        let nearest = {
            let Ok(guard) = universe_lock().read() else {
                return Flow::Cancel;
            };
            guard.dim(&dim).and_then(|ds| ds.nearest_meteorite(player_pos))
        };
        let _ = host.set_compass_target(
            player.uuid,
            nearest.map(|m| (dim.0.as_str(), [m.x, m.y, m.z])),
        );
        if let Some(m) = nearest {
            let dist = (((m.x - player_pos.x) as f64).hypot((m.z - player_pos.z) as f64)).round();
            let mx_s = m.x.to_string();
            let my_s = m.y.to_string();
            let mz_s = m.z.to_string();
            let dist_s = format!("{dist:.0}");
            let _ = host.tell(
                player.uuid,
                crate::i18n::text_fmt("ae2.chat.compass_locked", &[&mx_s, &my_s, &mz_s, &dist_s]),
            );
        } else {
            let _ = host.tell(player.uuid, crate::i18n::text("ae2.chat.compass_spinning"));
        }
        return Flow::Cancel;
    }

    if item_id == "ae2:color_applicator" && is_acting_player_sneaking(host, player.uuid) {
        let cur_slug = read_custom_str(event.stack, "color").unwrap_or_else(|| "fluix".to_owned());
        let eq_slot = eq_slot_for_item(host, player.uuid, item_id);
        let cands: Vec<String> = if cur_slug == "fluix" {
            vec!["minecraft:snowball".to_owned()]
        } else {
            vec![
                format!("ae2:{cur_slug}_paint_ball"),
                format!("ae2:{cur_slug}_lumen_paint_ball"),
                format!("minecraft:{cur_slug}_dye"),
            ]
        };
        for cand in cands {
            if host.take_items(&cand, 1) > 0 {
                let charge_key = format!("charge_{cur_slug}");
                let new_charges = read_custom_u128(event.stack, &charge_key).unwrap_or(0) + 1;
                let mut next_stack = event.stack.clone();
                write_custom_u128(&mut next_stack, &charge_key, new_charges);
                let _ = set_player_equipment_stack(host, player.uuid, eq_slot, Some(next_stack));
                let cand_name = crate::i18n::item_or_block_name(&cand);
                let col_name = crate::i18n::color_name_by_slug(&cur_slug);
                let ch_s = new_charges.to_string();
                let _ = host.tell(
                    player.uuid,
                    crate::i18n::text_fmt("ae2.chat.color_loaded", &[&cand_name, col_name, &ch_s]),
                );
                return Flow::Cancel;
            }
        }
        let cur_idx = AEColor::ALL
            .iter()
            .position(|c| c.slug() == cur_slug)
            .unwrap_or(AEColor::ALL.len() - 1);
        let next_col = AEColor::ALL[(cur_idx + 1) % AEColor::ALL.len()];
        let mut next_stack = event.stack.clone();
        write_custom_str(&mut next_stack, "color", next_col.slug());
        let _ = set_player_equipment_stack(host, player.uuid, eq_slot, Some(next_stack));
        let _ = host.tell(
            player.uuid,
            crate::i18n::text_fmt("ae2.chat.color_selected", &[crate::i18n::color_name(next_col)]),
        );
        return Flow::Cancel;
    }

    if item_id.starts_with("ae2:portable_item_cell_")
        || item_id.starts_with("ae2:portable_fluid_cell_")
    {
        let menu_id = if item_id.starts_with("ae2:portable_fluid_cell_") {
            "ae2:portable_fluid_cell"
        } else {
            "ae2:portable_item_cell"
        };
        let eq_slot = eq_slot_for_item(host, player.uuid, item_id);
        set_player_terminal_target(
            player.uuid,
            ActiveTerminalTarget::PortableCell {
                slot: eq_slot,
                item_id: item_id.to_owned(),
            },
        );
        let delta = build_portable_cell_delta(event.stack, menu_id);
        if let Ok(bytes) = delta.encode_bytes() {
            let _ = host.net_send_to_player(player.uuid, AE2_SYNC_CHANNEL, &bytes);
        }
        crate::screen_renderer::open_terminal_screen(host, menu_id);
        return Flow::Cancel;
    }

    if (item_id.starts_with("ae2:item_storage_cell_")
        || item_id.starts_with("ae2:fluid_storage_cell_"))
        && is_acting_player_sneaking(host, player.uuid)
        && let Some(CellSlot::Basic(basic)) = cell_slot_from_horizon_stack(event.stack)
        && basic.used_bytes() == 0
        && let Some((housing_id, tier)) = item_id
            .strip_prefix("ae2:item_storage_cell_")
            .map(|t| ("ae2:item_cell_housing", t))
            .or_else(|| {
                item_id
                    .strip_prefix("ae2:fluid_storage_cell_")
                    .map(|t| ("ae2:fluid_cell_housing", t))
            })
    {
        let eq_slot = eq_slot_for_item(host, player.uuid, item_id);
        let (rem_cell, give_housing) = if event.stack.count > 1 {
            let mut next = event.stack.clone();
            next.count -= 1;
            (Some(next), true)
        } else {
            (Some(HorizonItemStack::new(housing_id, 1)), false)
        };
        if set_player_equipment_stack(host, player.uuid, eq_slot, rem_cell) {
            let ppos = Vec3::new(player.position[0], player.position[1], player.position[2]);
            let parts = if give_housing {
                vec![housing_id.to_owned(), format!("ae2:cell_component_{tier}")]
            } else {
                vec![format!("ae2:cell_component_{tier}")]
            };
            for part_id in parts {
                if let Some(rem) = host.give_stack(player.uuid, HorizonItemStack::new(&part_id, 1))
                    && rem.count > 0
                {
                    let _ = spawn_horizon_item(host, dim.0.as_str(), ppos, &rem);
                }
            }
            let _ = host.tell(player.uuid, crate::i18n::text("ae2.chat.cell_disassembled"));
        }
        return Flow::Cancel;
    }

    if item_id == "ae2:biometric_card" {
        let eq_slot = eq_slot_for_item(host, player.uuid, item_id);
        let mut next = event.stack.clone();
        let sneaking = is_acting_player_sneaking(host, player.uuid);
        if sneaking {
            if let Some(mut map) = next.custom_data().cloned() {
                map.remove(&"bound_player_uuid".into());
                map.insert(
                    "permissions".into(),
                    Tag::String("inject,extract,craft,build".into()),
                );
                next.data_mut()
                    .set_other("minecraft:custom_data", Some(Tag::Compound(map)));
                next.tidy();
            } else {
                write_custom_str(&mut next, "permissions", "inject,extract,craft,build");
            }
        } else {
            write_custom_str(&mut next, "bound_player_uuid", &player.uuid.to_string());
            write_custom_str(&mut next, "permissions", "inject,extract,craft,build");
        }
        let _ = set_player_equipment_stack(host, player.uuid, eq_slot, Some(next));
        let _ = host.tell(
            player.uuid,
            crate::i18n::text(if sneaking {
                "ae2.chat.bio_cleared"
            } else {
                "ae2.chat.bio_bound"
            }),
        );
        return Flow::Cancel;
    }

    if item_id == "ae2:network_tool" {
        crate::screen_renderer::open_terminal_screen(host, "ae2:network_tool");
        return Flow::Cancel;
    }

    if matches!(
        item_id,
        "ae2:certus_quartz_cutting_knife" | "ae2:nether_quartz_cutting_knife"
    ) {
        let cur_dur = 50u32.saturating_sub(event.stack.damage);
        if cur_dur == 0 {
            let _ = host.tell(player.uuid, crate::i18n::text("ae2.chat.knife_broken"));
            return Flow::Cancel;
        }
        if host.take_items("minecraft:iron_ingot", 1) == 0 {
            let _ = host.tell(player.uuid, crate::i18n::text("ae2.chat.knife_need_iron"));
            return Flow::Cancel;
        }
        let label =
            read_custom_str(event.stack, "inscribe_label").unwrap_or_else(|| "AE2 Press".to_owned());
        let mut knife = QuartzCuttingKnifeState {
            durability: cur_dur,
            max_durability: 50,
        };
        if let Ok(press) = knife.inscribe_name_press(&label) {
            let hpress = domain_stack_to_horizon_stack(&press);
            if let Some(rem) = host.give_stack(player.uuid, hpress)
                && rem.count > 0
            {
                let ppos = Vec3::new(player.position[0], player.position[1], player.position[2]);
                let _ = spawn_horizon_item(host, dim.0.as_str(), ppos, &rem);
            }
            let eq_slot = eq_slot_for_item(host, player.uuid, item_id);
            let next_damage = 50u32.saturating_sub(knife.durability);
            let next_stack = if next_damage >= 50 {
                None
            } else {
                let mut st = event.stack.clone();
                st.damage = next_damage;
                if let Some(mut map) = st.custom_data().cloned() {
                    map.remove(&"durability".into());
                    let val = if map.is_empty() {
                        None
                    } else {
                        Some(Tag::Compound(map))
                    };
                    st.data_mut().set_other("minecraft:custom_data", val);
                    st.tidy();
                }
                Some(st)
            };
            let _ = set_player_equipment_stack(host, player.uuid, eq_slot, next_stack);
        }
        return Flow::Cancel;
    }

    if item_id == "ae2:matter_cannon" {
        let energy_mae = read_item_energy_mae(event.stack, 200_000 * MAE_PER_AE);
        let mut ammo_used: Option<&'static str> = None;
        for cand in [
            "ae2:matter_ball",
            "minecraft:iron_nugget",
            "minecraft:gold_nugget",
        ] {
            if host.take_items(cand, 1) > 0 {
                ammo_used = Some(cand);
                break;
            }
        }
        let Some(ammo_id) = ammo_used else {
            let _ = host.tell(player.uuid, crate::i18n::text("ae2.chat.cannon_no_ammo"));
            return Flow::Cancel;
        };
        let (recipes, power_cfg) = {
            let Ok(guard) = universe_lock().read() else {
                let _ = host.give_stack(player.uuid, HorizonItemStack::new(ammo_id, 1));
                return Flow::Cancel;
            };
            (guard.recipes.clone(), guard.server_config.power.clone())
        };
        let eye = [
            player.position[0],
            player.position[1] + 1.62,
            player.position[2],
        ];
        let target = if let Some(hit) = host.raycast(24.0) {
            [hit.x, hit.y, hit.z]
        } else {
            [eye[0], eye[1], eye[2] + 8.0]
        };
        let dir = Vec3::new(target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]);
        let mut cannon = MatterCannonState {
            energy_mae,
            max_energy_mae: 200_000 * MAE_PER_AE,
            ammo: BTreeMap::new(),
        };
        cannon.load_ammo(Identifier::unchecked(ammo_id), 1);
        match cannon.fire(
            Vec3::new(eye[0], eye[1], eye[2]),
            dir,
            &recipes,
            None,
            &power_cfg,
        ) {
            Ok(shot) => {
                let eq_slot = eq_slot_for_item(host, player.uuid, item_id);
                let mut next = event.stack.clone();
                write_item_energy_mae(&mut next, cannon.energy_mae, 200_000 * MAE_PER_AE);
                let _ = set_player_equipment_stack(host, player.uuid, eq_slot, Some(next));
                let _ = host.play_sound("minecraft:entity.arrow.shoot", eye, 1, 0.9, 1.3);
                let _ = host.send_particles(
                    &ParticleOptions::simple(ParticleType::Crit),
                    None,
                    target,
                    [0.2, 0.2, 0.2],
                    0.05,
                    10,
                );
                let attacker_eid = u32::try_from(player.entity_id)
                    .ok()
                    .filter(|&id| id != 0)
                    .or_else(|| host.find_entity_by_uuid(player.uuid).map(|(_, eid, _)| eid));
                let min = [target[0] - 1.5, target[1] - 1.5, target[2] - 1.5];
                let max = [target[0] + 1.5, target[1] + 1.5, target[2] + 1.5];
                for eid in host.entities_in(dim.0.as_str(), min, max) {
                    if Some(eid) == attacker_eid {
                        continue;
                    }
                    let _ = host.hurt_entity(
                        dim.0.as_str(),
                        eid,
                        shot.damage as f32,
                        "minecraft:arrow",
                        attacker_eid,
                    );
                }
            }
            Err(err) => {
                let _ = host.give_stack(player.uuid, HorizonItemStack::new(ammo_id, 1));
                let msg = if err.contains("power") || err.contains("Power") {
                    crate::i18n::text("ae2.chat.out_of_power")
                } else {
                    crate::i18n::text_fmt("ae2.chat.generic", &[&err])
                };
                let _ = host.tell(player.uuid, msg);
            }
        }
        return Flow::Cancel;
    }

    if item_id == "ae2:charged_staff" {
        let energy_mae = read_item_energy_mae(event.stack, 8_000 * MAE_PER_AE);
        let power_cfg = {
            let Ok(guard) = universe_lock().read() else {
                return Flow::Cancel;
            };
            guard.server_config.power.clone()
        };
        let mut staff = ChargedStaffState {
            energy_mae,
            max_energy_mae: 8_000 * MAE_PER_AE,
        };
        match staff.strike(&power_cfg) {
            Ok(dmg) => {
                let eq_slot = eq_slot_for_item(host, player.uuid, item_id);
                let mut next = event.stack.clone();
                write_item_energy_mae(&mut next, staff.energy_mae, 8_000 * MAE_PER_AE);
                let _ = set_player_equipment_stack(host, player.uuid, eq_slot, Some(next));
                let center = [
                    player.position[0],
                    player.position[1] + 1.0,
                    player.position[2],
                ];
                let _ = host.play_sound("minecraft:entity.lightning_bolt.impact", center, 1, 0.6, 1.6);
                let _ = host.send_particles(
                    &ParticleOptions::simple(ParticleType::ElectricSpark),
                    None,
                    center,
                    [1.2, 0.8, 1.2],
                    0.08,
                    16,
                );
                let attacker_eid = u32::try_from(player.entity_id)
                    .ok()
                    .filter(|&id| id != 0)
                    .or_else(|| host.find_entity_by_uuid(player.uuid).map(|(_, eid, _)| eid));
                let min = [center[0] - 3.5, center[1] - 2.0, center[2] - 3.5];
                let max = [center[0] + 3.5, center[1] + 2.0, center[2] + 3.5];
                for eid in host.entities_in(dim.0.as_str(), min, max) {
                    if Some(eid) == attacker_eid {
                        continue;
                    }
                    let _ = host.hurt_entity(
                        dim.0.as_str(),
                        eid,
                        dmg as f32,
                        "minecraft:magic",
                        attacker_eid,
                    );
                }
            }
            Err(err) => {
                let msg = if err.contains("power") || err.contains("Power") {
                    crate::i18n::text("ae2.chat.out_of_power")
                } else {
                    crate::i18n::text_fmt("ae2.chat.generic", &[&err])
                };
                let _ = host.tell(player.uuid, msg);
            }
        }
        return Flow::Cancel;
    }

    if !matches!(
        item_id,
        "ae2:wireless_terminal" | "ae2:wireless_crafting_terminal"
    ) {
        return Flow::Continue;
    }

    let kind = if item_id == "ae2:wireless_crafting_terminal" {
        WirelessTerminalKind::WirelessCraftingTerminal
    } else {
        WirelessTerminalKind::WirelessTerminal
    };

    let initial_energy_mae =
        read_item_energy_mae(event.stack, WirelessTerminalState::DEFAULT_CAPACITY_MAE);
    let res = {
        let Ok(guard) = universe_lock().read() else {
            return Flow::Continue;
        };
        let mut term = WirelessTerminalState::new(kind);
        term.energy_mae = initial_energy_mae;
        let ppos = Vec3::new(player.position[0], player.position[1], player.position[2]);
        let ds = guard.dim(&dim);
        let wap = ds.and_then(|d| {
            d.wireless_aps
                .iter()
                .find(|(_, ap)| ap.distance_if_in_range(&dim, ppos).is_some())
        });
        if let Some((&ap_pos, ap)) = wap {
            term.linked_grid = Some(ap.grid_id);
            term.try_open_remote(
                ap,
                true,
                PlayerId::from_u128(player.uuid),
                &dim,
                ppos,
                &guard.server_config.power,
            )
            .map(|eff| (ap_pos, eff, term.energy_mae))
        } else {
            Err("No powered ME Wireless Access Point in range".into())
        }
    };

    match res {
        Ok((ap_pos, eff, updated_energy_mae)) => {
            let eq_slot = eq_slot_for_item(host, player.uuid, item_id);
            let mut next = event.stack.clone();
            write_item_energy_mae(
                &mut next,
                updated_energy_mae,
                WirelessTerminalState::DEFAULT_CAPACITY_MAE,
            );
            let _ = set_player_equipment_stack(host, player.uuid, eq_slot, Some(next));
            set_player_terminal_target(
                player.uuid,
                ActiveTerminalTarget::Grid {
                    dim: dim.clone(),
                    pos: ap_pos,
                },
            );
            flush_effects(host, vec![eff]);
            let delta = build_terminal_delta_for_player(&dim, kind.menu_id(), Some(ap_pos));
            if let Ok(bytes) = delta.encode_bytes() {
                let _ = host.net_send_to_player(player.uuid, AE2_SYNC_CHANNEL, &bytes);
            }
            crate::screen_renderer::open_terminal_screen(host, kind.menu_id());
        }
        Err(msg) => {
            let text_msg = if msg.contains("Access Point") {
                crate::i18n::text("ae2.chat.wireless_no_ap")
            } else if msg.contains("power") || msg.contains("Power") {
                crate::i18n::text("ae2.chat.out_of_power")
            } else {
                crate::i18n::text_fmt("ae2.chat.generic", &[&msg])
            };
            let _ = host.tell(player.uuid, text_msg);
        }
    }
    Flow::Cancel
}

pub fn on_destroy_block(host: &mut dyn Host, event: &mut DestroyBlockEvent) -> Flow {
    let block_id = host.block(event.pos);
    if block_id.starts_with("ae2:") {
        let dim = current_dimension(host);
        on_destroy_ae2_node_at(&dim, arr_to_pos(event.pos));
    }
    Flow::Continue
}

pub fn on_state_for_placement(
    level: &dyn LevelHost,
    event: &mut StateForPlacementEvent<'_>,
) -> Option<Option<BlockStateId>> {
    let name = block_name_for_state(event.state)?;
    let bare = name.strip_prefix("ae2:")?;
    let q = (((f64::from(event.context.yaw) * 4.0) / 360.0 + 0.5).floor() as i32).rem_euclid(4);
    let horiz = match q {
        0 => "north",
        1 => "east",
        2 => "south",
        _ => "west",
    };
    let face_str = match event.context.face {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    };

    let target_face = if matches!(
        bare,
        "drive"
            | "me_chest"
            | "chest"
            | "inscriber"
            | "charger"
            | "io_port"
            | "spatial_io_port"
            | "vibration_chamber"
            | "crafting_monitor"
            | "sky_stone_chest"
            | "smooth_sky_stone_chest"
            | "grindstone"
            | "security_station"
    ) {
        Some(horiz)
    } else if matches!(
        bare,
        "crank"
            | "crystal_resonance_generator"
            | "growth_accelerator"
            | "spatial_anchor"
            | "wireless_access_point"
            | "light_detector"
            | "quartz_fixture"
            | "small_quartz_bud"
            | "medium_quartz_bud"
            | "large_quartz_bud"
            | "quartz_cluster"
    ) {
        Some(face_str)
    } else {
        None
    };

    target_face.and_then(|val| {
        level
            .state_with_property(event.state, "facing", val)
            .map(Some)
    })
}

pub fn on_is_signal_source(_level: &dyn LevelHost, event: &mut IsSignalSourceEvent) {
    if let Some(name) = block_name_for_state(event.state)
        && matches!(name.as_str(), "ae2:cable_bus" | "ae2:light_detector")
    {
        event.source = true;
    }
}

pub fn on_block_signal(level: &dyn LevelHost, event: &mut BlockSignalEvent) {
    let Ok(guard) = universe_lock().try_read() else {
        return;
    };
    let dim = dimension_from_level(event.dimension);
    let pos = BlockPos::new(event.pos.x, event.pos.y, event.pos.z);
    if let Some(sig) = guard
        .dim(&dim)
        .and_then(|d| d.level_emitter_signals.get(&pos).copied())
    {
        event.signal = i32::from(sig.min(15));
    }
    let _ = level;
}

pub fn on_has_analog_output(_level: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
    if let Some(name) = block_name_for_state(event.state)
        && matches!(
            name.as_str(),
            "ae2:drive"
                | "ae2:me_chest"
                | "ae2:chest"
                | "ae2:energy_cell"
                | "ae2:dense_energy_cell"
                | "ae2:creative_energy_cell"
                | "ae2:inscriber"
                | "ae2:charger"
                | "ae2:condenser"
                | "ae2:sky_stone_tank"
        )
    {
        event.output = true;
    }
}

pub fn on_analog_output(_level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
    let Ok(guard) = universe_lock().try_read() else {
        return;
    };
    let dim = dimension_from_level(event.dimension);
    let pos = BlockPos::new(event.pos.x, event.pos.y, event.pos.z);
    let Some(ds) = guard.dim(&dim) else {
        return;
    };

    if let Some(drive) = ds.drives.get(&pos) {
        let filled = drive.populated_slot_count();
        event.output = ((filled * 15) / 10).min(15) as i32;
    } else if let Some(chest) = ds.me_chests.get(&pos) {
        event.output = if chest.slot.is_some() { 15 } else { 0 };
    } else if let Some(cell) = ds.energy_cells.get(&pos) {
        let cap = cell.capacity_mae();
        event.output = if cap == u128::MAX {
            15
        } else if cap == 0 {
            0
        } else {
            ((cell.stored_mae.saturating_mul(15)) / cap).min(15) as i32
        };
    } else if let Some(ins) = ds.inscribers.get(&pos) {
        event.output =
            ((ins.progress.saturating_mul(15)) / ins.max_progress.max(1)).min(15) as i32;
    } else if let Some(chg) = ds.chargers.get(&pos) {
        event.output = if chg.output.is_some() {
            15
        } else {
            ((chg.progress_mae.saturating_mul(14)) / (1_600 * MAE_PER_AE)).min(14) as i32
        };
    } else if let Some(cond) = ds.condensers.get(&pos) {
        let thresh = match cond.mode {
            CondenserMode::Trash => 1u64,
            CondenserMode::MatterBalls => 256,
            CondenserMode::Singularity => 256_000,
        };
        event.output = ((cond.stored_progress.saturating_mul(15)) / thresh).min(15) as i32;
    }
}
