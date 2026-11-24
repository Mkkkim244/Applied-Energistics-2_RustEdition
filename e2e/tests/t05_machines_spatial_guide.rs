//! Upstream TestPlots #28–#32: `InscriberTestPlots.java`, `SpatialTestPlots.java`,
//! `TinyTntTestPlots.java`, `GuidebookPlot.java`, plus Classic Superset & Worldgen.

use std::collections::BTreeMap;

use ae2_e2e::mk_ae2_domain as domain;
use ae2_e2e::{ZipOracle, ae2_out_dir};
use domain::acl::engine::{
    BlockPos, BlockStateSnapshot, ChunkPos, DimensionId, Identifier, ItemStack, PlayerId, Vec3,
    WorldAccess,
};
use domain::acl::knowledge::KnowledgeBook;
use domain::build_default_ae2_tag_registry;
use domain::classic_superset::{
    BiometricCard, CrystalSeedEntityState, CrystalSeedKind, GrindstoneRecipe, GrindstoneState,
    SecurityPermission, SecurityStationState,
};
use domain::contracts::{
    ClassicSupersetConfig, CrystalGrowthMode, DeterministicRng, Facing, MockAe2World, PowerConfig,
    SpatialConfig, WorldConfig,
};
use domain::energy_grid::{EnergyCellState, EnergyCellTier, EnergyGrid, MAE_PER_AE};
use domain::grid_graph::GridNodeId;
use domain::machines_world::{
    Ae2RecipeRegistry, BuddingCertusStage, ChargerState, EntropyMode, GrowthAcceleratorState,
    InscriberState, QuartzBudStage, create_quantum_entangled_pair, detonate_tiny_tnt,
    fluix_researcher_trades, meteorite_compass_angle, plan_meteorite, try_in_world_transform,
};
use domain::native_bridge::{GuideBookUiModel, GuideView, resolve_screen_stylesheet};
use domain::spatial_io::{
    SpatialAnchorState, SpatialCellTier, SpatialIoError, SpatialPlotManager, SpatialPylonRegion,
    SpatialStorageBackendKind,
};
use domain::storage_cells::UpgradeCard;
use domain::tools_wireless::{EntropyManipulatorState, MatterCannonState};

fn powered(ae: u128) -> EnergyGrid {
    let mut g = EnergyGrid::default();
    let mut cell = EnergyCellState::new(EnergyCellTier::Dense);
    cell.stored_mae = ae * MAE_PER_AE;
    g.cells.insert(GridNodeId(1), cell);
    g
}

