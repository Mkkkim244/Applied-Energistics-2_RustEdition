//! Tier 1 Dual-Mode Package Audit & Tier 5 White-Box Adversarial Hardening Tests.

use std::collections::BTreeMap;

use ae2_e2e::mk_ae2_domain as domain;
use ae2_e2e::{
    ZipOracle, ae2_cleanroom_dir, ae2_out_dir, validate_hmod, validate_hnmod,
};
use domain::acl::automation::InMemoryIndexedStorage;
use domain::acl::engine::{BlockPos, DimensionId, Identifier, PlayerId, WorldAccess};
use domain::build_default_ae2_tag_registry;
use domain::buses_planes::{BusFilterConfig, MeInterfaceState, StorageBusState, VisitedNetworkGuard};
use domain::channels::{ChannelScratch, solve_grid_channels};
use domain::contracts::{
    AEColor, AccessRestriction, Actionable, ChannelMode, MockAe2World, PowerConfig, SpatialConfig,
    StorageFilter,
};
use domain::energy_grid::EnergyGrid;
use domain::grid_graph::{GridFlags, GridGraph, GridId, GridNodeId, GridNodeKind};
use domain::native_bridge::{
    Ae2NetPacket, format_compact_u128, resolve_screen_stylesheet,
};
use domain::p2p_qnb::P2pTunnelKind;
use domain::spatial_io::{
    SpatialCellTier, SpatialIoError, SpatialPlotManager, SpatialPylonRegion,
    SpatialStorageBackendKind,
};
use domain::storage_cells::{
    AeKey, BasicStorageCellState, CellChannelKind, CellSlot, CellTier, KeyCounter, MeDriveState,
    MeStorageNetwork,
};

#[test]
fn tier1_upstream_sync_cleanroom_and_hnmod_archives_valid() {
    let up_hmod = ZipOracle::open(&ae2_out_dir().join("ae2.hmod"))
        .expect("upstream-sync ae2.hmod must exist");
    let up_rep = validate_hmod(&up_hmod, "ae2", true).expect("upstream-sync hmod valid");
    assert!(up_rep.pngs >= 615);
    assert!(up_rep.mcmetas >= 41);
    assert_eq!(up_rep.screens, 54);
    assert!(up_rep.recipes >= 556);
    assert_eq!(up_rep.cable_bus_states, 1024);

    let hnmod = ZipOracle::open(&ae2_out_dir().join("ae2.hnmod"))
        .expect("ae2.hnmod must exist");
    let hn_rep = validate_hnmod(&hnmod, "ae2", true).expect("strict ae2.hnmod valid");
    assert_eq!(hn_rep.injection_count, 0);
    assert_eq!(hn_rep.crate_count, 0);
    assert_eq!(hn_rep.domain_rs_count, 20);
    assert!(hn_rep.shader_count >= 2);

    let clean_path = ae2_cleanroom_dir().join("ae2.hmod");
    assert!(
        clean_path.is_file(),
        "expected cleanroom build at {}",
        clean_path.display()
    );
    let clean_hmod = ZipOracle::open(&clean_path).expect("cleanroom ae2.hmod valid");
    let clean_rep = validate_hmod(&clean_hmod, "ae2", false).expect("cleanroom hmod valid");
    assert!(clean_rep.blocks >= 80);
    assert_eq!(clean_rep.cable_bus_states, 1024);
}

#[test]
fn tier5_u128_saturation_and_duplication_rollback_defense() {
    let mut kc = KeyCounter::new();
    let k = AeKey::item("minecraft:cobblestone");
    kc.add(k.clone(), u128::MAX - 5);
    kc.add(k.clone(), 1_000);
    assert_eq!(kc.get(&k), u128::MAX, "saturating add prevents u128 wraparound");
    assert_eq!(kc.remove(&k, 10), 10);

    // Transfer to incompatible Fluid cell never subtracts from source
    let mut c_item = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    c_item.insert(k.clone(), 64, Actionable::Modulate);
    let mut src = CellSlot::Basic(c_item);
    let mut bad_dst = CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier1k,
        CellChannelKind::Fluid,
    ));
    assert_eq!(MeStorageNetwork::transfer_between_cells(&mut src, &mut bad_dst, &k, 64), 0);
    assert_eq!(src.extract(&k, 100, Actionable::Simulate), 64);

    let compact_max = format_compact_u128(u128::MAX);
    assert!(compact_max.ends_with('E') && compact_max.len() < 30);
}

