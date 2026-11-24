//! Overflow-resistant `u128` AEKey ledger, Storage Cells (`1k`–`256k`), 9 upgrade cards,
//! Drive / ME Chest / Cell Workbench / IO Port / Matter Condenser, and `IndexedStoragePort`
//! (`storage_cells.rs`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::acl::automation::IndexedStoragePort;
use super::acl::engine::Identifier;
use super::acl::materials::TagRegistry;
use super::acl::resource::{ArcaneChannel, EnergyUnit, Quantity, ResourceKey};
use super::contracts::{Actionable, FuzzyMode};
use super::energy_grid::MAE_PER_AE;
use super::grid_graph::GridNodeId;

/// Broad channel classification of an [`AeKey`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AeKeyType {
    Item,
    Fluid,
    Gas,
    Energy,
    Arcane,
}

/// Canonical AE2 resource key bridging `mk_acl::resource::ResourceKey` with optional component
/// digest and durability percentage for exact vs Fuzzy matching.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AeKey {
    pub resource: ResourceKey,
    pub component_fingerprint: Option<u64>,
    pub durability_percent: Option<u8>,
}

impl AeKey {
    pub fn from_resource_key(resource: ResourceKey) -> Self {
        Self {
            resource,
            component_fingerprint: None,
            durability_percent: None,
        }
    }

    pub fn to_resource_key(&self) -> ResourceKey {
        self.resource.clone()
    }

    pub fn item(id: impl Into<String>) -> Self {
        Self::from_resource_key(ResourceKey::item(id))
    }

    pub fn item_with_components(
        id: impl Into<String>,
        component_fingerprint: Option<u64>,
        durability_percent: Option<u8>,
    ) -> Self {
        Self {
            resource: ResourceKey::item(id),
            component_fingerprint,
            durability_percent: durability_percent.map(|d| d.min(100)),
        }
    }

    pub fn fluid(id: impl Into<String>) -> Self {
        Self::from_resource_key(ResourceKey::fluid(id))
    }

    pub fn gas(id: impl Into<String>) -> Self {
        Self::from_resource_key(ResourceKey::Gas(Identifier::unchecked(id)))
    }

    pub fn energy(unit: EnergyUnit) -> Self {
        Self::from_resource_key(ResourceKey::Energy(unit))
    }

    pub fn mana() -> Self {
        Self::from_resource_key(ResourceKey::mana())
    }

    pub fn starlight() -> Self {
        Self::from_resource_key(ResourceKey::starlight())
    }

    pub fn arcane(channel: ArcaneChannel) -> Self {
        Self::from_resource_key(ResourceKey::Arcane(channel))
    }

    pub const fn key_type(&self) -> AeKeyType {
        match &self.resource {
            ResourceKey::Item(_) => AeKeyType::Item,
            ResourceKey::Fluid(_) => AeKeyType::Fluid,
            ResourceKey::Gas(_) => AeKeyType::Gas,
            ResourceKey::Energy(_) => AeKeyType::Energy,
            ResourceKey::Arcane(_) => AeKeyType::Arcane,
        }
    }

    /// Units fitting inside 1 storage byte (`8` for Items, `8_000` mB/units for Fluids/Gas/Arcane).
    pub const fn units_per_byte(&self) -> u64 {
        match self.key_type() {
            AeKeyType::Item => 8,
            _ => 8_000,
        }
    }

    /// Evaluates Fuzzy Card durability/component matching against `filter`.
    pub fn matches_fuzzy(&self, filter: &Self, mode: FuzzyMode) -> bool {
        if self.resource != filter.resource {
            return false;
        }
        let threshold = match mode {
            FuzzyMode::IgnoreAll => return true,
            FuzzyMode::Percent99 => 99,
            FuzzyMode::Percent75 => 75,
            FuzzyMode::Percent50 => 50,
            FuzzyMode::Percent25 => 25,
        };
        let self_pct = self.durability_percent.unwrap_or(100);
        let filter_pct = filter.durability_percent.unwrap_or(100);
        (self_pct >= threshold) == (filter_pct >= threshold)
    }
}

/// Deterministic `u128` multi-key quantity map backing ME Cells and Network inventories.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyCounter {
    #[serde(with = "super::contracts::serde_pairs")]
    entries: BTreeMap<AeKey, u128>,
}

impl KeyCounter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &AeKey) -> u128 {
        self.entries.get(key).copied().unwrap_or(0)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_amount(&self) -> u128 {
        self.entries
            .values()
            .fold(0u128, |acc, &v| acc.saturating_add(v))
    }

    pub fn add(&mut self, key: AeKey, delta: u128) {
        if delta == 0 {
            return;
        }
        let slot = self.entries.entry(key).or_insert(0);
        *slot = slot.saturating_add(delta);
    }

