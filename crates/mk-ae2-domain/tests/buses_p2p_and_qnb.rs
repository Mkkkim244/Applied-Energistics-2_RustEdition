use std::collections::BTreeMap;

use mk_ae2_domain::acl::automation::{InMemoryIndexedStorage, IndexedStoragePort};
use mk_ae2_domain::acl::engine::{
    BlockPos, BlockStateSnapshot, DimensionId, Identifier, WorldAccess,
};
use mk_ae2_domain::acl::materials::TagRegistry;
use mk_ae2_domain::acl::resource::{Quantity, ResourceKey};
use mk_ae2_domain::buses_planes::{
    AnnihilationPlaneState, BusFilterConfig, EmitterCompareMode, EnergyLevelEmitterState,
    ExportBusState, FormationPlaneState, ImportBusState, MeInterfaceState, StorageBusState,
    StorageLevelEmitterState, VisitedNetworkGuard,
};
use mk_ae2_domain::channels::{ChannelScratch, solve_grid_channels};
use mk_ae2_domain::contracts::{
    AEColor, AccessRestriction, Actionable, Ae2Effect, ChannelMode, FuzzyMode, MockAe2World,
    PowerConfig, RedstoneMode, RedstoneSignalState, StorageFilter,
};
use mk_ae2_domain::energy_grid::{EnergyCellState, EnergyGrid, MAE_PER_AE};
use mk_ae2_domain::grid_graph::{GridFlags, GridGraph, GridId, GridNodeId, GridNodeKind};
use mk_ae2_domain::p2p_qnb::{
    MemoryCardState, P2pNetworkRouter, P2pTunnelEndpoint, P2pTunnelKind, QuantumBridgeEndpoint,
    QuantumBridgeRegistry,
};
use mk_ae2_domain::storage_cells::{
    AeKey, BasicStorageCellState, CellChannelKind, CellSlot, CellTier, MeDriveState,
    MeStorageNetwork, UpgradeCard,
};

fn build_single_drive_net() -> MeStorageNetwork {
    let mut net = MeStorageNetwork::new();
    let mut drive = MeDriveState::new(0);
    drive.slots[0] = Some(CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier16k,
        CellChannelKind::Item,
    )));
    drive.slots[1] = Some(CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier16k,
        CellChannelKind::Fluid,
    )));
    net.drives.insert(GridNodeId(1), drive);
    net
}

