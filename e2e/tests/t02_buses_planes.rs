//! Upstream TestPlots #15–#18: `InterfaceTestPlots.java` & `AnnihilationPlaneTests.java`.

use ae2_e2e::mk_ae2_domain as domain;
use domain::acl::automation::{InMemoryIndexedStorage, IndexedStoragePort};
use domain::acl::engine::{BlockPos, DimensionId, Identifier};
use domain::acl::resource::{Quantity, ResourceKey};
use domain::buses_planes::{
    AnnihilationPlaneState, BusFilterConfig, EmitterCompareMode, EnergyLevelEmitterState,
    ExportBusState, FormationPlaneState, ImportBusState, MeInterfaceState, StorageBusState,
    StorageLevelEmitterState, VisitedNetworkGuard,
};
use domain::contracts::{
    AccessRestriction, Actionable, Ae2Effect, FuzzyMode, RedstoneMode, RedstoneSignalState,
    StorageFilter,
};
use domain::energy_grid::{EnergyCellState, EnergyGrid, MAE_PER_AE};
use domain::grid_graph::{GridId, GridNodeId};
use domain::storage_cells::{
    AeKey, BasicStorageCellState, CellChannelKind, CellSlot, CellTier, MeDriveState,
    MeStorageNetwork, UpgradeCard,
};

fn seed_net() -> MeStorageNetwork {
    let mut net = MeStorageNetwork::new();
    let mut drive = MeDriveState::new(0);
    drive.slots[0] = Some(CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier16k,
        CellChannelKind::Item,
    )));
    net.drives.insert(GridNodeId(1), drive);
    net
}

#[test]
fn plot15_to_16_interface_import_export_and_storage_bus_passthrough() {
    let mut net = seed_net();
    let mut ext_in = InMemoryIndexedStorage::unbounded();
    let iron = AeKey::item("minecraft:iron_ingot");
    let gold = AeKey::item("minecraft:gold_ingot");
    let diamond = AeKey::item("minecraft:diamond");
    ext_in.insert_key(iron.resource.clone(), Quantity::new(100), false);
    ext_in.insert_key(gold.resource.clone(), Quantity::new(20), false);

    // Import Bus with Redstone HighSignal + Inverter + Acceleration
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
    let (m0, _) = importer.tick_import_from_port(&mut ext_in, &mut net, RedstoneSignalState::default());
    assert_eq!(m0, 0);
    let (m1, _) = importer.tick_import_from_port(
        &mut ext_in,
        &mut net,
        RedstoneSignalState {
            power: 15,
            rising_edge: true,
        },
    );
    assert_eq!(m1, 32);
    assert_eq!(net.count_key(&iron.resource), Quantity::new(32));
    assert_eq!(net.count_key(&gold.resource), Quantity::ZERO);

    // Export Bus with Crafting card emits missing autocraft request cleanly
    let mut ext_out = InMemoryIndexedStorage::unbounded();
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
    let e1 = exporter.tick_export_to_port(&mut net, &mut ext_out, RedstoneSignalState::default());
    assert_eq!(e1.moved, 1);
    let e2 = exporter.tick_export_to_port(&mut net, &mut ext_out, RedstoneSignalState::default());
    assert_eq!(e2.crafting_requests, vec![(diamond.clone(), 1)]);

    // Stocked Interface + pass-through recursion breaker
    let mut iface = MeInterfaceState::new(GridId(10), 0);
    iface.config_slots[0] = Some((iron.clone(), 16));
    iface.storage_slots[1] = Some((gold.clone(), 4));
    iface.tick_sync(&mut net);
    assert_eq!(iface.storage_slots[0], Some((iron.clone(), 16)));
    assert!(iface.storage_slots[1].is_none());
    assert_eq!(net.count_key(&gold.resource), Quantity::new(4));

    iface.config_slots[0] = None;
    let sbus = StorageBusState {
        priority: 0,
        access: AccessRestriction::ReadWrite,
        storage_filter: StorageFilter::ExtractableOnly,
        config: BusFilterConfig::default(),
        target_grid: Some(GridId(20)),
    };
    let mut guard = VisitedNetworkGuard::standard();
    assert!(guard.try_enter(GridId(10)));
    assert!(iface.snapshot_for_storage_bus(&sbus, &net, &mut guard).is_empty());
    guard.leave(GridId(10));
    assert!(!iface.snapshot_for_storage_bus(&sbus, &net, &mut guard).is_empty());
}

