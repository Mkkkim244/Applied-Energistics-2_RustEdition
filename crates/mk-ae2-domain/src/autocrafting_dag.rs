//! Immutable-snapshot recursive DAG autocrafting solver (`autocrafting_dag.rs`).
//!
//! Uses a copy-on-write [`VirtualInventory`] overlay over an immutable `KeyCounter` snapshot so
//! 50-depth trees solve well under the `200 µs` release guardrail with cycle detection, catalyst
//! conservation, substitute resolution, partial-stock deduction, and surplus reuse.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::acl::engine::Identifier;
use super::pattern_encoder::{EncodedPattern, PatternId};
use super::storage_cells::{AeKey, AeKeyType, KeyCounter};

fn key_byte_units(key: &AeKey, amt: u128) -> u128 {
    if key.key_type() == AeKeyType::Fluid {
        amt.div_ceil(1_000)
    } else {
        amt
    }
}

/// Lookup index mapping primary output [`AeKey`] -> candidate indices into the pattern slice.
#[derive(Clone, Debug, Default)]
pub struct PatternIndex {
    by_output: BTreeMap<AeKey, Vec<usize>>,
}

impl PatternIndex {
    pub fn build(patterns: &[EncodedPattern]) -> Self {
        let mut by_output: BTreeMap<AeKey, Vec<usize>> = BTreeMap::new();
        for (idx, pat) in patterns.iter().enumerate() {
            let out_key = pat.primary_output().0.clone();
            by_output.entry(out_key).or_default().push(idx);
        }
        Self { by_output }
    }

    pub fn candidates(&self, output: &AeKey) -> &[usize] {
        self.by_output.get(output).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// Zero-clone Copy-on-Write inventory overlay over an immutable [`KeyCounter`] snapshot.
#[derive(Clone, Debug)]
pub struct VirtualInventory<'a> {
    base: &'a KeyCounter,
    consumed_base: BTreeMap<AeKey, u128>,
    surplus: BTreeMap<AeKey, u128>,
}

impl<'a> VirtualInventory<'a> {
    pub fn new(base: &'a KeyCounter) -> Self {
        Self {
            base,
            consumed_base: BTreeMap::new(),
            surplus: BTreeMap::new(),
        }
    }

    pub fn available_base(&self, key: &AeKey) -> u128 {
        let init = self.base.get(key);
        let used = self.consumed_base.get(key).copied().unwrap_or(0);
        init.saturating_sub(used)
    }

    pub fn available_surplus(&self, key: &AeKey) -> u128 {
        self.surplus.get(key).copied().unwrap_or(0)
    }

    pub fn get(&self, key: &AeKey) -> u128 {
        self.available_base(key).saturating_add(self.available_surplus(key))
    }

    /// Consumes up to `amount`, draining internal plan surplus before initial base stock.
    pub fn take(&mut self, key: &AeKey, amount: u128) -> u128 {
        if amount == 0 {
            return 0;
        }
        let mut taken = 0u128;
        if let Some(sur) = self.surplus.get_mut(key) {
            let from_sur = (*sur).min(amount);
            *sur -= from_sur;
            taken += from_sur;
            if *sur == 0 {
                self.surplus.remove(key);
            }
        }
        let rem = amount - taken;
        if rem > 0 {
            let avail = self.available_base(key);
            let from_base = rem.min(avail);
            if from_base > 0 {
                *self.consumed_base.entry(key.clone()).or_insert(0) += from_base;
                taken += from_base;
            }
        }
        taken
    }

    pub fn add_surplus(&mut self, key: AeKey, amount: u128) {
        if amount == 0 {
            return;
        }
        let slot = self.surplus.entry(key).or_insert(0);
        *slot = slot.saturating_add(amount);
    }
}

/// Aggregated crafting operation step in bottom-up execution order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedCraftStep {
    pub pattern_id: PatternId,
    pub recipe_id: Identifier,
    pub craft_count: u128,
    pub depth: usize,
    pub is_processing: bool,
}

/// Immutable simulation / confirmation plan produced by [`calculate_crafting_plan`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftingPlan {
    pub target: AeKey,
    pub requested_amount: u128,
    pub simulated: bool,
    pub cycle_detected: Option<Vec<AeKey>>,
    pub bytes_required: u64,
    pub used_from_stock: BTreeMap<AeKey, u128>,
    pub missing_ingredients: BTreeMap<AeKey, u128>,
    pub byproducts_produced: BTreeMap<AeKey, u128>,
    pub steps: Vec<PlannedCraftStep>,
    pub total_crafts: u128,
    pub max_depth_reached: usize,
}

