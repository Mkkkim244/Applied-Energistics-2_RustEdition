//! Wireless Access Point, Wireless Terminal (+ Crafting Terminal & `mk_acl` Curio accessory
//! slot equip), Entropy Manipulator, Matter Cannon, Color Applicator, Charged Staff,
//! Quartz Wrench, and Quartz Cutting Knife (`tools_wireless.rs`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::acl::accessories::{AccessoryInventory, AccessorySlotKind, SoulboundContract};
use super::acl::engine::{
    BlockPos, BlockStateSnapshot, DimensionId, Identifier, ItemStack, PlayerId, Vec3,
};
use super::contracts::{AEColor, Ae2Effect, Facing, PowerConfig};
use super::energy_grid::MAE_PER_AE;
use super::grid_graph::{GridId, GridNodeId};
use super::machines_world::{Ae2RecipeRegistry, EntropyMode};
use super::storage_cells::UpgradeCard;

/// ME Wireless Access Point mounted on a GridNode (`0..=64` Wireless Booster Cards).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WirelessAccessPointState {
    pub node_id: GridNodeId,
    pub grid_id: GridId,
    pub dim: DimensionId,
    pub pos: BlockPos,
    pub booster_cards: u8,
}

impl WirelessAccessPointState {
    pub const MAX_BOOSTERS: u8 = 64;

    pub fn new(node_id: GridNodeId, grid_id: GridId, dim: DimensionId, pos: BlockPos) -> Self {
        Self {
            node_id,
            grid_id,
            dim,
            pos,
            booster_cards: 0,
        }
    }

    pub fn clamped_boosters(&self) -> u8 {
        self.booster_cards.min(Self::MAX_BOOSTERS)
    }

    /// Monotonic range in blocks (`16 + 8 * boosters` -> `16..=528` blocks).
    pub fn range_blocks(&self) -> f64 {
        16.0 + 8.0 * (self.clamped_boosters() as f64)
    }

    /// Idle power drain in milli-AE per tick (`8 AE/t + boosters^2 AE/t`).
    pub fn idle_power_mae_per_tick(&self, cfg: &PowerConfig) -> u128 {
        let b = self.clamped_boosters() as u128;
        let base = (8 + b * b) * MAE_PER_AE;
        ((base as f64) * cfg.power_usage_multiplier.max(0.0)).round() as u128
    }

    /// Returns `Some(distance_blocks)` when `player_pos` in `player_dim` is within active range.
    pub fn distance_if_in_range(
        &self,
        player_dim: &DimensionId,
        player_pos: Vec3,
    ) -> Option<f64> {
        if player_dim != &self.dim {
            return None;
        }
        let dist = player_pos.sub(self.pos.center()).length();
        if dist <= self.range_blocks() {
            Some(dist)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WirelessTerminalKind {
    WirelessTerminal,
    WirelessCraftingTerminal,
}

impl WirelessTerminalKind {
    pub const fn item_id(self) -> &'static str {
        match self {
            Self::WirelessTerminal => "ae2:wireless_terminal",
            Self::WirelessCraftingTerminal => "ae2:wireless_crafting_terminal",
        }
    }

    pub const fn menu_id(self) -> &'static str {
        match self {
            Self::WirelessTerminal => "ae2:wireless_term",
            Self::WirelessCraftingTerminal => "ae2:wireless_crafting_term",
        }
    }
}

/// Handheld or Curio-equipped Wireless Terminal state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WirelessTerminalState {
    pub kind: WirelessTerminalKind,
    pub linked_grid: Option<GridId>,
    pub energy_mae: u128,
    pub base_capacity_mae: u128,
    pub upgrades: Vec<UpgradeCard>,
}

impl WirelessTerminalState {
    pub const DEFAULT_CAPACITY_MAE: u128 = 1_600_000 * MAE_PER_AE;
    pub const PER_ENERGY_CARD_BONUS_MAE: u128 = 800_000 * MAE_PER_AE;

    pub fn new(kind: WirelessTerminalKind) -> Self {
        Self {
            kind,
            linked_grid: None,
            energy_mae: Self::DEFAULT_CAPACITY_MAE,
            base_capacity_mae: Self::DEFAULT_CAPACITY_MAE,
            upgrades: Vec::new(),
        }
    }

