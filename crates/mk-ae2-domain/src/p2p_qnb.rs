//! Memory Card configuration, 6-type P2P Tunnels (ME / Redstone / Item / Fluid / FE / Light),
//! and cross-dimension Quantum Network Bridge validated via `mk_acl::multiblock` (`p2p_qnb.rs`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::acl::automation::IndexedStoragePort;
use super::acl::engine::{BlockPos, DimensionId, Identifier, WorldAccess};
use super::acl::materials::TagRegistry;
use super::acl::multiblock::{BlockMatcher, StructureBlueprint};
use super::acl::resource::Quantity;
use super::channels::P2pMeLink;
use super::contracts::{AEColor, Actionable, Ae2Effect, PowerConfig};
use super::energy_grid::{EnergyGrid, MAE_PER_AE, fe_to_mae, mae_to_fe};
use super::grid_graph::{GridGraph, GridId, GridNodeId};
use super::storage_cells::AeKey;

/// All 6 AE2 Peer-to-Peer tunnel transport modalities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum P2pTunnelKind {
    Me,
    Redstone,
    Item,
    Fluid,
    Fe,
    Light,
}

impl P2pTunnelKind {
    pub fn tunnel_id(self) -> Identifier {
        Identifier::unchecked(match self {
            Self::Me => "ae2:me_p2p_tunnel",
            Self::Redstone => "ae2:redstone_p2p_tunnel",
            Self::Item => "ae2:item_p2p_tunnel",
            Self::Fluid => "ae2:fluid_p2p_tunnel",
            Self::Fe => "ae2:fe_p2p_tunnel",
            Self::Light => "ae2:light_p2p_tunnel",
        })
    }

    /// Maps canonical attunement items to their corresponding P2P tunnel type.
    pub fn attune_from_item(item_id: &Identifier) -> Option<Self> {
        let s = item_id.as_str();
        if (s.starts_with("ae2:") && s.ends_with("_cable"))
            || matches!(s, "ae2:me_p2p_tunnel" | "ae2:controller")
        {
            return Some(Self::Me);
        }
        match s {
            "minecraft:redstone"
            | "minecraft:redstone_torch"
            | "minecraft:repeater"
            | "minecraft:comparator"
            | "ae2:redstone_p2p_tunnel" => Some(Self::Redstone),
            "minecraft:hopper"
            | "minecraft:chest"
            | "ae2:interface"
            | "ae2:item_p2p_tunnel" => Some(Self::Item),
            "minecraft:bucket"
            | "minecraft:water_bucket"
            | "minecraft:lava_bucket"
            | "minecraft:milk_bucket"
            | "minecraft:glass_bottle"
            | "ae2:sky_stone_tank"
            | "ae2:fluid_p2p_tunnel" => Some(Self::Fluid),
            "ae2:energy_acceptor"
            | "ae2:energy_cell"
            | "ae2:dense_energy_cell"
            | "ae2:fe_p2p_tunnel"
            | "minecraft:redstone_block" => Some(Self::Fe),
            "minecraft:torch"
            | "minecraft:glowstone"
            | "minecraft:glowstone_dust"
            | "minecraft:lantern"
            | "minecraft:soul_lantern"
            | "ae2:quartz_fixture"
            | "ae2:quartz_vibrant_glass"
            | "ae2:light_p2p_tunnel" => Some(Self::Light),
            _ => None,
        }
    }
}

/// Handheld Memory Card storing either a P2P link frequency or device settings snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCardState {
    pub stored_source: Option<Identifier>,
    pub p2p_frequency: Option<u64>,
    pub custom_name: Option<String>,
    pub settings: BTreeMap<String, String>,
}

