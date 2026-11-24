//! Crafting CPU cuboid validator, multi-CPU parallel `ExecutingJob` runtime,
//! `MolecularAssemblerState`, and `PatternProviderState` (`mk_acl::automation::PatternCraftable`)
//! (`crafting_cpu.rs`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::acl::automation::{
    IndexedStoragePort, PatternBatch, PatternCraftState, PatternCraftable, PatternInput,
};
use super::acl::engine::{BlockPos, Identifier};
use super::acl::resource::{Quantity, ResourceKey};
use super::acl::tick_guard::{Acceleratable, TickPolicy};
use super::autocrafting_dag::CraftingPlan;
use super::contracts::{Actionable, RedstoneSignalState};
use super::grid_graph::GridNodeId;
use super::pattern_encoder::{EncodedPattern, PatternId};
use super::storage_cells::{AeKey, CellTier, KeyCounter, MeStorageNetwork};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuBlockKind {
    CraftingUnit,
    CraftingStorage(CellTier),
    CraftingAccelerator,
    CraftingMonitor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuValidationError {
    EmptyCluster,
    NotSolidCuboid,
    NoStorageBlock,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftingCpuSpecs {
    pub total_storage_bytes: u64,
    pub co_processors: u32,
    pub monitor_count: u32,
    pub bounds_min: BlockPos,
    pub bounds_max: BlockPos,
    pub block_count: usize,
}

/// Validates AE2's solid-cuboid Crafting CPU multiblock rule (no holes, >= 1 Storage block).
pub fn validate_crafting_cpu_cuboid(
    blocks: &BTreeMap<BlockPos, CpuBlockKind>,
) -> Result<CraftingCpuSpecs, CpuValidationError> {
    if blocks.is_empty() {
        return Err(CpuValidationError::EmptyCluster);
    }

    let first = *blocks.keys().next().expect("non-empty");
    let mut min = first;
    let mut max = first;
    let mut total_storage_bytes = 0u64;
    let mut accelerators = 0u32;
    let mut monitor_count = 0u32;

    for (&pos, &kind) in blocks {
        min.x = min.x.min(pos.x);
        min.y = min.y.min(pos.y);
        min.z = min.z.min(pos.z);
        max.x = max.x.max(pos.x);
        max.y = max.y.max(pos.y);
        max.z = max.z.max(pos.z);

        match kind {
            CpuBlockKind::CraftingUnit => {}
            CpuBlockKind::CraftingStorage(tier) => {
                total_storage_bytes = total_storage_bytes.saturating_add(tier.total_bytes());
            }
            CpuBlockKind::CraftingAccelerator => accelerators = accelerators.saturating_add(1),
            CpuBlockKind::CraftingMonitor => monitor_count = monitor_count.saturating_add(1),
        }
    }

    let dx = (max.x - min.x + 1) as usize;
    let dy = (max.y - min.y + 1) as usize;
    let dz = (max.z - min.z + 1) as usize;
    if dx.saturating_mul(dy).saturating_mul(dz) != blocks.len() {
        return Err(CpuValidationError::NotSolidCuboid);
    }

    if total_storage_bytes == 0 {
        return Err(CpuValidationError::NoStorageBlock);
    }

    Ok(CraftingCpuSpecs {
        total_storage_bytes,
        co_processors: 1u32.saturating_add(accelerators),
        monitor_count,
        bounds_min: min,
        bounds_max: max,
        block_count: blocks.len(),
    })
}

/// Pattern Provider locking modes preventing batch over-insertion into external machines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockCraftingMode {
    #[default]
    None,
    LockUntilPrimaryReturned,
    LockUntilAllReturned,
    LockWhileRedstoneHigh,
    LockWhileRedstoneLow,
    LockUntilRedstonePulse,
}

/// Pattern Provider managing Blocking Mode, 3+ Lock Modes, round-robin dispatch, and
/// `mk_acl::automation::PatternCraftable` zero-drop integration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternProviderState {
    pub node_id: GridNodeId,
    pub patterns: Vec<PatternId>,
    pub blocking_mode: bool,
    pub lock_mode: LockCraftingMode,
    pub locked: bool,
    pub expected_returns: KeyCounter,
    pub primary_return_key: Option<AeKey>,
    pub round_robin_cursor: usize,
    pub target_nodes: Vec<GridNodeId>,
    pub next_batch_id: u64,
}

