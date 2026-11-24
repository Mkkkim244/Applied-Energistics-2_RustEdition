//! Inscriber, Charger, Budding Certus, Growth Accelerator, world fluid transforms,
//! Meteorite generation, Meteorite Compass, Tiny TNT, and Fluix Researcher trades
//! (`machines_world.rs`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::acl::engine::{BlockPos, BlockStateSnapshot, Identifier, ItemStack, WorldAccess};
use super::acl::materials::TagRegistry;
use super::acl::tick_guard::{Acceleratable, TickPolicy};
use super::contracts::{
    Actionable, Ae2Effect, DeterministicRng, Facing, PowerConfig,
};
use super::energy_grid::{EnergyGrid, MAE_PER_AE};
use super::storage_cells::UpgradeCard;

/// Processing modality of an Inscriber recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InscriberProcessMode {
    /// Preserves `top` and `bottom` items (typically presses) when crafting completes.
    Inscribe,
    /// Consumes `top`, `middle`, and `bottom` items when crafting completes.
    Press,
}

/// Recipe handled by an AE2 Inscriber (or compatible machine driver).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InscriberRecipe {
    pub id: Identifier,
    pub mode: InscriberProcessMode,
    pub top: Option<Identifier>,
    pub middle: Identifier,
    pub bottom: Option<Identifier>,
    pub output: Identifier,
    pub output_count: u32,
}

/// Recipe handled by the AE2 Charger (`result` can also represent charged crystal/item variants).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChargerRecipe {
    pub id: Identifier,
    pub ingredient: Identifier,
    pub result: Identifier,
    pub energy_cost_mae: u128,
}

/// In-world fluid/explosion transformation recipe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransformRecipe {
    pub id: Identifier,
    pub inputs: Vec<(Identifier, u32)>,
    pub output: Identifier,
    pub output_count: u32,
    pub requires_fluid: Option<Identifier>,
    pub requires_explosion: bool,
}

/// Direction of Entropy Manipulator block/item transformation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntropyMode {
    Heat,
    Cool,
}

/// Block reaction driven by the Entropy Manipulator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntropyRecipe {
    pub id: Identifier,
    pub mode: EntropyMode,
    pub input_block: Identifier,
    pub output_block: Option<Identifier>,
    pub drops: Vec<(Identifier, u32)>,
}

/// Ammunition ballistics profile for the Matter Cannon.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatterCannonAmmo {
    pub item_id: Identifier,
    pub weight: f64,
    pub base_damage: f64,
}

/// Registry of AE2 machine & world recipes supporting runtime `/reload` from both MC `26.3`
/// and `1.21.1` JSON recipe layouts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ae2RecipeRegistry {
    pub inscriber: Vec<InscriberRecipe>,
    pub charger: Vec<ChargerRecipe>,
    pub transform: Vec<TransformRecipe>,
    pub entropy: Vec<EntropyRecipe>,
    pub matter_ammo: BTreeMap<Identifier, MatterCannonAmmo>,
}

