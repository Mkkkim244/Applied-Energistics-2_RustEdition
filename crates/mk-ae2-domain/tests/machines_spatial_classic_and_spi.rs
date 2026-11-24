use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use mk_ae2_domain::acl::accessories::{AccessoryInventory, AccessorySlotKind};
use mk_ae2_domain::acl::engine::{
    BlockPos, BlockStateSnapshot, ChunkPos, DimensionId, Identifier, ItemStack, PlayerId, Vec3,
    WorldAccess,
};
use mk_ae2_domain::acl::tick_guard::{Acceleratable, TickPolicy};
use mk_ae2_domain::addon_spi::{
    Ae2AddonRegistry, CraftingSolverHook, CustomAeKeyChannel, CustomCellHandler,
    CustomPartBehavior, ExtendedMachineDriver, WirelessTerminalExtension,
};
use mk_ae2_domain::build_default_ae2_tag_registry;
use mk_ae2_domain::classic_superset::{
    BiometricCard, CrystalSeedEntityState, CrystalSeedKind, GrindstoneRecipe, GrindstoneState,
    SecurityPermission, SecurityStationState,
};
use mk_ae2_domain::contracts::{
    AEColor, Ae2Effect, ClassicSupersetConfig, CrystalGrowthMode, DeterministicRng, Facing,
    MockAe2World, PowerConfig, SpatialConfig, WorldConfig,
};
use mk_ae2_domain::energy_grid::{EnergyCellState, EnergyCellTier, EnergyGrid, MAE_PER_AE};
use mk_ae2_domain::grid_graph::{GridId, GridNodeId};
use mk_ae2_domain::machines_world::{
    Ae2RecipeRegistry, BuddingCertusStage, ChargerState, EntropyMode, GrowthAcceleratorState,
    InscriberState, QuartzBudStage, create_quantum_entangled_pair, detonate_tiny_tnt,
    fluix_researcher_trades, meteorite_compass_angle, plan_meteorite, try_in_world_transform,
};
use mk_ae2_domain::pattern_encoder::EncodedPattern;
use mk_ae2_domain::spatial_io::{
    SpatialAnchorState, SpatialCellTier, SpatialIoError, SpatialPlotManager, SpatialPylonRegion,
    SpatialStorageBackendKind,
};
use mk_ae2_domain::storage_cells::{AeKey, UpgradeCard};
use mk_ae2_domain::tools_wireless::{
    ChargedStaffState, ColorApplicatorState, EntropyManipulatorState, MatterCannonState,
    QuartzCuttingKnifeState, WirelessAccessPointState, WirelessTerminalKind,
    WirelessTerminalState, dismantle_ae2_block,
};

fn build_powered_grid(ae: u128) -> EnergyGrid {
    let mut grid = EnergyGrid::default();
    let mut cell = EnergyCellState::new(EnergyCellTier::Dense);
    cell.stored_mae = ae * MAE_PER_AE;
    grid.cells.insert(GridNodeId(1), cell);
    grid
}

