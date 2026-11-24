//! AE2 milli-AE (`u128`) power ledger, `mk_acl` unit conversions, Quartz Fiber power groups,
//! and power block state machines (`energy_grid.rs`).
//!
//! Precision rule: `1 AE = 1_000 mAE`, standard `1 AE = 2 FE`, `1 EU = 4 FE = 2 AE`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::acl::resource::{EnergyUnit, EuVoltageTier, Quantity, VoltageExplosionRisk};
use super::acl::tick_guard::{Acceleratable, TickPolicy};
use super::contracts::{Actionable, PowerConfig};
use super::grid_graph::GridNodeId;

pub const MAE_PER_AE: u128 = 1_000;

/// Converts Forge Energy (`FE`) to milli-AE (`mAE`) using `config/ae2-server.toml` ratios.
pub fn fe_to_mae(fe: u128, cfg: &PowerConfig) -> u128 {
    let num = (cfg.ae_per_fe_numerator as u128).max(1);
    let den = (cfg.ae_per_fe_denominator as u128).max(1);
    fe.saturating_mul(MAE_PER_AE).saturating_mul(num) / den
}

/// Converts milli-AE (`mAE`) to Forge Energy (`FE`) using `config/ae2-server.toml` ratios.
pub fn mae_to_fe(mae: u128, cfg: &PowerConfig) -> u128 {
    let num = (cfg.ae_per_fe_numerator as u128).max(1);
    let den = (cfg.ae_per_fe_denominator as u128).max(1);
    mae.saturating_mul(den) / MAE_PER_AE.saturating_mul(num)
}

/// Converts an `mk_acl::resource` energy packet into `mAE`, enforcing IC2/EU overvoltage protection.
pub fn acl_energy_to_mae(
    amount: Quantity,
    unit: EnergyUnit,
    max_eu_tier: EuVoltageTier,
    cfg: &PowerConfig,
) -> Result<u128, VoltageExplosionRisk> {
    if matches!(unit, EnergyUnit::Eu { .. }) {
        EnergyUnit::check_eu_voltage(amount.0, max_eu_tier)?;
    }
    let fe = EnergyUnit::convert(amount, unit, EnergyUnit::Fe).0;
    Ok(fe_to_mae(fe, cfg))
}

/// Capacity & transfer tiers of AE2 Energy Cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnergyCellTier {
    Standard,
    Dense,
    Creative,
}

impl EnergyCellTier {
    pub const fn capacity_mae(self) -> u128 {
        match self {
            Self::Standard => 200_000 * MAE_PER_AE,
            Self::Dense => 1_600_000 * MAE_PER_AE,
            Self::Creative => u128::MAX,
        }
    }

    pub const fn default_max_io_mae(self) -> u128 {
        match self {
            Self::Standard => 1_600 * MAE_PER_AE,
            Self::Dense => 12_800 * MAE_PER_AE,
            Self::Creative => u128::MAX,
        }
    }
}

/// Stored energy and state of a placed Energy Cell (`standard`, `dense`, or `creative`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnergyCellState {
    pub tier: EnergyCellTier,
    pub stored_mae: u128,
    pub max_io_mae: u128,
}

impl EnergyCellState {
    pub const fn new(tier: EnergyCellTier) -> Self {
        let stored_mae = match tier {
            EnergyCellTier::Creative => u128::MAX,
            _ => 0,
        };
        Self {
            tier,
            stored_mae,
            max_io_mae: tier.default_max_io_mae(),
        }
    }

    pub const fn standard() -> Self {
        Self::new(EnergyCellTier::Standard)
    }

    pub const fn dense() -> Self {
        Self::new(EnergyCellTier::Dense)
    }

    pub const fn creative() -> Self {
        Self::new(EnergyCellTier::Creative)
    }

    pub const fn capacity_mae(&self) -> u128 {
        self.tier.capacity_mae()
    }