impl Ae2RecipeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Populates canonical AE2 core progression recipes.
    pub fn with_core_defaults() -> Self {
        let mut reg = Self::new();

        // Circuit presses (inscribe mode: top press is preserved)
        for (id, top, middle, out) in [
            (
                "ae2:inscriber/logic_processor_press",
                "ae2:logic_processor_press",
                "minecraft:gold_ingot",
                "ae2:printed_logic_processor",
            ),
            (
                "ae2:inscriber/calculation_processor_press",
                "ae2:calculation_processor_press",
                "ae2:certus_quartz_crystal",
                "ae2:printed_calculation_processor",
            ),
            (
                "ae2:inscriber/calculation_processor_press_pure",
                "ae2:calculation_processor_press",
                "ae2:pure_certus_quartz_crystal",
                "ae2:printed_calculation_processor",
            ),
            (
                "ae2:inscriber/engineering_processor_press",
                "ae2:engineering_processor_press",
                "minecraft:diamond",
                "ae2:printed_engineering_processor",
            ),
            (
                "ae2:inscriber/silicon_press",
                "ae2:silicon_press",
                "ae2:silicon",
                "ae2:printed_silicon",
            ),
        ] {
            reg.inscriber.push(InscriberRecipe {
                id: Identifier::unchecked(id),
                mode: InscriberProcessMode::Inscribe,
                top: Some(Identifier::unchecked(top)),
                middle: Identifier::unchecked(middle),
                bottom: None,
                output: Identifier::unchecked(out),
                output_count: 1,
            });
        }

        // Press duplication (top press preserved, iron block consumed)
        for press in [
            "ae2:logic_processor_press",
            "ae2:calculation_processor_press",
            "ae2:engineering_processor_press",
            "ae2:silicon_press",
        ] {
            let short = press.trim_start_matches("ae2:");
            reg.inscriber.push(InscriberRecipe {
                id: Identifier::unchecked(format!("ae2:inscriber/{short}_dup")),
                mode: InscriberProcessMode::Inscribe,
                top: Some(Identifier::unchecked(press)),
                middle: Identifier::unchecked("minecraft:iron_block"),
                bottom: None,
                output: Identifier::unchecked(press),
                output_count: 1,
            });
        }

        // Processor assembly (press mode: all 3 inputs consumed)
        for (id, printed, out) in [
            (
                "ae2:inscriber/logic_processor",
                "ae2:printed_logic_processor",
                "ae2:logic_processor",
            ),
            (
                "ae2:inscriber/calculation_processor",
                "ae2:printed_calculation_processor",
                "ae2:calculation_processor",
            ),
            (
                "ae2:inscriber/engineering_processor",
                "ae2:printed_engineering_processor",
                "ae2:engineering_processor",
            ),
        ] {
            reg.inscriber.push(InscriberRecipe {
                id: Identifier::unchecked(id),
                mode: InscriberProcessMode::Press,
                top: Some(Identifier::unchecked(printed)),
                middle: Identifier::unchecked("minecraft:redstone"),
                bottom: Some(Identifier::unchecked("ae2:printed_silicon")),
                output: Identifier::unchecked(out),
                output_count: 1,
            });
        }

        // Inscriber crushing (1 item -> 1 dust)
        for (id, inp, out) in [
            (
                "ae2:inscriber/certus_quartz_dust",
                "ae2:certus_quartz_crystal",
                "ae2:certus_quartz_dust",
            ),
            (
                "ae2:inscriber/pure_certus_quartz_dust",
                "ae2:pure_certus_quartz_crystal",
                "ae2:certus_quartz_dust",
            ),
            (
                "ae2:inscriber/charged_certus_quartz_dust",
                "ae2:charged_certus_quartz_crystal",
                "ae2:certus_quartz_dust",
            ),
            (
                "ae2:inscriber/fluix_dust",
                "ae2:fluix_crystal",
                "ae2:fluix_dust",
            ),
            (
                "ae2:inscriber/pure_fluix_dust",
                "ae2:pure_fluix_crystal",
                "ae2:fluix_dust",
            ),
            (
                "ae2:inscriber/sky_stone_dust",
                "ae2:sky_stone_block",
                "ae2:sky_dust",
            ),
            (
                "ae2:inscriber/ender_dust",
                "minecraft:ender_pearl",
                "ae2:ender_dust",
            ),
        ] {
            reg.inscriber.push(InscriberRecipe {
                id: Identifier::unchecked(id),
                mode: InscriberProcessMode::Inscribe,
                top: None,
                middle: Identifier::unchecked(inp),
                bottom: None,
                output: Identifier::unchecked(out),
                output_count: 1,
            });
        }

        // Charger defaults
        for (id, ing, res) in [
            (
                "ae2:charger/charged_certus_quartz_crystal",
                "ae2:certus_quartz_crystal",
                "ae2:charged_certus_quartz_crystal",
            ),
            (
                "ae2:charger/meteorite_compass",
                "minecraft:compass",
                "ae2:meteorite_compass",
            ),
            ("ae2:charger/guide", "minecraft:book", "ae2:guide"),
        ] {
            reg.charger.push(ChargerRecipe {
                id: Identifier::unchecked(id),
                ingredient: Identifier::unchecked(ing),
                result: Identifier::unchecked(res),
                energy_cost_mae: 1_600 * MAE_PER_AE,
            });
        }

        // In-world Fluix Crystal transform
        reg.transform.push(TransformRecipe {
            id: Identifier::unchecked("ae2:transform/fluix_crystals"),
            inputs: vec![
                (Identifier::unchecked("ae2:charged_certus_quartz_crystal"), 1),
                (Identifier::unchecked("minecraft:redstone"), 1),
                (Identifier::unchecked("minecraft:quartz"), 1),
            ],
            output: Identifier::unchecked("ae2:fluix_crystal"),
            output_count: 2,
            requires_fluid: Some(Identifier::unchecked("minecraft:water")),
            requires_explosion: false,
        });
        // Classic rv6 Crystal Seed -> Pure Crystal water growth transforms
        reg.transform.push(TransformRecipe {
            id: Identifier::unchecked("ae2:transform/pure_certus_quartz_crystal"),
            inputs: vec![(Identifier::unchecked("ae2:certus_crystal_seed"), 1)],
            output: Identifier::unchecked("ae2:pure_certus_quartz_crystal"),
            output_count: 1,
            requires_fluid: Some(Identifier::unchecked("minecraft:water")),
            requires_explosion: false,
        });
        reg.transform.push(TransformRecipe {
            id: Identifier::unchecked("ae2:transform/pure_nether_quartz_crystal"),
            inputs: vec![(Identifier::unchecked("ae2:nether_crystal_seed"), 1)],
            output: Identifier::unchecked("ae2:pure_nether_quartz_crystal"),
            output_count: 1,
            requires_fluid: Some(Identifier::unchecked("minecraft:water")),
            requires_explosion: false,
        });
        reg.transform.push(TransformRecipe {
            id: Identifier::unchecked("ae2:transform/pure_fluix_crystal"),
            inputs: vec![(Identifier::unchecked("ae2:fluix_crystal_seed"), 1)],
            output: Identifier::unchecked("ae2:pure_fluix_crystal"),
            output_count: 1,
            requires_fluid: Some(Identifier::unchecked("minecraft:water")),
            requires_explosion: false,
        });

        // Entropy Heat & Cool
        for (id, mode, inp, out, drops) in [
            (
                "ae2:entropy/heat_cobblestone",
                EntropyMode::Heat,
                "minecraft:cobblestone",
                Some("minecraft:stone"),
                Vec::<(&str, u32)>::new(),
            ),
            (
                "ae2:entropy/heat_sand",
                EntropyMode::Heat,
                "minecraft:sand",
                Some("minecraft:glass"),
                Vec::new(),
            ),
            (
                "ae2:entropy/heat_ice",
                EntropyMode::Heat,
                "minecraft:ice",
                Some("minecraft:water"),
                Vec::new(),
            ),
            (
                "ae2:entropy/cool_water",
                EntropyMode::Cool,
                "minecraft:water",
                Some("minecraft:ice"),
                Vec::new(),
            ),
            (
                "ae2:entropy/cool_lava",
                EntropyMode::Cool,
                "minecraft:lava",
                Some("minecraft:obsidian"),
                Vec::new(),
            ),
            (
                "ae2:entropy/cool_stone",
                EntropyMode::Cool,
                "minecraft:stone",
                Some("minecraft:cobblestone"),
                Vec::new(),
            ),
        ] {
            reg.entropy.push(EntropyRecipe {
                id: Identifier::unchecked(id),
                mode,
                input_block: Identifier::unchecked(inp),
                output_block: out.map(Identifier::unchecked),
                drops: drops
                    .into_iter()
                    .map(|(item, c)| (Identifier::unchecked(item), c))
                    .collect(),
            });
        }

        // Matter Cannon defaults
        for (item, weight, base_damage) in [
            ("ae2:matter_ball", 32.0, 2.0),
            ("minecraft:iron_nugget", 55.845, 5.0),
            ("minecraft:gold_nugget", 196.9665, 7.0),
            ("ae2:certus_quartz_crystal", 48.0, 3.0),
            ("ae2:fluix_crystal", 64.0, 4.0),
        ] {
            let item_id = Identifier::unchecked(item);
            reg.matter_ammo.insert(
                item_id.clone(),
                MatterCannonAmmo {
                    item_id,
                    weight,
                    base_damage,
                },
            );
        }

        reg
    }

    /// Loads or replaces a recipe by ID from either MC `26.3` (`id`/`ingredients`/`result`)
    /// or `1.21.1` (`item`/flat shapes) recipe JSON during `/reload`.
    pub fn load_recipe_json(&mut self, id_hint: &str, json_str: &str) -> Result<Identifier, String> {
        let val: serde_json::Value =
            serde_json::from_str(json_str).map_err(|e| format!("invalid recipe JSON: {e}"))?;
        let recipe_type = val
            .get("type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing `type` field in recipe JSON".to_string())?;
        let recipe_id = val
            .get("id")
            .and_then(|v| v.as_str())
            .map(Identifier::parse)
            .transpose()?
            .unwrap_or_else(|| Identifier::unchecked(id_hint));

        match recipe_type {
            "ae2:inscriber" => {
                let mode = match val.get("mode").and_then(|v| v.as_str()).unwrap_or("inscribe") {
                    "press" => InscriberProcessMode::Press,
                    "inscribe" => InscriberProcessMode::Inscribe,
                    other => return Err(format!("unknown inscriber mode `{other}`")),
                };
                let ing = val
                    .get("ingredients")
                    .ok_or_else(|| "missing `ingredients` in ae2:inscriber recipe".to_string())?;
                let middle = parse_ingredient_id(
                    ing.get("middle")
                        .ok_or_else(|| "missing `ingredients.middle`".to_string())?,
                )?;
                let top = ing.get("top").map(parse_ingredient_id).transpose()?;
                let bottom = ing.get("bottom").map(parse_ingredient_id).transpose()?;
                let (output, output_count) = parse_result_spec(
                    val.get("result")
                        .ok_or_else(|| "missing `result` in ae2:inscriber recipe".to_string())?,
                )?;

                self.inscriber.retain(|r| r.id != recipe_id);
                self.inscriber.push(InscriberRecipe {
                    id: recipe_id.clone(),
                    mode,
                    top,
                    middle,
                    bottom,
                    output,
                    output_count,
                });
                Ok(recipe_id)
            }
            "ae2:charger" => {
                let ing = val
                    .get("ingredient")
                    .ok_or_else(|| "missing `ingredient` in ae2:charger recipe".to_string())?;
                let ingredient = parse_ingredient_id(ing)?;
                let (result, _) = parse_result_spec(
                    val.get("result")
                        .ok_or_else(|| "missing `result` in ae2:charger recipe".to_string())?,
                )?;
                self.charger.retain(|r| r.id != recipe_id);
                self.charger.push(ChargerRecipe {
                    id: recipe_id.clone(),
                    ingredient,
                    result,
                    energy_cost_mae: 1_600 * MAE_PER_AE,
                });
                Ok(recipe_id)
            }
            "ae2:transform" => {
                let arr = val
                    .get("ingredients")
                    .and_then(|v| v.as_array())
                    .ok_or_else(|| "missing `ingredients` array in ae2:transform".to_string())?;
                let mut counts: BTreeMap<Identifier, u32> = BTreeMap::new();
                for entry in arr {
                    let id = parse_ingredient_id(entry)?;
                    let cnt = entry
                        .get("count")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1)
                        .max(1) as u32;
                    *counts.entry(id).or_insert(0) += cnt;
                }
                let (output, output_count) = parse_result_spec(
                    val.get("result")
                        .ok_or_else(|| "missing `result` in ae2:transform".to_string())?,
                )?;
                let mut requires_fluid = Some(Identifier::unchecked("minecraft:water"));
                let mut requires_explosion = false;
                if let Some(circ) = val.get("circumstance") {
                    match circ.get("type").and_then(|v| v.as_str()) {
                        Some("fluid") => {
                            let tag = circ
                                .get("tag")
                                .or_else(|| circ.get("fluid"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("minecraft:water");
                            requires_fluid = Some(Identifier::parse(tag)?);
                        }
                        Some("explosion") => {
                            requires_fluid = None;
                            requires_explosion = true;
                        }
                        _ => requires_fluid = None,
                    }
                }
                self.transform.retain(|r| r.id != recipe_id);
                self.transform.push(TransformRecipe {
                    id: recipe_id.clone(),
                    inputs: counts.into_iter().collect(),
                    output,
                    output_count,
                    requires_fluid,
                    requires_explosion,
                });
                Ok(recipe_id)
            }
            "ae2:entropy" => {
                let mode = match val.get("mode").and_then(|v| v.as_str()).unwrap_or("heat") {
                    "heat" => EntropyMode::Heat,
                    "cool" => EntropyMode::Cool,
                    other => return Err(format!("unknown entropy mode `{other}`")),
                };
                let input_id = val
                    .get("input")
                    .and_then(|inp| {
                        inp.get("block")
                            .or_else(|| inp.get("fluid"))
                            .and_then(|b| b.get("id").or(Some(b)))
                            .or(Some(inp))
                    })
                    .ok_or_else(|| "missing `input` in ae2:entropy".to_string())?;
                let input_block = parse_ingredient_id(input_id)?;
                let output_block = val
                    .get("output")
                    .and_then(|out| out.get("block").or_else(|| out.get("fluid")))
                    .and_then(|b| b.get("id").or(Some(b)))
                    .map(parse_ingredient_id)
                    .transpose()?;
                let drops = val
                    .get("output")
                    .and_then(|out| out.get("drops"))
                    .and_then(|d| d.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|item| parse_result_spec(item).ok())
                            .collect()
                    })
                    .unwrap_or_default();

                self.entropy.retain(|r| r.id != recipe_id);
                self.entropy.push(EntropyRecipe {
                    id: recipe_id.clone(),
                    mode,
                    input_block,
                    output_block,
                    drops,
                });
                Ok(recipe_id)
            }
            "ae2:matter_cannon" => {
                let ammo_val = val
                    .get("ammo")
                    .or_else(|| val.get("ingredient"))
                    .ok_or_else(|| "missing `ammo` in ae2:matter_cannon".to_string())?;
                let item_id = parse_ingredient_id(ammo_val)?;
                let weight = val
                    .get("weight")
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| "missing `weight` in ae2:matter_cannon".to_string())?;
                let base_damage = val
                    .get("base_damage")
                    .and_then(|v| v.as_f64())
                    .unwrap_or_else(|| (weight / 16.0).max(1.0));
                self.matter_ammo.insert(
                    item_id.clone(),
                    MatterCannonAmmo {
                        item_id,
                        weight,
                        base_damage,
                    },
                );
                Ok(recipe_id)
            }
            other => Err(format!("unsupported AE2 recipe type `{other}`")),
        }
    }

    pub fn match_inscriber(
        &self,
        top: Option<&Identifier>,
        middle: &Identifier,
        bottom: Option<&Identifier>,
    ) -> Option<&InscriberRecipe> {
        self.inscriber
            .iter()
            .find(|r| r.middle == *middle && r.top.as_ref() == top && r.bottom.as_ref() == bottom)
            .or_else(|| {
                self.inscriber.iter().find(|r| {
                    r.middle == *middle
                        && r.top.as_ref() == bottom
                        && r.bottom.as_ref() == top
                })
            })
    }

    pub fn match_charger(&self, ingredient: &Identifier) -> Option<&ChargerRecipe> {
        self.charger.iter().find(|r| &r.ingredient == ingredient)
    }

    pub fn match_entropy(
        &self,
        mode: EntropyMode,
        block_id: &Identifier,
    ) -> Option<&EntropyRecipe> {
        self.entropy
            .iter()
            .find(|r| r.mode == mode && &r.input_block == block_id)
    }
}

