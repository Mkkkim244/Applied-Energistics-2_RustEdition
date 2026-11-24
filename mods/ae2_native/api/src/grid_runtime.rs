//! World lifecycle, persistence (`ae2_universe.json`), config/recipe `/reload`, custom commands
//! (`/ae2 status|reload|channels`), explosion Singularity entanglement, `universe_lock()` tick
//! loop, and non-reentrant `flush_effects` executor (`grid_runtime.rs`).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};

use horizon_client::mod_api::{
    AddServerReloadListenersEvent, BlockChangedEvent, BlockStateId, BlockStates, CommandEvent,
    CommandsEvent, Compound, Direction, EquipmentSlot, ExplosionDetonateEvent, Flow, Host,
    ItemStack as HorizonItemStack, LevelDimension, LevelHost, LevelTickPostEvent,
    LevelWriteHost, NeighborChangedEvent, NetFromClientEvent, NetFromServerEvent,
    ParticleOptions, ParticleType, PerformCommandEvent, PlaceBlockEvent, PlayerLoggedInEvent,
    RandomTickEvent, RegisterCommandsEvent, ServerReloadListenerApplyEvent, ServerTickEvent,
    ServerTickPhase, Tag, Text, WorldLifecycleEvent, WorldPhase,
};

use crate::acl_interop::{domain_stack_to_horizon_stack, horizon_stack_to_domain_stack};
use crate::ctm_and_blocks::{
    portable_cell_from_horizon_stack, write_portable_cell_to_horizon_stack,
};
use crate::domain::acl::engine::{BlockPos, BlockStateSnapshot, DimensionId, Identifier, PlayerId, Vec3};
use crate::domain::autocrafting_dag::calculate_crafting_plan;
use crate::domain::buses_planes::{AnnihilationPlaneState, MeInterfaceState};
use crate::domain::cable_bus::CablePartKind;
use crate::domain::classic_superset::{SecurityPermission, SecurityStationState};
use crate::domain::contracts::{
    Actionable, Ae2Effect, ClassicSupersetConfig, CrystalGrowthMode, DeterministicRng, Facing,
};
use crate::domain::crafting_cpu::{CpuBlockKind, MolecularAssemblerState, PatternProviderState};
use crate::domain::energy_grid::{EnergyCellState, MAE_PER_AE};
use crate::domain::grid_graph::{GridFlags, GridId, GridNodeKind};
use crate::domain::machines_world::{
    BuddingCertusStage, QuartzBudStage, create_quantum_entangled_pair, try_in_world_transform,
};
use crate::domain::native_bridge::{AE2_SYNC_CHANNEL, Ae2NetPacket, ae_key_id_str};
use crate::domain::pattern_encoder::{EncodedPattern, PatternId, PatternKind, PatternSlotSpec};
use crate::domain::spatial_io::SpatialAnchorState;
use crate::domain::storage_cells::{
    AeKey, AeKeyType, CellTier, CondenserMode, IoPortDirection, IoPortOperationMode, KeyCounter,
};
use crate::domain::tools_wireless::WirelessAccessPointState;
use crate::domain::world_state::{Ae2DimensionState, Ae2UniverseState, universe_lock};

pub const AE2_SAVE_FILENAME: &str = "ae2_universe.json";
pub const AE2_CONFIG_FILENAME: &str = "ae2-server.toml";

static BLOCK_STATES_CACHE: OnceLock<RwLock<Option<BlockStates>>> = OnceLock::new();
static PENDING_BUD_TICKS: OnceLock<Mutex<Vec<(DimensionId, BlockPos)>>> = OnceLock::new();
static PENDING_REMOVALS: OnceLock<Mutex<Vec<(DimensionId, BlockPos)>>> = OnceLock::new();
static PLAYER_TERMINAL_TARGETS: OnceLock<Mutex<BTreeMap<u128, ActiveTerminalTarget>>> =
    OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveTerminalTarget {
    Grid { dim: DimensionId, pos: BlockPos },
    PortableCell { slot: EquipmentSlot, item_id: String },
}

pub fn set_player_terminal_target(player_uuid: u128, target: ActiveTerminalTarget) {
    if let Ok(mut map) = PLAYER_TERMINAL_TARGETS
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
    {
        map.insert(player_uuid, target);
    }
}

pub fn get_player_terminal_target(player_uuid: u128) -> Option<ActiveTerminalTarget> {
    PLAYER_TERMINAL_TARGETS
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .ok()
        .and_then(|map| map.get(&player_uuid).cloned())
}

/// Updates a player's equipped slot safely both inside acting-player hooks (`host.carried_stack`)
/// and outside them (`host.find_entity_by_uuid` + `host.living_set_equipment`).
pub fn set_player_equipment_stack(
    host: &mut dyn Host,
    player_uuid: u128,
    slot: EquipmentSlot,
    next: Option<HorizonItemStack>,
) -> bool {
    if let Some(p) = host.acting_player()
        && p.uuid == player_uuid
    {
        let idx = match slot {
            EquipmentSlot::MainHand => i32::from(p.selected_slot),
            EquipmentSlot::OffHand => -106,
            EquipmentSlot::Feet => 100,
            EquipmentSlot::Legs => 101,
            EquipmentSlot::Chest => 102,
            EquipmentSlot::Head => 103,
            _ => -1,
        };
        if idx != -1
            && let Some(cur) = host.carried_stack(idx)
        {
            match next {
                Some(st) if st.count > 0 => *cur = st,
                _ => cur.count = 0,
            }
            return true;
        }
    }
    if let Some((_, eid, _)) = host.find_entity_by_uuid(player_uuid)
        && let Some(eref) = host.entity(eid)
        && let Some(living) = host.living(eref)
    {
        return host.living_set_equipment(living, slot, next);
    }
    false
}

pub fn check_grid_security(
    ds: &Ae2DimensionState,
    gid: GridId,
    player: PlayerId,
    required: SecurityPermission,
    cfg: &ClassicSupersetConfig,
) -> bool {
    if !cfg.enable_classic_security_station {
        return true;
    }
    let stations: Vec<&SecurityStationState> = ds
        .security_stations
        .iter()
        .filter(|(spos, _)| {
            ds.node_positions
                .get(spos)
                .and_then(|nid| ds.grid_graph.node(*nid))
                .is_some_and(|n| n.active && n.grid_id == gid)
        })
        .map(|(_, st)| st)
        .collect();
    if stations.is_empty() {
        return true;
    }
    stations.iter().all(|sec| {
        if sec.owner == PlayerId(0)
            && sec.cards.is_empty()
            && sec.default_blank_permissions.is_empty()
        {
            true
        } else {
            sec.check_access(player, required, cfg)
        }
    })
}

pub fn build_portable_cell_delta(stack: &HorizonItemStack, menu_id: &str) -> Ae2NetPacket {
    let Some(pcell) = portable_cell_from_horizon_stack(stack) else {
        return Ae2NetPacket::TerminalDelta {
            menu_id: menu_id.to_owned(),
            entries: Vec::new(),
            total_bytes_used: 0,
        };
    };
    let mut entries: Vec<(AeKey, u128)> = Vec::new();
    for (k, v) in pcell.cell.contents.iter() {
        if *v > 0 {
            entries.push((k.clone(), *v));
        }
    }
    Ae2NetPacket::TerminalDelta {
        menu_id: menu_id.to_owned(),
        entries,
        total_bytes_used: pcell.cell.used_bytes(),
    }
}

fn block_states_lock() -> &'static RwLock<Option<BlockStates>> {
    BLOCK_STATES_CACHE.get_or_init(|| RwLock::new(None))
}

fn pending_bud_queue() -> &'static Mutex<Vec<(DimensionId, BlockPos)>> {
    PENDING_BUD_TICKS.get_or_init(|| Mutex::new(Vec::new()))
}

fn pending_removal_queue() -> &'static Mutex<Vec<(DimensionId, BlockPos)>> {
    PENDING_REMOVALS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn refresh_block_states_cache(host: &dyn Host) {
    let states = host.block_states();
    if let Ok(mut guard) = block_states_lock().write() {
        *guard = Some(states);
    }
}

pub fn block_name_for_state(state: BlockStateId) -> Option<String> {
    let guard = block_states_lock().read().ok()?;
    guard
        .as_ref()
        .and_then(|states| states.get(state))
        .map(|facts| facts.name.to_string())
}

fn facing_to_direction(face: Facing) -> Direction {
    match face {
        Facing::Down => Direction::Down,
        Facing::Up => Direction::Up,
        Facing::North => Direction::North,
        Facing::South => Direction::South,
        Facing::West => Direction::West,
        Facing::East => Direction::East,
    }
}

fn facing_prop(face: Facing) -> &'static str {
    match face {
        Facing::Down => "down",
        Facing::Up => "up",
        Facing::North => "north",
        Facing::South => "south",
        Facing::West => "west",
        Facing::East => "east",
    }
}

pub fn dimension_from_key(key: &str) -> DimensionId {
    match key {
        "minecraft:overworld" => DimensionId::overworld(),
        "minecraft:the_nether" => DimensionId::nether(),
        "minecraft:the_end" => DimensionId::the_end(),
        other => DimensionId(Identifier::parse(other).unwrap_or_else(|_| Identifier::unchecked("minecraft:overworld"))),
    }
}

pub fn dimension_from_level(level: LevelDimension) -> DimensionId {
    match level {
        LevelDimension::Overworld => DimensionId::overworld(),
        LevelDimension::Nether => DimensionId::nether(),
        LevelDimension::End => DimensionId::the_end(),
    }
}

pub fn current_dimension(host: &dyn Host) -> DimensionId {
    dimension_from_key(host.dimension())
}

pub fn pos_to_arr(pos: BlockPos) -> [i32; 3] {
    [pos.x, pos.y, pos.z]
}

pub fn arr_to_pos(pos: [i32; 3]) -> BlockPos {
    BlockPos::new(pos[0], pos[1], pos[2])
}

/// Applies `BlockStateSnapshot` to Horizon via `default_state` + `set_block` + `set_block_property`.
pub fn apply_block_snapshot(
    host: &mut dyn Host,
    dim: &str,
    pos: BlockPos,
    state: &BlockStateSnapshot,
) {
    let coords = pos_to_arr(pos);
    let Some(state_id) = host.default_state(state.id.as_str()) else {
        return;
    };
    let _ = host.set_block(dim, coords, state_id, 3);
    for (k, v) in &state.properties {
        let _ = host.set_block_property(coords, k, v);
    }
}

/// Spawns a dropped item entity in Horizon cleanly with custom payload support.
pub fn spawn_horizon_item(
    host: &mut dyn Host,
    dim: &str,
    at: Vec3,
    hstack: &HorizonItemStack,
) -> Option<u32> {
    let count = i32::try_from(hstack.count).ok().filter(|n| *n > 0)?;
    let mut nbt = Compound::new();
    nbt.insert(
        "Item".into(),
        Tag::compound([
            ("id", Tag::String(hstack.item.as_ref().into())),
            ("count", Tag::Int(count)),
        ]),
    );
    nbt.insert("PickupDelay".into(), Tag::Short(10));
    let id = host.summon(dim, "minecraft:item", [at.x, at.y, at.z], nbt)?;
    if !host.set_item_entity(dim, id, hstack.clone()) {
        let _ = host.remove_entity(dim, id);
        return None;
    }
    Some(id)
}

