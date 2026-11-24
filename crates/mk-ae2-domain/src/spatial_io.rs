//! Spatial Storage Cells (`2^3`, `16^3`, `128^3`), Spatial Pylon efficiency & power scaling,
//! atomic Vault-Band / Custom-Dimension block+NBT+entity swap, and Spatial Anchor chunk-ticket
//! lifecycle (`spatial_io.rs`).
//!
//! Marked `TickPolicy::Immune` for `mk_acl::tick_guard` so world time-dilation cannot corrupt
//! atomic chunk-level spatial transfers.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::acl::engine::{
    BlockPos, BlockStateSnapshot, ChunkPos, DimensionId, Identifier, PlayerId, Vec3,
};
use super::acl::materials::TagRegistry;
use super::acl::tick_guard::{Acceleratable, TickPolicy};
use super::contracts::{Actionable, Ae2Effect, Ae2WorldQuery, PowerConfig, SpatialConfig};
use super::energy_grid::{EnergyGrid, MAE_PER_AE};

/// Canonical 3 tiers of AE2 Spatial Storage Cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpatialCellTier {
    Cell2Cubed,
    Cell16Cubed,
    Cell128Cubed,
}

impl SpatialCellTier {
    pub const fn max_side(self) -> i32 {
        match self {
            Self::Cell2Cubed => 2,
            Self::Cell16Cubed => 16,
            Self::Cell128Cubed => 128,
        }
    }

    pub const fn max_volume(self) -> u64 {
        let s = self.max_side() as u64;
        s * s * s
    }

    pub const fn item_id(self) -> &'static str {
        match self {
            Self::Cell2Cubed => "ae2:spatial_storage_cell_2",
            Self::Cell16Cubed => "ae2:spatial_storage_cell_16",
            Self::Cell128Cubed => "ae2:spatial_storage_cell_128",
        }
    }
}

/// Unique plot slot assigned to a formatted Spatial Storage Cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SpatialPlotId(pub u32);

/// Physical backing layout for Spatial Storage plots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpatialStorageBackendKind {
    /// Horizon-safe non-overlapping band far out in the overworld (`vault_band_origin_x/z`).
    IsolatedVaultBand,
    /// Optional dedicated custom dimension (e.g. `ae2:spatial_storage`).
    CustomDimension(DimensionId),
}

impl Default for SpatialStorageBackendKind {
    fn default() -> Self {
        Self::IsolatedVaultBand
    }
}

/// Bounding box enclosed by Spatial Pylons around an interactive transfer chamber.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpatialPylonRegion {
    pub min: BlockPos,
    pub max: BlockPos,
    /// Number of active orthogonal Spatial Pylon struts (`0..=12`).
    pub active_pylon_struts: u8,
}

impl SpatialPylonRegion {
    pub const fn new(min: BlockPos, max: BlockPos, active_pylon_struts: u8) -> Self {
        Self {
            min,
            max,
            active_pylon_struts,
        }
    }

    pub fn normalized_bounds(self) -> (BlockPos, BlockPos) {
        (
            BlockPos::new(
                self.min.x.min(self.max.x),
                self.min.y.min(self.max.y),
                self.min.z.min(self.max.z),
            ),
            BlockPos::new(
                self.min.x.max(self.max.x),
                self.min.y.max(self.max.y),
                self.min.z.max(self.max.z),
            ),
        )
    }

    pub fn dimensions(self) -> (i32, i32, i32) {
        let (lo, hi) = self.normalized_bounds();
        (hi.x - lo.x + 1, hi.y - lo.y + 1, hi.z - lo.z + 1)
    }

    pub fn volume(self) -> u64 {
        let (dx, dy, dz) = self.dimensions();
        if dx <= 0 || dy <= 0 || dz <= 0 {
            0
        } else {
            (dx as u64) * (dy as u64) * (dz as u64)
        }
    }

    /// Efficiency curve scaled by orthogonal Spatial Pylon coverage `[0.50, 0.99]`.
    pub fn efficiency_ratio(self) -> f64 {
        let coverage = (self.active_pylon_struts.min(12) as f64) / 12.0;
        (0.50 + 0.49 * coverage).clamp(0.50, 0.99)
    }

