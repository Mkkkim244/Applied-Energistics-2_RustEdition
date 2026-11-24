//! Exact Horizon `9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0` Content API 0.2 and MC 26.3 schemas,
//! typed builders, and strict `#[serde(deny_unknown_fields)]` validators.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const ENTITY_TEMPLATES: [&str; 4] = [
    "minecraft:snowball",
    "minecraft:villager",
    "minecraft:wandering_trader",
    "minecraft:zombie",
];

pub const LIVING_TEMPLATES: [&str; 3] = [
    "minecraft:villager",
    "minecraft:wandering_trader",
    "minecraft:zombie",
];

pub const FLUID_TEMPLATES: [&str; 2] = ["minecraft:water", "minecraft:lava"];

pub const MAX_MENU_SLOTS: u16 = 256;
pub const MAX_SHAPE_BOXES: usize = 16;
pub const MAX_MOB_EFFECT_COLOR: u32 = 0xFF_FFFF;

pub const RENAMED_IN_1_21: [(&str, &str); 13] = [
    ("recipes", "recipe"),
    ("loot_tables", "loot_table"),
    ("structures", "structure"),
    ("advancements", "advancement"),
    ("predicates", "predicate"),
    ("item_modifiers", "item_modifier"),
    ("functions", "function"),
    ("tags/blocks", "tags/block"),
    ("tags/items", "tags/item"),
    ("tags/entity_types", "tags/entity_type"),
    ("tags/fluids", "tags/fluid"),
    ("tags/game_events", "tags/game_event"),
    ("tags/functions", "tags/function"),
];

pub const RENAMED_LEGACY_IDS: [(&str, &str); 1] = [("minecraft:chain", "minecraft:iron_chain")];

pub const WORLDGEN_STEPS: [&str; 11] = [
    "raw_generation",
    "lakes",
    "local_modifications",
    "underground_structures",
    "surface_structures",
    "strongholds",
    "underground_ores",
    "underground_decoration",
    "fluid_springs",
    "vegetal_decoration",
    "top_layer_modification",
];

const LEGACY_ENTITY_PREDICATE_KEYS: [&str; 19] = [
    "type",
    "distance",
    "movement",
    "location",
    "stepping_on",
    "movement_affected_by",
    "effects",
    "nbt",
    "flags",
    "equipment",
    "periodic_tick",
    "team",
    "slots",
    "components",
    "predicates",
    "type_specific",
    "vehicle",
    "passenger",
    "targeted_entity",
];

const VALID_EQUIPPABLE_SLOTS: [&str; 8] = [
    "head", "chest", "legs", "feet", "body", "mainhand", "offhand", "saddle",
];

pub fn is_valid_mod_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn is_namespaced_id(id: &str) -> bool {
    let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b);
    id.split_once(':').is_some_and(|(ns, path)| {
        !ns.is_empty()
            && !path.is_empty()
            && ns.bytes().all(ok)
            && path.bytes().all(|b| ok(b) || b == b'/')
    })
}

pub fn is_vanilla_id(id: &str) -> bool {
    id.strip_prefix("minecraft:").is_some_and(|path| {
        !path.is_empty()
            && path
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_./-".contains(&b))
    })
}