    pub fn remove(&mut self, key: &AeKey, max_amount: u128) -> u128 {
        if max_amount == 0 {
            return 0;
        }
        let Some(cur) = self.entries.get_mut(key) else {
            return 0;
        };
        let taken = (*cur).min(max_amount);
        *cur -= taken;
        if *cur == 0 {
            self.entries.remove(key);
        }
        taken
    }

    pub fn set(&mut self, key: AeKey, amount: u128) {
        if amount == 0 {
            self.entries.remove(&key);
        } else {
            self.entries.insert(key, amount);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&AeKey, &u128)> {
        self.entries.iter()
    }

    pub fn find_fuzzy<'a>(&'a self, filter: &AeKey, mode: FuzzyMode) -> Vec<(&'a AeKey, u128)> {
        self.entries
            .iter()
            .filter_map(|(k, &v)| {
                if k.matches_fuzzy(filter, mode) {
                    Some((k, v))
                } else {
                    None
                }
            })
            .collect()
    }
}

/// All 9 AE2 Upgrade Cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeCard {
    Redstone,
    Capacity,
    OverflowDestruction,
    Fuzzy,
    Acceleration,
    Inverter,
    Crafting,
    EqualDistribution,
    Energy,
}

/// Storage capacity tiers (`1k` .. `256k`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellTier {
    Tier1k,
    Tier4k,
    Tier16k,
    Tier64k,
    Tier256k,
}

impl CellTier {
    pub const fn total_bytes(self) -> u64 {
        match self {
            Self::Tier1k => 1_024,
            Self::Tier4k => 4_096,
            Self::Tier16k => 16_384,
            Self::Tier64k => 65_536,
            Self::Tier256k => 262_144,
        }
    }

    /// Bytes consumed per stored distinct type (`total_bytes / 128`).
    pub const fn bytes_per_type(self) -> u64 {
        self.total_bytes() / 128
    }

    /// Idle power draw in mAE/t (`0.5, 1.0, 1.5, 2.0, 2.5 AE/t`).
    pub const fn idle_power_mae(self) -> u64 {
        match self {
            Self::Tier1k => 500,
            Self::Tier4k => 1_000,
            Self::Tier16k => 1_500,
            Self::Tier64k => 2_000,
            Self::Tier256k => 2_500,
        }
    }

    pub const fn supports_matter_balls(self) -> bool {
        true
    }

    pub const fn supports_singularity(self) -> bool {
        matches!(self, Self::Tier64k | Self::Tier256k)
    }
}

/// Resource specialization of a Storage Cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellChannelKind {
    Item,
    Fluid,
    Generic {
        max_types: usize,
        units_per_byte: u64,
    },
}

impl CellChannelKind {
    pub const fn max_types(self) -> usize {
        match self {
            Self::Item => 63,
            Self::Fluid => 5,
            Self::Generic { max_types, .. } => max_types,
        }
    }

    pub const fn units_per_byte(self) -> u64 {
        match self {
            Self::Item => 8,
            Self::Fluid => 8_000,
            Self::Generic { units_per_byte, .. } => units_per_byte,
        }
    }

    pub const fn accepts_key_type(self, kt: AeKeyType) -> bool {
        match self {
            Self::Item => matches!(kt, AeKeyType::Item),
            Self::Fluid => matches!(kt, AeKeyType::Fluid),
            Self::Generic { .. } => true,
        }
    }
}

/// Drive / ME Chest front LED status matching AE2 color codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellLedState {
    Empty,
    NotEmpty,
    TypesFull,
    Full,
}

/// Mutable state of an AE2 `1k`–`256k` Storage Cell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasicStorageCellState {
    pub tier: CellTier,
    pub channel: CellChannelKind,
    pub contents: KeyCounter,
    pub partition: Vec<AeKey>,
    pub upgrades: Vec<UpgradeCard>,
    pub fuzzy_mode: FuzzyMode,
    pub voided_total: u128,
}

impl BasicStorageCellState {
    pub fn new(tier: CellTier, channel: CellChannelKind) -> Self {
        Self {
            tier,
            channel,
            contents: KeyCounter::new(),
            partition: Vec::new(),
            upgrades: Vec::new(),
            fuzzy_mode: FuzzyMode::IgnoreAll,
            voided_total: 0,
        }
    }

    pub fn has_upgrade(&self, card: UpgradeCard) -> bool {
        self.upgrades.contains(&card)
    }

    pub fn max_types(&self) -> usize {
        self.channel.max_types()
    }

    pub fn stored_types(&self) -> usize {
        self.contents.len()
    }