/// Flushes a batch of domain [`Ae2Effect`] side-effects to Horizon.
///
/// MUST ONLY BE CALLED AFTER every lock on `universe_lock()` HAS BEEN DROPPED!
pub fn flush_effects(host: &mut dyn Host, effects: Vec<Ae2Effect>) {
    for eff in effects {
        match eff {
            Ae2Effect::SetBlock { dim, pos, state } => {
                apply_block_snapshot(host, dim.0.as_str(), pos, &state);
            }
            Ae2Effect::SyncBlockEntity { dim: _, pos } => {
                host.block_entity_sync(pos_to_arr(pos));
            }
            Ae2Effect::SpawnItem { dim, pos, stack } => {
                let hstack = domain_stack_to_horizon_stack(&stack);
                let _ = spawn_horizon_item(host, dim.0.as_str(), pos, &hstack);
            }
            Ae2Effect::PlaySound {
                dim: _,
                pos,
                sound_id,
                volume,
                pitch,
            } => {
                let _ = host.play_sound(
                    sound_id.as_str(),
                    [pos.x, pos.y, pos.z],
                    0,
                    volume,
                    pitch,
                );
            }
            Ae2Effect::SpawnParticle {
                dim: _,
                pos,
                particle_id: _,
                color_rgb,
                count,
            } => {
                let r = ((color_rgb >> 16) & 0xFF) as f32 / 255.0;
                let g = ((color_rgb >> 8) & 0xFF) as f32 / 255.0;
                let b = (color_rgb & 0xFF) as f32 / 255.0;
                let mut opts = ParticleOptions::simple(ParticleType::ElectricSpark);
                opts.color = [r, g, b, 1.0];
                let _ = host.send_particles(
                    &opts,
                    None,
                    [pos.x, pos.y, pos.z],
                    [0.15, 0.15, 0.15],
                    0.02,
                    count as i32,
                );
            }
            Ae2Effect::InsertContainerItem {
                dim: _,
                pos,
                face,
                stack,
            } => {
                let hstack = domain_stack_to_horizon_stack(&stack);
                let _ = host.insert_item(pos_to_arr(pos), facing_to_direction(face), hstack);
            }
            Ae2Effect::ExtractContainerItem {
                dim,
                pos,
                face,
                slot,
                count,
            } => {
                let _ = host.extract_item(
                    dim.0.as_str(),
                    pos_to_arr(pos),
                    facing_to_direction(face),
                    slot,
                    count,
                );
            }
            Ae2Effect::MutateFluidTank {
                dim,
                pos,
                face,
                fluid_id,
                delta_mb,
            } => {
                let coords = pos_to_arr(pos);
                let dir = facing_to_direction(face);
                if delta_mb > 0 {
                    if let Some(fid) = fluid_id {
                        let amt = delta_mb.min(i128::from(i32::MAX)) as i32;
                        let _ = host.fluid_insert(coords, dir, fid.as_str(), amt);
                    }
                } else if delta_mb < 0 {
                    let amt = (-delta_mb).min(i128::from(i32::MAX)) as i32;
                    let _ = host.fluid_extract(dim.0.as_str(), coords, dir, amt);
                }
            }
            Ae2Effect::TeleportEntity {
                entity_id,
                target_dim,
                target_pos,
            } => {
                let coords = [target_pos.x, target_pos.y, target_pos.z];
                let d_str = target_dim.0.as_str();
                if let Ok(mob_id) = u32::try_from(entity_id) {
                    if !host.teleport_mob(d_str, mob_id, coords) {
                        let _ = host.teleport_player(entity_id as u128, d_str, coords, 0.0, 0.0);
                    }
                } else {
                    let _ = host.teleport_player(entity_id as u128, d_str, coords, 0.0, 0.0);
                }
            }
            Ae2Effect::SetChunkTicket {
                dim,
                chunk,
                owner,
                enabled,
            } => {
                let _ = host.force_chunk_in(&owner, dim.0.as_str(), [chunk.x, chunk.z], enabled);
            }
            Ae2Effect::NotifyPlayerChat { player, message } => {
                let _ = host.tell(player.0, Text::legacy(&message));
            }
            Ae2Effect::PushTerminalDelta {
                player,
                menu_id: _,
                payload_json,
            } => {
                let _ = host.net_send_to_player(
                    player.0,
                    AE2_SYNC_CHANNEL,
                    payload_json.as_bytes(),
                );
            }
        }
    }
}

fn universe_save_path(host: &dyn Host) -> Option<PathBuf> {
    host.world_dir().map(|dir| dir.join(AE2_SAVE_FILENAME))
}

pub fn load_universe_from_disk(host: &dyn Host) {
    let loaded = universe_save_path(host)
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| Ae2UniverseState::from_json_str(&raw).ok());

    if let Ok(mut guard) = universe_lock().write() {
        if let Some(state) = loaded {
            *guard = state;
        } else {
            *guard = Ae2UniverseState::new();
        }
    }
    reload_server_config_from_disk(host);
}

pub fn save_universe_to_disk(host: &dyn Host) {
    let Some(path) = universe_save_path(host) else {
        return;
    };
    let json = {
        let Ok(guard) = universe_lock().read() else {
            return;
        };
        if !guard.dirty {
            return;
        }
        guard.to_json_pretty().ok()
    };
    if let Some(body) = json {
        let _ = fs::write(path, body);
        if let Ok(mut guard) = universe_lock().write() {
            guard.dirty = false;
        }
    }
}

pub fn reload_server_config_from_disk(host: &dyn Host) {
    let Ok(cfg_dir) = host.config_dir() else {
        return;
    };
    let cfg_path = cfg_dir.join(AE2_CONFIG_FILENAME);
    if !cfg_path.exists() {
        if let Ok(guard) = universe_lock().read()
            && let Ok(default_toml) = guard.server_config.to_toml_string()
        {
            let _ = fs::create_dir_all(&cfg_dir);
            let _ = fs::write(&cfg_path, default_toml);
        }
        return;
    }
    if let Ok(toml_src) = fs::read_to_string(&cfg_path)
        && let Ok(mut guard) = universe_lock().write()
    {
        let _ = guard.reload_server_config_toml(&toml_src);
    }
}

pub fn on_world_lifecycle(host: &mut dyn Host, event: &mut WorldLifecycleEvent<'_>) {
    match event.phase {
        WorldPhase::WorldOpenReady => {
            refresh_block_states_cache(host);
            load_universe_from_disk(host);
        }
        WorldPhase::WorldCloseFinal => {
            save_universe_to_disk(host);
        }
        _ => {}
    }
}

pub fn on_server_stopping(host: &mut dyn Host) {
    save_universe_to_disk(host);
}

fn process_pending_removals(host: &dyn Host) {
    let candidates: Vec<(DimensionId, BlockPos)> = pending_removal_queue()
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default();
    if candidates.is_empty() {
        return;
    }
    let active_dim = current_dimension(host);
    let mut confirmed = Vec::new();
    for (dim, pos) in candidates {
        let block_id = if dim == active_dim {
            Some(host.block(pos_to_arr(pos)))
        } else {
            host.level(dim.0.as_str())
                .and_then(|lvl| host.level_block(lvl, pos_to_arr(pos)))
        };
        if let Some(id) = block_id
            && !id.starts_with("ae2:")
        {
            confirmed.push((dim, pos));
        }
    }
    if confirmed.is_empty() {
        return;
    }
    if let Ok(mut guard) = universe_lock().write() {
        let mode = guard.server_config.channels.channel_mode;
        for (dim, pos) in confirmed {
            guard.dim_mut(&dim).remove_block_node(pos, mode);
        }
        guard.dirty = true;
    }
}

fn tick_budding_quartz_and_accelerators(host: &mut dyn Host, seed: u64) {
    let mut bud_targets: Vec<(DimensionId, BlockPos)> = pending_bud_queue()
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default();

    let (ga_positions, do_ga_boost) = {
        let Ok(guard) = universe_lock().read() else {
            return;
        };
        if guard.server_config.world.crystals.crystal_growth_mode
            == CrystalGrowthMode::ClassicSeeds
        {
            return;
        }
        let do_ga = guard.tick_counter.is_multiple_of(40);
        let list = if do_ga {
            guard
                .dimensions
                .iter()
                .flat_map(|(dim, ds)| {
                    ds.growth_accelerators
                        .iter()
                        .filter(|(_, ga)| ga.powered)
                        .map(|(&pos, _)| (dim.clone(), pos))
                        .collect::<Vec<_>>()
                })
                .collect()
        } else {
            Vec::new()
        };
        (list, do_ga)
    };

    let active_dim = current_dimension(host);
    if do_ga_boost {
        for (dim, ga_pos) in ga_positions {
            if dim != active_dim {
                continue;
            }
            for face in Facing::ALL {
                let nb = face.offset_pos(ga_pos);
                let bid = host.block(pos_to_arr(nb));
                if BuddingCertusStage::from_block_id(&Identifier::unchecked(&bid)).is_some()
                    && !matches!(bid.as_str(), "ae2:quartz_block")
                {
                    bud_targets.push((dim.clone(), nb));
                }
            }
        }
    }

    if bud_targets.is_empty() {
        return;
    }

    let mut rng = DeterministicRng::new(seed ^ 0xAE2_B0D_9911);
    for (dim, pos) in bud_targets {
        if dim != active_dim {
            continue;
        }
        let coords = pos_to_arr(pos);
        let cur_id = host.block(coords);
        let Some(stage) = BuddingCertusStage::from_block_id(&Identifier::unchecked(&cur_id)) else {
            continue;
        };
        if stage == BuddingCertusStage::QuartzBlock {
            continue;
        }
        let face = Facing::ALL[(rng.gen_range(6) as usize).min(5)];
        let bud_pos = pos_to_arr(face.offset_pos(pos));
        let adj_id = host.block(bud_pos);
        let current_bud = match adj_id.as_str() {
            "minecraft:air" | "minecraft:cave_air" | "minecraft:water" => QuartzBudStage::Empty,
            "ae2:small_quartz_bud" => QuartzBudStage::Small,
            "ae2:medium_quartz_bud" => QuartzBudStage::Medium,
            "ae2:large_quartz_bud" => QuartzBudStage::Large,
            _ => continue,
        };
        let next_bud = current_bud.grow_step();
        if let Some(next_id) = next_bud.block_id()
            && let Some(state_id) = host.default_state(next_id)
        {
            let _ = host.set_block(dim.0.as_str(), bud_pos, state_id, 3);
            let _ = host.set_block_property(bud_pos, "facing", facing_prop(face));
            let next_stage = stage.step_after_sprout(&mut rng);
            if next_stage != stage
                && let Some(decayed_state) = host.default_state(next_stage.block_id())
            {
                let _ = host.set_block(dim.0.as_str(), coords, decayed_state, 3);
            }
        }
    }
}

