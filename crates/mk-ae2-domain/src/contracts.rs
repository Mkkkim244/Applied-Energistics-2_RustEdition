//! Shared pure-Rust contracts, color tables, configuration, world query traits, mock hosts,
//! and exhaustive side-effect enums for `mk-ae2-domain`.
//!
//! Flat staging rule: imports ONLY `super::acl::...` (never `crate::...` or `mk_acl_domain::...`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::acl::engine::{
    BlockPos, BlockStateSnapshot, ChunkPos, DimensionId, Identifier, ItemStack, MockWorldHost,
    PlayerId, Vec3, WorldAccess,
};

/// 6-way Minecraft block face / cable bus attachment direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Facing {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Facing {
    pub const ALL: [Self; 6] = [
        Self::Down,
        Self::Up,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];

    pub const fn bit_index(self) -> u8 {
        match self {
            Self::Down => 0,
            Self::Up => 1,
            Self::North => 2,
            Self::South => 3,
            Self::West => 4,
            Self::East => 5,
        }
    }

    pub const fn from_bit_index(idx: u8) -> Option<Self> {
        match idx {
            0 => Some(Self::Down),
            1 => Some(Self::Up),
            2 => Some(Self::North),
            3 => Some(Self::South),
            4 => Some(Self::West),
            5 => Some(Self::East),
            _ => None,
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }

    pub const fn offset(self) -> (i32, i32, i32) {
        match self {
            Self::Down => (0, -1, 0),
            Self::Up => (0, 1, 0),
            Self::North => (0, 0, -1),
            Self::South => (0, 0, 1),
            Self::West => (-1, 0, 0),
            Self::East => (1, 0, 0),
        }
    }

    pub const fn offset_pos(self, pos: BlockPos) -> BlockPos {
        let (dx, dy, dz) = self.offset();
        pos.offset(dx, dy, dz)
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Up => "up",
            Self::North => "north",
            Self::South => "south",
            Self::West => "west",
            Self::East => "east",
        }
    }
}

/// Canonical 17 AE2 cable/paint/terminal colors matching `AEColor.java`
/// (`docs/TEXTURE_AND_GAMEPLAY_PARITY_MATRIX.md` §2.3).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum AEColor {
    White,
    LightGray,
    Gray,
    Black,
    Lime,
    Yellow,
    Orange,
    Brown,
    Red,
    Pink,
    Magenta,
    Purple,
    Blue,
    LightBlue,
    Cyan,
    Green,
    #[default]
    Transparent,
}

impl AEColor {
    pub const ALL: [Self; 17] = [
        Self::White,
        Self::LightGray,
        Self::Gray,
        Self::Black,
        Self::Lime,
        Self::Yellow,
        Self::Orange,
        Self::Brown,
        Self::Red,
        Self::Pink,
        Self::Magenta,
        Self::Purple,
        Self::Blue,
        Self::LightBlue,
        Self::Cyan,
        Self::Green,
        Self::Transparent,
    ];

    pub const DYES: [Self; 16] = [
        Self::White,
        Self::LightGray,
        Self::Gray,
        Self::Black,
        Self::Lime,
        Self::Yellow,
        Self::Orange,
        Self::Brown,
        Self::Red,
        Self::Pink,
        Self::Magenta,
        Self::Purple,
        Self::Blue,
        Self::LightBlue,
        Self::Cyan,
        Self::Green,
    ];