fn parse_ingredient_id(val: &serde_json::Value) -> Result<Identifier, String> {
    if let Some(s) = val.as_str() {
        return Identifier::parse(s.strip_prefix('#').unwrap_or(s));
    }
    if let Some(s) = val
        .get("id")
        .or_else(|| val.get("item"))
        .and_then(|v| v.as_str())
    {
        return Identifier::parse(s.strip_prefix('#').unwrap_or(s));
    }
    if let Some(s) = val.get("tag").and_then(|v| v.as_str()) {
        return Identifier::parse(s.strip_prefix('#').unwrap_or(s));
    }
    Err(format!("unsupported ingredient schema: {val}"))
}

fn parse_result_spec(val: &serde_json::Value) -> Result<(Identifier, u32), String> {
    if let Some(s) = val.as_str() {
        return Ok((Identifier::parse(s)?, 1));
    }
    let id = val
        .get("id")
        .or_else(|| val.get("item"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("missing `id`/`item` in recipe result: {val}"))?;
    let count = val
        .get("count")
        .and_then(|v| v.as_u64())
        .unwrap_or(1)
        .max(1) as u32;
    Ok((Identifier::parse(id)?, count))
}

/// AE2 Inscriber state machine (top/middle/bottom/output slots, Name Press support,
/// 5-side automation routing, and `VirtualScale { max_scale: 256 }`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InscriberState {
    pub top: Option<ItemStack>,
    pub middle: Option<ItemStack>,
    pub bottom: Option<ItemStack>,
    pub output: Option<ItemStack>,
    pub upgrades: Vec<UpgradeCard>,
    pub auto_export: bool,
    pub separate_sides: bool,
    pub progress: u32,
    pub max_progress: u32,
    pub internal_buffer_mae: u128,
    pub max_buffer_mae: u128,
}

