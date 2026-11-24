//! Upstream TestPlots #23–#27: `AutoCraftingTestPlots.java`, `CraftingTerminalTestPlots.java`,
//! `InvalidPatternTestPlot.java`, `PatternProviderPlots.java`, & `PatternProviderLockModePlots.java`.

use std::collections::BTreeMap;

use ae2_e2e::mk_ae2_domain as domain;
use domain::acl::automation::{
    AutomationError, InMemoryIndexedStorage, IndexedStoragePort, PatternBatch, PatternCraftState,
    PatternCraftable, PatternOutput,
};
use domain::acl::engine::{BlockPos, Identifier};
use domain::acl::resource::Quantity;
use domain::autocrafting_dag::calculate_crafting_plan;
use domain::contracts::{Actionable, RedstoneSignalState};
use domain::crafting_cpu::{
    CpuBlockKind, CpuValidationError, CraftingCpuCluster, CraftingCpuManager, ExecutingJobStatus,
    LockCraftingMode, MolecularAssemblerState, PatternProviderState, validate_crafting_cpu_cuboid,
};
use domain::grid_graph::GridNodeId;
use domain::pattern_encoder::{
    EncodedPattern, PatternAccessTerminalState, PatternEncodingTerminalState, PatternId,
    PatternProviderGroup, PatternSlotSpec,
};
use domain::storage_cells::{
    AeKey, BasicStorageCellState, CellChannelKind, CellSlot, CellTier, KeyCounter, MeDriveState,
    MeStorageNetwork,
};

fn net_with(stock: &[(AeKey, u128)]) -> MeStorageNetwork {
    let mut net = MeStorageNetwork::new();
    let mut drive = MeDriveState::new(0);
    drive.slots[0] = Some(CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier64k,
        CellChannelKind::Item,
    )));
    drive.slots[1] = Some(CellSlot::Basic(BasicStorageCellState::new(
        CellTier::Tier64k,
        CellChannelKind::Fluid,
    )));
    net.drives.insert(GridNodeId(1), drive);
    for (k, amt) in stock {
        net.insert_ae(k.clone(), *amt, Actionable::Modulate);
    }
    net
}