#[test]
fn import_export_storage_buses_and_interface_recursion_guard() {
    let mut net = build_single_drive_net();
    let mut chest = InMemoryIndexedStorage::unbounded();
    let iron = AeKey::item("minecraft:iron_ingot");
    let gold = AeKey::item("minecraft:gold_ingot");
    let full_pick = AeKey::item_with_components("minecraft:diamond_pickaxe", Some(1), Some(100));

    chest.insert_key(iron.resource.clone(), Quantity::new(100), false);
    chest.insert_key(gold.resource.clone(), Quantity::new(40), false);

    // 1. Import Bus with RedstoneMode::HighSignal, Inverter (excludes gold), and 2 Acceleration cards (rate=32).
    let mut importer = ImportBusState {
        config: BusFilterConfig {
            filter: vec![gold.clone()],
            upgrades: vec![
                UpgradeCard::Redstone,
                UpgradeCard::Inverter,
                UpgradeCard::Acceleration,
                UpgradeCard::Acceleration,
            ],
            redstone_mode: RedstoneMode::HighSignal,
            fuzzy_mode: FuzzyMode::IgnoreAll,
        },
    };
    let (moved0, _) = importer.tick_import_from_port(
        &mut chest,
        &mut net,
        RedstoneSignalState {
            power: 0,
            rising_edge: false,
        },
    );
    assert_eq!(moved0, 0);

    let (moved1, _) = importer.tick_import_from_port(
        &mut chest,
        &mut net,
        RedstoneSignalState {
            power: 15,
            rising_edge: true,
        },
    );
    assert_eq!(moved1, 32);
    assert_eq!(net.count_key(&iron.resource), Quantity::new(32));
    assert_eq!(net.count_key(&gold.resource), Quantity::ZERO);

    // 2. Export Bus with Capacity card + Crafting card emits crafting request when item missing.
    let diamond = AeKey::item("minecraft:diamond");
    let mut out_chest = InMemoryIndexedStorage::unbounded();
    let mut exporter = ExportBusState {
        config: BusFilterConfig {
            filter: vec![iron.clone(), diamond.clone()],
            upgrades: vec![UpgradeCard::Capacity, UpgradeCard::Crafting],
            redstone_mode: RedstoneMode::Ignore,
            fuzzy_mode: FuzzyMode::IgnoreAll,
        },
        craft_only: false,
        next_slot: 0,
    };
    let out_res = exporter.tick_export_to_port(&mut net, &mut out_chest, RedstoneSignalState::default());
    assert_eq!(out_res.moved, 1);
    assert_eq!(out_chest.count_key(&iron.resource), Quantity::new(1));
    // Tick 2 rotates fairly to slot 1 (`diamond`), which is out of stock -> emits Crafting Card request.
    let out_res2 = exporter.tick_export_to_port(&mut net, &mut out_chest, RedstoneSignalState::default());
    assert_eq!(out_res2.crafting_requests, vec![(diamond.clone(), 1)]);

    // 3. Storage Bus <-> Botania Corporea (InMemoryIndexedStorage) with ReadOnly & Inverter checks.
    let mut corporea = InMemoryIndexedStorage::unbounded();
    corporea.insert_key(ResourceKey::item("botania:manasteel_ingot"), Quantity::new(500), false);
    let mut tags = TagRegistry::new();
    let manasteel_tag = Identifier::unchecked("c:ingots/manasteel");
    tags.add_item_tag(manasteel_tag.clone(), Identifier::unchecked("botania:manasteel_ingot"));

    let mut ro_bus = StorageBusState {
        priority: 10,
        access: AccessRestriction::Read,
        storage_filter: StorageFilter::ExtractableOnly,
        config: BusFilterConfig::default(),
        target_grid: Some(GridId(99)),
    };
    let mut guard = VisitedNetworkGuard::standard();
    assert_eq!(
        ro_bus.insert_through_bus(&mut corporea, iron.clone(), 10, Actionable::Modulate, &mut guard),
        0
    );
    ro_bus.access = AccessRestriction::ReadWrite;
    assert_eq!(
        ro_bus.insert_through_bus(&mut corporea, iron.clone(), 10, Actionable::Modulate, &mut guard),
        10
    );
    assert_eq!(
        ro_bus.extract_through_bus(
            &mut corporea,
            &AeKey::item("botania:manasteel_ingot"),
            50,
            Actionable::Modulate,
            &mut guard,
        ),
        50
    );
    assert_eq!(corporea.count_tag(&manasteel_tag, &tags), Quantity::new(450));

    // 4. Cyclic StorageBus -> Passthrough ME Interface recursion breaker + stocked Interface mode!
    let mut iface_a = MeInterfaceState::new(GridId(10), 0);
    let bus_pointing_at_a = StorageBusState {
        priority: 0,
        access: AccessRestriction::ReadWrite,
        storage_filter: StorageFilter::ExtractableOnly,
        config: BusFilterConfig::default(),
        target_grid: Some(GridId(20)),
    };
    // Simulate re-entering GridId(10) while already visiting GridId(10):
    assert!(guard.try_enter(GridId(10)));
    assert_eq!(
        iface_a.snapshot_for_storage_bus(&bus_pointing_at_a, &net, &mut guard).len(),
        0
    );
    guard.leave(GridId(10));
    assert!(!iface_a.snapshot_for_storage_bus(&bus_pointing_at_a, &net, &mut guard).is_empty());

    // Stocked Interface pulls configured target from network & dumps excess!
    iface_a.config_slots[0] = Some((iron.clone(), 16));
    iface_a.storage_slots[1] = Some((gold.clone(), 5)); // unconfigured -> return to net
    iface_a.tick_sync(&mut net);
    assert_eq!(iface_a.storage_slots[0], Some((iron.clone(), 16)));
    assert!(iface_a.storage_slots[1].is_none());
    assert_eq!(net.count_key(&gold.resource), Quantity::new(5));
    let _ = full_pick;
}