    /// Quantized blockstate fill level (`0..=4`) driving Energy Cell front texture variants.
    pub fn fill_level(&self) -> u8 {
        if self.tier == EnergyCellTier::Creative {
            return 4;
        }
        let cap = self.capacity_mae();
        if self.stored_mae == 0 || cap == 0 {
            return 0;
        }
        let pct = self.stored_mae.saturating_mul(100) / cap;
        if pct >= 99 {
            4
        } else if pct >= 75 {
            3
        } else if pct >= 50 {
            2
        } else if pct >= 25 {
            1
        } else {
            0
        }
    }

    /// Injects up to `amount_mae` into this cell; returns unaccepted overflow (`0` if all stored).
    pub fn inject(&mut self, amount_mae: u128, mode: Actionable) -> u128 {
        if self.tier == EnergyCellTier::Creative {
            return amount_mae;
        }
        let free = self.capacity_mae().saturating_sub(self.stored_mae);
        let accepted = amount_mae.min(free);
        if mode == Actionable::Modulate {
            self.stored_mae = self.stored_mae.saturating_add(accepted);
        }
        amount_mae - accepted
    }

    /// Extracts up to `amount_mae` from this cell; returns extracted `mAE`.
    pub fn extract(&mut self, amount_mae: u128, mode: Actionable) -> u128 {
        if self.tier == EnergyCellTier::Creative {
            return amount_mae;
        }
        let extracted = amount_mae.min(self.stored_mae);
        if mode == Actionable::Modulate {
            self.stored_mae -= extracted;
        }
        extracted
    }
}

/// External tech energy acceptor (`FE` / `EU` / `OP` / `J`) attached to an ME power group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnergyAcceptorState {
    pub max_eu_tier: EuVoltageTier,
    pub buffer_mae: u128,
    pub buffer_capacity_mae: u128,
}

impl Default for EnergyAcceptorState {
    fn default() -> Self {
        Self {
            max_eu_tier: EuVoltageTier::Ev,
            buffer_mae: 0,
            buffer_capacity_mae: 1_000 * MAE_PER_AE,
        }
    }
}

impl EnergyAcceptorState {
    pub fn new(max_eu_tier: EuVoltageTier) -> Self {
        Self {
            max_eu_tier,
            ..Self::default()
        }
    }

    /// Converts and buffers external energy into the acceptor, returning accepted `mAE`.
    pub fn accept_external(
        &mut self,
        amount: Quantity,
        unit: EnergyUnit,
        cfg: &PowerConfig,
        mode: Actionable,
    ) -> Result<u128, VoltageExplosionRisk> {
        let incoming_mae = acl_energy_to_mae(amount, unit, self.max_eu_tier, cfg)?;
        let free = self.buffer_capacity_mae.saturating_sub(self.buffer_mae);
        let accepted = incoming_mae.min(free);
        if mode == Actionable::Modulate {
            self.buffer_mae = self.buffer_mae.saturating_add(accepted);
        }
        Ok(accepted)
    }

    pub fn drain_buffer(&mut self, max_mae: u128) -> u128 {
        let taken = max_mae.min(self.buffer_mae);
        self.buffer_mae -= taken;
        taken
    }
}

/// Passive Crystal Resonance Generator (`20 AE/t`, maximum 1 active per connected power group).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrystalResonanceGeneratorState {
    pub suppressed_duplicate: bool,
}

impl CrystalResonanceGeneratorState {
    pub const OUTPUT_MAE_PER_TICK: u128 = 20 * MAE_PER_AE;
}

/// Solid-fuel Vibration Chamber (`VirtualScale` acceleratable up to `256x`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VibrationChamberState {
    pub fuel_burn_remaining: u32,
    pub fuel_burn_total: u32,
    /// Dynamic throttle speed `25..=200` (scales output and fuel consumption proportionally).
    pub speed: u32,
    /// Installed Energy Cards (`0..=3`) boosting fuel-to-AE yield (`+50%` each).
    pub energy_cards: u8,
    /// Installed Acceleration Cards (`0..=3`) speeding burn & generation (`+50%` each).
    #[serde(default)]
    pub acceleration_cards: u8,
    #[serde(default)]
    burn_accum: u32,
    pub internal_buffer_mae: u128,
    pub max_buffer_mae: u128,
}