impl MemoryCardState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn copy_p2p_input(&mut self, kind: P2pTunnelKind, frequency: u64) {
        self.stored_source = Some(kind.tunnel_id());
        self.p2p_frequency = Some(frequency);
        self.settings.clear();
    }

    pub fn paste_p2p_output(&self, expected_kind: P2pTunnelKind) -> Option<u64> {
        let freq = self.p2p_frequency?;
        if self.stored_source.as_ref() == Some(&expected_kind.tunnel_id()) {
            Some(freq)
        } else {
            None
        }
    }

    pub fn copy_settings(
        &mut self,
        source: Identifier,
        settings: BTreeMap<String, String>,
        custom_name: Option<String>,
    ) {
        self.stored_source = Some(source);
        self.p2p_frequency = None;
        self.settings = settings;
        self.custom_name = custom_name;
    }

    pub fn paste_settings(&self, expected_source: &Identifier) -> Option<&BTreeMap<String, String>> {
        if self.stored_source.as_ref() == Some(expected_source) && self.p2p_frequency.is_none() {
            Some(&self.settings)
        } else {
            None
        }
    }

    pub fn clear(&mut self) {
        self.stored_source = None;
        self.p2p_frequency = None;
        self.custom_name = None;
        self.settings.clear();
    }

    /// 4-color hex visual indicator matching AE2's top 4 dye bands on P2P tunnels & Memory Cards.
    pub const fn frequency_colors(freq: u64) -> [AEColor; 4] {
        let d = AEColor::DYES;
        [
            d[((freq >> 12) & 0xF) as usize],
            d[((freq >> 8) & 0xF) as usize],
            d[((freq >> 4) & 0xF) as usize],
            d[(freq & 0xF) as usize],
        ]
    }
}

/// Registered P2P endpoint on a carrier ME network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct P2pTunnelEndpoint {
    pub node_id: GridNodeId,
    pub carrier_grid: GridId,
    pub kind: P2pTunnelKind,
    pub frequency: u64,
    pub is_input: bool,
    pub active: bool,
    pub round_robin_cursor: usize,
}

/// Coordinates pairing, signal forwarding, zero-loss item/fluid routing, and 5%-taxed FE P2P.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct P2pNetworkRouter {
    pub endpoints: BTreeMap<GridNodeId, P2pTunnelEndpoint>,
    next_frequency: u64,
}

impl Default for P2pNetworkRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl P2pNetworkRouter {
    pub fn new() -> Self {
        Self {
            endpoints: BTreeMap::new(),
            next_frequency: 1,
        }
    }

    pub fn allocate_frequency(&mut self) -> u64 {
        loop {
            let f = self.next_frequency.max(1);
            self.next_frequency = f.wrapping_add(1).max(1);
            if !self.endpoints.values().any(|e| e.frequency == f) {
                return f;
            }
        }
    }

    pub fn register_endpoint(&mut self, endpoint: P2pTunnelEndpoint) {
        self.endpoints.insert(endpoint.node_id, endpoint);
    }

    pub fn unregister_endpoint(&mut self, node_id: GridNodeId) -> Option<P2pTunnelEndpoint> {
        self.endpoints.remove(&node_id)
    }

    pub fn attune_endpoint(&mut self, node_id: GridNodeId, item_id: &Identifier) -> Option<P2pTunnelKind> {
        let new_kind = P2pTunnelKind::attune_from_item(item_id)?;
        let ep = self.endpoints.get_mut(&node_id)?;
        ep.kind = new_kind;
        Some(new_kind)
    }

    pub fn link_input_to_memory_card(
        &mut self,
        node_id: GridNodeId,
        card: &mut MemoryCardState,
    ) -> Option<u64> {
        let needs_freq = self
            .endpoints
            .get(&node_id)
            .is_some_and(|e| e.frequency == 0);
        let allocated = if needs_freq {
            self.allocate_frequency()
        } else {
            0
        };
        let ep = self.endpoints.get_mut(&node_id)?;
        ep.is_input = true;
        if ep.frequency == 0 {
            ep.frequency = allocated;
        }
        card.copy_p2p_input(ep.kind, ep.frequency);
        Some(ep.frequency)
    }