    /// Upstream registration prefix (`fluix` for `Transparent`).
    pub const fn slug(self) -> &'static str {
        match self {
            Self::White => "white",
            Self::LightGray => "light_gray",
            Self::Gray => "gray",
            Self::Black => "black",
            Self::Lime => "lime",
            Self::Yellow => "yellow",
            Self::Orange => "orange",
            Self::Brown => "brown",
            Self::Red => "red",
            Self::Pink => "pink",
            Self::Magenta => "magenta",
            Self::Purple => "purple",
            Self::Blue => "blue",
            Self::LightBlue => "light_blue",
            Self::Cyan => "cyan",
            Self::Green => "green",
            Self::Transparent => "fluix",
        }
    }

    pub const fn en_name(self) -> &'static str {
        match self {
            Self::White => "White",
            Self::LightGray => "Light Gray",
            Self::Gray => "Gray",
            Self::Black => "Black",
            Self::Lime => "Lime",
            Self::Yellow => "Yellow",
            Self::Orange => "Orange",
            Self::Brown => "Brown",
            Self::Red => "Red",
            Self::Pink => "Pink",
            Self::Magenta => "Magenta",
            Self::Purple => "Purple",
            Self::Blue => "Blue",
            Self::LightBlue => "Light Blue",
            Self::Cyan => "Cyan",
            Self::Green => "Green",
            Self::Transparent => "Fluix",
        }
    }

    pub const fn zh_name(self) -> &'static str {
        match self {
            Self::White => "白色",
            Self::LightGray => "淡灰色",
            Self::Gray => "灰色",
            Self::Black => "黑色",
            Self::Lime => "黄绿色",
            Self::Yellow => "黄色",
            Self::Orange => "橙色",
            Self::Brown => "棕色",
            Self::Red => "红色",
            Self::Pink => "粉红色",
            Self::Magenta => "品红色",
            Self::Purple => "紫色",
            Self::Blue => "蓝色",
            Self::LightBlue => "淡蓝色",
            Self::Cyan => "青色",
            Self::Green => "绿色",
            Self::Transparent => "福鲁伊克斯",
        }
    }

    /// Upstream `AEColor.blackVariant` (`TINT_DARK`), 24-bit `0xRRGGBB`.
    pub const fn black_variant(self) -> u32 {
        match self {
            Self::White => 0xB4B4B4,
            Self::LightGray => 0x7E7E7E,
            Self::Gray => 0x4F4F4F,
            Self::Black => 0x131313,
            Self::Lime => 0x4EC04E,
            Self::Yellow => 0xFFCF40,
            Self::Orange => 0xD9782F,
            Self::Brown => 0x6E4A12,
            Self::Red => 0xAA212B,
            Self::Pink => 0xD86EAA,
            Self::Magenta => 0xC15189,
            Self::Purple => 0x6E5CB8,
            Self::Blue => 0x337FF0,
            Self::LightBlue => 0x69B9FF,
            Self::Cyan => 0x22B0AE,
            Self::Green => 0x079B6B,
            Self::Transparent => 0x5A479E,
        }
    }

    /// Upstream `AEColor.mediumVariant` (`TINT_MEDIUM`), 24-bit `0xRRGGBB`.
    pub const fn medium_variant(self) -> u32 {
        match self {
            Self::White => 0xE0E0E0,
            Self::LightGray => 0xA09FA0,
            Self::Gray => 0x6C6B6C,
            Self::Black => 0x272727,
            Self::Lime => 0x70E259,
            Self::Yellow => 0xFFE359,
            Self::Orange => 0xECA23C,
            Self::Brown => 0x7E5C16,
            Self::Red => 0xD73E42,
            Self::Pink => 0xFF99BB,
            Self::Magenta => 0xD5719C,
            Self::Purple => 0x915DCD,
            Self::Blue => 0x3894FF,
            Self::LightBlue => 0x70D2FF,
            Self::Cyan => 0x2FCCB7,
            Self::Green => 0x17B86D,
            Self::Transparent => 0x915DCD,
        }
    }

    /// Upstream `AEColor.whiteVariant` (`TINT_BRIGHT`), 24-bit `0xRRGGBB`.
    pub const fn white_variant(self) -> u32 {
        match self {
            Self::White => 0xF9F9F9,
            Self::LightGray => 0xC4C4C4,
            Self::Gray => 0x949294,
            Self::Black => 0x3B3B3B,
            Self::Lime => 0xB3F86D,
            Self::Yellow => 0xF4FF80,
            Self::Orange => 0xF2BA49,
            Self::Brown => 0x8E6E1A,
            Self::Red => 0xF07665,
            Self::Pink => 0xFBCAD5,
            Self::Magenta => 0xE69EBF,
            Self::Purple => 0xB06FDD,
            Self::Blue => 0x40C1FF,
            Self::LightBlue => 0x80F7FF,
            Self::Cyan => 0x65E8C9,
            Self::Green => 0x32D850,
            Self::Transparent => 0xE2A3E3,
        }
    }

    /// Upstream `AEColor.contrastTextColor`, 24-bit `0xRRGGBB`.
    pub const fn contrast_text_color(self) -> u32 {
        match self {
            Self::Black => 0xFFFFFF,
            _ => 0x000000,
        }
    }

    /// Two cables of `self` and `other` connect iff either is `Transparent` or both match.
    pub const fn matches(self, other: Self) -> bool {
        matches!(self, Self::Transparent)
            || matches!(other, Self::Transparent)
            || self as u8 == other as u8
    }

    /// Converts a 24-bit `0xRRGGBB` integer to `[R, G, B]` bytes.
    pub const fn unpack_rgb(rgb: u32) -> [u8; 3] {
        [((rgb >> 16) & 0xFF) as u8, ((rgb >> 8) & 0xFF) as u8, (rgb & 0xFF) as u8]
    }
}

