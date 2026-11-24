//! Upstream TestPlots #19–#22: `P2PTestPlots.java`, `ItemP2PTestPlots.java`,
//! `MemoryCardTestPlots.java`, & `QnbTestPlots.java`.

use std::collections::BTreeMap;

use ae2_e2e::mk_ae2_domain as domain;
use domain::acl::automation::{InMemoryIndexedStorage, IndexedStoragePort};
use domain::acl::engine::{BlockPos, BlockStateSnapshot, DimensionId, Identifier, WorldAccess};
use domain::acl::materials::TagRegistry;
use domain::acl::resource::{Quantity, ResourceKey};
use domain::channels::{ChannelScratch, solve_grid_channels};
use domain::contracts::{
    AEColor, Actionable, Ae2Effect, ChannelMode, MockAe2World, PowerConfig,
};
use domain::energy_grid::{EnergyGrid, MAE_PER_AE};
use domain::grid_graph::{GridFlags, GridGraph, GridId, GridNodeId, GridNodeKind};
use domain::p2p_qnb::{
    MemoryCardState, P2pNetworkRouter, P2pTunnelEndpoint, P2pTunnelKind, QuantumBridgeEndpoint,
    QuantumBridgeRegistry,
};
use domain::storage_cells::AeKey;

#[test]
fn plot19_to_21_all_six_p2p_tunnels_and_memory_card() {
    let mut card = MemoryCardState::new();
    let mut router = P2pNetworkRouter::new();
    let carrier = GridId(1);

    // 1. Redstone P2P attunement + Memory Card linking + type mismatch rejection
    let rs_in = GridNodeId(10);
    let rs_out = GridNodeId(11);
    let item_out_bad = GridNodeId(12);
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: rs_in,
        carrier_grid: carrier,
        kind: P2pTunnelKind::Me,
        frequency: 0,
        is_input: true,
        active: true,
        round_robin_cursor: 0,
    });
    assert_eq!(
        router.attune_endpoint(rs_in, &Identifier::unchecked("minecraft:redstone")),
        Some(P2pTunnelKind::Redstone)
    );
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: rs_out,
        carrier_grid: carrier,
        kind: P2pTunnelKind::Redstone,
        frequency: 0,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: item_out_bad,
        carrier_grid: carrier,
        kind: P2pTunnelKind::Item,
        frequency: 0,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });

    let freq = router.link_input_to_memory_card(rs_in, &mut card).unwrap();
    assert!(router.link_output_from_memory_card(item_out_bad, &card).is_err());
    assert_eq!(router.link_output_from_memory_card(rs_out, &card), Ok(freq));
    assert_eq!(router.propagate_redstone(rs_in, 14), vec![(rs_out, 14)]);

    // 2. Light, Item (round-robin), Fluid, FE (5% tax), and ME P2P
    let l_in = GridNodeId(20);
    let l_out = GridNodeId(21);
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: l_in,
        carrier_grid: carrier,
        kind: P2pTunnelKind::Light,
        frequency: 2,
        is_input: true,
        active: true,
        round_robin_cursor: 0,
    });
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: l_out,
        carrier_grid: carrier,
        kind: P2pTunnelKind::Light,
        frequency: 2,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });
    assert_eq!(router.propagate_light(l_in, 15), vec![(l_out, 15)]);

    let it_in = GridNodeId(30);
    let it_o1 = GridNodeId(31);
    let it_o2 = GridNodeId(32);
    for (nid, is_in) in [(it_in, true), (it_o1, false), (it_o2, false)] {
        router.register_endpoint(P2pTunnelEndpoint {
            node_id: nid,
            carrier_grid: carrier,
            kind: P2pTunnelKind::Item,
            frequency: 3,
            is_input: is_in,
            active: true,
            round_robin_cursor: 0,
        });
    }
    let mut inv1 = InMemoryIndexedStorage::unbounded();
    let mut inv2 = InMemoryIndexedStorage::unbounded();
    let mut map: BTreeMap<GridNodeId, &mut dyn IndexedStoragePort> = BTreeMap::new();
    map.insert(it_o1, &mut inv1);
    map.insert(it_o2, &mut inv2);
    router.transfer_items(it_in, AeKey::item("minecraft:quartz"), 16, &mut map, Actionable::Modulate);
    router.transfer_items(it_in, AeKey::item("minecraft:quartz"), 16, &mut map, Actionable::Modulate);
    drop(map);
    assert_eq!(inv1.count_key(&ResourceKey::item("minecraft:quartz")), Quantity::new(16));
    assert_eq!(inv2.count_key(&ResourceKey::item("minecraft:quartz")), Quantity::new(16));

    let fl_in = GridNodeId(40);
    let fl_out = GridNodeId(41);
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: fl_in,
        carrier_grid: carrier,
        kind: P2pTunnelKind::Fluid,
        frequency: 4,
        is_input: true,
        active: true,
        round_robin_cursor: 0,
    });
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: fl_out,
        carrier_grid: carrier,
        kind: P2pTunnelKind::Fluid,
        frequency: 4,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });
    let mut tank = InMemoryIndexedStorage::unbounded();
    let mut fl_map: BTreeMap<GridNodeId, &mut dyn IndexedStoragePort> = BTreeMap::new();
    fl_map.insert(fl_out, &mut tank);
    assert_eq!(
        router.transfer_fluid(
            fl_in,
            AeKey::fluid("minecraft:water"),
            2_000,
            &mut fl_map,
            Actionable::Modulate,
        ),
        2_000
    );

    let fe_in = GridNodeId(50);
    let fe_out = GridNodeId(51);
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: fe_in,
        carrier_grid: carrier,
        kind: P2pTunnelKind::Fe,
        frequency: 5,
        is_input: true,
        active: true,
        round_robin_cursor: 0,
    });
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: fe_out,
        carrier_grid: carrier,
        kind: P2pTunnelKind::Fe,
        frequency: 5,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });
    let mut egrid = EnergyGrid::new();
    egrid.internal_buffer_mae = 100 * MAE_PER_AE;
    let mut fe_bufs = BTreeMap::new();
    let (fe_sent, tax) = router.transfer_fe(
        fe_in,
        2_000,
        &mut fe_bufs,
        &mut egrid,
        &PowerConfig::default(),
        Actionable::Modulate,
    );
    assert_eq!(fe_sent, 2_000);
    assert_eq!(tax, 50 * MAE_PER_AE);

    // Memory Card settings copy/paste
    let mut s = BTreeMap::new();
    s.insert("priority".into(), "77".into());
    card.copy_settings(Identifier::unchecked("ae2:export_bus"), s, None);
    assert!(card.paste_settings(&Identifier::unchecked("ae2:import_bus")).is_none());
    assert_eq!(
        card.paste_settings(&Identifier::unchecked("ae2:export_bus"))
            .unwrap()
            .get("priority")
            .map(String::as_str),
        Some("77")
    );
}

