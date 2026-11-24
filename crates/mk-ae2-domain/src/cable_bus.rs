//! Single-block multipart CableBus domain state, neighbor edge rules, 1,024-state projection,
//! and 19-box sub-voxel raycasting (`cable_bus.rs`).

use serde::{Deserialize, Serialize};

use super::acl::engine::Identifier;
use super::contracts::{AEColor, ChannelMode, Facing};
use super::grid_graph::GridEdgeKind;

/// All 5 AE2 cable tiers across 17 [`AEColor`] variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CableType {
    Glass,
    Covered,
    Smart,
    DenseCovered,
    DenseSmart,
}

impl CableType {
    pub const fn is_dense(self) -> bool {
        matches!(self, Self::DenseCovered | Self::DenseSmart)
    }

    pub const fn is_smart(self) -> bool {
        matches!(self, Self::Smart | Self::DenseSmart)
    }

    pub const fn channel_capacity(self, mode: ChannelMode) -> Option<u32> {
        if self.is_dense() {
            mode.dense_cable_limit()
        } else {
            mode.cable_limit()
        }
    }

    /// Half-width in normalized block coordinates `[0.0, 1.0]`.
    pub const fn core_half_width(self) -> f64 {
        match self {
            Self::Glass => 2.0 / 16.0,
            Self::Covered | Self::Smart => 3.0 / 16.0,
            Self::DenseCovered | Self::DenseSmart => 5.0 / 16.0,
        }
    }
}

/// Center cable sitting inside a `CableBusState` block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreCableState {
    pub cable_type: CableType,
    pub color: AEColor,
    pub used_channels: u32,
    pub powered: bool,
    /// Bitmask indexed by `Facing::bit_index()` (`0..6`).
    pub connected_mask: u8,
}

impl CoreCableState {
    pub const fn new(cable_type: CableType, color: AEColor) -> Self {
        Self {
            cable_type,
            color,
            used_channels: 0,
            powered: false,
            connected_mask: 0,
        }
    }

    pub const fn is_connected(&self, face: Facing) -> bool {
        (self.connected_mask & (1 << face.bit_index())) != 0
    }

    pub fn set_connected(&mut self, face: Facing, connected: bool) {
        let bit = 1u8 << face.bit_index();
        if connected {
            self.connected_mask |= bit;
        } else {
            self.connected_mask &= !bit;
        }
    }
}

/// Brightness tiers matching AE2 illuminated panel variants (`0/5/11/15` quantization).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IlluminatedPanelTier {
    Bright,
    SemiDark,
    Dark,
}

impl IlluminatedPanelTier {
    pub const fn light_level(self) -> u8 {
        match self {
            Self::Bright => 15,
            Self::SemiDark => 11,
            Self::Dark => 5,
        }
    }
}

/// Directional subpart attachable to any of the 6 faces of a non-dense `CableBusState`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CablePartKind {
    QuartzFiber,
    ToggleBus {
        inverted: bool,
        powered: bool,
    },
    CableAnchor,
    IlluminatedPanel {
        tier: IlluminatedPanelTier,
        color: AEColor,
    },
    Terminal {
        color: AEColor,
    },
    CraftingTerminal {
        color: AEColor,
    },
    PatternEncodingTerminal {
        color: AEColor,
    },
    PatternAccessTerminal {
        color: AEColor,
    },
    StorageMonitor {
        color: AEColor,
        locked: bool,
        displayed_item: Option<Identifier>,
        displayed_count: u128,
    },
    ConversionMonitor {
        color: AEColor,
        locked: bool,
        displayed_item: Option<Identifier>,
        displayed_count: u128,
    },
    ImportBus,
    ExportBus,
    StorageBus,
    StorageLevelEmitter,
    EnergyLevelEmitter,
    AnnihilationPlane,
    FormationPlane,
    EnergyAcceptorPart,
    InterfacePart,
    PatternProviderPart,
    P2pTunnel {
        tunnel_type: Identifier,
        frequency: u64,
        is_input: bool,
    },
    CustomPart {
        part_id: Identifier,
        requires_channel: bool,
        emits_light: u8,
    },
}