#[test]
fn inscriber_name_press_charger_crank_and_reload_recipes() {
    let mut recipes = Ae2RecipeRegistry::with_core_defaults();
    let power_cfg = PowerConfig::default();

    // 1. Hot-reload recipe using BOTH MC 1.21.1 (`item`) and MC 26.3 (`id`) shapes
    let legacy_1_21_json = r#"{
        "type": "ae2:inscriber",
        "mode": "inscribe",
        "ingredients": {
            "top": { "item": "ae2:silicon_press" },
            "middle": { "item": "minecraft:quartz" }
        },
        "result": { "item": "ae2:printed_silicon", "count": 2 }
    }"#;
    let modern_26_3_json = r#"{
        "type": "ae2:charger",
        "ingredient": { "id": "ae2:certus_quartz_crystal" },
        "result": { "id": "ae2:charged_certus_quartz_crystal", "count": 1 }
    }"#;
    let id_a = recipes
        .load_recipe_json("ae2:inscriber/custom_silicon", legacy_1_21_json)
        .expect("load 1.21.1 recipe");
    let id_b = recipes
        .load_recipe_json("ae2:charger/custom_certus", modern_26_3_json)
        .expect("load 26.3 recipe");
    assert_eq!(id_a.as_str(), "ae2:inscriber/custom_silicon");
    assert_eq!(id_b.as_str(), "ae2:charger/custom_certus");

    // 2. Verify Inscriber 5-side automation + Press preservation + Acceleration policy
    let mut inscriber = InscriberState::default();
    assert_eq!(
        inscriber.tick_policy(),
        TickPolicy::VirtualScale { max_scale: 256 }
    );
    inscriber.upgrades = vec![UpgradeCard::Acceleration; 4];
    assert!(
        inscriber
            .insert_from_side(Facing::Up, ItemStack::single("ae2:silicon_press"))
            .is_none()
    );
    assert!(
        inscriber
            .insert_from_side(Facing::East, ItemStack::single("minecraft:quartz"))
            .is_none()
    );
    let mut grid = build_powered_grid(10_000);
    inscriber.pull_grid_power(&mut grid);
    while !inscriber.tick_inscriber(&recipes, &power_cfg, 1) {}
    assert!(
        inscriber.top.is_some(),
        "inscribe mode must preserve Silicon Press"
    );
    let out = inscriber
        .extract_output_from_side(Facing::South, 64)
        .expect("extract printed silicon");
    assert_eq!(out.item_id.as_str(), "ae2:printed_silicon");
    assert_eq!(out.count, 2);

    // 3. Name Press crafted via Quartz Cutting Knife preserves press & labels target item
    let mut knife = QuartzCuttingKnifeState::default();
    let press = knife.inscribe_name_press("Horizon Core").expect("inscribe");
    assert_eq!(knife.durability, 49);

    let mut namer = InscriberState::default();
    namer.insert_from_side(Facing::Up, press);
    namer.insert_from_side(Facing::West, ItemStack::single("ae2:calculation_processor"));
    namer.pull_grid_power(&mut grid);
    while !namer.tick_inscriber(&recipes, &power_cfg, 2) {}
    assert!(namer.top.is_some(), "Name Press must not be consumed");
    let named = namer.output.expect("named processor output");
    assert_eq!(
        named.payload.get("custom_name").and_then(|v| v.as_str()),
        Some("Horizon Core")
    );

    // 4. Charger + Wooden Crank (`160 AE` per turn x 10 turns = `1,600 AE`)
    let mut charger = ChargerState {
        stack: Some(ItemStack::single("ae2:certus_quartz_crystal")),
        ..ChargerState::default()
    };
    assert_eq!(
        charger.tick_policy(),
        TickPolicy::VirtualScale { max_scale: 256 }
    );
    for _ in 0..10 {
        assert_eq!(charger.crank_turn(), 160 * MAE_PER_AE);
    }
    let finished = charger.tick_charger(&recipes, 32);
    assert!(finished);
    assert_eq!(
        charger.stack.unwrap().item_id.as_str(),
        "ae2:charged_certus_quartz_crystal"
    );
}