impl PatternProviderState {
    pub fn new(node_id: GridNodeId) -> Self {
        Self {
            node_id,
            patterns: Vec::new(),
            blocking_mode: false,
            lock_mode: LockCraftingMode::None,
            locked: false,
            expected_returns: KeyCounter::new(),
            primary_return_key: None,
            round_robin_cursor: 0,
            target_nodes: Vec::new(),
            next_batch_id: 1,
        }
    }

    pub fn pulse_redstone(&mut self, signal: RedstoneSignalState) {
        if self.lock_mode == LockCraftingMode::LockUntilRedstonePulse && signal.rising_edge {
            self.locked = false;
        }
    }

    pub fn is_unlocked(&self, signal: RedstoneSignalState) -> bool {
        match self.lock_mode {
            LockCraftingMode::None => !self.locked,
            LockCraftingMode::LockUntilPrimaryReturned
            | LockCraftingMode::LockUntilAllReturned
            | LockCraftingMode::LockUntilRedstonePulse => !self.locked,
            LockCraftingMode::LockWhileRedstoneHigh => signal.power == 0,
            LockCraftingMode::LockWhileRedstoneLow => signal.power > 0,
        }
    }

    pub fn on_item_returned(&mut self, key: &AeKey, amount: u128) {
        self.expected_returns.remove(key, amount);
        match self.lock_mode {
            LockCraftingMode::LockUntilPrimaryReturned => {
                if self.primary_return_key.as_ref() == Some(key) {
                    self.locked = false;
                    self.expected_returns = KeyCounter::new();
                    self.primary_return_key = None;
                }
            }
            LockCraftingMode::LockUntilAllReturned => {
                if self.expected_returns.is_empty() {
                    self.locked = false;
                    self.primary_return_key = None;
                }
            }
            _ => {}
        }
    }

    fn engage_post_dispatch_lock(&mut self, pattern: &EncodedPattern) {
        match self.lock_mode {
            LockCraftingMode::LockUntilPrimaryReturned
            | LockCraftingMode::LockUntilAllReturned
            | LockCraftingMode::LockUntilRedstonePulse => {
                self.locked = true;
                self.primary_return_key = Some(pattern.primary_output().0.clone());
                self.expected_returns = KeyCounter::new();
                for (out_k, out_amt) in &pattern.outputs {
                    self.expected_returns.add(out_k.clone(), *out_amt);
                }
                for inp in &pattern.inputs {
                    if inp.catalyst {
                        self.expected_returns.add(inp.primary.clone(), inp.amount);
                    }
                }
            }
            _ => {}
        }
    }