#[test]
fn plot23_to_25_dag_solver_four_pattern_types_and_invalid_pattern_rejection() {
    let plank = AeKey::item("minecraft:oak_planks");
    let spruce = AeKey::item("minecraft:spruce_planks");
    let stick = AeKey::item("minecraft:stick");
    let pick = AeKey::item("minecraft:iron_pickaxe");
    let iron = AeKey::item("minecraft:iron_ingot");
    let diamond_sw = AeKey::item("minecraft:diamond_sword");
    let netherite_ing = AeKey::item("minecraft:netherite_ingot");
    let template = AeKey::item("minecraft:netherite_upgrade_smithing_template");
    let netherite_sw = AeKey::item("minecraft:netherite_sword");
    let stone = AeKey::item("minecraft:stone");
    let bricks = AeKey::item("minecraft:stone_bricks");

    let mut subs = BTreeMap::new();
    subs.insert(plank.clone(), vec![spruce.clone()]);
    let pat_sticks = EncodedPattern::encode_crafting(
        PatternId(1),
        Identifier::unchecked("minecraft:stick"),
        [
            Some(plank.clone()),
            None,
            None,
            Some(plank),
            None,
            None,
            None,
            None,
            None,
        ],
        stick.clone(),
        4,
        true,
        false,
        &subs,
        &BTreeMap::new(),
    )
    .unwrap();
    let pat_pick = EncodedPattern::encode_crafting(
        PatternId(2),
        Identifier::unchecked("minecraft:iron_pickaxe"),
        [
            Some(iron.clone()),
            Some(iron.clone()),
            Some(iron.clone()),
            None,
            Some(stick.clone()),
            None,
            None,
            Some(stick),
            None,
        ],
        pick.clone(),
        1,
        true,
        false,
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
    .unwrap();
    let pat_smith = EncodedPattern::encode_smithing(
        PatternId(3),
        Identifier::unchecked("minecraft:netherite_sword"),
        template,
        diamond_sw,
        netherite_ing,
        netherite_sw,
        false,
    )
    .unwrap();
    let pat_stone = EncodedPattern::encode_stonecutting(
        PatternId(4),
        Identifier::unchecked("minecraft:stone_bricks"),
        stone,
        bricks,
        1,
        false,
    )
    .unwrap();
    assert_eq!(pat_smith.inputs.len(), 3);
    assert_eq!(pat_stone.inputs.len(), 1);

    // Invalid empty patterns fail cleanly
    assert!(
        EncodedPattern::encode_processing(
            PatternId(99),
            Identifier::unchecked("ae2:invalid_empty"),
            Vec::new(),
            Vec::new(),
        )
        .is_err()
    );

    // Encoding Terminal + Pattern Access Terminal visibility check
    let mut enc = PatternEncodingTerminalState {
        blank_patterns: 1,
        ..Default::default()
    };
    enc.try_encode(pat_sticks.clone()).unwrap();
    assert_eq!(enc.blank_patterns, 0);
    assert!(enc.try_encode(pat_pick.clone()).is_err());
    let pat_access = PatternAccessTerminalState {
        groups: vec![
            PatternProviderGroup {
                provider_node: GridNodeId(10),
                group_name: "Smeltery".into(),
                visible: true,
                slots: vec![Some(pat_smith), Some(pat_stone)],
            },
            PatternProviderGroup {
                provider_node: GridNodeId(11),
                group_name: "Hidden".into(),
                visible: false,
                slots: vec![Some(pat_sticks.clone())],
            },
        ],
    };
    assert_eq!(pat_access.search("netherite").len(), 1);
    assert_eq!(pat_access.search("stick").len(), 0);

    // Substitute plank -> spruce & cycle detection
    let mut stock = KeyCounter::new();
    stock.add(spruce.clone(), 2);
    stock.add(iron.clone(), 6);
    let plan = calculate_crafting_plan(&pick, 2, &stock, &[pat_sticks, pat_pick]);
    assert!(!plan.simulated && plan.missing_ingredients.is_empty());
    assert_eq!(plan.used_from_stock.get(&spruce), Some(&2));
    assert_eq!(plan.used_from_stock.get(&iron), Some(&6));

    // Cyclic pattern A <-> B terminates with cycle_detected = Some
    let ca = AeKey::item("ae2:cyc_a");
    let cb = AeKey::item("ae2:cyc_b");
    let p_ab = EncodedPattern::encode_processing(
        PatternId(20),
        Identifier::unchecked("ae2:ab"),
        vec![PatternSlotSpec::exact(cb.clone(), 1)],
        vec![(ca.clone(), 1)],
    )
    .unwrap();
    let p_ba = EncodedPattern::encode_processing(
        PatternId(21),
        Identifier::unchecked("ae2:ba"),
        vec![PatternSlotSpec::exact(ca.clone(), 1)],
        vec![(cb, 1)],
    )
    .unwrap();
    let cyc = calculate_crafting_plan(&ca, 1, &KeyCounter::new(), &[p_ab, p_ba]);
    assert!(cyc.simulated && cyc.cycle_detected.is_some());
}

#[derive(Default)]
struct DummyProcessor {
    active: Option<PatternBatch>,
    done: Option<(u64, Vec<PatternOutput>, Vec<PatternOutput>)>,
}

impl PatternCraftable for DummyProcessor {
    fn can_accept(&self, _: &PatternBatch) -> bool {
        self.active.is_none() && self.done.is_none()
    }

    fn inject_batch(&mut self, batch: PatternBatch) -> Result<(), AutomationError> {
        if !self.can_accept(&batch) {
            return Err(AutomationError::MachineBusy);
        }
        self.active = Some(batch);
        Ok(())
    }

    fn poll_state(&self) -> PatternCraftState {
        if let Some((batch_id, outputs, returned_catalysts)) = &self.done {
            PatternCraftState::Completed {
                batch_id: *batch_id,
                outputs: outputs.clone(),
                returned_catalysts: returned_catalysts.clone(),
            }
        } else if let Some(b) = &self.active {
            PatternCraftState::Crafting {
                batch_id: b.batch_id,
                progress_bps: 5_000,
            }
        } else {
            PatternCraftState::Idle
        }
    }

    fn collect_outputs(&mut self) -> Option<(Vec<PatternOutput>, Vec<PatternOutput>)> {
        self.done.take().map(|(_, o, c)| (o, c))
    }
}

#[test]
fn plot26_to_27_cpu_multiblock_provider_blocking_and_all_lock_modes() {
    // 1. CPU cuboid validator rejects hollow frame or missing storage block
    let mut no_store = BTreeMap::new();
    no_store.insert(BlockPos::ZERO, CpuBlockKind::CraftingAccelerator);
    assert_eq!(
        validate_crafting_cpu_cuboid(&no_store),
        Err(CpuValidationError::NoStorageBlock)
    );

    let mut cube = BTreeMap::new();
    cube.insert(BlockPos::new(0, 64, 0), CpuBlockKind::CraftingStorage(CellTier::Tier64k));
    cube.insert(BlockPos::new(1, 64, 0), CpuBlockKind::CraftingAccelerator);
    let specs = validate_crafting_cpu_cuboid(&cube).unwrap();
    assert_eq!(specs.total_storage_bytes, 65_536);
    assert_eq!(specs.co_processors, 2);

    // 2. Blocking Mode + LockUntilPrimaryReturned / LockUntilAllReturned / LockUntilRedstonePulse
    let iron = AeKey::item("minecraft:iron_ingot");
    let primary = AeKey::item("ae2:logic_processor");
    let byproduct = AeKey::item("ae2:silicon");
    let pat_multi = EncodedPattern::encode_processing(
        PatternId(30),
        Identifier::unchecked("ae2:multi"),
        vec![PatternSlotSpec::exact(iron.clone(), 1)],
        vec![(primary.clone(), 1), (byproduct.clone(), 1)],
    )
    .unwrap();

    let sig_low = RedstoneSignalState::default();
    let sig_pulse = RedstoneSignalState {
        power: 15,
        rising_edge: true,
    };

    // LockUntilAllReturned stays locked until BOTH primary and byproduct return
    let mut prov_all = PatternProviderState::new(GridNodeId(1));
    prov_all.lock_mode = LockCraftingMode::LockUntilAllReturned;
    let mut chest = InMemoryIndexedStorage::unbounded();
    prov_all.dispatch_to_port(&pat_multi, &mut chest, sig_low).unwrap();
    assert!(prov_all.locked);
    prov_all.on_item_returned(&primary, 1);
    assert!(prov_all.locked);
    prov_all.on_item_returned(&byproduct, 1);
    assert!(!prov_all.locked);

    // LockUntilPrimaryReturned unlocks immediately on primary return
    let mut prov_prim = PatternProviderState::new(GridNodeId(2));
    prov_prim.lock_mode = LockCraftingMode::LockUntilPrimaryReturned;
    let mut dummy = DummyProcessor::default();
    prov_prim.dispatch_to_craftable(&pat_multi, &mut dummy, sig_low).unwrap();
    assert!(prov_prim.locked);
    prov_prim.on_item_returned(&primary, 1);
    assert!(!prov_prim.locked);

    // LockUntilRedstonePulse stays locked across returns until rising edge pulse
    let mut prov_rs = PatternProviderState::new(GridNodeId(3));
    prov_rs.lock_mode = LockCraftingMode::LockUntilRedstonePulse;
    let mut chest2 = InMemoryIndexedStorage::unbounded();
    prov_rs.dispatch_to_port(&pat_multi, &mut chest2, sig_low).unwrap();
    prov_rs.on_item_returned(&primary, 1);
    prov_rs.on_item_returned(&byproduct, 1);
    assert!(prov_rs.locked);
    prov_rs.pulse_redstone(sig_pulse);
    assert!(!prov_rs.locked);

    // 3. End-to-end CraftingCpuManager job execution via Molecular Assembler
    let stick = AeKey::item("minecraft:stick");
    let plank = AeKey::item("minecraft:oak_planks");
    let pat_stick = EncodedPattern::encode_crafting(
        PatternId(31),
        Identifier::unchecked("minecraft:stick"),
        [
            Some(plank.clone()),
            None,
            None,
            Some(plank.clone()),
            None,
            None,
            None,
            None,
            None,
        ],
        stick.clone(),
        4,
        false,
        false,
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
    .unwrap();
    let mut network = net_with(&[(plank.clone(), 4)]);
    let plan = calculate_crafting_plan(&stick, 4, &network.snapshot_counter(), &[pat_stick.clone()]);
    let mut mgr = CraftingCpuManager::new();
    mgr.cpus.push(CraftingCpuCluster::new(1, specs));
    mgr.submit_job(&plan, &mut network).unwrap();

    let mut assemblers = vec![MolecularAssemblerState::new(GridNodeId(10), 5)];
    let mut providers = Vec::new();
    let mut craftables: BTreeMap<GridNodeId, &mut dyn PatternCraftable> = BTreeMap::new();
    let mut ports: BTreeMap<GridNodeId, &mut dyn IndexedStoragePort> = BTreeMap::new();

    for _ in 0..5 {
        let st = mgr.cpus[0].tick_cpu(
            &[pat_stick.clone()],
            &mut assemblers,
            &mut providers,
            &mut craftables,
            &mut ports,
            &mut network,
            sig_low,
        );
        if st == ExecutingJobStatus::Completed {
            break;
        }
    }
    assert!(mgr.cpus[0].is_idle());
    assert_eq!(network.count_key(&stick.resource), Quantity::new(4));
    assert_eq!(network.count_key(&plank.resource), Quantity::new(2));
}
