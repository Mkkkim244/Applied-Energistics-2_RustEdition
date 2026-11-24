//! Bridges AE2's pure-Rust domain models (`mk_acl::domain` shared identity) onto the
//! `mk_acl` runtime bus, Curio accessories, `IndexedStoragePort`, `PatternCraftable`,
//! `Ae2AddonRegistry`, and Horizon `ItemStack` <-> NBT conversion helpers.

use std::sync::{OnceLock, RwLock};

use horizon_client::mod_api::{Compound, ItemStack as HorizonItemStack, Tag};

use crate::domain::acl::accessories::{AccessoryInventory, SoulboundContract};
use crate::domain::acl::automation::{
    IndexedStoragePort, PatternCraftState, PatternCraftable,
};
use crate::domain::acl::engine::{Identifier, ItemStack as DomainStack};
use crate::domain::acl::resource::{Quantity, ResourceKey};
use crate::domain::addon_spi::Ae2AddonRegistry;
use crate::domain::bootstrap_into_acl_bus;
use crate::domain::contracts::{Actionable, RedstoneSignalState};
use crate::domain::crafting_cpu::PatternProviderState;
use crate::domain::pattern_encoder::EncodedPattern;
use crate::domain::storage_cells::{AeKey, MeStorageNetwork};
use crate::domain::tools_wireless::WirelessTerminalState;

/// Global addon extension registry exposed across Horizon Trait Mods (`Applied Mekanistics`,
/// `MEGA Cells`, `Applied Botanics`, etc.).
pub fn addon_registry() -> &'static RwLock<Ae2AddonRegistry> {
    static REG: OnceLock<RwLock<Ae2AddonRegistry>> = OnceLock::new();
    REG.get_or_init(|| RwLock::new(Ae2AddonRegistry::new()))
}

/// Registers `#c:*` / `#ae2:*` tags and `ae2:guide` knowledge shell onto `mk_acl::bus()`.
pub fn bootstrap_acl() {
    if let Ok(mut bus) = mk_acl::bus().write() {
        bootstrap_into_acl_bus(&mut bus);
    }
    let _ = addon_registry();
}

pub fn json_value_to_nbt_tag(val: &serde_json::Value) -> Tag {
    match val {
        serde_json::Value::Null => Tag::Byte(0),
        serde_json::Value::Bool(b) => Tag::Byte(if *b { 1 } else { 0 }),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if let Ok(i32_v) = i32::try_from(i) {
                    Tag::Int(i32_v)
                } else {
                    Tag::Long(i)
                }
            } else if let Some(u) = n.as_u64() {
                if let Ok(i64_v) = i64::try_from(u) {
                    Tag::Long(i64_v)
                } else {
                    Tag::String(u.to_string().as_str().into())
                }
            } else {
                Tag::Double(n.as_f64().unwrap_or(0.0).to_bits())
            }
        }
        serde_json::Value::String(s) => Tag::String(s.as_str().into()),
        serde_json::Value::Array(arr) => {
            Tag::List(arr.iter().map(json_value_to_nbt_tag).collect())
        }
        serde_json::Value::Object(obj) => {
            let mut map = Compound::new();
            for (k, v) in obj {
                map.insert(k.as_str().into(), json_value_to_nbt_tag(v));
            }
            Tag::Compound(map)
        }
    }
}

pub fn nbt_tag_to_json_value(tag: &Tag) -> serde_json::Value {
    match tag {
        Tag::End => serde_json::Value::Null,
        Tag::Byte(b) => serde_json::json!(*b),
        Tag::Short(s) => serde_json::json!(*s),
        Tag::Int(i) => serde_json::json!(*i),
        Tag::Long(l) => serde_json::json!(*l),
        Tag::Float(bits) => serde_json::json!(f32::from_bits(*bits)),
        Tag::Double(bits) => serde_json::json!(f64::from_bits(*bits)),
        Tag::ByteArray(bytes) => serde_json::json!(bytes),
        Tag::String(s) => serde_json::Value::String(s.to_string_lossy()),
        Tag::List(items) => {
            serde_json::Value::Array(items.iter().map(nbt_tag_to_json_value).collect())
        }
        Tag::Compound(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                out.insert(k.to_string_lossy(), nbt_tag_to_json_value(v));
            }
            serde_json::Value::Object(out)
        }
        Tag::IntArray(arr) => serde_json::json!(arr),
        Tag::LongArray(arr) => serde_json::json!(arr),
    }
}

pub fn domain_stack_to_horizon_stack(stack: &DomainStack) -> HorizonItemStack {
    let mut hstack = HorizonItemStack::new(stack.item_id.as_str(), stack.count);
    if !stack.payload.is_empty() {
        let mut map = Compound::new();
        for (k, v) in &stack.payload {
            map.insert(k.as_str().into(), json_value_to_nbt_tag(v));
        }
        hstack
            .data_mut()
            .set_other("minecraft:custom_data", Some(Tag::Compound(map)));
        hstack.tidy();
    }
    hstack
}

pub fn horizon_stack_to_domain_stack(stack: &HorizonItemStack) -> DomainStack {
    let mut out = DomainStack::new(Identifier::unchecked(stack.item.as_ref()), stack.count);
    if let Some(custom) = stack.custom_data() {
        for (k, v) in custom {
            out.payload.insert(k.to_string_lossy(), nbt_tag_to_json_value(v));
        }
    }
    out
}

/// Equips a handheld Wireless Terminal into the player's shared `mk_acl` `Curio` accessory slot.
pub fn equip_wireless_terminal_curio(
    terminal: &WirelessTerminalState,
    inv: &mut AccessoryInventory,
    soulbound: Option<SoulboundContract>,
) -> Result<usize, String> {
    terminal.equip_into_acl_accessories(inv, soulbound)
}

/// Cross-mod bridge: queries or extracts/inserts keys into an ME Network via `mk_acl::automation::IndexedStoragePort`.
pub fn bridge_storage_bus_port(
    network: &mut MeStorageNetwork,
    key: ResourceKey,
    amount: u128,
    insert: bool,
    mode: Actionable,
) -> Quantity {
    let sim = mode == Actionable::Simulate;
    if insert {
        network.insert_key(key, Quantity::new(amount), sim)
    } else {
        network.extract_key(&key, Quantity::new(amount), sim)
    }
}

/// Cross-mod bridge: dispatches an AE2 processing pattern onto any external `mk_acl::automation::PatternCraftable`
/// (e.g. Botania Runic Altar or Astral Sorcery Starlight Crafting Altar).
pub fn bridge_pattern_provider_craftable(
    provider: &mut PatternProviderState,
    pattern: &EncodedPattern,
    craftable: &mut dyn PatternCraftable,
    signal: RedstoneSignalState,
) -> Result<u64, &'static str> {
    provider.dispatch_to_craftable(pattern, craftable, signal)
}

pub fn bridge_craftable_state(craftable: &dyn PatternCraftable) -> PatternCraftState {
    craftable.poll_state()
}

pub fn aekey_to_resource(key: &AeKey) -> ResourceKey {
    key.to_resource_key()
}
