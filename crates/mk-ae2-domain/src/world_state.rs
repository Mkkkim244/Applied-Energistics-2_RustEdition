//! Dimension-scoped `Ae2DimensionState` and global `Ae2UniverseState` (`world_state.rs`),
//! coordinating `GridGraph`, incremental channel solving, energy groups, machines, crafting
//! CPUs, Spatial IO, Quantum Bridges, JSON persistence, and global `universe_lock()`.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{OnceLock, RwLock};

use super::acl::automation::{IndexedStoragePort, PatternCraftable};
use super::acl::engine::{BlockPos, ChunkPos, DimensionId, Identifier};
use super::acl::materials::TagRegistry;
use super::build_default_ae2_tag_registry;
use super::buses_planes::MeInterfaceState;
use super::cable_bus::{CableBusState, CablePartKind};
use super::channels::{ChannelScratch, solve_grid_channels};
use super::classic_superset::{GrindstoneState, SecurityStationState};
use super::contracts::{
    AEColor, Ae2Effect, Ae2ServerConfig, ChannelMode, Facing, RedstoneSignalState,
};
use super::crafting_cpu::{
    CpuBlockKind, CraftingCpuCluster, CraftingCpuManager, ExecutingJobStatus,
    MolecularAssemblerState, PatternProviderState, validate_crafting_cpu_cuboid,
};
use super::energy_grid::{
    CrystalResonanceGeneratorState, EnergyCellState, EnergyCellTier, EnergyGrid,
    VibrationChamberState,
};
use super::grid_graph::{GridEdgeKind, GridFlags, GridGraph, GridId, GridNodeId, GridNodeKind};
use super::machines_world::{
    Ae2RecipeRegistry, ChargerState, GrowthAcceleratorState, InscriberState,
};
use super::p2p_qnb::{P2pNetworkRouter, QuantumBridgeEndpoint, QuantumBridgeRegistry};
use super::pattern_encoder::{EncodedPattern, PatternId};
use super::sleep_scheduler::SleepableTickQueue;
use super::spatial_io::{
    SpatialAnchorState, SpatialPlotId, SpatialPlotManager, SpatialStorageBackendKind,
};
use super::storage_cells::{
    IoPortState, MatterCondenserState, MeChestState, MeDriveState, MeStorageNetwork,
};
use super::tools_wireless::WirelessAccessPointState;

/// Complete per-dimension AE2 world state serialized cleanly via array-paired BTreeMaps.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ae2DimensionState {
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub cable_buses: BTreeMap<BlockPos, CableBusState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub energy_grids: BTreeMap<GridId, EnergyGrid>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub storage_networks: BTreeMap<GridId, MeStorageNetwork>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub drives: BTreeMap<BlockPos, MeDriveState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub me_chests: BTreeMap<BlockPos, MeChestState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub condensers: BTreeMap<BlockPos, MatterCondenserState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub io_ports: BTreeMap<BlockPos, IoPortState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub interfaces: BTreeMap<BlockPos, MeInterfaceState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub spatial_io_ports: BTreeMap<BlockPos, Option<SpatialPlotId>>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub crafting_blocks: BTreeMap<BlockPos, CpuBlockKind>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub energy_cells: BTreeMap<BlockPos, EnergyCellState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub vibration_chambers: BTreeMap<BlockPos, VibrationChamberState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub resonance_generators: BTreeMap<BlockPos, CrystalResonanceGeneratorState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub inscribers: BTreeMap<BlockPos, InscriberState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub chargers: BTreeMap<BlockPos, ChargerState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub growth_accelerators: BTreeMap<BlockPos, GrowthAcceleratorState>,
    #[serde(default)]
    pub controllers: BTreeSet<BlockPos>,
    #[serde(default)]
    pub quantum_rings: BTreeSet<BlockPos>,
    #[serde(default)]
    pub quantum_links: BTreeSet<BlockPos>,
    #[serde(default)]
    pub spatial_pylons: BTreeSet<BlockPos>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub spatial_anchors: BTreeMap<BlockPos, SpatialAnchorState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub pattern_providers: BTreeMap<BlockPos, PatternProviderState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub molecular_assemblers: BTreeMap<BlockPos, MolecularAssemblerState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub crafting_cpus: BTreeMap<GridId, CraftingCpuManager>,
    #[serde(default)]
    pub p2p_router: P2pNetworkRouter,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub wireless_aps: BTreeMap<BlockPos, WirelessAccessPointState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub grindstones: BTreeMap<BlockPos, GrindstoneState>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub security_stations: BTreeMap<BlockPos, SecurityStationState>,
    #[serde(default)]
    pub meteorite_centers: Vec<BlockPos>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub generated_meteorite_chunks: BTreeMap<(i32, i32), bool>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub level_emitter_signals: BTreeMap<BlockPos, u8>,
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub encoded_patterns: BTreeMap<PatternId, EncodedPattern>,

    /// Ephemeral derived grid topology reconstructed cleanly after deserialization.
    #[serde(skip)]
    pub grid_graph: GridGraph,
    #[serde(skip)]
    pub node_positions: BTreeMap<BlockPos, GridNodeId>,
    #[serde(skip)]
    pub sleep_queue: SleepableTickQueue,
    #[serde(skip)]
    channel_scratch: ChannelScratch,
}