fn tick_in_world_fluid_transforms(host: &mut dyn Host) {
    let (players, cur_dim, recipes, growth_mode) = {
        let Ok(guard) = universe_lock().read() else {
            return;
        };
        (
            host.server_players(),
            host.dimension().to_owned(),
            guard.recipes.clone(),
            guard.server_config.world.crystals.crystal_growth_mode,
        )
    };
    let mut cell_items: BTreeMap<[i32; 3], Vec<(u32, HorizonItemStack, [f64; 3])>> = BTreeMap::new();
    for p in players {
        if p.dimension != cur_dim {
            continue;
        }
        let min = [p.position[0] - 16.0, p.position[1] - 16.0, p.position[2] - 16.0];
        let max = [p.position[0] + 16.0, p.position[1] + 16.0, p.position[2] + 16.0];
        for ent in host.item_entities(&cur_dim, min, max) {
            let block_pos = [
                ent.position[0].floor() as i32,
                ent.position[1].floor() as i32,
                ent.position[2].floor() as i32,
            ];
            let block_id = host.block(block_pos);
            if matches!(block_id.as_str(), "minecraft:water" | "minecraft:flowing_water") {
                cell_items
                    .entry(block_pos)
                    .or_default()
                    .push((ent.id, ent.stack, ent.position));
            }
        }
    }

    let water = Identifier::unchecked("minecraft:water");
    for (bpos, mut ents) in cell_items {
        ents.sort_by_key(|(id, _, _)| *id);
        let domain_inputs: Vec<_> = ents
            .iter()
            .map(|(_, st, _)| horizon_stack_to_domain_stack(st))
            .collect();
        let Some(outcome) = try_in_world_transform(&domain_inputs, Some(&water), false, &recipes) else {
            continue;
        };
        let Some(matched_recipe) = recipes.transform.iter().find(|r| r.id == outcome.recipe_id) else {
            continue;
        };
        if matched_recipe.id.as_str().starts_with("ae2:transform/pure_")
            && growth_mode == CrystalGrowthMode::Budding
        {
            continue;
        }
        let mut need: BTreeMap<String, u32> = BTreeMap::new();
        for (req_id, cnt) in &matched_recipe.inputs {
            *need.entry(req_id.as_str().to_owned()).or_insert(0) += *cnt;
        }
        let mut spawn_pos = Vec3::new(
            f64::from(bpos[0]) + 0.5,
            f64::from(bpos[1]) + 0.35,
            f64::from(bpos[2]) + 0.5,
        );
        for (eid, mut hstack, epos) in ents {
            let item_id = hstack.item.as_ref().to_owned();
            if let Some(rem) = need.get_mut(&item_id)
                && *rem > 0
            {
                let take = (*rem).min(hstack.count);
                *rem -= take;
                spawn_pos = Vec3::new(epos[0], epos[1], epos[2]);
                if take >= hstack.count {
                    let _ = host.remove_entity(&cur_dim, eid);
                } else {
                    hstack.count -= take;
                    let _ = host.set_item_entity(&cur_dim, eid, hstack);
                }
            }
        }
        for out_stack in outcome.outputs {
            let h_out = domain_stack_to_horizon_stack(&out_stack);
            let _ = spawn_horizon_item(host, &cur_dim, spawn_pos, &h_out);
        }
    }
}

fn facing_to_neighbor_dir(face: Facing) -> (Direction, [i32; 3]) {
    match face {
        Facing::Down => (Direction::Up, [0, -1, 0]),
        Facing::Up => (Direction::Down, [0, 1, 0]),
        Facing::North => (Direction::South, [0, 0, -1]),
        Facing::South => (Direction::North, [0, 0, 1]),
        Facing::West => (Direction::East, [-1, 0, 0]),
        Facing::East => (Direction::West, [1, 0, 0]),
    }
}

#[derive(Clone, Copy)]
enum BusIoTaskKind {
    Import,
    Export,
    AnnihilationPlane,
    FormationPlane,
}

#[derive(Clone, Copy)]
enum NonMeP2pKind {
    Item,
    Fluid,
    Redstone,
}