impl Default for InscriberState {
    fn default() -> Self {
        Self {
            top: None,
            middle: None,
            bottom: None,
            output: None,
            upgrades: Vec::new(),
            auto_export: false,
            separate_sides: false,
            progress: 0,
            max_progress: 100,
            internal_buffer_mae: 0,
            max_buffer_mae: 1_600 * MAE_PER_AE,
        }
    }
}

impl InscriberState {
    pub const ENERGY_PER_WORK_UNIT_MAE: u128 = 10 * MAE_PER_AE;

    pub fn acceleration_cards(&self) -> u32 {
        self.upgrades
            .iter()
            .filter(|&&c| c == UpgradeCard::Acceleration)
            .count()
            .min(4) as u32
    }

    pub fn work_per_tick(&self) -> u32 {
        5 * (1 + self.acceleration_cards())
    }

    /// Inserts `stack` via directional automation (`Up -> top`, `Down -> bottom`, sides -> `middle`).
    pub fn insert_from_side(&mut self, face: Facing, mut stack: ItemStack) -> Option<ItemStack> {
        if stack.is_empty() {
            return None;
        }
        let target = match face {
            Facing::Up => &mut self.top,
            Facing::Down => &mut self.bottom,
            Facing::North | Facing::South | Facing::West | Facing::East => &mut self.middle,
        };
        let limit = if self.upgrades.contains(&UpgradeCard::Capacity) {
            64
        } else {
            1
        };
        match target {
            None => {
                let move_cnt = stack.count.min(limit);
                let mut placed = stack.clone();
                placed.count = move_cnt;
                *target = Some(placed);
                stack.count -= move_cnt;
                if stack.is_empty() { None } else { Some(stack) }
            }
            Some(existing) if existing.item_id == stack.item_id && existing.payload == stack.payload => {
                let space = limit.saturating_sub(existing.count);
                let move_cnt = stack.count.min(space);
                existing.count += move_cnt;
                stack.count -= move_cnt;
                if stack.is_empty() { None } else { Some(stack) }
            }
            Some(_) => Some(stack),
        }
    }

    /// Extracts completed output items from any horizontal side (or Bottom when `separate_sides` off).
    pub fn extract_output_from_side(&mut self, face: Facing, max_count: u32) -> Option<ItemStack> {
        if matches!(face, Facing::Up) {
            return None;
        }
        let out = self.output.as_mut()?;
        let take = max_count.min(out.count);
        if take == 0 {
            return None;
        }
        let mut extracted = out.clone();
        extracted.count = take;
        out.count -= take;
        if out.is_empty() {
            self.output = None;
        }
        Some(extracted)
    }

    /// Pulls power from an [`EnergyGrid`] into the inscriber internal capacitor.
    pub fn pull_grid_power(&mut self, grid: &mut EnergyGrid) -> u128 {
        let space = self.max_buffer_mae.saturating_sub(self.internal_buffer_mae);
        if space == 0 {
            return 0;
        }
        let taken = grid.extract_power(space, Actionable::Modulate);
        self.internal_buffer_mae += taken;
        taken
    }

    fn resolve_active_outcome(
        &self,
        recipes: &Ae2RecipeRegistry,
    ) -> Option<(InscriberProcessMode, ItemStack)> {
        let middle = self.middle.as_ref()?;
        let top_id = self.top.as_ref().map(|s| &s.item_id);
        let bottom_id = self.bottom.as_ref().map(|s| &s.item_id);

        // Name Press labeling (preserves top/bottom presses while inscribing custom display name)
        let name_press_id = Identifier::unchecked("ae2:name_press");
        let name_a = self
            .top
            .as_ref()
            .filter(|s| s.item_id == name_press_id)
            .and_then(|s| s.payload.get("inscribe_name").and_then(|v| v.as_str()));
        let name_b = self
            .bottom
            .as_ref()
            .filter(|s| s.item_id == name_press_id)
            .and_then(|s| s.payload.get("inscribe_name").and_then(|v| v.as_str()));
        if name_a.is_some() || name_b.is_some() {
            let combined = match (name_a, name_b) {
                (Some(a), Some(b)) => format!("{a} {b}"),
                (Some(a), None) => a.to_string(),
                (None, Some(b)) => b.to_string(),
                (None, None) => unreachable!(),
            };
            let mut labeled = middle.clone();
            labeled.count = 1;
            labeled = labeled.with_payload("custom_name", serde_json::Value::String(combined));
            return Some((InscriberProcessMode::Inscribe, labeled));
        }

        let recipe = recipes.match_inscriber(top_id, &middle.item_id, bottom_id)?;
        let out_stack = ItemStack::new(recipe.output.clone(), recipe.output_count);
        Some((recipe.mode, out_stack))
    }