impl Ae2DimensionState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or updates a multipart `ae2:cable_bus`, synchronizes its 6 orthogonal neighbors
    /// inside `grid_graph`, solves dirty grid channels, and updates `used_channels` / `powered`.
    pub fn place_or_update_cable_bus(
        &mut self,
        dim: &DimensionId,
        pos: BlockPos,
        bus: CableBusState,
        channel_mode: ChannelMode,
    ) -> GridNodeId {
        self.cable_buses.insert(pos, bus.clone());

        let (kind, color) = if let Some(core) = &bus.core {
            let dense = core.cable_type.is_dense();
            let smart = core.cable_type.is_smart();
            (GridNodeKind::Cable { dense, smart }, core.color)
        } else {
            let has_fiber = bus
                .parts
                .iter()
                .flatten()
                .any(CablePartKind::is_power_bridge);
            let k = if has_fiber {
                GridNodeKind::QuartzFiber
            } else {
                GridNodeKind::Part {
                    part_id: Identifier::unchecked("ae2:cable_bus"),
                    host_face: Facing::North,
                }
            };
            (k, AEColor::Transparent)
        };
        let idle = 500
            * (bus
                .parts
                .iter()
                .flatten()
                .filter(|p| p.requires_channel())
                .count() as u64);

        let mut flags = GridFlags::NONE;
        if let GridNodeKind::Cable { dense: true, .. } = &kind {
            flags.insert(GridFlags::DENSE_CAPACITY | GridFlags::PREFERRED);
        }
        if bus.parts.iter().flatten().any(CablePartKind::requires_channel) {
            flags.insert(GridFlags::REQUIRE_CHANNEL);
        }

        let nid = self
            .grid_graph
            .add_node(dim.clone(), pos, None, kind, flags, color, idle);
        self.node_positions.insert(pos, nid);

        // Connect adjacent buses & blocks along compatible faces
        for face in Facing::ALL {
            let nb_pos = face.offset_pos(pos);
            let Some(&nb_id) = self.node_positions.get(&nb_pos) else {
                continue;
            };
            if let Some(nb_bus) = self.cable_buses.get(&nb_pos) {
                match bus.connection_to_neighbor(face, nb_bus) {
                    Some(GridEdgeKind::Full) => {
                        self.grid_graph.connect(nid, nb_id);
                    }
                    Some(GridEdgeKind::PowerOnly) => {
                        self.grid_graph.connect_power_only(nid, nb_id);
                    }
                    None => {}
                }
            } else {
                let opp_part = &bus.parts[face.bit_index() as usize];
                if opp_part
                    .as_ref()
                    .is_some_and(CablePartKind::is_power_bridge)
                {
                    self.grid_graph.connect_power_only(nid, nb_id);
                } else {
                    self.grid_graph.connect(nid, nb_id);
                }
            }
        }

        // Update connected faces mask on core cable
        let mut mask_updates = [false; 6];
        for face in Facing::ALL {
            let nb_pos = face.offset_pos(pos);
            let has_nb = if let Some(nb_bus) = self.cable_buses.get(&nb_pos) {
                bus.connection_to_neighbor(face, nb_bus).is_some()
            } else if self.node_positions.contains_key(&nb_pos) {
                let part = &bus.parts[face.bit_index() as usize];
                !part
                    .as_ref()
                    .is_some_and(|p| matches!(p, CablePartKind::CableAnchor))
            } else {
                false
            };
            mask_updates[face.bit_index() as usize] = has_nb;
        }
        if let Some(placed_bus) = self.cable_buses.get_mut(&pos)
            && let Some(core) = placed_bus.core.as_mut()
        {
            for face in Facing::ALL {
                core.set_connected(face, mask_updates[face.bit_index() as usize]);
            }
        }

        // Refresh neighbor connection masks toward `pos`
        for face in Facing::ALL {
            let nb_pos = face.offset_pos(pos);
            let opp = face.opposite();
            if let Some(nb_bus) = self.cable_buses.get_mut(&nb_pos) {
                let linked = nb_bus.connection_to_neighbor(opp, &bus).is_some();
                if let Some(core) = nb_bus.core.as_mut() {
                    core.set_connected(opp, linked);
                }
            }
        }

        self.solve_all_dirty_grids(channel_mode);
        nid
    }

    /// Registers a non-CableBus AE2 block (Controller, Drive, Inscriber, Charger, Interface, etc.)
    /// into `grid_graph` and connects orthogonal full-block neighbors.
    #[allow(clippy::too_many_arguments)]
    pub fn register_machine_node(
        &mut self,
        dim: &DimensionId,
        pos: BlockPos,
        kind: GridNodeKind,
        flags: GridFlags,
        idle_power_mae: u64,
        channel_mode: ChannelMode,
    ) -> GridNodeId {
        if kind.is_controller() {
            self.controllers.insert(pos);
        }
        let nid = self.grid_graph.add_node(
            dim.clone(),
            pos,
            None,
            kind,
            flags,
            AEColor::Transparent,
            idle_power_mae,
        );
        self.node_positions.insert(pos, nid);

        for face in Facing::ALL {
            let nb_pos = face.offset_pos(pos);
            if let Some(&nb_id) = self.node_positions.get(&nb_pos) {
                self.grid_graph.connect(nid, nb_id);
                if let Some(nb_bus) = self.cable_buses.get_mut(&nb_pos)
                    && let Some(core) = nb_bus.core.as_mut()
                {
                    core.set_connected(face.opposite(), true);
                }
            }
        }

        self.solve_all_dirty_grids(channel_mode);
        nid
    }

    /// Removes any AE2 block/node at `pos`, detaching edges locally and refreshing neighboring buses.
    pub fn remove_block_node(&mut self, pos: BlockPos, channel_mode: ChannelMode) {
        self.cable_buses.remove(&pos);
        self.drives.remove(&pos);
        self.me_chests.remove(&pos);
        self.condensers.remove(&pos);
        self.io_ports.remove(&pos);
        self.interfaces.remove(&pos);
        self.spatial_io_ports.remove(&pos);
        self.crafting_blocks.remove(&pos);
        self.energy_cells.remove(&pos);
        self.vibration_chambers.remove(&pos);
        self.resonance_generators.remove(&pos);
        self.inscribers.remove(&pos);
        self.chargers.remove(&pos);
        self.growth_accelerators.remove(&pos);
        self.controllers.remove(&pos);
        self.quantum_rings.remove(&pos);
        self.quantum_links.remove(&pos);
        self.spatial_pylons.remove(&pos);
        self.spatial_anchors.remove(&pos);
        self.pattern_providers.remove(&pos);
        self.molecular_assemblers.remove(&pos);
        self.wireless_aps.remove(&pos);
        self.grindstones.remove(&pos);
        self.security_stations.remove(&pos);
        self.level_emitter_signals.remove(&pos);

        if let Some(nid) = self.node_positions.remove(&pos) {
            if let Some(node) = self.grid_graph.node(nid) {
                let gid = node.grid_id;
                if let Some(energy) = self.energy_grids.get_mut(&gid) {
                    energy.cells.remove(&nid);
                    energy.vibration_chambers.remove(&nid);
                    energy.resonance_generators.remove(&nid);
                    energy.acceptors.remove(&nid);
                }
                if let Some(net) = self.storage_networks.get_mut(&gid) {
                    net.drives.remove(&nid);
                    net.chests.remove(&nid);
                }
            }
            self.grid_graph.remove_node(nid);
        }

        for face in Facing::ALL {
            let nb_pos = face.offset_pos(pos);
            if let Some(nb_bus) = self.cable_buses.get_mut(&nb_pos)
                && let Some(core) = nb_bus.core.as_mut()
            {
                core.set_connected(face.opposite(), false);
            }
        }

        self.solve_all_dirty_grids(channel_mode);
    }

    /// Mirrors live cell inventory changes in `storage_networks` back onto `drives` and `me_chests`.
    pub fn sync_storage_to_dimension_blocks(&mut self) {
        for (&pos, &nid) in &self.node_positions {
            let Some(node) = self.grid_graph.node(nid) else {
                continue;
            };
            let Some(net) = self.storage_networks.get(&node.grid_id) else {
                continue;
            };
            if self.drives.contains_key(&pos)
                && let Some(live_drive) = net.drives.get(&nid)
            {
                self.drives.insert(pos, live_drive.clone());
            }
            if self.me_chests.contains_key(&pos)
                && let Some(live_chest) = net.chests.get(&nid)
            {
                self.me_chests.insert(pos, live_chest.clone());
            }
        }
    }

    /// Resolves channel allocations for all dirty/connected grids and syncs visual `used_channels`,
    /// per-grid `EnergyGrid` components, `MeStorageNetwork` drives/chests, and formed Crafting CPUs.
    pub fn solve_all_dirty_grids(&mut self, channel_mode: ChannelMode) {
        let grid_ids = self.grid_graph.grid_ids();
        let active_grids: BTreeSet<GridId> = grid_ids.iter().copied().collect();
        self.energy_grids.retain(|gid, _| active_grids.contains(gid));
        self.storage_networks
            .retain(|gid, _| active_grids.contains(gid));

        // Sync placed energy cells, vibration chambers, and resonance generators into each grid
        for (&pos, cell) in &self.energy_cells {
            if let Some(&nid) = self.node_positions.get(&pos)
                && let Some(node) = self.grid_graph.node(nid)
            {
                self.energy_grids
                    .entry(node.grid_id)
                    .or_default()
                    .cells
                    .entry(nid)
                    .or_insert_with(|| cell.clone());
            }
        }
        for (&pos, vc) in &self.vibration_chambers {
            if let Some(&nid) = self.node_positions.get(&pos)
                && let Some(node) = self.grid_graph.node(nid)
            {
                self.energy_grids
                    .entry(node.grid_id)
                    .or_default()
                    .vibration_chambers
                    .entry(nid)
                    .or_insert_with(|| vc.clone());
            }
        }
        for (&pos, rg) in &self.resonance_generators {
            if let Some(&nid) = self.node_positions.get(&pos)
                && let Some(node) = self.grid_graph.node(nid)
            {
                self.energy_grids
                    .entry(node.grid_id)
                    .or_default()
                    .resonance_generators
                    .entry(nid)
                    .or_insert(*rg);
            }
        }
        for (&gid, energy) in &mut self.energy_grids {
            energy
                .cells
                .retain(|nid, _| !self.grid_graph.node(*nid).is_some_and(|n| n.grid_id != gid));
            energy
                .vibration_chambers
                .retain(|nid, _| !self.grid_graph.node(*nid).is_some_and(|n| n.grid_id != gid));
            energy
                .resonance_generators
                .retain(|nid, _| !self.grid_graph.node(*nid).is_some_and(|n| n.grid_id != gid));
        }

        let p2p_links = self.p2p_router.active_me_links();

        for gid in &grid_ids {
            let gid = *gid;
            let ctrl_count = self.grid_graph.grid_controllers(gid).len() as u32;
            let energy = self.energy_grids.entry(gid).or_default();
            energy.controller_count = ctrl_count;
            let powered = energy.powered
                || energy.has_creative_cell()
                || energy.total_stored_mae() > 0
                || !energy.resonance_generators.is_empty()
                || ctrl_count > 0;
            if self.grid_graph.is_dirty_channels(gid) {
                let mut scratch = std::mem::take(&mut self.channel_scratch);
                let result = solve_grid_channels(
                    &mut self.grid_graph,
                    gid,
                    channel_mode,
                    powered,
                    &p2p_links,
                    &mut scratch,
                );
                self.channel_scratch = scratch;

                for (nid, used) in result.used_channels_by_node {
                    if let Some(node) = self.grid_graph.node(nid)
                        && let Some(bus) = self.cable_buses.get_mut(&node.pos)
                        && let Some(core) = bus.core.as_mut()
                    {
                        core.used_channels = used;
                        core.powered = powered;
                    }
                }
            }
        }

        let mut active_drives_by_grid: BTreeMap<GridId, BTreeSet<GridNodeId>> = BTreeMap::new();
        for (&pos, drive) in &self.drives {
            if let Some(&nid) = self.node_positions.get(&pos)
                && let Some(node) = self.grid_graph.node(nid)
            {
                let mut synced = drive.clone();
                synced.powered = node.active;
                let gid = node.grid_id;
                active_drives_by_grid.entry(gid).or_default().insert(nid);
                self.storage_networks
                    .entry(gid)
                    .or_default()
                    .drives
                    .insert(nid, synced);
            }
        }
        let mut active_chests_by_grid: BTreeMap<GridId, BTreeSet<GridNodeId>> = BTreeMap::new();
        for (&pos, chest) in &self.me_chests {
            if let Some(&nid) = self.node_positions.get(&pos)
                && let Some(node) = self.grid_graph.node(nid)
            {
                let mut synced = chest.clone();
                synced.powered = node.active;
                let gid = node.grid_id;
                active_chests_by_grid.entry(gid).or_default().insert(nid);
                self.storage_networks
                    .entry(gid)
                    .or_default()
                    .chests
                    .insert(nid, synced);
            }
        }
        for (gid, net) in &mut self.storage_networks {
            if let Some(live) = active_drives_by_grid.get(gid) {
                net.drives.retain(|nid, _| live.contains(nid));
            } else {
                net.drives.clear();
            }
            if let Some(live) = active_chests_by_grid.get(gid) {
                net.chests.retain(|nid, _| live.contains(nid));
            } else {
                net.chests.clear();
            }
        }

        // Reconcile formed solid-cuboid Crafting CPU clusters per grid from placed `crafting_blocks`
        if !self.crafting_blocks.is_empty() {
            for gid in grid_ids {
                let mut grid_crafting: BTreeMap<BlockPos, CpuBlockKind> = BTreeMap::new();
                for (&pos, &kind) in &self.crafting_blocks {
                    if self
                        .node_positions
                        .get(&pos)
                        .and_then(|nid| self.grid_graph.node(*nid))
                        .is_some_and(|n| n.grid_id == gid)
                    {
                        grid_crafting.insert(pos, kind);
                    }
                }
                if grid_crafting.is_empty() {
                    continue;
                }
                let mut visited: BTreeSet<BlockPos> = BTreeSet::new();
                let mut valid_specs = Vec::new();
                for (&start_pos, _) in &grid_crafting {
                    if !visited.insert(start_pos) {
                        continue;
                    }
                    let mut comp: BTreeMap<BlockPos, CpuBlockKind> = BTreeMap::new();
                    let mut queue = VecDeque::new();
                    queue.push_back(start_pos);
                    while let Some(cur) = queue.pop_front() {
                        if let Some(&k) = grid_crafting.get(&cur) {
                            comp.insert(cur, k);
                            for face in Facing::ALL {
                                let nb = face.offset_pos(cur);
                                if grid_crafting.contains_key(&nb) && visited.insert(nb) {
                                    queue.push_back(nb);
                                }
                            }
                        }
                    }
                    if let Ok(specs) = validate_crafting_cpu_cuboid(&comp) {
                        valid_specs.push(specs);
                    }
                }
                valid_specs.sort_by_key(|s| (s.bounds_min.x, s.bounds_min.y, s.bounds_min.z));
                let mgr = self.crafting_cpus.entry(gid).or_default();
                let mut existing = std::mem::take(&mut mgr.cpus);
                let mut rebuilt = Vec::with_capacity(valid_specs.len());
                for (idx, specs) in valid_specs.into_iter().enumerate() {
                    let mut cluster = CraftingCpuCluster::new((idx + 1) as u32, specs.clone());
                    if let Some(pos) = existing.iter().position(|old| {
                        old.specs.bounds_min == specs.bounds_min
                            && old.specs.bounds_max == specs.bounds_max
                    }) {
                        let old = existing.swap_remove(pos);
                        cluster.busy_job = old.busy_job;
                        cluster.custom_name = old.custom_name;
                    }
                    rebuilt.push(cluster);
                }
                mgr.cpus = rebuilt;
            }
        }
    }

    /// Reconstructs `grid_graph` and `node_positions` cleanly after loading saved JSON state.
    pub fn rebuild_topology_from_state(
        &mut self,
        dim: &DimensionId,
        channel_mode: ChannelMode,
    ) {
        let mut old_grids_by_gid = std::mem::take(&mut self.energy_grids);
        let mut pos_to_old_gid: BTreeMap<BlockPos, GridId> = BTreeMap::new();
        for (&pos, &nid) in &self.node_positions {
            if let Some(node) = self.grid_graph.node(nid) {
                pos_to_old_gid.insert(pos, node.grid_id);
            }
        }

        self.grid_graph = GridGraph::new();
        self.node_positions.clear();

        let buses: Vec<(BlockPos, CableBusState)> = self
            .cable_buses
            .iter()
            .map(|(p, b)| (*p, b.clone()))
            .collect();
        for (pos, bus) in buses {
            self.place_or_update_cable_bus(dim, pos, bus, channel_mode);
        }
        let ctrls: Vec<BlockPos> = self.controllers.iter().copied().collect();
        for pos in ctrls {
            self.register_machine_node(
                dim,
                pos,
                GridNodeKind::Controller,
                GridFlags::DENSE_CAPACITY,
                6_000,
                channel_mode,
            );
        }

        let power_cfg = super::contracts::PowerConfig::default();
        let mut machines: Vec<(BlockPos, GridNodeKind, GridFlags, u64)> = Vec::new();
        for (&pos, drive) in &self.drives {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:drive"),
                },
                GridFlags::REQUIRE_CHANNEL,
                drive.idle_power_mae(),
            ));
        }
        for (&pos, chest) in &self.me_chests {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:me_chest"),
                },
                GridFlags::REQUIRE_CHANNEL,
                chest.idle_power_mae(),
            ));
        }
        for &pos in self.condensers.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:condenser"),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for &pos in self.io_ports.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:io_port"),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
            ));
        }
        for &pos in self.interfaces.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:interface"),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
            ));
        }
        for &pos in self.spatial_io_ports.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:spatial_io_port"),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
            ));
        }
        for &pos in self.crafting_blocks.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:crafting_unit"),
                },
                GridFlags::REQUIRE_CHANNEL,
                500,
            ));
        }
        for (&pos, cell) in &self.energy_cells {
            let block_id = match cell.tier {
                EnergyCellTier::Standard => "ae2:energy_cell",
                EnergyCellTier::Dense => "ae2:dense_energy_cell",
                EnergyCellTier::Creative => "ae2:creative_energy_cell",
            };
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked(block_id),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for &pos in self.vibration_chambers.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:vibration_chamber"),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for &pos in self.resonance_generators.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:crystal_resonance_generator"),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for &pos in self.inscribers.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:inscriber"),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for &pos in self.chargers.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:charger"),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for &pos in self.growth_accelerators.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:growth_accelerator"),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for &pos in self.pattern_providers.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:pattern_provider"),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
            ));
        }
        for &pos in self.molecular_assemblers.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:molecular_assembler"),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for (&pos, wap) in &self.wireless_aps {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:wireless_access_point"),
                },
                GridFlags::REQUIRE_CHANNEL,
                wap.idle_power_mae_per_tick(&power_cfg).min(u64::MAX as u128) as u64,
            ));
        }
        for &pos in self.spatial_anchors.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:spatial_anchor"),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
            ));
        }
        for &pos in &self.spatial_pylons {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:spatial_pylon"),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for &pos in &self.quantum_rings {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:quantum_ring"),
                },
                GridFlags::NONE,
                0,
            ));
        }
        for &pos in &self.quantum_links {
            machines.push((
                pos,
                GridNodeKind::QuantumBridge { link_id: 0 },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
            ));
        }
        for &pos in self.security_stations.keys() {
            machines.push((
                pos,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:security_station"),
                },
                GridFlags::REQUIRE_CHANNEL,
                1_000,
            ));
        }
        for (pos, kind, flags, idle) in machines {
            self.register_machine_node(dim, pos, kind, flags, idle, channel_mode);
        }

        if !old_grids_by_gid.is_empty() {
            let mut restored: BTreeMap<GridId, EnergyGrid> = BTreeMap::new();
            for gid in self.grid_graph.grid_ids() {
                let mut matched_old = None;
                for &nid in self.grid_graph.grid_members(gid) {
                    if let Some(node) = self.grid_graph.node(nid)
                        && let Some(old_gid) = pos_to_old_gid.get(&node.pos)
                    {
                        matched_old = Some(*old_gid);
                        break;
                    }
                }
                let eg = matched_old
                    .and_then(|old| old_grids_by_gid.remove(&old))
                    .or_else(|| old_grids_by_gid.remove(&gid));
                if let Some(grid_state) = eg {
                    restored.insert(gid, grid_state);
                }
            }
            self.energy_grids = restored;
        }

        self.solve_all_dirty_grids(channel_mode);
    }

    pub fn nearest_meteorite(&self, origin: BlockPos) -> Option<BlockPos> {
        self.meteorite_centers
            .iter()
            .copied()
            .min_by_key(|m| m.dist_sq(origin))
    }

    /// Advances energy grids, machines, assemblers, and Spatial Anchors for one server tick in `dim`.
    pub fn tick_dimension(
        &mut self,
        dim: &DimensionId,
        recipes: &Ae2RecipeRegistry,
        cfg: &Ae2ServerConfig,
    ) -> Vec<Ae2Effect> {
        let mut effects = Vec::new();
        let grid_ids: Vec<GridId> = self.grid_graph.grid_ids();
        for gid in grid_ids {
            let ctrl_count = self.grid_graph.grid_controllers(gid).len() as u32;
            let idle: u128 = self
                .grid_graph
                .grid_members(gid)
                .iter()
                .filter_map(|nid| self.grid_graph.node(*nid))
                .map(|n| n.idle_power_mae as u128)
                .sum();
            let energy = self.energy_grids.entry(gid).or_default();
            energy.controller_count = ctrl_count;
            energy.tick_power_group(idle, &cfg.power);
        }

        // Mirror updated energy cells, vibration chambers, and resonance generators back for persistence & UI
        for energy in self.energy_grids.values() {
            for (&nid, cell) in &energy.cells {
                if let Some(node) = self.grid_graph.node(nid)
                    && self.energy_cells.contains_key(&node.pos)
                {
                    self.energy_cells.insert(node.pos, cell.clone());
                }
            }
            for (&nid, vc) in &energy.vibration_chambers {
                if let Some(node) = self.grid_graph.node(nid)
                    && self.vibration_chambers.contains_key(&node.pos)
                {
                    self.vibration_chambers.insert(node.pos, vc.clone());
                }
            }
            for (&nid, rg) in &energy.resonance_generators {
                if let Some(node) = self.grid_graph.node(nid)
                    && self.resonance_generators.contains_key(&node.pos)
                {
                    self.resonance_generators.insert(node.pos, *rg);
                }
            }
        }

        // Tick Inscribers
        for (&pos, ins) in &mut self.inscribers {
            if let Some(&nid) = self.node_positions.get(&pos)
                && let Some(node) = self.grid_graph.node(nid)
                && let Some(energy) = self.energy_grids.get_mut(&node.grid_id)
            {
                ins.pull_grid_power(energy);
            }
            if ins.tick_inscriber(recipes, &cfg.power, 1) {
                effects.push(Ae2Effect::SyncBlockEntity {
                    dim: dim.clone(),
                    pos,
                });
            }
        }

        // Tick Chargers
        for (&pos, chg) in &mut self.chargers {
            if let Some(&nid) = self.node_positions.get(&pos)
                && let Some(node) = self.grid_graph.node(nid)
                && let Some(energy) = self.energy_grids.get_mut(&node.grid_id)
            {
                chg.pull_grid_power(energy);
            }
            if chg.tick_charger(recipes, 1) {
                effects.push(Ae2Effect::SyncBlockEntity {
                    dim: dim.clone(),
                    pos,
                });
            }
        }

        // Tick Growth Accelerators
        let ga_positions: Vec<BlockPos> = self.growth_accelerators.keys().copied().collect();
        for pos in ga_positions {
            let grid_id = self
                .node_positions
                .get(&pos)
                .and_then(|nid| self.grid_graph.node(*nid))
                .map(|n| n.grid_id)
                .unwrap_or(GridId(1));
            let energy = self.energy_grids.entry(grid_id).or_default();
            if let Some(ga) = self.growth_accelerators.get_mut(&pos) {
                let was_powered = ga.powered;
                let now_powered = ga.tick_accelerator(energy, &cfg.power, 1);
                if now_powered != was_powered {
                    effects.push(Ae2Effect::SyncBlockEntity {
                        dim: dim.clone(),
                        pos,
                    });
                }
            }
        }

        // Sync ME Interfaces against grid storage
        let interface_positions: Vec<BlockPos> = self.interfaces.keys().copied().collect();
        for pos in interface_positions {
            let Some(&nid) = self.node_positions.get(&pos) else {
                continue;
            };
            let Some(node) = self.grid_graph.node(nid) else {
                continue;
            };
            if !node.active {
                continue;
            }
            let gid = node.grid_id;
            if !self.energy_grids.get(&gid).is_some_and(|e| e.powered) {
                continue;
            }
            let net = self.storage_networks.entry(gid).or_default();
            if let Some(iface) = self.interfaces.get_mut(&pos)
                && matches!(
                    iface.tick_sync(net),
                    super::sleep_scheduler::TickRateModulation::Faster
                        | super::sleep_scheduler::TickRateModulation::Urgent
                )
            {
                effects.push(Ae2Effect::SyncBlockEntity {
                    dim: dim.clone(),
                    pos,
                });
            }
        }

        // Advance active Crafting CPUs across grid assemblers, providers, and interface ports
        let mut cpu_ticked_assemblers: BTreeSet<BlockPos> = BTreeSet::new();
        let pattern_list: Vec<EncodedPattern> = self.encoded_patterns.values().cloned().collect();
        let cpu_grids: Vec<GridId> = self.crafting_cpus.keys().copied().collect();
        for gid in cpu_grids {
            if !self.energy_grids.get(&gid).is_some_and(|e| e.powered) {
                continue;
            }
            let has_busy_cpu = self
                .crafting_cpus
                .get(&gid)
                .is_some_and(|mgr| mgr.cpus.iter().any(|cpu| !cpu.is_idle()));
            if !has_busy_cpu {
                continue;
            }

            let ma_keys: Vec<BlockPos> = self
                .molecular_assemblers
                .keys()
                .copied()
                .filter(|pos| {
                    self.node_positions
                        .get(pos)
                        .and_then(|nid| self.grid_graph.node(*nid))
                        .is_some_and(|n| n.grid_id == gid)
                })
                .collect();
            let mut ma_states: Vec<MolecularAssemblerState> = ma_keys
                .iter()
                .filter_map(|p| self.molecular_assemblers.remove(p))
                .collect();
            for p in &ma_keys {
                cpu_ticked_assemblers.insert(*p);
            }

            let pp_keys: Vec<BlockPos> = self
                .pattern_providers
                .keys()
                .copied()
                .filter(|pos| {
                    self.node_positions
                        .get(pos)
                        .and_then(|nid| self.grid_graph.node(*nid))
                        .is_some_and(|n| n.grid_id == gid && n.active)
                })
                .collect();
            let mut pp_states: Vec<PatternProviderState> = pp_keys
                .iter()
                .filter_map(|p| self.pattern_providers.remove(p))
                .collect();
            for (pp_pos, pp) in pp_keys.iter().zip(pp_states.iter_mut()) {
                if pp.target_nodes.is_empty() {
                    for face in Facing::ALL {
                        let nb = face.offset_pos(*pp_pos);
                        if self.interfaces.contains_key(&nb)
                            && let Some(&nid) = self.node_positions.get(&nb)
                        {
                            pp.target_nodes.push(nid);
                        }
                    }
                }
            }

            let iface_targets: Vec<(BlockPos, GridNodeId)> = self
                .interfaces
                .keys()
                .copied()
                .filter_map(|p| {
                    let &nid = self.node_positions.get(&p)?;
                    Some((p, nid))
                })
                .collect();
            let mut extracted_ifaces: Vec<(BlockPos, GridNodeId, MeInterfaceState)> = Vec::new();
            for (p, nid) in iface_targets {
                if let Some(iface) = self.interfaces.remove(&p) {
                    extracted_ifaces.push((p, nid, iface));
                }
            }

            let mut craftables: BTreeMap<GridNodeId, &mut dyn PatternCraftable> = BTreeMap::new();
            let mut ports: BTreeMap<GridNodeId, &mut dyn IndexedStoragePort> = BTreeMap::new();
            for (_, nid, iface) in &mut extracted_ifaces {
                ports.insert(*nid, iface as &mut dyn IndexedStoragePort);
            }

            let net = self.storage_networks.entry(gid).or_default();
            if let Some(mgr) = self.crafting_cpus.get_mut(&gid) {
                for cpu in &mut mgr.cpus {
                    if !cpu.is_idle() {
                        let status = cpu.tick_cpu(
                            &pattern_list,
                            &mut ma_states,
                            &mut pp_states,
                            &mut craftables,
                            &mut ports,
                            net,
                            RedstoneSignalState::default(),
                        );
                        if matches!(
                            status,
                            ExecutingJobStatus::Completed | ExecutingJobStatus::Cancelled
                        ) {
                            cpu.take_finished_job();
                        }
                    }
                }
            }

            drop(ports);
            for (p, _, iface) in extracted_ifaces {
                self.interfaces.insert(p, iface);
            }
            for (p, ma) in ma_keys.into_iter().zip(ma_states) {
                self.molecular_assemblers.insert(p, ma);
            }
            for (p, pp) in pp_keys.into_iter().zip(pp_states) {
                self.pattern_providers.insert(p, pp);
            }
        }

        // Tick Molecular Assemblers not already driven by an active Crafting CPU
        let ma_positions: Vec<BlockPos> = self.molecular_assemblers.keys().copied().collect();
        for pos in ma_positions {
            if cpu_ticked_assemblers.contains(&pos) {
                continue;
            }
            let grid_id = self
                .node_positions
                .get(&pos)
                .and_then(|nid| self.grid_graph.node(*nid))
                .map(|n| n.grid_id)
                .unwrap_or(GridId(1));
            if let Some(ma) = self.molecular_assemblers.get_mut(&pos) {
                let done = ma.tick_step();
                if !done.is_empty() {
                    let net = self.storage_networks.entry(grid_id).or_default();
                    let mut leftover = Vec::new();
                    for (key, amt) in done {
                        let inserted = net.insert_ae(
                            key.clone(),
                            amt,
                            super::contracts::Actionable::Modulate,
                        );
                        if amt > inserted {
                            leftover.push((key, amt - inserted));
                        }
                    }
                    if !leftover.is_empty() {
                        ma.completed_buffer.extend(leftover);
                    }
                    effects.push(Ae2Effect::SyncBlockEntity {
                        dim: dim.clone(),
                        pos,
                    });
                }
            }
        }

        // Reconcile Spatial Anchor chunk tickets across all grid-member chunks
        let anchor_positions: Vec<BlockPos> = self.spatial_anchors.keys().copied().collect();
        for pos in anchor_positions {
            let grid_id_opt = self
                .node_positions
                .get(&pos)
                .and_then(|nid| self.grid_graph.node(*nid))
                .map(|n| n.grid_id);
            let mut chunk_set: BTreeSet<(DimensionId, ChunkPos)> = BTreeSet::new();
            if let Some(gid) = grid_id_opt {
                for &nid in self.grid_graph.grid_members(gid) {
                    if let Some(node) = self.grid_graph.node(nid) {
                        chunk_set.insert((node.dim.clone(), node.pos.chunk_pos()));
                    }
                }
            }
            if chunk_set.is_empty() {
                chunk_set.insert((dim.clone(), pos.chunk_pos()));
            }
            let desired: Vec<(DimensionId, ChunkPos)> = chunk_set.into_iter().collect();
            let grid_id = grid_id_opt.unwrap_or(GridId(1));
            let energy = self.energy_grids.entry(grid_id).or_default();
            if let Some(anchor) = self.spatial_anchors.get_mut(&pos) {
                let mut fx = anchor.sync_chunk_tickets(&desired, energy, &cfg.power);
                effects.append(&mut fx);
            }
        }

        // Tick ME IO Ports
        let io_positions: Vec<BlockPos> = self.io_ports.keys().copied().collect();
        for pos in io_positions {
            let Some(&nid) = self.node_positions.get(&pos) else {
                continue;
            };
            let Some(node) = self.grid_graph.node(nid) else {
                continue;
            };
            if !node.active {
                continue;
            }
            let gid = node.grid_id;
            let powered = self.energy_grids.get(&gid).is_some_and(|e| e.powered);
            if !powered {
                continue;
            }
            let net = self.storage_networks.entry(gid).or_default();
            if let Some(io_port) = self.io_ports.get_mut(&pos)
                && io_port.tick_transfer(net) > 0
            {
                effects.push(Ae2Effect::SyncBlockEntity {
                    dim: dim.clone(),
                    pos,
                });
            }
        }

        self.sync_storage_to_dimension_blocks();
        self.solve_all_dirty_grids(cfg.channels.channel_mode);

        // Refresh Redstone level emitter outputs attached to CableBuses
        for (&pos, bus) in &self.cable_buses {
            let has_storage_emitter = bus
                .parts
                .iter()
                .flatten()
                .any(|p| matches!(p, CablePartKind::StorageLevelEmitter));
            let has_energy_emitter = bus
                .parts
                .iter()
                .flatten()
                .any(|p| matches!(p, CablePartKind::EnergyLevelEmitter));
            if !has_storage_emitter && !has_energy_emitter {
                continue;
            }
            let sig = if let Some(&nid) = self.node_positions.get(&pos)
                && let Some(node) = self.grid_graph.node(nid)
                && node.active
            {
                let gid = node.grid_id;
                let storage_on = has_storage_emitter
                    && self
                        .storage_networks
                        .get(&gid)
                        .is_some_and(|n| !n.snapshot_counter().is_empty());
                let energy_on = has_energy_emitter
                    && self
                        .energy_grids
                        .get(&gid)
                        .is_some_and(|e| e.total_stored_mae() > 0);
                if storage_on || energy_on { 15u8 } else { 0u8 }
            } else {
                0u8
            };
            self.level_emitter_signals.insert(pos, sig);
        }

        effects
    }
}