pub fn is_state_name(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn is_id_like(s: &str) -> bool {
    s.split_once(':')
        .is_some_and(|(ns, path)| !ns.is_empty() && !path.is_empty())
}

pub fn contains_renamed_legacy_id(val: &Value) -> Option<&'static str> {
    match val {
        Value::String(s) => RENAMED_LEGACY_IDS
            .iter()
            .find_map(|&(old, _)| (s == old).then_some(old)),
        Value::Array(arr) => arr.iter().find_map(contains_renamed_legacy_id),
        Value::Object(map) => {
            for (k, v) in map {
                if let Some(old) = RENAMED_LEGACY_IDS
                    .iter()
                    .find_map(|&(old, _)| (k == old).then_some(old))
                {
                    return Some(old);
                }
                if let Some(found) = contains_renamed_legacy_id(v) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn is_zero_u16(v: &u16) -> bool {
    *v == 0
}

fn default_crafting_size() -> u16 {
    3
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RenderShape {
    Model,
    EntityblockAnimated,
    Invisible,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RandomTickStates {
    pub property: String,
    pub values: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum RandomTicks {
    All(bool),
    States(RandomTickStates),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BlockProperties {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explosion_resistance: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_tool: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_color: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sounds: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_ticks: Option<RandomTicks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_shape: Option<RenderShape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occludes: Option<bool>,
}

impl BlockProperties {
    pub fn is_empty(&self) -> bool {
        self.hardness.is_none()
            && self.explosion_resistance.is_none()
            && self.light.is_none()
            && self.requires_tool.is_none()
            && self.friction.is_none()
            && self.map_color.is_none()
            && self.sounds.is_none()
            && self.random_ticks.is_none()
            && self.render_shape.is_none()
            && self.occludes.is_none()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StateValues<T> {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub property: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, T>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<T>,
}

impl<T> StateValues<T> {
    fn property_names(&self) -> Vec<&str> {
        if !self.property.is_empty() {
            vec![self.property.as_str()]
        } else {
            self.properties.iter().map(String::as_str).collect()
        }
    }
}

pub type BlockShapes = StateValues<Vec<[f64; 6]>>;
pub type StateLight = StateValues<u8>;

impl BlockShapes {
    pub fn uniform(boxes: Vec<[f64; 6]>) -> Self {
        Self {
            property: String::new(),
            properties: Vec::new(),
            values: BTreeMap::new(),
            default: Some(boxes),
        }
    }

    pub fn empty() -> Self {
        Self::uniform(Vec::new())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum ShapeEntityKind {
    Item,
    Player,
    Living,
    Other,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum StateProperty {
    Boolean {},
    Enum { values: Vec<String> },
}

impl StateProperty {
    pub fn values(&self) -> Vec<&str> {
        match self {
            Self::Boolean {} => vec!["false", "true"],
            Self::Enum { values } => values.iter().map(String::as_str).collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BlockDecl {
    pub template: String,
    #[serde(default, skip_serializing_if = "BlockProperties::is_empty")]
    pub properties: BlockProperties,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shapes: Option<BlockShapes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collision_shapes: Option<BlockShapes>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub outline_context_shapes: BTreeMap<ShapeEntityKind, BlockShapes>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub collision_context_shapes: BTreeMap<ShapeEntityKind, BlockShapes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interaction_shapes: Option<BlockShapes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_light: Option<StateLight>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub state_properties: BTreeMap<String, StateProperty>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub default_state: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connects_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wood_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall_block: Option<String>,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub item: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub components: BTreeMap<String, Value>,
}

impl BlockDecl {
    pub fn new(template: impl Into<String>) -> Self {
        Self {
            template: template.into(),
            properties: BlockProperties::default(),
            shapes: None,
            collision_shapes: None,
            outline_context_shapes: BTreeMap::new(),
            collision_context_shapes: BTreeMap::new(),
            interaction_shapes: None,
            state_light: None,
            state_properties: BTreeMap::new(),
            default_state: BTreeMap::new(),
            connects_to: None,
            thickness: None,
            wood_type: None,
            wall_block: None,
            item: true,
            components: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Epic,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ItemDecl {
    pub template: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_stack_size: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rarity: Option<Rarity>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub components: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crafting_remainder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_block: Option<String>,
}

impl ItemDecl {
    pub fn new(template: impl Into<String>) -> Self {
        Self {
            template: template.into(),
            max_stack_size: None,
            rarity: None,
            components: BTreeMap::new(),
            crafting_remainder: None,
            place_block: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CreativeTabDecl {
    pub title: String,
    pub icon: String,
    pub items: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EffectCategory {
    Beneficial,
    Harmful,
    Neutral,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MobEffectDecl {
    pub category: EffectCategory,
    pub color: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EntityTypeDecl {
    pub template: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub damage: f32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<String, f64>,
}

impl EntityTypeDecl {
    pub fn is_living(&self) -> bool {
        LIVING_TEMPLATES.contains(&self.template.as_str())
    }

    pub fn living(template: impl Into<String>, attributes: BTreeMap<String, f64>) -> Self {
        Self {
            template: template.into(),
            item: None,
            damage: 0.0,
            attributes,
        }
    }

    pub fn thrown(item: impl Into<String>, damage: f32) -> Self {
        Self {
            template: "minecraft:snowball".to_string(),
            item: Some(item.into()),
            damage,
            attributes: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MenuLinks {
    pub from: u16,
    pub count: u16,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MenuCrafting {
    pub grid: u16,
    #[serde(default = "default_crafting_size")]
    pub size: u16,
    pub result: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MenuTypeDecl {
    pub slots: u16,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub data_slots: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crafting: Option<MenuCrafting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<MenuLinks>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FluidDecl {
    pub template: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viscosity: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fall_distance_modifier: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_push_entity: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_swim: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_drown: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_extinguish: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_convert_to_source: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_boating: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_hydrate: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope_find_distance: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_decrease_per_block: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explosion_resistance: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bucket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    pub still: String,
    pub flowing: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<u32>,
}

pub fn fluid_flowing_id(source_id: &str) -> String {
    if let Some((ns, path)) = source_id.split_once(':') {
        if let Some((dir, last)) = path.rsplit_once('/') {
            format!("{ns}:{dir}/flowing_{last}")
        } else {
            format!("{ns}:flowing_{path}")
        }
    } else {
        format!("flowing_{source_id}")
    }
}

pub fn mc26_3_block_self_drop_loot_table(block_id: &str) -> Value {
    let random_seq = if let Some((ns, path)) = block_id.split_once(':') {
        format!("{ns}:blocks/{path}")
    } else {
        format!("minecraft:blocks/{block_id}")
    };
    json!({
        "type": "minecraft:block",
        "pools": [
            {
                "condition": { "type": "minecraft:survives_explosion" },
                "entries": [
                    { "type": "minecraft:item", "name": block_id }
                ],
                "rolls": 1
            }
        ],
        "random_sequence": random_seq
    })
}

pub fn mc26_3_shaped_recipe(
    category: &str,
    pattern: &[&str],
    key: &[(&str, &str)],
    result_id: &str,
    count: u32,
) -> Value {
    let mut key_map = Map::new();
    for &(k, ing) in key {
        key_map.insert(k.to_string(), Value::String(ing.to_string()));
    }
    json!({
        "type": "minecraft:crafting_shaped",
        "category": category,
        "pattern": pattern,
        "key": Value::Object(key_map),
        "result": { "id": result_id, "count": count.max(1) }
    })
}

pub fn mc26_3_shapeless_recipe(
    category: &str,
    ingredients: &[&str],
    result_id: &str,
    count: u32,
) -> Value {
    json!({
        "type": "minecraft:crafting_shapeless",
        "category": category,
        "ingredients": ingredients,
        "result": { "id": result_id, "count": count.max(1) }
    })
}

fn check_state_selection<T>(id: &str, field: &str, sv: &StateValues<T>) -> Result<(), String> {
    if !sv.property.is_empty() && !sv.properties.is_empty() {
        return Err(format!(
            "block `{id}` `{field}`: cannot set both `property` and `properties`"
        ));
    }
    let names = sv.property_names();
    let mut seen = BTreeSet::new();
    for &name in &names {
        if !is_state_name(name) {
            return Err(format!(
                "block `{id}` `{field}`: invalid state property name `{name}`"
            ));
        }
        if !seen.insert(name) {
            return Err(format!(
                "block `{id}` `{field}`: duplicate state property name `{name}`"
            ));
        }
    }
    if names.is_empty() && !sv.values.is_empty() {
        return Err(format!(
            "block `{id}` `{field}`: `values` requires `property` or `properties`"
        ));
    }
    if sv.values.is_empty() && sv.default.is_none() {
        return Err(format!(
            "block `{id}` `{field}`: must specify `values` or `default`"
        ));
    }
    for key in sv.values.keys() {
        let parts: Vec<&str> = key.split(',').collect();
        if parts.len() != names.len() {
            return Err(format!(
                "block `{id}` `{field}`: state key `{key}` has {} parts, expected {}",
                parts.len(),
                names.len()
            ));
        }
        for part in parts {
            if !is_state_name(part) {
                return Err(format!(
                    "block `{id}` `{field}`: invalid state value `{part}` in key `{key}`"
                ));
            }
        }
    }
    Ok(())
}

fn check_block_shapes(id: &str, field: &str, shapes: &BlockShapes) -> Result<(), String> {
    check_state_selection(id, field, shapes)?;
    for boxes in shapes.values.values().chain(shapes.default.iter()) {
        if boxes.len() > MAX_SHAPE_BOXES {
            return Err(format!(
                "block `{id}` `{field}`: {} boxes exceeds limit {MAX_SHAPE_BOXES}",
                boxes.len()
            ));
        }
        for b in boxes {
            if b.iter().any(|v| !v.is_finite()) {
                return Err(format!(
                    "block `{id}` `{field}`: shape box contains non-finite coordinate"
                ));
            }
            if b[0] > b[3] || b[1] > b[4] || b[2] > b[5] {
                return Err(format!(
                    "block `{id}` `{field}`: shape box min exceeds max: {b:?}"
                ));
            }
        }
    }
    Ok(())
}

fn check_components(
    id: &str,
    components: &BTreeMap<String, Value>,
    forbidden_vanilla_names: &[&str],
) -> Result<(), String> {
    for (key, value) in components {
        let (is_removal, target) = match key.strip_prefix('!') {
            Some(stripped) => (true, stripped),
            None => (false, key.as_str()),
        };
        if !is_namespaced_id(target) {
            return Err(format!(
                "`{id}`: invalid component key `{key}` (must be namespaced id with optional `!`)"
            ));
        }
        if let Some(vanilla_name) = target.strip_prefix("minecraft:")
            && forbidden_vanilla_names.contains(&vanilla_name)
        {
            return Err(format!(
                "`{id}`: component `{key}` is forbidden in `components` (use top-level field instead)"
            ));
        }
        if is_removal && !value.as_object().is_some_and(Map::is_empty) {
            return Err(format!(
                "`{id}`: removal component `{key}` must have empty object `{{}}` value"
            ));
        }
    }
    Ok(())
}

fn check_wood_type_path(wt: &str) -> bool {
    let (ns, path) = wt.split_once(':').unwrap_or(("minecraft", wt));
    if !is_namespaced_id(&format!("{ns}:{path}")) {
        return false;
    }
    let seg_ok = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
    };
    seg_ok(ns) && path.split('/').all(seg_ok)
}

fn check_no_renamed_legacy_ids(kind: &str, id: &str, json_bytes: &[u8]) -> Result<(), String> {
    if let Ok(raw) = serde_json::from_slice::<Value>(json_bytes)
        && let Some(old) = contains_renamed_legacy_id(&raw)
    {
        return Err(format!(
            "{kind} `{id}` contains renamed legacy MC 26.3 id `{old}`"
        ));
    }
    Ok(())
}

fn validate_mc26_3_item_components(
    kind: &str,
    id: &str,
    components: &BTreeMap<String, Value>,
) -> Result<(), String> {
    if let Some(attrs) = components.get("minecraft:attribute_modifiers") {
        let Some(arr) = attrs.as_array() else {
            return Err(format!(
                "{kind} `{id}`: `minecraft:attribute_modifiers` must be a JSON array in MC 26.3"
            ));
        };
        for entry in arr {
            if let Some(attr_type) = entry.get("type").and_then(Value::as_str)
                && (attr_type.starts_with("minecraft:generic.")
                    || attr_type.starts_with("minecraft:player."))
            {
                return Err(format!(
                    "{kind} `{id}`: attribute modifier `{attr_type}` uses legacy 1.21.1 prefix"
                ));
            }
        }
    }

    if let Some(eq) = components.get("minecraft:equippable") {
        let Some(obj) = eq.as_object() else {
            return Err(format!(
                "{kind} `{id}`: `minecraft:equippable` must be a JSON object"
            ));
        };
        let slot = obj.get("slot").and_then(Value::as_str).ok_or_else(|| {
            format!("{kind} `{id}`: `minecraft:equippable` requires string `slot`")
        })?;
        if !VALID_EQUIPPABLE_SLOTS.contains(&slot) {
            return Err(format!(
                "{kind} `{id}`: `minecraft:equippable.slot` `{slot}` is invalid"
            ));
        }
        if let Some(asset_id) = obj.get("asset_id") {
            let s = asset_id.as_str().ok_or_else(|| {
                format!("{kind} `{id}`: `minecraft:equippable.asset_id` must be a string")
            })?;
            if !is_namespaced_id(s) {
                return Err(format!(
                    "{kind} `{id}`: `minecraft:equippable.asset_id` `{s}` is not a valid namespaced id"
                ));
            }
        }
    }
    Ok(())
}

pub fn validate_block_decl(id: &str, json_bytes: &[u8]) -> Result<BlockDecl, String> {
    let decl: BlockDecl = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("invalid block declaration `{id}`: {e}"))?;
    check_no_renamed_legacy_ids("block", id, json_bytes)?;

    if !is_vanilla_id(&decl.template) {
        return Err(format!(
            "block `{id}`: template `{}` must be a valid `minecraft:<id>`",
            decl.template
        ));
    }
    if let Some(s) = &decl.shapes {
        check_block_shapes(id, "shapes", s)?;
    }
    if let Some(s) = &decl.collision_shapes {
        check_block_shapes(id, "collision_shapes", s)?;
    }
    if let Some(s) = &decl.interaction_shapes {
        check_block_shapes(id, "interaction_shapes", s)?;
    }
    for (kind, s) in &decl.outline_context_shapes {
        check_block_shapes(id, &format!("outline_context_shapes.{kind:?}"), s)?;
    }
    for (kind, s) in &decl.collision_context_shapes {
        check_block_shapes(id, &format!("collision_context_shapes.{kind:?}"), s)?;
    }
    if let Some(sl) = &decl.state_light {
        check_state_selection(id, "state_light", sl)?;
        for &lv in sl.values.values().chain(sl.default.iter()) {
            if lv > 15 {
                return Err(format!("block `{id}`: `state_light` level {lv} exceeds 15"));
            }
        }
    }

    for (prop_name, prop) in &decl.state_properties {
        if !is_state_name(prop_name) {
            return Err(format!(
                "block `{id}`: invalid `state_properties` key `{prop_name}`"
            ));
        }
        let vals = prop.values();
        if vals.is_empty() {
            return Err(format!(
                "block `{id}`: state property `{prop_name}` must have at least one value"
            ));
        }
        let mut seen = BTreeSet::new();
        for v in vals {
            if !is_state_name(v) {
                return Err(format!(
                    "block `{id}`: invalid value `{v}` in state property `{prop_name}`"
                ));
            }
            if !seen.insert(v) {
                return Err(format!(
                    "block `{id}`: duplicate value `{v}` in state property `{prop_name}`"
                ));
            }
        }
    }

    for (k, v) in &decl.default_state {
        if !is_state_name(k) {
            return Err(format!("block `{id}`: invalid `default_state` key `{k}`"));
        }
        if let Some(prop) = decl.state_properties.get(k)
            && !prop.values().contains(&v.as_str())
        {
            return Err(format!(
                "block `{id}`: `default_state.{k}` value `{v}` not in declared state_properties"
            ));
        }
    }

    let props = &decl.properties;
    if let Some(RandomTicks::States(rt)) = &props.random_ticks {
        let Some(prop) = decl.state_properties.get(&rt.property) else {
            return Err(format!(
                "block `{id}`: `random_ticks.property` `{}` not declared in `state_properties`",
                rt.property
            ));
        };
        if rt.values.is_empty() {
            return Err(format!(
                "block `{id}`: `random_ticks.values` must not be empty"
            ));
        }
        let allowed = prop.values();
        for v in &rt.values {
            if !allowed.contains(&v.as_str()) {
                return Err(format!(
                    "block `{id}`: `random_ticks` value `{v}` not in state property `{}`",
                    rt.property
                ));
            }
        }
    }
    if let Some(h) = props.hardness
        && (!h.is_finite() || (h < 0.0 && h != -1.0))
    {
        return Err(format!(
            "block `{id}`: `hardness` {h} must be finite and >= 0.0 or -1.0"
        ));
    }
    if let Some(r) = props.explosion_resistance
        && (!r.is_finite() || r < 0.0)
    {
        return Err(format!(
            "block `{id}`: `explosion_resistance` {r} must be finite and >= 0.0"
        ));
    }
    if let Some(f) = props.friction
        && (!f.is_finite() || !(0.0..=2.0).contains(&f))
    {
        return Err(format!("block `{id}`: `friction` {f} must be in 0.0..=2.0"));
    }
    if let Some(l) = props.light
        && l > 15
    {
        return Err(format!("block `{id}`: `light` {l} exceeds 15"));
    }
    if let Some(c) = props.map_color
        && c > 61
    {
        return Err(format!("block `{id}`: `map_color` {c} exceeds 61"));
    }
    if let Some(s) = &props.sounds
        && !is_vanilla_id(s)
    {
        return Err(format!(
            "block `{id}`: `sounds` `{s}` must be a vanilla block id (`minecraft:<block>`)"
        ));
    }

    if !decl.item && !decl.components.is_empty() {
        return Err(format!(
            "block `{id}`: `components` cannot be set when `item` is false"
        ));
    }
    check_components(id, &decl.components, &[])?;
    if let Some(v) = decl.components.get("minecraft:max_stack_size")
        && !v.as_u64().is_some_and(|n| (1..=99).contains(&n))
    {
        return Err(format!(
            "block `{id}`: component `minecraft:max_stack_size` must be integer in 1..=99"
        ));
    }
    if let Some(v) = decl.components.get("minecraft:rarity")
        && serde_json::from_value::<Rarity>(v.clone()).is_err()
    {
        return Err(format!(
            "block `{id}`: component `minecraft:rarity` must be common|uncommon|rare|epic"
        ));
    }
    if decl.item {
        validate_mc26_3_item_components("block", id, &decl.components)?;
    }

    if let Some(tag) = &decl.connects_to {
        if decl.template != "minecraft:chorus_plant" {
            return Err(format!(
                "block `{id}`: `connects_to` requires template `minecraft:chorus_plant`"
            ));
        }
        let Some(stripped) = tag.strip_prefix('#') else {
            return Err(format!(
                "block `{id}`: `connects_to` `{tag}` must start with `#`"
            ));
        };
        if !is_namespaced_id(stripped) {
            return Err(format!(
                "block `{id}`: `connects_to` `{tag}` is not a valid namespaced tag"
            ));
        }
    }

    if let Some(t) = decl.thickness {
        if decl.connects_to.is_none() {
            return Err(format!("block `{id}`: `thickness` requires `connects_to`"));
        }
        if !(2.0..=14.0).contains(&t) {
            return Err(format!(
                "block `{id}`: `thickness` {t} must be in 2.0..=14.0"
            ));
        }
        if decl.shapes.is_some() {
            return Err(format!(
                "block `{id}`: `thickness` and `shapes` are mutually exclusive"
            ));
        }
    }

    if let Some(wt) = &decl.wood_type {
        if !decl.template.ends_with("_sign") {
            return Err(format!(
                "block `{id}`: `wood_type` requires a `*_sign` template"
            ));
        }
        if !check_wood_type_path(wt) {
            return Err(format!("block `{id}`: invalid `wood_type` `{wt}`"));
        }
    }

    if let Some(wall) = &decl.wall_block {
        if !decl.template.ends_with("_sign") || decl.template.contains("_wall_") {
            return Err(format!(
                "block `{id}`: `wall_block` requires a non-wall `*_sign` template"
            ));
        }
        if !decl.item {
            return Err(format!("block `{id}`: `wall_block` requires `item: true`"));
        }
        if !is_namespaced_id(wall) {
            return Err(format!("block `{id}`: invalid `wall_block` id `{wall}`"));
        }
    }

    Ok(decl)
}

pub fn validate_sign_walls(blocks: &BTreeMap<String, BlockDecl>) -> Result<(), String> {
    let mut paired_walls = BTreeSet::new();
    for (sign_id, sign_decl) in blocks {
        let Some(wall_id) = &sign_decl.wall_block else {
            continue;
        };
        let Some(wall_decl) = blocks.get(wall_id) else {
            return Err(format!(
                "block `{sign_id}`: `wall_block` `{wall_id}` is not a declared block of this mod"
            ));
        };
        let expected_suffix = if sign_decl.template.ends_with("_hanging_sign") {
            "_wall_hanging_sign"
        } else {
            "_wall_sign"
        };
        if !wall_decl.template.ends_with(expected_suffix) {
            return Err(format!(
                "block `{sign_id}`: `wall_block` `{wall_id}` template `{}` must end with `{expected_suffix}`",
                wall_decl.template
            ));
        }
        if wall_decl.item {
            return Err(format!(
                "block `{sign_id}`: `wall_block` `{wall_id}` must have `item: false`"
            ));
        }
        if !paired_walls.insert(wall_id.as_str()) {
            return Err(format!(
                "block `{sign_id}`: `wall_block` `{wall_id}` is already paired with another sign"
            ));
        }
    }
    Ok(())
}

pub fn validate_item_decl(id: &str, json_bytes: &[u8]) -> Result<ItemDecl, String> {
    let decl: ItemDecl = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("invalid item declaration `{id}`: {e}"))?;
    check_no_renamed_legacy_ids("item", id, json_bytes)?;

    if !is_vanilla_id(&decl.template) {
        return Err(format!(
            "item `{id}`: template `{}` must be a valid `minecraft:<id>`",
            decl.template
        ));
    }
    if let Some(n) = decl.max_stack_size
        && !(1..=99).contains(&n)
    {
        return Err(format!(
            "item `{id}`: `max_stack_size` {n} must be in 1..=99"
        ));
    }
    if let Some(block) = &decl.place_block {
        if !is_namespaced_id(block) {
            return Err(format!(
                "item `{id}`: `place_block` `{block}` is not a valid namespaced id"
            ));
        }
        let item_ns = id.split_once(':').map(|(ns, _)| ns);
        let block_ns = block.split_once(':').map(|(ns, _)| ns);
        if !is_vanilla_id(block) && block_ns != item_ns {
            return Err(format!(
                "item `{id}`: `place_block` `{block}` must be vanilla or in the item's own namespace"
            ));
        }
    }
    if let Some(rem) = &decl.crafting_remainder {
        if rem == "minecraft:air" {
            return Err(format!(
                "item `{id}`: `crafting_remainder` cannot be `minecraft:air`"
            ));
        }
        if !is_namespaced_id(rem) {
            return Err(format!(
                "item `{id}`: `crafting_remainder` `{rem}` is not a valid namespaced id"
            ));
        }
    }
    check_components(id, &decl.components, &["max_stack_size", "rarity"])?;
    validate_mc26_3_item_components("item", id, &decl.components)?;
    Ok(decl)
}

pub fn validate_creative_tab_decl(id: &str, json_bytes: &[u8]) -> Result<CreativeTabDecl, String> {
    let decl: CreativeTabDecl = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("invalid creative_tab declaration `{id}`: {e}"))?;
    check_no_renamed_legacy_ids("creative_tab", id, json_bytes)?;
    if !is_id_like(&decl.icon) {
        return Err(format!(
            "creative_tab `{id}`: `icon` `{}` must be `<namespace>:<path>`",
            decl.icon
        ));
    }
    for item in &decl.items {
        if !is_id_like(item) {
            return Err(format!(
                "creative_tab `{id}`: item `{item}` must be `<namespace>:<path>`"
            ));
        }
    }
    Ok(decl)
}

pub fn validate_mob_effect_decl(id: &str, json_bytes: &[u8]) -> Result<MobEffectDecl, String> {
    let decl: MobEffectDecl = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("invalid mob_effect declaration `{id}`: {e}"))?;
    if decl.color > MAX_MOB_EFFECT_COLOR {
        return Err(format!(
            "mob_effect `{id}`: `color` 0x{:X} exceeds 0xFFFFFF",
            decl.color
        ));
    }
    Ok(decl)
}

pub fn validate_entity_type_decl(id: &str, json_bytes: &[u8]) -> Result<EntityTypeDecl, String> {
    let decl: EntityTypeDecl = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("invalid entity_type declaration `{id}`: {e}"))?;
    if !ENTITY_TEMPLATES.contains(&decl.template.as_str()) {
        return Err(format!(
            "entity_type `{id}`: unsupported template `{}` (allowed: {ENTITY_TEMPLATES:?})",
            decl.template
        ));
    }
    if decl.is_living() {
        if decl.item.is_some() {
            return Err(format!(
                "entity_type `{id}`: living template `{}` cannot specify `item`",
                decl.template
            ));
        }
        if decl.damage != 0.0 {
            return Err(format!(
                "entity_type `{id}`: living template `{}` cannot specify non-zero `damage`",
                decl.template
            ));
        }
        for (attr, &val) in &decl.attributes {
            if !is_id_like(attr) {
                return Err(format!(
                    "entity_type `{id}`: attribute key `{attr}` must be `<namespace>:<path>`"
                ));
            }
            if !val.is_finite() {
                return Err(format!(
                    "entity_type `{id}`: attribute `{attr}` value must be finite"
                ));
            }
        }
    } else {
        if !decl.attributes.is_empty() {
            return Err(format!(
                "entity_type `{id}`: thrown template `{}` cannot specify `attributes`",
                decl.template
            ));
        }
        let item = decl.item.as_deref().ok_or_else(|| {
            format!(
                "entity_type `{id}`: thrown template `{}` requires `item`",
                decl.template
            )
        })?;
        if !is_id_like(item) {
            return Err(format!(
                "entity_type `{id}`: `item` `{item}` must be `<namespace>:<path>`"
            ));
        }
        if !decl.damage.is_finite() || decl.damage < 0.0 {
            return Err(format!(
                "entity_type `{id}`: `damage` {} must be finite and >= 0.0",
                decl.damage
            ));
        }
    }
    Ok(decl)
}

pub fn validate_menu_type_decl(id: &str, json_bytes: &[u8]) -> Result<MenuTypeDecl, String> {
    let decl: MenuTypeDecl = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("invalid menu declaration `{id}`: {e}"))?;
    if !(1..=MAX_MENU_SLOTS).contains(&decl.slots) {
        return Err(format!(
            "menu `{id}`: `slots` {} must be in 1..={MAX_MENU_SLOTS}",
            decl.slots
        ));
    }
    if decl.data_slots > MAX_MENU_SLOTS {
        return Err(format!(
            "menu `{id}`: `data_slots` {} must be in 0..={MAX_MENU_SLOTS}",
            decl.data_slots
        ));
    }
    let mut seen_results = BTreeSet::new();
    for &r in &decl.results {
        if r >= decl.slots {
            return Err(format!(
                "menu `{id}`: result slot {r} out of bounds for {} slots",
                decl.slots
            ));
        }
        if !seen_results.insert(r) {
            return Err(format!("menu `{id}`: duplicate result slot {r}"));
        }
    }
    if let Some(c) = decl.crafting {
        if !matches!(c.size, 2 | 3) {
            return Err(format!(
                "menu `{id}`: `crafting.size` {} must be 2 or 3",
                c.size
            ));
        }
        let c_start = u32::from(c.grid);
        let c_end = c_start + u32::from(c.size) * u32::from(c.size);
        if c_end > u32::from(decl.slots) {
            return Err(format!(
                "menu `{id}`: crafting grid [{c_start}..{c_end}) exceeds {} slots",
                decl.slots
            ));
        }
        if c.result >= decl.slots {
            return Err(format!(
                "menu `{id}`: crafting result slot {} exceeds {} slots",
                c.result, decl.slots
            ));
        }
        if (c_start..c_end).contains(&u32::from(c.result)) {
            return Err(format!(
                "menu `{id}`: crafting result slot {} overlaps crafting grid",
                c.result
            ));
        }
        for &r in &decl.results {
            if r == c.result || (c_start..c_end).contains(&u32::from(r)) {
                return Err(format!(
                    "menu `{id}`: result slot {r} overlaps crafting slots"
                ));
            }
        }
    }
    if let Some(l) = decl.links {
        if l.count < 1 {
            return Err(format!("menu `{id}`: `links.count` must be >= 1"));
        }
        let l_start = u32::from(l.from);
        let l_end = l_start + u32::from(l.count);
        if l_end > u32::from(decl.slots) {
            return Err(format!(
                "menu `{id}`: links range [{l_start}..{l_end}) exceeds {} slots",
                decl.slots
            ));
        }
        for &r in &decl.results {
            if (l_start..l_end).contains(&u32::from(r)) {
                return Err(format!(
                    "menu `{id}`: result slot {r} overlaps links range [{l_start}..{l_end})"
                ));
            }
        }
        if let Some(c) = decl.crafting {
            if (l_start..l_end).contains(&u32::from(c.result)) {
                return Err(format!(
                    "menu `{id}`: crafting result slot {} overlaps links range",
                    c.result
                ));
            }
            let c_start = u32::from(c.grid);
            let c_end = c_start + u32::from(c.size) * u32::from(c.size);
            if c_start < l_end && l_start < c_end {
                return Err(format!(
                    "menu `{id}`: crafting grid [{c_start}..{c_end}) overlaps links range [{l_start}..{l_end})"
                ));
            }
        }
    }
    Ok(decl)
}

pub fn validate_fluid_decl(id: &str, json_bytes: &[u8]) -> Result<FluidDecl, String> {
    let decl: FluidDecl = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("invalid fluid declaration `{id}`: {e}"))?;
    if !FLUID_TEMPLATES.contains(&decl.template.as_str()) {
        return Err(format!(
            "fluid `{id}`: unsupported template `{}` (allowed: {FLUID_TEMPLATES:?})",
            decl.template
        ));
    }
    if let Some(l) = decl.light_level
        && l > 15
    {
        return Err(format!("fluid `{id}`: `light_level` {l} exceeds 15"));
    }
    if let Some(tr) = decl.tick_rate
        && tr < 1
    {
        return Err(format!("fluid `{id}`: `tick_rate` must be >= 1"));
    }
    if let Some(s) = decl.slope_find_distance
        && !(1..=8).contains(&s)
    {
        return Err(format!(
            "fluid `{id}`: `slope_find_distance` {s} must be in 1..=8"
        ));
    }
    if let Some(d) = decl.level_decrease_per_block
        && !(1..=7).contains(&d)
    {
        return Err(format!(
            "fluid `{id}`: `level_decrease_per_block` {d} must be in 1..=7"
        ));
    }
    if let Some(m) = decl.motion_scale
        && (!m.is_finite() || m < 0.0)
    {
        return Err(format!(
            "fluid `{id}`: `motion_scale` {m} must be finite and >= 0.0"
        ));
    }
    if let Some(er) = decl.explosion_resistance
        && (!er.is_finite() || er < 0.0)
    {
        return Err(format!(
            "fluid `{id}`: `explosion_resistance` {er} must be finite and >= 0.0"
        ));
    }
    if let Some(f) = decl.fall_distance_modifier
        && !f.is_finite()
    {
        return Err(format!(
            "fluid `{id}`: `fall_distance_modifier` must be finite"
        ));
    }
    if !is_id_like(&decl.still) || !is_id_like(&decl.flowing) {
        return Err(format!("fluid `{id}`: `still` and `flowing` must be `<namespace>:<path>`"));
    }
    if let Some(ov) = &decl.overlay
        && !is_id_like(ov)
    {
        return Err(format!("fluid `{id}`: `overlay` `{ov}` must be `<namespace>:<path>`"));
    }
    if let Some(b) = &decl.bucket
        && !is_id_like(b)
    {
        return Err(format!("fluid `{id}`: `bucket` `{b}` must be `<namespace>:<path>`"));
    }
    if let Some(blk) = &decl.block
        && !is_id_like(blk)
    {
        return Err(format!("fluid `{id}`: `block` `{blk}` must be `<namespace>:<path>`"));
    }
    Ok(decl)
}

fn contains_key_anywhere(val: &Value, needle: &str) -> bool {
    match val {
        Value::Object(map) => {
            if map.contains_key(needle) {
                return true;
            }
            map.values().any(|v| contains_key_anywhere(v, needle))
        }
        Value::Array(arr) => arr.iter().any(|v| contains_key_anywhere(v, needle)),
        _ => false,
    }
}

pub fn validate_loot_table_26_3(path: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val) {
        return Err(format!(
            "loot table `{path}` contains renamed legacy id `{old}`"
        ));
    }
    if contains_key_anywhere(val, "conditions") {
        return Err(format!(
            "loot table `{path}` uses legacy `conditions` array (MC 26.3 requires singular `condition`)"
        ));
    }
    let obj = val
        .as_object()
        .ok_or_else(|| format!("loot table `{path}` must be a JSON object"))?;
    if obj.contains_key("functions") {
        return Err(format!(
            "loot table `{path}` uses legacy root `functions` (MC 26.3 requires `modifier`)"
        ));
    }
    if let Some(modifier) = obj.get("modifier") {
        validate_loot_modifier_field(path, modifier)?;
    }
    if let Some(pools_val) = obj.get("pools") {
        let pools = pools_val
            .as_array()
            .ok_or_else(|| format!("loot table `{path}`: `pools` must be a JSON array"))?;
        for (idx, pool_val) in pools.iter().enumerate() {
            let pool = pool_val
                .as_object()
                .ok_or_else(|| format!("loot table `{path}`: pool[{idx}] must be a JSON object"))?;
            if pool.contains_key("functions") {
                return Err(format!(
                    "loot table `{path}`: pool[{idx}] uses legacy `functions` (use `modifier`)"
                ));
            }
            if let Some(rolls) = pool.get("rolls") {
                validate_number_provider(path, "rolls", rolls)?;
            }
            if let Some(bonus) = pool.get("bonus_rolls") {
                validate_number_provider(path, "bonus_rolls", bonus)?;
            }
            if let Some(cond) = pool.get("condition") {
                validate_loot_condition(path, cond)?;
            }
            if let Some(modifier) = pool.get("modifier") {
                validate_loot_modifier_field(path, modifier)?;
            }
            if let Some(entries_val) = pool.get("entries") {
                let entries = entries_val.as_array().ok_or_else(|| {
                    format!("loot table `{path}`: pool[{idx}].entries must be a JSON array")
                })?;
                for entry in entries {
                    validate_loot_entry(path, entry)?;
                }
            }
        }
    }
    Ok(())
}

fn validate_loot_entry(path: &str, entry_val: &Value) -> Result<(), String> {
    let entry = entry_val
        .as_object()
        .ok_or_else(|| format!("loot table `{path}`: loot entry must be a JSON object"))?;
    if entry.contains_key("functions") {
        return Err(format!(
            "loot table `{path}`: loot entry uses legacy `functions` (use `modifier`)"
        ));
    }
    let ty = entry
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("loot table `{path}`: loot entry missing string `type`"))?;
    if !is_namespaced_id(ty) {
        return Err(format!(
            "loot table `{path}`: loot entry `type` `{ty}` must be a namespaced id"
        ));
    }
    match ty {
        "minecraft:item" => {
            let name = entry.get("name").and_then(Value::as_str).ok_or_else(|| {
                format!("loot table `{path}`: `minecraft:item` entry requires string `name`")
            })?;
            if !is_namespaced_id(name) {
                return Err(format!(
                    "loot table `{path}`: `minecraft:item` entry `name` `{name}` is invalid"
                ));
            }
        }
        "minecraft:tag" => {
            if entry.contains_key("name") {
                return Err(format!(
                    "loot table `{path}`: `minecraft:tag` entry uses legacy `name` key"
                ));
            }
            let items = entry.get("items").ok_or_else(|| {
                format!("loot table `{path}`: `minecraft:tag` entry requires `items`")
            })?;
            match items {
                Value::String(s) => {
                    let Some(tag) = s.strip_prefix('#') else {
                        return Err(format!(
                            "loot table `{path}`: `minecraft:tag` string `items` `{s}` must start with `#`"
                        ));
                    };
                    if !is_namespaced_id(tag) {
                        return Err(format!(
                            "loot table `{path}`: `minecraft:tag` `items` tag `{s}` is invalid"
                        ));
                    }
                }
                Value::Array(arr) if !arr.is_empty() => {
                    for elem in arr {
                        let s = elem.as_str().ok_or_else(|| {
                            format!("loot table `{path}`: `minecraft:tag.items` must be strings")
                        })?;
                        if s.starts_with('#') || !is_namespaced_id(s) {
                            return Err(format!(
                                "loot table `{path}`: invalid `minecraft:tag.items` entry `{s}`"
                            ));
                        }
                    }
                }
                _ => {
                    return Err(format!(
                        "loot table `{path}`: `minecraft:tag.items` must be `#tag` or non-empty item array"
                    ));
                }
            }
        }
        "minecraft:loot_table" => {
            let value = entry.get("value").ok_or_else(|| {
                format!("loot table `{path}`: `minecraft:loot_table` entry requires `value`")
            })?;
            match value {
                Value::String(s) if is_namespaced_id(s) => {}
                Value::Object(_) => validate_loot_table_26_3(path, value)?,
                _ => {
                    return Err(format!(
                        "loot table `{path}`: `minecraft:loot_table.value` invalid"
                    ));
                }
            }
        }
        "minecraft:empty" => {}
        "minecraft:dynamic" => {
            let name = entry.get("name").and_then(Value::as_str).ok_or_else(|| {
                format!("loot table `{path}`: `minecraft:dynamic` entry requires `name`")
            })?;
            if !is_namespaced_id(name) {
                return Err(format!(
                    "loot table `{path}`: `minecraft:dynamic.name` `{name}` invalid"
                ));
            }
        }
        "minecraft:alternatives" | "minecraft:group" | "minecraft:sequence" => {
            let children = entry
                .get("children")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    format!("loot table `{path}`: composite entry `{ty}` requires `children`")
                })?;
            for child in children {
                validate_loot_entry(path, child)?;
            }
        }
        other => {
            return Err(format!(
                "loot table `{path}`: unknown loot entry type `{other}`"
            ));
        }
    }
    if let Some(cond) = entry.get("condition") {
        validate_loot_condition(path, cond)?;
    }
    if let Some(modifier) = entry.get("modifier") {
        validate_loot_modifier_field(path, modifier)?;
    }
    Ok(())
}

fn validate_loot_condition(path: &str, cond: &Value) -> Result<(), String> {
    match cond {
        Value::String(s) => {
            if !is_namespaced_id(s) {
                return Err(format!(
                    "loot table `{path}`: string condition `{s}` must be a namespaced id"
                ));
            }
            Ok(())
        }
        Value::Object(obj) => {
            if obj.contains_key("condition") {
                return Err(format!(
                    "loot table `{path}`: legacy condition object uses `condition` instead of `type`"
                ));
            }
            if obj.contains_key("functions") {
                return Err(format!(
                    "loot table `{path}`: condition object must not contain `functions`"
                ));
            }
            let ty = obj.get("type").and_then(Value::as_str).ok_or_else(|| {
                format!("loot table `{path}`: condition object missing string `type`")
            })?;
            if !is_namespaced_id(ty) {
                return Err(format!(
                    "loot table `{path}`: condition `type` `{ty}` must be a namespaced id"
                ));
            }
            match ty {
                "minecraft:all_of" | "minecraft:any_of" => {
                    let terms = obj.get("terms").and_then(Value::as_array).ok_or_else(|| {
                        format!("loot table `{path}`: `{ty}` condition requires `terms`")
                    })?;
                    for term in terms {
                        validate_loot_condition(path, term)?;
                    }
                }
                "minecraft:inverted" => {
                    let term = obj.get("term").ok_or_else(|| {
                        format!("loot table `{path}`: `minecraft:inverted` requires `term`")
                    })?;
                    validate_loot_condition(path, term)?;
                }
                "minecraft:entity_properties" => {
                    if let Some(pred) = obj.get("predicate").and_then(Value::as_object) {
                        validate_entity_predicate_26_3(path, pred)?;
                    }
                }
                "minecraft:damage_source_properties" => {
                    if let Some(pred) = obj.get("predicate").and_then(Value::as_object) {
                        for key in ["direct_entity", "source_entity"] {
                            if let Some(sub) = pred.get(key).and_then(Value::as_object) {
                                validate_entity_predicate_26_3(path, sub)?;
                            }
                        }
                    }
                }
                "minecraft:random_chance" => {
                    if let Some(chance) = obj.get("chance") {
                        validate_number_provider(path, "chance", chance)?;
                    }
                }
                "minecraft:value_check" => {
                    if let Some(val) = obj.get("value") {
                        validate_number_provider(path, "value", val)?;
                    }
                    if let Some(range) = obj.get("range").and_then(Value::as_object) {
                        if let Some(min) = range.get("min") {
                            validate_number_provider(path, "range.min", min)?;
                        }
                        if let Some(max) = range.get("max") {
                            validate_number_provider(path, "range.max", max)?;
                        }
                    }
                }
                _ => {}
            }
            Ok(())
        }
        _ => Err(format!(
            "loot table `{path}`: `condition` must be a predicate string or object with `type`"
        )),
    }
}

fn validate_entity_predicate_26_3(path: &str, pred: &Map<String, Value>) -> Result<(), String> {
    for key in pred.keys() {
        if key == "type" || key == "minecraft:type" {
            return Err(format!(
                "loot table `{path}`: entity predicate uses legacy `{key}` instead of `minecraft:entity_type`"
            ));
        }
        if LEGACY_ENTITY_PREDICATE_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "loot table `{path}`: entity predicate uses legacy unprefixed key `{key}`"
            ));
        }
        if key == "minecraft:type_specific" || key == "minecraft:type_specific/" {
            return Err(format!(
                "loot table `{path}`: entity predicate uses legacy `{key}`"
            ));
        }
    }
    for nested in ["minecraft:vehicle", "minecraft:passenger", "minecraft:targeted_entity"] {
        if let Some(sub) = pred.get(nested).and_then(Value::as_object) {
            validate_entity_predicate_26_3(path, sub)?;
        }
    }
    Ok(())
}

fn validate_loot_modifier_field(path: &str, val: &Value) -> Result<(), String> {
    match val {
        Value::Array(arr) => {
            for item in arr {
                validate_single_loot_modifier(path, item)?;
            }
            Ok(())
        }
        _ => validate_single_loot_modifier(path, val),
    }
}

fn validate_single_loot_modifier(path: &str, val: &Value) -> Result<(), String> {
    match val {
        Value::String(s) => {
            if !is_namespaced_id(s) {
                return Err(format!(
                    "loot table `{path}`: modifier reference `{s}` must be a namespaced id"
                ));
            }
            Ok(())
        }
        Value::Object(obj) => {
            if obj.contains_key("function") {
                return Err(format!(
                    "loot table `{path}`: legacy modifier object uses `function` instead of `type`"
                ));
            }
            let ty = obj.get("type").and_then(Value::as_str).ok_or_else(|| {
                format!("loot table `{path}`: modifier object missing string `type`")
            })?;
            if !is_namespaced_id(ty) {
                return Err(format!(
                    "loot table `{path}`: modifier `type` `{ty}` must be a namespaced id"
                ));
            }
            if let Some(funcs) = obj.get("functions") {
                if ty != "minecraft:sequence" {
                    return Err(format!(
                        "loot table `{path}`: modifier `{ty}` cannot contain `functions`"
                    ));
                }
                let arr = funcs.as_array().ok_or_else(|| {
                    format!("loot table `{path}`: `minecraft:sequence.functions` must be an array")
                })?;
                for child in arr {
                    validate_single_loot_modifier(path, child)?;
                }
            }
            if let Some(cond) = obj.get("condition") {
                validate_loot_condition(path, cond)?;
            }
            Ok(())
        }
        _ => Err(format!(
            "loot table `{path}`: modifier must be a string, object, or array of modifiers"
        )),
    }
}

fn validate_number_provider(path: &str, field: &str, val: &Value) -> Result<(), String> {
    match val {
        Value::Number(_) => Ok(()),
        Value::Object(obj) => {
            let ty = obj.get("type").and_then(Value::as_str).ok_or_else(|| {
                format!("loot table `{path}`: NumberProvider `{field}` object missing `type`")
            })?;
            if !is_namespaced_id(ty) {
                return Err(format!(
                    "loot table `{path}`: NumberProvider `{field}` `type` `{ty}` must be a namespaced id"
                ));
            }
            Ok(())
        }
        _ => Err(format!(
            "loot table `{path}`: NumberProvider `{field}` must be a number or typed provider object"
        )),
    }
}

pub fn validate_recipe_26_3(path: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val) {
        return Err(format!(
            "recipe `{path}` contains renamed legacy id `{old}`"
        ));
    }
    let obj = val
        .as_object()
        .ok_or_else(|| format!("recipe `{path}` must be a JSON object"))?;
    let recipe_type = obj
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("recipe `{path}` missing string `type`"))?;
    if !is_namespaced_id(recipe_type) {
        return Err(format!(
            "recipe `{path}`: `type` `{recipe_type}` must be a valid namespaced id"
        ));
    }

    if !recipe_type.starts_with("minecraft:") {
        return Ok(());
    }

    match recipe_type {
        "minecraft:crafting_shaped" => {
            let pattern = obj
                .get("pattern")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    format!("recipe `{path}`: shaped recipe requires `pattern` array")
                })?;
            if !(1..=3).contains(&pattern.len()) {
                return Err(format!(
                    "recipe `{path}`: shaped recipe `pattern` must have 1..=3 rows"
                ));
            }
            let mut row_strs: Vec<&str> = Vec::with_capacity(pattern.len());
            let mut expected_width: Option<usize> = None;
            let mut has_non_space = false;
            for (idx, row_val) in pattern.iter().enumerate() {
                let row = row_val.as_str().ok_or_else(|| {
                    format!("recipe `{path}`: shaped recipe `pattern[{idx}]` must be a string")
                })?;
                let width = row.chars().count();
                if !(1..=3).contains(&width) {
                    return Err(format!(
                        "recipe `{path}`: shaped recipe `pattern[{idx}]` width must be in 1..=3"
                    ));
                }
                match expected_width {
                    None => expected_width = Some(width),
                    Some(w) if w != width => {
                        return Err(format!(
                            "recipe `{path}`: shaped recipe `pattern` rows must have uniform width"
                        ));
                    }
                    Some(_) => {}
                }
                if row.chars().any(|c| c != ' ') {
                    has_non_space = true;
                }
                row_strs.push(row);
            }
            if !has_non_space {
                return Err(format!(
                    "recipe `{path}`: shaped recipe `pattern` must contain at least one symbol"
                ));
            }
            let key = obj
                .get("key")
                .and_then(Value::as_object)
                .ok_or_else(|| format!("recipe `{path}`: shaped recipe requires `key` object"))?;
            if key.is_empty() {
                return Err(format!(
                    "recipe `{path}`: shaped recipe `key` must not be empty"
                ));
            }
            let mut defined_keys: BTreeSet<char> = BTreeSet::new();
            for (k, ing) in key {
                let mut chars = k.chars();
                let ch = match (chars.next(), chars.next()) {
                    (Some(c), None) if c != ' ' => c,
                    _ => {
                        return Err(format!(
                            "recipe `{path}`: shaped recipe `key` symbol `{k}` must be a single non-space character"
                        ));
                    }
                };
                validate_vanilla_ingredient(path, &format!("key.{k}"), ing)?;
                defined_keys.insert(ch);
            }
            for row in row_strs {
                for ch in row.chars() {
                    if ch != ' ' && !defined_keys.contains(&ch) {
                        return Err(format!(
                            "recipe `{path}`: shaped recipe `pattern` references undefined key `{ch}`"
                        ));
                    }
                }
            }
            let result = obj
                .get("result")
                .ok_or_else(|| format!("recipe `{path}`: shaped recipe requires `result`"))?;
            validate_vanilla_result(path, result)?;
        }
        "minecraft:crafting_shapeless" => {
            let ingredients = obj
                .get("ingredients")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    format!("recipe `{path}`: shapeless recipe requires `ingredients` array")
                })?;
            if !(1..=9).contains(&ingredients.len()) {
                return Err(format!(
                    "recipe `{path}`: shapeless recipe `ingredients` count must be in 1..=9"
                ));
            }
            for (idx, ing) in ingredients.iter().enumerate() {
                validate_vanilla_ingredient(path, &format!("ingredients[{idx}]"), ing)?;
            }
            let result = obj
                .get("result")
                .ok_or_else(|| format!("recipe `{path}`: shapeless recipe requires `result`"))?;
            validate_vanilla_result(path, result)?;
        }
        "minecraft:smelting"
        | "minecraft:blasting"
        | "minecraft:smoking"
        | "minecraft:campfire_cooking"
        | "minecraft:stonecutting" => {
            let ing = obj
                .get("ingredient")
                .ok_or_else(|| format!("recipe `{path}`: `{recipe_type}` requires `ingredient`"))?;
            validate_vanilla_ingredient(path, "ingredient", ing)?;
            let result = obj
                .get("result")
                .ok_or_else(|| format!("recipe `{path}`: `{recipe_type}` requires `result`"))?;
            validate_vanilla_result(path, result)?;
        }
        "minecraft:smithing_transform" => {
            let base = obj.get("base").ok_or_else(|| {
                format!("recipe `{path}`: `minecraft:smithing_transform` requires `base`")
            })?;
            let addition = obj.get("addition").ok_or_else(|| {
                format!("recipe `{path}`: `minecraft:smithing_transform` requires `addition`")
            })?;
            validate_vanilla_ingredient(path, "base", base)?;
            validate_vanilla_ingredient(path, "addition", addition)?;
            if let Some(tpl) = obj.get("template") {
                validate_vanilla_ingredient(path, "template", tpl)?;
            }
            let result = obj.get("result").ok_or_else(|| {
                format!("recipe `{path}`: `minecraft:smithing_transform` requires `result`")
            })?;
            validate_vanilla_result(path, result)?;
        }
        "minecraft:smithing_trim" => {
            for field in ["template", "base", "addition"] {
                let ing = obj.get(field).ok_or_else(|| {
                    format!("recipe `{path}`: `minecraft:smithing_trim` requires `{field}`")
                })?;
                validate_vanilla_ingredient(path, field, ing)?;
            }
        }
        "minecraft:crafting_transmute" => {
            for field in ["input", "material"] {
                let ing = obj.get(field).ok_or_else(|| {
                    format!("recipe `{path}`: `minecraft:crafting_transmute` requires `{field}`")
                })?;
                validate_vanilla_ingredient(path, field, ing)?;
            }
            let result = obj.get("result").ok_or_else(|| {
                format!("recipe `{path}`: `minecraft:crafting_transmute` requires `result`")
            })?;
            validate_result_template(path, result, true)?;
        }
        _ => {
            if let Some(key) = obj.get("key").and_then(Value::as_object) {
                for (k, ing) in key {
                    validate_vanilla_ingredient(path, &format!("key.{k}"), ing)?;
                }
            }
            if let Some(ingredients) = obj.get("ingredients").and_then(Value::as_array) {
                for (idx, ing) in ingredients.iter().enumerate() {
                    validate_vanilla_ingredient(path, &format!("ingredients[{idx}]"), ing)?;
                }
            }
            for field in ["ingredient", "base", "addition", "template", "input", "material", "reagent"] {
                if let Some(ing) = obj.get(field) {
                    validate_vanilla_ingredient(path, field, ing)?;
                }
            }
            if let Some(result) = obj.get("result") {
                validate_vanilla_result(path, result)?;
            }
        }
    }
    Ok(())
}

fn validate_vanilla_ingredient(path: &str, field: &str, val: &Value) -> Result<(), String> {
    match val {
        // Horizon 9f42064 crafting.rs natively parses NeoForge compound/difference/intersection
        // and custom mod ingredient objects when keyed by `neoforge:ingredient_type` or `type`.
        Value::Object(ingredient)
            if ingredient
                .get("neoforge:ingredient_type")
                .or_else(|| ingredient.get("type"))
                .and_then(Value::as_str)
                .is_some_and(|kind| !kind.starts_with("minecraft:") && is_namespaced_id(kind)) =>
        {
            let kind = ingredient
                .get("neoforge:ingredient_type")
                .or_else(|| ingredient.get("type"))
                .and_then(Value::as_str)
                .unwrap();
            match kind {
                "neoforge:difference" => {
                    let base = ingredient.get("base").ok_or_else(|| {
                        format!("recipe `{path}`: `{field}` `neoforge:difference` missing `base`")
                    })?;
                    let sub = ingredient.get("subtracted").ok_or_else(|| {
                        format!(
                            "recipe `{path}`: `{field}` `neoforge:difference` missing `subtracted`"
                        )
                    })?;
                    validate_vanilla_ingredient(path, &format!("{field}.base"), base)?;
                    validate_vanilla_ingredient(path, &format!("{field}.subtracted"), sub)?;
                }
                "neoforge:compound" | "neoforge:intersection" => {
                    let subs = ingredient
                        .get("children")
                        .or_else(|| ingredient.get("ingredients"))
                        .and_then(Value::as_array)
                        .ok_or_else(|| {
                            format!(
                                "recipe `{path}`: `{field}` `{kind}` requires `children`/`ingredients` array"
                            )
                        })?;
                    for (idx, sub) in subs.iter().enumerate() {
                        validate_vanilla_ingredient(path, &format!("{field}[{idx}]"), sub)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        Value::String(s) => {
            if let Some(tag) = s.strip_prefix('#') {
                if !is_namespaced_id(tag) {
                    return Err(format!(
                        "recipe `{path}`: ingredient `{field}` tag `{s}` is not a valid namespaced id"
                    ));
                }
            } else if !is_namespaced_id(s) {
                return Err(format!(
                    "recipe `{path}`: ingredient `{field}` `{s}` is not a valid namespaced id"
                ));
            }
            Ok(())
        }
        Value::Array(arr) => {
            if arr.is_empty() {
                return Err(format!(
                    "recipe `{path}`: ingredient `{field}` array must not be empty"
                ));
            }
            for elem in arr {
                let s = elem.as_str().ok_or_else(|| {
                    format!(
                        "recipe `{path}`: ingredient `{field}` array elements must be bare item id strings"
                    )
                })?;
                if s.starts_with('#') || !is_namespaced_id(s) {
                    return Err(format!(
                        "recipe `{path}`: ingredient `{field}` array item `{s}` invalid in MC 26.3"
                    ));
                }
            }
            Ok(())
        }
        _ => Err(format!(
            "recipe `{path}`: ingredient `{field}` must be a string, `#tag` string, array of item strings, or NeoForge custom ingredient object"
        )),
    }
}

fn validate_vanilla_result(path: &str, val: &Value) -> Result<(), String> {
    validate_result_template(path, val, false)
}

fn validate_result_template(
    path: &str,
    val: &Value,
    preserve_input_item: bool,
) -> Result<(), String> {
    match val {
        Value::String(s) => {
            if !is_namespaced_id(s) {
                return Err(format!(
                    "recipe `{path}`: string `result` `{s}` is not a valid namespaced id"
                ));
            }
            Ok(())
        }
        Value::Object(obj) => {
            if obj.contains_key("item") {
                return Err(format!(
                    "recipe `{path}`: `result` uses legacy `item` key (MC 26.3 requires `id`)"
                ));
            }
            match obj.get("id") {
                Some(Value::String(id)) if is_namespaced_id(id) => {}
                Some(id) => return Err(format!("recipe `{path}`: invalid `result.id` `{id}`")),
                None if preserve_input_item => {}
                None => return Err(format!("recipe `{path}`: `result` object missing string `id`")),
            }
            if let Some(count) = obj.get("count")
                && !count.as_u64().is_some_and(|c| (1..=99).contains(&c))
            {
                return Err(format!(
                    "recipe `{path}`: `result.count` must be an integer in 1..=99"
                ));
            }
            Ok(())
        }
        _ => Err(format!(
            "recipe `{path}`: `result` must be an object with `id` or a namespaced string"
        )),
    }
}

pub fn validate_worldgen_feature_26_3(path: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val) {
        return Err(format!(
            "worldgen feature `{path}` contains renamed legacy id `{old}`"
        ));
    }
    let obj = val
        .as_object()
        .ok_or_else(|| format!("worldgen feature `{path}` must be a JSON object"))?;
    let ty = obj
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("worldgen feature `{path}` missing string `type`"))?;
    if !is_namespaced_id(ty) {
        return Err(format!(
            "worldgen feature `{path}`: `type` `{ty}` must be a namespaced id"
        ));
    }
    Ok(())
}

pub fn validate_worldgen_placed_feature(path: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val) {
        return Err(format!(
            "placed feature `{path}` contains renamed legacy id `{old}`"
        ));
    }
    let obj = val
        .as_object()
        .ok_or_else(|| format!("placed feature `{path}` must be a JSON object"))?;
    let feat = obj
        .get("feature")
        .ok_or_else(|| format!("placed feature `{path}` missing `feature`"))?;
    match feat {
        Value::String(s) if is_namespaced_id(s) => {}
        Value::Object(_) => validate_worldgen_feature_26_3(path, feat)?,
        _ => {
            return Err(format!(
                "placed feature `{path}`: invalid `feature` value"
            ));
        }
    }
    let placement = obj
        .get("placement")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("placed feature `{path}` missing `placement` array"))?;
    for (idx, step) in placement.iter().enumerate() {
        let p_ty = step
            .as_object()
            .and_then(|m| m.get("type"))
            .and_then(Value::as_str)
            .ok_or_else(|| {
                format!("placed feature `{path}`: `placement[{idx}]` missing string `type`")
            })?;
        if p_ty == "minecraft:dimension_origin" || !is_namespaced_id(p_ty) {
            return Err(format!(
                "placed feature `{path}`: `placement[{idx}].type` `{p_ty}` is invalid"
            ));
        }
    }
    Ok(())
}

pub fn validate_worldgen_structure_set(path: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val) {
        return Err(format!(
            "structure_set `{path}` contains renamed legacy id `{old}`"
        ));
    }
    let obj = val
        .as_object()
        .ok_or_else(|| format!("structure_set `{path}` must be a JSON object"))?;
    let structures = obj
        .get("structures")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .ok_or_else(|| format!("structure_set `{path}` missing non-empty `structures` array"))?;
    for (idx, entry) in structures.iter().enumerate() {
        let s_id = entry
            .as_object()
            .and_then(|m| m.get("structure"))
            .and_then(Value::as_str)
            .ok_or_else(|| format!("structure_set `{path}`: `structures[{idx}]` missing `structure`"))?;
        if !is_namespaced_id(s_id) {
            return Err(format!(
                "structure_set `{path}`: `structures[{idx}].structure` `{s_id}` is invalid"
            ));
        }
    }
    let placement = obj
        .get("placement")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("structure_set `{path}` missing `placement` object"))?;
    let p_ty = placement
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("structure_set `{path}` missing string `placement.type`"))?;
    if !matches!(p_ty, "minecraft:random_spread" | "minecraft:concentric_rings") {
        return Err(format!(
            "structure_set `{path}` has unsupported `placement.type` `{p_ty}`"
        ));
    }
    Ok(())
}

pub fn validate_biome_modifier(path: &str, val: &Value) -> Result<(), String> {
    if let Some(old) = contains_renamed_legacy_id(val) {
        return Err(format!(
            "biome modifier `{path}` contains renamed legacy id `{old}`"
        ));
    }
    let obj = val
        .as_object()
        .ok_or_else(|| format!("biome modifier `{path}` must be a JSON object"))?;
    let ty = obj
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("biome modifier `{path}` missing string `type`"))?;
    let kind = ty
        .strip_prefix("neoforge:")
        .or_else(|| ty.strip_prefix("forge:"))
        .ok_or_else(|| {
            format!("biome modifier `{path}`: `type` `{ty}` must start with `neoforge:` or `forge:`")
        })?;
    if !matches!(
        kind,
        "none"
            | "add_features"
            | "remove_features"
            | "add_spawns"
            | "remove_spawns"
            | "add_spawn_costs"
            | "remove_spawn_costs"
    ) {
        return Err(format!(
            "biome modifier `{path}`: unsupported biome modifier type `{ty}`"
        ));
    }
    if kind == "add_features" {
        if !obj.contains_key("biomes") || !obj.contains_key("features") {
            return Err(format!(
                "biome modifier `{path}`: `add_features` requires `biomes` and `features`"
            ));
        }
        let step = obj.get("step").and_then(Value::as_str).ok_or_else(|| {
            format!("biome modifier `{path}`: `add_features` requires string `step`")
        })?;
        if !WORLDGEN_STEPS.contains(&step) {
            return Err(format!(
                "biome modifier `{path}`: invalid `step` `{step}`"
            ));
        }
    }
    Ok(())
}