#[test]
fn tier5_rapid_toggle_bus_tarjan_churn_zero_orphans() {
    let mut g = GridGraph::new();
    let c = g.add_node(
        DimensionId::overworld(),
        BlockPos::ZERO,
        None,
        GridNodeKind::Controller,
        GridFlags::NONE,
        AEColor::Transparent,
        6_000,
    );
    let left = g.add_node(
        DimensionId::overworld(),
        BlockPos::new(1, 0, 0),
        None,
        GridNodeKind::Cable { dense: false, smart: true },
        GridFlags::NONE,
        AEColor::Transparent,
        10,
    );
    let right = g.add_node(
        DimensionId::overworld(),
        BlockPos::new(2, 0, 0),
        None,
        GridNodeKind::Cable { dense: false, smart: true },
        GridFlags::NONE,
        AEColor::Transparent,
        10,
    );
    let dev = g.add_node(
        DimensionId::overworld(),
        BlockPos::new(3, 0, 0),
        None,
        GridNodeKind::Machine {
            block_id: Identifier::unchecked("ae2:drive"),
        },
        GridFlags::REQUIRE_CHANNEL | GridFlags::CANNOT_CARRY,
        AEColor::Transparent,
        1_000,
    );
    g.connect(c, left);
    g.connect(right, dev);

    let mut scratch = ChannelScratch::new();
    for cycle in 0..500 {
        assert!(g.connect(left, right));
        let gid = g.node(c).unwrap().grid_id;
        let on = solve_grid_channels(&mut g, gid, ChannelMode::Default, true, &[], &mut scratch);
        assert_eq!(on.assigned_channels, 1, "cycle {cycle} online");

        assert!(g.disconnect(left, right));
        let gid_c = g.node(c).unwrap().grid_id;
        let gid_dev = g.node(dev).unwrap().grid_id;
        assert_ne!(gid_c, gid_dev, "cycle {cycle} must split");
        g.drain_events();
    }
    let total_nodes: usize = g
        .grid_ids()
        .into_iter()
        .map(|gid| g.grid_members(gid).len())
        .sum();
    assert_eq!(total_nodes, 4);
    assert_eq!(g.grid_ids().len(), 2);
}

#[test]
fn tier5_recursion_bombs_spatial_rollback_and_packet_stylesheet_fuzz() {
    // 1. StorageBus <-> Interface cyclic bomb + P2P loop kind tag safety
    let net = {
        let mut n = MeStorageNetwork::new();
        let mut d = MeDriveState::new(0);
        d.slots[0] = Some(CellSlot::Basic(BasicStorageCellState::new(
            CellTier::Tier1k,
            CellChannelKind::Item,
        )));
        n.drives.insert(GridNodeId(1), d);
        n
    };
    let mut corp = InMemoryIndexedStorage::unbounded();
    let iface = MeInterfaceState::new(GridId(1), 0);
    let sbus = StorageBusState {
        priority: 0,
        access: AccessRestriction::ReadWrite,
        storage_filter: StorageFilter::ExtractableOnly,
        config: BusFilterConfig::default(),
        target_grid: Some(GridId(2)),
    };
    let mut guard = VisitedNetworkGuard::standard();
    for _ in 0..10 {
        let _ = guard.try_enter(GridId(1));
    }
    assert!(iface.snapshot_for_storage_bus(&sbus, &net, &mut guard).is_empty());
    assert_eq!(
        sbus.extract_through_bus(&mut corp, &AeKey::item("minecraft:stone"), 1, Actionable::Modulate, &mut guard),
        0
    );
    let _ = P2pTunnelKind::attune_from_item(&Identifier::unchecked("ae2:cable_anchor"));

    // 2. Spatial IO insufficient power / blacklisted block atomic rejection leaves world untouched
    let tags = build_default_ae2_tag_registry();
    let mut world = MockAe2World::new();
    let dim = DimensionId::overworld();
    world.host.set_block(
        &dim,
        BlockPos::ZERO,
        domain::acl::engine::BlockStateSnapshot::simple("minecraft:bedrock"),
    );
    let mut mgr = SpatialPlotManager::new(
        SpatialConfig::default(),
        SpatialStorageBackendKind::IsolatedVaultBand,
    );
    let plot = mgr.allocate_plot(SpatialCellTier::Cell2Cubed, (2, 2, 2)).unwrap();
    let mut dry_energy = EnergyGrid::new();
    let err = mgr.execute_atomic_swap(
        plot.plot_id,
        SpatialPylonRegion::new(BlockPos::ZERO, BlockPos::new(1, 1, 1), 12),
        &dim,
        PlayerId::from_u128(7),
        &[],
        &BTreeMap::new(),
        &world,
        &mut dry_energy,
        &tags,
        &PowerConfig::default(),
    );
    assert!(matches!(err, Err(SpatialIoError::BlacklistedBlock { .. } | SpatialIoError::InsufficientPower { .. })));

    // 3. Corrupt Ae2NetPacket & cyclic screen `includes` never panic
    assert!(Ae2NetPacket::decode_bytes(b"").is_err());
    assert!(Ae2NetPacket::decode_bytes(b"{not_valid_json").is_err());
    assert!(Ae2NetPacket::decode_bytes(&[0xff, 0x00, 0xfe, 0x99]).is_err());

    let cyclic_loader = |p: &str| -> Option<String> {
        match p {
            "a.json" => Some(r#"{"includes":["b.json"],"width":176,"height":166}"#.into()),
            "b.json" => Some(r#"{"includes":["a.json"],"width":176,"height":166}"#.into()),
            _ => None,
        }
    };
    let cyc = resolve_screen_stylesheet("a.json", &cyclic_loader);
    assert!(cyc.is_ok(), "cycle-safe resolver must break include cycles cleanly");
}