    pub fn link_output_from_memory_card(
        &mut self,
        node_id: GridNodeId,
        card: &MemoryCardState,
    ) -> Result<u64, &'static str> {
        let Some(ep) = self.endpoints.get_mut(&node_id) else {
            return Err("unknown P2P tunnel endpoint");
        };
        let Some(freq) = card.paste_p2p_output(ep.kind) else {
            return Err("memory card has no matching P2P frequency");
        };
        ep.is_input = false;
        ep.frequency = freq;
        Ok(freq)
    }

    fn bound_outputs(&self, input_node: GridNodeId, expected_kind: P2pTunnelKind) -> Vec<GridNodeId> {
        let Some(inp) = self.endpoints.get(&input_node) else {
            return Vec::new();
        };
        if !inp.is_input || inp.kind != expected_kind || !inp.active || inp.frequency == 0 {
            return Vec::new();
        }
        self.endpoints
            .values()
            .filter(|out| {
                !out.is_input
                    && out.kind == expected_kind
                    && out.frequency == inp.frequency
                    && out.carrier_grid == inp.carrier_grid
                    && out.active
            })
            .map(|out| out.node_id)
            .collect()
    }

    /// Exports active ME P2P pairs for consumption by `channels::solve_grid_channels`.
    pub fn active_me_links(&self) -> Vec<P2pMeLink> {
        let mut links = Vec::new();
        for inp in self.endpoints.values() {
            if !inp.is_input || inp.kind != P2pTunnelKind::Me || inp.frequency == 0 {
                continue;
            }
            for out in self.endpoints.values() {
                if !out.is_input
                    && out.kind == P2pTunnelKind::Me
                    && out.frequency == inp.frequency
                    && out.carrier_grid == inp.carrier_grid
                {
                    links.push(P2pMeLink {
                        input: inp.node_id,
                        output: out.node_id,
                        carrier_online: inp.active && out.active,
                    });
                }
            }
        }
        links
    }

    pub fn propagate_redstone(&self, input_node: GridNodeId, power: u8) -> Vec<(GridNodeId, u8)> {
        let clamped = power.min(15);
        self.bound_outputs(input_node, P2pTunnelKind::Redstone)
            .into_iter()
            .map(|out| (out, clamped))
            .collect()
    }

    pub fn propagate_light(&self, input_node: GridNodeId, light_level: u8) -> Vec<(GridNodeId, u8)> {
        let clamped = light_level.min(15);
        self.bound_outputs(input_node, P2pTunnelKind::Light)
            .into_iter()
            .map(|out| (out, clamped))
            .collect()
    }

    /// Round-robins items across active Item P2P outputs with zero loss.
    pub fn transfer_items(
        &mut self,
        input_node: GridNodeId,
        key: AeKey,
        amount: u128,
        output_ports: &mut BTreeMap<GridNodeId, &mut dyn IndexedStoragePort>,
        mode: Actionable,
    ) -> u128 {
        if amount == 0 {
            return 0;
        }
        let outputs = self.bound_outputs(input_node, P2pTunnelKind::Item);
        if outputs.is_empty() {
            return 0;
        }
        let start = self
            .endpoints
            .get(&input_node)
            .map_or(0, |e| e.round_robin_cursor % outputs.len());

        let mut remaining = amount;
        let mut moved = 0u128;
        let simulate = mode == Actionable::Simulate;
        let mut next_cursor = start;

        for offset in 0..outputs.len() {
            if remaining == 0 {
                break;
            }
            let idx = (start + offset) % outputs.len();
            let out_id = outputs[idx];
            if let Some(port) = output_ports.get_mut(&out_id) {
                let put = port
                    .insert_key(key.resource.clone(), Quantity::new(remaining), simulate)
                    .0;
                if put > 0 {
                    moved += put;
                    remaining -= put;
                    next_cursor = (idx + 1) % outputs.len();
                }
            }
        }

        if mode == Actionable::Modulate
            && moved > 0
            && let Some(inp) = self.endpoints.get_mut(&input_node)
        {
            inp.round_robin_cursor = next_cursor;
        }
        moved
    }

    /// Round-robins fluids across active Fluid P2P outputs with zero loss.
    pub fn transfer_fluid(
        &mut self,
        input_node: GridNodeId,
        fluid_key: AeKey,
        amount_mb: u128,
        output_ports: &mut BTreeMap<GridNodeId, &mut dyn IndexedStoragePort>,
        mode: Actionable,
    ) -> u128 {
        if amount_mb == 0 {
            return 0;
        }
        let outputs = self.bound_outputs(input_node, P2pTunnelKind::Fluid);
        if outputs.is_empty() {
            return 0;
        }
        let start = self
            .endpoints
            .get(&input_node)
            .map_or(0, |e| e.round_robin_cursor % outputs.len());

        let mut remaining = amount_mb;
        let mut moved = 0u128;
        let simulate = mode == Actionable::Simulate;
        let mut next_cursor = start;

        for offset in 0..outputs.len() {
            if remaining == 0 {
                break;
            }
            let idx = (start + offset) % outputs.len();
            let out_id = outputs[idx];
            if let Some(port) = output_ports.get_mut(&out_id) {
                let put = port
                    .insert_key(fluid_key.resource.clone(), Quantity::new(remaining), simulate)
                    .0;
                if put > 0 {
                    moved += put;
                    remaining -= put;
                    next_cursor = (idx + 1) % outputs.len();
                }
            }
        }

        if mode == Actionable::Modulate
            && moved > 0
            && let Some(inp) = self.endpoints.get_mut(&input_node)
        {
            inp.round_robin_cursor = next_cursor;
        }
        moved
    }

    /// Transfers FE through FE P2P outputs while charging the carrier grid's 5% AE transport tax.
    /// Returns `(delivered_fe, tax_paid_mae)`.
    pub fn transfer_fe(
        &mut self,
        input_node: GridNodeId,
        amount_fe: u128,
        output_buffers: &mut BTreeMap<GridNodeId, u128>,
        carrier_energy: &mut EnergyGrid,
        cfg: &PowerConfig,
        mode: Actionable,
    ) -> (u128, u128) {
        if amount_fe == 0 {
            return (0, 0);
        }
        let outputs = self.bound_outputs(input_node, P2pTunnelKind::Fe);
        if outputs.is_empty() {
            return (0, 0);
        }

        let full_tax_mae = (fe_to_mae(amount_fe, cfg).saturating_mul(5)) / 100;
        let avail_mae = carrier_energy.extract_power(full_tax_mae.max(1), Actionable::Simulate);

        let delivered_fe = if full_tax_mae == 0 || avail_mae >= full_tax_mae {
            amount_fe
        } else {
            mae_to_fe((avail_mae.saturating_mul(100)) / 5, cfg).min(amount_fe)
        };
        if delivered_fe == 0 {
            return (0, 0);
        }

        let tax_mae = (fe_to_mae(delivered_fe, cfg).saturating_mul(5)) / 100;
        let actual_tax = if tax_mae > 0 {
            carrier_energy.extract_power(tax_mae, mode)
        } else {
            0
        };

        if mode == Actionable::Modulate {
            let count = outputs.len() as u128;
            let share = delivered_fe / count;
            let mut rem = delivered_fe % count;
            for out_id in outputs {
                let extra = if rem > 0 {
                    rem -= 1;
                    1
                } else {
                    0
                };
                *output_buffers.entry(out_id).or_insert(0) += share + extra;
            }
        }

        (delivered_fe, actual_tax)
    }
}