#[test]
fn emitters_annihilation_and_formation_planes() {
    let mut net = build_single_drive_net();
    let redstone_dust = AeKey::item("minecraft:redstone");
    let damaged_pick = AeKey::item_with_components("minecraft:iron_pickaxe", Some(2), Some(20));
    let fresh_pick = AeKey::item_with_components("minecraft:iron_pickaxe", Some(1), Some(100));
    net.insert_ae(damaged_pick.clone(), 1, Actionable::Modulate);
    net.insert_ae(fresh_pick.clone(), 2, Actionable::Modulate);

    let mut snap = net.snapshot_counter();
    let mut emitter = StorageLevelEmitterState {
        tracked_key: Some(fresh_pick.clone()),
        threshold: 3,
        compare: EmitterCompareMode::EmitWhenAboveOrEqual,
        fuzzy: Some(FuzzyMode::IgnoreAll),
        emit_for_crafting: false,
        crafting_active: false,
        powered: true,
    };
    assert_eq!(emitter.redstone_output(&snap), 15);
    emitter.fuzzy = Some(FuzzyMode::Percent99);
    assert_eq!(emitter.redstone_output(&snap), 0); // only 2 fresh >= 99%
    emitter.emit_for_crafting = true;
    emitter.crafting_active = true;
    assert_eq!(emitter.redstone_output(&snap), 15);
    let _ = &mut snap;

    let mut egrid = EnergyGrid::new();
    let mut cell = EnergyCellState::standard();
    cell.inject(50_000 * MAE_PER_AE, Actionable::Modulate);
    egrid.cells.insert(GridNodeId(1), cell);

    let energy_emit = EnergyLevelEmitterState {
        threshold_mae: 40_000 * MAE_PER_AE,
        compare: EmitterCompareMode::EmitWhenAboveOrEqual,
        powered: true,
    };
    assert_eq!(energy_emit.redstone_output(&egrid), 15);

    // Annihilation Plane: Silk Touch, Fortune, Bedrock blacklist, full-storage zero-drop safety.
    let plane_silk = AnnihilationPlaneState {
        silk_touch: true,
        ..Default::default()
    };
    assert!(plane_silk
        .try_harvest_block(
            &Identifier::unchecked("minecraft:bedrock"),
            &[(redstone_dust.clone(), 4)],
            &mut net,
            &mut egrid,
        )
        .is_err());

    let silk_drops = plane_silk
        .try_harvest_block(
            &Identifier::unchecked("minecraft:redstone_ore"),
            &[(redstone_dust.clone(), 4)],
            &mut net,
            &mut egrid,
        )
        .unwrap();
    assert_eq!(silk_drops[0].0, AeKey::item("minecraft:redstone_ore"));

    let plane_fortune = AnnihilationPlaneState {
        fortune_level: 3,
        ..Default::default()
    };
    let fort_drops = plane_fortune
        .try_harvest_block(
            &Identifier::unchecked("minecraft:redstone_ore"),
            &[(redstone_dust.clone(), 4)],
            &mut net,
            &mut egrid,
        )
        .unwrap();
    assert_eq!(fort_drops[0].1, 7);

    let mut empty_net = MeStorageNetwork::new(); // zero storage -> zero drops!
    let before_ae = egrid.total_stored_mae();
    assert!(plane_fortune
        .try_harvest_block(
            &Identifier::unchecked("minecraft:stone"),
            &[(AeKey::item("minecraft:cobblestone"), 1)],
            &mut empty_net,
            &mut egrid,
        )
        .is_err());
    assert_eq!(egrid.total_stored_mae(), before_ae);

    // Formation Plane: block placement vs drop mode.
    let dim = DimensionId::overworld();
    let pos = BlockPos::new(5, 64, 5);
    let place_plane = FormationPlaneState {
        place_as_block: true,
        config: BusFilterConfig::default(),
        priority: 0,
    };
    assert_eq!(
        place_plane
            .insert_via_plane(
                AeKey::item("minecraft:stone"),
                1,
                &dim,
                pos,
                false,
                Actionable::Modulate
            )
            .0,
        0
    );
    let (placed, place_eff) = place_plane.insert_via_plane(
        AeKey::item("minecraft:stone"),
        1,
        &dim,
        pos,
        true,
        Actionable::Modulate,
    );
    assert_eq!(placed, 1);
    assert!(matches!(place_eff[0], Ae2Effect::SetBlock { .. }));

    let drop_plane = FormationPlaneState {
        place_as_block: false,
        config: BusFilterConfig::default(),
        priority: 0,
    };
    let (dropped, drop_eff) = drop_plane.insert_via_plane(
        AeKey::item("minecraft:cobblestone"),
        32,
        &dim,
        pos,
        false,
        Actionable::Modulate,
    );
    assert_eq!(dropped, 32);
    assert!(matches!(drop_eff[0], Ae2Effect::SpawnItem { .. }));
}

