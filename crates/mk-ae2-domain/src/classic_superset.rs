//! Classic `rv6-1.12` superset features (`classic_superset.rs`):
//! 1. Pure Crystal Seeds growing submerged in water (+ Growth Accelerator support),
//!    controlled by `config/ae2-server.toml -> world.crystals.crystal_growth_mode`.
//! 2. Quartz Grindstone + Wooden Crank (`8 turns/op`, ore doubling, safe hot-disable).
//! 3. Security Station + Biometric Cards (`Inject/Extract/Craft/Build/Security`, hot-toggle).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use super::acl::engine::{Identifier, ItemStack, PlayerId};
use super::contracts::{
    ClassicSupersetConfig, CrystalGrowthMode, DeterministicRng, WorldConfig,
};

/// 3 classic `rv6` Pure Crystal Seed lineages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrystalSeedKind {
    PureCertus,
    PureNetherQuartz,
    PureFluix,
}

impl CrystalSeedKind {
    pub const fn finished_item_id(self) -> &'static str {
        match self {
            Self::PureCertus => "ae2:certus_quartz_crystal",
            Self::PureNetherQuartz => "minecraft:quartz",
            Self::PureFluix => "ae2:fluix_crystal",
        }
    }
}

/// Submerged Pure Crystal Seed item entity state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrystalSeedEntityState {
    pub kind: CrystalSeedKind,
    pub progress_percent: u16,
    /// Count of adjacent powered Crystal Growth Accelerators (`0..=6`).
    pub accelerated_adjacent: u8,
}

impl CrystalSeedEntityState {
    pub const fn new(kind: CrystalSeedKind) -> Self {
        Self {
            kind,
            progress_percent: 0,
            accelerated_adjacent: 0,
        }
    }

    /// Advances seed growth for one tick when submerged in water and permitted by `crystal_growth_mode`.
    /// Returns `Some(ItemStack)` when growth reaches `100%`.
    pub fn tick_submerged(&mut self, in_water: bool, world_cfg: &WorldConfig) -> Option<ItemStack> {
        if !in_water || world_cfg.crystals.crystal_growth_mode == CrystalGrowthMode::Budding {
            return None;
        }
        let step = 1u16 + (self.accelerated_adjacent.min(6) as u16) * 4;
        self.progress_percent = self.progress_percent.saturating_add(step).min(100);
        if self.progress_percent >= 100 {
            Some(ItemStack::new(
                Identifier::unchecked(self.kind.finished_item_id()),
                1,
            ))
        } else {
            None
        }
    }
}

/// Classic Quartz Grindstone ore-doubling recipe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrindstoneRecipe {
    pub input: Identifier,
    pub output: Identifier,
    pub output_count: u32,
    pub bonus_percent: u8,
}

impl GrindstoneRecipe {
    pub fn core_defaults() -> Vec<Self> {
        vec![
            Self {
                input: Identifier::unchecked("minecraft:iron_ore"),
                output: Identifier::unchecked("minecraft:raw_iron"),
                output_count: 2,
                bonus_percent: 0,
            },
            Self {
                input: Identifier::unchecked("minecraft:gold_ore"),
                output: Identifier::unchecked("minecraft:raw_gold"),
                output_count: 2,
                bonus_percent: 0,
            },
            Self {
                input: Identifier::unchecked("ae2:quartz_ore"),
                output: Identifier::unchecked("ae2:certus_quartz_dust"),
                output_count: 2,
                bonus_percent: 90,
            },
            Self {
                input: Identifier::unchecked("ae2:certus_quartz_crystal"),
                output: Identifier::unchecked("ae2:certus_quartz_dust"),
                output_count: 1,
                bonus_percent: 0,
            },
            Self {
                input: Identifier::unchecked("ae2:fluix_crystal"),
                output: Identifier::unchecked("ae2:fluix_dust"),
                output_count: 1,
                bonus_percent: 0,
            },
        ]
    }
}

/// Classic Quartz Grindstone state (`8` crank turns per operation; safe hot-disable).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GrindstoneState {
    pub input_slots: [Option<ItemStack>; 3],
    pub processing: Option<ItemStack>,
    pub output_slots: [Option<ItemStack>; 3],
    pub turns: u8,
}

impl GrindstoneState {
    pub const TURNS_PER_OPERATION: u8 = 8;

    /// Inserts input items when `enable_classic_grindstone` is true; refuses new input cleanly
    /// when disabled without discarding any stored stacks.
    pub fn insert_input(
        &mut self,
        stack: ItemStack,
        cfg: &ClassicSupersetConfig,
    ) -> Result<(), String> {
        if !cfg.enable_classic_grindstone {
            return Err("classic Quartz Grindstone is disabled in config/ae2-server.toml".into());
        }
        if stack.is_empty() {
            return Ok(());
        }
        for slot in &mut self.input_slots {
            if slot.is_none() {
                *slot = Some(stack);
                return Ok(());
            }
        }
        Err("Grindstone input slots are full".into())
    }

