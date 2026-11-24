//! Upstream TestPlots #11–#14: `IOPortTestPlots.java` & `InternalInventoryTransactionTestPlots.java`.

use ae2_e2e::mk_ae2_domain as domain;
use domain::acl::automation::IndexedStoragePort;
use domain::acl::resource::Quantity;
use domain::contracts::{Actionable, FuzzyMode};
use domain::grid_graph::GridNodeId;
use domain::storage_cells::{
    AeKey, BasicStorageCellState, CellChannelKind, CellLedState, CellSlot, CellTier,
    CellWorkbenchState, CondenserMode, CreativeCellState, IoPortDirection, IoPortOperationMode,
    IoPortState, KeyCounter, MatterCondenserState, MeChestState, MeDriveState, MeStorageNetwork,
    PortableCellState, UpgradeCard, ViewCellState,
};

#[test]
fn plot11_to_12_ioport_u128_transactions_and_zero_dupe_rollback() {
    let mut net = MeStorageNetwork::new();
    let mut drive = MeDriveState::new(10);
    drive.slots[0] = Some(CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier16k,
        CellChannelKind::Item,
    )));
    net.drives.insert(GridNodeId(1), drive);

    // Simulate + Modulate u128 counter beyond u64::MAX
    let certus = AeKey::item("ae2:certus_quartz_crystal");
    let huge: u128 = (u64::MAX as u128) + 99_999;
    let mut kc = KeyCounter::new();
    kc.add(certus.clone(), huge);
    assert_eq!(kc.get(&certus), huge);
    assert_eq!(kc.remove(&certus, 99_999), 99_999);
    assert_eq!(kc.get(&certus), u64::MAX as u128);

    // Seed source item cell and transfer into network via 5-card IO Port
    let mut src_cell = BasicStorageCellState::new(CellTier::Tier4k, CellChannelKind::Item);
    assert_eq!(src_cell.insert(certus.clone(), 500, Actionable::Simulate), 500);
    assert_eq!(src_cell.contents.get(&certus), 0);
    assert_eq!(src_cell.insert(certus.clone(), 500, Actionable::Modulate), 500);

    // Two-phase rollback check against wrong-channel fluid cell
    let mut src_slot = CellSlot::Basic(src_cell);
    let mut fluid_slot = CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier1k,
        CellChannelKind::Fluid,
    ));
    assert_eq!(
        MeStorageNetwork::transfer_between_cells(&mut src_slot, &mut fluid_slot, &certus, 128),
        0
    );
    assert_eq!(src_slot.extract(&certus, 10_000, Actionable::Simulate), 500);

    let mut ioport = IoPortState {
        direction: IoPortDirection::CellToNetwork,
        operation_mode: IoPortOperationMode::Empty,
        acceleration_cards: 5,
        ..Default::default()
    };
    assert_eq!(ioport.items_per_tick(), 4_096);
    ioport.input_slots[0] = Some(src_slot);
    let moved = ioport.tick_transfer(&mut net);
    assert_eq!(moved, 500);
    assert!(ioport.input_slots[0].is_none());
    assert!(ioport.output_slots[0].is_some());
    assert_eq!(net.count_key(&certus.resource), Quantity::new(500));

    // NetworkToCell refills cell back out of network
    ioport.direction = IoPortDirection::NetworkToCell;
    ioport.input_slots[0] = ioport.output_slots[0].take();
    let _moved_back = ioport.tick_transfer(&mut net);
    assert_eq!(net.count_key(&certus.resource), Quantity::ZERO);
}

#[test]
fn plot13_to_14_workbench_upgrades_portable_creative_chest_and_condenser() {
    let stone = AeKey::item("minecraft:stone");
    let dirt = AeKey::item("minecraft:dirt");
    let gravel = AeKey::item("minecraft:gravel");

    // 1k byte limit & 63 distinct types limit
    let mut c63 = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    for i in 0..63 {
        assert_eq!(
            c63.insert(AeKey::item(format!("ae2:t_{i}")), 1, Actionable::Modulate),
            1
        );
    }
    assert_eq!(c63.led_state(), CellLedState::TypesFull);
    assert_eq!(
        c63.insert(AeKey::item("ae2:t_64"), 1, Actionable::Modulate),
        0
    );

    // EqualDistribution prevents single item starving partition
    let mut eq = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    eq.partition = vec![stone.clone(), dirt.clone()];
    eq.upgrades.push(UpgradeCard::EqualDistribution);
    assert_eq!(eq.insert(stone.clone(), 8_000, Actionable::Modulate), 4_032);
    assert_eq!(eq.insert(dirt.clone(), 8_000, Actionable::Modulate), 4_032);

    // Inverter + OverflowDestruction + Workbench copy
    let mut inv = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    inv.partition = vec![stone.clone()];
    inv.upgrades.push(UpgradeCard::Inverter);
    assert_eq!(inv.insert(stone.clone(), 64, Actionable::Modulate), 0);
    assert_eq!(inv.insert(dirt.clone(), 64, Actionable::Modulate), 64);

    let mut void_c = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    void_c.upgrades.push(UpgradeCard::OverflowDestruction);
    assert_eq!(void_c.insert(stone.clone(), 9_000, Actionable::Modulate), 9_000);
    assert_eq!(void_c.contents.get(&stone), 8_128);
    assert_eq!(void_c.voided_total, 872);

    let mut wb = CellWorkbenchState::default();
    wb.cell = Some(inv);
    assert_eq!(wb.partition_from_cell_contents(), 1);
    assert!(wb.apply_to_cell());
    assert_eq!(wb.cell.as_ref().unwrap().partition, vec![dirt.clone()]);

    // Portable, Creative, View, ME Chest, Matter Condenser
    let mut pcell = PortableCellState::new(CellTier::Tier1k, CellChannelKind::Item);
    pcell.stored_mae = 500;
    assert_eq!(pcell.insert_with_power(stone.clone(), 32, Actionable::Modulate), 32);
    assert_eq!(pcell.stored_mae, 0);

    let mut creative = CreativeCellState::default();
    creative.configured_keys.insert(gravel.clone());
    assert_eq!(creative.extract(&gravel, 5_000_000, Actionable::Modulate), 5_000_000);

    let view = ViewCellState {
        partition: vec![stone.clone()],
        has_fuzzy: false,
        has_inverter: false,
        fuzzy_mode: FuzzyMode::IgnoreAll,
    };
    assert!(view.allows(&stone) && !view.allows(&dirt));

    let mut chest = MeChestState::new(0);
    chest.slot = Some(CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier1k,
        CellChannelKind::Item,
    )));
    assert!(chest.slot.is_some());

    let mut cond = MatterCondenserState {
        mode: CondenserMode::Singularity,
        installed_component: Some(CellTier::Tier1k),
        ..Default::default()
    };
    assert_eq!(cond.insert_matter(256_000), 0);
    cond.installed_component = Some(CellTier::Tier64k);
    assert_eq!(cond.insert_matter(256_000), 256_000);
    assert_eq!(cond.singularities_out, 1);
}