/// Hot-reloadable ME channel capacity multiplier mode (`config/ae2-server.toml`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelMode {
    #[default]
    Default,
    X2,
    X4,
    Infinite,
}

impl ChannelMode {
    /// Ad-hoc network limit without a Controller (`None` = infinite).
    pub const fn ad_hoc_limit(self) -> Option<u32> {
        match self {
            Self::Default => Some(8),
            Self::X2 => Some(16),
            Self::X4 => Some(32),
            Self::Infinite => None,
        }
    }

    /// Standard cable channel limit (`None` = infinite).
    pub const fn cable_limit(self) -> Option<u32> {
        match self {
            Self::Default => Some(8),
            Self::X2 => Some(16),
            Self::X4 => Some(32),
            Self::Infinite => None,
        }
    }

    /// Dense cable / controller face channel limit (`None` = infinite).
    pub const fn dense_cable_limit(self) -> Option<u32> {
        match self {
            Self::Default => Some(32),
            Self::X2 => Some(64),
            Self::X4 => Some(128),
            Self::Infinite => None,
        }
    }
}

/// Crystal growth policy combining modern 26.3 Budding Certus with classic `rv6-1.12` pure seeds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrystalGrowthMode {
    Budding,
    ClassicSeeds,
    #[default]
    Hybrid,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelsConfig {
    #[serde(default)]
    pub channel_mode: ChannelMode,
}

