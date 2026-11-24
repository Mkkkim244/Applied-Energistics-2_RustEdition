use std::collections::BTreeMap;

use mk_ae2_domain::acl::automation::{
    AutomationError, InMemoryIndexedStorage, IndexedStoragePort, PatternBatch, PatternCraftState,
    PatternCraftable, PatternOutput,
};
use mk_ae2_domain::acl::engine::{BlockPos, Identifier};
use mk_ae2_domain::acl::resource::Quantity;
use mk_ae2_domain::acl::tick_guard::{Acceleratable, TickGuardDispatcher, TickPolicy};
use mk_ae2_domain::autocrafting_dag::calculate_crafting_plan;
use mk_ae2_domain::contracts::{Actionable, RedstoneSignalState};
use mk_ae2_domain::crafting_cpu::{
    CpuBlockKind, CpuValidationError, CraftingCpuCluster, CraftingCpuManager, ExecutingJobStatus,
    LockCraftingMode, MolecularAssemblerState, PatternProviderState, validate_crafting_cpu_cuboid,
};
use mk_ae2_domain::grid_graph::GridNodeId;
use mk_ae2_domain::pattern_encoder::{
    EncodedPattern, PatternAccessTerminalState, PatternEncodingTerminalState, PatternId,
    PatternProviderGroup, PatternSlotSpec,
};
use mk_ae2_domain::storage_cells::{
    AeKey, BasicStorageCellState, CellChannelKind, CellSlot, CellTier, KeyCounter, MeDriveState,
    MeStorageNetwork,
};

/// Mock Botania Runic Altar implementing `mk_acl::automation::PatternCraftable` cleanly:
/// consumes reagents, retains catalyst runes zero-drop, and yields finished + returned catalysts.
#[derive(Default)]
struct MockRunicAltar {
    active_batch: Option<PatternBatch>,
    ticks_remaining: u8,
    completed: Option<(u64, Vec<PatternOutput>, Vec<PatternOutput>)>,
}

impl MockRunicAltar {
    fn tick_altar(&mut self) {
        if let Some(batch) = self.active_batch.take() {
            if self.ticks_remaining > 1 {
                self.ticks_remaining -= 1;
                self.active_batch = Some(batch);
            } else {
                let mut returned_catalysts = Vec::new();
                for inp in batch.inputs {
                    if inp.catalyst {
                        returned_catalysts.push(PatternOutput {
                            key: inp.key,
                            amount: inp.amount,
                        });
                    }
                }
                let outputs = vec![PatternOutput {
                    key: AeKey::item("botania:rune_fire").to_resource_key(),
                    amount: Quantity::new(1),
                }];
                self.completed = Some((batch.batch_id, outputs, returned_catalysts));
            }
        }
    }
}

impl PatternCraftable for MockRunicAltar {
    fn can_accept(&self, _batch: &PatternBatch) -> bool {
        self.active_batch.is_none() && self.completed.is_none()
    }

    fn inject_batch(&mut self, batch: PatternBatch) -> Result<(), AutomationError> {
        if !self.can_accept(&batch) {
            return Err(AutomationError::MachineBusy);
        }
        self.active_batch = Some(batch);
        self.ticks_remaining = 2;
        Ok(())
    }

    fn poll_state(&self) -> PatternCraftState {
        if let Some((batch_id, outputs, returned_catalysts)) = &self.completed {
            PatternCraftState::Completed {
                batch_id: *batch_id,
                outputs: outputs.clone(),
                returned_catalysts: returned_catalysts.clone(),
            }
        } else if let Some(b) = &self.active_batch {
            PatternCraftState::Crafting {
                batch_id: b.batch_id,
                progress_bps: 5_000,
            }
        } else {
            PatternCraftState::Idle
        }
    }

    fn collect_outputs(&mut self) -> Option<(Vec<PatternOutput>, Vec<PatternOutput>)> {
        self.completed
            .take()
            .map(|(_, outputs, catalysts)| (outputs, catalysts))
    }
}