    /// Energy cost in milli-AE (`mAE`) for transferring `volume()` blocks at current efficiency.
    pub fn energy_cost_mae(self, cfg: &PowerConfig) -> u128 {
        if self.active_pylon_struts == 0 {
            return u128::MAX;
        }
        let vol = self.volume() as f64;
        let eff = self.efficiency_ratio();
        let mult = cfg.power_usage_multiplier.max(0.0);
        // Base 400 AE/block adjusted inversely by pylon efficiency squared
        let ae = (vol * 400.0 * mult) / (eff * eff);
        (ae * (MAE_PER_AE as f64)).ceil().max(0.0) as u128
    }
}

/// Captured block state + optional serialized BlockEntity NBT inside a Spatial plot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialBlockRecord {
    pub rel_pos: BlockPos,
    pub state: BlockStateSnapshot,
    #[serde(default)]
    pub block_entity_nbt: Option<serde_json::Value>,
}

/// Captured entity snapshot with coordinates relative to region origin `(min.x, min.y, min.z)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialEntityRecord {
    pub entity_id: u64,
    pub rel_pos: Vec3,
    pub kind: Identifier,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpatialPlotAllocation {
    pub plot_id: SpatialPlotId,
    pub tier: SpatialCellTier,
    pub size: (i32, i32, i32),
    pub vault_origin: BlockPos,
    pub backend_dim: DimensionId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpatialIoError {
    NoPylonsDetected,
    SizeExceedsCellCapacity {
        region_size: (i32, i32, i32),
        cell_max_side: i32,
    },
    SizeMismatchWithPlot {
        expected: (i32, i32, i32),
        actual: (i32, i32, i32),
    },
    BlacklistedBlock {
        pos: BlockPos,
        block_id: Identifier,
    },
    PermissionDenied {
        pos: BlockPos,
    },
    InsufficientPower {
        required_mae: u128,
        available_mae: u128,
    },
    PlotNotFound(SpatialPlotId),
}

/// Result summary emitted by an atomic Spatial IO capture/swap operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialSwapOutcome {
    pub plot_id: SpatialPlotId,
    pub swapped_block_count: usize,
    pub teleported_entity_count: usize,
    pub energy_consumed_mae: u128,
    pub effects: Vec<Ae2Effect>,
    #[serde(with = "super::contracts::serde_pairs")]
    pub world_nbt_updates: BTreeMap<BlockPos, serde_json::Value>,
    #[serde(with = "super::contracts::serde_pairs")]
    pub vault_nbt_updates: BTreeMap<BlockPos, serde_json::Value>,
}

/// Pure-Rust Spatial IO plot allocator and atomic swap coordinator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialPlotManager {
    pub config: SpatialConfig,
    pub backend_kind: SpatialStorageBackendKind,
    pub next_plot_id: u32,
    #[serde(with = "super::contracts::serde_pairs")]
    pub allocations: BTreeMap<SpatialPlotId, SpatialPlotAllocation>,
    /// Vault-side stored blocks keyed by `(rel_x, rel_y, rel_z)`.
    #[serde(with = "super::contracts::serde_nested_pairs")]
    pub vault_blocks: BTreeMap<SpatialPlotId, BTreeMap<BlockPos, SpatialBlockRecord>>,
    /// Vault-side stored entities preserved across spatial storage swaps.
    #[serde(with = "super::contracts::serde_pairs")]
    pub vault_entities: BTreeMap<SpatialPlotId, Vec<SpatialEntityRecord>>,
}

impl Default for SpatialPlotManager {
    fn default() -> Self {
        Self::new(SpatialConfig::default(), SpatialStorageBackendKind::default())
    }
}

impl SpatialPlotManager {
    pub fn new(config: SpatialConfig, backend_kind: SpatialStorageBackendKind) -> Self {
        Self {
            config,
            backend_kind,
            next_plot_id: 1,
            allocations: BTreeMap::new(),
            vault_blocks: BTreeMap::new(),
            vault_entities: BTreeMap::new(),
        }
    }

