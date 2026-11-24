use std::collections::BTreeMap;

use mk_ae2_domain::acl::engine::{BlockPos, ChunkPos, DimensionId, Identifier, ItemStack};
use mk_ae2_domain::autocrafting_dag::calculate_crafting_plan;
use mk_ae2_domain::build_default_ae2_tag_registry;
use mk_ae2_domain::buses_planes::MeInterfaceState;
use mk_ae2_domain::cable_bus::{
    CableBusState, CablePartKind, CableType, CoreCableState, FacadeState, IlluminatedPanelTier,
    SubVoxelHit,
};
use mk_ae2_domain::contracts::{AEColor, Actionable, ChannelMode, Facing, PowerConfig};
use mk_ae2_domain::crafting_cpu::{CpuBlockKind, MolecularAssemblerState};
use mk_ae2_domain::energy_grid::{
    CrystalResonanceGeneratorState, EnergyCellState, EnergyCellTier, MAE_PER_AE,
    VibrationChamberState,
};
use mk_ae2_domain::grid_graph::{GridFlags, GridNodeKind};
use mk_ae2_domain::machines_world::{
    Ae2RecipeRegistry, ChargerState, InscriberProcessMode, MeteoriteCraterType,
    create_quantum_entangled_pair, plan_meteorite, try_in_world_transform,
};
use mk_ae2_domain::native_bridge::{
    Ae2NetPacket, CableBusInteractionOutcome, DriveLedColor, cable_bus_state_properties,
    drive_slot_led_colors, interact_cable_bus,
};
use mk_ae2_domain::p2p_qnb::QuantumBridgeEndpoint;
use mk_ae2_domain::pattern_encoder::{EncodedPattern, PatternId, PatternKind, PatternSlotSpec};
use mk_ae2_domain::spatial_io::SpatialPlotId;
use mk_ae2_domain::storage_cells::{
    AeKey, BasicStorageCellState, CellChannelKind, CellSlot, CellTier, CondenserMode,
    IoPortState, MatterCondenserState, MeChestState, MeDriveState,
};
use mk_ae2_domain::world_state::Ae2UniverseState;

#[test]
fn universe_state_cable_placement_channel_routing_and_json_roundtrip() {
    let mut universe = Ae2UniverseState::new();
    let ow = DimensionId::overworld();

    let mut drive = MeDriveState::new(10);
    let mut cell = BasicStorageCellState::new(CellTier::Tier4k, CellChannelKind::Item);
    let _ = cell.insert(
        AeKey::item("ae2:certus_quartz_crystal"),
        64,
        mk_ae2_domain::contracts::Actionable::Modulate,
    );
    drive.slots[0] = Some(CellSlot::Basic(cell));

    let leds = drive_slot_led_colors(&drive, true);
    assert_eq!(leds[0], DriveLedColor::LightBlue);
    assert_eq!(leds[1], DriveLedColor::Off);
    assert_eq!(drive_slot_led_colors(&drive, false)[0], DriveLedColor::Off);

    // Place Controller at (0,64,0), Smart Cable at (1,64,0), Terminal CableBus at (2,64,0), Drive at (3,64,0)
    let mode = universe.server_config.channels.channel_mode;
    {
        let ds = universe.dim_mut(&ow);
        ds.register_machine_node(
            &ow,
            BlockPos::new(0, 64, 0),
            GridNodeKind::Controller,
            GridFlags::DENSE_CAPACITY,
            0,
            mode,
        );

        let mut cable1 = CableBusState::new();
        cable1
            .set_core_cable(CoreCableState::new(CableType::Smart, AEColor::Blue))
            .unwrap();
        ds.place_or_update_cable_bus(&ow, BlockPos::new(1, 64, 0), cable1, mode);

        let mut cable2 = CableBusState::new();
        cable2
            .set_core_cable(CoreCableState::new(CableType::Smart, AEColor::Transparent))
            .unwrap();
        cable2
            .attach_part(
                Facing::North,
                CablePartKind::CraftingTerminal {
                    color: AEColor::Blue,
                },
            )
            .unwrap();
        cable2
            .attach_facade(
                Facing::South,
                FacadeState::new(Identifier::unchecked("minecraft:stone"), 0, true),
            )
            .unwrap();
        ds.place_or_update_cable_bus(&ow, BlockPos::new(2, 64, 0), cable2, mode);

        ds.drives.insert(BlockPos::new(3, 64, 0), drive);
        ds.register_machine_node(
            &ow,
            BlockPos::new(3, 64, 0),
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:drive"),
            },
            GridFlags::REQUIRE_CHANNEL,
            1_000,
            mode,
        );
    }

    let ds_ref = universe.dim(&ow).expect("overworld state");
    let bus2 = ds_ref.cable_buses.get(&BlockPos::new(2, 64, 0)).unwrap();
    let core2 = bus2.core.as_ref().unwrap();
    assert!(core2.powered);
    assert!(core2.used_channels >= 1);
    assert!(core2.is_connected(Facing::West));
    assert!(core2.is_connected(Facing::East));

    let props = cable_bus_state_properties(bus2);
    assert_eq!(props[2], ("east", "true"));
    assert_eq!(props[3], ("west", "true"));
    assert_eq!(props[6], ("solid_facade", "true"));
    assert_eq!(props[8], ("light_tier", "11"));

    // JSON persistence roundtrip preserves CableBus, Drive cells, and reconstructs GridGraph!
    let json = universe.to_json_pretty().expect("serialize universe");
    let reloaded = Ae2UniverseState::from_json_str(&json).expect("deserialize universe");
    let reloaded_ow = reloaded.dim(&ow).expect("reloaded overworld");
    assert_eq!(
        reloaded_ow.cable_buses.get(&BlockPos::new(2, 64, 0)),
        ds_ref.cable_buses.get(&BlockPos::new(2, 64, 0))
    );
    assert_eq!(reloaded_ow.drives.len(), 1);
    assert!(reloaded_ow.node_positions.contains_key(&BlockPos::new(1, 64, 0)));

    // Config TOML hot-reload switches channel mode
    let mut universe2 = reloaded;
    universe2
        .reload_server_config_toml("[channels]\nchannel_mode = \"x4\"\n")
        .expect("reload config");
    assert_eq!(
        universe2.server_config.channels.channel_mode,
        ChannelMode::X4
    );
}

