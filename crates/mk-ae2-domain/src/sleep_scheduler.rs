//! Min-heap `SleepableTickQueue` matching AE2 `IGridTickable` + `mk_acl::tick_guard` safety
//! (`sleep_scheduler.rs`).
//!
//! Sleeping devices leave the min-heap completely (O(0) per-tick overhead) until woken by
//! inventory/redstone/neighbor events via [`SleepableTickQueue::alert_device`].

use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::acl::tick_guard::{Acceleratable, TickGuardDispatcher, TickPolicy};
use super::grid_graph::GridNodeId;

/// Modulation feedback returned after a scheduled node runs its grid tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TickRateModulation {
    /// Device had no work and drifts rapidly toward `max_ticks`.
    Idle,
    /// Park device indefinitely with zero per-tick polling until `alert_device` is called.
    Sleep,
    /// Work just started / burst activity: reset interval to `min_ticks`.
    Urgent,
    /// Moderate backoff toward `max_ticks`.
    Slower,
    /// Speed up toward `min_ticks`.
    Faster,
    /// Keep the current tick interval unchanged.
    Same,
}

/// Registration bounds and time-dilation policy for a tickable AE2 device or bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TickingRequest {
    pub min_ticks: u32,
    pub max_ticks: u32,
    pub initial_sleeping: bool,
    pub tick_policy: TickPolicy,
}

impl TickingRequest {
    pub const fn new(
        min_ticks: u32,
        max_ticks: u32,
        initial_sleeping: bool,
        tick_policy: TickPolicy,
    ) -> Self {
        Self {
            min_ticks,
            max_ticks,
            initial_sleeping,
            tick_policy,
        }
    }
}

/// Device emitted by [`SleepableTickQueue::drain_due`] for the current tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DueTick {
    pub node: GridNodeId,
    pub ticks_since_last: u64,
    pub tick_policy: TickPolicy,
}

/// Summary telemetry produced by [`SleepableTickQueue::tick_due_with`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickBatchStats {
    pub due_count: usize,
    pub slept_count: usize,
    pub active_scheduled: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd)]
struct ScheduledEntry {
    next_tick: u64,
    node: GridNodeId,
    generation: u64,
}

#[derive(Clone, Debug)]
struct DeviceTickState {
    min_ticks: u32,
    max_ticks: u32,
    current_interval: u32,
    last_tick: u64,
    next_tick: u64,
    sleeping: bool,
    generation: u64,
    tick_policy: TickPolicy,
}

/// Amortized O(log N) min-heap tick scheduler for buses, interfaces, and ME machines.
#[derive(Debug, Default, Clone)]
pub struct SleepableTickQueue {
    heap: BinaryHeap<Reverse<ScheduledEntry>>,
    devices: Vec<Option<DeviceTickState>>,
    active_scheduled_count: usize,
    due_scratch: Vec<DueTick>,
}