    pub fn effective_capacity_mae(&self) -> u128 {
        let cards = self
            .upgrades
            .iter()
            .filter(|&&c| c == UpgradeCard::Energy)
            .count()
            .min(8) as u128;
        self.base_capacity_mae
            .saturating_add(cards * Self::PER_ENERGY_CARD_BONUS_MAE)
    }

    pub fn to_item_stack(&self) -> ItemStack {
        ItemStack::single(self.kind.item_id())
            .with_payload(
                "energy_mae",
                serde_json::json!(self.energy_mae.min(u64::MAX as u128) as u64),
            )
            .with_payload(
                "max_energy_mae",
                serde_json::json!(self.effective_capacity_mae().min(u64::MAX as u128) as u64),
            )
            .with_payload(
                "linked_grid",
                serde_json::json!(self.linked_grid.map(|g| g.0)),
            )
    }

    /// Equips this terminal directly into `mk_acl`'s canonical `AccessorySlotKind::Curio` slot
    /// so keybinds open it without consuming hotbar space.
    pub fn equip_into_acl_accessories(
        &self,
        inv: &mut AccessoryInventory,
        soulbound: Option<SoulboundContract>,
    ) -> Result<usize, String> {
        inv.equip(
            AccessorySlotKind::Curio,
            self.to_item_stack(),
            true,
            soulbound,
        )
    }

    /// Attempts to open remote ME terminal session against `wap`.
    pub fn try_open_remote(
        &mut self,
        wap: &WirelessAccessPointState,
        grid_powered: bool,
        player: PlayerId,
        player_dim: &DimensionId,
        player_pos: Vec3,
        power_cfg: &PowerConfig,
    ) -> Result<Ae2Effect, String> {
        let Some(linked) = self.linked_grid else {
            return Err("wireless terminal is not linked to an ME Security/Wireless point".into());
        };
        if linked != wap.grid_id {
            return Err("wireless access point belongs to a different linked ME network".into());
        }
        if !grid_powered {
            return Err("target ME network has insufficient power".into());
        }
        let Some(dist) = wap.distance_if_in_range(player_dim, player_pos) else {
            return Err("out of range of connected Wireless Access Point".into());
        };
        let mult = power_cfg.power_usage_multiplier.max(0.0);
        let cost_ae = 8.0 + 0.05 * dist * dist;
        let cost_mae = ((cost_ae * (MAE_PER_AE as f64)) * mult).round() as u128;
        if self.energy_mae < cost_mae {
            return Err("wireless terminal battery depleted".into());
        }
        self.energy_mae -= cost_mae;

        Ok(Ae2Effect::PushTerminalDelta {
            player,
            menu_id: Identifier::unchecked(self.kind.menu_id()),
            payload_json: serde_json::json!({
                "grid_id": linked.0,
                "distance": dist,
                "crafting_grid": self.kind == WirelessTerminalKind::WirelessCraftingTerminal,
            })
            .to_string(),
        })
    }
}

/// Thermal Entropy Manipulator (smelt/freeze in-world blocks or harvest smelted drops).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntropyManipulatorState {
    pub mode: EntropyMode,
    pub energy_mae: u128,
    pub max_energy_mae: u128,
}

impl Default for EntropyManipulatorState {
    fn default() -> Self {
        Self {
            mode: EntropyMode::Heat,
            energy_mae: 200_000 * MAE_PER_AE,
            max_energy_mae: 200_000 * MAE_PER_AE,
        }
    }
}

impl EntropyManipulatorState {
    pub const USE_COST_MAE: u128 = 1_600 * MAE_PER_AE;