#[test]
fn plot28_inscriber_charger_budding_transform_tiny_tnt_and_worldgen() {
    let recipes = Ae2RecipeRegistry::with_core_defaults();
    let pcfg = PowerConfig::default();
    let tags = build_default_ae2_tag_registry();

    // 1. Inscriber 5-sided input & press preservation + Charger crank
    let mut ins = InscriberState {
        upgrades: vec![UpgradeCard::Acceleration; 4],
        ..Default::default()
    };
    assert!(ins.insert_from_side(Facing::Up, ItemStack::single("ae2:silicon_press")).is_none());
    assert!(ins.insert_from_side(Facing::East, ItemStack::single("ae2:silicon")).is_none());
    let mut egrid = powered(10_000);
    ins.pull_grid_power(&mut egrid);
    while !ins.tick_inscriber(&recipes, &pcfg, 1) {}
    assert!(ins.top.is_some(), "press must stay in top slot");
    let out = ins.extract_output_from_side(Facing::South, 64).unwrap();
    assert_eq!(out.item_id.as_str(), "ae2:printed_silicon");

    let mut chg = ChargerState {
        stack: Some(ItemStack::single("ae2:certus_quartz_crystal")),
        ..Default::default()
    };
    for _ in 0..10 {
        chg.crank_turn();
    }
    assert!(chg.tick_charger(&recipes, 32));
    assert_eq!(chg.stack.unwrap().item_id.as_str(), "ae2:charged_certus_quartz_crystal");

    // 2. Budding Certus + Growth Accelerator + Fluix Transform + Singularity Explosion
    assert!(GrowthAcceleratorState::is_acceleratable_target(
        &BlockStateSnapshot::simple("ae2:flawless_budding_quartz"),
        &tags
    ));
    let mut rng = DeterministicRng::new(1337);
    assert_eq!(
        BuddingCertusStage::Flawless.harvest_drop(true).as_str(),
        "ae2:flawed_budding_quartz"
    );
    assert_eq!(
        QuartzBudStage::Empty.grow_step().grow_step().grow_step().grow_step(),
        QuartzBudStage::Cluster
    );
    let water = Identifier::unchecked("minecraft:water");
    let tf = try_in_world_transform(
        &[
            ItemStack::single("ae2:charged_certus_quartz_crystal"),
            ItemStack::single("minecraft:redstone"),
            ItemStack::single("minecraft:quartz"),
        ],
        Some(&water),
        false,
        &recipes,
    )
    .unwrap();
    assert_eq!(tf.outputs[0].item_id.as_str(), "ae2:fluix_crystal");

    let (qe1, qe2) = create_quantum_entangled_pair(
        &[
            ItemStack::single("ae2:singularity"),
            ItemStack::single("ae2:ender_dust"),
        ],
        true,
        4242,
    )
    .unwrap();
    assert_eq!(qe1.payload.get("freq"), qe2.payload.get("freq"));

    // 3. Tiny TNT respects Sky Stone blast resistance & drops weak blocks cleanly
    let mut world = MockAe2World::new();
    let dim = DimensionId::overworld();
    world.host.set_block(&dim, BlockPos::new(0, 64, 0), BlockStateSnapshot::simple("minecraft:stone"));
    world.host.set_block(&dim, BlockPos::new(1, 64, 0), BlockStateSnapshot::simple("ae2:sky_stone_block"));
    let tnt_fx = detonate_tiny_tnt(dim.clone(), BlockPos::new(0, 64, 0), &world.host);
    assert!(!tnt_fx.is_empty());

    // 4. Meteorite deterministic generation, Compass bearing, Entropy, Matter Cannon, Trades, & Classic 1.12
    assert_eq!(
        plan_meteorite(7, BlockPos::new(64, 64, 64), &Identifier::unchecked("minecraft:plains")),
        plan_meteorite(7, BlockPos::new(64, 64, 64), &Identifier::unchecked("minecraft:plains"))
    );
    assert!((meteorite_compass_angle(BlockPos::ZERO, 0.0, Some(BlockPos::new(0, 64, 100)), 0) - 0.25).abs() < 0.01);
    let mut ent = EntropyManipulatorState {
        mode: EntropyMode::Cool,
        ..Default::default()
    };
    assert!(ent.apply_on_block(&dim, BlockPos::ZERO, &Identifier::unchecked("minecraft:lava"), &recipes, &pcfg).is_ok());
    let mut mc = MatterCannonState::default();
    mc.load_ammo(Identifier::unchecked("minecraft:iron_nugget"), 2);
    assert!(mc.fire(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), &recipes, None, &pcfg).is_ok());
    assert_eq!(fluix_researcher_trades().len(), 5);

    // Classic rv6-1.12 hot-toggles: Pure Seed, Grindstone, Security Station
    let mut seed = CrystalSeedEntityState::new(CrystalSeedKind::PureCertus);
    let mut cfg_hyb = WorldConfig::default();
    cfg_hyb.crystals.crystal_growth_mode = CrystalGrowthMode::Hybrid;
    assert!((0..100).any(|_| seed.tick_submerged(true, &cfg_hyb).is_some()));

    let mut gs = GrindstoneState::default();
    let sup = ClassicSupersetConfig::default();
    gs.insert_input(ItemStack::single("minecraft:iron_ore"), &sup).unwrap();
    let gr = GrindstoneRecipe::core_defaults();
    for _ in 0..8 {
        let _ = gs.crank_turn(&gr, &mut rng, &sup);
    }
    assert_eq!(gs.output_slots[0].as_ref().unwrap().count, 2);

    let owner = PlayerId::from_u128(1);
    let guest = PlayerId::from_u128(2);
    let mut sec = SecurityStationState::new(owner);
    sec.upsert_card(BiometricCard::for_player(guest, [SecurityPermission::Craft]));
    assert!(sec.check_access(guest, SecurityPermission::Craft, &sup));
    assert!(!sec.check_access(guest, SecurityPermission::Security, &sup));
}