fn tick_cable_buses_io(host: &mut dyn Host) {
    let cur_dim = current_dimension(host);
    let (tasks, p2p_tasks) = {
        let Ok(guard) = universe_lock().read() else {
            return;
        };
        let Some(ds) = guard.dim(&cur_dim) else {
            return;
        };
        let mut out: Vec<(BlockPos, Facing, GridId, BusIoTaskKind)> = Vec::new();
        let mut p2p_in: BTreeMap<(u8, u64), Vec<(BlockPos, Facing)>> = BTreeMap::new();
        let mut p2p_out: BTreeMap<(u8, u64), Vec<(BlockPos, Facing)>> = BTreeMap::new();

        for (&pos, bus) in &ds.cable_buses {
            let Some(&nid) = ds.node_positions.get(&pos) else {
                continue;
            };
            let Some(node) = ds.grid_graph.node(nid) else {
                continue;
            };
            if !node.active
                || !ds
                    .energy_grids
                    .get(&node.grid_id)
                    .is_some_and(|e| e.powered)
            {
                continue;
            }
            for (idx, part_opt) in bus.parts.iter().enumerate() {
                let Some(part) = part_opt else {
                    continue;
                };
                let face = Facing::ALL[idx];
                match part {
                    CablePartKind::ImportBus => {
                        out.push((pos, face, node.grid_id, BusIoTaskKind::Import));
                    }
                    CablePartKind::ExportBus => {
                        out.push((pos, face, node.grid_id, BusIoTaskKind::Export));
                    }
                    CablePartKind::AnnihilationPlane => {
                        out.push((pos, face, node.grid_id, BusIoTaskKind::AnnihilationPlane));
                    }
                    CablePartKind::FormationPlane => {
                        out.push((pos, face, node.grid_id, BusIoTaskKind::FormationPlane));
                    }
                    CablePartKind::P2pTunnel {
                        tunnel_type,
                        frequency,
                        is_input,
                    } if *frequency > 0 => {
                        let t_str = tunnel_type.as_str();
                        let tag_kind = if t_str.contains("item") {
                            Some(0u8)
                        } else if t_str.contains("fluid") {
                            Some(1u8)
                        } else if t_str.contains("redstone") {
                            Some(2u8)
                        } else {
                            None
                        };
                        if let Some(tk) = tag_kind {
                            if *is_input {
                                p2p_in.entry((tk, *frequency)).or_default().push((pos, face));
                            } else {
                                p2p_out.entry((tk, *frequency)).or_default().push((pos, face));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut pairs: Vec<(NonMeP2pKind, BlockPos, Facing, BlockPos, Facing)> = Vec::new();
        for ((tk, freq), ins) in p2p_in {
            if let Some(outs) = p2p_out.get(&(tk, freq))
                && !outs.is_empty()
            {
                let kind = match tk {
                    0 => NonMeP2pKind::Item,
                    1 => NonMeP2pKind::Fluid,
                    _ => NonMeP2pKind::Redstone,
                };
                for (i, &(in_pos, in_face)) in ins.iter().enumerate() {
                    let (out_pos, out_face) = outs[i % outs.len()];
                    pairs.push((kind, in_pos, in_face, out_pos, out_face));
                }
            }
        }
        (out, pairs)
    };

    for (pos, face, gid, kind) in tasks {
        let (opp_face, offset) = facing_to_neighbor_dir(face);
        let adj = [pos.x + offset[0], pos.y + offset[1], pos.z + offset[2]];
        let adj_block = host.block(adj);
        let is_air = matches!(
            adj_block.as_str(),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        );
        match kind {
            BusIoTaskKind::Import => {
                if is_air {
                    continue;
                }
                for slot in 0..27 {
                    let Some(pulled) = host.extract_item(cur_dim.0.as_str(), adj, opp_face, slot, 64)
                    else {
                        continue;
                    };
                    if pulled.count == 0 {
                        continue;
                    }
                    let dstack = horizon_stack_to_domain_stack(&pulled);
                    let accepted = {
                        let Ok(mut guard) = universe_lock().write() else {
                            break;
                        };
                        let linked = guard.linked_storage_grids(&cur_dim, gid);
                        let mut acc = 0u128;
                        let key = AeKey::item(dstack.item_id.as_str());
                        for (ldim, lgid) in linked {
                            let rem = u128::from(pulled.count).saturating_sub(acc);
                            if rem == 0 {
                                break;
                            }
                            let ds = guard.dim_mut(&ldim);
                            let moved = ds
                                .storage_networks
                                .get_mut(&lgid)
                                .map_or(0, |net| net.insert_ae(key.clone(), rem, Actionable::Modulate));
                            if moved > 0 {
                                acc += moved;
                                ds.sync_storage_to_dimension_blocks();
                            }
                        }
                        if acc > 0 {
                            guard.dirty = true;
                        }
                        acc
                    };
                    let accepted_u32 = accepted.min(u128::from(pulled.count)) as u32;
                    if accepted_u32 < pulled.count {
                        let mut rem = pulled;
                        rem.count -= accepted_u32;
                        let _ = host.insert_item(adj, opp_face, rem);
                    }
                    if accepted_u32 > 0 {
                        break;
                    }
                }
            }
            BusIoTaskKind::Export => {
                if is_air {
                    continue;
                }
                let pulled_from_net: Option<(DimensionId, GridId, AeKey, HorizonItemStack, u32)> = {
                    let Ok(mut guard) = universe_lock().write() else {
                        continue;
                    };
                    let linked = guard.linked_storage_grids(&cur_dim, gid);
                    let mut picked = None;
                    for (ldim, lgid) in linked {
                        let ds = guard.dim_mut(&ldim);
                        if let Some(net) = ds.storage_networks.get_mut(&lgid) {
                            let snap = net.snapshot_counter();
                            if let Some((key, &avail)) = snap
                                .iter()
                                .find(|(k, v)| **v > 0 && k.key_type() == AeKeyType::Item)
                            {
                                let want = avail.min(8);
                                let got = net.extract_ae(key, want, Actionable::Modulate);
                                if got > 0 {
                                    let id = ae_key_id_str(key);
                                    ds.sync_storage_to_dimension_blocks();
                                    picked = Some((
                                        ldim,
                                        lgid,
                                        key.clone(),
                                        HorizonItemStack::new(&id, got as u32),
                                        got as u32,
                                    ));
                                    break;
                                }
                            }
                        }
                    }
                    if picked.is_some() {
                        guard.dirty = true;
                    }
                    picked
                };
                if let Some((src_dim, src_gid, key, export_stack, exported_count)) = pulled_from_net
                    && let Some(leftover) = host.insert_item(adj, opp_face, export_stack)
                    && leftover.count > 0
                {
                    let refund = u128::from(leftover.count.min(exported_count));
                    if let Ok(mut guard) = universe_lock().write() {
                        let ds = guard.dim_mut(&src_dim);
                        if let Some(net) = ds.storage_networks.get_mut(&src_gid) {
                            let _ = net.insert_ae(key, refund, Actionable::Modulate);
                            ds.sync_storage_to_dimension_blocks();
                            guard.dirty = true;
                        }
                    }
                }
            }
            BusIoTaskKind::AnnihilationPlane => {
                // 1. Absorb dropped item entities immediately in front of the plane
                let min = [adj[0] as f64, adj[1] as f64, adj[2] as f64];
                let max = [min[0] + 1.0, min[1] + 1.0, min[2] + 1.0];
                let drops_in_front = host.item_entities(cur_dim.0.as_str(), min, max);
                for mut ent in drops_in_front {
                    if ent.stack.count == 0 {
                        continue;
                    }
                    let id = ent.stack.item.as_ref().to_owned();
                    let accepted = {
                        let Ok(mut guard) = universe_lock().write() else {
                            break;
                        };
                        let linked = guard.linked_storage_grids(&cur_dim, gid);
                        let mut acc = 0u128;
                        for (ldim, lgid) in linked {
                            let rem = u128::from(ent.stack.count).saturating_sub(acc);
                            if rem == 0 {
                                break;
                            }
                            let ds = guard.dim_mut(&ldim);
                            let moved = ds.storage_networks.get_mut(&lgid).map_or(0, |net| {
                                net.insert_ae(AeKey::item(&id), rem, Actionable::Modulate)
                            });
                            if moved > 0 {
                                acc += moved;
                                ds.sync_storage_to_dimension_blocks();
                            }
                        }
                        if acc > 0 {
                            guard.dirty = true;
                        }
                        acc
                    };
                    let taken = accepted.min(u128::from(ent.stack.count)) as u32;
                    if taken > 0 {
                        if taken >= ent.stack.count {
                            let _ = host.remove_entity(cur_dim.0.as_str(), ent.id);
                        } else {
                            ent.stack.count -= taken;
                            let _ = host.set_item_entity(cur_dim.0.as_str(), ent.id, ent.stack);
                        }
                    }
                }

                // 2. Break non-blacklisted solid blocks if grid has >= 1_000 mAE energy
                if !is_air
                    && !AnnihilationPlaneState::default()
                        .blacklist
                        .contains(&Identifier::unchecked(&adj_block))
                {
                    let has_power = universe_lock().read().is_ok_and(|g| {
                        g.dim(&cur_dim).is_some_and(|ds| {
                            ds.energy_grids
                                .get(&gid)
                                .is_some_and(|e| e.total_stored_mae() >= 1_000)
                        })
                    });
                    if has_power
                        && let Some(block_drops) = host.destroy_block(adj, None, true)
                    {
                        let mut leftovers = Vec::new();
                        {
                            let Ok(mut guard) = universe_lock().write() else {
                                continue;
                            };
                            let linked = guard.linked_storage_grids(&cur_dim, gid);
                            if let Some(e) =
                                guard.dim_mut(&cur_dim).energy_grids.get_mut(&gid)
                            {
                                e.extract_power(1_000, Actionable::Modulate);
                            }
                            for mut drop_stack in block_drops {
                                let key = AeKey::item(drop_stack.item.as_ref());
                                let want = u128::from(drop_stack.count);
                                let mut acc = 0u128;
                                for (ldim, lgid) in &linked {
                                    let rem = want.saturating_sub(acc);
                                    if rem == 0 {
                                        break;
                                    }
                                    let ds = guard.dim_mut(ldim);
                                    let moved = ds.storage_networks.get_mut(lgid).map_or(0, |net| {
                                        net.insert_ae(key.clone(), rem, Actionable::Modulate)
                                    });
                                    if moved > 0 {
                                        acc += moved;
                                        ds.sync_storage_to_dimension_blocks();
                                    }
                                }
                                let moved_u32 = acc.min(u128::from(drop_stack.count)) as u32;
                                if moved_u32 < drop_stack.count {
                                    drop_stack.count -= moved_u32;
                                    leftovers.push(drop_stack);
                                }
                            }
                            guard.dirty = true;
                        }
                        let drop_pos = Vec3::new(
                            f64::from(adj[0]) + 0.5,
                            f64::from(adj[1]) + 0.5,
                            f64::from(adj[2]) + 0.5,
                        );
                        for rem in leftovers {
                            let _ = spawn_horizon_item(host, cur_dim.0.as_str(), drop_pos, &rem);
                        }
                    }
                }
            }
            BusIoTaskKind::FormationPlane => {
                if !is_air {
                    continue;
                }
                let candidates: Vec<(DimensionId, GridId, AeKey, String)> = {
                    let Ok(guard) = universe_lock().read() else {
                        continue;
                    };
                    let mut cands = Vec::new();
                    for (ldim, lgid) in guard.linked_storage_grids(&cur_dim, gid) {
                        if let Some(ds) = guard.dim(&ldim)
                            && let Some(net) = ds.storage_networks.get(&lgid)
                        {
                            for (k, &amt) in net.snapshot_counter().iter() {
                                if amt >= 1 && k.key_type() == AeKeyType::Item {
                                    cands.push((
                                        ldim.clone(),
                                        lgid,
                                        k.clone(),
                                        ae_key_id_str(k).to_owned(),
                                    ));
                                    if cands.len() >= 16 {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    cands
                };
                for (src_dim, src_gid, key, item_id) in candidates {
                    let Some(state_id) = host.default_state(&item_id) else {
                        continue;
                    };
                    let extracted = {
                        let Ok(mut guard) = universe_lock().write() else {
                            break;
                        };
                        let ds = guard.dim_mut(&src_dim);
                        let got = ds
                            .storage_networks
                            .get_mut(&src_gid)
                            .map_or(0, |net| net.extract_ae(&key, 1, Actionable::Modulate));
                        if got > 0 {
                            ds.sync_storage_to_dimension_blocks();
                            guard.dirty = true;
                        }
                        got
                    };
                    if extracted == 1 {
                        if !host.set_block(cur_dim.0.as_str(), adj, state_id, 3)
                            && let Ok(mut guard) = universe_lock().write()
                        {
                            let ds = guard.dim_mut(&src_dim);
                            if let Some(net) = ds.storage_networks.get_mut(&src_gid) {
                                let _ = net.insert_ae(key, 1, Actionable::Modulate);
                                ds.sync_storage_to_dimension_blocks();
                            }
                        }
                        break;
                    }
                }
            }
        }
    }

    for (kind, in_pos, in_face, out_pos, out_face) in p2p_tasks {
        let (in_opp, in_off) = facing_to_neighbor_dir(in_face);
        let (out_opp, out_off) = facing_to_neighbor_dir(out_face);
        let in_adj = [
            in_pos.x + in_off[0],
            in_pos.y + in_off[1],
            in_pos.z + in_off[2],
        ];
        let out_adj = [
            out_pos.x + out_off[0],
            out_pos.y + out_off[1],
            out_pos.z + out_off[2],
        ];
        match kind {
            NonMeP2pKind::Item => {
                for slot in 0..27 {
                    let Some(pulled) =
                        host.extract_item(cur_dim.0.as_str(), in_adj, in_opp, slot, 64)
                    else {
                        continue;
                    };
                    if pulled.count == 0 {
                        continue;
                    }
                    let moved_all = match host.insert_item(out_adj, out_opp, pulled.clone()) {
                        None => true,
                        Some(rem) if rem.count == 0 => true,
                        Some(rem) => {
                            let did_move = rem.count < pulled.count;
                            let _ = host.insert_item(in_adj, in_opp, rem);
                            did_move
                        }
                    };
                    if moved_all {
                        break;
                    }
                }
            }
            NonMeP2pKind::Fluid => {
                let _ = host.move_fluids(
                    cur_dim.0.as_str(),
                    in_adj,
                    in_opp,
                    out_adj,
                    out_opp,
                    1_000,
                );
            }
            NonMeP2pKind::Redstone => {
                let sig = host.neighbor_signal(cur_dim.0.as_str(), in_adj).clamp(0, 15) as u8;
                let changed = {
                    let Ok(mut guard) = universe_lock().write() else {
                        continue;
                    };
                    let ds = guard.dim_mut(&cur_dim);
                    let prev = ds.level_emitter_signals.get(&out_pos).copied().unwrap_or(0);
                    if prev != sig {
                        ds.level_emitter_signals.insert(out_pos, sig);
                        guard.dirty = true;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    let _ = host.update_signal_neighbors(cur_dim.0.as_str(), pos_to_arr(out_pos));
                }
            }
        }
    }
}

pub fn on_server_tick(host: &mut dyn Host, event: &mut ServerTickEvent<'_>) {
    let ServerTickPhase::ServerTickEnd { world_running: true } = event.phase else {
        return;
    };

    if block_states_lock()
        .read()
        .ok()
        .is_some_and(|g| g.is_none())
    {
        refresh_block_states_cache(host);
    }

    process_pending_removals(host);

    let (effects, changed_emitters, tick_counter, do_autosave) = {
        let Ok(mut guard) = universe_lock().write() else {
            return;
        };
        let prev_emitters: BTreeMap<DimensionId, BTreeMap<BlockPos, u8>> = guard
            .dimensions
            .iter()
            .map(|(d, ds)| (d.clone(), ds.level_emitter_signals.clone()))
            .collect();
        let fx = guard.tick_all();
        let mut changed = Vec::new();
        for (dim, ds) in &guard.dimensions {
            let old = prev_emitters.get(dim);
            for (&pos, &sig) in &ds.level_emitter_signals {
                let prev_sig = old.and_then(|m| m.get(&pos).copied()).unwrap_or(0);
                if prev_sig != sig {
                    changed.push((dim.clone(), pos));
                }
            }
            if let Some(old_map) = old {
                for &pos in old_map.keys() {
                    if !ds.level_emitter_signals.contains_key(&pos) {
                        changed.push((dim.clone(), pos));
                    }
                }
            }
        }
        let tc = guard.tick_counter;
        let save = tc.is_multiple_of(600) && guard.dirty;
        (fx, changed, tc, save)
    };

    tick_budding_quartz_and_accelerators(host, tick_counter);
    if tick_counter.is_multiple_of(10) {
        tick_in_world_fluid_transforms(host);
    }
    if tick_counter.is_multiple_of(20) {
        tick_cable_buses_io(host);
    }

    if !effects.is_empty() {
        flush_effects(host, effects);
    }
    for (dim, pos) in changed_emitters {
        let _ = host.update_signal_neighbors(dim.0.as_str(), pos_to_arr(pos));
    }
    if do_autosave {
        save_universe_to_disk(host);
    }
}

pub fn on_level_tick_post(_host: &mut dyn Host, _event: &mut LevelTickPostEvent<'_>) {
    // Dimension-specific tick work executes deterministically inside `on_server_tick`.
}

pub fn on_place_block(host: &mut dyn Host, event: &mut PlaceBlockEvent<'_>) {
    let block_id = block_name_for_state(event.state).unwrap_or_else(|| host.block(event.pos));
    if block_id.starts_with("ae2:") {
        let dim = current_dimension(host);
        let placer = host.acting_player().map(|p| PlayerId::from_u128(p.uuid));
        register_placed_ae2_block(&dim, arr_to_pos(event.pos), &block_id, placer);
    }
}

pub fn on_player_logged_in(host: &mut dyn Host, event: &mut PlayerLoggedInEvent<'_>) {
    let channel_mode = {
        let Ok(guard) = universe_lock().read() else {
            return;
        };
        guard.server_config.channels.channel_mode
    };
    let pkt = Ae2NetPacket::ConfigSync { channel_mode };
    if let Ok(bytes) = pkt.encode_bytes() {
        let _ = host.net_send_to_player(event.player, AE2_SYNC_CHANNEL, &bytes);
    }
}

pub fn on_random_tick(_level: &mut dyn LevelWriteHost, event: &mut RandomTickEvent) -> Flow {
    let Some(name) = block_name_for_state(event.state) else {
        return Flow::Continue;
    };
    if matches!(
        name.as_str(),
        "ae2:flawless_budding_quartz"
            | "ae2:flawed_budding_quartz"
            | "ae2:chipped_budding_quartz"
            | "ae2:damaged_budding_quartz"
    ) {
        if let Ok(mut q) = pending_bud_queue().lock()
            && q.len() < 256
        {
            q.push((
                dimension_from_level(event.dimension),
                BlockPos::new(event.pos.x, event.pos.y, event.pos.z),
            ));
        }
        return Flow::Cancel;
    }
    Flow::Continue
}

pub fn on_block_changed(_level: &dyn LevelHost, event: &BlockChangedEvent) {
    let dim = dimension_from_level(event.dimension);
    let pos = BlockPos::new(event.pos.x, event.pos.y, event.pos.z);
    if let Some(old_name) = block_name_for_state(event.old)
        && old_name.starts_with("ae2:")
        && block_name_for_state(event.new).as_deref() != Some(old_name.as_str())
        && let Ok(mut q) = pending_removal_queue().lock()
        && q.len() < 512
    {
        q.push((dim, pos));
        return;
    }
    if let Ok(mut guard) = universe_lock().try_write() {
        let mode = guard.server_config.channels.channel_mode;
        if let Some(ds) = guard.dimensions.get_mut(&dim)
            && ds.node_positions.contains_key(&pos)
        {
            ds.solve_all_dirty_grids(mode);
        }
    }
}

pub fn on_neighbor_changed(_level: &dyn LevelHost, event: &NeighborChangedEvent) {
    if let Ok(mut guard) = universe_lock().try_write() {
        let dim = dimension_from_level(event.dimension);
        let mode = guard.server_config.channels.channel_mode;
        if let Some(ds) = guard.dimensions.get_mut(&dim) {
            let p = BlockPos::new(event.pos.x, event.pos.y, event.pos.z);
            if ds.node_positions.contains_key(&p) {
                ds.solve_all_dirty_grids(mode);
            }
        }
    }
}

pub fn on_destroy_ae2_node_at(dim: &DimensionId, pos: BlockPos) {
    if let Ok(mut guard) = universe_lock().write() {
        let mode = guard.server_config.channels.channel_mode;
        guard.dim_mut(dim).remove_block_node(pos, mode);
        guard.dirty = true;
    }
}

/// Registers placed AE2 machine blocks cleanly into `Ae2DimensionState`.
pub fn register_placed_ae2_block(
    dim: &DimensionId,
    pos: BlockPos,
    block_id: &str,
    placer: Option<PlayerId>,
) {
    if block_id == "ae2:cable_bus" {
        return;
    }
    let Ok(mut guard) = universe_lock().write() else {
        return;
    };
    let mode = guard.server_config.channels.channel_mode;
    let ds = guard.dim_mut(dim);
    match block_id {
        "ae2:controller" => {
            ds.controllers.insert(pos);
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Controller,
                GridFlags::DENSE_CAPACITY,
                6_000,
                mode,
            );
        }
        "ae2:drive" => {
            ds.drives.entry(pos).or_default();
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
                mode,
            );
        }
        "ae2:me_chest" | "ae2:chest" => {
            ds.me_chests.entry(pos).or_default();
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:me_chest"),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
                mode,
            );
        }
        "ae2:inscriber" => {
            ds.inscribers.entry(pos).or_default();
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:charger" => {
            ds.chargers.entry(pos).or_default();
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:condenser" => {
            ds.condensers.entry(pos).or_default();
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:io_port" => {
            ds.io_ports.entry(pos).or_default();
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::REQUIRE_CHANNEL,
                500,
                mode,
            );
        }
        "ae2:interface" => {
            let nid = ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::REQUIRE_CHANNEL,
                500,
                mode,
            );
            let gid = ds.grid_graph.node(nid).map(|n| n.grid_id).unwrap_or(GridId(1));
            ds.interfaces
                .entry(pos)
                .or_insert_with(|| MeInterfaceState::new(gid, 0));
        }
        "ae2:pattern_provider" => {
            let nid = ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
                mode,
            );
            ds.pattern_providers
                .entry(pos)
                .or_insert_with(|| PatternProviderState::new(nid));
        }
        "ae2:molecular_assembler" => {
            let nid = ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
            ds.molecular_assemblers
                .entry(pos)
                .or_insert_with(|| MolecularAssemblerState::new(nid, 0));
        }
        "ae2:growth_accelerator" => {
            ds.growth_accelerators.entry(pos).or_default();
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:energy_acceptor" => {
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:energy_cell" => {
            ds.energy_cells.entry(pos).or_insert_with(EnergyCellState::standard);
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:dense_energy_cell" => {
            ds.energy_cells.entry(pos).or_insert_with(EnergyCellState::dense);
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:creative_energy_cell" => {
            ds.energy_cells.entry(pos).or_insert_with(EnergyCellState::creative);
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:vibration_chamber" => {
            ds.vibration_chambers.entry(pos).or_default();
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:crystal_resonance_generator" => {
            ds.resonance_generators.entry(pos).or_default();
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:wireless_access_point" => {
            let nid = ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::REQUIRE_CHANNEL,
                8_000,
                mode,
            );
            let gid = ds.grid_graph.node(nid).map(|n| n.grid_id).unwrap_or(GridId(1));
            ds.wireless_aps
                .entry(pos)
                .or_insert_with(|| WirelessAccessPointState::new(nid, gid, dim.clone(), pos));
        }
        "ae2:spatial_io_port" => {
            ds.spatial_io_ports.entry(pos).or_insert(None);
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::REQUIRE_CHANNEL,
                500,
                mode,
            );
        }
        "ae2:spatial_pylon" => {
            ds.spatial_pylons.insert(pos);
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::REQUIRE_CHANNEL,
                500,
                mode,
            );
        }
        "ae2:spatial_anchor" => {
            ds.spatial_anchors
                .entry(pos)
                .or_insert_with(|| SpatialAnchorState::new("ae2"));
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
                mode,
            );
        }
        "ae2:quantum_ring" => {
            ds.quantum_rings.insert(pos);
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
                mode,
            );
        }
        "ae2:quantum_link" => {
            ds.quantum_links.insert(pos);
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::QuantumBridge { link_id: 0 },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
                mode,
            );
        }
        "ae2:grindstone" => {
            ds.grindstones.entry(pos).or_default();
        }
        "ae2:security_station" => {
            ds.security_stations
                .entry(pos)
                .or_insert_with(|| SecurityStationState::new(placer.unwrap_or(PlayerId(0))));
            ds.register_machine_node(
                dim,
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
                mode,
            );
        }
        "ae2:mysterious_cube" => {
            if !ds.meteorite_centers.contains(&pos) {
                ds.meteorite_centers.push(pos);
            }
        }
        other => {
            let cpu_kind = match other {
                "ae2:crafting_unit" => Some(CpuBlockKind::CraftingUnit),
                "ae2:crafting_accelerator" => Some(CpuBlockKind::CraftingAccelerator),
                "ae2:crafting_monitor" => Some(CpuBlockKind::CraftingMonitor),
                "ae2:1k_crafting_storage" => Some(CpuBlockKind::CraftingStorage(CellTier::Tier1k)),
                "ae2:4k_crafting_storage" => Some(CpuBlockKind::CraftingStorage(CellTier::Tier4k)),
                "ae2:16k_crafting_storage" => Some(CpuBlockKind::CraftingStorage(CellTier::Tier16k)),
                "ae2:64k_crafting_storage" => Some(CpuBlockKind::CraftingStorage(CellTier::Tier64k)),
                "ae2:256k_crafting_storage" => Some(CpuBlockKind::CraftingStorage(CellTier::Tier256k)),
                _ => None,
            };
            if let Some(kind) = cpu_kind {
                ds.crafting_blocks.insert(pos, kind);
                ds.register_machine_node(
                    dim,
                    pos,
                    GridNodeKind::Machine {
                        block_id: Identifier::unchecked(other),
                    },
                    GridFlags::REQUIRE_CHANNEL,
                    500,
                    mode,
                );
            }
        }
    }
    guard.dirty = true;
}