#[test]
fn plot22_quantum_network_bridge_cross_dimension_and_conflict() {
    let mut world = MockAe2World::new();
    let tags = TagRegistry::new();
    let ow = DimensionId::overworld();
    let nether = DimensionId::nether();
    let c_ow = BlockPos::new(0, 64, 0);
    let c_ne = BlockPos::new(64, 64, 64);

    for dx in -1..=1 {
        for dy in -1..=1 {
            let id = if dx == 0 && dy == 0 {
                "ae2:quantum_link"
            } else {
                "ae2:quantum_ring"
            };
            world.host.set_block(&ow, c_ow.offset(dx, dy, 0), BlockStateSnapshot::simple(id));
        }
    }
    for dx in -1..=1 {
        for dz in -1..=1 {
            let id = if dx == 0 && dz == 0 {
                "ae2:quantum_link"
            } else {
                "ae2:quantum_ring"
            };
            world.host.set_block(&nether, c_ne.offset(dx, 0, dz), BlockStateSnapshot::simple(id));
        }
    }

    let mut g = GridGraph::new();
    let ctrl = g.add_node(
        ow.clone(),
        c_ow.offset(-2, 0, 0),
        None,
        GridNodeKind::Controller,
        GridFlags::NONE,
        AEColor::Transparent,
        6_000,
    );
    let q_ow = g.add_node(
        ow.clone(),
        c_ow,
        None,
        GridNodeKind::QuantumBridge { link_id: 9 },
        GridFlags::DENSE_CAPACITY,
        AEColor::Transparent,
        22_000,
    );
    g.connect(ctrl, q_ow);

    let q_ne = g.add_node(
        nether.clone(),
        c_ne,
        None,
        GridNodeKind::QuantumBridge { link_id: 9 },
        GridFlags::DENSE_CAPACITY,
        AEColor::Transparent,
        22_000,
    );
    let dev_ne = g.add_node(
        nether.clone(),
        c_ne.offset(2, 0, 0),
        None,
        GridNodeKind::Machine {
            block_id: Identifier::unchecked("ae2:drive"),
        },
        GridFlags::REQUIRE_CHANNEL | GridFlags::CANNOT_CARRY,
        AEColor::Transparent,
        1_000,
    );
    g.connect(q_ne, dev_ne);

    let (sa, sb) = QuantumBridgeRegistry::create_entangled_pair(9);
    let mut reg = QuantumBridgeRegistry::new();
    reg.endpoints.insert(
        q_ow,
        QuantumBridgeEndpoint {
            node_id: q_ow,
            dim: ow.clone(),
            center_pos: c_ow,
            ring_formed: false,
            singularity_id: Some(sa),
            has_local_power: false,
        },
    );
    reg.endpoints.insert(
        q_ne,
        QuantumBridgeEndpoint {
            node_id: q_ne,
            dim: nether.clone(),
            center_pos: c_ne,
            ring_formed: false,
            singularity_id: Some(sb),
            has_local_power: false,
        },
    );
    assert!(reg.validate_ring(q_ow, &world.host, &tags));
    assert!(reg.validate_ring(q_ne, &world.host, &tags));

    let cfg = PowerConfig::default();
    let mut e_ow = EnergyGrid::new();
    e_ow.internal_buffer_mae = 100 * MAE_PER_AE;
    let mut e_ne = EnergyGrid::new();
    e_ne.internal_buffer_mae = 100 * MAE_PER_AE;
    assert!(reg.tick_power_tax(q_ow, &mut e_ow, &cfg));
    assert!(reg.tick_power_tax(q_ne, &mut e_ne, &cfg));

    let eff = reg.sync_with_grid_graph(&mut g);
    assert!(eff.iter().any(|e| matches!(e, Ae2Effect::SetChunkTicket { enabled: true, .. })));
    let gid = g.node(ctrl).unwrap().grid_id;
    assert_eq!(g.node(dev_ne).unwrap().grid_id, gid);

    let mut scratch = ChannelScratch::new();
    let solve = solve_grid_channels(&mut g, gid, ChannelMode::Default, true, &[], &mut scratch);
    assert_eq!(solve.assigned_channels, 1);

    // Third conflicting singularity drops bridge & tickets cleanly
    let q_dup = g.add_node(
        ow.clone(),
        BlockPos::new(100, 64, 100),
        None,
        GridNodeKind::QuantumBridge { link_id: 9 },
        GridFlags::NONE,
        AEColor::Transparent,
        0,
    );
    reg.endpoints.insert(
        q_dup,
        QuantumBridgeEndpoint {
            node_id: q_dup,
            dim: ow,
            center_pos: BlockPos::new(100, 64, 100),
            ring_formed: true,
            singularity_id: Some(sa),
            has_local_power: true,
        },
    );
    let off = reg.sync_with_grid_graph(&mut g);
    assert!(off.iter().all(|e| matches!(e, Ae2Effect::SetChunkTicket { enabled: false, .. })));
    assert_ne!(g.node(ctrl).unwrap().grid_id, g.node(dev_ne).unwrap().grid_id);
}