    pub fn allocate_plot(
        &mut self,
        tier: SpatialCellTier,
        size: (i32, i32, i32),
    ) -> Result<SpatialPlotAllocation, SpatialIoError> {
        let max_s = tier.max_side();
        if size.0 <= 0
            || size.1 <= 0
            || size.2 <= 0
            || size.0 > max_s
            || size.1 > max_s
            || size.2 > max_s
        {
            return Err(SpatialIoError::SizeExceedsCellCapacity {
                region_size: size,
                cell_max_side: max_s,
            });
        }
        let id = SpatialPlotId(self.next_plot_id);
        self.next_plot_id += 1;

        // Allocate 256-block strided isolation band so even 128^3 plots never overlap
        let slot_idx = (id.0 - 1) as i32;
        let stride_x = (slot_idx % 128) * 256;
        let stride_z = (slot_idx / 128) * 256;
        let (backend_dim, vault_origin) = match &self.backend_kind {
            SpatialStorageBackendKind::IsolatedVaultBand => (
                DimensionId::overworld(),
                BlockPos::new(
                    self.config.vault_band_origin_x + stride_x,
                    0,
                    self.config.vault_band_origin_z + stride_z,
                ),
            ),
            SpatialStorageBackendKind::CustomDimension(dim) => (
                dim.clone(),
                BlockPos::new(stride_x, 0, stride_z),
            ),
        };

        let alloc = SpatialPlotAllocation {
            plot_id: id,
            tier,
            size,
            vault_origin,
            backend_dim,
        };
        self.allocations.insert(id, alloc.clone());
        self.vault_blocks.entry(id).or_default();
        self.vault_entities.entry(id).or_default();
        Ok(alloc)
    }

    /// Reads stored BlockEntity NBT preserved inside `plot_id` at relative coordinates.
    pub fn vault_block_record(
        &self,
        plot_id: SpatialPlotId,
        rel_pos: BlockPos,
    ) -> Option<&SpatialBlockRecord> {
        self.vault_blocks.get(&plot_id)?.get(&rel_pos)
    }