/// Detects Singularity + Ender Dust / Ender Pearl drops near any detonation and spawns two linked
/// `ae2:quantum_entangled_singularity` items per 1+1 consumed. Also protects Sky Stone and Mysterious Cubes.
pub fn on_explosion_detonate(host: &mut dyn Host, event: &mut ExplosionDetonateEvent<'_>) {
    event.blocks.retain(|&b| {
        let id = host.block(b);
        !(id.starts_with("ae2:sky_stone")
            || id.starts_with("ae2:smooth_sky_stone")
            || id == "ae2:mysterious_cube"
            || id == "ae2:not_so_mysterious_cube")
    });

    let center = event.center;
    let radius = 6.0;
    let mut items = host.item_entities(
        event.dimension,
        [center[0] - radius, center[1] - radius, center[2] - radius],
        [center[0] + radius, center[1] + radius, center[2] + radius],
    );

    let mut base_seed = (center[0].to_bits() ^ center[1].to_bits().rotate_left(17))
        .wrapping_add(center[2].to_bits().rotate_right(11))
        & 0x7FFF_FFFF_FFFF_FFFF;
    if base_seed == 0 {
        base_seed = 1;
    }

    let mut modified: Vec<bool> = vec![false; items.len()];
    let mut spawned_pairs: Vec<(HorizonItemStack, HorizonItemStack)> = Vec::new();
    let mut pair_idx = 0u64;

    loop {
        let Some(s_idx) = items
            .iter()
            .position(|e| e.stack.item.as_ref() == "ae2:singularity" && e.stack.count > 0)
        else {
            break;
        };
        let Some(e_idx) = items.iter().position(|e| {
            matches!(
                e.stack.item.as_ref(),
                "ae2:ender_dust" | "minecraft:ender_pearl"
            ) && e.stack.count > 0
        }) else {
            break;
        };
        let pair_seed =
            (base_seed.wrapping_add(pair_idx) & 0x7FFF_FFFF_FFFF_FFFF).max(1);
        let dummy_inputs = [
            horizon_stack_to_domain_stack(&HorizonItemStack::new("ae2:singularity", 1)),
            horizon_stack_to_domain_stack(&HorizonItemStack::new(
                items[e_idx].stack.item.as_ref(),
                1,
            )),
        ];
        let Some((q1, q2)) = create_quantum_entangled_pair(&dummy_inputs, true, pair_seed) else {
            break;
        };
        items[s_idx].stack.count -= 1;
        items[e_idx].stack.count -= 1;
        modified[s_idx] = true;
        modified[e_idx] = true;
        spawned_pairs.push((
            domain_stack_to_horizon_stack(&q1),
            domain_stack_to_horizon_stack(&q2),
        ));
        pair_idx = pair_idx.saturating_add(1);
    }

    for (idx, ent) in items.into_iter().enumerate() {
        if !modified[idx] {
            continue;
        }
        if ent.stack.count == 0 {
            let _ = host.remove_entity(event.dimension, ent.id);
        } else {
            let _ = host.set_item_entity(event.dimension, ent.id, ent.stack);
        }
    }
    let spawn_at = Vec3::new(center[0], center[1] + 0.5, center[2]);
    for (h1, h2) in spawned_pairs {
        let _ = spawn_horizon_item(host, event.dimension, spawn_at, &h1);
        let _ = spawn_horizon_item(host, event.dimension, spawn_at, &h2);
    }
}

pub fn on_add_reload_listeners(
    _host: &mut dyn Host,
    event: &mut AddServerReloadListenersEvent<'_>,
) {
    event
        .listeners
        .push(horizon_client::mod_api::NativeReloadListener::json(
            "ae2:recipes",
            "recipe",
        ));
    event
        .listeners
        .push(horizon_client::mod_api::NativeReloadListener::json(
            "ae2:recipes_legacy",
            "recipes",
        ));
    event
        .listeners
        .push(horizon_client::mod_api::NativeReloadListener::json(
            "ae2:item_tags",
            "tags/item",
        ));
    event
        .listeners
        .push(horizon_client::mod_api::NativeReloadListener::json(
            "ae2:block_tags",
            "tags/block",
        ));
}