#[test]
fn subvoxel_interaction_net_packet_and_crater_types() {
    let mut bus = CableBusState::new();
    bus.set_core_cable(CoreCableState::new(CableType::Glass, AEColor::Transparent))
        .unwrap();
    bus.attach_part(
        Facing::North,
        CablePartKind::IlluminatedPanel {
            tier: IlluminatedPanelTier::Bright,
            color: AEColor::Cyan,
        },
    )
    .unwrap();
    bus.attach_part(
        Facing::East,
        CablePartKind::Terminal {
            color: AEColor::White,
        },
    )
    .unwrap();
    bus.attach_facade(
        Facing::South,
        FacadeState::new(Identifier::unchecked("ae2:sky_stone_block"), 0, true),
    )
    .unwrap();

    // Opening terminal on East part
    let open = interact_cable_bus(&mut bus, SubVoxelHit::Part(Facing::East), None, false, None);
    assert_eq!(
        open,
        CableBusInteractionOutcome::OpenedTerminal {
            menu_id: "ae2:me_terminal"
        }
    );

    // Painting cable core via Color Applicator
    let painted = interact_cable_bus(
        &mut bus,
        SubVoxelHit::CoreCable,
        Some("ae2:color_applicator"),
        false,
        Some(AEColor::Magenta),
    );
    assert_eq!(painted, CableBusInteractionOutcome::Painted(AEColor::Magenta));
    assert_eq!(bus.core.as_ref().unwrap().color, AEColor::Magenta);

    // Shift + Wrench removes Facade cleanly without touching cable
    let rm_facade = interact_cable_bus(
        &mut bus,
        SubVoxelHit::Facade(Facing::South),
        Some("ae2:certus_quartz_wrench"),
        true,
        None,
    );
    assert_eq!(
        rm_facade,
        CableBusInteractionOutcome::RemovedFacade {
            face: Facing::South,
            mimic_block_id: Identifier::unchecked("ae2:sky_stone_block")
        }
    );
    assert!(bus.facades[Facing::South.bit_index() as usize].is_none());

    // Packet roundtrip on TerminalDelta & SpatialAnchorOverlay
    let pkt = Ae2NetPacket::SpatialAnchorOverlay {
        pos: BlockPos::new(16, 64, 16),
        chunks: vec![ChunkPos::new(1, 1)],
        visible: true,
    };
    let encoded = pkt.encode_bytes().expect("encode");
    let decoded = Ae2NetPacket::decode_bytes(&encoded).expect("decode");
    assert_eq!(pkt, decoded);

    // Meteorite crater biome mapping + power config check
    let desert_meteor = plan_meteorite(
        100,
        BlockPos::ZERO,
        &Identifier::unchecked("minecraft:desert"),
    );
    let ocean_meteor = plan_meteorite(
        100,
        BlockPos::ZERO,
        &Identifier::unchecked("minecraft:deep_ocean"),
    );
    assert_eq!(desert_meteor.crater_type, MeteoriteCraterType::Lava);
    assert_eq!(ocean_meteor.crater_type, MeteoriteCraterType::Water);
    let _ = PowerConfig::default();
    let _unused_map: BTreeMap<u8, u8> = BTreeMap::new();
}