/// Top-level serialized universe container across all loaded Minecraft dimensions.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ae2UniverseState {
    #[serde(default, with = "super::contracts::serde_pairs")]
    pub dimensions: BTreeMap<DimensionId, Ae2DimensionState>,
    #[serde(default)]
    pub qnb_registry: QuantumBridgeRegistry,
    #[serde(default)]
    pub spatial_manager: SpatialPlotManager,
    #[serde(default = "Ae2RecipeRegistry::with_core_defaults")]
    pub recipes: Ae2RecipeRegistry,
    #[serde(default)]
    pub server_config: Ae2ServerConfig,
    #[serde(default = "build_default_ae2_tag_registry")]
    pub tags: TagRegistry,
    #[serde(default)]
    pub tick_counter: u64,
    #[serde(skip)]
    pub dirty: bool,
}

impl Default for Ae2UniverseState {
    fn default() -> Self {
        Self::new()
    }
}

impl Ae2UniverseState {
    pub fn new() -> Self {
        let server_config = Ae2ServerConfig::default();
        let spatial_manager = SpatialPlotManager::new(
            server_config.spatial.clone(),
            SpatialStorageBackendKind::IsolatedVaultBand,
        );
        Self {
            dimensions: BTreeMap::new(),
            qnb_registry: QuantumBridgeRegistry::new(),
            spatial_manager,
            recipes: Ae2RecipeRegistry::with_core_defaults(),
            server_config,
            tags: build_default_ae2_tag_registry(),
            tick_counter: 0,
            dirty: false,
        }
    }

