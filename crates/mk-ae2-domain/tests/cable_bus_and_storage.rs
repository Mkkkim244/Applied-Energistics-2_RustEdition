use mk_ae2_domain::acl::automation::IndexedStoragePort;
use mk_ae2_domain::acl::engine::Identifier;
use mk_ae2_domain::acl::materials::TagRegistry;
use mk_ae2_domain::acl::resource::{ArcaneChannel, Quantity, ResourceKey};
use mk_ae2_domain::cable_bus::{
    CableBusState, CablePartKind, CableType, CoreCableState, FacadeState, IlluminatedPanelTier,
    SubVoxelHit,
};
use mk_ae2_domain::contracts::{AEColor, Actionable, Facing, FuzzyMode};
use mk_ae2_domain::grid_graph::{GridEdgeKind, GridNodeId};
use mk_ae2_domain::storage_cells::{
    AeKey, BasicStorageCellState, CellChannelKind, CellLedState, CellSlot, CellTier,
    CellWorkbenchState, CondenserMode, CreativeCellState, IoPortDirection, IoPortOperationMode,
    IoPortState, KeyCounter, MatterCondenserState, MeChestState, MeDriveState, MeStorageNetwork,
    PortableCellState, UpgradeCard, ViewCellState,
};

#[test]
fn cable_bus_connections_dense_rules_light_states_and_subvoxel_raycast() {
    let mut bus_a = CableBusState::new();
    let mut core_a = CoreCableState::new(CableType::Smart, AEColor::Blue);
    core_a.set_connected(Facing::North, true);
    core_a.set_connected(Facing::East, true);
    bus_a.set_core_cable(core_a).unwrap();

    // Blue connects to Blue and Fluix (Transparent), rejects Red.
    let mut bus_red = CableBusState::new();
    bus_red
        .set_core_cable(CoreCableState::new(CableType::Covered, AEColor::Red))
        .unwrap();
    assert_eq!(bus_a.connection_to_neighbor(Facing::East, &bus_red), None);

    let mut bus_fluix = CableBusState::new();
    bus_fluix
        .set_core_cable(CoreCableState::new(CableType::Glass, AEColor::Transparent))
        .unwrap();
    assert_eq!(
        bus_a.connection_to_neighbor(Facing::East, &bus_fluix),
        Some(GridEdgeKind::Full)
    );

    // CableAnchor separates touching buses cleanly.
    bus_a.attach_part(Facing::East, CablePartKind::CableAnchor).unwrap();
    assert_eq!(bus_a.connection_to_neighbor(Facing::East, &bus_fluix), None);
    bus_a.remove_part(Facing::East);

    // QuartzFiber makes PowerOnly edge across separated colors/subgrids.
    bus_a.attach_part(Facing::East, CablePartKind::QuartzFiber).unwrap();
    assert_eq!(
        bus_a.connection_to_neighbor(Facing::East, &bus_red),
        Some(GridEdgeKind::PowerOnly)
    );

    // Normal & inverted ToggleBus gating.
    bus_a.attach_part(
        Facing::West,
        CablePartKind::ToggleBus {
            inverted: false,
            powered: false,
        },
    )
    .unwrap();
    assert_eq!(bus_a.connection_to_neighbor(Facing::West, &bus_fluix), None);
    bus_a.remove_part(Facing::West);
    bus_a.attach_part(
        Facing::West,
        CablePartKind::ToggleBus {
            inverted: true,
            powered: false,
        },
    )
    .unwrap();
    assert_eq!(
        bus_a.connection_to_neighbor(Facing::West, &bus_fluix),
        Some(GridEdgeKind::Full)
    );

    // Dense cable accepts Facades but rejects directional parts.
    let mut dense = CableBusState::new();
    dense
        .set_core_cable(CoreCableState::new(CableType::DenseSmart, AEColor::Transparent))
        .unwrap();
    assert!(dense.attach_part(Facing::Up, CablePartKind::ImportBus).is_err());
    dense
        .attach_facade(
            Facing::Up,
            FacadeState::new(Identifier::unchecked("minecraft:glowstone"), 15, true),
        )
        .unwrap();
    let d_key = dense.blockstate_key();
    assert!(d_key.solid_facade);
    assert_eq!(d_key.light_tier, 15);

    // 19-box subvoxel raycast priority: Facade -> Part -> CableArm -> CoreCable.
    let mut ray_bus = CableBusState::new();
    let mut ray_core = CoreCableState::new(CableType::Smart, AEColor::Transparent);
    ray_core.set_connected(Facing::North, true);
    ray_bus.set_core_cable(ray_core).unwrap();
    ray_bus
        .attach_part(
            Facing::North,
            CablePartKind::IlluminatedPanel {
                tier: IlluminatedPanelTier::Dark,
                color: AEColor::White,
            },
        )
        .unwrap();
    assert_eq!(ray_bus.blockstate_key().light_tier, 5);
    ray_bus
        .attach_facade(
            Facing::North,
            FacadeState::new(Identifier::unchecked("minecraft:stone"), 0, false),
        )
        .unwrap();

    // Ray shooting +Z into North face hits Facade first -> remove -> hits Part -> remove -> hits CableArm -> disconnect arm -> hits Core.
    let origin = [0.5, 0.5, -1.0];
    let dir = [0.0, 0.0, 1.0];
    assert_eq!(
        ray_bus.raycast_subvoxel(origin, dir, 5.0).unwrap().0,
        SubVoxelHit::Facade(Facing::North)
    );
    ray_bus.remove_facade(Facing::North);
    assert_eq!(
        ray_bus.raycast_subvoxel(origin, dir, 5.0).unwrap().0,
        SubVoxelHit::Part(Facing::North)
    );
    ray_bus.remove_part(Facing::North);
    assert_eq!(
        ray_bus.raycast_subvoxel(origin, dir, 5.0).unwrap().0,
        SubVoxelHit::CableArm(Facing::North)
    );
    ray_bus.core.as_mut().unwrap().set_connected(Facing::North, false);
    assert_eq!(
        ray_bus.raycast_subvoxel(origin, dir, 5.0).unwrap().0,
        SubVoxelHit::CoreCable
    );
}