    pub fn used_bytes(&self) -> u64 {
        let type_bytes = (self.contents.len() as u64).saturating_mul(self.tier.bytes_per_type());
        let units = self.contents.total_amount();
        let upb = self.channel.units_per_byte().max(1) as u128;
        let data_bytes = if units == 0 {
            0
        } else {
            ((units - 1) / upb + 1) as u64
        };
        type_bytes.saturating_add(data_bytes)
    }

    pub fn free_bytes(&self) -> u64 {
        self.tier.total_bytes().saturating_sub(self.used_bytes())
    }

    pub fn led_state(&self) -> CellLedState {
        if self.contents.is_empty() {
            CellLedState::Empty
        } else if self.free_bytes() == 0 {
            CellLedState::Full
        } else if self.stored_types() >= self.max_types() {
            CellLedState::TypesFull
        } else {
            CellLedState::NotEmpty
        }
    }

    /// Evaluates channel compatibility, whitelist/blacklist partition, Inverter, and Fuzzy cards.
    pub fn accepts_key(&self, key: &AeKey) -> bool {
        if !self.channel.accepts_key_type(key.key_type()) {
            return false;
        }
        if self.partition.is_empty() {
            return true;
        }
        let has_fuzzy = self.has_upgrade(UpgradeCard::Fuzzy);
        let has_inverter = self.has_upgrade(UpgradeCard::Inverter);
        let matched = self.partition.iter().any(|p| {
            if has_fuzzy {
                key.matches_fuzzy(p, self.fuzzy_mode)
            } else {
                p == key
            }
        });
        matched ^ has_inverter
    }

    /// Maximum units any single key may hold when `EqualDistribution` card is installed.
    pub fn equal_distribution_limit_per_type(&self) -> u128 {
        let eff_types = if !self.partition.is_empty() && !self.has_upgrade(UpgradeCard::Inverter) {
            let distinct: BTreeSet<&AeKey> = self.partition.iter().collect();
            distinct.len().min(self.max_types()).max(1) as u64
        } else {
            self.max_types().max(1) as u64
        };
        let avail_bytes = self
            .tier
            .total_bytes()
            .saturating_sub(eff_types.saturating_mul(self.tier.bytes_per_type()));
        (avail_bytes as u128).saturating_mul(self.channel.units_per_byte() as u128)
            / (eff_types as u128)
    }

    /// Inserts up to `amount` units of `key` and returns total absorbed units (including voided
    /// overflow when Overflow Destruction card applies).
    pub fn insert(&mut self, key: AeKey, amount: u128, mode: Actionable) -> u128 {
        if amount == 0 || !self.accepts_key(&key) {
            return 0;
        }
        let current_for_key = self.contents.get(&key);
        let is_new_type = current_for_key == 0;

        let mut can_fit = if is_new_type && self.stored_types() >= self.max_types() {
            0
        } else {
            let new_types = (self.contents.len() + usize::from(is_new_type)) as u64;
            let max_data_bytes = self
                .tier
                .total_bytes()
                .saturating_sub(new_types.saturating_mul(self.tier.bytes_per_type()));
            let max_total_units =
                (max_data_bytes as u128).saturating_mul(self.channel.units_per_byte().max(1) as u128);
            max_total_units.saturating_sub(self.contents.total_amount())
        };

        if can_fit > 0 && self.has_upgrade(UpgradeCard::EqualDistribution) {
            let eq_cap = self.equal_distribution_limit_per_type();
            can_fit = can_fit.min(eq_cap.saturating_sub(current_for_key));
        }

        let stored_accepted = amount.min(can_fit);
        let leftover = amount - stored_accepted;
        let can_void = self.has_upgrade(UpgradeCard::OverflowDestruction)
            && (current_for_key > 0
                || stored_accepted > 0
                || (!self.partition.is_empty() && !self.has_upgrade(UpgradeCard::Inverter)));
        let voided = if leftover > 0 && can_void { leftover } else { 0 };

        if mode == Actionable::Modulate {
            if stored_accepted > 0 {
                self.contents.add(key, stored_accepted);
            }
            if voided > 0 {
                self.voided_total = self.voided_total.saturating_add(voided);
            }
        }
        stored_accepted.saturating_add(voided)
    }

    /// Extracts up to `amount` units matching `key` and returns extracted quantity.
    pub fn extract(&mut self, key: &AeKey, amount: u128, mode: Actionable) -> u128 {
        if amount == 0 {
            return 0;
        }
        let current = self.contents.get(key);
        let taken = current.min(amount);
        if mode == Actionable::Modulate && taken > 0 {
            self.contents.remove(key, taken);
        }
        taken
    }
}

/// Handheld powered Portable Cell (`basic` cell + internal AE battery).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortableCellState {
    pub cell: BasicStorageCellState,
    pub stored_mae: u128,
    pub capacity_mae: u128,
    pub drain_per_op_mae: u128,
}