    pub fn dim_mut(&mut self, dim: &DimensionId) -> &mut Ae2DimensionState {
        self.dimensions.entry(dim.clone()).or_default()
    }

    pub fn dim(&self, dim: &DimensionId) -> Option<&Ae2DimensionState> {
        self.dimensions.get(dim)
    }

    /// Registers or updates a Quantum Bridge endpoint uniquely per `(dim, center_pos)` without
    /// cross-dimension `GridNodeId` collisions inside `qnb_registry.endpoints`.
    pub fn upsert_qnb_endpoint(&mut self, mut ep: QuantumBridgeEndpoint) -> GridNodeId {
        let existing_key = self
            .qnb_registry
            .endpoints
            .iter()
            .find(|(_, cur)| cur.dim == ep.dim && cur.center_pos == ep.center_pos)
            .map(|(&k, _)| k);
        let key = if let Some(k) = existing_key {
            k
        } else if !self.qnb_registry.endpoints.contains_key(&ep.node_id) {
            ep.node_id
        } else {
            let max_id = self
                .qnb_registry
                .endpoints
                .keys()
                .map(|k| k.0)
                .max()
                .unwrap_or(0);
            GridNodeId(max_id.max(0x8000_0000).saturating_add(1))
        };
        ep.node_id = key;
        self.qnb_registry.endpoints.insert(key, ep);
        key
    }