#[test]
fn budding_certus_growth_transform_meteorite_tiny_tnt_and_trades() {
    let tags = build_default_ae2_tag_registry();
    let mut rng = DeterministicRng::new(0xAE2_505);

    // Flawless never decays across 100 sprouts; silk touch downgrades Flawless -> Flawed
    for _ in 0..100 {
        assert_eq!(
            BuddingCertusStage::Flawless.step_after_sprout(&mut rng),
            BuddingCertusStage::Flawless
        );
    }
    assert_eq!(
        BuddingCertusStage::Flawless.harvest_drop(true).as_str(),
        "ae2:flawed_budding_quartz"
    );
    assert_eq!(
        BuddingCertusStage::Chipped.harvest_drop(true).as_str(),
        "ae2:chipped_budding_quartz"
    );
    assert_eq!(
        BuddingCertusStage::Damaged.harvest_drop(false).as_str(),
        "ae2:quartz_block"
    );

    // Quartz bud progression & Growth Accelerator tag match
    assert!(GrowthAcceleratorState::is_acceleratable_target(
        &BlockStateSnapshot::simple("ae2:small_quartz_bud"),
        &tags
    ));
    let cluster = QuartzBudStage::Empty
        .grow_step()
        .grow_step()
        .grow_step()
        .grow_step();
    assert_eq!(cluster, QuartzBudStage::Cluster);
    assert!(cluster.mined_drop(3, &mut rng).unwrap().count >= 4);

    // In-world Fluix crystallization & Entangled Singularity explosion pairing
    let recipes = Ae2RecipeRegistry::with_core_defaults();
    let water = Identifier::unchecked("minecraft:water");
    let outcome = try_in_world_transform(
        &[
            ItemStack::single("ae2:charged_certus_quartz_crystal"),
            ItemStack::single("minecraft:redstone"),
            ItemStack::single("minecraft:quartz"),
        ],
        Some(&water),
        false,
        &recipes,
    )
    .expect("fluix transform");
    assert_eq!(outcome.outputs[0].item_id.as_str(), "ae2:fluix_crystal");
    assert_eq!(outcome.outputs[0].count, 2);

    let (qe1, qe2) = create_quantum_entangled_pair(
        &[
            ItemStack::single("ae2:singularity"),
            ItemStack::single("ae2:ender_dust"),
        ],
        true,
        9001,
    )
    .expect("entangled pair");
    assert_eq!(qe1.payload.get("freq"), qe2.payload.get("freq"));

    // Meteorite determinism, compass bearing, Tiny TNT blast safety, 5-level Villager
    let meteor_a = plan_meteorite(
        42,
        BlockPos::new(128, 64, -256),
        &Identifier::unchecked("minecraft:snowy_plains"),
    );
    let meteor_b = plan_meteorite(
        42,
        BlockPos::new(128, 64, -256),
        &Identifier::unchecked("minecraft:snowy_plains"),
    );
    assert_eq!(meteor_a, meteor_b);
    let bearing = meteorite_compass_angle(BlockPos::ZERO, 0.0, Some(BlockPos::new(0, 64, 100)), 0);
    assert!((bearing - 0.25).abs() < 0.01);

    let mut mock = MockAe2World::new();
    let dim = DimensionId::overworld();
    mock.host.set_block(&dim, BlockPos::new(0, 64, 0), BlockStateSnapshot::simple("minecraft:stone"));
    mock.host.set_block(&dim, BlockPos::new(1, 64, 0), BlockStateSnapshot::simple("ae2:sky_stone_block"));
    let tnt_effects = detonate_tiny_tnt(dim, BlockPos::new(0, 64, 0), &mock.host);
    assert!(tnt_effects.iter().any(|e| matches!(e, Ae2Effect::SetBlock { pos, .. } if *pos == BlockPos::new(0, 64, 0))));
    assert!(!tnt_effects.iter().any(|e| matches!(e, Ae2Effect::SetBlock { pos, .. } if *pos == BlockPos::new(1, 64, 0))));

    let trades = fluix_researcher_trades();
    assert_eq!(trades.len(), 5);
    assert_eq!(trades.last().unwrap().level, 5);
}