#[test]
fn wave4_dimension_state_roundtrip_cpu_cuboid_io_port_emitter_and_entanglement() {
    let mut universe = Ae2UniverseState::new();
    let ow = DimensionId::overworld();
    let mode = universe.server_config.channels.channel_mode;

    // 1. Entangled singularities work cleanly with both ae2:ender_dust and minecraft:ender_pearl
    let pair_dust = create_quantum_entangled_pair(
        &[
            ItemStack::single("ae2:singularity"),
            ItemStack::single("ae2:ender_dust"),
        ],
        true,
        11,
    )
    .expect("ender_dust pair");
    let pair_pearl = create_quantum_entangled_pair(
        &[
            ItemStack::single("ae2:singularity"),
            ItemStack::single("minecraft:ender_pearl"),
        ],
        true,
        22,
    )
    .expect("ender_pearl pair");
    assert_eq!(pair_dust.0.item_id.as_str(), "ae2:quantum_entangled_singularity");
    assert_eq!(pair_pearl.0.item_id.as_str(), "ae2:quantum_entangled_singularity");
    let pearl_freq = pair_pearl
        .0
        .payload
        .get("freq")
        .and_then(|v| v.as_u64())
        .expect("entangled pearl frequency");
    assert_eq!(
        Some(pearl_freq),
        pair_pearl.1.payload.get("freq").and_then(|v| v.as_u64())
    );
    assert!((1..=(i64::MAX as u64)).contains(&pearl_freq));

    // 2. Build connected ME network with Controller, CRG power source, ME Chest, IO Port,
    //    Interface, Condenser, Spatial IO Port, Energy Cell, Vibration Chamber, Crafting CPU cuboid,
    //    and Level Emitters on a CableBus.
    let ctrl_pos = BlockPos::new(0, 64, 0);
    let crg_pos = BlockPos::new(1, 64, 0);
    let cell_pos = BlockPos::new(2, 64, 0);
    let vib_pos = BlockPos::new(3, 64, 0);
    let chest_pos = BlockPos::new(-1, 64, 0);
    let io_pos = BlockPos::new(-2, 64, 0);
    let iface_pos = BlockPos::new(-3, 64, 0);
    let cond_pos = BlockPos::new(0, 65, 0);
    let spatial_pos = BlockPos::new(0, 64, -1);
    let cpu_storage_pos = BlockPos::new(0, 64, 1);
    let cpu_accel_pos = BlockPos::new(0, 65, 1);
    let bus_pos = BlockPos::new(-1, 65, 0);

    {
        let ds = universe.dim_mut(&ow);
        ds.register_machine_node(
            &ow,
            ctrl_pos,
            GridNodeKind::Controller,
            GridFlags::DENSE_CAPACITY,
            0,
            mode,
        );

        ds.resonance_generators
            .insert(crg_pos, CrystalResonanceGeneratorState::default());
        ds.register_machine_node(
            &ow,
            crg_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:crystal_resonance_generator"),
            },
            GridFlags::NONE,
            0,
            mode,
        );

        ds.energy_cells.insert(cell_pos, EnergyCellState::standard());
        ds.register_machine_node(
            &ow,
            cell_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:energy_cell"),
            },
            GridFlags::NONE,
            0,
            mode,
        );

        ds.vibration_chambers
            .insert(vib_pos, VibrationChamberState::default());
        ds.register_machine_node(
            &ow,
            vib_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:vibration_chamber"),
            },
            GridFlags::NONE,
            0,
            mode,
        );

        // ME Chest holding an empty 1k cell ready to receive IO Port transfers
        let mut chest = MeChestState::new(5);
        chest.slot = Some(CellSlot::Basic(BasicStorageCellState::new(
            CellTier::Tier1k,
            CellChannelKind::Item,
        )));
        ds.me_chests.insert(chest_pos, chest);
        ds.register_machine_node(
            &ow,
            chest_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:me_chest"),
            },
            GridFlags::REQUIRE_CHANNEL,
            1_000,
            mode,
        );

        // IO Port with an input cell holding 32 iron ingots
        let mut src_cell = BasicStorageCellState::new(CellTier::Tier1k, CellChannelKind::Item);
        let _ = src_cell.insert(AeKey::item("minecraft:iron_ingot"), 32, Actionable::Modulate);
        let mut io_port = IoPortState::default();
        io_port.input_slots[0] = Some(CellSlot::Basic(src_cell));
        ds.io_ports.insert(io_pos, io_port);
        ds.register_machine_node(
            &ow,
            io_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:io_port"),
            },
            GridFlags::REQUIRE_CHANNEL,
            500,
            mode,
        );

        let nid_iface = ds.register_machine_node(
            &ow,
            iface_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:interface"),
            },
            GridFlags::REQUIRE_CHANNEL,
            500,
            mode,
        );
        let gid = ds.grid_graph.node(nid_iface).unwrap().grid_id;
        ds.interfaces
            .insert(iface_pos, MeInterfaceState::new(gid, 0));

        ds.condensers.insert(
            cond_pos,
            MatterCondenserState {
                mode: CondenserMode::MatterBalls,
                installed_component: Some(CellTier::Tier1k),
                ..Default::default()
            },
        );
        ds.register_machine_node(
            &ow,
            cond_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:condenser"),
            },
            GridFlags::NONE,
            0,
            mode,
        );

        ds.spatial_io_ports.insert(spatial_pos, Some(SpatialPlotId(7)));
        ds.register_machine_node(
            &ow,
            spatial_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:spatial_io_port"),
            },
            GridFlags::REQUIRE_CHANNEL,
            500,
            mode,
        );

        // 1x2x1 Crafting CPU cuboid formed dynamically during solve_all_dirty_grids
        ds.crafting_blocks
            .insert(cpu_storage_pos, CpuBlockKind::CraftingStorage(CellTier::Tier4k));
        ds.register_machine_node(
            &ow,
            cpu_storage_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:4k_crafting_storage"),
            },
            GridFlags::REQUIRE_CHANNEL,
            500,
            mode,
        );
        ds.crafting_blocks
            .insert(cpu_accel_pos, CpuBlockKind::CraftingAccelerator);
        ds.register_machine_node(
            &ow,
            cpu_accel_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:crafting_accelerator"),
            },
            GridFlags::REQUIRE_CHANNEL,
            500,
            mode,
        );

        // CableBus carrying Storage + Energy Level Emitters on top of chest_pos
        let mut emitter_bus = CableBusState::new();
        emitter_bus
            .set_core_cable(CoreCableState::new(CableType::Glass, AEColor::Transparent))
            .unwrap();
        emitter_bus
            .attach_part(Facing::Up, CablePartKind::StorageLevelEmitter)
            .unwrap();
        emitter_bus
            .attach_part(Facing::North, CablePartKind::EnergyLevelEmitter)
            .unwrap();
        ds.place_or_update_cable_bus(&ow, bus_pos, emitter_bus, mode);
    }

    // Tick once: CRG powers grid, IO Port transfers 32 iron_ingot into ME Chest cell,
    // sync_storage_to_dimension_blocks saves it to ds.me_chests, CPU cuboid forms,
    // and level_emitter_signals toggles to 15.
    let _fx = universe.tick_all();
    {
        let ds = universe.dim_mut(&ow);
        let chest = ds.me_chests.get(&chest_pos).expect("me_chest");
        let Some(CellSlot::Basic(chest_cell)) = chest.slot.as_ref() else {
            panic!("expected Basic cell in ME chest");
        };
        assert_eq!(chest_cell.contents.get(&AeKey::item("minecraft:iron_ingot")), 32);

        // Re-running solve_all_dirty_grids preserves storage items synced from dimension blocks
        ds.solve_all_dirty_grids(mode);
        let nid = ds.node_positions[&ctrl_pos];
        let gid = ds.grid_graph.node(nid).unwrap().grid_id;
        assert_eq!(
            ds.storage_networks[&gid]
                .snapshot_counter()
                .get(&AeKey::item("minecraft:iron_ingot")),
            32
        );

        // Verify solid-cuboid Crafting CPU cluster auto-formed (4096 bytes, 2 co-processors)
        let cpus = &ds.crafting_cpus[&gid].cpus;
        assert_eq!(cpus.len(), 1);
        assert_eq!(cpus[0].specs.total_storage_bytes, 4_096);
        assert_eq!(cpus[0].specs.co_processors, 2);

        // Verify level emitter signal turned on (15)
        assert_eq!(ds.level_emitter_signals.get(&bus_pos).copied(), Some(15));
    }

    // 3. Verify full JSON roundtrip across all 9 new Ae2DimensionState maps
    let json = universe.to_json_pretty().expect("serialize");
    let reloaded = Ae2UniverseState::from_json_str(&json).expect("deserialize");
    let ds2 = reloaded.dim(&ow).expect("overworld");
    assert_eq!(ds2.me_chests.len(), 1);
    assert_eq!(ds2.condensers.len(), 1);
    assert_eq!(ds2.io_ports.len(), 1);
    assert_eq!(ds2.interfaces.len(), 1);
    assert_eq!(ds2.spatial_io_ports.get(&spatial_pos).copied(), Some(Some(SpatialPlotId(7))));
    assert_eq!(ds2.crafting_blocks.len(), 2);
    assert_eq!(ds2.energy_cells.len(), 1);
    assert_eq!(ds2.vibration_chambers.len(), 1);
    assert_eq!(ds2.resonance_generators.len(), 1);
    assert_eq!(ds2.level_emitter_signals.get(&bus_pos).copied(), Some(15));
}