    /// Returns `(dim, grid_id)` plus any distinct grids linked across active Quantum Network Bridges.
    pub fn linked_storage_grids(&self, dim: &DimensionId, gid: GridId) -> Vec<(DimensionId, GridId)> {
        let mut visited: BTreeSet<(DimensionId, GridId)> = BTreeSet::new();
        let mut out = Vec::new();
        let mut queue = VecDeque::new();
        let start = (dim.clone(), gid);
        visited.insert(start.clone());
        queue.push_back(start);

        let ep_grid = |ep: &QuantumBridgeEndpoint| -> Option<(DimensionId, GridId)> {
            let ds = self.dimensions.get(&ep.dim)?;
            let &nid = ds.node_positions.get(&ep.center_pos)?;
            let node = ds.grid_graph.node(nid)?;
            Some((ep.dim.clone(), node.grid_id))
        };

        while let Some(cur) = queue.pop_front() {
            out.push(cur.clone());
            for &(ka, kb) in &self.qnb_registry.linked_pairs {
                let (Some(ea), Some(eb)) = (
                    self.qnb_registry.endpoints.get(&ka),
                    self.qnb_registry.endpoints.get(&kb),
                ) else {
                    continue;
                };
                let (Some(ga), Some(gb)) = (ep_grid(ea), ep_grid(eb)) else {
                    continue;
                };
                if ga == cur && visited.insert(gb.clone()) {
                    queue.push_back(gb);
                } else if gb == cur && visited.insert(ga.clone()) {
                    queue.push_back(ga);
                }
            }
        }
        out
    }