#[test]
fn memory_card_and_all_six_p2p_tunnels() {
    // 1. Memory Card frequency colors, P2P type mismatch rejection & settings copy.
    let mut card = MemoryCardState::new();
    let colors = MemoryCardState::frequency_colors(0x1A2B);
    assert_eq!(
        colors,
        [AEColor::DYES[1], AEColor::DYES[0xA], AEColor::DYES[2], AEColor::DYES[0xB]]
    );

    assert_eq!(
        P2pTunnelKind::attune_from_item(&Identifier::unchecked("minecraft:redstone")),
        Some(P2pTunnelKind::Redstone)
    );
    assert_eq!(
        P2pTunnelKind::attune_from_item(&Identifier::unchecked("minecraft:bucket")),
        Some(P2pTunnelKind::Fluid)
    );
    assert_eq!(
        P2pTunnelKind::attune_from_item(&Identifier::unchecked("minecraft:torch")),
        Some(P2pTunnelKind::Light)
    );

    let mut router = P2pNetworkRouter::new();
    let carrier_grid = GridId(1);
    let rs_in = GridNodeId(10);
    let rs_out = GridNodeId(11);
    let item_out_mismatch = GridNodeId(12);

    router.register_endpoint(P2pTunnelEndpoint {
        node_id: rs_in,
        carrier_grid,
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
        carrier_grid,
        kind: P2pTunnelKind::Redstone,
        frequency: 0,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: item_out_mismatch,
        carrier_grid,
        kind: P2pTunnelKind::Item,
        frequency: 0,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });

    let freq = router.link_input_to_memory_card(rs_in, &mut card).unwrap();
    assert!(router.link_output_from_memory_card(item_out_mismatch, &card).is_err());
    assert_eq!(router.link_output_from_memory_card(rs_out, &card), Ok(freq));

    // Redstone & Light P2P propagation
    assert_eq!(router.propagate_redstone(rs_in, 12), vec![(rs_out, 12)]);

    let l_in = GridNodeId(20);
    let l_out = GridNodeId(21);
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: l_in,
        carrier_grid,
        kind: P2pTunnelKind::Light,
        frequency: 42,
        is_input: true,
        active: true,
        round_robin_cursor: 0,
    });
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: l_out,
        carrier_grid,
        kind: P2pTunnelKind::Light,
        frequency: 42,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });
    assert_eq!(router.propagate_light(l_in, 15), vec![(l_out, 15)]);

    // Item P2P round-robin & Fluid P2P zero-loss distribution
    let it_in = GridNodeId(30);
    let it_o1 = GridNodeId(31);
    let it_o2 = GridNodeId(32);
    for (nid, is_input) in [(it_in, true), (it_o1, false), (it_o2, false)] {
        router.register_endpoint(P2pTunnelEndpoint {
            node_id: nid,
            carrier_grid,
            kind: P2pTunnelKind::Item,
            frequency: 77,
            is_input,
            active: true,
            round_robin_cursor: 0,
        });
    }
    let mut inv1 = InMemoryIndexedStorage::unbounded();
    let mut inv2 = InMemoryIndexedStorage::unbounded();
    let mut out_map: BTreeMap<GridNodeId, &mut dyn IndexedStoragePort> = BTreeMap::new();
    out_map.insert(it_o1, &mut inv1);
    out_map.insert(it_o2, &mut inv2);
    assert_eq!(
        router.transfer_items(
            it_in,
            AeKey::item("minecraft:quartz"),
            8,
            &mut out_map,
            Actionable::Modulate
        ),
        8
    );
    assert_eq!(
        router.transfer_items(
            it_in,
            AeKey::item("minecraft:quartz"),
            8,
            &mut out_map,
            Actionable::Modulate
        ),
        8
    );
    drop(out_map);
    assert_eq!(inv1.count_key(&ResourceKey::item("minecraft:quartz")), Quantity::new(8));
    assert_eq!(inv2.count_key(&ResourceKey::item("minecraft:quartz")), Quantity::new(8));

    let fl_in = GridNodeId(40);
    let fl_out = GridNodeId(41);
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: fl_in,
        carrier_grid,
        kind: P2pTunnelKind::Fluid,
        frequency: 88,
        is_input: true,
        active: true,
        round_robin_cursor: 0,
    });
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: fl_out,
        carrier_grid,
        kind: P2pTunnelKind::Fluid,
        frequency: 88,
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
            4_000,
            &mut fl_map,
            Actionable::Modulate
        ),
        4_000
    );
    drop(fl_map);
    assert_eq!(tank.count_key(&ResourceKey::fluid("minecraft:water")), Quantity::new(4_000));

    // FE P2P 5% AE carrier tax: 2,000 FE -> 1,000 AE equivalent -> 5% tax = 50 AE (50_000 mAE).
    let fe_in = GridNodeId(50);
    let fe_out = GridNodeId(51);
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: fe_in,
        carrier_grid,
        kind: P2pTunnelKind::Fe,
        frequency: 99,
        is_input: true,
        active: true,
        round_robin_cursor: 0,
    });
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: fe_out,
        carrier_grid,
        kind: P2pTunnelKind::Fe,
        frequency: 99,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });
    let mut egrid = EnergyGrid::new();
    egrid.internal_buffer_mae = 100 * MAE_PER_AE;
    let mut fe_bufs = BTreeMap::new();
    let cfg = PowerConfig::default();
    let (fe_sent, tax_mae) = router.transfer_fe(
        fe_in,
        2_000,
        &mut fe_bufs,
        &mut egrid,
        &cfg,
        Actionable::Modulate,
    );
    assert_eq!(fe_sent, 2_000);
    assert_eq!(tax_mae, 50 * MAE_PER_AE);
    assert_eq!(egrid.total_stored_mae(), 50 * MAE_PER_AE);
    assert_eq!(fe_bufs[&fe_out], 2_000);

    // ME P2P active link exports cleanly for channel solver.
    let me_in = GridNodeId(60);
    let me_out = GridNodeId(61);
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: me_in,
        carrier_grid,
        kind: P2pTunnelKind::Me,
        frequency: 123,
        is_input: true,
        active: true,
        round_robin_cursor: 0,
    });
    router.register_endpoint(P2pTunnelEndpoint {
        node_id: me_out,
        carrier_grid,
        kind: P2pTunnelKind::Me,
        frequency: 123,
        is_input: false,
        active: true,
        round_robin_cursor: 0,
    });
    let me_links = router.active_me_links();
    assert_eq!(me_links.len(), 1);
    assert_eq!(me_links[0].input, me_in);
    assert_eq!(me_links[0].output, me_out);
    assert!(me_links[0].carrier_online);

    // Settings copy/paste checks expected source.
    let mut s_map = BTreeMap::new();
    s_map.insert("priority".into(), "42".into());
    card.copy_settings(Identifier::unchecked("ae2:storage_bus"), s_map, None);
    assert!(card.paste_settings(&Identifier::unchecked("ae2:drive")).is_none());
    assert_eq!(
        card.paste_settings(&Identifier::unchecked("ae2:storage_bus"))
            .unwrap()
            .get("priority")
            .map(String::as_str),
        Some("42")
    );
}