pub fn on_reload_listener_apply(
    host: &mut dyn Host,
    event: &mut ServerReloadListenerApplyEvent<'_>,
) {
    reload_server_config_from_disk(host);
    let id_str = event.listener.id.as_str();
    let is_recipe = id_str == "ae2:recipes" || id_str == "ae2:recipes_legacy";
    let is_item_tag = id_str == "ae2:item_tags";
    let is_block_tag = id_str == "ae2:block_tags";
    if !is_recipe && !is_item_tag && !is_block_tag {
        return;
    }
    if let Ok(mut guard) = universe_lock().write() {
        if is_recipe {
            for (id, json_val) in event.files {
                if let Ok(raw) = serde_json::to_string(json_val) {
                    let _ = guard.recipes.load_recipe_json(id, &raw);
                }
            }
        } else {
            for (raw_id, json_val) in event.files {
                let norm = raw_id
                    .strip_suffix(".json")
                    .unwrap_or(raw_id)
                    .replace("tags/item/", "")
                    .replace("tags/block/", "");
                let Ok(tag_ident) = Identifier::parse(&norm) else {
                    continue;
                };
                let Some(vals) = json_val.get("values").and_then(|v| v.as_array()) else {
                    continue;
                };
                for entry in vals {
                    let item_str = entry
                        .as_str()
                        .or_else(|| entry.get("id").and_then(|v| v.as_str()));
                    if let Some(s) = item_str
                        && !s.starts_with('#')
                        && let Ok(member_ident) = Identifier::parse(s)
                    {
                        if is_item_tag {
                            guard.tags.add_item_tag(tag_ident.clone(), member_ident);
                        } else {
                            guard.tags.add_block_tag(tag_ident.clone(), member_ident);
                        }
                    }
                }
            }
        }
        guard.dirty = true;
    }
}

pub fn on_register_commands(event: &mut RegisterCommandsEvent<'_>) {
    event.commands.push(horizon_client::mod_api::NativeCommand::new(
        "ae2 status",
    ));
    event.commands.push(horizon_client::mod_api::NativeCommand::new(
        "ae2 channels",
    ));
    event.commands.push(horizon_client::mod_api::NativeCommand::new(
        "ae2 lang",
    ));
    event.commands.push(horizon_client::mod_api::NativeCommand::new(
        "ae2 lang <mode:word>",
    ));
    event
        .commands
        .push(horizon_client::mod_api::NativeCommand::op("ae2 reload", 2));
}

pub fn on_command(_host: &mut dyn Host, _event: &mut CommandEvent<'_>) -> Flow {
    Flow::Continue
}

pub fn on_commands(_host: &mut dyn Host, event: &mut CommandsEvent<'_>) {
    event.commands.push("ae2");
}

pub fn on_perform_command(host: &mut dyn Host, event: &mut PerformCommandEvent<'_>) -> Flow {
    let cmd = event.command.trim().trim_start_matches('/');
    if !cmd.starts_with("ae2") {
        return Flow::Continue;
    }
    let player_uuid = event.player.uuid;
    if cmd == "ae2 lang" || cmd.starts_with("ae2 lang ") {
        let arg = cmd.strip_prefix("ae2 lang").unwrap_or("").trim();
        let reply = if arg.is_empty() {
            let mode_s = crate::i18n::current_override().slug();
            let eff_s = crate::i18n::effective_lang_code();
            let game_s = crate::i18n::game_lang_code();
            crate::i18n::text_fmt("ae2.chat.lang_status", &[mode_s, &eff_s, &game_s])
        } else if let Some(mode) = crate::i18n::parse_override(arg) {
            crate::i18n::set_override(mode);
            let eff_s = crate::i18n::effective_lang_code();
            crate::i18n::text_fmt("ae2.chat.lang_switched", &[mode.slug(), &eff_s])
        } else {
            crate::i18n::text("ae2.chat.lang_usage")
        };
        let _ = host.tell(player_uuid, reply);
        return Flow::Cancel;
    }
    if cmd == "ae2 reload" {
        reload_server_config_from_disk(host);
        let _ = host.tell(player_uuid, crate::i18n::text("ae2.chat.reload_ok"));
        return Flow::Cancel;
    }

    if cmd == "ae2 channels" {
        let dim = current_dimension(host);
        let lines: Vec<Text> = {
            let Ok(guard) = universe_lock().read() else {
                return Flow::Cancel;
            };
            let Some(ds) = guard.dim(&dim) else {
                let _ = host.tell(player_uuid, crate::i18n::text("ae2.chat.no_networks_dim"));
                return Flow::Cancel;
            };
            let mut out = Vec::new();
            for gid in ds.grid_graph.grid_ids() {
                if let Some(st) = ds.grid_graph.network_status(gid) {
                    let ctrls = ds.grid_graph.grid_controllers(gid).len();
                    let max_ch = if ctrls > 0 {
                        format!(
                            "{}",
                            ctrls as u32 * 6 * guard.server_config.channels.channel_mode.dense_cable_limit().unwrap_or(999)
                        )
                    } else {
                        guard
                            .server_config
                            .channels
                            .channel_mode
                            .ad_hoc_limit()
                            .map_or_else(|| "inf".to_owned(), |l| l.to_string())
                    };
                    let stored_ae = ds
                        .energy_grids
                        .get(&gid)
                        .map_or(0, |e| e.total_stored_mae() / MAE_PER_AE);
                    let cpus = ds.crafting_cpus.get(&gid).map_or(0, |m| m.cpus.len());
                    let gid_s = gid.0.to_string();
                    let on_s = st.online_nodes.to_string();
                    let tot_s = st.total_nodes.to_string();
                    let ch_s = st.total_channels_used.to_string();
                    let ctrl_s = ctrls.to_string();
                    let ae_s = stored_ae.to_string();
                    let cpu_s = cpus.to_string();
                    out.push(crate::i18n::text_fmt(
                        "ae2.chat.channels_grid",
                        &[&gid_s, &on_s, &tot_s, &ch_s, &max_ch, &ctrl_s, &ae_s, &cpu_s],
                    ));
                }
            }
            if out.is_empty() {
                out.push(crate::i18n::text("ae2.chat.no_active_grids"));
            }
            out
        };
        for line in lines {
            let _ = host.tell(player_uuid, line);
        }
        return Flow::Cancel;
    }

    let summary = {
        let Ok(guard) = universe_lock().read() else {
            return Flow::Cancel;
        };
        let total_buses: usize = guard
            .dimensions
            .values()
            .map(|d| d.cable_buses.len())
            .sum();
        let total_grids: usize = guard
            .dimensions
            .values()
            .map(|d| d.energy_grids.len())
            .sum();
        let tick_s = guard.tick_counter.to_string();
        let dims_s = guard.dimensions.len().to_string();
        let grids_s = total_grids.to_string();
        let buses_s = total_buses.to_string();
        let ch_mode_s = format!("{:?}", guard.server_config.channels.channel_mode);
        let cr_mode_s = format!("{:?}", guard.server_config.world.crystals.crystal_growth_mode);
        crate::i18n::text_fmt(
            "ae2.chat.status",
            &[&tick_s, &dims_s, &grids_s, &buses_s, &ch_mode_s, &cr_mode_s],
        )
    };
    let _ = host.tell(player_uuid, summary);
    Flow::Cancel
}

fn resolve_target_grid_id(
    ds: &Ae2DimensionState,
    pos: Option<BlockPos>,
) -> Option<GridId> {
    if let Some(p) = pos {
        return ds
            .node_positions
            .get(&p)
            .copied()
            .and_then(|nid| ds.grid_graph.node(nid))
            .map(|n| n.grid_id);
    }
    ds.storage_networks
        .iter()
        .find(|(_, n)| !n.drives.is_empty() || !n.chests.is_empty())
        .or_else(|| ds.storage_networks.iter().next())
        .map(|(&gid, _)| gid)
}

pub fn build_terminal_delta_for_player(
    dim: &DimensionId,
    menu_id: &str,
    pos: Option<BlockPos>,
) -> Ae2NetPacket {
    let Ok(guard) = universe_lock().read() else {
        return Ae2NetPacket::TerminalDelta {
            menu_id: menu_id.to_owned(),
            entries: Vec::new(),
            total_bytes_used: 0,
        };
    };
    let Some(ds) = guard.dim(dim) else {
        return Ae2NetPacket::TerminalDelta {
            menu_id: menu_id.to_owned(),
            entries: Vec::new(),
            total_bytes_used: 0,
        };
    };
    let Some(root_gid) = resolve_target_grid_id(ds, pos) else {
        return Ae2NetPacket::TerminalDelta {
            menu_id: menu_id.to_owned(),
            entries: Vec::new(),
            total_bytes_used: 0,
        };
    };

    let linked_grids = guard.linked_storage_grids(dim, root_gid);
    let mut agg_counter = KeyCounter::new();
    let mut total_bytes_used: u64 = 0;
    let mut craftable_keys: Vec<AeKey> = Vec::new();

    for (ldim, lgid) in &linked_grids {
        let Some(lds) = guard.dim(ldim) else {
            continue;
        };
        if let Some(net) = lds.storage_networks.get(lgid) {
            for (k, &v) in net.snapshot_counter().iter() {
                if v > 0 {
                    agg_counter.add(k.clone(), v);
                }
            }
            total_bytes_used = total_bytes_used.saturating_add(
                net.drives
                    .values()
                    .flat_map(|d| d.slots.iter().flatten())
                    .map(|s| match s {
                        crate::domain::storage_cells::CellSlot::Basic(b) => b.used_bytes(),
                        crate::domain::storage_cells::CellSlot::Creative(_) => 0,
                    })
                    .sum::<u64>(),
            );
        }
        for (ppos, prov) in &lds.pattern_providers {
            let on_grid = lds
                .node_positions
                .get(ppos)
                .and_then(|nid| lds.grid_graph.node(*nid))
                .is_some_and(|n| n.grid_id == *lgid && n.active);
            if !on_grid {
                continue;
            }
            for pid in &prov.patterns {
                if let Some(pat) = lds.encoded_patterns.get(pid) {
                    craftable_keys.push(pat.primary_output().0.clone());
                }
            }
        }
    }

    let mut entries: Vec<(AeKey, u128)> = agg_counter
        .iter()
        .map(|(k, &v)| (k.clone(), v))
        .collect();
    let mut seen_keys: std::collections::BTreeSet<AeKey> =
        entries.iter().map(|(k, _)| k.clone()).collect();
    for out_key in craftable_keys {
        if seen_keys.insert(out_key.clone()) {
            entries.push((out_key, 0));
        }
    }

    Ae2NetPacket::TerminalDelta {
        menu_id: menu_id.to_owned(),
        entries,
        total_bytes_used,
    }
}

