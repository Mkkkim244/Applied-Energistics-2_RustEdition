//! Import/Export/Storage Buses, ME Interface, Level Emitters, and Annihilation/Formation Planes
//! (`buses_planes.rs`).
//!
//! Integrates directly with `mk_acl::automation::IndexedStoragePort` for Botania `Corporea` /
//! drawer storage networks and prevents cross-subnet infinite recursion via [`VisitedNetworkGuard`].

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::acl::automation::IndexedStoragePort;
use super::acl::engine::{BlockPos, BlockStateSnapshot, DimensionId, Identifier, ItemStack};
use super::acl::materials::TagRegistry;
use super::acl::resource::{Quantity, ResourceKey};
use super::acl::tick_guard::TickPolicy;
use super::contracts::{
    AccessRestriction, Actionable, Ae2Effect, FuzzyMode, RedstoneMode, RedstoneSignalState,
    StorageFilter,
};
use super::energy_grid::EnergyGrid;
use super::grid_graph::GridId;
use super::sleep_scheduler::TickRateModulation;
use super::storage_cells::{AeKey, AeKeyType, KeyCounter, MeStorageNetwork, UpgradeCard};

/// Recursion breaker guarding cyclic `StorageBus <-> ME Interface` subnet traversals.
#[derive(Clone, Debug, Default)]
pub struct VisitedNetworkGuard {
    visited: BTreeSet<GridId>,
    max_depth: usize,
}

impl VisitedNetworkGuard {
    pub fn new(max_depth: usize) -> Self {
        Self {
            visited: BTreeSet::new(),
            max_depth: max_depth.max(1),
        }
    }

    pub fn standard() -> Self {
        Self::new(8)
    }

    pub fn try_enter(&mut self, grid: GridId) -> bool {
        if self.visited.len() >= self.max_depth || self.visited.contains(&grid) {
            return false;
        }
        self.visited.insert(grid);
        true
    }

    pub fn leave(&mut self, grid: GridId) {
        self.visited.remove(&grid);
    }

    pub fn depth(&self) -> usize {
        self.visited.len()
    }
}

/// Shared filter, upgrade cards, Redstone mode, and Fuzzy mode backing AE2 buses & planes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusFilterConfig {
    pub filter: Vec<AeKey>,
    pub upgrades: Vec<UpgradeCard>,
    pub redstone_mode: RedstoneMode,
    pub fuzzy_mode: FuzzyMode,
}

impl BusFilterConfig {
    pub fn has_upgrade(&self, card: UpgradeCard) -> bool {
        self.upgrades.contains(&card)
    }

    pub fn acceleration_count(&self) -> u8 {
        self.upgrades
            .iter()
            .filter(|&&c| c == UpgradeCard::Acceleration)
            .count()
            .min(4) as u8
    }

    pub fn capacity_count(&self) -> u8 {
        self.upgrades
            .iter()
            .filter(|&&c| c == UpgradeCard::Capacity)
            .count()
            .min(5) as u8
    }

    pub fn active_filter_limit(&self, base: usize, per_card: usize) -> usize {
        base.saturating_add((self.capacity_count() as usize).saturating_mul(per_card))
    }

    pub fn is_redstone_active(&self, signal: RedstoneSignalState) -> bool {
        if !self.has_upgrade(UpgradeCard::Redstone) {
            return true;
        }
        self.redstone_mode.is_active(signal)
    }

    pub fn matches_filter_with_limit(
        &self,
        key: &AeKey,
        limit: usize,
        allow_inverter: bool,
    ) -> bool {
        let active = &self.filter[..self.filter.len().min(limit)];
        if active.is_empty() {
            return true;
        }
        let has_fuzzy = self.has_upgrade(UpgradeCard::Fuzzy);
        let has_inverter = allow_inverter && self.has_upgrade(UpgradeCard::Inverter);
        let matched = active.iter().any(|p| {
            if has_fuzzy {
                key.matches_fuzzy(p, self.fuzzy_mode)
            } else {
                p == key
            }
        });
        matched ^ has_inverter
    }