#[test]
fn wave5_autocrafting_cpu_tick_interface_sync_and_classic_seed_transforms() {
    // 1. Verify all 3 classic rv6 Crystal Seed water growth transforms
    let recipes = Ae2RecipeRegistry::with_core_defaults();
    let water = Identifier::unchecked("minecraft:water");
    for (seed, pure) in [
        ("ae2:certus_crystal_seed", "ae2:pure_certus_quartz_crystal"),
        ("ae2:nether_crystal_seed", "ae2:pure_nether_quartz_crystal"),
        ("ae2:fluix_crystal_seed", "ae2:pure_fluix_crystal"),
    ] {
        let out = try_in_world_transform(&[ItemStack::single(seed)], Some(&water), false, &recipes)
            .unwrap_or_else(|| panic!("expected water transform for `{seed}`"));
        assert_eq!(out.outputs.len(), 1);
        assert_eq!(out.outputs[0].item_id.as_str(), pure);
        assert_eq!(out.outputs[0].count, 1);
    }

    // 2. Build a connected powered overworld ME grid with Drive, Interface, Crafting CPU,
    //    Molecular Assembler, and persistent encoded patterns
    let mut universe = Ae2UniverseState::new();
    let ow = DimensionId::overworld();
    let mode = universe.server_config.channels.channel_mode;

    let ctrl_pos = BlockPos::new(0, 64, 0);
    let crg_pos = BlockPos::new(1, 64, 0);
    let drive_pos = BlockPos::new(2, 64, 0);
    let iface_pos = BlockPos::new(3, 64, 0);
    let cpu_storage_pos = BlockPos::new(0, 65, 0);
    let cpu_accel_pos = BlockPos::new(1, 65, 0);
    let ma_pos = BlockPos::new(2, 65, 0);

    let sticks_pattern = EncodedPattern {
        id: PatternId(42),
        recipe_id: Identifier::unchecked("minecraft:stick"),
        kind: PatternKind::Crafting {
            grid_3x3: Default::default(),
            allow_substitutes: false,
            allow_fluid_substitutes: false,
        },
        inputs: vec![PatternSlotSpec::exact(
            AeKey::item("minecraft:oak_planks"),
            2,
        )],
        outputs: vec![(AeKey::item("minecraft:stick"), 4)],
        allow_substitutes: false,
    };

    let gid = {
        let ds = universe.dim_mut(&ow);
        ds.controllers.insert(ctrl_pos);
        let nid_ctrl = ds.register_machine_node(
            &ow,
            ctrl_pos,
            GridNodeKind::Controller,
            GridFlags::DENSE_CAPACITY,
            0,
            mode,
        );

        ds.resonance_generators
            .insert(crg_pos, CrystalResonanceGeneratorState::default());
        ds.register_machine_node(
            &ow,
            crg_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:crystal_resonance_generator"),
            },
            GridFlags::NONE,
            0,
            mode,
        );

        let mut drive = MeDriveState::new(10);
        let mut cell = BasicStorageCellState::new(CellTier::Tier64k, CellChannelKind::Item);
        let _ = cell.insert(AeKey::item("minecraft:oak_planks"), 32, Actionable::Modulate);
        let _ = cell.insert(AeKey::item("minecraft:cobblestone"), 16, Actionable::Modulate);
        drive.slots[0] = Some(CellSlot::Basic(cell));
        ds.drives.insert(drive_pos, drive);
        ds.register_machine_node(
            &ow,
            drive_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:drive"),
            },
            GridFlags::REQUIRE_CHANNEL,
            1_000,
            mode,
        );

        let gid = ds.grid_graph.node(nid_ctrl).unwrap().grid_id;
        let mut iface = MeInterfaceState::new(gid, 0);
        iface.config_slots[0] = Some((AeKey::item("minecraft:cobblestone"), 8));
        ds.interfaces.insert(iface_pos, iface);
        ds.register_machine_node(
            &ow,
            iface_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:interface"),
            },
            GridFlags::REQUIRE_CHANNEL,
            500,
            mode,
        );

        ds.crafting_blocks
            .insert(cpu_storage_pos, CpuBlockKind::CraftingStorage(CellTier::Tier4k));
        ds.register_machine_node(
            &ow,
            cpu_storage_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:4k_crafting_storage"),
            },
            GridFlags::REQUIRE_CHANNEL,
            500,
            mode,
        );
        ds.crafting_blocks
            .insert(cpu_accel_pos, CpuBlockKind::CraftingAccelerator);
        ds.register_machine_node(
            &ow,
            cpu_accel_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:crafting_accelerator"),
            },
            GridFlags::REQUIRE_CHANNEL,
            500,
            mode,
        );

        let nid_ma = ds.register_machine_node(
            &ow,
            ma_pos,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:molecular_assembler"),
            },
            GridFlags::NONE,
            0,
            mode,
        );
        ds.molecular_assemblers
            .insert(ma_pos, MolecularAssemblerState::new(nid_ma, 0));

        ds.encoded_patterns
            .insert(sticks_pattern.id, sticks_pattern.clone());
        ds.solve_all_dirty_grids(mode);
        ds.grid_graph.node(ds.node_positions[&ctrl_pos]).unwrap().grid_id
    };

    // Two ticks allow CRG power generation + MeInterfaceState::tick_sync against live ME storage
    let _ = universe.tick_all();
    let _ = universe.tick_all();
    {
        let ds = universe.dim_mut(&ow);
        assert_eq!(
            ds.interfaces[&iface_pos].storage_slots[0],
            Some((AeKey::item("minecraft:cobblestone"), 8))
        );
        let stock = ds.storage_networks[&gid].snapshot_counter();
        assert_eq!(stock.get(&AeKey::item("minecraft:cobblestone")), 8);

        let plan = calculate_crafting_plan(
            &AeKey::item("minecraft:stick"),
            8,
            &stock,
            std::slice::from_ref(&sticks_pattern),
        );
        assert!(plan.missing_ingredients.is_empty());

        let mut net = ds.storage_networks.remove(&gid).unwrap();
        let mgr = ds.crafting_cpus.get_mut(&gid).expect("crafting CPU manager");
        let (cpu_id, _job_id) = mgr.submit_job(&plan, &mut net).expect("submit craft job");
        assert!(cpu_id >= 1);
        ds.storage_networks.insert(gid, net);
    }

    for _ in 0..30 {
        let _ = universe.tick_all();
        let ds = universe.dim(&ow).unwrap();
        if ds.crafting_cpus[&gid].cpus.iter().all(|c| c.is_idle()) {
            break;
        }
    }

    let ds = universe.dim(&ow).unwrap();
    assert!(ds.crafting_cpus[&gid].cpus.iter().all(|c| c.is_idle()));
    let final_stock = ds.storage_networks[&gid].snapshot_counter();
    assert!(final_stock.get(&AeKey::item("minecraft:stick")) >= 8);
    assert_eq!(final_stock.get(&AeKey::item("minecraft:oak_planks")), 28);

    let json = universe.to_json_pretty().expect("serialize");
    let reloaded = Ae2UniverseState::from_json_str(&json).expect("deserialize");
    let ds2 = reloaded.dim(&ow).expect("overworld");
    assert_eq!(ds2.encoded_patterns.len(), 1);
}