impl CablePartKind {
    pub const fn requires_channel(&self) -> bool {
        match self {
            Self::QuartzFiber
            | Self::ToggleBus { .. }
            | Self::CableAnchor
            | Self::IlluminatedPanel { .. }
            | Self::EnergyAcceptorPart => false,
            Self::CustomPart {
                requires_channel, ..
            } => *requires_channel,
            _ => true,
        }
    }

    pub const fn emits_light(&self) -> u8 {
        match self {
            Self::IlluminatedPanel { tier, .. } => tier.light_level(),
            Self::Terminal { .. }
            | Self::CraftingTerminal { .. }
            | Self::PatternEncodingTerminal { .. }
            | Self::PatternAccessTerminal { .. }
            | Self::StorageMonitor { .. }
            | Self::ConversionMonitor { .. } => 11,
            Self::CustomPart { emits_light, .. } => *emits_light,
            _ => 0,
        }
    }

    pub const fn is_power_bridge(&self) -> bool {
        matches!(self, Self::QuartzFiber)
    }

    pub const fn blocks_full_cable_connection(&self) -> bool {
        match self {
            Self::ToggleBus { inverted, powered } => !(*powered ^ *inverted),
            _ => true,
        }
    }

    /// Sub-voxel AABB `[0.0, 1.0]^3` for this part attached to `face`.
    pub const fn aabb_on_face(&self, face: Facing) -> Aabb {
        match self {
            Self::CableAnchor | Self::QuartzFiber | Self::ToggleBus { .. } => {
                face_box(face, 5.0 / 16.0, 11.0 / 16.0, 0.0, 3.0 / 16.0)
            }
            Self::IlluminatedPanel { .. }
            | Self::Terminal { .. }
            | Self::CraftingTerminal { .. }
            | Self::PatternEncodingTerminal { .. }
            | Self::PatternAccessTerminal { .. }
            | Self::StorageMonitor { .. }
            | Self::ConversionMonitor { .. }
            | Self::AnnihilationPlane
            | Self::FormationPlane => face_box(face, 2.0 / 16.0, 14.0 / 16.0, 0.0, 2.0 / 16.0),
            _ => face_box(face, 4.0 / 16.0, 12.0 / 16.0, 0.0, 4.0 / 16.0),
        }
    }
}

/// Facade plate disguised as an arbitrary block on one of the 6 CableBus faces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacadeState {
    pub mimic_block_id: Identifier,
    pub mimic_light_level: u8,
    pub opaque: bool,
}

impl FacadeState {
    pub fn new(mimic_block_id: Identifier, mimic_light_level: u8, opaque: bool) -> Self {
        Self {
            mimic_block_id,
            mimic_light_level: mimic_light_level.min(15),
            opaque,
        }
    }

    pub const fn aabb_on_face(face: Facing) -> Aabb {
        face_box(face, 0.0, 1.0, 0.0, 2.0 / 16.0)
    }
}

/// Axis-aligned bounding box in block-local `[0.0, 1.0]^3` coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    /// Exact branchless slab ray-AABB intersection in `[0.0, max_dist]`.
    pub fn intersect_ray(&self, origin: [f64; 3], dir: [f64; 3], max_dist: f64) -> Option<f64> {
        let mut tmin = 0.0_f64;
        let mut tmax = max_dist;
        for axis in 0..3 {
            let d = dir[axis];
            if d.abs() < 1e-12 {
                if origin[axis] < self.min[axis] || origin[axis] > self.max[axis] {
                    return None;
                }
            } else {
                let inv = 1.0 / d;
                let mut t1 = (self.min[axis] - origin[axis]) * inv;
                let mut t2 = (self.max[axis] - origin[axis]) * inv;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax {
                    return None;
                }
            }
        }
        Some(tmin)
    }
}