    pub fn matches_filter(&self, key: &AeKey, allow_inverter: bool) -> bool {
        self.matches_filter_with_limit(key, self.filter.len(), allow_inverter)
    }

    pub fn transfer_rate_items(&self) -> u128 {
        match self.acceleration_count() {
            0 => 1,
            1 => 8,
            2 => 32,
            3 => 64,
            _ => 96,
        }
    }
}

/// Imports filtered resources from an adjacent [`IndexedStoragePort`] into `MeStorageNetwork`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportBusState {
    pub config: BusFilterConfig,
}

impl ImportBusState {
    pub const fn tick_policy() -> TickPolicy {
        TickPolicy::StepBounded {
            max_steps_per_tick: 4,
        }
    }

    pub fn tick_import_from_port(
        &mut self,
        port: &mut dyn IndexedStoragePort,
        network: &mut MeStorageNetwork,
        signal: RedstoneSignalState,
    ) -> (u128, TickRateModulation) {
        if !self.config.is_redstone_active(signal) {
            return (0, TickRateModulation::Sleep);
        }

        let filter_limit = self.config.active_filter_limit(1, 4);
        let mut budget = self.config.transfer_rate_items();
        let mut moved = 0u128;

        for (rk, qty) in port.snapshot_keys() {
            if budget == 0 {
                break;
            }
            if qty.is_zero() {
                continue;
            }
            let ae_key = AeKey::from_resource_key(rk.clone());
            if !self
                .config
                .matches_filter_with_limit(&ae_key, filter_limit, true)
            {
                continue;
            }

            let scale = if ae_key.key_type() == AeKeyType::Fluid {
                1_000u128
            } else {
                1u128
            };
            let step = budget.saturating_mul(scale).min(qty.0);
            let can_take = port.extract_key(&rk, Quantity::new(step), true).0;
            let can_put = network.insert_ae(ae_key.clone(), can_take, Actionable::Simulate);
            if can_put > 0 {
                let got = port.extract_key(&rk, Quantity::new(can_put), false).0;
                let put = network.insert_ae(ae_key, got, Actionable::Modulate);
                moved += put;
                let spent = put.div_ceil(scale).max(1).min(budget);
                budget -= spent;
            }
        }

        let modulation = if moved > 0 {
            TickRateModulation::Faster
        } else {
            TickRateModulation::Slower
        };
        (moved, modulation)
    }
}

/// Outcome returned by [`ExportBusState::tick_export_to_port`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportTickOutcome {
    pub moved: u128,
    pub crafting_requests: Vec<(AeKey, u128)>,
    pub modulation: TickRateModulation,
}

/// Exports filtered resources from `MeStorageNetwork` to an adjacent [`IndexedStoragePort`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportBusState {
    pub config: BusFilterConfig,
    pub craft_only: bool,
    #[serde(default)]
    pub next_slot: usize,
}

impl ExportBusState {
    pub const fn tick_policy() -> TickPolicy {
        TickPolicy::StepBounded {
            max_steps_per_tick: 4,
        }
    }