#[test]
fn aekey_roundtrip_exact_cell_byte_math_and_upgrade_cards() {
    // 1. ResourceKey roundtrips & u128 overflow immunity + Fuzzy split percentiles.
    let mana = AeKey::mana();
    assert_eq!(
        mana.to_resource_key(),
        ResourceKey::Arcane(ArcaneChannel::Mana)
    );
    let mut counter = KeyCounter::new();
    let big_amt = (u64::MAX as u128) + 123_456;
    counter.add(mana.clone(), big_amt);
    assert_eq!(counter.get(&mana), big_amt);

    let full_pick = AeKey::item_with_components("minecraft:diamond_pickaxe", Some(1), Some(100));
    let near_full_pick = AeKey::item_with_components("minecraft:diamond_pickaxe", Some(2), Some(99));
    let worn_pick = AeKey::item_with_components("minecraft:diamond_pickaxe", Some(3), Some(40));
    let broken_pick = AeKey::item_with_components("minecraft:diamond_pickaxe", Some(4), Some(10));

    assert!(worn_pick.matches_fuzzy(&full_pick, FuzzyMode::IgnoreAll));
    assert!(near_full_pick.matches_fuzzy(&full_pick, FuzzyMode::Percent99));
    assert!(!worn_pick.matches_fuzzy(&full_pick, FuzzyMode::Percent99));
    assert!(broken_pick.matches_fuzzy(&worn_pick, FuzzyMode::Percent50));
    assert!(!broken_pick.matches_fuzzy(&worn_pick, FuzzyMode::Percent25));

    // 2. Exact 1k Item cell byte math: (1024 - 8) * 8 = 8,128 single type; 63 types -> (1024 - 504) * 8 = 4,160.
    let mut cell1 = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    assert_eq!(cell1.led_state(), CellLedState::Empty);
    let stone = AeKey::item("minecraft:stone");
    assert_eq!(cell1.insert(stone.clone(), 10_000, Actionable::Modulate), 8_128);
    assert_eq!(cell1.free_bytes(), 0);
    assert_eq!(cell1.led_state(), CellLedState::Full);
    // Reject fluids cleanly in an Item cell.
    assert_eq!(
        cell1.insert(AeKey::fluid("minecraft:water"), 1_000, Actionable::Modulate),
        0
    );

    let mut cell63 = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    let mut sum = 0u128;
    for i in 0..63 {
        sum += cell63.insert(AeKey::item(format!("ae2:test_{i}")), 1, Actionable::Modulate);
    }
    assert_eq!(sum, 63);
    assert_eq!(cell63.stored_types(), 63);
    assert_eq!(cell63.led_state(), CellLedState::TypesFull);
    assert_eq!(
        cell63.insert(AeKey::item("ae2:test_64th"), 1, Actionable::Modulate),
        0
    );

    // 3. Fluid 1k cell (5 types, 8,000 mB / byte -> (1024 - 8)*8000 = 8,128,000 mB).
    let mut fcell = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Fluid);
    let water = AeKey::fluid("minecraft:water");
    assert_eq!(
        fcell.insert(water.clone(), 10_000_000, Actionable::Modulate),
        8_128_000
    );

    // 4. EqualDistribution anti-starvation on partitioned cell.
    let mut eq_cell = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    let dirt = AeKey::item("minecraft:dirt");
    eq_cell.partition = vec![stone.clone(), dirt.clone()];
    eq_cell.upgrades.push(UpgradeCard::EqualDistribution);
    assert_eq!(eq_cell.insert(stone.clone(), 8_000, Actionable::Modulate), 4_032);
    assert_eq!(eq_cell.insert(dirt.clone(), 8_000, Actionable::Modulate), 4_032);

    // 5. Inverter blacklist + Fuzzy partition.
    let mut inv_cell = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    inv_cell.partition = vec![stone.clone()];
    inv_cell.upgrades.push(UpgradeCard::Inverter);
    assert_eq!(inv_cell.insert(stone.clone(), 10, Actionable::Modulate), 0);
    assert_eq!(inv_cell.insert(dirt.clone(), 10, Actionable::Modulate), 10);

    let mut fz_cell = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    fz_cell.partition = vec![worn_pick.clone()];
    fz_cell.fuzzy_mode = FuzzyMode::Percent75;
    fz_cell.upgrades.push(UpgradeCard::Fuzzy);
    assert_eq!(fz_cell.insert(broken_pick.clone(), 1, Actionable::Modulate), 1);
    assert_eq!(fz_cell.insert(full_pick.clone(), 1, Actionable::Modulate), 0);

    // 6. OverflowDestruction voids ONLY already-stored/whitelisted overflow, never unpartitioned strangers!
    let mut void_cell = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    void_cell.upgrades.push(UpgradeCard::OverflowDestruction);
    assert_eq!(void_cell.insert(stone.clone(), 9_000, Actionable::Modulate), 9_000);
    assert_eq!(void_cell.contents.get(&stone), 8_128);
    assert_eq!(void_cell.voided_total, 872);
    assert_eq!(void_cell.insert(dirt.clone(), 50, Actionable::Modulate), 0);
    assert_eq!(void_cell.voided_total, 872);
}