    pub fn apply_on_block(
        &mut self,
        dim: &DimensionId,
        pos: BlockPos,
        block_id: &Identifier,
        recipes: &Ae2RecipeRegistry,
        power_cfg: &PowerConfig,
    ) -> Result<Vec<Ae2Effect>, String> {
        let recipe = recipes
            .match_entropy(self.mode, block_id)
            .ok_or_else(|| format!("no {:?} entropy reaction for `{block_id}`", self.mode))?;
        let cost = ((Self::USE_COST_MAE as f64) * power_cfg.power_usage_multiplier.max(0.0))
            .round() as u128;
        if self.energy_mae < cost {
            return Err("Entropy Manipulator out of power".into());
        }
        self.energy_mae -= cost;

        let mut effects = Vec::new();
        let next_block = recipe
            .output_block
            .as_ref()
            .map(|id| BlockStateSnapshot::simple(id.as_str()))
            .unwrap_or_else(BlockStateSnapshot::air);
        effects.push(Ae2Effect::SetBlock {
            dim: dim.clone(),
            pos,
            state: next_block,
        });
        for (drop_id, cnt) in &recipe.drops {
            effects.push(Ae2Effect::SpawnItem {
                dim: dim.clone(),
                pos: pos.center(),
                stack: ItemStack::new(drop_id.clone(), *cnt),
            });
        }
        effects.push(Ae2Effect::PlaySound {
            dim: dim.clone(),
            pos: pos.center(),
            sound_id: Identifier::unchecked("minecraft:item.firecharge.use"),
            volume: 0.7,
            pitch: 1.1,
        });
        Ok(effects)
    }
}

/// Ballistic shot emitted by [`MatterCannonState::fire`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatterCannonShot {
    pub origin: Vec3,
    pub direction: Vec3,
    pub ammo_id: Identifier,
    pub weight: f64,
    pub damage: f64,
    pub paint_color: Option<AEColor>,
}

/// AE2 Matter Cannon firing weighted ammunition or Paint Balls.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatterCannonState {
    pub energy_mae: u128,
    pub max_energy_mae: u128,
    pub ammo: BTreeMap<Identifier, u32>,
}

impl Default for MatterCannonState {
    fn default() -> Self {
        Self {
            energy_mae: 200_000 * MAE_PER_AE,
            max_energy_mae: 200_000 * MAE_PER_AE,
            ammo: BTreeMap::new(),
        }
    }
}

impl MatterCannonState {
    pub fn load_ammo(&mut self, item_id: Identifier, count: u32) {
        if count > 0 {
            *self.ammo.entry(item_id).or_insert(0) += count;
        }
    }

    pub fn fire(
        &mut self,
        origin: Vec3,
        direction: Vec3,
        recipes: &Ae2RecipeRegistry,
        paint_color: Option<AEColor>,
        power_cfg: &PowerConfig,
    ) -> Result<MatterCannonShot, String> {
        let Some((ammo_id, count)) = self.ammo.iter().find(|&(_, &c)| c > 0) else {
            return Err("Matter Cannon has no ammunition loaded".into());
        };
        let ammo_id = ammo_id.clone();
        let _ = count;
        let profile = recipes.matter_ammo.get(&ammo_id);
        let weight = profile.map_or(32.0, |p| p.weight);
        let damage = profile.map_or(2.0, |p| p.base_damage) + (weight / 50.0);

        let energy_cost =
            ((weight * 32.0 * (MAE_PER_AE as f64)) * power_cfg.power_usage_multiplier.max(0.0))
                .round() as u128;
        if self.energy_mae < energy_cost {
            return Err("Matter Cannon out of power".into());
        }
        self.energy_mae -= energy_cost;

        if let Some(c) = self.ammo.get_mut(&ammo_id) {
            *c -= 1;
            if *c == 0 {
                self.ammo.remove(&ammo_id);
            }
        }

        Ok(MatterCannonShot {
            origin,
            direction: direction.normalize(),
            ammo_id,
            weight,
            damage,
            paint_color,
        })
    }
}

/// 17-color Cable/Machine painter (`16` dyes + `Snowball` cleanse back to `Fluix`/`Transparent`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorApplicatorState {
    pub energy_mae: u128,
    pub max_energy_mae: u128,
    pub selected_color: AEColor,
    pub paint_charges: BTreeMap<AEColor, u32>,
    pub snowball_charges: u32,
    pub snowball_mode: bool,
}

impl Default for ColorApplicatorState {
    fn default() -> Self {
        Self {
            energy_mae: 200_000 * MAE_PER_AE,
            max_energy_mae: 200_000 * MAE_PER_AE,
            selected_color: AEColor::Transparent,
            paint_charges: BTreeMap::new(),
            snowball_charges: 0,
            snowball_mode: false,
        }
    }
}

impl ColorApplicatorState {
    pub const PAINT_COST_MAE: u128 = 100 * MAE_PER_AE;