    pub fn tick_export_to_port(
        &mut self,
        network: &mut MeStorageNetwork,
        port: &mut dyn IndexedStoragePort,
        signal: RedstoneSignalState,
    ) -> ExportTickOutcome {
        if !self.config.is_redstone_active(signal) {
            return ExportTickOutcome {
                moved: 0,
                crafting_requests: Vec::new(),
                modulation: TickRateModulation::Sleep,
            };
        }

        let filter_limit = self.config.active_filter_limit(1, 4);
        let active_targets = &self.config.filter[..self.config.filter.len().min(filter_limit)];
        if active_targets.is_empty() {
            return ExportTickOutcome {
                moved: 0,
                crafting_requests: Vec::new(),
                modulation: TickRateModulation::Sleep,
            };
        }

        let has_crafting = self.config.has_upgrade(UpgradeCard::Crafting);
        let has_fuzzy = self.config.has_upgrade(UpgradeCard::Fuzzy);
        let mut budget = self.config.transfer_rate_items();
        let mut moved = 0u128;
        let mut crafting_requests = Vec::new();
        let len = active_targets.len();
        let start = self.next_slot % len;

        if self.craft_only && has_crafting {
            for offset in 0..len {
                if budget == 0 {
                    break;
                }
                let target = &active_targets[(start + offset) % len];
                let scale = if target.key_type() == AeKeyType::Fluid {
                    1_000u128
                } else {
                    1u128
                };
                let can_put = port
                    .insert_key(
                        target.resource.clone(),
                        Quantity::new(budget.saturating_mul(scale)),
                        true,
                    )
                    .0;
                if can_put > 0 {
                    crafting_requests.push((target.clone(), can_put));
                    budget = budget.saturating_sub(1);
                }
            }
            self.next_slot = (start + 1) % len;
            let modulation = if crafting_requests.is_empty() {
                TickRateModulation::Slower
            } else {
                TickRateModulation::Faster
            };
            return ExportTickOutcome {
                moved: 0,
                crafting_requests,
                modulation,
            };
        }

        for offset in 0..len {
            if budget == 0 {
                break;
            }
            let target = &active_targets[(start + offset) % len];
            let candidates: Vec<AeKey> = if has_fuzzy {
                network
                    .snapshot_counter()
                    .find_fuzzy(target, self.config.fuzzy_mode)
                    .into_iter()
                    .map(|(k, _)| k.clone())
                    .collect()
            } else {
                vec![target.clone()]
            };

            let mut moved_for_target = 0u128;
            for cand in candidates {
                if budget == 0 {
                    break;
                }
                let scale = if cand.key_type() == AeKeyType::Fluid {
                    1_000u128
                } else {
                    1u128
                };
                let step_budget = budget.saturating_mul(scale);
                let can_take = network.extract_ae(&cand, step_budget, Actionable::Simulate);
                let can_put = port
                    .insert_key(cand.resource.clone(), Quantity::new(can_take), true)
                    .0;
                if can_put > 0 {
                    let got = network.extract_ae(&cand, can_put, Actionable::Modulate);
                    let put = port
                        .insert_key(cand.resource.clone(), Quantity::new(got), false)
                        .0;
                    moved += put;
                    moved_for_target += put;
                    let spent = put.div_ceil(scale).max(1).min(budget);
                    budget -= spent;
                }
            }

            if has_crafting && moved_for_target == 0 && budget > 0 {
                let scale = if target.key_type() == AeKeyType::Fluid {
                    1_000u128
                } else {
                    1u128
                };
                let room = port
                    .insert_key(
                        target.resource.clone(),
                        Quantity::new(budget.saturating_mul(scale)),
                        true,
                    )
                    .0;
                if room > 0 {
                    crafting_requests.push((target.clone(), room));
                    budget = budget.saturating_sub(1);
                }
            }
        }

        self.next_slot = (start + 1) % len;
        let modulation = if moved > 0 || !crafting_requests.is_empty() {
            TickRateModulation::Faster
        } else {
            TickRateModulation::Slower
        };
        ExportTickOutcome {
            moved,
            crafting_requests,
            modulation,
        }
    }
}

/// Mounts external storage (Corporea, Drawer, Chest, or another sub-network) onto an ME Grid.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageBusState {
    pub priority: i32,
    pub access: AccessRestriction,
    pub storage_filter: StorageFilter,
    pub config: BusFilterConfig,
    pub target_grid: Option<GridId>,
}