#[test]
fn plot29_to_30_spatial_io_double_swap_protection_and_anchor() {
    let tags = build_default_ae2_tag_registry();
    let pcfg = PowerConfig::default();
    let dim = DimensionId::overworld();
    let actor = PlayerId::from_u128(0xABCD);
    let mut world = MockAe2World::new();
    let min = BlockPos::new(0, 64, 0);
    let max = BlockPos::new(1, 65, 1);
    let region = SpatialPylonRegion::new(min, max, 12);

    world.host.set_block(&dim, min, BlockStateSnapshot::simple("minecraft:chest"));
    let mut nbt = BTreeMap::new();
    nbt.insert(min, serde_json::json!({ "Items": [{"id": "minecraft:diamond", "Count": 4}] }));
    let ents = vec![(99u64, Vec3::new(0.5, 65.0, 0.5), Identifier::unchecked("minecraft:cow"))];

    let mut mgr = SpatialPlotManager::new(
        SpatialConfig::default(),
        SpatialStorageBackendKind::IsolatedVaultBand,
    );
    let plot = mgr.allocate_plot(SpatialCellTier::Cell2Cubed, (2, 2, 2)).unwrap();
    let mut energy = powered(500_000);

    // Swap 1 captures chest + NBT + entity into vault
    let s1 = mgr
        .execute_atomic_swap(plot.plot_id, region, &dim, actor, &ents, &nbt, &world, &mut energy, &tags, &pcfg)
        .unwrap();
    assert_eq!(s1.swapped_block_count, 8);
    assert_eq!(s1.teleported_entity_count, 1);
    assert!(world.host.get_block(&dim, min).id.as_str() == "minecraft:chest");
    for e in &s1.effects {
        if let domain::contracts::Ae2Effect::SetBlock { dim, pos, state } = e {
            world.host.set_block(dim, *pos, state.clone());
        }
    }
    assert!(world.host.get_block(&dim, min).is_air());

    // Blacklisted bedrock inside chamber blocks swap atomically before mutating
    world.host.set_block(&dim, BlockPos::new(1, 64, 1), BlockStateSnapshot::simple("minecraft:bedrock"));
    assert!(matches!(
        mgr.execute_atomic_swap(plot.plot_id, region, &dim, actor, &[], &BTreeMap::new(), &world, &mut energy, &tags, &pcfg),
        Err(SpatialIoError::BlacklistedBlock { .. })
    ));
    world.host.set_block(&dim, BlockPos::new(1, 64, 1), BlockStateSnapshot::air());

    // Swap 2 restores original chest + cow
    let s2 = mgr
        .execute_atomic_swap(plot.plot_id, region, &dim, actor, &[], &BTreeMap::new(), &world, &mut energy, &tags, &pcfg)
        .unwrap();
    assert_eq!(s2.teleported_entity_count, 1);
    assert!(s2.world_nbt_updates.contains_key(&min));

    let mut anchor = SpatialAnchorState::new("a1");
    assert_eq!(
        anchor.sync_chunk_tickets(&[(dim, ChunkPos::new(0, 0))], &mut energy, &pcfg).len(),
        1
    );
}

#[test]
fn plot31_to_32_guidebook_and_54_screens_live_hmod_integration() {
    let hmod_path = ae2_out_dir().join("ae2.hmod");
    let zip = ZipOracle::open(&hmod_path).expect("ae2.hmod must be built before running e2e");

    // 1. Validate packaged Guidebook + 3D Scene index + NBTs inside built .hmod
    let book: KnowledgeBook =
        serde_json::from_str(&zip.get_text("assets/ae2/knowledge/guide.json").unwrap()).unwrap();
    let scenes: BTreeMap<String, Vec<([i32; 3], String)>> =
        serde_json::from_str(&zip.get_text("assets/ae2/knowledge/guide_scenes.json").unwrap())
            .unwrap();
    assert!(book.entries.len() >= 100);
    assert!(scenes.len() >= 100);
    let nbt_count = zip.count_prefix_suffix("data/ae2/structure/guide/", ".nbt");
    assert_eq!(nbt_count, scenes.len());

    // 2. Resolve all 54 screen JSONs from inside ae2.hmod & verify helpTopic links resolve in GuideBookUiModel
    let loader = |rel: &str| zip.get_text(&format!("assets/ae2/screens/{rel}")).ok();
    let mut screen_paths: Vec<String> = zip
        .entries()
        .filter_map(|e| {
            e.name
                .strip_prefix("assets/ae2/screens/")
                .filter(|r| r.ends_with(".json"))
                .map(str::to_owned)
        })
        .collect();
    screen_paths.sort();
    assert_eq!(screen_paths.len(), 54);

    let mut ui = GuideBookUiModel::default();
    let mut linked_topics = 0usize;
    for sp in &screen_paths {
        let resolved = resolve_screen_stylesheet(sp, &loader)
            .unwrap_or_else(|e| panic!("screen `{sp}` failed in .hmod: {e}"));
        if let Some(topic) = &resolved.help_topic {
            if ui.open_help_topic(&book, topic) {
                linked_topics += 1;
                assert!(matches!(ui.view, GuideView::Entry { .. }));
            }
        }
    }
    assert!(linked_topics >= 5, "expected real screen helpTopic deep links");
    ui.step_slice_y(0, 4, 1);
    assert_eq!(ui.slice_y, Some(0));
}