fn net_with_stock(stock: &[(AeKey, u128)]) -> MeStorageNetwork {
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
fn pattern_codecs_terminals_dag_cycles_substitutes_and_byproducts() {
    let plank = AeKey::item("minecraft:oak_planks");
    let birch_plank = AeKey::item("minecraft:birch_planks");
    let stick = AeKey::item("minecraft:stick");
    let iron = AeKey::item("minecraft:iron_ingot");
    let fluid_lava = AeKey::fluid("minecraft:lava");
    let empty_bucket = AeKey::item("minecraft:bucket");
    let netherite_upgrade = AeKey::item("minecraft:netherite_upgrade_smithing_template");
    let diamond_sword = AeKey::item("minecraft:diamond_sword");
    let netherite_ingot = AeKey::item("minecraft:netherite_ingot");
    let netherite_sword = AeKey::item("minecraft:netherite_sword");
    let stone = AeKey::item("minecraft:stone");
    let stone_brick = AeKey::item("minecraft:stone_bricks");

    // 1. All 4 pattern codecs + Encoding Terminal blank pattern consumption/clear.
    let mut subs = BTreeMap::new();
    subs.insert(plank.clone(), vec![birch_plank.clone()]);
    let mut byp = BTreeMap::new();
    byp.insert(fluid_lava.clone(), (empty_bucket.clone(), 1));

    let p_sticks = EncodedPattern::encode_crafting(
        PatternId(1),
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
        true,
        true,
        &subs,
        &byp,
    )
    .unwrap();

    let p_proc = EncodedPattern::encode_processing(
        PatternId(2),
        Identifier::unchecked("ae2:flux_melt"),
        vec![
            PatternSlotSpec::exact(iron.clone(), 1),
            PatternSlotSpec::catalyst(stone.clone(), 1),
        ],
        vec![(diamond_sword.clone(), 1), (empty_bucket.clone(), 1)],
    )
    .unwrap();

    let p_smith = EncodedPattern::encode_smithing(
        PatternId(3),
        Identifier::unchecked("minecraft:netherite_sword_smithing"),
        netherite_upgrade.clone(),
        diamond_sword.clone(),
        netherite_ingot.clone(),
        netherite_sword.clone(),
        false,
    )
    .unwrap();

    let p_stone = EncodedPattern::encode_stonecutting(
        PatternId(4),
        Identifier::unchecked("minecraft:stone_bricks_from_stone_stonecutting"),
        stone.clone(),
        stone_brick.clone(),
        1,
        false,
    )
    .unwrap();

    assert_eq!(p_sticks.outputs, vec![(stick.clone(), 4)]);
    assert!(p_proc.is_processing());
    assert_eq!(p_smith.inputs.len(), 3);
    assert_eq!(p_stone.inputs.len(), 1);

    let batch = p_proc.to_acl_pattern_batch(9, 3);
    assert_eq!(batch.inputs[0].amount, Quantity::new(3));
    assert!(!batch.inputs[0].catalyst);
    assert_eq!(batch.inputs[1].amount, Quantity::new(1)); // catalyst NOT multiplied by 3!
    assert!(batch.inputs[1].catalyst);

    let mut enc_term = PatternEncodingTerminalState {
        blank_patterns: 2,
        ..Default::default()
    };
    enc_term.try_encode(p_sticks.clone()).unwrap();
    assert_eq!(enc_term.blank_patterns, 1);
    assert!(enc_term.clear_encoded());
    assert_eq!(enc_term.blank_patterns, 2);

    // 2. Pattern Access Terminal search across visible provider groups.
    let acc_term = PatternAccessTerminalState {
        groups: vec![
            PatternProviderGroup {
                provider_node: GridNodeId(10),
                group_name: "Botania Runic Altar".into(),
                visible: true,
                slots: vec![Some(p_smith.clone()), Some(p_proc.clone())],
            },
            PatternProviderGroup {
                provider_node: GridNodeId(11),
                group_name: "Hidden".into(),
                visible: false,
                slots: vec![Some(p_sticks.clone())],
            },
        ],
    };
    assert_eq!(acc_term.search("netherite").len(), 1);
    assert_eq!(acc_term.search("stick").len(), 0); // hidden group skipped!

    // 3. DAG plan: substitute birch_planks used, batch surplus reused, partial stock honored.
    let pickaxe = AeKey::item("minecraft:iron_pickaxe");
    let p_pick = EncodedPattern::encode_crafting(
        PatternId(5),
        Identifier::unchecked("minecraft:iron_pickaxe"),
        [
            Some(iron.clone()),
            Some(iron.clone()),
            Some(iron.clone()),
            None,
            Some(stick.clone()),
            None,
            None,
            Some(stick.clone()),
            None,
        ],
        pickaxe.clone(),
        1,
        true,
        false,
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
    .unwrap();

    let mut stock = KeyCounter::new();
    stock.add(birch_plank.clone(), 2); // substitute for 2 oak planks!
    stock.add(iron.clone(), 6);
    let plan = calculate_crafting_plan(&pickaxe, 2, &stock, &[p_sticks.clone(), p_pick.clone()]);
    assert!(!plan.simulated);
    assert!(plan.missing_ingredients.is_empty());
    // Crafting 2 pickaxes requires 4 sticks -> 1 batch of p_sticks outputs 4 sticks (with 2 birch planks)!
    assert_eq!(plan.used_from_stock.get(&birch_plank), Some(&2));
    assert_eq!(plan.used_from_stock.get(&iron), Some(&6));
    assert_eq!(plan.steps[0].pattern_id, PatternId(1)); // stick crafted BEFORE pickaxe!
    assert_eq!(plan.steps[0].craft_count, 1);
    assert_eq!(plan.steps[1].pattern_id, PatternId(5));
    assert_eq!(plan.steps[1].craft_count, 2);

    // 4. Cycle detection A <-> B terminates cleanly without panic or infinite recursion.
    let cyc_a = AeKey::item("ae2:cyc_a");
    let cyc_b = AeKey::item("ae2:cyc_b");
    let pat_ab = EncodedPattern::encode_processing(
        PatternId(100),
        Identifier::unchecked("ae2:ab"),
        vec![PatternSlotSpec::exact(cyc_b.clone(), 1)],
        vec![(cyc_a.clone(), 1)],
    )
    .unwrap();
    let pat_ba = EncodedPattern::encode_processing(
        PatternId(101),
        Identifier::unchecked("ae2:ba"),
        vec![PatternSlotSpec::exact(cyc_a.clone(), 1)],
        vec![(cyc_b.clone(), 1)],
    )
    .unwrap();
    let cyc_plan = calculate_crafting_plan(&cyc_a, 1, &KeyCounter::new(), &[pat_ab, pat_ba]);
    assert!(cyc_plan.simulated);
    assert!(cyc_plan.cycle_detected.is_some());
}

#[test]
fn cpu_cuboid_validation_locking_blocking_and_runic_altar_pattern_craftable_job() {
    // 1. Validate CPU cuboid rules + TickPolicy::Immune.
    let mut invalid_hollow = BTreeMap::new();
    for x in 0..2 {
        for z in 0..2 {
            if !(x == 1 && z == 1) {
                invalid_hollow.insert(
                    BlockPos::new(x, 64, z),
                    CpuBlockKind::CraftingStorage(CellTier::Tier64k),
                );
            }
        }
    }
    assert_eq!(
        validate_crafting_cpu_cuboid(&invalid_hollow),
        Err(CpuValidationError::NotSolidCuboid)
    );

    let mut no_storage = BTreeMap::new();
    no_storage.insert(BlockPos::ZERO, CpuBlockKind::CraftingUnit);
    assert_eq!(
        validate_crafting_cpu_cuboid(&no_storage),
        Err(CpuValidationError::NoStorageBlock)
    );

    let mut valid_blocks = BTreeMap::new();
    valid_blocks.insert(BlockPos::new(0, 0, 0), CpuBlockKind::CraftingStorage(CellTier::Tier16k));
    valid_blocks.insert(BlockPos::new(1, 0, 0), CpuBlockKind::CraftingAccelerator);
    valid_blocks.insert(BlockPos::new(0, 1, 0), CpuBlockKind::CraftingMonitor);
    valid_blocks.insert(BlockPos::new(1, 1, 0), CpuBlockKind::CraftingUnit);
    let specs = validate_crafting_cpu_cuboid(&valid_blocks).unwrap();
    assert_eq!(specs.total_storage_bytes, 16_384);
    assert_eq!(specs.co_processors, 2);
    assert_eq!(specs.monitor_count, 1);

    let mut cpu = CraftingCpuCluster::new(1, specs);
    assert_eq!(cpu.tick_policy(), TickPolicy::Immune);
    let mut disp = TickGuardDispatcher::new(256);
    assert_eq!(disp.dispatch(&mut cpu, 256), 0);

    // 2. Blocking Mode + Lock Modes (LockUntilAllReturned / LockUntilPrimaryReturned / RedstoneHigh).
    let sig_low = RedstoneSignalState {
        power: 0,
        rising_edge: false,
    };
    let sig_high = RedstoneSignalState {
        power: 15,
        rising_edge: true,
    };
    let pat_simple = EncodedPattern::encode_processing(
        PatternId(50),
        Identifier::unchecked("minecraft:smelt"),
        vec![PatternSlotSpec::exact(AeKey::item("minecraft:iron_ore"), 1)],
        vec![(AeKey::item("minecraft:iron_ingot"), 1)],
    )
    .unwrap();
    let mut chest_port = InMemoryIndexedStorage::unbounded();
    let mut port_prov = PatternProviderState::new(GridNodeId(5));
    port_prov.blocking_mode = true;
    port_prov.lock_mode = LockCraftingMode::LockWhileRedstoneHigh;
    assert!(port_prov.dispatch_to_port(&pat_simple, &mut chest_port, sig_high).is_err());
    port_prov.dispatch_to_port(&pat_simple, &mut chest_port, sig_low).unwrap();
    // Blocking Mode refuses 2nd push while container is non-empty!
    assert!(port_prov.dispatch_to_port(&pat_simple, &mut chest_port, sig_low).is_err());

    // 3. End-to-End CPU Job combining Molecular Assembler + Botania Runic Altar (`PatternCraftable`)!
    // Step A (craft): 2 iron -> 1 powder (Molecular Assembler)
    // Step B (process on Runic Altar): 1 powder + 1 Water Rune [catalyst!] -> 1 Fire Rune
    let iron = AeKey::item("minecraft:iron_ingot");
    let powder = AeKey::item("botania:mana_powder");
    let rune_water = AeKey::item("botania:rune_water");
    let rune_fire = AeKey::item("botania:rune_fire");

    let pat_powder = EncodedPattern::encode_crafting(
        PatternId(10),
        Identifier::unchecked("botania:mana_powder"),
        [
            Some(iron.clone()),
            Some(iron.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        ],
        powder.clone(),
        1,
        false,
        false,
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
    .unwrap();
    let pat_fire_rune = EncodedPattern::encode_processing(
        PatternId(11),
        Identifier::unchecked("botania:runic_altar_fire"),
        vec![
            PatternSlotSpec::exact(powder.clone(), 1),
            PatternSlotSpec::catalyst(rune_water.clone(), 1),
        ],
        vec![(rune_fire.clone(), 1)],
    )
    .unwrap();
    let all_patterns = vec![pat_powder, pat_fire_rune];

    let mut network = net_with_stock(&[(iron.clone(), 10), (rune_water.clone(), 1)]);
    let snap = network.snapshot_counter();
    let plan = calculate_crafting_plan(&rune_fire, 1, &snap, &all_patterns);
    assert!(!plan.simulated);
    assert_eq!(plan.used_from_stock.get(&rune_water), Some(&1));
    assert_eq!(plan.used_from_stock.get(&iron), Some(&2));

    let mut manager = CraftingCpuManager::new();
    manager.cpus.push(cpu);
    let (cid, _) = manager.submit_job(&plan, &mut network).unwrap();
    assert_eq!(cid, 1);
    // Network stock was atomically reserved out into CPU.
    assert_eq!(network.count_key(&rune_water.resource), Quantity::ZERO);

    let mut assemblers = vec![MolecularAssemblerState::new(GridNodeId(20), 5)]; // 5 accel -> 1 tick craft!
    let mut altar = MockRunicAltar::default();
    let altar_node = GridNodeId(30);
    let mut prov = PatternProviderState::new(GridNodeId(21));
    prov.patterns.push(PatternId(11));
    prov.target_nodes.push(altar_node);
    prov.blocking_mode = true;
    prov.lock_mode = LockCraftingMode::LockUntilAllReturned;
    let mut providers = vec![prov];

    for _ in 0..10 {
        let mut craftables: BTreeMap<GridNodeId, &mut dyn PatternCraftable> = BTreeMap::new();
        craftables.insert(altar_node, &mut altar);
        let mut ports: BTreeMap<GridNodeId, &mut dyn IndexedStoragePort> = BTreeMap::new();

        let status = manager.cpus[0].tick_cpu(
            &all_patterns,
            &mut assemblers,
            &mut providers,
            &mut craftables,
            &mut ports,
            &mut network,
            sig_low,
        );
        drop(craftables);
        drop(ports);
        altar.tick_altar();
        if status == ExecutingJobStatus::Completed {
            break;
        }
    }

    assert!(manager.cpus[0].is_idle());
    assert_eq!(manager.cpus[0].busy_job.as_ref().unwrap().status, ExecutingJobStatus::Completed);
    // Provider unlocked cleanly after both rune_fire AND catalyst rune_water returned!
    assert!(!providers[0].locked);
    assert_eq!(network.count_key(&rune_fire.resource), Quantity::new(1));
    assert_eq!(network.count_key(&rune_water.resource), Quantity::new(1)); // Catalyst zero-drop return!
    assert_eq!(network.count_key(&iron.resource), Quantity::new(8));

    // 4. Job cancellation refunds 100% of reserved items cleanly (craft 2 -> reserves 1 existing rune_fire + crafts 1 with rune_water).
    let plan2 = calculate_crafting_plan(&rune_fire, 2, &network.snapshot_counter(), &all_patterns);
    let (_, _) = manager.submit_job(&plan2, &mut network).unwrap();
    assert_eq!(network.count_key(&rune_fire.resource), Quantity::ZERO);
    assert_eq!(network.count_key(&rune_water.resource), Quantity::ZERO);
    manager.cpus[0].cancel_job(&mut network).unwrap();
    assert_eq!(network.count_key(&rune_fire.resource), Quantity::new(1));
    assert_eq!(network.count_key(&rune_water.resource), Quantity::new(1));
    assert_eq!(network.count_key(&iron.resource), Quantity::new(8));
}