fn quantum_ring_legend() -> BTreeMap<char, (BlockMatcher, Option<String>)> {
    let mut legend = BTreeMap::new();
    legend.insert(
        'R',
        (
            BlockMatcher::Exact(Identifier::unchecked("ae2:quantum_ring")),
            Some("ring".into()),
        ),
    );
    legend.insert(
        'L',
        (
            BlockMatcher::Exact(Identifier::unchecked("ae2:quantum_link")),
            Some("chamber".into()),
        ),
    );
    legend
}

/// 8-block vertical Quantum Network Bridge blueprint (`allow_rotation = true` covers X-Y and Z-Y).
pub fn quantum_ring_blueprint_vertical() -> StructureBlueprint {
    let legend = quantum_ring_legend();
    StructureBlueprint::from_ascii_layers(
        Identifier::unchecked("ae2:quantum_bridge_vertical"),
        'L',
        &legend,
        &[&["RRR"], &["RLR"], &["RRR"]],
        true,
    )
    .expect("valid vertical quantum ring blueprint")
}

/// 8-block horizontal X-Z Quantum Network Bridge blueprint.
pub fn quantum_ring_blueprint_horizontal() -> StructureBlueprint {
    let legend = quantum_ring_legend();
    StructureBlueprint::from_ascii_layers(
        Identifier::unchecked("ae2:quantum_bridge_horizontal"),
        'L',
        &legend,
        &[&["RRR", "RLR", "RRR"]],
        false,
    )
    .expect("valid horizontal quantum ring blueprint")
}

/// Single Quantum Link Chamber + 8-ring multiblock endpoint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuantumBridgeEndpoint {
    pub node_id: GridNodeId,
    pub dim: DimensionId,
    pub center_pos: BlockPos,
    pub ring_formed: bool,
    pub singularity_id: Option<u64>,
    pub has_local_power: bool,
}

/// Manages Quantum Entangled Singularity pairing, 22 AE/t local tax, multiblock formation,
/// cross-dimension `GridGraph` edge syncing, and chunk-loading ticket lifecycle.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuantumBridgeRegistry {
    pub endpoints: BTreeMap<GridNodeId, QuantumBridgeEndpoint>,
    pub linked_pairs: BTreeSet<(GridNodeId, GridNodeId)>,
}

