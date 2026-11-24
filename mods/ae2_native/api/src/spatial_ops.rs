//! Host-backed `Ae2WorldQuery` snapshot and atomic Spatial IO executor (`spatial_ops.rs`).
//!
//! Collects read-only blocks, BlockEntity NBT, and `may_build` checks from Horizon first, drops all
//! locks while talking to `host`, acquires `universe_lock()` solely for pure-Rust atomic state swap,
//! and flushes `SetBlock` + `set_block_entity` NBT updates afterward (zero reentrancy).

use std::collections::{BTreeMap, BTreeSet};

use horizon_client::mod_api::Host;

use crate::domain::acl::engine::{
    BlockPos, BlockStateSnapshot, ChunkPos, DimensionId, Identifier, PlayerId, Vec3,
};
use crate::domain::contracts::{
    AdjacentFluidSnapshot, AdjacentInventorySnapshot, Ae2WorldQuery, Facing, RedstoneSignalState,
};
use crate::domain::energy_grid::EnergyGrid;
use crate::domain::spatial_io::{
    SpatialIoError, SpatialPlotId, SpatialPylonRegion, SpatialSwapOutcome,
};
use crate::domain::world_state::{Ae2DimensionState, universe_lock};
use crate::grid_runtime::flush_effects;

/// Detects a Spatial Pylon enclosure around `port_pos` connected on the same ME grid
/// (or within 128 blocks when unlinked).
pub fn detect_spatial_region_around(
    ds: &Ae2DimensionState,
    port_pos: BlockPos,
) -> Option<SpatialPylonRegion> {
    let port_gid = ds
        .node_positions
        .get(&port_pos)
        .and_then(|nid| ds.grid_graph.node(*nid))
        .map(|n| n.grid_id);

    let pylons: Vec<BlockPos> = ds
        .spatial_pylons
        .iter()
        .copied()
        .filter(|p| {
            if let Some(gid) = port_gid {
                ds.node_positions
                    .get(p)
                    .and_then(|nid| ds.grid_graph.node(*nid))
                    .is_some_and(|n| n.grid_id == gid)
            } else {
                (p.x - port_pos.x).abs() <= 128
                    && (p.y - port_pos.y).abs() <= 128
                    && (p.z - port_pos.z).abs() <= 128
            }
        })
        .collect();

    if pylons.len() < 2 {
        return None;
    }
    let min_x = pylons.iter().map(|p| p.x).min()?;
    let max_x = pylons.iter().map(|p| p.x).max()?;
    let min_y = pylons.iter().map(|p| p.y).min()?;
    let max_y = pylons.iter().map(|p| p.y).max()?;
    let min_z = pylons.iter().map(|p| p.z).min()?;
    let max_z = pylons.iter().map(|p| p.z).max()?;

    let span_x = max_x - min_x + 1;
    let span_y = max_y - min_y + 1;
    let span_z = max_z - min_z + 1;
    let axes_spanned = usize::from(span_x > 1) + usize::from(span_y > 1) + usize::from(span_z > 1);
    if axes_spanned < 2 {
        return None;
    }

    let (ix0, ix1) = if span_x > 2 {
        (min_x + 1, max_x - 1)
    } else {
        (min_x, max_x)
    };
    let (iy0, iy1) = if span_y > 2 {
        (min_y + 1, max_y - 1)
    } else {
        (min_y, max_y)
    };
    let (iz0, iz1) = if span_z > 2 {
        (min_z + 1, max_z - 1)
    } else {
        (min_z, max_z)
    };
    if (ix1 - ix0 + 1) > 128 || (iy1 - iy0 + 1) > 128 || (iz1 - iz0 + 1) > 128 {
        return None;
    }

    let mut struts: BTreeSet<(u8, i32, i32)> = BTreeSet::new();
    for p in &pylons {
        let on_x = p.x == min_x || p.x == max_x;
        let on_y = p.y == min_y || p.y == max_y;
        let on_z = p.z == min_z || p.z == max_z;
        if on_y && on_z {
            struts.insert((0, p.y, p.z));
        }
        if on_x && on_z {
            struts.insert((1, p.x, p.z));
        }
        if on_x && on_y {
            struts.insert((2, p.x, p.y));
        }
    }
    let active_struts = struts.len().clamp(1, 12) as u8;
    Some(SpatialPylonRegion::new(
        BlockPos::new(ix0, iy0, iz0),
        BlockPos::new(ix1, iy1, iz1),
        active_struts,
    ))
}

/// Read-only world snapshot captured from Horizon prior to calling pure-Rust Spatial IO logic.
pub struct HostSpatialSnapshot {
    pub blocks: BTreeMap<(DimensionId, BlockPos), BlockStateSnapshot>,
    pub denied: BTreeSet<(PlayerId, DimensionId, BlockPos)>,
    pub be_nbt: BTreeMap<BlockPos, serde_json::Value>,
}

impl Ae2WorldQuery for HostSpatialSnapshot {
    fn get_block(&self, dim: &DimensionId, pos: BlockPos) -> BlockStateSnapshot {
        self.blocks
            .get(&(dim.clone(), pos))
            .cloned()
            .unwrap_or_else(BlockStateSnapshot::air)
    }

    fn is_chunk_loaded(&self, _dim: &DimensionId, _chunk: ChunkPos) -> bool {
        true
    }

    fn may_build(&self, player: PlayerId, dim: &DimensionId, pos: BlockPos) -> bool {
        !self.denied.contains(&(player, dim.clone(), pos))
    }

    fn day_time(&self, _dim: &DimensionId) -> u64 {
        0
    }

    fn biome_at(&self, _dim: &DimensionId, _pos: BlockPos) -> Identifier {
        Identifier::unchecked("minecraft:plains")
    }