    fn can_fit_output(&self, candidate: &ItemStack) -> bool {
        match &self.output {
            None => true,
            Some(existing) => {
                existing.item_id == candidate.item_id
                    && existing.payload == candidate.payload
                    && existing.count + candidate.count <= 64
            }
        }
    }

    /// Advances inscribing work by `dt_ticks` scaled against power buffer and [`Ae2RecipeRegistry`].
    pub fn tick_inscriber(
        &mut self,
        recipes: &Ae2RecipeRegistry,
        power_cfg: &PowerConfig,
        dt_ticks: u32,
    ) -> bool {
        let Some((mode, out_stack)) = self.resolve_active_outcome(recipes) else {
            self.progress = 0;
            return false;
        };
        if !self.can_fit_output(&out_stack) {
            return false;
        }

        let mult = power_cfg.power_usage_multiplier.max(0.0);
        let work_needed = self.max_progress.saturating_sub(self.progress);
        let max_work = self.work_per_tick().saturating_mul(dt_ticks.clamp(1, 256));
        let affordable_work = if mult <= 0.0 {
            work_needed
        } else {
            let cost_per_unit =
                ((Self::ENERGY_PER_WORK_UNIT_MAE as f64) * mult).round().max(1.0) as u128;
            (self.internal_buffer_mae / cost_per_unit).min(work_needed as u128) as u32
        };
        let step_work = max_work.min(work_needed).min(affordable_work);
        if step_work == 0 {
            return false;
        }

        let drain =
            ((step_work as u128 * Self::ENERGY_PER_WORK_UNIT_MAE) as f64 * mult).round() as u128;
        self.internal_buffer_mae = self.internal_buffer_mae.saturating_sub(drain);
        self.progress += step_work;

        if self.progress >= self.max_progress {
            self.progress = 0;
            consume_one(&mut self.middle);
            if mode == InscriberProcessMode::Press {
                consume_one(&mut self.top);
                consume_one(&mut self.bottom);
            }
            match &mut self.output {
                Some(existing) => existing.count += out_stack.count,
                slot @ None => *slot = Some(out_stack),
            }
            true
        } else {
            false
        }
    }
}

impl Acceleratable for InscriberState {
    fn tick_policy(&self) -> TickPolicy {
        TickPolicy::VirtualScale { max_scale: 256 }
    }

    fn tick_with_scale(&mut self, _dt_multiplier: u32) {
        // Scaled work runs cleanly via `tick_inscriber(recipes, cfg, dt_multiplier)`.
    }
}

fn consume_one(slot: &mut Option<ItemStack>) {
    if let Some(stack) = slot {
        if stack.count <= 1 {
            *slot = None;
        } else {
            stack.count -= 1;
        }
    }
}

/// AE2 Charger state machine (grid power + Wooden Crank `160 AE/turn` + item/recipe charging).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChargerState {
    pub stack: Option<ItemStack>,
    #[serde(default)]
    pub output: Option<ItemStack>,
    pub internal_buffer_mae: u128,
    pub max_buffer_mae: u128,
    pub progress_mae: u128,
}

impl Default for ChargerState {
    fn default() -> Self {
        Self {
            stack: None,
            output: None,
            internal_buffer_mae: 0,
            max_buffer_mae: 1_600 * MAE_PER_AE,
            progress_mae: 0,
        }
    }
}

impl ChargerState {
    pub const CRANK_TURN_MAE: u128 = 160 * MAE_PER_AE;
    pub const CHARGE_RATE_MAE_PER_TICK: u128 = 80 * MAE_PER_AE;

    /// Injects `160 AE` from an attached Wooden Crank directly into the Charger buffer.
    pub fn crank_turn(&mut self) -> u128 {
        let free = self.max_buffer_mae.saturating_sub(self.internal_buffer_mae);
        let added = Self::CRANK_TURN_MAE.min(free);
        self.internal_buffer_mae += added;
        added
    }

    /// Pulls power from an attached AE network capacitor/grid.
    pub fn pull_grid_power(&mut self, grid: &mut EnergyGrid) -> u128 {
        let free = self.max_buffer_mae.saturating_sub(self.internal_buffer_mae);
        if free == 0 {
            return 0;
        }
        let pulled = grid.extract_power(free, Actionable::Modulate);
        self.internal_buffer_mae += pulled;
        pulled
    }

    fn can_fit_recipe_output(&self, result_id: &Identifier) -> bool {
        let count_in = self.stack.as_ref().map_or(0, |s| s.count);
        if count_in <= 1 {
            return true;
        }
        match &self.output {
            None => true,
            Some(out) => &out.item_id == result_id && out.payload.is_empty() && out.count < 64,
        }
    }

    /// Charges either a `ChargerRecipe` item (e.g. Certus Quartz -> Charged Certus) or a payload-tracked
    /// chargeable AE2 tool (`energy_mae` / `max_energy_mae`), returning `true` when complete/full.
    pub fn tick_charger(&mut self, recipes: &Ae2RecipeRegistry, dt_ticks: u32) -> bool {
        let Some(item_id) = self.stack.as_ref().map(|s| s.item_id.clone()) else {
            self.progress_mae = 0;
            return false;
        };
        let dt = dt_ticks.clamp(1, 256) as u128;
        let step_budget = Self::CHARGE_RATE_MAE_PER_TICK
            .saturating_mul(dt)
            .min(self.internal_buffer_mae);

        if let Some(recipe) = recipes.match_charger(&item_id) {
            if step_budget == 0 || !self.can_fit_recipe_output(&recipe.result) {
                return false;
            }
            let remaining = recipe.energy_cost_mae.saturating_sub(self.progress_mae);
            let moved = step_budget.min(remaining);
            self.internal_buffer_mae -= moved;
            self.progress_mae += moved;
            if self.progress_mae >= recipe.energy_cost_mae {
                self.progress_mae = 0;
                if let Some(stack) = self.stack.as_mut() {
                    if stack.count <= 1 {
                        stack.item_id = recipe.result.clone();
                    } else {
                        stack.count -= 1;
                        match &mut self.output {
                            Some(out) => out.count += 1,
                            slot @ None => {
                                *slot = Some(ItemStack::new(recipe.result.clone(), 1));
                            }
                        }
                    }
                }
                return true;
            }
            return false;
        }

        // Rechargeable tool / battery item via ItemStack payload or known AE2 chargeable ID
        let Some(stack) = self.stack.as_mut() else {
            return false;
        };
        let resolved_max = stack
            .payload
            .get("max_energy_mae")
            .and_then(|v| v.as_u64())
            .map(u128::from)
            .or_else(|| default_chargeable_item_max_mae(stack.item_id.as_str()));
        if let Some(max) = resolved_max
            && max > 0
        {
            let cur = stack
                .payload
                .get("energy_mae")
                .and_then(|v| v.as_u64())
                .map(u128::from)
                .unwrap_or(0);
            if cur >= max || step_budget == 0 {
                return cur >= max;
            }
            let needed = max.saturating_sub(cur);
            let moved = step_budget.min(needed);
            self.internal_buffer_mae -= moved;
            let updated = cur.saturating_add(moved);
            stack.payload.insert(
                "energy_mae".to_string(),
                serde_json::json!(updated.min(u64::MAX as u128) as u64),
            );
            stack.payload.insert(
                "max_energy_mae".to_string(),
                serde_json::json!(max.min(u64::MAX as u128) as u64),
            );
            return updated >= max;
        }

        false
    }
}