impl Default for VibrationChamberState {
    fn default() -> Self {
        Self {
            fuel_burn_remaining: 0,
            fuel_burn_total: 0,
            speed: 200,
            energy_cards: 0,
            acceleration_cards: 0,
            burn_accum: 0,
            internal_buffer_mae: 0,
            max_buffer_mae: 40_000 * MAE_PER_AE,
        }
    }
}

impl VibrationChamberState {
    pub const BASE_MAX_MAE_PER_TICK: u128 = 40 * MAE_PER_AE;

    pub fn insert_fuel(&mut self, burn_ticks: u32) -> bool {
        if self.fuel_burn_remaining > 0 || burn_ticks == 0 {
            return false;
        }
        self.fuel_burn_remaining = burn_ticks;
        self.fuel_burn_total = burn_ticks;
        self.burn_accum = 0;
        true
    }

    pub fn current_generation_mae_per_tick(&self) -> u128 {
        if self.fuel_burn_remaining == 0 {
            return 0;
        }
        let clamped_speed = self.speed.clamp(25, 200) as u128;
        let base = (Self::BASE_MAX_MAE_PER_TICK * clamped_speed) / 200;
        let energy_bonus_num = 10 + (self.energy_cards.min(3) as u128) * 5;
        let accel_bonus_num = 10 + (self.acceleration_cards.min(3) as u128) * 5;
        (((base * energy_bonus_num) / 10) * accel_bonus_num) / 10
    }

    /// Throttles speed down (`25..=200`) when the power group is nearly full (`>= 75%`) and ramps up when low.
    pub fn throttle_for_grid_fill(&mut self, fill_ratio_pct: u8) {
        if fill_ratio_pct >= 90 || self.internal_buffer_mae >= self.max_buffer_mae {
            self.speed = self.speed.saturating_sub(20).max(25);
        } else if fill_ratio_pct >= 75 {
            self.speed = self.speed.saturating_sub(5).max(25);
        } else {
            self.speed = (self.speed + 10).min(200);
        }
    }
}

impl Acceleratable for VibrationChamberState {
    fn tick_policy(&self) -> TickPolicy {
        TickPolicy::VirtualScale { max_scale: 256 }
    }

    fn tick_with_scale(&mut self, dt_multiplier: u32) {
        if self.fuel_burn_remaining == 0 || dt_multiplier == 0 {
            return;
        }
        let gen_per_tick = self.current_generation_mae_per_tick();
        let clamped_speed = self.speed.clamp(25, 200);
        let burn_step = (clamped_speed * (10 + (self.acceleration_cards.min(3) as u32) * 5)) / 10;
        for _ in 0..dt_multiplier.max(1) {
            if self.fuel_burn_remaining == 0 {
                break;
            }
            let free = self.max_buffer_mae.saturating_sub(self.internal_buffer_mae);
            self.internal_buffer_mae = self.internal_buffer_mae.saturating_add(gen_per_tick.min(free));
            self.burn_accum = self.burn_accum.saturating_add(burn_step);
            let consume = (self.burn_accum / 200).min(self.fuel_burn_remaining);
            if consume > 0 {
                self.fuel_burn_remaining -= consume;
                self.burn_accum = self.burn_accum.saturating_sub(consume * 200);
            }
            if self.fuel_burn_remaining == 0 {
                self.fuel_burn_total = 0;
                self.burn_accum = 0;
                break;
            }
        }
    }
}

/// Per-tick telemetry returned by [`EnergyGrid::tick_power_group`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnergyTickReport {
    pub generated_mae: u128,
    pub drained_mae: u128,
    pub overflow_mae: u128,
    pub powered: bool,
    pub power_state_changed: bool,
    pub active_resonance_generators: u32,
    pub suppressed_resonance_generators: u32,
}