    /// Executes a bidirectional, atomic Spatial IO swap between `region` in `world_dim` and `plot_id`:
    /// validates cell bounds, `#ae2:blacklisted/spatial`, `may_build`, and power BEFORE mutating
    /// vault storage or emitting `SetBlock` + `SyncBlockEntity` + `TeleportEntity` effects.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_atomic_swap(
        &mut self,
        plot_id: SpatialPlotId,
        region: SpatialPylonRegion,
        world_dim: &DimensionId,
        actor: PlayerId,
        world_entities: &[(u64, Vec3, Identifier)],
        world_block_entity_nbt: &BTreeMap<BlockPos, serde_json::Value>,
        world: &dyn Ae2WorldQuery,
        energy: &mut EnergyGrid,
        tags: &TagRegistry,
        power_cfg: &PowerConfig,
    ) -> Result<SpatialSwapOutcome, SpatialIoError> {
        if region.active_pylon_struts == 0 {
            return Err(SpatialIoError::NoPylonsDetected);
        }
        let alloc = self
            .allocations
            .get(&plot_id)
            .cloned()
            .ok_or(SpatialIoError::PlotNotFound(plot_id))?;

        let region_size = region.dimensions();
        if region_size != alloc.size {
            return Err(SpatialIoError::SizeMismatchWithPlot {
                expected: alloc.size,
                actual: region_size,
            });
        }
        if region_size.0 > alloc.tier.max_side()
            || region_size.1 > alloc.tier.max_side()
            || region_size.2 > alloc.tier.max_side()
        {
            return Err(SpatialIoError::SizeExceedsCellCapacity {
                region_size,
                cell_max_side: alloc.tier.max_side(),
            });
        }

        let (lo, _hi) = region.normalized_bounds();
        let (dx, dy, dz) = region_size;

        // Pass 1: Read-only validation over every block in the region
        let mut captured_world: BTreeMap<BlockPos, SpatialBlockRecord> = BTreeMap::new();
        for rx in 0..dx {
            for ry in 0..dy {
                for rz in 0..dz {
                    let world_pos = lo.offset(rx, ry, rz);
                    if !world.may_build(actor, world_dim, world_pos) {
                        return Err(SpatialIoError::PermissionDenied { pos: world_pos });
                    }
                    let state = world.get_block(world_dim, world_pos);
                    let blacklist_tag = Identifier::unchecked("ae2:blacklisted/spatial");
                    if !state.is_air() && tags.block_has_tag(&state.id, &blacklist_tag) {
                        return Err(SpatialIoError::BlacklistedBlock {
                            pos: world_pos,
                            block_id: state.id,
                        });
                    }
                    let rel_pos = BlockPos::new(rx, ry, rz);
                    let nbt = world_block_entity_nbt.get(&world_pos).cloned();
                    captured_world.insert(
                        rel_pos,
                        SpatialBlockRecord {
                            rel_pos,
                            state,
                            block_entity_nbt: nbt,
                        },
                    );
                }
            }
        }

        // Pass 2: Simulate & charge power atomically
        let cost = region.energy_cost_mae(power_cfg);
        let avail = energy.extract_power(cost, Actionable::Simulate);
        if avail < cost {
            return Err(SpatialIoError::InsufficientPower {
                required_mae: cost,
                available_mae: avail,
            });
        }
        let deducted = energy.extract_power(cost, Actionable::Modulate);
        if deducted < cost {
            return Err(SpatialIoError::InsufficientPower {
                required_mae: cost,
                available_mae: deducted,
            });
        }

        // Pass 3: Atomic bidirectional swap of blocks + BE NBT + entity relative coordinates
        let old_vault = self
            .vault_blocks
            .insert(plot_id, captured_world.clone())
            .unwrap_or_default();

        let mut effects = Vec::new();
        let mut world_nbt_updates = BTreeMap::new();
        let mut vault_nbt_updates = BTreeMap::new();
        for rx in 0..dx {
            for ry in 0..dy {
                for rz in 0..dz {
                    let rel = BlockPos::new(rx, ry, rz);
                    let world_pos = lo.offset(rx, ry, rz);
                    let vault_pos = alloc.vault_origin.offset(rx, ry, rz);

                    let incoming_for_world = old_vault
                        .get(&rel)
                        .map(|r| r.state.clone())
                        .unwrap_or_else(BlockStateSnapshot::air);
                    let incoming_world_nbt = old_vault
                        .get(&rel)
                        .and_then(|r| r.block_entity_nbt.clone());

                    effects.push(Ae2Effect::SetBlock {
                        dim: world_dim.clone(),
                        pos: world_pos,
                        state: incoming_for_world,
                    });
                    if let Some(nbt) = incoming_world_nbt {
                        world_nbt_updates.insert(world_pos, nbt);
                        effects.push(Ae2Effect::SyncBlockEntity {
                            dim: world_dim.clone(),
                            pos: world_pos,
                        });
                    }

                    let outgoing_to_vault = captured_world
                        .get(&rel)
                        .map(|r| r.state.clone())
                        .unwrap_or_else(BlockStateSnapshot::air);
                    if let Some(nbt) = captured_world
                        .get(&rel)
                        .and_then(|r| r.block_entity_nbt.clone())
                    {
                        vault_nbt_updates.insert(vault_pos, nbt);
                    }
                    effects.push(Ae2Effect::SetBlock {
                        dim: alloc.backend_dim.clone(),
                        pos: vault_pos,
                        state: outgoing_to_vault,
                    });
                }
            }
        }

        // Entity swap preserving sub-block relative coordinates
        let world_min_f = Vec3::new(lo.x as f64, lo.y as f64, lo.z as f64);
        let world_max_f = Vec3::new(
            (lo.x + dx) as f64,
            (lo.y + dy) as f64,
            (lo.z + dz) as f64,
        );
        let vault_min_f = Vec3::new(
            alloc.vault_origin.x as f64,
            alloc.vault_origin.y as f64,
            alloc.vault_origin.z as f64,
        );

        let mut new_vault_entities = Vec::new();
        let mut teleported = 0usize;
        for &(entity_id, wpos, ref kind) in world_entities {
            if wpos.x >= world_min_f.x
                && wpos.x < world_max_f.x
                && wpos.y >= world_min_f.y
                && wpos.y < world_max_f.y
                && wpos.z >= world_min_f.z
                && wpos.z < world_max_f.z
            {
                let rel = wpos.sub(world_min_f);
                new_vault_entities.push(SpatialEntityRecord {
                    entity_id,
                    rel_pos: rel,
                    kind: kind.clone(),
                });
                effects.push(Ae2Effect::TeleportEntity {
                    entity_id,
                    target_dim: alloc.backend_dim.clone(),
                    target_pos: vault_min_f.add(rel),
                });
                teleported += 1;
            }
        }

        let old_vault_entities = self
            .vault_entities
            .insert(plot_id, new_vault_entities)
            .unwrap_or_default();
        for ent in old_vault_entities {
            effects.push(Ae2Effect::TeleportEntity {
                entity_id: ent.entity_id,
                target_dim: world_dim.clone(),
                target_pos: world_min_f.add(ent.rel_pos),
            });
            teleported += 1;
        }

        Ok(SpatialSwapOutcome {
            plot_id,
            swapped_block_count: captured_world.len(),
            teleported_entity_count: teleported,
            energy_consumed_mae: cost,
            effects,
            world_nbt_updates,
            vault_nbt_updates,
        })
    }
}