impl StorageBusState {
    pub fn insert_through_bus(
        &self,
        target: &mut dyn IndexedStoragePort,
        key: AeKey,
        amount: u128,
        mode: Actionable,
        guard: &mut VisitedNetworkGuard,
    ) -> u128 {
        self.insert_through_bus_skip_grid(target, key, amount, mode, guard, None)
    }

    fn insert_through_bus_skip_grid(
        &self,
        target: &mut dyn IndexedStoragePort,
        key: AeKey,
        amount: u128,
        mode: Actionable,
        guard: &mut VisitedNetworkGuard,
        skip_grid: Option<GridId>,
    ) -> u128 {
        if !self.access.allows_write() || amount == 0 {
            return 0;
        }
        let limit = self.config.active_filter_limit(18, 9);
        if !self.config.matches_filter_with_limit(&key, limit, true) {
            return 0;
        }
        let enter_grid = self.target_grid.filter(|tg| Some(*tg) != skip_grid);
        if let Some(tg) = enter_grid
            && !guard.try_enter(tg)
        {
            return 0;
        }
        let accepted = target
            .insert_key(
                key.resource,
                Quantity::new(amount),
                mode == Actionable::Simulate,
            )
            .0;
        if let Some(tg) = enter_grid {
            guard.leave(tg);
        }
        accepted
    }

    pub fn extract_through_bus(
        &self,
        target: &mut dyn IndexedStoragePort,
        key: &AeKey,
        amount: u128,
        mode: Actionable,
        guard: &mut VisitedNetworkGuard,
    ) -> u128 {
        self.extract_through_bus_skip_grid(target, key, amount, mode, guard, None)
    }

    fn extract_through_bus_skip_grid(
        &self,
        target: &mut dyn IndexedStoragePort,
        key: &AeKey,
        amount: u128,
        mode: Actionable,
        guard: &mut VisitedNetworkGuard,
        skip_grid: Option<GridId>,
    ) -> u128 {
        if !self.access.allows_read() || amount == 0 {
            return 0;
        }
        let limit = self.config.active_filter_limit(18, 9);
        if !self.config.matches_filter_with_limit(key, limit, true) {
            return 0;
        }
        let enter_grid = self.target_grid.filter(|tg| Some(*tg) != skip_grid);
        if let Some(tg) = enter_grid
            && !guard.try_enter(tg)
        {
            return 0;
        }
        let extracted = target
            .extract_key(
                &key.resource,
                Quantity::new(amount),
                mode == Actionable::Simulate,
            )
            .0;
        if let Some(tg) = enter_grid {
            guard.leave(tg);
        }
        extracted
    }

    pub fn snapshot_through_bus(
        &self,
        target: &dyn IndexedStoragePort,
        guard: &mut VisitedNetworkGuard,
    ) -> Vec<(AeKey, u128)> {
        self.snapshot_through_bus_skip_grid(target, guard, None)
    }

    fn snapshot_through_bus_skip_grid(
        &self,
        target: &dyn IndexedStoragePort,
        guard: &mut VisitedNetworkGuard,
        skip_grid: Option<GridId>,
    ) -> Vec<(AeKey, u128)> {
        if self.storage_filter == StorageFilter::ExtractableOnly && !self.access.allows_read() {
            return Vec::new();
        }
        let enter_grid = self.target_grid.filter(|tg| Some(*tg) != skip_grid);
        if let Some(tg) = enter_grid
            && !guard.try_enter(tg)
        {
            return Vec::new();
        }
        let limit = self.config.active_filter_limit(18, 9);
        let out = target
            .snapshot_keys()
            .into_iter()
            .filter_map(|(rk, qty)| {
                let k = AeKey::from_resource_key(rk);
                if self.config.matches_filter_with_limit(&k, limit, true) {
                    Some((k, qty.0))
                } else {
                    None
                }
            })
            .collect();
        if let Some(tg) = enter_grid {
            guard.leave(tg);
        }
        out
    }
}