    /// Dispatches a pattern batch atomically to an `mk_acl::automation::PatternCraftable` machine
    /// (e.g., Botania Runic Altar, Astral Sorcery Altar, or Mekanism Infuser).
    pub fn dispatch_to_craftable(
        &mut self,
        pattern: &EncodedPattern,
        craftable: &mut dyn PatternCraftable,
        signal: RedstoneSignalState,
    ) -> Result<u64, &'static str> {
        let resolved: Vec<(AeKey, u128, bool)> = pattern
            .inputs
            .iter()
            .map(|s| (s.primary.clone(), s.amount, s.catalyst))
            .collect();
        self.dispatch_to_craftable_resolved(pattern, &resolved, craftable, signal)
    }

    fn dispatch_to_craftable_resolved(
        &mut self,
        pattern: &EncodedPattern,
        resolved_inputs: &[(AeKey, u128, bool)],
        craftable: &mut dyn PatternCraftable,
        signal: RedstoneSignalState,
    ) -> Result<u64, &'static str> {
        if !self.is_unlocked(signal) {
            return Err("pattern provider is locked");
        }
        let batch_id = self.next_batch_id;
        let batch = PatternBatch {
            batch_id,
            recipe_id: pattern.recipe_id.clone(),
            inputs: resolved_inputs
                .iter()
                .map(|(k, amt, cat)| PatternInput {
                    key: k.to_resource_key(),
                    amount: Quantity::new(*amt),
                    catalyst: *cat,
                })
                .collect(),
        };

        if self.blocking_mode && !matches!(craftable.poll_state(), PatternCraftState::Idle) {
            return Err("pattern provider blocked: target machine is busy");
        }
        if !craftable.can_accept(&batch) {
            return Err("target PatternCraftable cannot accept batch");
        }

        craftable
            .inject_batch(batch)
            .map_err(|_| "PatternCraftable rejected batch injection")?;
        self.next_batch_id = self.next_batch_id.saturating_add(1);
        self.engage_post_dispatch_lock(pattern);
        Ok(batch_id)
    }

    /// Collects completed outputs & returned catalysts with zero world drops and updates locks.
    pub fn poll_and_collect_craftable(
        &mut self,
        craftable: &mut dyn PatternCraftable,
    ) -> Vec<(AeKey, u128)> {
        if !matches!(craftable.poll_state(), PatternCraftState::Completed { .. }) {
            return Vec::new();
        }
        let Some((outputs, catalysts)) = craftable.collect_outputs() else {
            return Vec::new();
        };
        let mut collected = Vec::with_capacity(outputs.len() + catalysts.len());
        for entry in outputs.into_iter().chain(catalysts.into_iter()) {
            let ae_key = AeKey::from_resource_key(entry.key);
            let amt = entry.amount.0;
            self.on_item_returned(&ae_key, amt);
            collected.push((ae_key, amt));
        }
        collected
    }

    /// Dispatches pattern inputs into an external container port (`IndexedStoragePort`),
    /// enforcing Blocking Mode (`port.snapshot_keys().is_empty()`) and Simulate -> Modulate safety.
    pub fn dispatch_to_port(
        &mut self,
        pattern: &EncodedPattern,
        port: &mut dyn IndexedStoragePort,
        signal: RedstoneSignalState,
    ) -> Result<(), &'static str> {
        let resolved: Vec<(AeKey, u128, bool)> = pattern
            .inputs
            .iter()
            .map(|s| (s.primary.clone(), s.amount, s.catalyst))
            .collect();
        self.dispatch_to_port_resolved(pattern, &resolved, port, signal)
    }

    fn dispatch_to_port_resolved(
        &mut self,
        pattern: &EncodedPattern,
        resolved_inputs: &[(AeKey, u128, bool)],
        port: &mut dyn IndexedStoragePort,
        signal: RedstoneSignalState,
    ) -> Result<(), &'static str> {
        if !self.is_unlocked(signal) {
            return Err("pattern provider is locked");
        }
        if self.blocking_mode && !port.snapshot_keys().is_empty() {
            return Err("pattern provider blocked: external container is non-empty");
        }

        let mut aggregated: BTreeMap<ResourceKey, u128> = BTreeMap::new();
        for (k, amt, _) in resolved_inputs {
            *aggregated.entry(k.to_resource_key()).or_insert(0) += *amt;
        }
        for (rk, total_amt) in &aggregated {
            let can = port.insert_key(rk.clone(), Quantity::new(*total_amt), true).0;
            if can < *total_amt {
                return Err("external container lacks space for full pattern batch");
            }
        }
        for (k, amt, _) in resolved_inputs {
            port.insert_key(k.to_resource_key(), Quantity::new(*amt), false);
        }
        self.engage_post_dispatch_lock(pattern);
        Ok(())
    }
}

/// Auto-crafter executing non-processing Crafting/Smithing/Stonecutting patterns (0..=5 Speed).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MolecularAssemblerState {
    pub node_id: GridNodeId,
    pub acceleration_cards: u8,
    pub active_pattern: Option<PatternId>,
    pub pending_outputs: Vec<(AeKey, u128)>,
    pub progress_bps: u16,
    #[serde(default)]
    pub completed_buffer: Vec<(AeKey, u128)>,
}