impl PortableCellState {
    pub fn new(tier: CellTier, channel: CellChannelKind) -> Self {
        Self {
            cell: BasicStorageCellState::new(tier, channel),
            stored_mae: 20_000 * MAE_PER_AE,
            capacity_mae: 20_000 * MAE_PER_AE,
            drain_per_op_mae: 500,
        }
    }

    pub fn charge_mae(&mut self, incoming_mae: u128, mode: Actionable) -> u128 {
        let free = self.capacity_mae.saturating_sub(self.stored_mae);
        let accepted = incoming_mae.min(free);
        if mode == Actionable::Modulate {
            self.stored_mae += accepted;
        }
        incoming_mae - accepted
    }

    pub fn insert_with_power(&mut self, key: AeKey, amount: u128, mode: Actionable) -> u128 {
        if self.stored_mae < self.drain_per_op_mae {
            return 0;
        }
        let moved = self.cell.insert(key, amount, mode);
        if mode == Actionable::Modulate && moved > 0 {
            self.stored_mae -= self.drain_per_op_mae;
        }
        moved
    }

    pub fn extract_with_power(&mut self, key: &AeKey, amount: u128, mode: Actionable) -> u128 {
        if self.stored_mae < self.drain_per_op_mae {
            return 0;
        }
        let taken = self.cell.extract(key, amount, mode);
        if mode == Actionable::Modulate && taken > 0 {
            self.stored_mae -= self.drain_per_op_mae;
        }
        taken
    }
}

/// Creative infinite Storage Cell returning configured keys without depletion.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreativeCellState {
    pub configured_keys: BTreeSet<AeKey>,
}

impl CreativeCellState {
    pub fn insert(&mut self, key: AeKey, amount: u128, _mode: Actionable) -> u128 {
        if self.configured_keys.contains(&key) {
            amount
        } else {
            0
        }
    }

    pub fn extract(&self, key: &AeKey, amount: u128, _mode: Actionable) -> u128 {
        if self.configured_keys.contains(key) {
            amount
        } else {
            0
        }
    }
}

/// Terminal View Cell client-side display filter (supports Fuzzy + Inverter).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewCellState {
    pub partition: Vec<AeKey>,
    pub has_fuzzy: bool,
    pub has_inverter: bool,
    pub fuzzy_mode: FuzzyMode,
}

impl ViewCellState {
    pub fn allows(&self, key: &AeKey) -> bool {
        if self.partition.is_empty() {
            return !self.has_inverter;
        }
        let matched = self.partition.iter().any(|p| {
            if self.has_fuzzy {
                key.matches_fuzzy(p, self.fuzzy_mode)
            } else {
                p == key
            }
        });
        matched ^ self.has_inverter
    }
}

/// Uniform wrapper for a cell inserted in an ME Drive, ME Chest, or IO Port.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellSlot {
    Basic(BasicStorageCellState),
    Creative(CreativeCellState),
}

impl CellSlot {
    pub fn led_state(&self) -> CellLedState {
        match self {
            Self::Basic(b) => b.led_state(),
            Self::Creative(_) => CellLedState::NotEmpty,
        }
    }

    pub const fn idle_power_mae(&self) -> u64 {
        match self {
            Self::Basic(b) => b.tier.idle_power_mae(),
            Self::Creative(_) => 0,
        }
    }

    pub fn insert(&mut self, key: AeKey, amount: u128, mode: Actionable) -> u128 {
        match self {
            Self::Basic(b) => b.insert(key, amount, mode),
            Self::Creative(c) => c.insert(key, amount, mode),
        }
    }

    pub fn extract(&mut self, key: &AeKey, amount: u128, mode: Actionable) -> u128 {
        match self {
            Self::Basic(b) => b.extract(key, amount, mode),
            Self::Creative(c) => c.extract(key, amount, mode),
        }
    }

    pub fn snapshot_into(&self, out: &mut KeyCounter) {
        match self {
            Self::Basic(b) => {
                for (k, &v) in b.contents.iter() {
                    out.add(k.clone(), v);
                }
            }
            Self::Creative(c) => {
                for k in &c.configured_keys {
                    out.add(k.clone(), 1_000_000);
                }
            }
        }
    }
}

/// 10-bay ME Drive storage rack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeDriveState {
    pub slots: [Option<CellSlot>; 10],
    pub priority: i32,
    pub powered: bool,
}

impl Default for MeDriveState {
    fn default() -> Self {
        Self::new(0)
    }
}

impl MeDriveState {
    pub fn new(priority: i32) -> Self {
        Self {
            slots: Default::default(),
            priority,
            powered: true,
        }
    }

    pub fn populated_slot_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    pub fn idle_power_mae(&self) -> u64 {
        1_000
            + self
                .slots
                .iter()
                .flatten()
                .map(CellSlot::idle_power_mae)
                .sum::<u64>()
    }