    /// Extracts every remaining item from input/processing/output slots (always allowed even if
    /// hot-disabled so zero player items are trapped).
    pub fn extract_all_contents(&mut self) -> Vec<ItemStack> {
        let mut out = Vec::new();
        for slot in &mut self.input_slots {
            if let Some(s) = slot.take() {
                out.push(s);
            }
        }
        if let Some(s) = self.processing.take() {
            out.push(s);
        }
        for slot in &mut self.output_slots {
            if let Some(s) = slot.take() {
                out.push(s);
            }
        }
        self.turns = 0;
        out
    }

    fn push_output(&mut self, mut produced: ItemStack) -> bool {
        for slot in &mut self.output_slots {
            if let Some(existing) = slot
                && existing.item_id == produced.item_id
                && existing.payload == produced.payload
                && existing.count + produced.count <= 64
            {
                existing.count += produced.count;
                return true;
            }
        }
        for slot in &mut self.output_slots {
            if slot.is_none() {
                *slot = Some(produced.clone());
                produced.count = 0;
                return true;
            }
        }
        false
    }

    /// Advances the attached Wooden Crank by 1 turn; returns `Ok(true)` when a grind completes.
    pub fn crank_turn(
        &mut self,
        recipes: &[GrindstoneRecipe],
        rng: &mut DeterministicRng,
        cfg: &ClassicSupersetConfig,
    ) -> Result<bool, String> {
        if !cfg.enable_classic_grindstone {
            return Err("classic Quartz Grindstone is disabled in config/ae2-server.toml".into());
        }

        if self.processing.is_none() {
            for slot in &mut self.input_slots {
                if let Some(stack) = slot.as_mut() {
                    let match_rec = recipes.iter().any(|r| r.input == stack.item_id);
                    if match_rec {
                        let mut one = stack.clone();
                        one.count = 1;
                        self.processing = Some(one);
                        if stack.count <= 1 {
                            *slot = None;
                        } else {
                            stack.count -= 1;
                        }
                        break;
                    }
                }
            }
        }

        let Some(active) = self.processing.as_ref() else {
            self.turns = 0;
            return Ok(false);
        };
        let Some(recipe) = recipes.iter().find(|r| r.input == active.item_id) else {
            return Ok(false);
        };

        self.turns = self.turns.saturating_add(1);
        if self.turns < Self::TURNS_PER_OPERATION {
            return Ok(false);
        }

        let mut qty = recipe.output_count;
        if recipe.bonus_percent > 0 && rng.gen_range(100) < recipe.bonus_percent as u64 {
            qty += 1;
        }
        let result = ItemStack::new(recipe.output.clone(), qty);
        if !self.push_output(result) {
            return Err("Grindstone output buffer is full".into());
        }
        self.processing = None;
        self.turns = 0;
        Ok(true)
    }
}

/// Permissions encoded onto classic AE2 Biometric Cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityPermission {
    Inject,
    Extract,
    Craft,
    Build,
    Security,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiometricCard {
    pub bound_player: Option<PlayerId>,
    pub permissions: BTreeSet<SecurityPermission>,
}

impl BiometricCard {
    pub fn for_player(player: PlayerId, permissions: impl IntoIterator<Item = SecurityPermission>) -> Self {
        Self {
            bound_player: Some(player),
            permissions: permissions.into_iter().collect(),
        }
    }
}

/// Classic `rv6-1.12` ME Security Terminal state (`enable_classic_security_station`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityStationState {
    pub owner: PlayerId,
    pub cards: Vec<BiometricCard>,
    /// Applied to players without an explicit bound Biometric Card when a blank card is inserted.
    pub default_blank_permissions: BTreeSet<SecurityPermission>,
}

impl SecurityStationState {
    pub fn new(owner: PlayerId) -> Self {
        Self {
            owner,
            cards: Vec::new(),
            default_blank_permissions: BTreeSet::new(),
        }
    }

    pub fn upsert_card(&mut self, card: BiometricCard) {
        if let Some(pid) = card.bound_player {
            self.cards.retain(|c| c.bound_player != Some(pid));
            self.cards.push(card);
        } else {
            self.default_blank_permissions = card.permissions;
        }
    }

    /// Checks whether `player` holds `required` permission on this ME network.
    /// When `enable_classic_security_station` is false, all permissions are immediately granted
    /// without clearing stored Biometric Cards.
    pub fn check_access(
        &self,
        player: PlayerId,
        required: SecurityPermission,
        cfg: &ClassicSupersetConfig,
    ) -> bool {
        if !cfg.enable_classic_security_station || player == self.owner {
            return true;
        }
        if let Some(card) = self.cards.iter().find(|c| c.bound_player == Some(player)) {
            return card.permissions.contains(&required);
        }
        self.default_blank_permissions.contains(&required)
    }
}