impl MolecularAssemblerState {
    pub fn new(node_id: GridNodeId, acceleration_cards: u8) -> Self {
        Self {
            node_id,
            acceleration_cards: acceleration_cards.min(5),
            active_pattern: None,
            pending_outputs: Vec::new(),
            progress_bps: 0,
            completed_buffer: Vec::new(),
        }
    }

    pub const fn is_idle(&self) -> bool {
        self.active_pattern.is_none()
    }

    pub const fn progress_per_tick(&self) -> u16 {
        match self.acceleration_cards {
            0 => 1_000,
            1 => 2_000,
            2 => 3_334,
            3 => 5_000,
            _ => 10_000,
        }
    }

    pub fn start_craft(&mut self, pattern: &EncodedPattern) -> bool {
        if !self.is_idle() || pattern.is_processing() {
            return false;
        }
        self.active_pattern = Some(pattern.id);
        self.pending_outputs = pattern.outputs.clone();
        self.progress_bps = 0;
        true
    }

    pub fn tick_step(&mut self) -> Vec<(AeKey, u128)> {
        if self.active_pattern.is_some() {
            self.progress_bps = self.progress_bps.saturating_add(self.progress_per_tick());
            if self.progress_bps >= 10_000 {
                self.active_pattern = None;
                self.progress_bps = 0;
                self.completed_buffer.extend(self.pending_outputs.drain(..));
            }
        }
        std::mem::take(&mut self.completed_buffer)
    }
}

impl Acceleratable for MolecularAssemblerState {
    fn tick_policy(&self) -> TickPolicy {
        TickPolicy::StepBounded {
            max_steps_per_tick: 8,
        }
    }