    pub fn cell_leds(&self) -> [Option<CellLedState>; 10] {
        std::array::from_fn(|i| self.slots[i].as_ref().map(CellSlot::led_state))
    }

    pub fn insert(&mut self, key: AeKey, mut amount: u128, mode: Actionable) -> u128 {
        if !self.powered || amount == 0 {
            return 0;
        }
        let slot_pass = |slot: &CellSlot, k: &AeKey| -> u8 {
            match slot {
                CellSlot::Creative(_) => 0,
                CellSlot::Basic(b)
                    if !b.partition.is_empty() && !b.has_upgrade(UpgradeCard::Inverter) =>
                {
                    0
                }
                CellSlot::Basic(b) if b.contents.get(k) > 0 => 1,
                CellSlot::Basic(_) => 2,
            }
        };
        let mut accepted_total = 0u128;
        for pass in 0u8..3 {
            for slot in self.slots.iter_mut().flatten() {
                if amount == 0 {
                    break;
                }
                if slot_pass(slot, &key) == pass {
                    let acc = slot.insert(key.clone(), amount, mode);
                    accepted_total += acc;
                    amount -= acc;
                }
            }
        }
        accepted_total
    }

    pub fn extract(&mut self, key: &AeKey, mut amount: u128, mode: Actionable) -> u128 {
        if !self.powered || amount == 0 {
            return 0;
        }
        let mut taken_total = 0u128;
        for slot in self.slots.iter_mut().flatten() {
            if amount == 0 {
                break;
            }
            let taken = slot.extract(key, amount, mode);
            taken_total += taken;
            amount -= taken;
        }
        taken_total
    }
}

/// Single-cell ME Chest with integrated fluid bucket tank and front LED indicator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeChestState {
    pub slot: Option<CellSlot>,
    pub priority: i32,
    pub powered: bool,
    pub fluid_tank_key: Option<AeKey>,
    pub fluid_tank_amount_mb: u128,
    pub fluid_tank_capacity_mb: u128,
}

impl Default for MeChestState {
    fn default() -> Self {
        Self::new(0)
    }
}

impl MeChestState {
    pub fn new(priority: i32) -> Self {
        Self {
            slot: None,
            priority,
            powered: true,
            fluid_tank_key: None,
            fluid_tank_amount_mb: 0,
            fluid_tank_capacity_mb: 16_000,
        }
    }

    pub fn cell_led(&self) -> Option<CellLedState> {
        self.slot.as_ref().map(CellSlot::led_state)
    }

    pub fn idle_power_mae(&self) -> u64 {
        1_000 + self.slot.as_ref().map_or(0, CellSlot::idle_power_mae)
    }

    pub fn insert(&mut self, key: AeKey, amount: u128, mode: Actionable) -> u128 {
        if !self.powered || amount == 0 {
            return 0;
        }
        self.slot
            .as_mut()
            .map_or(0, |s| s.insert(key, amount, mode))
    }

    pub fn extract(&mut self, key: &AeKey, amount: u128, mode: Actionable) -> u128 {
        if !self.powered || amount == 0 {
            return 0;
        }
        self.slot
            .as_mut()
            .map_or(0, |s| s.extract(key, amount, mode))
    }
}

/// Cell Workbench used to partition cells, snapshot existing contents, and set Fuzzy Mode.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellWorkbenchState {
    pub cell: Option<BasicStorageCellState>,
    pub config_partition: Vec<AeKey>,
    pub fuzzy_mode: FuzzyMode,
}

impl CellWorkbenchState {
    pub fn partition_from_cell_contents(&mut self) -> usize {
        self.config_partition.clear();
        if let Some(cell) = &self.cell {
            for (k, _) in cell.contents.iter() {
                self.config_partition.push(k.clone());
            }
        }
        self.config_partition.len()
    }

    pub fn clear_partition(&mut self) {
        self.config_partition.clear();
    }