/// Shared energy storage & generation state across one connected power group (may span multiple
/// `GridId`s bridged by Quartz Fiber).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnergyGrid {
    pub cells: BTreeMap<GridNodeId, EnergyCellState>,
    pub acceptors: BTreeMap<GridNodeId, EnergyAcceptorState>,
    pub resonance_generators: BTreeMap<GridNodeId, CrystalResonanceGeneratorState>,
    pub vibration_chambers: BTreeMap<GridNodeId, VibrationChamberState>,
    pub internal_buffer_mae: u128,
    pub internal_capacity_mae: u128,
    #[serde(default)]
    pub controller_count: u32,
    inj_window: [u128; 20],
    ext_window: [u128; 20],
    window_cursor: usize,
    pub avg_injection_mae: u128,
    pub avg_extraction_mae: u128,
    pub powered: bool,
}

impl Default for EnergyGrid {
    fn default() -> Self {
        Self::new()
    }
}

impl EnergyGrid {
    pub const DEFAULT_INTERNAL_CAPACITY_MAE: u128 = 800 * MAE_PER_AE;

    pub fn new() -> Self {
        Self {
            cells: BTreeMap::new(),
            acceptors: BTreeMap::new(),
            resonance_generators: BTreeMap::new(),
            vibration_chambers: BTreeMap::new(),
            internal_buffer_mae: 0,
            internal_capacity_mae: Self::DEFAULT_INTERNAL_CAPACITY_MAE,
            controller_count: 0,
            inj_window: [0; 20],
            ext_window: [0; 20],
            window_cursor: 0,
            avg_injection_mae: 0,
            avg_extraction_mae: 0,
            powered: false,
        }
    }

    pub fn effective_internal_capacity_mae(&self) -> u128 {
        self.internal_capacity_mae
            .saturating_add((self.controller_count as u128).saturating_mul(8_000 * MAE_PER_AE))
    }

    pub fn has_creative_cell(&self) -> bool {
        self.cells
            .values()
            .any(|c| c.tier == EnergyCellTier::Creative)
    }

    pub fn total_stored_mae(&self) -> u128 {
        if self.has_creative_cell() {
            return u128::MAX;
        }
        let cells_sum = self
            .cells
            .values()
            .fold(0u128, |acc, c| acc.saturating_add(c.stored_mae));
        cells_sum.saturating_add(self.internal_buffer_mae)
    }

    pub fn total_capacity_mae(&self) -> u128 {
        if self.has_creative_cell() {
            return u128::MAX;
        }
        let cells_cap = self
            .cells
            .values()
            .fold(0u128, |acc, c| acc.saturating_add(c.capacity_mae()));
        cells_cap.saturating_add(self.effective_internal_capacity_mae())
    }

    /// Injects up to `amount_mae` into cells then internal capacitor; returns unaccepted overflow.
    pub fn inject_power(&mut self, amount_mae: u128, mode: Actionable) -> u128 {
        let mut remaining = amount_mae;
        let internal_cap = self.effective_internal_capacity_mae();
        match mode {
            Actionable::Simulate => {
                for cell in self.cells.values() {
                    if cell.tier == EnergyCellTier::Creative {
                        continue;
                    }
                    let free = cell.capacity_mae().saturating_sub(cell.stored_mae);
                    remaining = remaining.saturating_sub(free.min(remaining));
                    if remaining == 0 {
                        return 0;
                    }
                }
                let internal_free = internal_cap.saturating_sub(self.internal_buffer_mae);
                remaining.saturating_sub(internal_free.min(remaining))
            }
            Actionable::Modulate => {
                for cell in self.cells.values_mut() {
                    if remaining == 0 {
                        return 0;
                    }
                    remaining = cell.inject(remaining, Actionable::Modulate);
                }
                if remaining > 0 {
                    let internal_free = internal_cap.saturating_sub(self.internal_buffer_mae);
                    let taken = remaining.min(internal_free);
                    self.internal_buffer_mae = self.internal_buffer_mae.saturating_add(taken);
                    remaining -= taken;
                }
                remaining
            }
        }
    }