#[test]
fn quantum_network_bridge_multiblock_cross_dim_grid_and_duplicate_conflict() {
    let mut world = MockAe2World::new();
    let tags = TagRegistry::new();
    let ow = DimensionId::overworld();
    let nether = DimensionId::nether();
    let c_ow = BlockPos::new(0, 64, 0);
    let c_ne = BlockPos::new(100, 64, 100);

    // Build vertical 3x3 ring in Overworld (X-Y plane) & horizontal 3x3 ring in Nether (X-Z plane).
    for dx in -1..=1 {
        for dy in -1..=1 {
            let p = c_ow.offset(dx, dy, 0);
            let id = if dx == 0 && dy == 0 {
                "ae2:quantum_link"
            } else {
                "ae2:quantum_ring"
            };
            world.host.set_block(&ow, p, BlockStateSnapshot::simple(id));
        }
    }
    for dx in -1..=1 {
        for dz in -1..=1 {
            let p = c_ne.offset(dx, 0, dz);
            let id = if dx == 0 && dz == 0 {
                "ae2:quantum_link"
            } else {
                "ae2:quantum_ring"
            };
            world.host.set_block(&nether, p, BlockStateSnapshot::simple(id));
        }
    }

    let mut graph = GridGraph::new();
    let ctrl = graph.add_node(
        ow.clone(),
        c_ow.offset(-2, 0, 0),
        None,
        GridNodeKind::Controller,
        GridFlags::NONE,
        AEColor::Transparent,
        6_000,
    );
    let q_ow = graph.add_node(
        ow.clone(),
        c_ow,
        None,
        GridNodeKind::QuantumBridge { link_id: 777 },
        GridFlags::DENSE_CAPACITY,
        AEColor::Transparent,
        22_000,
    );
    assert!(graph.connect(ctrl, q_ow));

    let q_ne = graph.add_node(
        nether.clone(),
        c_ne,
        None,
        GridNodeKind::QuantumBridge { link_id: 777 },
        GridFlags::DENSE_CAPACITY,
        AEColor::Transparent,
        22_000,
    );
    let dev_ne = graph.add_node(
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
    assert!(graph.connect(q_ne, dev_ne));
    assert_ne!(
        graph.node(ctrl).unwrap().grid_id,
        graph.node(dev_ne).unwrap().grid_id
    );

    let (sid_a, sid_b) = QuantumBridgeRegistry::create_entangled_pair(777);
    let mut reg = QuantumBridgeRegistry::new();
    reg.endpoints.insert(
        q_ow,
        QuantumBridgeEndpoint {
            node_id: q_ow,
            dim: ow.clone(),
            center_pos: c_ow,
            ring_formed: false,
            singularity_id: Some(sid_a),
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
            singularity_id: Some(sid_b),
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
    assert_eq!(e_ow.total_stored_mae(), 78 * MAE_PER_AE);

    // Sync forms cross-dim GridGraph bridge + chunk tickets + routes channels across dimensions!
    let eff_on = reg.sync_with_grid_graph(&mut graph);
    assert_eq!(eff_on.len(), 2);
    assert!(matches!(eff_on[0], Ae2Effect::SetChunkTicket { enabled: true, .. }));
    let merged_gid = graph.node(ctrl).unwrap().grid_id;
    assert_eq!(graph.node(dev_ne).unwrap().grid_id, merged_gid);

    let mut scratch = ChannelScratch::new();
    let solve = solve_grid_channels(&mut graph, merged_gid, ChannelMode::Default, true, &[], &mut scratch);
    assert_eq!(solve.assigned_channels, 1);
    assert!(graph.node(dev_ne).unwrap().assigned_channel);

    // Duplicate 3rd singularity drops the link cleanly!
    let q_dup = graph.add_node(
        ow.clone(),
        BlockPos::new(50, 64, 50),
        None,
        GridNodeKind::QuantumBridge { link_id: 777 },
        GridFlags::NONE,
        AEColor::Transparent,
        0,
    );
    reg.endpoints.insert(
        q_dup,
        QuantumBridgeEndpoint {
            node_id: q_dup,
            dim: ow.clone(),
            center_pos: BlockPos::new(50, 64, 50),
            ring_formed: true,
            singularity_id: Some(sid_a),
            has_local_power: true,
        },
    );
    let eff_dup = reg.sync_with_grid_graph(&mut graph);
    assert!(eff_dup.iter().all(|e| matches!(e, Ae2Effect::SetChunkTicket { enabled: false, .. })));
    assert_ne!(
        graph.node(ctrl).unwrap().grid_id,
        graph.node(dev_ne).unwrap().grid_id
    );

    // Remove duplicate, break a ring block -> validate_ring returns false and stays disconnected.
    reg.endpoints.remove(&q_dup);
    world.host.set_block(&nether, c_ne.offset(1, 0, 1), BlockStateSnapshot::air());
    assert!(!reg.validate_ring(q_ne, &world.host, &tags));
    assert!(reg.active_pairs().is_empty());
}