    pub fn load_dye(&mut self, color: AEColor, count: u32) {
        if color == AEColor::Transparent {
            self.snowball_charges += count;
        } else {
            *self.paint_charges.entry(color).or_insert(0) += count;
        }
    }

    pub fn apply_paint(&mut self, power_cfg: &PowerConfig) -> Result<AEColor, String> {
        let cost = ((Self::PAINT_COST_MAE as f64) * power_cfg.power_usage_multiplier.max(0.0))
            .round() as u128;
        if self.energy_mae < cost {
            return Err("Color Applicator out of power".into());
        }

        if self.snowball_mode || self.selected_color == AEColor::Transparent {
            if self.snowball_charges == 0 {
                return Err("no snowballs loaded to clean paint".into());
            }
            self.snowball_charges -= 1;
            self.energy_mae -= cost;
            return Ok(AEColor::Transparent);
        }

        let charges = self.paint_charges.get_mut(&self.selected_color);
        match charges {
            Some(c) if *c > 0 => {
                *c -= 1;
                if *c == 0 {
                    self.paint_charges.remove(&self.selected_color);
                }
                self.energy_mae -= cost;
                Ok(self.selected_color)
            }
            _ => Err(format!(
                "no paint charges left for color `{}`",
                self.selected_color.slug()
            )),
        }
    }
}

/// Handheld Charged Staff delivering shock damage at `300 AE/hit`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChargedStaffState {
    pub energy_mae: u128,
    pub max_energy_mae: u128,
}

impl Default for ChargedStaffState {
    fn default() -> Self {
        Self {
            energy_mae: 8_000 * MAE_PER_AE,
            max_energy_mae: 8_000 * MAE_PER_AE,
        }
    }
}

impl ChargedStaffState {
    pub const STRIKE_COST_MAE: u128 = 300 * MAE_PER_AE;
    pub const STRIKE_DAMAGE: f64 = 6.0;

    pub fn strike(&mut self, power_cfg: &PowerConfig) -> Result<f64, String> {
        let cost = ((Self::STRIKE_COST_MAE as f64) * power_cfg.power_usage_multiplier.max(0.0))
            .round() as u128;
        if self.energy_mae < cost {
            return Err("Charged Staff battery empty".into());
        }
        self.energy_mae -= cost;
        Ok(Self::STRIKE_DAMAGE)
    }
}

/// Quartz Wrench interaction (`Rotate` on normal right-click, `DisassembleWithShift` on sneak click).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuartzWrenchAction {
    Rotate(Facing),
    DisassembleWithShift,
}

/// Executes Quartz Wrench shift-dismantle, returning clean drops + block-clear effect.
pub fn dismantle_ae2_block(
    dim: &DimensionId,
    pos: BlockPos,
    block_id: Identifier,
    preserved_payload: Option<serde_json::Value>,
) -> (ItemStack, Vec<Ae2Effect>) {
    let mut stack = ItemStack::new(block_id, 1);
    if let Some(nbt) = preserved_payload {
        stack = stack.with_payload("block_entity", nbt);
    }
    let effects = vec![
        Ae2Effect::SetBlock {
            dim: dim.clone(),
            pos,
            state: BlockStateSnapshot::air(),
        },
        Ae2Effect::SpawnItem {
            dim: dim.clone(),
            pos: pos.center(),
            stack: stack.clone(),
        },
    ];
    (stack, effects)
}

/// Quartz Cutting Knife used to carve custom `Name Press` templates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuartzCuttingKnifeState {
    pub durability: u32,
    pub max_durability: u32,
}

impl Default for QuartzCuttingKnifeState {
    fn default() -> Self {
        Self {
            durability: 50,
            max_durability: 50,
        }
    }
}

impl QuartzCuttingKnifeState {
    pub fn inscribe_name_press(&mut self, label: &str) -> Result<ItemStack, String> {
        let trimmed = label.trim();
        if trimmed.is_empty() {
            return Err("Name Press label cannot be empty".into());
        }
        if self.durability == 0 {
            return Err("Quartz Cutting Knife is broken".into());
        }
        self.durability -= 1;
        Ok(ItemStack::single("ae2:name_press")
            .with_payload("inscribe_name", serde_json::json!(trimmed)))
    }
}