/// Returns the canonical AE internal capacitor capacity in `mAE` for chargeable AE2 items.
pub fn default_chargeable_item_max_mae(id: &str) -> Option<u128> {
    match id {
        "ae2:energy_cell" => Some(200_000 * MAE_PER_AE),
        "ae2:dense_energy_cell" => Some(1_600_000 * MAE_PER_AE),
        "ae2:wireless_terminal" | "ae2:wireless_crafting_terminal" => {
            Some(1_600_000 * MAE_PER_AE)
        }
        "ae2:entropy_manipulator" | "ae2:matter_cannon" | "ae2:color_applicator" => {
            Some(200_000 * MAE_PER_AE)
        }
        "ae2:charged_staff" => Some(8_000 * MAE_PER_AE),
        _ if id.starts_with("ae2:portable_item_cell_")
            || id.starts_with("ae2:portable_fluid_cell_") =>
        {
            Some(20_000 * MAE_PER_AE)
        }
        _ => None,
    }
}

impl Acceleratable for ChargerState {
    fn tick_policy(&self) -> TickPolicy {
        TickPolicy::VirtualScale { max_scale: 256 }
    }

    fn tick_with_scale(&mut self, _dt_multiplier: u32) {}
}

/// 5-step Budding Certus degradation chain (matching AE2 `BuddingCertusQuartzBlock`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddingCertusStage {
    Flawless,
    Flawed,
    Chipped,
    Damaged,
    QuartzBlock,
}

impl BuddingCertusStage {
    pub const fn block_id(self) -> &'static str {
        match self {
            Self::Flawless => "ae2:flawless_budding_quartz",
            Self::Flawed => "ae2:flawed_budding_quartz",
            Self::Chipped => "ae2:chipped_budding_quartz",
            Self::Damaged => "ae2:damaged_budding_quartz",
            Self::QuartzBlock => "ae2:quartz_block",
        }
    }

    pub fn from_block_id(id: &Identifier) -> Option<Self> {
        match id.as_str() {
            "ae2:flawless_budding_quartz" => Some(Self::Flawless),
            "ae2:flawed_budding_quartz" => Some(Self::Flawed),
            "ae2:chipped_budding_quartz" => Some(Self::Chipped),
            "ae2:damaged_budding_quartz" => Some(Self::Damaged),
            "ae2:quartz_block" => Some(Self::QuartzBlock),
            _ => None,
        }
    }

    pub const fn one_tier_lower(self) -> Self {
        match self {
            Self::Flawless => Self::Flawed,
            Self::Flawed => Self::Chipped,
            Self::Chipped => Self::Damaged,
            Self::Damaged | Self::QuartzBlock => Self::QuartzBlock,
        }
    }

    /// Evaluates decay when sprouting a bud (`Flawless` never decays; others decay with 1/12 chance).
    pub fn step_after_sprout(self, rng: &mut DeterministicRng) -> Self {
        match self {
            Self::Flawless | Self::QuartzBlock => self,
            Self::Flawed | Self::Chipped | Self::Damaged => {
                if rng.gen_range(12) == 0 {
                    self.one_tier_lower()
                } else {
                    self
                }
            }
        }
    }

    /// Block dropped when broken by hand/pickaxe:
    /// - `Flawless` ALWAYS drops `Flawed` (even with Silk Touch, requiring Cardboard Box to relocate!)
    /// - `Flawed`/`Chipped`/`Damaged` preserve tier with Silk Touch, or degrade by 1 tier without it.
    pub fn harvest_drop(self, silk_touch: bool) -> Identifier {
        let drop_stage = match (self, silk_touch) {
            (Self::Flawless, _) => Self::Flawed,
            (stage, true) => stage,
            (stage, false) => stage.one_tier_lower(),
        };
        Identifier::unchecked(drop_stage.block_id())
    }
}

/// 4-stage Certus Quartz bud/cluster growth sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuartzBudStage {
    Empty,
    Small,
    Medium,
    Large,
    Cluster,
}

impl QuartzBudStage {
    pub const fn block_id(self) -> Option<&'static str> {
        match self {
            Self::Empty => None,
            Self::Small => Some("ae2:small_quartz_bud"),
            Self::Medium => Some("ae2:medium_quartz_bud"),
            Self::Large => Some("ae2:large_quartz_bud"),
            Self::Cluster => Some("ae2:quartz_cluster"),
        }
    }

    pub const fn grow_step(self) -> Self {
        match self {
            Self::Empty => Self::Small,
            Self::Small => Self::Medium,
            Self::Medium => Self::Large,
            Self::Large | Self::Cluster => Self::Cluster,
        }
    }

    /// Drops when mined (clusters drop `4 + fortune_bonus` crystals; immature buds drop 1 dust).
    pub fn mined_drop(self, fortune_level: u8, rng: &mut DeterministicRng) -> Option<ItemStack> {
        match self {
            Self::Empty => None,
            Self::Small | Self::Medium | Self::Large => {
                Some(ItemStack::single("ae2:certus_quartz_dust"))
            }
            Self::Cluster => {
                let extra = if fortune_level == 0 {
                    0
                } else {
                    rng.gen_range((fortune_level as u64) + 1) as u32
                };
                Some(ItemStack::new(
                    Identifier::unchecked("ae2:certus_quartz_crystal"),
                    4 + extra,
                ))
            }
        }
    }
}

/// Crystal Growth Accelerator (`8 AE/t`, ticks adjacent `#ae2:growth_acceleratable` blocks).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthAcceleratorState {
    pub powered: bool,
    pub axis_facing: Facing,
}

impl Default for GrowthAcceleratorState {
    fn default() -> Self {
        Self {
            powered: false,
            axis_facing: Facing::Up,
        }
    }
}

impl GrowthAcceleratorState {
    pub const ENERGY_DRAIN_MAE_PER_TICK: u128 = 8 * MAE_PER_AE;