#[test]
fn plot17_to_18_annihilation_formation_planes_and_level_emitters() {
    let mut net = seed_net();
    let redstone = AeKey::item("minecraft:redstone");
    let pick_fresh = AeKey::item_with_components("minecraft:iron_pickaxe", Some(1), Some(100));
    let pick_worn = AeKey::item_with_components("minecraft:iron_pickaxe", Some(2), Some(20));
    net.insert_ae(pick_fresh.clone(), 2, Actionable::Modulate);
    net.insert_ae(pick_worn.clone(), 1, Actionable::Modulate);

    let snap = net.snapshot_counter();
    let mut st_emit = StorageLevelEmitterState {
        tracked_key: Some(pick_fresh),
        threshold: 3,
        compare: EmitterCompareMode::EmitWhenAboveOrEqual,
        fuzzy: Some(FuzzyMode::IgnoreAll),
        emit_for_crafting: false,
        crafting_active: false,
        powered: true,
    };
    assert_eq!(st_emit.redstone_output(&snap), 15);
    st_emit.fuzzy = Some(FuzzyMode::Percent99);
    assert_eq!(st_emit.redstone_output(&snap), 0);

    let mut egrid = EnergyGrid::new();
    let mut cell = EnergyCellState::standard();
    cell.inject(60_000 * MAE_PER_AE, Actionable::Modulate);
    egrid.cells.insert(GridNodeId(1), cell);

    let e_emit = EnergyLevelEmitterState {
        threshold_mae: 50_000 * MAE_PER_AE,
        compare: EmitterCompareMode::EmitWhenAboveOrEqual,
        powered: true,
    };
    assert_eq!(e_emit.redstone_output(&egrid), 15);

    // Annihilation Plane: Silk Touch, Fortune III, Bedrock blacklist, Full-ME safe block protection
    let silk = AnnihilationPlaneState {
        silk_touch: true,
        ..Default::default()
    };
    assert!(
        silk.try_harvest_block(
            &Identifier::unchecked("minecraft:bedrock"),
            &[(redstone.clone(), 4)],
            &mut net,
            &mut egrid,
        )
        .is_err()
    );
    let sd = silk
        .try_harvest_block(
            &Identifier::unchecked("minecraft:redstone_ore"),
            &[(redstone.clone(), 4)],
            &mut net,
            &mut egrid,
        )
        .unwrap();
    assert_eq!(sd[0].0, AeKey::item("minecraft:redstone_ore"));

    let fort = AnnihilationPlaneState {
        fortune_level: 3,
        ..Default::default()
    };
    let fd = fort
        .try_harvest_block(
            &Identifier::unchecked("minecraft:redstone_ore"),
            &[(redstone, 4)],
            &mut net,
            &mut egrid,
        )
        .unwrap();
    assert_eq!(fd[0].1, 7);

    let mut zero_net = MeStorageNetwork::new();
    assert!(
        fort.try_harvest_block(
            &Identifier::unchecked("minecraft:stone"),
            &[(AeKey::item("minecraft:cobblestone"), 1)],
            &mut zero_net,
            &mut egrid,
        )
        .is_err()
    );

    // Formation Plane block placement vs item drop
    let dim = DimensionId::overworld();
    let pos = BlockPos::new(2, 64, 2);
    let place = FormationPlaneState {
        place_as_block: true,
        config: BusFilterConfig::default(),
        priority: 0,
    };
    let (placed, pfx) = place.insert_via_plane(
        AeKey::item("minecraft:stone"),
        1,
        &dim,
        pos,
        true,
        Actionable::Modulate,
    );
    assert_eq!(placed, 1);
    assert!(matches!(pfx[0], Ae2Effect::SetBlock { .. }));
    assert!(matches!(
        ResourceKey::item("minecraft:stone"),
        ResourceKey::Item(_)
    ));
}