    /// Advances all dimensions by one server tick, reconciles Quantum Bridge links, and emits effects.
    pub fn tick_all(&mut self) -> Vec<Ae2Effect> {
        self.tick_counter = self.tick_counter.wrapping_add(1);
        let recipes = &self.recipes;
        let cfg = &self.server_config;
        let mut all_effects = Vec::new();
        for (dim, ds) in &mut self.dimensions {
            let mut fx = ds.tick_dimension(dim, recipes, cfg);
            all_effects.append(&mut fx);
        }

        // Prune removed quantum_link endpoints, charge 22 AE/t local tax, and reconcile links.
        let ep_keys: Vec<GridNodeId> = self.qnb_registry.endpoints.keys().copied().collect();
        let mut stale_keys = Vec::new();
        for k in ep_keys {
            let Some(ep) = self.qnb_registry.endpoints.get(&k).cloned() else {
                continue;
            };
            let Some(ds) = self.dimensions.get_mut(&ep.dim) else {
                stale_keys.push(k);
                continue;
            };
            if !ds.quantum_links.contains(&ep.center_pos) {
                stale_keys.push(k);
                continue;
            }
            if let Some(&nid) = ds.node_positions.get(&ep.center_pos)
                && let Some(node) = ds.grid_graph.node(nid)
            {
                let gid = node.grid_id;
                let energy = ds.energy_grids.entry(gid).or_default();
                self.qnb_registry.tick_power_tax(k, energy, &self.server_config.power);
            } else if let Some(mut_ep) = self.qnb_registry.endpoints.get_mut(&k) {
                mut_ep.has_local_power = false;
            }
        }
        for k in stale_keys {
            self.qnb_registry.endpoints.remove(&k);
        }

        let desired: BTreeSet<(GridNodeId, GridNodeId)> =
            self.qnb_registry.active_pairs().into_iter().collect();
        if desired != self.qnb_registry.linked_pairs {
            let mode = self.server_config.channels.channel_mode;
            let to_disconnect: Vec<(GridNodeId, GridNodeId)> = self
                .qnb_registry
                .linked_pairs
                .difference(&desired)
                .copied()
                .collect();
            for (ka, kb) in to_disconnect {
                if let (Some(ea), Some(eb)) = (
                    self.qnb_registry.endpoints.get(&ka),
                    self.qnb_registry.endpoints.get(&kb),
                ) && ea.dim == eb.dim
                    && let Some(ds) = self.dimensions.get_mut(&ea.dim)
                    && let (Some(&na), Some(&nb)) = (
                        ds.node_positions.get(&ea.center_pos),
                        ds.node_positions.get(&eb.center_pos),
                    )
                {
                    ds.grid_graph.disconnect(na, nb);
                    ds.solve_all_dirty_grids(mode);
                }
            }

            let to_connect: Vec<(GridNodeId, GridNodeId)> = desired
                .difference(&self.qnb_registry.linked_pairs)
                .copied()
                .collect();
            for (ka, kb) in to_connect {
                if let (Some(ea), Some(eb)) = (
                    self.qnb_registry.endpoints.get(&ka),
                    self.qnb_registry.endpoints.get(&kb),
                ) && ea.dim == eb.dim
                    && let Some(ds) = self.dimensions.get_mut(&ea.dim)
                    && let (Some(&na), Some(&nb)) = (
                        ds.node_positions.get(&ea.center_pos),
                        ds.node_positions.get(&eb.center_pos),
                    )
                {
                    ds.grid_graph.connect(na, nb);
                    ds.solve_all_dirty_grids(mode);
                }
            }
            self.qnb_registry.linked_pairs = desired;
            self.dirty = true;
        }

        if !all_effects.is_empty() {
            self.dirty = true;
        }
        all_effects
    }