    pub fn is_acceleratable_target(block: &BlockStateSnapshot, tags: &TagRegistry) -> bool {
        tags.block_has_tag(&block.id, &Identifier::unchecked("ae2:growth_acceleratable"))
    }

    /// Consumes `8 AE/t` (scaled by `dt_ticks` and `PowerConfig`) from `energy` and updates `powered`.
    pub fn tick_accelerator(
        &mut self,
        energy: &mut EnergyGrid,
        cfg: &PowerConfig,
        dt_ticks: u32,
    ) -> bool {
        let steps = dt_ticks.clamp(1, 256) as u128;
        let mult = cfg.power_usage_multiplier.max(0.0);
        let cost = (((Self::ENERGY_DRAIN_MAE_PER_TICK.saturating_mul(steps)) as f64) * mult)
            .round() as u128;
        if cost == 0 {
            self.powered =
                energy.powered || energy.has_creative_cell() || energy.total_stored_mae() > 0;
            return self.powered;
        }
        let sim = energy.extract_power(cost, Actionable::Simulate);
        let paid = sim >= cost && energy.extract_power(cost, Actionable::Modulate) >= cost;
        self.powered = paid;
        paid
    }
}

impl Acceleratable for GrowthAcceleratorState {
    fn tick_policy(&self) -> TickPolicy {
        TickPolicy::VirtualScale { max_scale: 256 }
    }

    fn tick_with_scale(&mut self, _dt_multiplier: u32) {}
}

/// Outcome of an in-world transformation reaction (Fluix crystallization / Entangled Singularities).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformOutcome {
    pub recipe_id: Identifier,
    pub outputs: Vec<ItemStack>,
}

/// Attempts an in-world fluid or explosion transformation over loose dropped item stacks.
pub fn try_in_world_transform(
    inputs: &[ItemStack],
    submerged_fluid: Option<&Identifier>,
    from_explosion: bool,
    recipes: &Ae2RecipeRegistry,
) -> Option<TransformOutcome> {
    let mut totals: BTreeMap<&Identifier, u32> = BTreeMap::new();
    for st in inputs {
        *totals.entry(&st.item_id).or_insert(0) += st.count;
    }
    let fluid_matches = |req: &Identifier, sub: Option<&Identifier>| -> bool {
        let Some(s) = sub else {
            return false;
        };
        s == req
            || (req.as_str() == "minecraft:water" && s.as_str() == "minecraft:flowing_water")
            || (req.as_str() == "minecraft:lava" && s.as_str() == "minecraft:flowing_lava")
    };

    for recipe in &recipes.transform {
        if recipe.requires_explosion && !from_explosion {
            continue;
        }
        if let Some(req_fluid) = &recipe.requires_fluid
            && !fluid_matches(req_fluid, submerged_fluid)
        {
            continue;
        }
        let has_all = recipe
            .inputs
            .iter()
            .all(|(id, need)| totals.get(id).copied().unwrap_or(0) >= *need);
        if has_all {
            return Some(TransformOutcome {
                recipe_id: recipe.id.clone(),
                outputs: vec![ItemStack::new(recipe.output.clone(), recipe.output_count)],
            });
        }
    }
    None
}