    pub fn apply_to_cell(&mut self) -> bool {
        let Some(cell) = &mut self.cell else {
            return false;
        };
        cell.partition = self.config_partition.clone();
        cell.fuzzy_mode = self.fuzzy_mode;
        true
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IoPortDirection {
    #[default]
    CellToNetwork,
    NetworkToCell,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IoPortOperationMode {
    #[default]
    Empty,
    Work,
    Full,
}

/// Bulk ME IO Port transferring stored resources between 6 cell slots and [`MeStorageNetwork`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IoPortState {
    pub input_slots: [Option<CellSlot>; 6],
    pub output_slots: [Option<CellSlot>; 6],
    pub direction: IoPortDirection,
    pub operation_mode: IoPortOperationMode,
    pub acceleration_cards: u8,
}

impl IoPortState {
    pub const fn items_per_tick(&self) -> u128 {
        match self.acceleration_cards {
            0 => 64,
            1 => 128,
            2 => 256,
            3 => 512,
            4 => 1_024,
            _ => 4_096,
        }
    }

    fn try_move_to_output(&mut self, in_idx: usize) -> bool {
        let Some(out_idx) = self.output_slots.iter().position(Option::is_none) else {
            return false;
        };
        self.output_slots[out_idx] = self.input_slots[in_idx].take();
        true
    }

    /// Transfers up to `items_per_tick` atomically between active input cells and `network`.
    pub fn tick_transfer(&mut self, network: &mut MeStorageNetwork) -> u128 {
        let mut budget = self.items_per_tick();
        let mut moved_total = 0u128;

        for idx in 0..self.input_slots.len() {
            if budget == 0 {
                break;
            }
            let Some(mut cell) = self.input_slots[idx].take() else {
                continue;
            };

            let mut moved_on_cell = 0u128;
            match self.direction {
                IoPortDirection::CellToNetwork => {
                    if !matches!(cell, CellSlot::Creative(_)) {
                        let mut snap = KeyCounter::new();
                        cell.snapshot_into(&mut snap);
                        let keys: Vec<AeKey> = snap.iter().map(|(k, _)| k.clone()).collect();
                        for key in keys {
                            if budget == 0 {
                                break;
                            }
                            let scale: u128 = if key.key_type() == AeKeyType::Fluid {
                                1_000
                            } else {
                                1
                            };
                            let max_units = budget.saturating_mul(scale);
                            let sim_out = cell.extract(&key, max_units, Actionable::Simulate);
                            let sim_in =
                                network.insert_ae(key.clone(), sim_out, Actionable::Simulate);
                            if sim_in > 0 {
                                let got = cell.extract(&key, sim_in, Actionable::Modulate);
                                let put = network.insert_ae(key, got, Actionable::Modulate);
                                moved_on_cell += put;
                                moved_total += put;
                                budget = budget.saturating_sub(put.div_ceil(scale));
                            }
                        }
                    }
                }
                IoPortDirection::NetworkToCell => {
                    let candidate_keys: Vec<AeKey> = match &cell {
                        CellSlot::Basic(b)
                            if !b.partition.is_empty() && !b.has_upgrade(UpgradeCard::Inverter) =>
                        {
                            b.partition.clone()
                        }
                        _ => network
                            .snapshot_counter()
                            .iter()
                            .map(|(k, _)| k.clone())
                            .collect(),
                    };
                    for key in candidate_keys {
                        if budget == 0 {
                            break;
                        }
                        let scale: u128 = if key.key_type() == AeKeyType::Fluid {
                            1_000
                        } else {
                            1
                        };
                        let max_units = budget.saturating_mul(scale);
                        let sim_out = network.extract_ae(&key, max_units, Actionable::Simulate);
                        let sim_in = cell.insert(key.clone(), sim_out, Actionable::Simulate);
                        if sim_in > 0 {
                            let got = network.extract_ae(&key, sim_in, Actionable::Modulate);
                            let put = cell.insert(key, got, Actionable::Modulate);
                            moved_on_cell += put;
                            moved_total += put;
                            budget = budget.saturating_sub(put.div_ceil(scale));
                        }
                    }
                }
            }

            let led = cell.led_state();
            let should_eject = match self.operation_mode {
                IoPortOperationMode::Empty => led == CellLedState::Empty,
                IoPortOperationMode::Full => led == CellLedState::Full,
                IoPortOperationMode::Work => moved_on_cell == 0,
            };
            self.input_slots[idx] = Some(cell);
            if should_eject {
                self.try_move_to_output(idx);
            }
        }

        moved_total
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CondenserMode {
    #[default]
    Trash,
    MatterBalls,
    Singularity,
}

/// Matter Condenser compressing trash/overflow into Matter Balls (`256`) or Singularities (`256,000`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatterCondenserState {
    pub mode: CondenserMode,
    pub installed_component: Option<CellTier>,
    pub stored_progress: u64,
    #[serde(default)]
    pub fluid_remainder_mb: u64,
    pub matter_balls_out: u64,
    pub singularities_out: u64,
}

impl MatterCondenserState {
    pub const UNITS_PER_MATTER_BALL: u64 = 256;
    pub const UNITS_PER_SINGULARITY: u64 = 256_000;

    pub fn insert_matter(&mut self, units: u64) -> u64 {
        match self.mode {
            CondenserMode::Trash => units,
            CondenserMode::MatterBalls => {
                if !self
                    .installed_component
                    .is_some_and(CellTier::supports_matter_balls)
                {
                    return 0;
                }
                self.stored_progress = self.stored_progress.saturating_add(units);
                let produced = self.stored_progress / Self::UNITS_PER_MATTER_BALL;
                self.stored_progress %= Self::UNITS_PER_MATTER_BALL;
                self.matter_balls_out = self.matter_balls_out.saturating_add(produced);
                units
            }
            CondenserMode::Singularity => {
                if !self
                    .installed_component
                    .is_some_and(CellTier::supports_singularity)
                {
                    return 0;
                }
                self.stored_progress = self.stored_progress.saturating_add(units);
                let produced = self.stored_progress / Self::UNITS_PER_SINGULARITY;
                self.stored_progress %= Self::UNITS_PER_SINGULARITY;
                self.singularities_out = self.singularities_out.saturating_add(produced);
                units
            }
        }
    }

    /// Inserts fluid volume (`1,000 mB = 1` matter unit, preserving sub-bucket remainders).
    pub fn insert_fluid_mb(&mut self, mb: u64) -> u64 {
        if mb == 0 {
            return 0;
        }
        match self.mode {
            CondenserMode::Trash => mb,
            CondenserMode::MatterBalls
                if !self
                    .installed_component
                    .is_some_and(CellTier::supports_matter_balls) =>
            {
                0
            }
            CondenserMode::Singularity
                if !self
                    .installed_component
                    .is_some_and(CellTier::supports_singularity) =>
            {
                0
            }
            _ => {
                self.fluid_remainder_mb = self.fluid_remainder_mb.saturating_add(mb);
                let units = self.fluid_remainder_mb / 1_000;
                self.fluid_remainder_mb %= 1_000;
                if units > 0 {
                    let _ = self.insert_matter(units);
                }
                mb
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProviderRef {
    Drive(GridNodeId),
    Chest(GridNodeId),
    External(GridNodeId),
}

/// Priority-ordered ME Storage Inventory unifying Drives, ME Chests, and external containers,
/// implementing [`IndexedStoragePort`] for cross-mod `mk_acl` interoperability.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeStorageNetwork {
    pub drives: BTreeMap<GridNodeId, MeDriveState>,
    pub chests: BTreeMap<GridNodeId, MeChestState>,
    pub external_storage: BTreeMap<GridNodeId, (i32, KeyCounter)>,
}

impl MeStorageNetwork {
    pub fn new() -> Self {
        Self::default()
    }

    fn ordered_providers(&self, descending_priority: bool) -> Vec<(i32, ProviderRef)> {
        let mut out = Vec::with_capacity(
            self.drives.len() + self.chests.len() + self.external_storage.len(),
        );
        for (&id, d) in &self.drives {
            if d.powered {
                out.push((d.priority, ProviderRef::Drive(id)));
            }
        }
        for (&id, c) in &self.chests {
            if c.powered {
                out.push((c.priority, ProviderRef::Chest(id)));
            }
        }
        for (&id, (prio, _)) in &self.external_storage {
            out.push((*prio, ProviderRef::External(id)));
        }
        out.sort_by_key(|(prio, pref)| {
            let p_key: i64 = if descending_priority {
                -(*prio as i64)
            } else {
                *prio as i64
            };
            let id_raw = match pref {
                ProviderRef::Drive(id) => (0u8, id.0),
                ProviderRef::Chest(id) => (1u8, id.0),
                ProviderRef::External(id) => (2u8, id.0),
            };
            (p_key, id_raw)
        });
        out
    }

    /// Inserts into highest-priority providers first; returns accepted units.
    pub fn insert_ae(&mut self, key: AeKey, mut amount: u128, mode: Actionable) -> u128 {
        if amount == 0 {
            return 0;
        }
        let providers = self.ordered_providers(true);
        let mut accepted = 0u128;
        for (_, pref) in providers {
            if amount == 0 {
                break;
            }
            let got = match pref {
                ProviderRef::Drive(id) => self
                    .drives
                    .get_mut(&id)
                    .map_or(0, |d| d.insert(key.clone(), amount, mode)),
                ProviderRef::Chest(id) => self
                    .chests
                    .get_mut(&id)
                    .map_or(0, |c| c.insert(key.clone(), amount, mode)),
                ProviderRef::External(id) => {
                    if let Some((_, ctr)) = self.external_storage.get_mut(&id) {
                        if mode == Actionable::Modulate {
                            ctr.add(key.clone(), amount);
                        }
                        amount
                    } else {
                        0
                    }
                }
            };
            accepted += got;
            amount -= got;
        }
        accepted
    }

    /// Extracts from lowest-priority providers first; returns extracted units.
    pub fn extract_ae(&mut self, key: &AeKey, mut max_amount: u128, mode: Actionable) -> u128 {
        if max_amount == 0 {
            return 0;
        }
        let providers = self.ordered_providers(false);
        let mut extracted = 0u128;
        for (_, pref) in providers {
            if max_amount == 0 {
                break;
            }
            let got = match pref {
                ProviderRef::Drive(id) => self
                    .drives
                    .get_mut(&id)
                    .map_or(0, |d| d.extract(key, max_amount, mode)),
                ProviderRef::Chest(id) => self
                    .chests
                    .get_mut(&id)
                    .map_or(0, |c| c.extract(key, max_amount, mode)),
                ProviderRef::External(id) => {
                    if let Some((_, ctr)) = self.external_storage.get_mut(&id) {
                        match mode {
                            Actionable::Simulate => ctr.get(key).min(max_amount),
                            Actionable::Modulate => ctr.remove(key, max_amount),
                        }
                    } else {
                        0
                    }
                }
            };
            extracted += got;
            max_amount -= got;
        }
        extracted
    }

    pub fn snapshot_counter(&self) -> KeyCounter {
        let mut out = KeyCounter::new();
        for drive in self.drives.values() {
            if !drive.powered {
                continue;
            }
            for slot in drive.slots.iter().flatten() {
                slot.snapshot_into(&mut out);
            }
        }
        for chest in self.chests.values() {
            if !chest.powered {
                continue;
            }
            if let Some(slot) = &chest.slot {
                slot.snapshot_into(&mut out);
            }
        }
        for (_, ctr) in self.external_storage.values() {
            for (k, &v) in ctr.iter() {
                out.add(k.clone(), v);
            }
        }
        out
    }

    /// Strictly atomic two-phase Simulate -> Modulate transfer between two cell slots (zero dupe).
    pub fn transfer_between_cells(
        src: &mut CellSlot,
        dst: &mut CellSlot,
        key: &AeKey,
        amount: u128,
    ) -> u128 {
        let can_take = src.extract(key, amount, Actionable::Simulate);
        let can_put = dst.insert(key.clone(), can_take, Actionable::Simulate);
        if can_put == 0 {
            return 0;
        }
        let taken = src.extract(key, can_put, Actionable::Modulate);
        let stored = dst.insert(key.clone(), taken, Actionable::Modulate);
        debug_assert_eq!(taken, stored, "two-phase transaction invariant violated");
        stored
    }
}

impl IndexedStoragePort for MeStorageNetwork {
    fn count_key(&self, key: &ResourceKey) -> Quantity {
        let ae_key = AeKey::from_resource_key(key.clone());
        Quantity::new(self.snapshot_counter().get(&ae_key))
    }

    fn count_tag(&self, tag: &Identifier, tags: &TagRegistry) -> Quantity {
        let snap = self.snapshot_counter();
        let total = snap
            .iter()
            .filter_map(|(k, &qty)| match &k.resource {
                ResourceKey::Item(id) if tags.item_has_tag(id, tag) => Some(qty),
                _ => None,
            })
            .fold(0u128, u128::saturating_add);
        Quantity::new(total)
    }

    fn insert_key(&mut self, key: ResourceKey, amount: Quantity, simulate: bool) -> Quantity {
        let mode = if simulate {
            Actionable::Simulate
        } else {
            Actionable::Modulate
        };
        Quantity::new(self.insert_ae(AeKey::from_resource_key(key), amount.0, mode))
    }

    fn extract_key(&mut self, key: &ResourceKey, max: Quantity, simulate: bool) -> Quantity {
        let mode = if simulate {
            Actionable::Simulate
        } else {
            Actionable::Modulate
        };
        Quantity::new(self.extract_ae(&AeKey::from_resource_key(key.clone()), max.0, mode))
    }

    fn extract_tag(
        &mut self,
        tag: &Identifier,
        tags: &TagRegistry,
        max: Quantity,
        simulate: bool,
    ) -> Vec<(ResourceKey, Quantity)> {
        let mode = if simulate {
            Actionable::Simulate
        } else {
            Actionable::Modulate
        };
        let snap = self.snapshot_counter();
        let matching: Vec<AeKey> = snap
            .iter()
            .filter_map(|(k, _)| match &k.resource {
                ResourceKey::Item(id) if tags.item_has_tag(id, tag) => Some(k.clone()),
                _ => None,
            })
            .collect();

        let mut remaining = max.0;
        let mut out = Vec::new();
        for key in matching {
            if remaining == 0 {
                break;
            }
            let taken = self.extract_ae(&key, remaining, mode);
            if taken > 0 {
                remaining -= taken;
                out.push((key.resource, Quantity::new(taken)));
            }
        }
        out
    }

    fn snapshot_keys(&self) -> Vec<(ResourceKey, Quantity)> {
        self.snapshot_counter()
            .iter()
            .map(|(k, &v)| (k.resource.clone(), Quantity::new(v)))
            .collect()
    }
}