pub fn on_net_from_client(host: &mut dyn Host, event: &mut NetFromClientEvent<'_>) {
    if event.channel != AE2_SYNC_CHANNEL {
        return;
    }
    let Ok(pkt) = Ae2NetPacket::decode_bytes(event.data) else {
        return;
    };
    let dim = current_dimension(host);
    let actor = PlayerId::from_u128(event.player);

    match pkt {
        Ae2NetPacket::OpenScreenRequest { menu_id, pos } => {
            if let Some(p) = pos {
                set_player_terminal_target(
                    event.player,
                    ActiveTerminalTarget::Grid {
                        dim: dim.clone(),
                        pos: p,
                    },
                );
            }
            let delta = build_terminal_delta_for_player(&dim, &menu_id, pos);
            if let Ok(bytes) = delta.encode_bytes() {
                let _ = host.net_send_to_player(event.player, AE2_SYNC_CHANNEL, &bytes);
            }
        }
        Ae2NetPacket::TerminalAction {
            menu_id,
            action,
            key,
            amount,
        } => {
            let target = get_player_terminal_target(event.player);
            if let Some(ActiveTerminalTarget::PortableCell { slot, ref item_id }) = target {
                let Some(mut pcell_stack) = host.player_equipment(event.player, slot) else {
                    return;
                };
                if pcell_stack.item.as_ref() != item_id.as_str() {
                    return;
                }
                let Some(mut pcell) = portable_cell_from_horizon_stack(&pcell_stack) else {
                    return;
                };
                match action.as_str() {
                    "extract" | "extract_stack" | "extract_quick" | "extract_half" => {
                        if let Some(ref k) = key
                            && k.key_type() == AeKeyType::Item
                        {
                            let req = if action == "extract_half" {
                                (amount / 2).clamp(1, 64)
                            } else {
                                amount.clamp(1, 64)
                            };
                            let got = pcell.extract_with_power(k, req, Actionable::Modulate);
                            if got > 0 {
                                write_portable_cell_to_horizon_stack(&mut pcell_stack, &pcell);
                                let _ = set_player_equipment_stack(
                                    host,
                                    event.player,
                                    slot,
                                    Some(pcell_stack.clone()),
                                );
                                let give = HorizonItemStack::new(ae_key_id_str(k), got as u32);
                                if let Some(leftover) = host.give_stack(event.player, give)
                                    && leftover.count > 0
                                {
                                    let _ = pcell.cell.insert(
                                        k.clone(),
                                        u128::from(leftover.count),
                                        Actionable::Modulate,
                                    );
                                    write_portable_cell_to_horizon_stack(&mut pcell_stack, &pcell);
                                    let _ = set_player_equipment_stack(
                                        host,
                                        event.player,
                                        slot,
                                        Some(pcell_stack.clone()),
                                    );
                                }
                            } else if pcell.stored_mae < pcell.drain_per_op_mae {
                                let _ = host.tell(
                                    event.player,
                                    crate::i18n::text("ae2.chat.portable_no_power"),
                                );
                            }
                        }
                    }
                    "deposit_hand" | "insert" => {
                        let deposit_slot = if slot == EquipmentSlot::MainHand {
                            EquipmentSlot::OffHand
                        } else {
                            EquipmentSlot::MainHand
                        };
                        if let Some(hand_stack) = host.player_equipment(event.player, deposit_slot)
                            && hand_stack.count > 0
                        {
                            let put_id = hand_stack.item.as_ref().to_owned();
                            let put_amt = amount.min(u128::from(hand_stack.count)).max(1);
                            let acc = pcell.insert_with_power(
                                AeKey::item(&put_id),
                                put_amt,
                                Actionable::Modulate,
                            );
                            if acc > 0 {
                                write_portable_cell_to_horizon_stack(&mut pcell_stack, &pcell);
                                let _ = set_player_equipment_stack(
                                    host,
                                    event.player,
                                    slot,
                                    Some(pcell_stack.clone()),
                                );
                                let taken = acc.min(u128::from(hand_stack.count)) as u32;
                                let next_hand = if taken >= hand_stack.count {
                                    None
                                } else {
                                    let mut s = hand_stack.clone();
                                    s.count -= taken;
                                    Some(s)
                                };
                                let _ = set_player_equipment_stack(
                                    host,
                                    event.player,
                                    deposit_slot,
                                    next_hand,
                                );
                            } else if pcell.stored_mae < pcell.drain_per_op_mae {
                                let _ = host.tell(
                                    event.player,
                                    crate::i18n::text("ae2.chat.portable_no_power"),
                                );
                            }
                        } else {
                            let _ = host.tell(
                                event.player,
                                crate::i18n::text("ae2.chat.portable_hold_other"),
                            );
                        }
                    }
                    _ => {}
                }
                let delta = build_portable_cell_delta(&pcell_stack, &menu_id);
                if let Ok(bytes) = delta.encode_bytes() {
                    let _ = host.net_send_to_player(event.player, AE2_SYNC_CHANNEL, &bytes);
                }
                return;
            }

            let (target_dim, target_pos) = match target {
                Some(ActiveTerminalTarget::Grid { dim: d, pos: p }) => (d, Some(p)),
                _ => (dim.clone(), None),
            };

            match action.as_str() {
                "extract" | "extract_stack" | "extract_quick" | "extract_half" => {
                    if let Some(ref k) = key
                        && k.key_type() == AeKeyType::Item
                    {
                        let item_id = ae_key_id_str(k);
                        let req = if action == "extract_half" {
                            (amount / 2).clamp(1, 64)
                        } else {
                            amount.clamp(1, 64)
                        };
                        let (extracted, denied, used_links) = {
                            let Ok(mut guard) = universe_lock().write() else {
                                return;
                            };
                            let cfg_sec = guard.server_config.classic_superset.clone();
                            let Some(root_gid) =
                                guard.dim(&target_dim).and_then(|ds| resolve_target_grid_id(ds, target_pos))
                            else {
                                return;
                            };
                            let sec_ok = guard.dim(&target_dim).is_some_and(|ds| {
                                check_grid_security(
                                    ds,
                                    root_gid,
                                    actor,
                                    SecurityPermission::Extract,
                                    &cfg_sec,
                                )
                            });
                            if !sec_ok {
                                (0u128, true, Vec::new())
                            } else {
                                let linked = guard.linked_storage_grids(&target_dim, root_gid);
                                let mut taken_amt = 0u128;
                                for (ldim, lgid) in &linked {
                                    let want = req.saturating_sub(taken_amt);
                                    if want == 0 {
                                        break;
                                    }
                                    let ds = guard.dim_mut(ldim);
                                    if let Some(net) = ds.storage_networks.get_mut(lgid) {
                                        let got = net.extract_ae(k, want, Actionable::Modulate);
                                        if got > 0 {
                                            taken_amt += got;
                                            ds.sync_storage_to_dimension_blocks();
                                        }
                                    }
                                }
                                if taken_amt > 0 {
                                    guard.dirty = true;
                                }
                                (taken_amt, false, linked)
                            }
                        };
                        if denied {
                            let _ = host.tell(
                                event.player,
                                crate::i18n::text("ae2.chat.security_extract_denied"),
                            );
                        } else if extracted > 0 {
                            let give = HorizonItemStack::new(&item_id, extracted as u32);
                            if let Some(leftover) = host.give_stack(event.player, give)
                                && leftover.count > 0
                                && let Ok(mut guard) = universe_lock().write()
                            {
                                let mut rem = u128::from(leftover.count);
                                for (ldim, lgid) in &used_links {
                                    if rem == 0 {
                                        break;
                                    }
                                    let ds = guard.dim_mut(ldim);
                                    if let Some(net) = ds.storage_networks.get_mut(lgid) {
                                        let put =
                                            net.insert_ae(k.clone(), rem, Actionable::Modulate);
                                        rem -= put;
                                        ds.sync_storage_to_dimension_blocks();
                                    }
                                }
                            }
                        }
                    }
                }
                "deposit_hand" | "insert" => {
                    if let Some(hand_stack) = host.player_equipment(event.player, EquipmentSlot::MainHand)
                        && hand_stack.count > 0
                    {
                        let item_id = hand_stack.item.as_ref().to_owned();
                        let put_amt = amount.min(u128::from(hand_stack.count)).max(1);
                        let (accepted, denied) = {
                            let Ok(mut guard) = universe_lock().write() else {
                                return;
                            };
                            let cfg_sec = guard.server_config.classic_superset.clone();
                            let Some(root_gid) =
                                guard.dim(&target_dim).and_then(|ds| resolve_target_grid_id(ds, target_pos))
                            else {
                                return;
                            };
                            let sec_ok = guard.dim(&target_dim).is_some_and(|ds| {
                                check_grid_security(
                                    ds,
                                    root_gid,
                                    actor,
                                    SecurityPermission::Inject,
                                    &cfg_sec,
                                )
                            });
                            if !sec_ok {
                                (0u128, true)
                            } else {
                                let linked = guard.linked_storage_grids(&target_dim, root_gid);
                                let mut acc = 0u128;
                                for (ldim, lgid) in &linked {
                                    let want = put_amt.saturating_sub(acc);
                                    if want == 0 {
                                        break;
                                    }
                                    let ds = guard.dim_mut(ldim);
                                    if let Some(net) = ds.storage_networks.get_mut(lgid) {
                                        let put = net.insert_ae(
                                            AeKey::item(&item_id),
                                            want,
                                            Actionable::Modulate,
                                        );
                                        if put > 0 {
                                            acc += put;
                                            ds.sync_storage_to_dimension_blocks();
                                        }
                                    }
                                }
                                if acc > 0 {
                                    guard.dirty = true;
                                }
                                (acc, false)
                            }
                        };
                        if denied {
                            let _ = host.tell(
                                event.player,
                                crate::i18n::text("ae2.chat.security_deposit_denied"),
                            );
                        } else if accepted > 0 {
                            let taken = accepted.min(u128::from(hand_stack.count)) as u32;
                            let next_stack = if taken >= hand_stack.count {
                                None
                            } else {
                                let mut s = hand_stack.clone();
                                s.count -= taken;
                                Some(s)
                            };
                            let _ = set_player_equipment_stack(
                                host,
                                event.player,
                                EquipmentSlot::MainHand,
                                next_stack,
                            );
                        }
                    }
                }
                "encode_pattern" => {
                    if host.take_items("ae2:blank_pattern", 1) == 0 {
                        let _ = host.tell(
                            event.player,
                            crate::i18n::text("ae2.chat.pattern_need_blank"),
                        );
                    } else {
                        let out_id = key
                            .as_ref()
                            .map(|k| ae_key_id_str(k).to_owned())
                            .unwrap_or_else(|| "minecraft:stick".to_owned());
                        let enc_json_opt = {
                            let Ok(mut guard) = universe_lock().write() else {
                                return;
                            };
                            let next_pid = {
                                let ds = guard.dim(&target_dim);
                                ds.map_or(1, |d| {
                                    d.encoded_patterns
                                        .keys()
                                        .map(|p| p.0)
                                        .max()
                                        .unwrap_or(0)
                                        .saturating_add(1)
                                        .max(1)
                                })
                            };
                            let (kind, inputs, outputs, item_id_str) =
                                if let Some(ins_rec) = guard
                                    .recipes
                                    .inscriber
                                    .iter()
                                    .find(|r| r.output.as_str() == out_id)
                                    .cloned()
                                {
                                    let mut inp = Vec::new();
                                    if let Some(top) = ins_rec.top {
                                        inp.push(PatternSlotSpec::exact(
                                            AeKey::item(top.as_str()),
                                            1,
                                        ));
                                    }
                                    inp.push(PatternSlotSpec::exact(
                                        AeKey::item(ins_rec.middle.as_str()),
                                        1,
                                    ));
                                    if let Some(bot) = ins_rec.bottom {
                                        inp.push(PatternSlotSpec::exact(
                                            AeKey::item(bot.as_str()),
                                            1,
                                        ));
                                    }
                                    (
                                        PatternKind::Processing,
                                        inp,
                                        vec![(
                                            AeKey::item(ins_rec.output.as_str()),
                                            u128::from(ins_rec.output_count.max(1)),
                                        )],
                                        "ae2:processing_pattern",
                                    )
                                } else if let Some(chg_rec) = guard
                                    .recipes
                                    .charger
                                    .iter()
                                    .find(|r| r.result.as_str() == out_id)
                                    .cloned()
                                {
                                    (
                                        PatternKind::Processing,
                                        vec![PatternSlotSpec::exact(
                                            AeKey::item(chg_rec.ingredient.as_str()),
                                            1,
                                        )],
                                        vec![(AeKey::item(chg_rec.result.as_str()), 1)],
                                        "ae2:processing_pattern",
                                    )
                                } else if out_id == "minecraft:stick" {
                                    (
                                        PatternKind::Crafting {
                                            grid_3x3: Default::default(),
                                            allow_substitutes: false,
                                            allow_fluid_substitutes: false,
                                        },
                                        vec![PatternSlotSpec::exact(
                                            AeKey::item("minecraft:oak_planks"),
                                            2,
                                        )],
                                        vec![(AeKey::item("minecraft:stick"), 4)],
                                        "ae2:crafting_pattern",
                                    )
                                } else {
                                    (
                                        PatternKind::Crafting {
                                            grid_3x3: Default::default(),
                                            allow_substitutes: false,
                                            allow_fluid_substitutes: false,
                                        },
                                        vec![PatternSlotSpec::exact(
                                            AeKey::item("minecraft:iron_ingot"),
                                            1,
                                        )],
                                        vec![(AeKey::item(&out_id), 1)],
                                        "ae2:crafting_pattern",
                                    )
                                };
                            let pat = EncodedPattern {
                                id: PatternId(next_pid),
                                recipe_id: Identifier::parse(&out_id)
                                    .unwrap_or_else(|_| Identifier::unchecked("minecraft:stick")),
                                kind,
                                inputs,
                                outputs,
                                allow_substitutes: false,
                            };
                            let json = serde_json::to_string(&pat).ok();
                            guard
                                .dim_mut(&target_dim)
                                .encoded_patterns
                                .insert(pat.id, pat);
                            guard.dirty = true;
                            json.map(|j| (item_id_str, j))
                        };
                        if let Some((pat_item_id, pat_json)) = enc_json_opt {
                            let mut hpat = HorizonItemStack::new(pat_item_id, 1);
                            let mut map = Compound::new();
                            map.insert(
                                "ae2_encoded_pattern".into(),
                                Tag::String(pat_json.as_str().into()),
                            );
                            hpat.data_mut()
                                .set_other("minecraft:custom_data", Some(Tag::Compound(map)));
                            hpat.tidy();
                            if let Some(rem) = host.give_stack(event.player, hpat)
                                && rem.count > 0
                            {
                                let _ = spawn_horizon_item(
                                    host,
                                    dim.0.as_str(),
                                    Vec3::new(0.5, 64.5, 0.5),
                                    &rem,
                                );
                            }
                            let out_name = crate::i18n::item_or_block_name(&out_id);
                            let _ = host.tell(
                                event.player,
                                crate::i18n::text_fmt("ae2.chat.pattern_encoded", &[&out_name]),
                            );
                        }
                    }
                }
                _ => {}
            }
            let delta = build_terminal_delta_for_player(&target_dim, &menu_id, target_pos);
            if let Ok(bytes) = delta.encode_bytes() {
                let _ = host.net_send_to_player(event.player, AE2_SYNC_CHANNEL, &bytes);
            }
        }
        Ae2NetPacket::CraftOrderRequest {
            target_key,
            amount,
            auto_start,
        } => {
            let (target_dim, target_pos) = match get_player_terminal_target(event.player) {
                Some(ActiveTerminalTarget::Grid { dim: d, pos: p }) => (d, Some(p)),
                _ => (dim.clone(), None),
            };
            let (msg, refresh_delta) = {
                let Ok(mut guard) = universe_lock().write() else {
                    return;
                };
                let cfg_sec = guard.server_config.classic_superset.clone();
                let target_gid = guard
                    .dim(&target_dim)
                    .and_then(|ds| resolve_target_grid_id(ds, target_pos));
                let key_label = crate::i18n::item_or_block_name(ae_key_id_str(&target_key));
                let amt_s = amount.to_string();
                if let Some(gid) = target_gid {
                    let sec_ok = guard.dim(&target_dim).is_some_and(|ds| {
                        check_grid_security(
                            ds,
                            gid,
                            actor,
                            SecurityPermission::Craft,
                            &cfg_sec,
                        )
                    });
                    if !sec_ok {
                        (crate::i18n::text("ae2.chat.security_craft_denied"), false)
                    } else {
                        let linked = guard.linked_storage_grids(&target_dim, gid);
                        let mut grid_patterns: Vec<EncodedPattern> = Vec::new();
                        let mut seen_pids = std::collections::BTreeSet::new();
                        let mut stock = KeyCounter::new();
                        for (ldim, lgid) in &linked {
                            if let Some(lds) = guard.dim(ldim) {
                                if let Some(net) = lds.storage_networks.get(lgid) {
                                    for (k, &v) in net.snapshot_counter().iter() {
                                        if v > 0 {
                                            stock.add(k.clone(), v);
                                        }
                                    }
                                }
                                for (ppos, prov) in &lds.pattern_providers {
                                    let same_grid = lds
                                        .node_positions
                                        .get(ppos)
                                        .and_then(|nid| lds.grid_graph.node(*nid))
                                        .is_some_and(|n| n.grid_id == *lgid && n.active);
                                    if same_grid {
                                        for &pid in &prov.patterns {
                                            if seen_pids.insert(pid)
                                                && let Some(pat) = lds.encoded_patterns.get(&pid)
                                            {
                                                grid_patterns.push(pat.clone());
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if grid_patterns.is_empty()
                            && let Some(ds) = guard.dim(&target_dim)
                        {
                            grid_patterns.extend(ds.encoded_patterns.values().cloned());
                        }
                        let plan =
                            calculate_crafting_plan(&target_key, amount, &stock, &grid_patterns);
                        if !plan.missing_ingredients.is_empty() {
                            let miss_s = plan.missing_ingredients.len().to_string();
                            (
                                crate::i18n::text_fmt(
                                    "ae2.chat.craft_missing",
                                    &[&miss_s, &key_label, &amt_s],
                                ),
                                false,
                            )
                        } else if auto_start {
                            let ds = guard.dim_mut(&target_dim);
                            let submit_res = {
                                let mut net =
                                    ds.storage_networks.remove(&gid).unwrap_or_default();
                                let mgr = ds.crafting_cpus.entry(gid).or_default();
                                let res = mgr.submit_job(&plan, &mut net);
                                ds.storage_networks.insert(gid, net);
                                res
                            };
                            match submit_res {
                                Ok((cpu_id, job_id)) => {
                                    ds.sync_storage_to_dimension_blocks();
                                    guard.dirty = true;
                                    let job_s = job_id.to_string();
                                    let cpu_s = cpu_id.to_string();
                                    (
                                        crate::i18n::text_fmt(
                                            "ae2.chat.craft_started",
                                            &[&job_s, &cpu_s, &key_label, &amt_s],
                                        ),
                                        true,
                                    )
                                }
                                Err(reason) => (
                                    crate::i18n::text_fmt(
                                        "ae2.chat.craft_cannot_start",
                                        &[&key_label, &amt_s, &reason],
                                    ),
                                    false,
                                ),
                            }
                        } else {
                            let steps_s = plan.steps.len().to_string();
                            let bytes_s = plan.bytes_required.to_string();
                            (
                                crate::i18n::text_fmt(
                                    "ae2.chat.craft_planned",
                                    &[&key_label, &amt_s, &steps_s, &bytes_s],
                                ),
                                false,
                            )
                        }
                    }
                } else {
                    (
                        crate::i18n::text_fmt("ae2.chat.craft_no_network", &[&key_label]),
                        false,
                    )
                }
            };
            let _ = host.tell(event.player, msg);
            if refresh_delta {
                let delta =
                    build_terminal_delta_for_player(&target_dim, "ae2:terminal", target_pos);
                if let Ok(bytes) = delta.encode_bytes() {
                    let _ = host.net_send_to_player(event.player, AE2_SYNC_CHANNEL, &bytes);
                }
            }
        }
        Ae2NetPacket::MachineConfigUpdate { pos, key, value } => {
            {
                let Ok(mut guard) = universe_lock().write() else {
                    return;
                };
                let ds = guard.dim_mut(&dim);
                match key.as_str() {
                    "auto_export" => {
                        ds.inscribers.entry(pos).or_default().auto_export = value == "true";
                        guard.dirty = true;
                    }
                    "separate_sides" => {
                        ds.inscribers.entry(pos).or_default().separate_sides = value == "true";
                        guard.dirty = true;
                    }
                    "condenser_mode" => {
                        let cond = ds.condensers.entry(pos).or_default();
                        cond.mode = match value.as_str() {
                            "matter_balls" => CondenserMode::MatterBalls,
                            "singularity" => CondenserMode::Singularity,
                            _ => CondenserMode::Trash,
                        };
                        guard.dirty = true;
                    }
                    "io_direction" => {
                        let io = ds.io_ports.entry(pos).or_default();
                        io.direction = match value.as_str() {
                            "network_to_cell" => IoPortDirection::NetworkToCell,
                            _ => IoPortDirection::CellToNetwork,
                        };
                        guard.dirty = true;
                    }
                    "io_op_mode" => {
                        let io = ds.io_ports.entry(pos).or_default();
                        io.operation_mode = match value.as_str() {
                            "work" => IoPortOperationMode::Work,
                            "full" => IoPortOperationMode::Full,
                            _ => IoPortOperationMode::Empty,
                        };
                        guard.dirty = true;
                    }
                    "overlay_visible" => {
                        ds.spatial_anchors
                            .entry(pos)
                            .or_insert_with(|| SpatialAnchorState::new("ae2"))
                            .overlay_visible = value == "true";
                        guard.dirty = true;
                    }
                    _ => {}
                }
            }
            host.block_entity_sync(pos_to_arr(pos));
        }
        _ => {}
    }
}

pub fn on_net_from_server(_host: &mut dyn Host, event: &mut NetFromServerEvent<'_>) {
    if event.channel != AE2_SYNC_CHANNEL {
        return;
    }
    let Ok(pkt) = Ae2NetPacket::decode_bytes(event.data) else {
        return;
    };
    match pkt {
        Ae2NetPacket::ConfigSync { channel_mode } => {
            if let Ok(mut guard) = universe_lock().try_write() {
                guard.server_config.channels.channel_mode = channel_mode;
            }
        }
        Ae2NetPacket::TerminalDelta {
            menu_id,
            entries,
            total_bytes_used: _,
        } => {
            let active_cpu_jobs: u32 = universe_lock()
                .try_read()
                .ok()
                .map_or(0, |guard| {
                    guard
                        .dimensions
                        .values()
                        .flat_map(|d| d.crafting_cpus.values())
                        .flat_map(|m| m.cpus.iter())
                        .filter(|c| !c.is_idle())
                        .count() as u32
                });
            crate::screen_renderer::apply_terminal_delta(&menu_id, entries, active_cpu_jobs);
        }
        Ae2NetPacket::IncrementalTerminalDelta { menu_id, delta } => {
            crate::screen_renderer::apply_incremental_delta(&menu_id, delta);
        }
        _ => {}
    }
}