impl SleepableTickQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active_scheduled_count(&self) -> usize {
        self.active_scheduled_count
    }

    /// Registers or replaces a node's ticking contract starting at `now`.
    pub fn register(&mut self, node: GridNodeId, request: TickingRequest, now: u64) {
        let idx = node.0 as usize;
        if idx >= self.devices.len() {
            self.devices.resize_with(idx + 1, || None);
        }

        let prev_gen = if let Some(prev) = &self.devices[idx] {
            if !prev.sleeping {
                self.active_scheduled_count = self.active_scheduled_count.saturating_sub(1);
            }
            prev.generation
        } else {
            0
        };

        let min_ticks = request.min_ticks.max(1);
        let max_ticks = request.max_ticks.max(min_ticks);
        let generation = prev_gen.wrapping_add(1);
        let next_tick = now.saturating_add(min_ticks as u64);

        let state = DeviceTickState {
            min_ticks,
            max_ticks,
            current_interval: min_ticks,
            last_tick: now,
            next_tick,
            sleeping: request.initial_sleeping,
            generation,
            tick_policy: request.tick_policy,
        };

        self.devices[idx] = Some(state);
        if !request.initial_sleeping {
            self.active_scheduled_count += 1;
            self.heap.push(Reverse(ScheduledEntry {
                next_tick,
                node,
                generation,
            }));
        }
    }

    /// Removes a node from the scheduler (stale heap entries expire lazily on pop).
    pub fn unregister(&mut self, node: GridNodeId) {
        let idx = node.0 as usize;
        if let Some(slot) = self.devices.get_mut(idx)
            && let Some(prev) = slot.take()
            && !prev.sleeping
        {
            self.active_scheduled_count = self.active_scheduled_count.saturating_sub(1);
        }
    }

    pub fn is_sleeping(&self, node: GridNodeId) -> bool {
        self.devices
            .get(node.0 as usize)
            .and_then(Option::as_ref)
            .is_some_and(|s| s.sleeping)
    }

    pub fn current_interval(&self, node: GridNodeId) -> Option<u32> {
        self.devices
            .get(node.0 as usize)
            .and_then(Option::as_ref)
            .map(|s| s.current_interval)
    }

    /// Wakes a sleeping or backed-off device so it executes on `now + 1` at `min_ticks`.
    pub fn alert_device(&mut self, node: GridNodeId, now: u64) -> bool {
        let Some(Some(state)) = self.devices.get_mut(node.0 as usize) else {
            return false;
        };
        if state.sleeping {
            state.sleeping = false;
            self.active_scheduled_count += 1;
        }
        state.current_interval = state.min_ticks;
        state.generation = state.generation.wrapping_add(1);
        state.next_tick = now.saturating_add(1);
        let gen_id = state.generation;
        let next_tick = state.next_tick;
        self.heap.push(Reverse(ScheduledEntry {
            next_tick,
            node,
            generation: gen_id,
        }));
        true
    }

    /// Collects all valid entries due on or before `now` into `out`.
    pub fn drain_due(&mut self, now: u64, out: &mut Vec<DueTick>) {
        out.clear();
        while let Some(&Reverse(entry)) = self.heap.peek() {
            if entry.next_tick > now {
                break;
            }
            self.heap.pop();
            let Some(Some(state)) = self.devices.get(entry.node.0 as usize) else {
                continue;
            };
            if state.sleeping || state.generation != entry.generation {
                continue;
            }
            let elapsed = now.saturating_sub(state.last_tick).max(1);
            out.push(DueTick {
                node: entry.node,
                ticks_since_last: elapsed,
                tick_policy: state.tick_policy,
            });
        }
    }

    /// Updates interval/sleep state after executing `node` at `now`. Returns `true` if parked.
    pub fn report_modulation(
        &mut self,
        node: GridNodeId,
        now: u64,
        modulation: TickRateModulation,
    ) -> bool {
        let Some(Some(state)) = self.devices.get_mut(node.0 as usize) else {
            return false;
        };
        state.last_tick = now;
        state.generation = state.generation.wrapping_add(1);

        if modulation == TickRateModulation::Sleep {
            if !state.sleeping {
                state.sleeping = true;
                self.active_scheduled_count = self.active_scheduled_count.saturating_sub(1);
            }
            return true;
        }

        if state.sleeping {
            state.sleeping = false;
            self.active_scheduled_count += 1;
        }

        let min = state.min_ticks;
        let max = state.max_ticks;
        let cur = state.current_interval.clamp(min, max);
        state.current_interval = match modulation {
            TickRateModulation::Idle => cur.saturating_mul(2).clamp(min, max),
            TickRateModulation::Slower => {
                let step = (cur / 2).max(1);
                cur.saturating_add(step).clamp(min, max)
            }
            TickRateModulation::Faster => (cur / 2).max(min),
            TickRateModulation::Urgent => min,
            TickRateModulation::Same => cur,
            TickRateModulation::Sleep => unreachable!(),
        };

        state.next_tick = now.saturating_add(state.current_interval as u64);
        let entry = ScheduledEntry {
            next_tick: state.next_tick,
            node,
            generation: state.generation,
        };
        self.heap.push(Reverse(entry));
        false
    }

    /// Pops all due entries at `now`, runs `f(node, ticks_since_last)`, and reschedules in place.
    pub fn tick_due_with(
        &mut self,
        now: u64,
        mut f: impl FnMut(GridNodeId, u64) -> TickRateModulation,
    ) -> TickBatchStats {
        let mut due = std::mem::take(&mut self.due_scratch);
        self.drain_due(now, &mut due);

        let due_count = due.len();
        let mut slept_count = 0usize;
        for item in &due {
            let modulation = f(item.node, item.ticks_since_last);
            if self.report_modulation(item.node, now, modulation) {
                slept_count += 1;
            }
        }

        self.due_scratch = due;
        TickBatchStats {
            due_count,
            slept_count,
            active_scheduled: self.active_scheduled_count,
        }
    }

    /// Executes an externally accelerated tick guarded by `mk_acl::tick_guard`.
    pub fn dispatch_accelerated<T: Acceleratable>(
        &self,
        dispatcher: &mut TickGuardDispatcher,
        target: &mut T,
        requested_multiplier: u32,
    ) -> u32 {
        dispatcher.dispatch(target, requested_multiplier)
    }
}