#[test]
fn spatial_io_atomic_double_swap_roundtrip_protection_and_anchor() {
    let tags = build_default_ae2_tag_registry();
    let power_cfg = PowerConfig::default();
    let dim = DimensionId::overworld();
    let actor = PlayerId::from_u128(0xABCD);
    let mut world = MockAe2World::new();

    let min = BlockPos::new(10, 64, 10);
    let max = BlockPos::new(11, 65, 11); // 2x2x2 chamber
    let region = SpatialPylonRegion::new(min, max, 12);
    assert_eq!(region.dimensions(), (2, 2, 2));
    assert!(region.efficiency_ratio() >= 0.98);

    // Populate chamber blocks + BE NBT + an entity at fractional offset
    world.host.set_block(
        &dim,
        min,
        BlockStateSnapshot::simple("minecraft:chest").with_prop("facing", "north"),
    );
    world.host.set_block(
        &dim,
        BlockPos::new(11, 64, 11),
        BlockStateSnapshot::simple("minecraft:diamond_block"),
    );
    let mut nbt_map = BTreeMap::new();
    nbt_map.insert(
        min,
        serde_json::json!({ "Items": [{ "id": "ae2:certus_quartz_crystal", "Count": 64 }] }),
    );
    let entities = vec![(
        777u64,
        Vec3::new(10.75, 65.0, 11.25),
        Identifier::unchecked("minecraft:pig"),
    )];

    let mut mgr = SpatialPlotManager::new(
        SpatialConfig::default(),
        SpatialStorageBackendKind::IsolatedVaultBand,
    );
    assert_eq!(mgr.tick_policy(), TickPolicy::Immune);
    let plot = mgr
        .allocate_plot(SpatialCellTier::Cell2Cubed, (2, 2, 2))
        .expect("allocate 2^3 spatial plot");
    assert_eq!(plot.vault_origin.x, 16_000_000);

    // Blacklist & permission safety checks
    world
        .host
        .set_block(&dim, BlockPos::new(10, 65, 10), BlockStateSnapshot::simple("minecraft:bedrock"));
    let mut energy = build_powered_grid(500_000);
    let err = mgr
        .execute_atomic_swap(
            plot.plot_id,
            region,
            &dim,
            actor,
            &entities,
            &nbt_map,
            &world,
            &mut energy,
            &tags,
            &power_cfg,
        )
        .unwrap_err();
    assert!(matches!(err, SpatialIoError::BlacklistedBlock { .. }));

    // Clear bedrock and test claim denial
    world
        .host
        .set_block(&dim, BlockPos::new(10, 65, 10), BlockStateSnapshot::air());
    world.host.deny_claim(actor, dim.clone(), min);
    let err = mgr
        .execute_atomic_swap(
            plot.plot_id,
            region,
            &dim,
            actor,
            &entities,
            &nbt_map,
            &world,
            &mut energy,
            &tags,
            &power_cfg,
        )
        .unwrap_err();
    assert!(matches!(err, SpatialIoError::PermissionDenied { .. }));
    world.host.denied_claims.clear();

    // Insufficient power fails cleanly before mutation
    let mut low_energy = build_powered_grid(1);
    let err = mgr
        .execute_atomic_swap(
            plot.plot_id,
            region,
            &dim,
            actor,
            &entities,
            &nbt_map,
            &world,
            &mut low_energy,
            &tags,
            &power_cfg,
        )
        .unwrap_err();
    assert!(matches!(err, SpatialIoError::InsufficientPower { .. }));

    // Swap #1: capture world region into Vault Band & clear origin to air
    let swap1 = mgr
        .execute_atomic_swap(
            plot.plot_id,
            region,
            &dim,
            actor,
            &entities,
            &nbt_map,
            &world,
            &mut energy,
            &tags,
            &power_cfg,
        )
        .expect("swap 1 capture");
    assert_eq!(swap1.swapped_block_count, 8);
    assert_eq!(swap1.teleported_entity_count, 1);
    assert!(
        mgr.vault_block_record(plot.plot_id, BlockPos::ZERO)
            .and_then(|r| r.block_entity_nbt.as_ref())
            .is_some()
    );
    // Apply world SetBlock effects to MockWorldHost
    for eff in &swap1.effects {
        if let Ae2Effect::SetBlock { dim, pos, state } = eff {
            world.host.set_block(dim, *pos, state.clone());
        }
    }
    assert!(world.host.get_block(&dim, min).is_air());
    assert_eq!(
        world
            .host
            .get_block(&dim, plot.vault_origin.offset(1, 0, 1))
            .id
            .as_str(),
        "minecraft:diamond_block"
    );

    // Swap #2: double-swap restores chest + NBT sync + pig at exact original relative coordinates
    let swap2 = mgr
        .execute_atomic_swap(
            plot.plot_id,
            region,
            &dim,
            actor,
            &[],
            &BTreeMap::new(),
            &world,
            &mut energy,
            &tags,
            &power_cfg,
        )
        .expect("swap 2 restore");
    assert!(swap2.effects.iter().any(|e| matches!(
        e,
        Ae2Effect::TeleportEntity { entity_id: 777, target_pos, .. }
            if (target_pos.x - 10.75).abs() < 1e-9 && (target_pos.z - 11.25).abs() < 1e-9
    )));
    assert!(swap2.effects.iter().any(|e| matches!(
        e,
        Ae2Effect::SyncBlockEntity { pos, .. } if *pos == min
    )));
    for eff in &swap2.effects {
        if let Ae2Effect::SetBlock { dim, pos, state } = eff {
            world.host.set_block(dim, *pos, state.clone());
        }
    }
    assert_eq!(world.host.get_block(&dim, min).id.as_str(), "minecraft:chest");
    assert_eq!(
        world.host.get_block(&dim, BlockPos::new(11, 64, 11)).id.as_str(),
        "minecraft:diamond_block"
    );

    // Spatial Anchor chunk tickets sync when powered & release when empty
    let mut anchor = SpatialAnchorState::new("anchor_main");
    let chunks = vec![
        (dim.clone(), ChunkPos::new(0, 0)),
        (dim.clone(), ChunkPos::new(1, 0)),
    ];
    let add_fx = anchor.sync_chunk_tickets(&chunks, &mut energy, &power_cfg);
    assert_eq!(add_fx.len(), 2);
    assert!(anchor.active);
    let mut dead_energy = build_powered_grid(0);
    let release_fx = anchor.sync_chunk_tickets(&chunks, &mut dead_energy, &power_cfg);
    assert_eq!(release_fx.len(), 2);
    assert!(!anchor.active);
    assert!(release_fx.iter().all(|e| matches!(e, Ae2Effect::SetChunkTicket { enabled: false, .. })));
}