impl Default for ChannelsConfig {
    fn default() -> Self {
        Self {
            channel_mode: ChannelMode::Default,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrystalConfig {
    #[serde(default)]
    pub crystal_growth_mode: CrystalGrowthMode,
}

impl Default for CrystalConfig {
    fn default() -> Self {
        Self {
            crystal_growth_mode: CrystalGrowthMode::Hybrid,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldConfig {
    #[serde(default)]
    pub crystals: CrystalConfig,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassicSupersetConfig {
    #[serde(default = "default_true")]
    pub enable_classic_grindstone: bool,
    #[serde(default = "default_true")]
    pub enable_classic_security_station: bool,
}

impl Default for ClassicSupersetConfig {
    fn default() -> Self {
        Self {
            enable_classic_grindstone: true,
            enable_classic_security_station: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PowerConfig {
    #[serde(default = "default_ae_num")]
    pub ae_per_fe_numerator: u64,
    #[serde(default = "default_ae_den")]
    pub ae_per_fe_denominator: u64,
    #[serde(default = "default_one_f64")]
    pub power_usage_multiplier: f64,
}

impl Default for PowerConfig {
    fn default() -> Self {
        Self {
            ae_per_fe_numerator: 1,
            ae_per_fe_denominator: 2,
            power_usage_multiplier: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpatialConfig {
    #[serde(default = "default_vault_origin")]
    pub vault_band_origin_x: i32,
    #[serde(default = "default_vault_origin")]
    pub vault_band_origin_z: i32,
}

impl Default for SpatialConfig {
    fn default() -> Self {
        Self {
            vault_band_origin_x: 16_000_000,
            vault_band_origin_z: 16_000_000,
        }
    }
}

const fn default_true() -> bool {
    true
}
const fn default_ae_num() -> u64 {
    1
}
const fn default_ae_den() -> u64 {
    2
}
const fn default_one_f64() -> f64 {
    1.0
}
const fn default_vault_origin() -> i32 {
    16_000_000
}

/// Hot-reloadable server configuration persisted in `config/ae2-server.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ae2ServerConfig {
    #[serde(default)]
    pub channels: ChannelsConfig,
    #[serde(default)]
    pub world: WorldConfig,
    #[serde(default)]
    pub classic_superset: ClassicSupersetConfig,
    #[serde(default)]
    pub power: PowerConfig,
    #[serde(default)]
    pub spatial: SpatialConfig,
}

impl Ae2ServerConfig {
    pub fn from_toml_str(src: &str) -> Result<Self, String> {
        toml::from_str(src).map_err(|e| format!("invalid ae2-server.toml: {e}"))
    }

    pub fn to_toml_string(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|e| format!("failed to serialize ae2-server.toml: {e}"))
    }
}

/// Deterministic splitmix64 PRNG for meteorite craters, quartz growth, and tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    pub fn next_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64) / ((1u64 << 53) as f64)
    }

    pub fn gen_range(&mut self, bound: u64) -> u64 {
        if bound <= 1 {
            0
        } else {
            self.next_u64() % bound
        }
    }
}

/// Two-phase storage/energy operation mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actionable {
    Simulate,
    Modulate,
}

/// Redstone sensitivity mode shared by buses, emitters, toggle buses, and machines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedstoneMode {
    #[default]
    Ignore,
    HighSignal,
    LowSignal,
    SignalPulse,
}

impl RedstoneMode {
    pub const fn is_active(self, signal: RedstoneSignalState) -> bool {
        match self {
            Self::Ignore => true,
            Self::HighSignal => signal.power > 0,
            Self::LowSignal => signal.power == 0,
            Self::SignalPulse => signal.rising_edge,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedstoneSignalState {
    pub power: u8,
    pub rising_edge: bool,
}

/// Durability/component matching policy for Fuzzy Card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FuzzyMode {
    #[default]
    IgnoreAll,
    Percent99,
    Percent75,
    Percent50,
    Percent25,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessRestriction {
    NoAccess,
    Read,
    Write,
    #[default]
    ReadWrite,
}

impl AccessRestriction {
    pub const fn allows_read(self) -> bool {
        matches!(self, Self::Read | Self::ReadWrite)
    }

    pub const fn allows_write(self) -> bool {
        matches!(self, Self::Write | Self::ReadWrite)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageFilter {
    #[default]
    ExtractableOnly,
    Storage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerUnits {
    #[default]
    Ae,
    Fe,
    Eu,
}

impl PowerUnits {
    /// Converts `amount` from `self` into `target` using standard `1 AE = 2 FE`, `1 EU = 4 FE = 2 AE`.
    pub const fn convert(self, amount: u128, target: Self) -> u128 {
        if self as u8 == target as u8 {
            return amount;
        }
        let ae = match self {
            Self::Ae => amount,
            Self::Fe => amount / 2,
            Self::Eu => amount.saturating_mul(2),
        };
        match target {
            Self::Ae => ae,
            Self::Fe => ae.saturating_mul(2),
            Self::Eu => ae / 2,
        }
    }
}

/// Snapshot of an adjacent container inventory seen by an Import/Export/Storage Bus or Pattern Provider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdjacentInventorySnapshot {
    pub pos: BlockPos,
    pub face: Facing,
    pub slots: Vec<Option<ItemStack>>,
}

/// Snapshot of an adjacent fluid tank seen by a Fluid Storage/Import/Export Bus.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdjacentFluidSnapshot {
    pub pos: BlockPos,
    pub face: Facing,
    pub fluid_id: Option<Identifier>,
    pub amount_mb: u128,
    pub capacity_mb: u128,
}

/// Snapshot of an interacting or nearby player.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerSnapshot {
    pub player_id: PlayerId,
    pub dim: DimensionId,
    pub pos: Vec3,
    pub sneaking: bool,
    pub creative: bool,
    pub held_main: Option<ItemStack>,
    pub held_off: Option<ItemStack>,
}

/// Read-only world abstraction queried by pure-Rust AE2 state machines.
pub trait Ae2WorldQuery {
    fn get_block(&self, dim: &DimensionId, pos: BlockPos) -> BlockStateSnapshot;
    fn is_chunk_loaded(&self, dim: &DimensionId, chunk: ChunkPos) -> bool;
    fn may_build(&self, player: PlayerId, dim: &DimensionId, pos: BlockPos) -> bool;
    fn day_time(&self, dim: &DimensionId) -> u64;
    fn biome_at(&self, dim: &DimensionId, pos: BlockPos) -> Identifier;
    fn redstone_signal(&self, dim: &DimensionId, pos: BlockPos, face: Facing) -> RedstoneSignalState;
    fn adjacent_inventory(
        &self,
        dim: &DimensionId,
        pos: BlockPos,
        face: Facing,
    ) -> Option<AdjacentInventorySnapshot>;
    fn adjacent_fluid(
        &self,
        dim: &DimensionId,
        pos: BlockPos,
        face: Facing,
    ) -> Option<AdjacentFluidSnapshot>;
}

/// Pure-Rust deterministic mock world backing unit & integration tests.
#[derive(Debug, Default)]
pub struct MockAe2World {
    pub host: MockWorldHost,
    pub fluids: BTreeMap<(DimensionId, BlockPos), (Option<Identifier>, u128, u128)>,
    pub redstone: BTreeMap<(DimensionId, BlockPos, Facing), RedstoneSignalState>,
    pub empty_containers: BTreeSet<(DimensionId, BlockPos)>,
}

impl MockAe2World {
    pub fn new() -> Self {
        Self {
            host: MockWorldHost::new(),
            fluids: BTreeMap::new(),
            redstone: BTreeMap::new(),
            empty_containers: BTreeSet::new(),
        }
    }

    pub fn set_fluid_tank(
        &mut self,
        dim: DimensionId,
        pos: BlockPos,
        fluid_id: Option<Identifier>,
        amount_mb: u128,
        capacity_mb: u128,
    ) {
        self.fluids.insert((dim, pos), (fluid_id, amount_mb, capacity_mb));
    }

    pub fn set_redstone(
        &mut self,
        dim: DimensionId,
        pos: BlockPos,
        face: Facing,
        signal: RedstoneSignalState,
    ) {
        self.redstone.insert((dim, pos, face), signal);
    }
}

impl Ae2WorldQuery for MockAe2World {
    fn get_block(&self, dim: &DimensionId, pos: BlockPos) -> BlockStateSnapshot {
        self.host.get_block(dim, pos)
    }

    fn is_chunk_loaded(&self, dim: &DimensionId, chunk: ChunkPos) -> bool {
        self.host.is_chunk_loaded(dim, chunk)
    }

    fn may_build(&self, player: PlayerId, dim: &DimensionId, pos: BlockPos) -> bool {
        self.host.may_build(player, dim, pos)
    }

    fn day_time(&self, dim: &DimensionId) -> u64 {
        self.host.day_time(dim)
    }

    fn biome_at(&self, dim: &DimensionId, pos: BlockPos) -> Identifier {
        self.host.biome_at(dim, pos)
    }

    fn redstone_signal(&self, dim: &DimensionId, pos: BlockPos, face: Facing) -> RedstoneSignalState {
        self.redstone
            .get(&(dim.clone(), pos, face))
            .copied()
            .unwrap_or_default()
    }

    fn adjacent_inventory(
        &self,
        dim: &DimensionId,
        pos: BlockPos,
        face: Facing,
    ) -> Option<AdjacentInventorySnapshot> {
        let target = face.offset_pos(pos);
        let vec = self.host.containers.get(&(dim.clone(), target))?;
        Some(AdjacentInventorySnapshot {
            pos: target,
            face,
            slots: vec.clone(),
        })
    }

    fn adjacent_fluid(
        &self,
        dim: &DimensionId,
        pos: BlockPos,
        face: Facing,
    ) -> Option<AdjacentFluidSnapshot> {
        let target = face.offset_pos(pos);
        let (fluid_id, amount_mb, capacity_mb) = self.fluids.get(&(dim.clone(), target))?;
        Some(AdjacentFluidSnapshot {
            pos: target,
            face,
            fluid_id: fluid_id.clone(),
            amount_mb: *amount_mb,
            capacity_mb: *capacity_mb,
        })
    }
}

/// Exhaustive side-effects emitted by AE2 domain state machines for the native adapter to flush
/// after dropping domain `RwLock` guards (enforcing Horizon non-reentrancy).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Ae2Effect {
    SetBlock {
        dim: DimensionId,
        pos: BlockPos,
        state: BlockStateSnapshot,
    },
    SyncBlockEntity {
        dim: DimensionId,
        pos: BlockPos,
    },
    SpawnItem {
        dim: DimensionId,
        pos: Vec3,
        stack: ItemStack,
    },
    PlaySound {
        dim: DimensionId,
        pos: Vec3,
        sound_id: Identifier,
        volume: f32,
        pitch: f32,
    },
    SpawnParticle {
        dim: DimensionId,
        pos: Vec3,
        particle_id: Identifier,
        color_rgb: u32,
        count: u16,
    },
    InsertContainerItem {
        dim: DimensionId,
        pos: BlockPos,
        face: Facing,
        stack: ItemStack,
    },
    ExtractContainerItem {
        dim: DimensionId,
        pos: BlockPos,
        face: Facing,
        slot: usize,
        count: u32,
    },
    MutateFluidTank {
        dim: DimensionId,
        pos: BlockPos,
        face: Facing,
        fluid_id: Option<Identifier>,
        delta_mb: i128,
    },
    TeleportEntity {
        entity_id: u64,
        target_dim: DimensionId,
        target_pos: Vec3,
    },
    SetChunkTicket {
        dim: DimensionId,
        chunk: ChunkPos,
        owner: String,
        enabled: bool,
    },
    NotifyPlayerChat {
        player: PlayerId,
        message: String,
    },
    PushTerminalDelta {
        player: PlayerId,
        menu_id: Identifier,
        payload_json: String,
    },
}

/// Serde adapter serializing any `BTreeMap<K, V>` as JSON arrays of `[K, V]` pairs so
/// non-string struct keys (`BlockPos`, `AeKey`, etc.) serialize cleanly without string hacks.
pub mod serde_pairs {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<K, V, S>(map: &BTreeMap<K, V>, serializer: S) -> Result<S::Ok, S::Error>
    where
        K: Serialize,
        V: Serialize,
        S: Serializer,
    {
        let entries: Vec<(&K, &V)> = map.iter().collect();
        entries.serialize(serializer)
    }

    pub fn deserialize<'de, K, V, D>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
    where
        K: Ord + Deserialize<'de>,
        V: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        let entries: Vec<(K, V)> = Vec::deserialize(deserializer)?;
        Ok(entries.into_iter().collect())
    }
}

/// Serde adapter for nested `BTreeMap<K1, BTreeMap<K2, V>>` (`vault_blocks`, etc.).
pub mod serde_nested_pairs {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<K1, K2, V, S>(
        map: &BTreeMap<K1, BTreeMap<K2, V>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        K1: Serialize,
        K2: Serialize,
        V: Serialize,
        S: Serializer,
    {
        let outer: Vec<(&K1, Vec<(&K2, &V)>)> = map
            .iter()
            .map(|(k1, inner)| (k1, inner.iter().collect()))
            .collect();
        outer.serialize(serializer)
    }

    pub fn deserialize<'de, K1, K2, V, D>(
        deserializer: D,
    ) -> Result<BTreeMap<K1, BTreeMap<K2, V>>, D::Error>
    where
        K1: Ord + Deserialize<'de>,
        K2: Ord + Deserialize<'de>,
        V: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        let outer: Vec<(K1, Vec<(K2, V)>)> = Vec::deserialize(deserializer)?;
        Ok(outer
            .into_iter()
            .map(|(k1, inner)| (k1, inner.into_iter().collect()))
            .collect())
    }
}