/// 9-slot ME Interface supporting stocked mode (when `config_slots` is non-empty) and
/// bidirectional subnetwork pass-through (when `config_slots` is empty).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeInterfaceState {
    pub owner_grid: GridId,
    pub priority: i32,
    pub config_slots: [Option<(AeKey, u128)>; 9],
    pub storage_slots: [Option<(AeKey, u128)>; 9],
}

impl MeInterfaceState {
    pub fn new(owner_grid: GridId, priority: i32) -> Self {
        Self {
            owner_grid,
            priority,
            config_slots: Default::default(),
            storage_slots: Default::default(),
        }
    }

    pub fn is_passthrough_mode(&self) -> bool {
        self.config_slots.iter().all(Option::is_none)
    }

    /// Synchronizes local 9 storage slots against `config_slots` and `network`.
    pub fn tick_sync(&mut self, network: &mut MeStorageNetwork) -> TickRateModulation {
        let mut changed = false;
        for i in 0..9 {
            match self.config_slots[i].clone() {
                None => {
                    if let Some((key, amt)) = self.storage_slots[i].take()
                        && amt > 0
                    {
                        let put = network.insert_ae(key.clone(), amt, Actionable::Modulate);
                        let rem = amt - put;
                        if rem > 0 {
                            self.storage_slots[i] = Some((key, rem));
                        }
                        if put > 0 {
                            changed = true;
                        }
                    }
                }
                Some((want_key, want_amt)) => {
                    if let Some((cur_key, cur_amt)) = self.storage_slots[i].clone()
                        && cur_key != want_key
                    {
                        let put =
                            network.insert_ae(cur_key.clone(), cur_amt, Actionable::Modulate);
                        let rem = cur_amt - put;
                        self.storage_slots[i] = if rem > 0 { Some((cur_key, rem)) } else { None };
                        if put > 0 {
                            changed = true;
                        }
                    }

                    let cur_same = match &self.storage_slots[i] {
                        Some((k, a)) if k == &want_key => *a,
                        None => 0,
                        Some(_) => continue,
                    };

                    if cur_same > want_amt {
                        let excess = cur_same - want_amt;
                        let put =
                            network.insert_ae(want_key.clone(), excess, Actionable::Modulate);
                        if put > 0 {
                            let new_amt = cur_same - put;
                            self.storage_slots[i] = if new_amt > 0 {
                                Some((want_key, new_amt))
                            } else {
                                None
                            };
                            changed = true;
                        }
                    } else if cur_same < want_amt {
                        let need = want_amt - cur_same;
                        let got = network.extract_ae(&want_key, need, Actionable::Modulate);
                        if got > 0 {
                            self.storage_slots[i] = Some((want_key, cur_same + got));
                            changed = true;
                        }
                    }
                }
            }
        }

        if changed {
            TickRateModulation::Faster
        } else {
            TickRateModulation::Slower
        }
    }

    /// Queries an Interface from an attached subgrid's `StorageBus`: exposes `parent_network` when
    /// in passthrough mode (protected by [`VisitedNetworkGuard`]), or local slots otherwise.
    pub fn snapshot_for_storage_bus(
        &self,
        bus: &StorageBusState,
        parent_network: &MeStorageNetwork,
        guard: &mut VisitedNetworkGuard,
    ) -> Vec<(AeKey, u128)> {
        if self.is_passthrough_mode() {
            if !guard.try_enter(self.owner_grid) {
                return Vec::new();
            }
            let out = bus.snapshot_through_bus_skip_grid(
                parent_network,
                guard,
                Some(self.owner_grid),
            );
            guard.leave(self.owner_grid);
            out
        } else {
            bus.snapshot_through_bus(self, guard)
        }
    }