    fn redstone_signal(
        &self,
        _dim: &DimensionId,
        _pos: BlockPos,
        _face: Facing,
    ) -> RedstoneSignalState {
        RedstoneSignalState::default()
    }

    fn adjacent_inventory(
        &self,
        _dim: &DimensionId,
        _pos: BlockPos,
        _face: Facing,
    ) -> Option<AdjacentInventorySnapshot> {
        None
    }

    fn adjacent_fluid(
        &self,
        _dim: &DimensionId,
        _pos: BlockPos,
        _face: Facing,
    ) -> Option<AdjacentFluidSnapshot> {
        None
    }
}

/// Executes a full bidirectional atomic Spatial IO transfer between `region` and `plot_id`.
pub fn execute_host_spatial_swap(
    host: &mut dyn Host,
    plot_id: SpatialPlotId,
    region: SpatialPylonRegion,
    world_dim: &DimensionId,
    actor: PlayerId,
    actor_name: &str,
) -> Result<SpatialSwapOutcome, SpatialIoError> {
    execute_host_spatial_swap_at(host, plot_id, region, world_dim, None, actor, actor_name)
}

/// Executes a Spatial IO swap drawing power from `port_pos`'s attached ME grid when supplied.
pub fn execute_host_spatial_swap_at(
    host: &mut dyn Host,
    plot_id: SpatialPlotId,
    region: SpatialPylonRegion,
    world_dim: &DimensionId,
    port_pos: Option<BlockPos>,
    actor: PlayerId,
    actor_name: &str,
) -> Result<SpatialSwapOutcome, SpatialIoError> {
    let (lo, _hi) = region.normalized_bounds();
    let (dx, dy, dz) = region.dimensions();
    let mut snapshot = HostSpatialSnapshot {
        blocks: BTreeMap::new(),
        denied: BTreeSet::new(),
        be_nbt: BTreeMap::new(),
    };

    // Phase 1: Read-only Horizon world query with zero domain locks held
    let dim_str = world_dim.0.as_str();
    let level_ref = host.level(dim_str);
    let same_dim = dim_str == host.dimension();
    for rx in 0..dx {
        for ry in 0..dy {
            for rz in 0..dz {
                let wpos = lo.offset(rx, ry, rz);
                let arr = [wpos.x, wpos.y, wpos.z];
                let block_id = level_ref
                    .and_then(|lr| host.level_block(lr, arr))
                    .unwrap_or_else(|| {
                        if same_dim {
                            host.block(arr)
                        } else {
                            "minecraft:air".to_owned()
                        }
                    });
                snapshot.blocks.insert(
                    (world_dim.clone(), wpos),
                    BlockStateSnapshot::simple(block_id),
                );
                if !host.may_build(actor.0, actor_name, dim_str, arr, "break") {
                    snapshot.denied.insert((actor, world_dim.clone(), wpos));
                }
                if let Some(nbt_str) = host.block_entity_nbt(dim_str, arr) {
                    snapshot
                        .be_nbt
                        .insert(wpos, serde_json::json!({ "snbt": nbt_str }));
                }
            }
        }
    }

    let mut world_entities: Vec<(u64, Vec3, Identifier)> = Vec::new();
    for p in host.server_players() {
        if p.dimension == dim_str {
            world_entities.push((
                p.uuid as u64,
                Vec3::new(p.position[0], p.position[1], p.position[2]),
                Identifier::unchecked("minecraft:player"),
            ));
        }
    }

    // Phase 2: Pure-Rust atomic domain swap under short write lock
    let outcome = {
        let mut guard = universe_lock()
            .write()
            .map_err(|_| SpatialIoError::PlotNotFound(plot_id))?;
        let u = &mut *guard;
        let power_cfg = u.server_config.power.clone();
        let tags = u.tags.clone();
        let mut fallback_energy = EnergyGrid::default();
        let ds = u.dimensions.entry(world_dim.clone()).or_default();
        let target_gid = port_pos
            .and_then(|p| ds.node_positions.get(&p).copied())
            .and_then(|nid| ds.grid_graph.node(nid))
            .map(|n| n.grid_id);
        let energy_ref = if let Some(gid) = target_gid
            && ds.energy_grids.contains_key(&gid)
        {
            ds.energy_grids.get_mut(&gid).unwrap_or(&mut fallback_energy)
        } else {
            ds.energy_grids
                .values_mut()
                .next()
                .unwrap_or(&mut fallback_energy)
        };

        let swap_res = u.spatial_manager.execute_atomic_swap(
            plot_id,
            region,
            world_dim,
            actor,
            &world_entities,
            &snapshot.be_nbt,
            &snapshot,
            energy_ref,
            &tags,
            &power_cfg,
        );
        if swap_res.is_ok() {
            u.dirty = true;
        }
        swap_res?
    };

    // Phase 3: Flush world block + teleport effects and BlockEntity NBT snapshots cleanly
    flush_effects(host, outcome.effects.clone());

    for (wpos, nbt_val) in &outcome.world_nbt_updates {
        if let Some(snbt) = nbt_val.get("snbt").and_then(|v| v.as_str()) {
            let _ = host.set_block_entity(dim_str, [wpos.x, wpos.y, wpos.z], snbt);
        }
    }
    if let Some(alloc) = universe_lock()
        .read()
        .ok()
        .and_then(|g| g.spatial_manager.allocations.get(&plot_id).cloned())
    {
        for (vpos, nbt_val) in &outcome.vault_nbt_updates {
            if let Some(snbt) = nbt_val.get("snbt").and_then(|v| v.as_str()) {
                let _ = host.set_block_entity(
                    alloc.backend_dim.0.as_str(),
                    [vpos.x, vpos.y, vpos.z],
                    snbt,
                );
            }
        }
    }

    Ok(outcome)
}