#[test]
fn wave6_p0_to_p2_remediation_regressions() {
    // 1. Pure crystals registered across canonical AE2/common tags + Inscriber pure crystal & pure dust recipes
    let tags = build_default_ae2_tag_registry();
    for (item, tag) in [
        ("ae2:pure_certus_quartz_crystal", "c:gems/certus_quartz"),
        ("ae2:pure_certus_quartz_crystal", "ae2:all_certus_quartz"),
        ("ae2:pure_fluix_crystal", "c:gems/fluix"),
        ("ae2:pure_fluix_crystal", "ae2:all_fluix"),
        ("ae2:pure_nether_quartz_crystal", "c:gems/quartz"),
        ("ae2:pure_nether_quartz_crystal", "ae2:all_nether_quartz"),
    ] {
        assert!(
            tags.item_has_tag(&Identifier::unchecked(item), &Identifier::unchecked(tag)),
            "expected `{item}` in tag `{tag}`"
        );
    }

    let recipes = Ae2RecipeRegistry::with_core_defaults();
    let pure_proc = recipes
        .match_inscriber(
            Some(&Identifier::unchecked("ae2:calculation_processor_press")),
            &Identifier::unchecked("ae2:pure_certus_quartz_crystal"),
            None,
        )
        .expect("pure certus calculation processor recipe");
    assert_eq!(pure_proc.mode, InscriberProcessMode::Inscribe);
    assert_eq!(pure_proc.output.as_str(), "ae2:printed_calculation_processor");

    let pure_certus_dust = recipes
        .match_inscriber(
            None,
            &Identifier::unchecked("ae2:pure_certus_quartz_crystal"),
            None,
        )
        .expect("pure certus dust inscriber recipe");
    assert_eq!(pure_certus_dust.output.as_str(), "ae2:certus_quartz_dust");

    let pure_fluix_dust = recipes
        .match_inscriber(None, &Identifier::unchecked("ae2:pure_fluix_crystal"), None)
        .expect("pure fluix dust inscriber recipe");
    assert_eq!(pure_fluix_dust.output.as_str(), "ae2:fluix_dust");

    // 2. Charger recharges fresh empty-payload AE2 chargeable tools & populates energy_mae + max_energy_mae
    for item_id in [
        "ae2:charged_staff",
        "ae2:entropy_manipulator",
        "ae2:matter_cannon",
        "ae2:portable_item_cell_1k",
    ] {
        let mut chg = ChargerState {
            stack: Some(ItemStack::single(item_id)),
            internal_buffer_mae: 500_000 * MAE_PER_AE,
            max_buffer_mae: 500_000 * MAE_PER_AE,
            ..Default::default()
        };
        let _done = chg.tick_charger(&recipes, 10);
        let charged = chg.stack.as_ref().expect("charged item still in charger");
        let e = charged
            .payload
            .get("energy_mae")
            .and_then(|v| v.as_u64())
            .expect("energy_mae populated");
        let max_e = charged
            .payload
            .get("max_energy_mae")
            .and_then(|v| v.as_u64())
            .expect("max_energy_mae populated");
        assert!(e > 0 && e <= max_e, "`{item_id}` energy {e}/{max_e}");
    }

    // 3. Quantum Entangled Singularity masks high-bit negative-coord seeds to positive signed 63-bit i64 range
    let (ent_a, ent_b) = create_quantum_entangled_pair(
        &[
            ItemStack::single("ae2:singularity"),
            ItemStack::single("minecraft:ender_pearl"),
        ],
        true,
        0xC059_0000_0000_0000,
    )
    .expect("pair with high-bit seed");
    let masked_freq = ent_a
        .payload
        .get("freq")
        .and_then(|v| v.as_u64())
        .expect("positive freq field");
    assert_eq!(
        Some(masked_freq),
        ent_b.payload.get("freq").and_then(|v| v.as_u64())
    );
    assert!((1..=(i64::MAX as u64)).contains(&masked_freq));

    // 4. Ae2UniverseState::tick_all QNB live 22 AE/t tax, same-dim grid merge, cross-dim storage bridge, and clean unlink
    let mut universe = Ae2UniverseState::new();
    let mode = universe.server_config.channels.channel_mode;
    let ow = DimensionId::overworld();
    let nether = DimensionId::nether();

    let ow_link_a = BlockPos::new(0, 64, 0);
    let ow_cell_a = BlockPos::new(1, 64, 0);
    let ow_link_b = BlockPos::new(40, 64, 0);
    let ow_cell_b = BlockPos::new(41, 64, 0);
    let neth_link = BlockPos::new(0, 64, 0);
    let neth_cell = BlockPos::new(1, 64, 0);

    let (nid_a, nid_b, nid_neth) = {
        let ds_ow = universe.dim_mut(&ow);
        ds_ow.quantum_links.insert(ow_link_a);
        ds_ow.quantum_links.insert(ow_link_b);
        let mut cell_a = EnergyCellState::new(EnergyCellTier::Standard);
        cell_a.stored_mae = 10_000 * MAE_PER_AE;
        ds_ow.energy_cells.insert(ow_cell_a, cell_a);
        ds_ow.register_machine_node(
            &ow,
            ow_cell_a,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:energy_cell"),
            },
            GridFlags::NONE,
            0,
            mode,
        );
        let na = ds_ow.register_machine_node(
            &ow,
            ow_link_a,
            GridNodeKind::QuantumBridge { link_id: 0 },
            GridFlags::DENSE_CAPACITY,
            0,
            mode,
        );

        let mut cell_b = EnergyCellState::new(EnergyCellTier::Standard);
        cell_b.stored_mae = 10_000 * MAE_PER_AE;
        ds_ow.energy_cells.insert(ow_cell_b, cell_b);
        ds_ow.register_machine_node(
            &ow,
            ow_cell_b,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:energy_cell"),
            },
            GridFlags::NONE,
            0,
            mode,
        );
        let nb = ds_ow.register_machine_node(
            &ow,
            ow_link_b,
            GridNodeKind::QuantumBridge { link_id: 0 },
            GridFlags::DENSE_CAPACITY,
            0,
            mode,
        );
        let gid_a = ds_ow.grid_graph.node(na).unwrap().grid_id;
        let gid_b = ds_ow.grid_graph.node(nb).unwrap().grid_id;
        assert_ne!(gid_a, gid_b, "two overworld bridges start in disjoint grids");

        let ds_neth = universe.dim_mut(&nether);
        ds_neth.quantum_links.insert(neth_link);
        let mut cell_n = EnergyCellState::new(EnergyCellTier::Standard);
        cell_n.stored_mae = 10_000 * MAE_PER_AE;
        ds_neth.energy_cells.insert(neth_cell, cell_n);
        ds_neth.register_machine_node(
            &nether,
            neth_cell,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:energy_cell"),
            },
            GridFlags::NONE,
            0,
            mode,
        );
        let nn = ds_neth.register_machine_node(
            &nether,
            neth_link,
            GridNodeKind::QuantumBridge { link_id: 0 },
            GridFlags::DENSE_CAPACITY,
            0,
            mode,
        );
        (na, nb, nn)
    };

    universe.upsert_qnb_endpoint(QuantumBridgeEndpoint {
        node_id: nid_a,
        dim: ow.clone(),
        center_pos: ow_link_a,
        ring_formed: true,
        singularity_id: Some(777),
        has_local_power: true,
    });
    universe.upsert_qnb_endpoint(QuantumBridgeEndpoint {
        node_id: nid_b,
        dim: ow.clone(),
        center_pos: ow_link_b,
        ring_formed: true,
        singularity_id: Some(777),
        has_local_power: true,
    });
    let _ = universe.tick_all();

    // First tick merges overworld grids A and B; verify both share grid ID and exact 44 AE/t QNB tax on subsequent tick.
    let ga = {
        let ds_ow = universe.dim(&ow).unwrap();
        let ga = ds_ow.grid_graph.node(nid_a).unwrap().grid_id;
        let gb = ds_ow.grid_graph.node(nid_b).unwrap().grid_id;
        assert_eq!(ga, gb, "same-dimension QNB pair must merge grids");
        ga
    };
    let before_mae = universe.dim(&ow).unwrap().energy_grids[&ga].total_stored_mae();
    let _ = universe.tick_all();
    let after_mae = universe.dim(&ow).unwrap().energy_grids[&ga].total_stored_mae();
    assert_eq!(
        before_mae - after_mae,
        44 * MAE_PER_AE,
        "two active QNB endpoints must consume exact 44 AE/t total local power tax"
    );

    // Reassign endpoint B to link across dimensions (Overworld A <-> Nether N with freq 888)
    universe.dim_mut(&ow).remove_block_node(ow_link_b, mode);
    universe.upsert_qnb_endpoint(QuantumBridgeEndpoint {
        node_id: nid_a,
        dim: ow.clone(),
        center_pos: ow_link_a,
        ring_formed: true,
        singularity_id: Some(888),
        has_local_power: true,
    });
    universe.upsert_qnb_endpoint(QuantumBridgeEndpoint {
        node_id: nid_neth,
        dim: nether.clone(),
        center_pos: neth_link,
        ring_formed: true,
        singularity_id: Some(888),
        has_local_power: true,
    });
    let _ = universe.tick_all();
    let ow_gid = universe.dim(&ow).unwrap().grid_graph.node(nid_a).unwrap().grid_id;
    let neth_gid = universe.dim(&nether).unwrap().grid_graph.node(nid_neth).unwrap().grid_id;
    let linked = universe.linked_storage_grids(&ow, ow_gid);
    assert!(
        linked.contains(&(nether.clone(), neth_gid)),
        "expected cross-dimension storage link to nether grid `{neth_gid:?}` in `{linked:?}`"
    );

    // Removing singularity cleanly breaks the bridge link on next tick
    universe.upsert_qnb_endpoint(QuantumBridgeEndpoint {
        node_id: nid_neth,
        dim: nether.clone(),
        center_pos: neth_link,
        ring_formed: true,
        singularity_id: None,
        has_local_power: true,
    });
    let _ = universe.tick_all();
    let ow_gid_after = universe.dim(&ow).unwrap().grid_graph.node(nid_a).unwrap().grid_id;
    let linked_after = universe.linked_storage_grids(&ow, ow_gid_after);
    assert!(
        !linked_after.contains(&(nether.clone(), neth_gid)),
        "clearing singularity must unlink cross-dimension bridge"
    );

    // 5. Controller persistence JSON roundtrip retains Controller node in rebuild_topology_from_state
    let mut ctrl_uni = Ae2UniverseState::new();
    let ctrl_pos = BlockPos::new(10, 70, -5);
    {
        let ds = ctrl_uni.dim_mut(&ow);
        ds.controllers.insert(ctrl_pos);
        ds.register_machine_node(
            &ow,
            ctrl_pos,
            GridNodeKind::Controller,
            GridFlags::DENSE_CAPACITY,
            6_000,
            mode,
        );
    }
    let ctrl_json = ctrl_uni.to_json_pretty().expect("serialize controller universe");
    let mut ctrl_reloaded = Ae2UniverseState::from_json_str(&ctrl_json).expect("reload universe");
    let ds_ctrl = ctrl_reloaded.dim_mut(&ow);
    assert!(ds_ctrl.controllers.contains(&ctrl_pos));
    ds_ctrl.rebuild_topology_from_state(&ow, mode);
    let reloaded_nid = ds_ctrl
        .node_positions
        .get(&ctrl_pos)
        .copied()
        .expect("controller node rebuilt after reload");
    assert_eq!(
        ds_ctrl.grid_graph.node(reloaded_nid).unwrap().kind,
        GridNodeKind::Controller
    );
}