#[test]
fn wireless_curio_tools_and_classic_superset_hot_toggles() {
    let power_cfg = PowerConfig::default();
    let player = PlayerId::from_u128(0x1234);
    let dim = DimensionId::overworld();

    // 1. Wireless Access Point + Terminal equipped into `mk_acl` Curio accessory slot
    let mut wap = WirelessAccessPointState::new(GridNodeId(5), GridId(99), dim.clone(), BlockPos::ZERO);
    wap.booster_cards = 8;
    assert_eq!(wap.range_blocks(), 80.0);

    let mut term = WirelessTerminalState::new(WirelessTerminalKind::WirelessCraftingTerminal);
    term.linked_grid = Some(GridId(99));
    let mut acc_inv = AccessoryInventory::default_for_player(player);
    let slot_idx = term
        .equip_into_acl_accessories(&mut acc_inv, None)
        .expect("equip into Curio");
    assert_eq!(acc_inv.slots[slot_idx].kind, AccessorySlotKind::Curio);
    assert!(acc_inv.slots[slot_idx].copy_on_death);

    let open_eff = term
        .try_open_remote(&wap, true, player, &dim, Vec3::new(30.0, 64.0, 0.0), &power_cfg)
        .expect("remote terminal within 80m");
    assert!(matches!(
        open_eff,
        Ae2Effect::PushTerminalDelta { menu_id, .. } if menu_id.as_str() == "ae2:wireless_crafting_term"
    ));
    assert!(term
        .try_open_remote(&wap, true, player, &dim, Vec3::new(200.0, 64.0, 0.0), &power_cfg)
        .is_err());

    // 2. Entropy Manipulator, Matter Cannon, Color Applicator, Charged Staff, Quartz Wrench
    let recipes = Ae2RecipeRegistry::with_core_defaults();
    let mut entropy = EntropyManipulatorState {
        mode: EntropyMode::Cool,
        ..EntropyManipulatorState::default()
    };
    let lava_fx = entropy
        .apply_on_block(
            &dim,
            BlockPos::new(1, 64, 1),
            &Identifier::unchecked("minecraft:lava"),
            &recipes,
            &power_cfg,
        )
        .expect("cool lava");
    assert!(matches!(
        &lava_fx[0],
        Ae2Effect::SetBlock { state, .. } if state.id.as_str() == "minecraft:obsidian"
    ));

    let mut cannon = MatterCannonState::default();
    cannon.load_ammo(Identifier::unchecked("minecraft:iron_nugget"), 4);
    let shot = cannon
        .fire(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), &recipes, Some(AEColor::Cyan), &power_cfg)
        .expect("fire nugget");
    assert!(shot.damage > 6.0);

    let mut paint = ColorApplicatorState {
        selected_color: AEColor::Blue,
        ..ColorApplicatorState::default()
    };
    paint.load_dye(AEColor::Blue, 1);
    paint.load_dye(AEColor::Transparent, 1);
    assert_eq!(paint.apply_paint(&power_cfg).unwrap(), AEColor::Blue);
    paint.snowball_mode = true;
    assert_eq!(paint.apply_paint(&power_cfg).unwrap(), AEColor::Transparent);

    let mut staff = ChargedStaffState::default();
    assert_eq!(staff.strike(&power_cfg).unwrap(), 6.0);

    let (dropped, wrench_fx) = dismantle_ae2_block(
        &dim,
        BlockPos::ZERO,
        Identifier::unchecked("ae2:drive"),
        Some(serde_json::json!({ "cells": 2 })),
    );
    assert!(dropped.payload.contains_key("block_entity"));
    assert_eq!(wrench_fx.len(), 2);

    // 3. Classic `rv6-1.12` superset + hot-toggle tests
    let mut seed = CrystalSeedEntityState::new(CrystalSeedKind::PureFluix);
    seed.accelerated_adjacent = 4; // 1 + 16 = 17% per tick
    let mut budding_only = WorldConfig::default();
    budding_only.crystals.crystal_growth_mode = CrystalGrowthMode::Budding;
    assert!(seed.tick_submerged(true, &budding_only).is_none());
    assert_eq!(seed.progress_percent, 0);

    let mut hybrid_cfg = WorldConfig::default();
    hybrid_cfg.crystals.crystal_growth_mode = CrystalGrowthMode::Hybrid;
    let mut grown = None;
    for _ in 0..10 {
        if let Some(st) = seed.tick_submerged(true, &hybrid_cfg) {
            grown = Some(st);
            break;
        }
    }
    assert_eq!(grown.unwrap().item_id.as_str(), "ae2:fluix_crystal");

    // Grindstone: 8 turns ore doubling + safe hot-disable preserves contents
    let grind_recipes = GrindstoneRecipe::core_defaults();
    let mut grind_rng = DeterministicRng::new(7);
    let mut gs = GrindstoneState::default();
    let mut superset_cfg = ClassicSupersetConfig::default();
    gs.insert_input(ItemStack::single("minecraft:iron_ore"), &superset_cfg)
        .unwrap();
    for step in 1..=8 {
        let done = gs.crank_turn(&grind_recipes, &mut grind_rng, &superset_cfg).unwrap();
        assert_eq!(done, step == 8);
    }
    assert_eq!(gs.output_slots[0].as_ref().unwrap().count, 2);

    // Hot-disable preserves output items & refuses new input
    superset_cfg.enable_classic_grindstone = false;
    assert!(gs.insert_input(ItemStack::single("minecraft:gold_ore"), &superset_cfg).is_err());
    let preserved = gs.extract_all_contents();
    assert_eq!(preserved.len(), 1);
    assert_eq!(preserved[0].item_id.as_str(), "minecraft:raw_iron");
    assert_eq!(preserved[0].count, 2);

    // Security Station hot-toggle preserves cards while toggling enforcement
    let guest = PlayerId::from_u128(0x999);
    let mut sec = SecurityStationState::new(player);
    sec.upsert_card(BiometricCard::for_player(guest, [SecurityPermission::Inject]));
    superset_cfg.enable_classic_security_station = true;
    assert!(sec.check_access(player, SecurityPermission::Security, &superset_cfg));
    assert!(sec.check_access(guest, SecurityPermission::Inject, &superset_cfg));
    assert!(!sec.check_access(guest, SecurityPermission::Extract, &superset_cfg));

    superset_cfg.enable_classic_security_station = false;
    assert!(sec.check_access(guest, SecurityPermission::Extract, &superset_cfg));
    assert_eq!(sec.cards.len(), 1);
}