    pub fn insert_for_storage_bus(
        &mut self,
        bus: &StorageBusState,
        parent_network: &mut MeStorageNetwork,
        key: AeKey,
        amount: u128,
        mode: Actionable,
        guard: &mut VisitedNetworkGuard,
    ) -> u128 {
        if self.is_passthrough_mode() {
            if !guard.try_enter(self.owner_grid) {
                return 0;
            }
            let out = bus.insert_through_bus_skip_grid(
                parent_network,
                key,
                amount,
                mode,
                guard,
                Some(self.owner_grid),
            );
            guard.leave(self.owner_grid);
            out
        } else {
            bus.insert_through_bus(self, key, amount, mode, guard)
        }
    }

    pub fn extract_for_storage_bus(
        &mut self,
        bus: &StorageBusState,
        parent_network: &mut MeStorageNetwork,
        key: &AeKey,
        amount: u128,
        mode: Actionable,
        guard: &mut VisitedNetworkGuard,
    ) -> u128 {
        if self.is_passthrough_mode() {
            if !guard.try_enter(self.owner_grid) {
                return 0;
            }
            let out = bus.extract_through_bus_skip_grid(
                parent_network,
                key,
                amount,
                mode,
                guard,
                Some(self.owner_grid),
            );
            guard.leave(self.owner_grid);
            out
        } else {
            bus.extract_through_bus(self, key, amount, mode, guard)
        }
    }
}

impl IndexedStoragePort for MeInterfaceState {
    fn count_key(&self, key: &ResourceKey) -> Quantity {
        let total = self
            .storage_slots
            .iter()
            .flatten()
            .filter(|(k, _)| &k.resource == key)
            .fold(0u128, |acc, (_, amt)| acc.saturating_add(*amt));
        Quantity::new(total)
    }

    fn count_tag(&self, tag: &Identifier, tags: &TagRegistry) -> Quantity {
        let total = self
            .storage_slots
            .iter()
            .flatten()
            .filter_map(|(k, amt)| match &k.resource {
                ResourceKey::Item(id) if tags.item_has_tag(id, tag) => Some(*amt),
                _ => None,
            })
            .fold(0u128, u128::saturating_add);
        Quantity::new(total)
    }

    fn insert_key(&mut self, key: ResourceKey, amount: Quantity, simulate: bool) -> Quantity {
        if amount.is_zero() {
            return Quantity::ZERO;
        }
        let ae_key = AeKey::from_resource_key(key);
        let slot_cap = if ae_key.key_type() == AeKeyType::Fluid {
            4_000u128
        } else {
            64u128
        };
        let mut remaining = amount.0;
        let mut accepted = 0u128;

        for slot in &mut self.storage_slots {
            if remaining == 0 {
                break;
            }
            match slot {
                Some((k, cur)) if k == &ae_key => {
                    let add = remaining.min(slot_cap.saturating_sub(*cur));
                    if add > 0 {
                        if !simulate {
                            *cur += add;
                        }
                        accepted += add;
                        remaining -= add;
                    }
                }
                _ => {}
            }
        }
        for slot in &mut self.storage_slots {
            if remaining == 0 {
                break;
            }
            if slot.is_none() {
                let put = remaining.min(slot_cap);
                if !simulate {
                    *slot = Some((ae_key.clone(), put));
                }
                accepted += put;
                remaining -= put;
            }
        }
        Quantity::new(accepted)
    }

    fn extract_key(&mut self, key: &ResourceKey, max: Quantity, simulate: bool) -> Quantity {
        let mut remaining = max.0;
        let mut extracted = 0u128;
        for slot in &mut self.storage_slots {
            if remaining == 0 {
                break;
            }
            if let Some((k, cur)) = slot
                && &k.resource == key
            {
                let take = (*cur).min(remaining);
                extracted += take;
                remaining -= take;
                if !simulate && take > 0 {
                    *cur -= take;
                    if *cur == 0 {
                        *slot = None;
                    }
                }
            }
        }
        Quantity::new(extracted)
    }