    /// Extracts up to `amount_mae` from the power group; returns extracted `mAE`.
    pub fn extract_power(&mut self, amount_mae: u128, mode: Actionable) -> u128 {
        if amount_mae == 0 || self.has_creative_cell() {
            return amount_mae;
        }
        let mut need = amount_mae;
        match mode {
            Actionable::Simulate => {
                let mut available = 0u128;
                let from_internal = self.internal_buffer_mae.min(need);
                available += from_internal;
                need -= from_internal;
                for cell in self.cells.values() {
                    if need == 0 {
                        break;
                    }
                    let take = cell.stored_mae.min(need);
                    available += take;
                    need -= take;
                }
                available
            }
            Actionable::Modulate => {
                let mut extracted = 0u128;
                let from_internal = self.internal_buffer_mae.min(need);
                self.internal_buffer_mae -= from_internal;
                extracted += from_internal;
                need -= from_internal;
                for cell in self.cells.values_mut() {
                    if need == 0 {
                        break;
                    }
                    let take = cell.extract(need, Actionable::Modulate);
                    extracted += take;
                    need -= take;
                }
                extracted
            }
        }
    }

    /// Advances generation, CRG anti-stacking, acceptor/vibration draining, and idle consumption
    /// for one tick across this entire power group.
    pub fn tick_power_group(&mut self, idle_drain_mae: u128, cfg: &PowerConfig) -> EnergyTickReport {
        let mut generated_mae = 0u128;
        let mut active_crgs = 0u32;
        let mut suppressed_crgs = 0u32;

        for (idx, crg) in self.resonance_generators.values_mut().enumerate() {
            if idx == 0 {
                crg.suppressed_duplicate = false;
                active_crgs += 1;
                generated_mae =
                    generated_mae.saturating_add(CrystalResonanceGeneratorState::OUTPUT_MAE_PER_TICK);
            } else {
                crg.suppressed_duplicate = true;
                suppressed_crgs += 1;
            }
        }

        for acc in self.acceptors.values_mut() {
            let drained = acc.drain_buffer(acc.buffer_mae);
            generated_mae = generated_mae.saturating_add(drained);
        }

        let fill_ratio_pct = self.fill_ratio_percent();
        for vc in self.vibration_chambers.values_mut() {
            vc.tick_with_scale(1);
            let drained = vc.internal_buffer_mae;
            vc.internal_buffer_mae = 0;
            generated_mae = generated_mae.saturating_add(drained);
            vc.throttle_for_grid_fill(fill_ratio_pct);
        }

        let overflow_mae = self.inject_power(generated_mae, Actionable::Modulate);
        let actually_injected = generated_mae.saturating_sub(overflow_mae);

        let mult = cfg.power_usage_multiplier.max(0.0);
        let scaled_drain = ((idle_drain_mae as f64) * mult).round() as u128;
        let drained_mae = self.extract_power(scaled_drain, Actionable::Modulate);

        let cursor = self.window_cursor % 20;
        self.inj_window[cursor] = actually_injected;
        self.ext_window[cursor] = drained_mae;
        self.window_cursor = self.window_cursor.wrapping_add(1);

        let inj_sum: u128 = self.inj_window.iter().copied().sum();
        let ext_sum: u128 = self.ext_window.iter().copied().sum();
        self.avg_injection_mae = inj_sum / 20;
        self.avg_extraction_mae = ext_sum / 20;

        let new_powered = self.has_creative_cell()
            || (scaled_drain > 0 && drained_mae == scaled_drain)
            || (scaled_drain == 0 && (self.total_stored_mae() > 0 || generated_mae > 0));
        let power_state_changed = new_powered != self.powered;
        self.powered = new_powered;

        EnergyTickReport {
            generated_mae,
            drained_mae,
            overflow_mae,
            powered: self.powered,
            power_state_changed,
            active_resonance_generators: active_crgs,
            suppressed_resonance_generators: suppressed_crgs,
        }
    }

    fn fill_ratio_percent(&self) -> u8 {
        if self.has_creative_cell() {
            return 100;
        }
        let cap = self.total_capacity_mae();
        if cap == 0 {
            return 0;
        }
        ((self.total_stored_mae().saturating_mul(100)) / cap).min(100) as u8
    }
}

impl Acceleratable for EnergyGrid {
    fn tick_policy(&self) -> TickPolicy {
        TickPolicy::Immune
    }

    fn tick_with_scale(&mut self, _dt_multiplier: u32) {
        // Strictly immune to external time-dilation blocks.
    }
}