#[derive(Clone)]
struct SolverState<'a> {
    inv: VirtualInventory<'a>,
    missing: BTreeMap<AeKey, u128>,
    byproducts: BTreeMap<AeKey, u128>,
    steps_by_pat: BTreeMap<PatternId, PlannedCraftStep>,
    cycle_detected: Option<Vec<AeKey>>,
    simulated: bool,
    total_items_touched: u128,
    total_crafts: u128,
    max_depth: usize,
}

/// Expands a crafting tree for `amount` units of `target` from an immutable `stock_snapshot`.
pub fn calculate_crafting_plan(
    target: &AeKey,
    amount: u128,
    stock_snapshot: &KeyCounter,
    patterns: &[EncodedPattern],
) -> CraftingPlan {
    let index = PatternIndex::build(patterns);
    calculate_crafting_plan_with_index(target, amount, stock_snapshot, patterns, &index)
}

/// Reusable-index variant of [`calculate_crafting_plan`].
pub fn calculate_crafting_plan_with_index(
    target: &AeKey,
    amount: u128,
    stock_snapshot: &KeyCounter,
    patterns: &[EncodedPattern],
    index: &PatternIndex,
) -> CraftingPlan {
    let mut state = SolverState {
        inv: VirtualInventory::new(stock_snapshot),
        missing: BTreeMap::new(),
        byproducts: BTreeMap::new(),
        steps_by_pat: BTreeMap::new(),
        cycle_detected: None,
        simulated: false,
        total_items_touched: 0,
        total_crafts: 0,
        max_depth: 0,
    };

    if amount > 0 {
        let mut visiting = BTreeSet::new();
        let mut visit_stack = Vec::new();
        resolve_need(
            target,
            amount,
            0,
            patterns,
            index,
            &mut visiting,
            &mut visit_stack,
            &mut state,
        );
    }

    let mut steps: Vec<PlannedCraftStep> = state.steps_by_pat.into_values().collect();
    steps.sort_by(|a, b| {
        b.depth
            .cmp(&a.depth)
            .then_with(|| a.pattern_id.cmp(&b.pattern_id))
    });

    let bytes_u128 = state
        .total_items_touched
        .saturating_mul(2)
        .saturating_add(state.total_crafts.saturating_mul(8))
        .max(1);
    let bytes_required = bytes_u128.min(u64::MAX as u128) as u64;

    CraftingPlan {
        target: target.clone(),
        requested_amount: amount,
        simulated: state.simulated || !state.missing.is_empty(),
        cycle_detected: state.cycle_detected,
        bytes_required,
        used_from_stock: state.inv.consumed_base,
        missing_ingredients: state.missing,
        byproducts_produced: state.byproducts,
        steps,
        total_crafts: state.total_crafts,
        max_depth_reached: state.max_depth,
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_need(
    item: &AeKey,
    need: u128,
    depth: usize,
    patterns: &[EncodedPattern],
    index: &PatternIndex,
    visiting: &mut BTreeSet<AeKey>,
    visit_stack: &mut Vec<AeKey>,
    state: &mut SolverState<'_>,
) {
    if need == 0 {
        return;
    }
    let taken = state.inv.take(item, need);
    state.total_items_touched = state
        .total_items_touched
        .saturating_add(key_byte_units(item, taken));
    let remaining = need - taken;
    if remaining > 0 {
        expand_need(
            item,
            remaining,
            depth,
            patterns,
            index,
            visiting,
            visit_stack,
            state,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_need(
    item: &AeKey,
    remaining: u128,
    depth: usize,
    patterns: &[EncodedPattern],
    index: &PatternIndex,
    visiting: &mut BTreeSet<AeKey>,
    visit_stack: &mut Vec<AeKey>,
    state: &mut SolverState<'_>,
) {
    state.max_depth = state.max_depth.max(depth);
    state.total_items_touched = state
        .total_items_touched
        .saturating_add(key_byte_units(item, remaining));

    if visiting.contains(item) {
        if state.cycle_detected.is_none() {
            let mut chain = visit_stack.clone();
            chain.push(item.clone());
            state.cycle_detected = Some(chain);
        }
        state.simulated = true;
        *state.missing.entry(item.clone()).or_insert(0) += remaining;
        return;
    }

    let cands = index.candidates(item);
    if cands.is_empty() {
        state.simulated = true;
        *state.missing.entry(item.clone()).or_insert(0) += remaining;
        return;
    }

    visiting.insert(item.clone());
    visit_stack.push(item.clone());

    if cands.len() == 1 {
        let pat = &patterns[cands[0]];
        apply_pattern(
            item,
            remaining,
            depth,
            pat,
            patterns,
            index,
            visiting,
            visit_stack,
            state,
        );
    } else {
        let checkpoint = state.clone();
        let mut best_attempt: Option<SolverState<'_>> = None;
        for &pat_idx in cands {
            let mut attempt = checkpoint.clone();
            apply_pattern(
                item,
                remaining,
                depth,
                &patterns[pat_idx],
                patterns,
                index,
                visiting,
                visit_stack,
                &mut attempt,
            );
            if !attempt.simulated && attempt.cycle_detected.is_none() {
                best_attempt = Some(attempt);
                break;
            }
            if best_attempt.is_none()
                || (attempt.cycle_detected.is_none()
                    && best_attempt.as_ref().is_some_and(|b| b.cycle_detected.is_some()))
            {
                best_attempt = Some(attempt);
            }
        }
        if let Some(chosen) = best_attempt {
            *state = chosen;
        }
    }

    visit_stack.pop();
    visiting.remove(item);
}

#[allow(clippy::too_many_arguments)]
fn apply_pattern(
    target_item: &AeKey,
    remaining: u128,
    depth: usize,
    pat: &EncodedPattern,
    patterns: &[EncodedPattern],
    index: &PatternIndex,
    visiting: &mut BTreeSet<AeKey>,
    visit_stack: &mut Vec<AeKey>,
    state: &mut SolverState<'_>,
) {
    let per_craft = pat.primary_output().1.max(1);
    let crafts = ((remaining - 1) / per_craft) + 1;

    for slot in &pat.inputs {
        let req = if slot.catalyst {
            slot.amount
        } else {
            slot.amount.saturating_mul(crafts)
        };

        let mut still_needed = req - state.inv.take(&slot.primary, req);
        if still_needed > 0 && pat.allow_substitutes && !slot.substitutes.is_empty() {
            for sub in &slot.substitutes {
                if still_needed == 0 {
                    break;
                }
                let from_sub = state.inv.take(sub, still_needed);
                state.total_items_touched = state
                    .total_items_touched
                    .saturating_add(key_byte_units(sub, from_sub));
                still_needed -= from_sub;
            }
        }
        let missing_before = state.missing.get(&slot.primary).copied().unwrap_or(0);
        if still_needed > 0 {
            expand_need(
                &slot.primary,
                still_needed,
                depth + 1,
                patterns,
                index,
                visiting,
                visit_stack,
                state,
            );
        }

        if slot.catalyst {
            // Retain catalyst intact inside the active plan's virtual inventory only if sourced.
            let missing_after = state.missing.get(&slot.primary).copied().unwrap_or(0);
            let newly_missing = missing_after.saturating_sub(missing_before);
            let available_catalyst = req.saturating_sub(newly_missing);
            if available_catalyst > 0 {
                state
                    .inv
                    .add_surplus(slot.primary.clone(), available_catalyst);
            }
        } else if let Some((by_key, by_amt)) = &slot.remaining_byproduct {
            let total_by = by_amt.saturating_mul(crafts);
            state.inv.add_surplus(by_key.clone(), total_by);
            *state.byproducts.entry(by_key.clone()).or_insert(0) += total_by;
        }
    }

    // Batch rounding excess on primary output feeds sibling branches in the same plan.
    let produced_primary = per_craft.saturating_mul(crafts);
    let excess_primary = produced_primary - remaining;
    if excess_primary > 0 {
        state.inv.add_surplus(target_item.clone(), excess_primary);
        *state.byproducts.entry(target_item.clone()).or_insert(0) += excess_primary;
    }

    // Secondary pattern outputs are available as byproducts/surplus.
    for (sec_key, sec_amt) in pat.outputs.iter().skip(1) {
        let total_sec = sec_amt.saturating_mul(crafts);
        state.inv.add_surplus(sec_key.clone(), total_sec);
        *state.byproducts.entry(sec_key.clone()).or_insert(0) += total_sec;
    }

    state.total_crafts = state.total_crafts.saturating_add(crafts);
    state
        .steps_by_pat
        .entry(pat.id)
        .and_modify(|e| {
            e.craft_count = e.craft_count.saturating_add(crafts);
            e.depth = e.depth.max(depth);
        })
        .or_insert_with(|| PlannedCraftStep {
            pattern_id: pat.id,
            recipe_id: pat.recipe_id.clone(),
            craft_count: crafts,
            depth,
            is_processing: pat.is_processing(),
        });
}