    fn extract_tag(
        &mut self,
        tag: &Identifier,
        tags: &TagRegistry,
        max: Quantity,
        simulate: bool,
    ) -> Vec<(ResourceKey, Quantity)> {
        let mut remaining = max.0;
        let mut out = Vec::new();
        for slot in &mut self.storage_slots {
            if remaining == 0 {
                break;
            }
            if let Some((k, cur)) = slot
                && let ResourceKey::Item(id) = &k.resource
                && tags.item_has_tag(id, tag)
            {
                let take = (*cur).min(remaining);
                if take > 0 {
                    remaining -= take;
                    out.push((k.resource.clone(), Quantity::new(take)));
                    if !simulate {
                        *cur -= take;
                        if *cur == 0 {
                            *slot = None;
                        }
                    }
                }
            }
        }
        out
    }

    fn snapshot_keys(&self) -> Vec<(ResourceKey, Quantity)> {
        self.storage_slots
            .iter()
            .flatten()
            .map(|(k, a)| (k.resource.clone(), Quantity::new(*a)))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmitterCompareMode {
    #[default]
    EmitWhenAboveOrEqual,
    EmitWhenBelow,
}

/// Emits redstone (`0` or `15`) based on ME item/fluid stock or active crafting job status.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageLevelEmitterState {
    pub tracked_key: Option<AeKey>,
    pub threshold: u128,
    pub compare: EmitterCompareMode,
    pub fuzzy: Option<FuzzyMode>,
    pub emit_for_crafting: bool,
    pub crafting_active: bool,
    pub powered: bool,
}

impl StorageLevelEmitterState {
    pub fn redstone_output(&self, storage: &KeyCounter) -> u8 {
        if !self.powered {
            return 0;
        }
        if self.emit_for_crafting {
            return if self.crafting_active { 15 } else { 0 };
        }
        let amount = match &self.tracked_key {
            None => storage.total_amount(),
            Some(key) => {
                if let Some(fmode) = self.fuzzy {
                    storage
                        .find_fuzzy(key, fmode)
                        .into_iter()
                        .fold(0u128, |acc, (_, amt)| acc.saturating_add(amt))
                } else {
                    storage.get(key)
                }
            }
        };
        let active = match self.compare {
            EmitterCompareMode::EmitWhenAboveOrEqual => amount >= self.threshold,
            EmitterCompareMode::EmitWhenBelow => amount < self.threshold,
        };
        if active { 15 } else { 0 }
    }
}

/// Emits redstone (`0` or `15`) based on ME Energy Grid stored `mAE`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnergyLevelEmitterState {
    pub threshold_mae: u128,
    pub compare: EmitterCompareMode,
    pub powered: bool,
}

impl EnergyLevelEmitterState {
    pub fn redstone_output(&self, energy: &EnergyGrid) -> u8 {
        if !self.powered {
            return 0;
        }
        let stored = energy.total_stored_mae();
        let active = match self.compare {
            EmitterCompareMode::EmitWhenAboveOrEqual => stored >= self.threshold_mae,
            EmitterCompareMode::EmitWhenBelow => stored < self.threshold_mae,
        };
        if active { 15 } else { 0 }
    }
}

/// Breaks blocks directly into ME Network storage (supports Silk Touch, Fortune, blacklist,
/// and zero-drop atomic storage/energy check).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnihilationPlaneState {
    pub silk_touch: bool,
    pub fortune_level: u8,
    pub efficiency_level: u8,
    pub blacklist: BTreeSet<Identifier>,
}

impl Default for AnnihilationPlaneState {
    fn default() -> Self {
        let mut blacklist = BTreeSet::new();
        for id in [
            "minecraft:air",
            "minecraft:cave_air",
            "minecraft:void_air",
            "minecraft:bedrock",
            "minecraft:barrier",
            "minecraft:command_block",
        ] {
            blacklist.insert(Identifier::unchecked(id));
        }
        Self {
            silk_touch: false,
            fortune_level: 0,
            efficiency_level: 0,
            blacklist,
        }
    }
}