#[test]
fn drive_chest_workbench_ioport_condenser_and_indexed_storage_port() {
    // 1. Portable Cell power consumption + empty depletion guard.
    let mut pcell = PortableCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    let certus = AeKey::item("ae2:certus_quartz_crystal");
    pcell.stored_mae = 500;
    assert_eq!(pcell.insert_with_power(certus.clone(), 64, Actionable::Modulate), 64);
    assert_eq!(pcell.stored_mae, 0);
    assert_eq!(pcell.extract_with_power(&certus, 16, Actionable::Modulate), 0);

    // 2. Creative Cell & View Cell filter.
    let mut creative = CreativeCellState::default();
    creative.configured_keys.insert(certus.clone());
    assert_eq!(creative.extract(&certus, 1_000_000, Actionable::Modulate), 1_000_000);

    let view = ViewCellState {
        partition: vec![certus.clone()],
        has_fuzzy: false,
        has_inverter: false,
        fuzzy_mode: FuzzyMode::IgnoreAll,
    };
    assert!(view.allows(&certus));
    assert!(!view.allows(&AeKey::item("minecraft:cobblestone")));

    // 3. Cell Workbench snapshot + apply.
    let mut wb = CellWorkbenchState::default();
    let mut cell = BasicStorageCellState::new(CellTier::Tier4k, CellChannelKind::Item);
    cell.insert(certus.clone(), 128, Actionable::Modulate);
    wb.cell = Some(cell);
    assert_eq!(wb.partition_from_cell_contents(), 1);
    wb.fuzzy_mode = FuzzyMode::Percent75;
    assert!(wb.apply_to_cell());
    assert_eq!(wb.cell.as_ref().unwrap().partition, vec![certus.clone()]);

    // 4. Priority-ordered MeStorageNetwork + zero-dupe two-phase rollback + IndexedStoragePort!
    let mut net = MeStorageNetwork::new();
    let mut high_drive = MeDriveState::new(100);
    let mut high_cell = BasicStorageCellState::new(CellTier::Tier4k, CellChannelKind::Item);
    high_cell.partition = vec![certus.clone()];
    high_drive.slots[0] = Some(CellSlot::Basic(high_cell));
    assert_eq!(high_drive.idle_power_mae(), 2_000);

    let mut low_drive = MeDriveState::new(10);
    low_drive.slots[0] = Some(CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier4k,
        CellChannelKind::Item,
    )));

    net.drives.insert(GridNodeId(1), low_drive);
    net.drives.insert(GridNodeId(2), high_drive);
    let mut chest = MeChestState::new(50);
    chest.slot = Some(CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier1k,
        CellChannelKind::Item,
    )));
    net.chests.insert(GridNodeId(3), chest);

    // Inserting Certus routes to highest priority Drive (id 2).
    assert_eq!(net.insert_ae(certus.clone(), 500, Actionable::Modulate), 500);
    if let Some(CellSlot::Basic(b)) = &net.drives.get(&GridNodeId(2)).unwrap().slots[0] {
        assert_eq!(b.contents.get(&certus), 500);
    } else {
        panic!("expected basic cell");
    }

    // Two-phase transfer_between_cells leaves state clean if dst rejects (wrong channel / full).
    let mut src_slot = CellSlot::Basic(wb.cell.take().unwrap());
    let mut dst_full_slot = CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier1k,
        CellChannelKind::Fluid,
    ));
    assert_eq!(
        MeStorageNetwork::transfer_between_cells(&mut src_slot, &mut dst_full_slot, &certus, 64),
        0
    );
    assert_eq!(src_slot.extract(&certus, 999, Actionable::Simulate), 128);

    // IndexedStoragePort tag query & extraction (`mk_acl::automation`).
    let mut tags = TagRegistry::new();
    let tag = Identifier::unchecked("c:gems/certus_quartz");
    tags.add_item_tag(tag.clone(), Identifier::unchecked("ae2:certus_quartz_crystal"));
    assert_eq!(net.count_tag(&tag, &tags), Quantity::new(500));
    let taken_tag = net.extract_tag(&tag, &tags, Quantity::new(150), false);
    assert_eq!(taken_tag, vec![(ResourceKey::item("ae2:certus_quartz_crystal"), Quantity::new(150))]);
    assert_eq!(net.count_key(&ResourceKey::item("ae2:certus_quartz_crystal")), Quantity::new(350));

    // 5. IO Port CellToNetwork transfer + auto-eject to output_slots.
    let mut ioport = IoPortState {
        direction: IoPortDirection::CellToNetwork,
        operation_mode: IoPortOperationMode::Empty,
        acceleration_cards: 5,
        ..Default::default()
    };
    assert_eq!(ioport.items_per_tick(), 4_096);
    ioport.input_slots[0] = Some(src_slot);
    let moved = ioport.tick_transfer(&mut net);
    assert_eq!(moved, 128);
    assert!(ioport.input_slots[0].is_none());
    assert!(ioport.output_slots[0].is_some());
    assert_eq!(net.count_key(&ResourceKey::item("ae2:certus_quartz_crystal")), Quantity::new(478));

    // 6. Matter Condenser component gating: 256 -> Matter Ball, 256_000 -> Singularity.
    let mut cond = MatterCondenserState {
        mode: CondenserMode::Singularity,
        installed_component: Some(CellTier::Tier1k),
        ..Default::default()
    };
    assert_eq!(cond.insert_matter(256_000), 0); // 1k cannot condense Singularities!
    cond.installed_component = Some(CellTier::Tier64k);
    assert_eq!(cond.insert_matter(512_000), 512_000);
    assert_eq!(cond.singularities_out, 2);

    cond.mode = CondenserMode::MatterBalls;
    cond.installed_component = Some(CellTier::Tier1k);
    assert_eq!(cond.insert_matter(512), 512);
    assert_eq!(cond.matter_balls_out, 2);
}