#[test]
fn addon_spi_all_six_extension_traits_dispatch_cleanly() {
    struct MockKeyChannel;
    impl CustomAeKeyChannel for MockKeyChannel {
        fn channel_id(&self) -> Identifier {
            Identifier::unchecked("mekanistics:chemical")
        }
        fn display_name(&self) -> &str {
            "Chemical"
        }
        fn supports_key(&self, key: &AeKey) -> bool {
            matches!(key.resource, mk_ae2_domain::acl::resource::ResourceKey::Gas(_))
        }
        fn bytes_per_unit(&self, _: &AeKey) -> u64 {
            1
        }
    }

    struct MockCellHandler;
    impl CustomCellHandler for MockCellHandler {
        fn handler_id(&self) -> Identifier {
            Identifier::unchecked("megacells:bulk_cell_handler")
        }
        fn handles_item(&self, item_id: &Identifier) -> bool {
            item_id.as_str() == "megacells:bulk_item_cell"
        }
        fn total_bytes(&self, _: &ItemStack) -> u64 {
            u64::MAX / 4
        }
        fn idle_drain_mae(&self, _: &ItemStack) -> u128 {
            50 * MAE_PER_AE
        }
    }

    struct MockPartBehavior;
    impl CustomPartBehavior for MockPartBehavior {
        fn part_id(&self) -> Identifier {
            Identifier::unchecked("ars_energistique:source_p2p")
        }
        fn requires_channel(&self) -> bool {
            true
        }
        fn idle_power_mae(&self) -> u128 {
            10 * MAE_PER_AE
        }
        fn on_neighbor_update(&self, _pos: BlockPos, _facing: Facing) {}
    }

    struct MockMachineDriver;
    impl ExtendedMachineDriver for MockMachineDriver {
        fn driver_id(&self) -> Identifier {
            Identifier::unchecked("extendedae:runic_driver")
        }
        fn matches_block(&self, block_id: &Identifier) -> bool {
            block_id.as_str() == "botania:runic_altar"
        }
        fn accepts_pattern(&self, _: &EncodedPattern) -> bool {
            true
        }
        fn push_inputs(&self, _: &EncodedPattern, _: &[(AeKey, u128)]) -> Result<(), String> {
            Ok(())
        }
    }

    struct MockWirelessExt;
    impl WirelessTerminalExtension for MockWirelessExt {
        fn terminal_id(&self) -> Identifier {
            Identifier::unchecked("ae2wtlib:wireless_universal_terminal")
        }
        fn menu_id(&self) -> Identifier {
            Identifier::unchecked("ae2wtlib:universal_menu")
        }
        fn energy_capacity_mae(&self, _: &ItemStack) -> u128 {
            3_200_000 * MAE_PER_AE
        }
        fn validate_extra_access(&self, _: PlayerId, _: &DimensionId) -> Result<(), String> {
            Ok(())
        }
    }

    struct MockSolverHook;
    impl CraftingSolverHook for MockSolverHook {
        fn hook_id(&self) -> Identifier {
            Identifier::unchecked("ae2:priority_bias_hook")
        }
        fn adjust_step_priority(&self, _: &EncodedPattern, base_score: i64) -> i64 {
            base_score + 100
        }
        fn allow_parallel_dispatch(&self, _: &EncodedPattern, cpu_coprocessors: u32) -> bool {
            cpu_coprocessors >= 1
        }
    }

    let mut reg = Ae2AddonRegistry::new();
    reg.register_key_channel(Arc::new(MockKeyChannel));
    reg.register_cell_handler(Arc::new(MockCellHandler));
    reg.register_part_behavior(Arc::new(MockPartBehavior));
    reg.register_machine_driver(Arc::new(MockMachineDriver));
    reg.register_wireless_terminal(Arc::new(MockWirelessExt));
    reg.register_crafting_hook(Arc::new(MockSolverHook));
    assert_eq!(reg.total_extensions(), 6);

    assert_eq!(
        reg.find_key_channel(&AeKey::gas("mekanism:hydrogen"))
            .unwrap()
            .display_name(),
        "Chemical"
    );
    assert!(reg
        .find_cell_handler(&Identifier::unchecked("megacells:bulk_item_cell"))
        .is_some());
    assert!(reg
        .part_behavior(&Identifier::unchecked("ars_energistique:source_p2p"))
        .unwrap()
        .requires_channel());
    assert!(reg
        .find_machine_driver(&Identifier::unchecked("botania:runic_altar"))
        .is_some());
    assert_eq!(
        reg.wireless_terminal(&Identifier::unchecked("ae2wtlib:wireless_universal_terminal"))
            .unwrap()
            .menu_id()
            .as_str(),
        "ae2wtlib:universal_menu"
    );
    let dummy_pattern = EncodedPattern::encode_crafting(
        mk_ae2_domain::pattern_encoder::PatternId(1),
        Identifier::unchecked("minecraft:heavy_weighted_pressure_plate"),
        [
            Some(AeKey::item("minecraft:iron_ingot")),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        ],
        AeKey::item("minecraft:heavy_weighted_pressure_plate"),
        1,
        false,
        false,
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
    .expect("encode dummy pattern");
    assert_eq!(reg.score_pattern_priority(&dummy_pattern, 50), 150);
    assert!(reg.allow_parallel_dispatch(&dummy_pattern, 2));
    assert!(!reg.allow_parallel_dispatch(&dummy_pattern, 0));
    let _unused: BTreeSet<u8> = BTreeSet::new();
}