impl Acceleratable for SpatialPlotManager {
    fn tick_policy(&self) -> TickPolicy {
        TickPolicy::Immune
    }

    fn tick_with_scale(&mut self, _dt_multiplier: u32) {}
}

/// Spatial Anchor state maintaining powered `SetChunkTicket` coverage around an ME network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpatialAnchorState {
    pub owner_name: String,
    pub active_chunks: BTreeSet<(DimensionId, ChunkPos)>,
    pub overlay_visible: bool,
    pub active: bool,
}

impl SpatialAnchorState {
    pub fn new(owner_name: impl Into<String>) -> Self {
        Self {
            owner_name: owner_name.into(),
            active_chunks: BTreeSet::new(),
            overlay_visible: false,
            active: false,
        }
    }

    /// Computes Spatial Anchor upkeep: `80 + n*(n+1)/2` AE/t for `n` chunks, scaled by config.
    pub fn power_drain_mae_per_tick(chunk_count: usize, cfg: &PowerConfig) -> u128 {
        if chunk_count == 0 {
            return 0;
        }
        let c = chunk_count as u128;
        let base = (80 + (c * (c + 1)) / 2) * MAE_PER_AE;
        ((base as f64) * cfg.power_usage_multiplier.max(0.0)).round() as u128
    }

    /// Reconciles active chunk tickets with network power; releases all tickets when unpowered.
    pub fn sync_chunk_tickets(
        &mut self,
        desired_chunks: &[(DimensionId, ChunkPos)],
        energy: &mut EnergyGrid,
        cfg: &PowerConfig,
    ) -> Vec<Ae2Effect> {
        let desired_set: BTreeSet<(DimensionId, ChunkPos)> =
            desired_chunks.iter().cloned().collect();
        let cost = Self::power_drain_mae_per_tick(desired_set.len(), cfg);

        let funded = if cost == 0 {
            true
        } else {
            let sim = energy.extract_power(cost, Actionable::Simulate);
            if sim >= cost {
                energy.extract_power(cost, Actionable::Modulate) >= cost
            } else {
                false
            }
        };

        let target_set = if funded { desired_set } else { BTreeSet::new() };
        let mut effects = Vec::new();

        for (dim, chunk) in self.active_chunks.difference(&target_set) {
            effects.push(Ae2Effect::SetChunkTicket {
                dim: dim.clone(),
                chunk: *chunk,
                owner: self.owner_name.clone(),
                enabled: false,
            });
        }
        for (dim, chunk) in target_set.difference(&self.active_chunks) {
            effects.push(Ae2Effect::SetChunkTicket {
                dim: dim.clone(),
                chunk: *chunk,
                owner: self.owner_name.clone(),
                enabled: true,
            });
        }

        self.active_chunks = target_set;
        self.active = funded && !self.active_chunks.is_empty();
        effects
    }
}