    pub fn reload_server_config_toml(&mut self, toml_src: &str) -> Result<(), String> {
        let parsed = Ae2ServerConfig::from_toml_str(toml_src)?;
        let mode = parsed.channels.channel_mode;
        self.spatial_manager.config = parsed.spatial.clone();
        self.server_config = parsed;
        for ds in self.dimensions.values_mut() {
            let all_grids = ds.grid_graph.grid_ids();
            let p2p_links = ds.p2p_router.active_me_links();
            let mut scratch = std::mem::take(&mut ds.channel_scratch);
            for gid in all_grids {
                let ctrl_count = ds.grid_graph.grid_controllers(gid).len() as u32;
                let energy = ds.energy_grids.entry(gid).or_default();
                energy.controller_count = ctrl_count;
                let powered = energy.powered
                    || energy.total_stored_mae() > 0
                    || !energy.resonance_generators.is_empty()
                    || ctrl_count > 0;
                let res = solve_grid_channels(
                    &mut ds.grid_graph,
                    gid,
                    mode,
                    powered,
                    &p2p_links,
                    &mut scratch,
                );
                for (nid, used) in res.used_channels_by_node {
                    if let Some(node) = ds.grid_graph.node(nid)
                        && let Some(bus) = ds.cable_buses.get_mut(&node.pos)
                        && let Some(core) = bus.core.as_mut()
                    {
                        core.used_channels = used;
                        core.powered = powered;
                    }
                }
            }
            ds.channel_scratch = scratch;
        }
        self.dirty = true;
        Ok(())
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("failed to serialize AE2 universe: {e}"))
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let mut parsed: Self = serde_json::from_str(raw)
            .map_err(|e| format!("failed to deserialize AE2 universe: {e}"))?;
        let mode = parsed.server_config.channels.channel_mode;
        let dim_keys: Vec<DimensionId> = parsed.dimensions.keys().cloned().collect();
        for dim in dim_keys {
            if let Some(ds) = parsed.dimensions.get_mut(&dim) {
                ds.rebuild_topology_from_state(&dim, mode);
            }
        }
        parsed.dirty = false;
        Ok(parsed)
    }
}

/// Global process-wide RwLock protecting [`Ae2UniverseState`].
///
/// STRICT RULE: drop every guard on `universe_lock()` BEFORE calling any Horizon `host.*` mutator.
pub fn universe_lock() -> &'static RwLock<Ae2UniverseState> {
    static UNIVERSE: OnceLock<RwLock<Ae2UniverseState>> = OnceLock::new();
    UNIVERSE.get_or_init(|| RwLock::new(Ae2UniverseState::new()))
}