const fn face_box(face: Facing, lat_min: f64, lat_max: f64, d_near: f64, d_far: f64) -> Aabb {
    match face {
        Facing::Down => Aabb {
            min: [lat_min, d_near, lat_min],
            max: [lat_max, d_far, lat_max],
        },
        Facing::Up => Aabb {
            min: [lat_min, 1.0 - d_far, lat_min],
            max: [lat_max, 1.0 - d_near, lat_max],
        },
        Facing::North => Aabb {
            min: [lat_min, lat_min, d_near],
            max: [lat_max, lat_max, d_far],
        },
        Facing::South => Aabb {
            min: [lat_min, lat_min, 1.0 - d_far],
            max: [lat_max, lat_max, 1.0 - d_near],
        },
        Facing::West => Aabb {
            min: [d_near, lat_min, lat_min],
            max: [d_far, lat_max, lat_max],
        },
        Facing::East => Aabb {
            min: [1.0 - d_far, lat_min, lat_min],
            max: [1.0 - d_near, lat_max, lat_max],
        },
    }
}

/// Specific sub-voxel element hit by player look ray / wrench interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubVoxelHit {
    CoreCable,
    CableArm(Facing),
    Part(Facing),
    Facade(Facing),
}

impl SubVoxelHit {
    const fn priority_rank(self) -> u8 {
        match self {
            Self::Facade(_) => 0,
            Self::Part(_) => 1,
            Self::CableArm(_) => 2,
            Self::CoreCable => 3,
        }
    }
}

/// Projection onto the 1,024-state `ae2:cable_bus` blockstate declaration in `.hmod`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CableBusBlockStateKey {
    pub north: bool,
    pub south: bool,
    pub east: bool,
    pub west: bool,
    pub up: bool,
    pub down: bool,
    pub solid_facade: bool,
    pub waterlogged: bool,
    /// Discrete light level matching Horizon declaration: `0 | 5 | 11 | 15`.
    pub light_tier: u8,
}

impl CableBusBlockStateKey {
    pub const fn quantize_light(raw: u8) -> u8 {
        if raw == 0 {
            0
        } else if raw <= 5 {
            5
        } else if raw <= 11 {
            11
        } else {
            15
        }
    }
}

/// Full per-block state of `ae2:cable_bus`: optional core cable + 6 directional parts + 6 facades.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CableBusState {
    pub core: Option<CoreCableState>,
    pub parts: [Option<CablePartKind>; 6],
    pub facades: [Option<FacadeState>; 6],
    pub waterlogged: bool,
    pub hide_facades: bool,
}