impl QuantumBridgeRegistry {
    pub const IDLE_POWER_TAX_MAE_PER_TICK: u128 = 22 * MAE_PER_AE;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn create_entangled_pair(seed: u64) -> (u64, u64) {
        let freq = if seed == 0 { 1 } else { seed };
        (freq, freq)
    }

    pub fn validate_ring(
        &mut self,
        node_id: GridNodeId,
        world: &dyn WorldAccess,
        tags: &TagRegistry,
    ) -> bool {
        let Some(ep) = self.endpoints.get_mut(&node_id) else {
            return false;
        };
        let vert = quantum_ring_blueprint_vertical();
        let horiz = quantum_ring_blueprint_horizontal();
        let ok = vert.validate(world, tags, &ep.dim, ep.center_pos).is_valid()
            || horiz.validate(world, tags, &ep.dim, ep.center_pos).is_valid();
        ep.ring_formed = ok;
        ok
    }

    pub fn tick_power_tax(
        &mut self,
        node_id: GridNodeId,
        energy: &mut EnergyGrid,
        cfg: &PowerConfig,
    ) -> bool {
        let Some(ep) = self.endpoints.get_mut(&node_id) else {
            return false;
        };
        if !ep.ring_formed {
            ep.has_local_power = false;
            return false;
        }
        let mult = cfg.power_usage_multiplier.max(0.0);
        let cost = ((Self::IDLE_POWER_TAX_MAE_PER_TICK as f64) * mult).round() as u128;
        let ok = if cost == 0 {
            true
        } else if energy.extract_power(cost, Actionable::Simulate) == cost {
            energy.extract_power(cost, Actionable::Modulate);
            true
        } else {
            false
        };
        ep.has_local_power = ok;
        ok
    }

    /// Returns active `(min_id, max_id)` bridge pairs. Duplicate singularities (`count != 2`)
    /// drop the link safely.
    pub fn active_pairs(&self) -> Vec<(GridNodeId, GridNodeId)> {
        let mut by_sid: BTreeMap<u64, Vec<&QuantumBridgeEndpoint>> = BTreeMap::new();
        for ep in self.endpoints.values() {
            if let Some(sid) = ep.singularity_id {
                by_sid.entry(sid).or_default().push(ep);
            }
        }
        let mut pairs = Vec::new();
        for list in by_sid.values() {
            if list.len() == 2 && list[0].ring_formed && list[1].ring_formed && list[0].has_local_power && list[1].has_local_power {
                let a = list[0].node_id;
                let b = list[1].node_id;
                pairs.push(if a.0 <= b.0 { (a, b) } else { (b, a) });
            }
        }
        pairs
    }

    /// Synchronizes formed cross-dimension Quantum Bridges inside `graph` and emits chunk tickets.
    pub fn sync_with_grid_graph(&mut self, graph: &mut GridGraph) -> Vec<Ae2Effect> {
        let desired: BTreeSet<(GridNodeId, GridNodeId)> = self.active_pairs().into_iter().collect();
        let mut effects = Vec::new();

        let to_disconnect: Vec<(GridNodeId, GridNodeId)> = self
            .linked_pairs
            .difference(&desired)
            .copied()
            .collect();
        for (a, b) in to_disconnect {
            graph.disconnect(a, b);
            for id in [a, b] {
                if let Some(ep) = self.endpoints.get(&id) {
                    effects.push(Ae2Effect::SetChunkTicket {
                        dim: ep.dim.clone(),
                        chunk: ep.center_pos.chunk_pos(),
                        owner: format!("ae2:quantum_bridge:{}", id.0),
                        enabled: false,
                    });
                }
            }
        }

        let to_connect: Vec<(GridNodeId, GridNodeId)> = desired
            .difference(&self.linked_pairs)
            .copied()
            .collect();
        for (a, b) in to_connect {
            if graph.connect(a, b) {
                for id in [a, b] {
                    if let Some(ep) = self.endpoints.get(&id) {
                        effects.push(Ae2Effect::SetChunkTicket {
                            dim: ep.dim.clone(),
                            chunk: ep.center_pos.chunk_pos(),
                            owner: format!("ae2:quantum_bridge:{}", id.0),
                            enabled: true,
                        });
                    }
                }
            }
        }

        self.linked_pairs = desired;
        effects
    }
}