impl AnnihilationPlaneState {
    pub fn try_harvest_block(
        &self,
        block_id: &Identifier,
        drops: &[(AeKey, u128)],
        network: &mut MeStorageNetwork,
        energy: &mut EnergyGrid,
    ) -> Result<Vec<(AeKey, u128)>, &'static str> {
        if self.blacklist.contains(block_id) {
            return Err("target block is blacklisted from annihilation");
        }
        let effective_drops: Vec<(AeKey, u128)> = if self.silk_touch {
            vec![(AeKey::from_resource_key(ResourceKey::Item(block_id.clone())), 1)]
        } else if self.fortune_level > 0 {
            drops
                .iter()
                .map(|(k, amt)| (k.clone(), amt.saturating_add(self.fortune_level as u128)))
                .collect()
        } else {
            drops.to_vec()
        };

        if effective_drops.is_empty() {
            return Err("target block produced no harvestable drops");
        }

        let cost_mae = 1_000u128.saturating_mul(1 + self.fortune_level as u128);
        if energy.extract_power(cost_mae, Actionable::Simulate) < cost_mae {
            return Err("insufficient AE energy for annihilation");
        }

        // Simulate aggregated drop quantities against `network` without cloning storage state.
        let mut aggregated: BTreeMap<AeKey, u128> = BTreeMap::new();
        for (key, amt) in &effective_drops {
            *aggregated.entry(key.clone()).or_insert(0) += *amt;
        }
        for (key, total_amt) in &aggregated {
            if network.insert_ae(key.clone(), *total_amt, Actionable::Simulate) < *total_amt {
                return Err("insufficient ME storage capacity (zero-drop guard)");
            }
        }

        energy.extract_power(cost_mae, Actionable::Modulate);
        for (key, amt) in &effective_drops {
            network.insert_ae(key.clone(), *amt, Actionable::Modulate);
        }
        Ok(effective_drops)
    }
}

/// Places blocks or spawns items directly when resources are inserted into ME storage.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormationPlaneState {
    pub place_as_block: bool,
    pub config: BusFilterConfig,
    pub priority: i32,
}

impl FormationPlaneState {
    pub fn insert_via_plane(
        &self,
        key: AeKey,
        amount: u128,
        dim: &DimensionId,
        target_pos: BlockPos,
        target_is_air: bool,
        mode: Actionable,
    ) -> (u128, Vec<Ae2Effect>) {
        if amount == 0 {
            return (0, Vec::new());
        }
        let limit = self.config.active_filter_limit(18, 9);
        if !self.config.matches_filter_with_limit(&key, limit, true) {
            return (0, Vec::new());
        }

        if self.place_as_block {
            if !target_is_air {
                return (0, Vec::new());
            }
            let (needed, block_id) = match &key.resource {
                ResourceKey::Item(id) => (1u128, id.clone()),
                ResourceKey::Fluid(id) => (1_000u128, id.clone()),
                _ => return (0, Vec::new()),
            };
            if amount < needed {
                return (0, Vec::new());
            }
            let effects = if mode == Actionable::Modulate {
                vec![Ae2Effect::SetBlock {
                    dim: dim.clone(),
                    pos: target_pos,
                    state: BlockStateSnapshot::simple(block_id.as_str()),
                }]
            } else {
                Vec::new()
            };
            (needed, effects)
        } else {
            let ResourceKey::Item(id) = key.resource else {
                return (0, Vec::new());
            };
            let drop_count = amount.min(64);
            let effects = if mode == Actionable::Modulate {
                vec![Ae2Effect::SpawnItem {
                    dim: dim.clone(),
                    pos: target_pos.center(),
                    stack: ItemStack::new(id, drop_count as u32),
                }]
            } else {
                Vec::new()
            };
            (drop_count, effects)
        }
    }
}