    fn tick_with_scale(&mut self, dt_multiplier: u32) {
        for _ in 0..dt_multiplier.clamp(1, 8) {
            let done = self.tick_step();
            self.completed_buffer.extend(done);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutingJobStatus {
    Running,
    WaitingForOutputs,
    Completed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCraftTask {
    pub pattern_id: PatternId,
    pub recipe_id: Identifier,
    pub remaining_crafts: u128,
    pub is_processing: bool,
}

/// Persistent autocrafting execution ledger surviving world save/reload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutingJob {
    pub job_id: u64,
    pub target: AeKey,
    pub requested_amount: u128,
    pub bytes_used: u64,
    pub reserved_inventory: KeyCounter,
    pub pending_steps: Vec<PendingCraftTask>,
    pub waiting_outputs: KeyCounter,
    pub status: ExecutingJobStatus,
    pub final_output_delivered: bool,
}

/// Single formed Crafting CPU multiblock cluster (immune to external time dilation).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftingCpuCluster {
    pub cpu_id: u32,
    pub specs: CraftingCpuSpecs,
    pub busy_job: Option<ExecutingJob>,
    pub custom_name: Option<String>,
}

impl CraftingCpuCluster {
    pub fn new(cpu_id: u32, specs: CraftingCpuSpecs) -> Self {
        Self {
            cpu_id,
            specs,
            busy_job: None,
            custom_name: None,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.busy_job.as_ref().is_none_or(|j| {
            matches!(
                j.status,
                ExecutingJobStatus::Completed | ExecutingJobStatus::Cancelled
            )
        })
    }

    pub fn take_finished_job(&mut self) -> Option<ExecutingJob> {
        if self.busy_job.as_ref().is_some_and(|j| {
            matches!(
                j.status,
                ExecutingJobStatus::Completed | ExecutingJobStatus::Cancelled
            )
        }) {
            self.busy_job.take()
        } else {
            None
        }
    }

    pub fn can_accept_plan(&self, plan: &CraftingPlan) -> bool {
        self.is_idle()
            && !plan.simulated
            && plan.missing_ingredients.is_empty()
            && plan.bytes_required <= self.specs.total_storage_bytes
    }

    /// Reserves all required stock atomically (`Simulate -> Modulate`) and starts the job.
    pub fn start_job(
        &mut self,
        job_id: u64,
        plan: &CraftingPlan,
        network: &mut MeStorageNetwork,
    ) -> Result<(), &'static str> {
        if !self.is_idle() {
            return Err("crafting CPU is already busy");
        }
        if plan.simulated || !plan.missing_ingredients.is_empty() {
            return Err("cannot start simulated or incomplete crafting plan");
        }
        if plan.bytes_required > self.specs.total_storage_bytes {
            return Err("crafting plan exceeds CPU storage bytes");
        }

        // Phase 1: Verify every required stock entry can be extracted atomically.
        for (key, &amt) in &plan.used_from_stock {
            if network.extract_ae(key, amt, Actionable::Simulate) < amt {
                return Err("network stock changed before job confirmation");
            }
        }

        // Phase 2: Commit reservation into CPU buffer.
        let mut reserved_inventory = KeyCounter::new();
        for (key, &amt) in &plan.used_from_stock {
            let taken = network.extract_ae(key, amt, Actionable::Modulate);
            reserved_inventory.add(key.clone(), taken);
        }

        let pending_steps = plan
            .steps
            .iter()
            .map(|s| PendingCraftTask {
                pattern_id: s.pattern_id,
                recipe_id: s.recipe_id.clone(),
                remaining_crafts: s.craft_count,
                is_processing: s.is_processing,
            })
            .collect();

        self.busy_job = Some(ExecutingJob {
            job_id,
            target: plan.target.clone(),
            requested_amount: plan.requested_amount,
            bytes_used: plan.bytes_required,
            reserved_inventory,
            pending_steps,
            waiting_outputs: KeyCounter::new(),
            status: ExecutingJobStatus::Running,
            final_output_delivered: false,
        });
        Ok(())
    }

    /// Cancels an active job and refunds 100% of reserved & intermediate stock to `network`
    /// (retaining any overflow that does not fit in ME storage so zero items are lost).
    pub fn cancel_job(&mut self, network: &mut MeStorageNetwork) -> Option<ExecutingJob> {
        let mut job = self.busy_job.take()?;
        let entries: Vec<(AeKey, u128)> = job
            .reserved_inventory
            .iter()
            .map(|(k, &v)| (k.clone(), v))
            .collect();
        let mut uninserted = KeyCounter::new();
        for (k, amt) in entries {
            let inserted = network.insert_ae(k.clone(), amt, Actionable::Modulate);
            let rem = amt.saturating_sub(inserted);
            if rem > 0 {
                uninserted.add(k, rem);
            }
        }
        job.reserved_inventory = uninserted;
        job.status = ExecutingJobStatus::Cancelled;
        Some(job)
    }

    /// Captures items inserted into the ME network if this CPU is actively awaiting them.
    /// Returns the amount intercepted into CPU reserved buffer (`0` if not awaited).
    pub fn notify_item_inserted(&mut self, key: &AeKey, amount: u128) -> u128 {
        let Some(job) = &mut self.busy_job else {
            return 0;
        };
        let awaited = job.waiting_outputs.get(key);
        if awaited == 0 || amount == 0 {
            return 0;
        }
        let taken = amount.min(awaited);
        job.waiting_outputs.remove(key, taken);
        job.reserved_inventory.add(key.clone(), taken);
        taken
    }

    fn deliver_returned_into_job(job: &mut ExecutingJob, key: AeKey, amount: u128) {
        if amount == 0 {
            return;
        }
        job.waiting_outputs.remove(&key, amount);
        job.reserved_inventory.add(key, amount);
    }

    /// Advances active assemblers & Pattern Providers up to `specs.co_processors` parallel crafts.
    #[allow(clippy::too_many_arguments)]
    pub fn tick_cpu(
        &mut self,
        patterns: &[EncodedPattern],
        assemblers: &mut [MolecularAssemblerState],
        providers: &mut [PatternProviderState],
        craftables: &mut BTreeMap<GridNodeId, &mut dyn PatternCraftable>,
        ports: &mut BTreeMap<GridNodeId, &mut dyn IndexedStoragePort>,
        network: &mut MeStorageNetwork,
        signal: RedstoneSignalState,
    ) -> ExecutingJobStatus {
        let Some(job) = &mut self.busy_job else {
            return ExecutingJobStatus::Completed;
        };

        // 1. Harvest finished Molecular Assembler crafts into job buffer.
        for asm in assemblers.iter_mut() {
            for (k, amt) in asm.tick_step() {
                Self::deliver_returned_into_job(job, k, amt);
            }
        }

        // 2. Poll completed PatternCraftable stations with zero world drops.
        for prov in providers.iter_mut() {
            for &target_id in &prov.target_nodes.clone() {
                if let Some(craftable) = craftables.get_mut(&target_id) {
                    for (k, amt) in prov.poll_and_collect_craftable(*craftable) {
                        Self::deliver_returned_into_job(job, k, amt);
                    }
                }
            }
        }

        // 3. Dispatch up to `co_processors` tasks whose inputs are ready in reserved_inventory.
        let mut ops_left = self.specs.co_processors;
        while ops_left > 0 {
            let mut dispatched_any = false;
            for step_idx in 0..job.pending_steps.len() {
                if ops_left == 0 {
                    break;
                }
                if job.pending_steps[step_idx].remaining_crafts == 0 {
                    continue;
                }
                let pat_id = job.pending_steps[step_idx].pattern_id;
                let Some(pat) = patterns.iter().find(|p| p.id == pat_id) else {
                    continue;
                };

                // Check whether reserved_inventory holds one craft's inputs (or substitutes).
                let mut resolved_inputs: Vec<(AeKey, u128, bool, Option<(AeKey, u128)>)> =
                    Vec::with_capacity(pat.inputs.len());
                let mut ready = true;
                for slot in &pat.inputs {
                    if job.reserved_inventory.get(&slot.primary) >= slot.amount {
                        resolved_inputs.push((
                            slot.primary.clone(),
                            slot.amount,
                            slot.catalyst,
                            slot.remaining_byproduct.clone(),
                        ));
                    } else if pat.allow_substitutes && !slot.substitutes.is_empty() {
                        if let Some(sub) = slot
                            .substitutes
                            .iter()
                            .find(|s| job.reserved_inventory.get(s) >= slot.amount)
                        {
                            resolved_inputs.push((
                                sub.clone(),
                                slot.amount,
                                slot.catalyst,
                                slot.remaining_byproduct.clone(),
                            ));
                        } else {
                            ready = false;
                            break;
                        }
                    } else {
                        ready = false;
                        break;
                    }
                }
                if !ready {
                    continue;
                }

                if !pat.is_processing() {
                    if let Some(asm) = assemblers.iter_mut().find(|a| a.is_idle()) {
                        for (k, amt, is_cat, byproduct) in resolved_inputs {
                            if !is_cat {
                                job.reserved_inventory.remove(&k, amt);
                                if let Some((by_k, by_amt)) = byproduct {
                                    job.reserved_inventory.add(by_k, by_amt);
                                }
                            }
                        }
                        if asm.start_craft(pat) {
                            for (out_k, out_amt) in &pat.outputs {
                                job.waiting_outputs.add(out_k.clone(), *out_amt);
                            }
                            job.pending_steps[step_idx].remaining_crafts -= 1;
                            ops_left -= 1;
                            dispatched_any = true;
                        }
                    }
                } else if let Some(prov) = providers.iter_mut().find(|p| p.patterns.contains(&pat_id))
                    && !prov.target_nodes.is_empty()
                {
                    let resolved_dispatch: Vec<(AeKey, u128, bool)> = resolved_inputs
                        .iter()
                        .map(|(k, amt, is_cat, _)| (k.clone(), *amt, *is_cat))
                        .collect();
                    let len = prov.target_nodes.len();
                    let start = prov.round_robin_cursor % len;
                    for offset in 0..len {
                        let target_id = prov.target_nodes[(start + offset) % len];
                        let ok = if let Some(craftable) = craftables.get_mut(&target_id) {
                            prov.dispatch_to_craftable_resolved(
                                pat,
                                &resolved_dispatch,
                                *craftable,
                                signal,
                            )
                            .is_ok()
                        } else if let Some(port) = ports.get_mut(&target_id) {
                            prov.dispatch_to_port_resolved(pat, &resolved_dispatch, *port, signal)
                                .is_ok()
                        } else {
                            false
                        };
                        if ok {
                            for (k, amt, is_cat, _) in resolved_inputs {
                                job.reserved_inventory.remove(&k, amt);
                                if is_cat {
                                    job.waiting_outputs.add(k, amt);
                                }
                            }
                            for (out_k, out_amt) in &pat.outputs {
                                job.waiting_outputs.add(out_k.clone(), *out_amt);
                            }
                            job.pending_steps[step_idx].remaining_crafts -= 1;
                            prov.round_robin_cursor = (start + offset + 1) % len;
                            ops_left -= 1;
                            dispatched_any = true;
                            break;
                        }
                    }
                }
            }
            if !dispatched_any {
                break;
            }
        }

        // 4. Finalize job once all steps & awaited outputs are complete.
        let all_steps_done = job
            .pending_steps
            .iter()
            .all(|s| s.remaining_crafts == 0);
        if all_steps_done && job.waiting_outputs.is_empty() {
            let leftovers: Vec<(AeKey, u128)> = job
                .reserved_inventory
                .iter()
                .map(|(k, &v)| (k.clone(), v))
                .collect();
            let mut remaining_inventory = KeyCounter::new();
            for (k, amt) in leftovers {
                let inserted = network.insert_ae(k.clone(), amt, Actionable::Modulate);
                let rem = amt.saturating_sub(inserted);
                if rem > 0 {
                    remaining_inventory.add(k, rem);
                }
            }
            job.reserved_inventory = remaining_inventory;
            if job.reserved_inventory.is_empty() {
                job.status = ExecutingJobStatus::Completed;
                job.final_output_delivered = true;
                ExecutingJobStatus::Completed
            } else {
                job.status = ExecutingJobStatus::WaitingForOutputs;
                ExecutingJobStatus::WaitingForOutputs
            }
        } else if all_steps_done {
            job.status = ExecutingJobStatus::WaitingForOutputs;
            ExecutingJobStatus::WaitingForOutputs
        } else {
            job.status = ExecutingJobStatus::Running;
            ExecutingJobStatus::Running
        }
    }
}

impl Acceleratable for CraftingCpuCluster {
    fn tick_policy(&self) -> TickPolicy {
        TickPolicy::Immune
    }

    fn tick_with_scale(&mut self, _dt_multiplier: u32) {
        // Crafting CPUs are strictly immune to external time dilation.
    }
}

/// Manages all formed Crafting CPU clusters across an ME Network.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftingCpuManager {
    pub cpus: Vec<CraftingCpuCluster>,
    pub next_job_id: u64,
}

impl CraftingCpuManager {
    pub fn new() -> Self {
        Self {
            cpus: Vec::new(),
            next_job_id: 1,
        }
    }

    /// Selects the smallest idle CPU with enough storage bytes for `plan`.
    pub fn select_cpu_for_plan(&self, plan: &CraftingPlan) -> Option<usize> {
        self.cpus
            .iter()
            .enumerate()
            .filter(|(_, cpu)| cpu.can_accept_plan(plan))
            .min_by_key(|(_, cpu)| (cpu.specs.total_storage_bytes, cpu.cpu_id))
            .map(|(idx, _)| idx)
    }

    pub fn submit_job(
        &mut self,
        plan: &CraftingPlan,
        network: &mut MeStorageNetwork,
    ) -> Result<(u32, u64), &'static str> {
        let Some(idx) = self.select_cpu_for_plan(plan) else {
            return Err("no idle Crafting CPU with sufficient storage bytes");
        };
        let job_id = self.next_job_id.max(1);
        self.cpus[idx].start_job(job_id, plan, network)?;
        self.next_job_id = job_id.saturating_add(1);
        Ok((self.cpus[idx].cpu_id, job_id))
    }
}