impl CableBusState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn has_any_part(&self) -> bool {
        self.parts.iter().any(Option::is_some)
    }

    pub fn is_empty(&self) -> bool {
        self.core.is_none() && !self.has_any_part() && self.facades.iter().all(Option::is_none)
    }

    pub fn set_core_cable(&mut self, core: CoreCableState) -> Result<(), &'static str> {
        if core.cable_type.is_dense() && self.has_any_part() {
            return Err("dense cables cannot host directional face parts");
        }
        self.core = Some(core);
        Ok(())
    }

    pub fn remove_core_cable(&mut self) -> Option<CoreCableState> {
        self.core.take()
    }

    pub fn attach_part(&mut self, face: Facing, part: CablePartKind) -> Result<(), &'static str> {
        if let Some(core) = &self.core
            && core.cable_type.is_dense()
        {
            return Err("dense cables accept facades only, not directional parts");
        }
        let slot = &mut self.parts[face.bit_index() as usize];
        if slot.is_some() {
            return Err("cable bus face already holds a part");
        }
        *slot = Some(part);
        Ok(())
    }

    pub fn remove_part(&mut self, face: Facing) -> Option<CablePartKind> {
        self.parts[face.bit_index() as usize].take()
    }

    pub fn attach_facade(&mut self, face: Facing, facade: FacadeState) -> Result<(), &'static str> {
        let slot = &mut self.facades[face.bit_index() as usize];
        if slot.is_some() {
            return Err("cable bus face already holds a facade");
        }
        *slot = Some(facade);
        Ok(())
    }

    pub fn remove_facade(&mut self, face: Facing) -> Option<FacadeState> {
        self.facades[face.bit_index() as usize].take()
    }

    /// Computes whether `self` connects to `neighbor` across `face`, distinguishing `Full` vs `PowerOnly`.
    pub fn connection_to_neighbor(
        &self,
        face: Facing,
        neighbor: &CableBusState,
    ) -> Option<GridEdgeKind> {
        let opp = face.opposite();
        let part_a = &self.parts[face.bit_index() as usize];
        let part_b = &neighbor.parts[opp.bit_index() as usize];

        if matches!(part_a, Some(CablePartKind::CableAnchor))
            || matches!(part_b, Some(CablePartKind::CableAnchor))
        {
            return None;
        }

        let has_power_bridge = part_a.as_ref().is_some_and(CablePartKind::is_power_bridge)
            || part_b.as_ref().is_some_and(CablePartKind::is_power_bridge);
        if has_power_bridge {
            let side_a_can = self.core.is_some() || part_a.is_some();
            let side_b_can = neighbor.core.is_some() || part_b.is_some();
            return if side_a_can && side_b_can {
                Some(GridEdgeKind::PowerOnly)
            } else {
                None
            };
        }

        if part_a
            .as_ref()
            .is_some_and(CablePartKind::blocks_full_cable_connection)
            || part_b
                .as_ref()
                .is_some_and(CablePartKind::blocks_full_cable_connection)
        {
            return None;
        }

        let (Some(ca), Some(cb)) = (&self.core, &neighbor.core) else {
            return None;
        };
        if ca.color.matches(cb.color) {
            Some(GridEdgeKind::Full)
        } else {
            None
        }
    }

    /// Projects this multipart bus onto one of the 1,024 static Horizon blockstates.
    pub fn blockstate_key(&self) -> CableBusBlockStateKey {
        let connected = |face: Facing| -> bool {
            self.core
                .as_ref()
                .is_some_and(|c| c.is_connected(face))
        };
        let mut raw_light = 0u8;
        for part in self.parts.iter().flatten() {
            raw_light = raw_light.max(part.emits_light());
        }
        for facade in self.facades.iter().flatten() {
            raw_light = raw_light.max(facade.mimic_light_level);
        }

        CableBusBlockStateKey {
            north: connected(Facing::North),
            south: connected(Facing::South),
            east: connected(Facing::East),
            west: connected(Facing::West),
            up: connected(Facing::Up),
            down: connected(Facing::Down),
            solid_facade: self.facades.iter().flatten().any(|f| f.opaque),
            waterlogged: self.waterlogged,
            light_tier: CableBusBlockStateKey::quantize_light(raw_light),
        }
    }

    /// Tests all active sub-voxel boxes (Core + 6 Arms + 6 Parts + 6 Facades) in block-local coords.
    pub fn raycast_subvoxel(
        &self,
        local_origin: [f64; 3],
        dir: [f64; 3],
        max_dist: f64,
    ) -> Option<(SubVoxelHit, f64)> {
        let mut best: Option<(SubVoxelHit, f64)> = None;
        let mut consider = |hit: SubVoxelHit, aabb: Aabb| {
            if let Some(t) = aabb.intersect_ray(local_origin, dir, max_dist) {
                match best {
                    None => best = Some((hit, t)),
                    Some((best_hit, best_t)) => {
                        if t + 1e-6 < best_t
                            || ((t - best_t).abs() <= 1e-6
                                && hit.priority_rank() < best_hit.priority_rank())
                        {
                            best = Some((hit, t));
                        }
                    }
                }
            }
        };

        if !self.hide_facades {
            for face in Facing::ALL {
                if self.facades[face.bit_index() as usize].is_some() {
                    consider(SubVoxelHit::Facade(face), FacadeState::aabb_on_face(face));
                }
            }
        }

        for face in Facing::ALL {
            if let Some(part) = &self.parts[face.bit_index() as usize] {
                consider(SubVoxelHit::Part(face), part.aabb_on_face(face));
            }
        }

        if let Some(core) = &self.core {
            let hw = core.cable_type.core_half_width();
            let lo = 0.5 - hw;
            let hi = 0.5 + hw;

            for face in Facing::ALL {
                let connected = core.is_connected(face);
                let has_part = self.parts[face.bit_index() as usize].is_some();
                if connected || has_part {
                    let arm = face_box(face, lo, hi, 0.0, lo);
                    consider(SubVoxelHit::CableArm(face), arm);
                }
            }

            consider(
                SubVoxelHit::CoreCable,
                Aabb {
                    min: [lo, lo, lo],
                    max: [hi, hi, hi],
                },
            );
        }

        best
    }
}