/// Combines 1x Singularity + 1x Ender Dust near an explosion into two paired Quantum Entangled Singularities.
pub fn create_quantum_entangled_pair(
    inputs: &[ItemStack],
    from_explosion: bool,
    pair_seed: u64,
) -> Option<(ItemStack, ItemStack)> {
    if !from_explosion {
        return None;
    }
    let has_singularity = inputs
        .iter()
        .any(|s| s.item_id.as_str() == "ae2:singularity" && s.count >= 1);
    let has_ender_pearl_or_dust = inputs.iter().any(|s| {
        matches!(
            s.item_id.as_str(),
            "ae2:ender_dust" | "minecraft:ender_pearl"
        ) && s.count >= 1
    });
    if !has_singularity || !has_ender_pearl_or_dust {
        return None;
    }
    let masked = pair_seed & 0x7FFF_FFFF_FFFF_FFFF;
    let freq = if masked == 0 { 1 } else { masked };
    let stack_a = ItemStack::single("ae2:quantum_entangled_singularity")
        .with_payload("freq", serde_json::json!(freq));
    let stack_b = stack_a.clone();
    Some((stack_a, stack_b))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeteoriteCraterType {
    Normal,
    Lava,
    Water,
    Snow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeteoriteFalloutMode {
    Snow,
    Sand,
    Terracotta,
    Stone,
}

/// Deterministic meteorite structure & mysterious cube loot plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeteoritePlan {
    pub origin: BlockPos,
    pub crater_type: MeteoriteCraterType,
    pub fallout: MeteoriteFalloutMode,
    pub radius: i32,
    pub cube_pos: BlockPos,
    pub shell_positions: Vec<(BlockPos, Identifier)>,
    pub core_drops: Vec<ItemStack>,
}

/// Plans a deterministic Sky Stone meteorite shell + interior budding certus + Mysterious Cube press loot.
pub fn plan_meteorite(seed: u64, origin: BlockPos, biome: &Identifier) -> MeteoritePlan {
    let mut rng = DeterministicRng::new(
        seed ^ ((origin.x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
            ^ ((origin.z as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)),
    );
    let biome_lc = biome.as_str();
    let crater_type = if biome_lc.contains("nether") || biome_lc.contains("desert") {
        MeteoriteCraterType::Lava
    } else if biome_lc.contains("ocean") || biome_lc.contains("river") || biome_lc.contains("swamp")
    {
        MeteoriteCraterType::Water
    } else if biome_lc.contains("snow") || biome_lc.contains("ice") || biome_lc.contains("taiga") {
        MeteoriteCraterType::Snow
    } else {
        MeteoriteCraterType::Normal
    };
    let _crater_variation = rng.gen_range(4);
    let fallout = if biome.as_str().contains("snow") || biome.as_str().contains("ice") {
        MeteoriteFalloutMode::Snow
    } else if biome.as_str().contains("desert") || biome.as_str().contains("beach") {
        MeteoriteFalloutMode::Sand
    } else if biome.as_str().contains("badlands") || biome.as_str().contains("mesa") {
        MeteoriteFalloutMode::Terracotta
    } else {
        MeteoriteFalloutMode::Stone
    };

    let radius = 3 + rng.gen_range(3) as i32; // 3..=5
    let sky_stone = Identifier::unchecked("ae2:sky_stone_block");
    let cube = Identifier::unchecked("ae2:mysterious_cube");
    let mut shell_positions = Vec::new();
    for dx in -radius..=radius {
        for dy in -radius..=radius {
            for dz in -radius..=radius {
                let d2 = dx * dx + dy * dy + dz * dz;
                if d2 <= radius * radius && d2 >= (radius - 1) * (radius - 1) {
                    shell_positions.push((origin.offset(dx, dy, dz), sky_stone.clone()));
                }
            }
        }
    }

    // AE2 1.21 meteorites place budding certus & quartz cluster blocks inside the hollow cavity around the cube.
    let interior_spots = [
        (0, -1, 0, "ae2:quartz_block"),
        (1, 0, 0, "ae2:flawed_budding_quartz"),
        (-1, 0, 0, "ae2:chipped_budding_quartz"),
        (0, 0, 1, "ae2:damaged_budding_quartz"),
        (
            0,
            1,
            0,
            if rng.gen_range(3) == 0 {
                "ae2:flawless_budding_quartz"
            } else {
                "ae2:flawed_budding_quartz"
            },
        ),
    ];
    for (dx, dy, dz, block_id) in interior_spots {
        shell_positions.push((origin.offset(dx, dy, dz), Identifier::unchecked(block_id)));
    }
    shell_positions.push((origin, cube));

    let all_presses = [
        "ae2:logic_processor_press",
        "ae2:calculation_processor_press",
        "ae2:engineering_processor_press",
        "ae2:silicon_press",
    ];
    let first_idx = rng.gen_range(all_presses.len() as u64) as usize;
    let core_drops = vec![
        ItemStack::single(all_presses[first_idx]),
        ItemStack::single(all_presses[(first_idx + 1) % all_presses.len()]),
        ItemStack::single(all_presses[(first_idx + 2) % all_presses.len()]),
        ItemStack::single(all_presses[(first_idx + 3) % all_presses.len()]),
        ItemStack::new(Identifier::unchecked("ae2:sky_dust"), 4 + rng.gen_range(5) as u32),
        ItemStack::new(
            Identifier::unchecked("ae2:certus_quartz_crystal"),
            2 + rng.gen_range(4) as u32,
        ),
    ];

    MeteoritePlan {
        origin,
        crater_type,
        fallout,
        radius,
        cube_pos: origin,
        shell_positions,
        core_drops,
    }
}

/// Computes normalized Meteorite Compass needle angle `[0.0, 1.0)` pointing from player to nearest cube.
pub fn meteorite_compass_angle(
    player_pos: BlockPos,
    player_yaw_deg: f32,
    nearest_meteorite: Option<BlockPos>,
    world_tick: u64,
) -> f32 {
    let raw = match nearest_meteorite {
        None => {
            // Spin deterministically when no Mysterious Cube exists inside search radius
            ((world_tick % 32) as f32) / 32.0
        }
        Some(target) => {
            let dx = (target.x - player_pos.x) as f64;
            let dz = (target.z - player_pos.z) as f64;
            let world_angle_rad = dz.atan2(dx);
            let yaw_rad = (player_yaw_deg as f64).to_radians();
            let rel = (world_angle_rad - yaw_rad) / std::f64::consts::TAU;
            (rel.rem_euclid(1.0)) as f32
        }
    };
    raw.rem_euclid(1.0)
}

/// Simulates AE2 Tiny TNT micro-explosion: breaks fragile blocks in 3x3x3 without harming
/// blast-resistant stones/obsidian/sky stone.
pub fn detonate_tiny_tnt(
    dim: super::acl::engine::DimensionId,
    origin: BlockPos,
    world: &dyn WorldAccess,
) -> Vec<Ae2Effect> {
    let mut effects = vec![Ae2Effect::PlaySound {
        dim: dim.clone(),
        pos: origin.center(),
        sound_id: Identifier::unchecked("minecraft:entity.generic.explode"),
        volume: 0.4,
        pitch: 1.4,
    }];
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                let pos = origin.offset(dx, dy, dz);
                let state = world.get_block(&dim, pos);
                if state.is_air()
                    || matches!(
                        state.id.as_str(),
                        "minecraft:bedrock"
                            | "minecraft:obsidian"
                            | "minecraft:crying_obsidian"
                            | "minecraft:respawn_anchor"
                            | "minecraft:ancient_debris"
                            | "minecraft:reinforced_deepslate"
                            | "minecraft:end_portal_frame"
                            | "minecraft:command_block"
                            | "minecraft:barrier"
                            | "ae2:sky_stone_block"
                            | "ae2:smooth_sky_stone_block"
                            | "ae2:sky_stone_brick"
                            | "ae2:sky_stone_small_brick"
                    )
                {
                    continue;
                }
                effects.push(Ae2Effect::SetBlock {
                    dim: dim.clone(),
                    pos,
                    state: BlockStateSnapshot::air(),
                });
                effects.push(Ae2Effect::SpawnItem {
                    dim: dim.clone(),
                    pos: pos.center(),
                    stack: ItemStack::single(state.id.as_str()),
                });
            }
        }
    }
    effects
}

/// Profession trade offer for the AE2 `Fluix Researcher` villager (`Mysterious Cube` / `Charger` POI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VillagerTradeOffer {
    pub level: u8,
    pub cost_a: ItemStack,
    pub cost_b: Option<ItemStack>,
    pub result: ItemStack,
    pub max_uses: u32,
}

/// Complete 5-level `Fluix Researcher` trade table (`1` Novice .. `5` Master).
pub fn fluix_researcher_trades() -> Vec<VillagerTradeOffer> {
    vec![
        VillagerTradeOffer {
            level: 1,
            cost_a: ItemStack::new(Identifier::unchecked("ae2:certus_quartz_crystal"), 7),
            cost_b: None,
            result: ItemStack::single("minecraft:emerald"),
            max_uses: 16,
        },
        VillagerTradeOffer {
            level: 2,
            cost_a: ItemStack::new(Identifier::unchecked("minecraft:emerald"), 4),
            cost_b: None,
            result: ItemStack::single("ae2:meteorite_compass"),
            max_uses: 4,
        },
        VillagerTradeOffer {
            level: 3,
            cost_a: ItemStack::new(Identifier::unchecked("minecraft:emerald"), 8),
            cost_b: None,
            result: ItemStack::single("ae2:charged_certus_quartz_crystal"),
            max_uses: 12,
        },
        VillagerTradeOffer {
            level: 4,
            cost_a: ItemStack::new(Identifier::unchecked("minecraft:emerald"), 16),
            cost_b: None,
            result: ItemStack::single("ae2:calculation_processor_press"),
            max_uses: 4,
        },
        VillagerTradeOffer {
            level: 5,
            cost_a: ItemStack::new(Identifier::unchecked("minecraft:emerald"), 24),
            cost_b: Some(ItemStack::single("ae2:fluix_block")),
            result: ItemStack::single("ae2:damaged_budding_quartz"),
            max_uses: 2,
        },
    ]
}
