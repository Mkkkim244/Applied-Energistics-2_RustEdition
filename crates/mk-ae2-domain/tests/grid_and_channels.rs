use mk_ae2_domain::acl::engine::{BlockPos, DimensionId, Identifier};
use mk_ae2_domain::acl::resource::{EnergyUnit, EuVoltageTier, Quantity};
use mk_ae2_domain::acl::tick_guard::{Acceleratable, TickGuardDispatcher, TickPolicy};
use mk_ae2_domain::channels::{
    ControllerConflictReason, ControllerState, P2pMeLink, ChannelScratch, solve_grid_channels,
    validate_controllers,
};
use mk_ae2_domain::contracts::{AEColor, Actionable, ChannelMode, Facing, PowerConfig};
use mk_ae2_domain::energy_grid::{
    CrystalResonanceGeneratorState, EnergyAcceptorState, EnergyCellState, EnergyGrid, MAE_PER_AE,
    VibrationChamberState, acl_energy_to_mae, fe_to_mae, mae_to_fe,
};
use mk_ae2_domain::grid_graph::{
    GridEvent, GridFlags, GridGraph, GridNodeId, GridNodeKind,
};
use mk_ae2_domain::sleep_scheduler::{
    SleepableTickQueue, TickRateModulation, TickingRequest,
};

struct BoundedBusMachine {
    steps: u32,
}

impl Acceleratable for BoundedBusMachine {
    fn tick_policy(&self) -> TickPolicy {
        TickPolicy::StepBounded {
            max_steps_per_tick: 4,
        }
    }

    fn tick_with_scale(&mut self, dt_multiplier: u32) {
        self.steps += dt_multiplier;
    }
}

fn add_cable(graph: &mut GridGraph, x: i32, y: i32, z: i32, dense: bool, color: AEColor) -> GridNodeId {
    let flags = if dense {
        GridFlags::DENSE_CAPACITY | GridFlags::PREFERRED
    } else {
        GridFlags::NONE
    };
    graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(x, y, z),
        None,
        GridNodeKind::Cable { dense, smart: true },
        flags,
        color,
        10,
    )
}

fn add_controller(graph: &mut GridGraph, x: i32, y: i32, z: i32) -> GridNodeId {
    graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(x, y, z),
        None,
        GridNodeKind::Controller,
        GridFlags::NONE,
        AEColor::Transparent,
        6_000,
    )
}

fn add_device(graph: &mut GridGraph, x: i32, y: i32, z: i32, id: &str) -> GridNodeId {
    graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(x, y, z),
        None,
        GridNodeKind::Machine {
            block_id: Identifier::unchecked(id),
        },
        GridFlags::REQUIRE_CHANNEL | GridFlags::CANNOT_CARRY,
        AEColor::Transparent,
        1_000,
    )
}

#[test]
fn tarjan_bridges_cycle_non_split_local_split_and_small_to_large_merge() {
    let mut graph = GridGraph::new();
    let n0 = add_cable(&mut graph, 0, 0, 0, false, AEColor::Transparent);
    let n1 = add_cable(&mut graph, 1, 0, 0, false, AEColor::Transparent);
    let n2 = add_cable(&mut graph, 2, 0, 0, false, AEColor::Transparent);
    let n3 = add_cable(&mut graph, 3, 0, 0, false, AEColor::Transparent);
    let n4 = add_cable(&mut graph, 4, 0, 0, false, AEColor::Transparent);

    // Cycle: n0 - n1 - n2 - n0; bridge: n2 - n3 - n4.
    assert!(graph.connect(n0, n1));
    assert!(graph.connect(n1, n2));
    assert!(graph.connect(n2, n0));
    assert!(graph.connect(n2, n3));
    assert!(graph.connect(n3, n4));

    let g_main = graph.node(n0).unwrap().grid_id;
    let g_tail_orig = graph.node(n4).unwrap().grid_id;
    assert_eq!(graph.node(n4).unwrap().grid_id, g_main);
    let _ = g_tail_orig;

    let bridges = graph.recompute_bridges(g_main);
    assert_eq!(bridges.len(), 2);
    assert!(bridges.contains(&(GridNodeId(n2.0.min(n3.0)), GridNodeId(n2.0.max(n3.0)))));
    assert!(bridges.contains(&(GridNodeId(n3.0.min(n4.0)), GridNodeId(n3.0.max(n4.0)))));

    // Disconnect cycle edge (n0, n2) -> cached non-bridge O(1) fast path, no split!
    graph.drain_events();
    assert!(graph.disconnect(n0, n2));
    assert_eq!(graph.node(n0).unwrap().grid_id, g_main);
    assert_eq!(graph.node(n2).unwrap().grid_id, g_main);
    let ev = graph.drain_events();
    assert!(!ev.iter().any(|e| matches!(e, GridEvent::GridSplit { .. })));

    // Cut bridge (n2, n3): smaller side {n3, n4} migrates into new grid, {n0, n1, n2} stays!
    assert!(graph.disconnect(n2, n3));
    let g_small = graph.node(n3).unwrap().grid_id;
    assert_ne!(g_small, g_main);
    assert_eq!(graph.node(n4).unwrap().grid_id, g_small);
    assert_eq!(graph.node(n0).unwrap().grid_id, g_main);
    assert_eq!(graph.node(n1).unwrap().grid_id, g_main);
    assert_eq!(graph.node(n2).unwrap().grid_id, g_main);

    let split_events = graph.drain_events();
    assert!(split_events.iter().any(|e| matches!(
        e,
        GridEvent::GridSplit {
            original,
            spawned,
            moved_nodes: 2
        } if *original == g_main && *spawned == g_small
    )));

    // Merge small back into large -> keeps larger grid ID (g_main).
    assert!(graph.connect(n2, n3));
    assert_eq!(graph.node(n3).unwrap().grid_id, g_main);
    let merge_events = graph.drain_events();
    assert!(merge_events.iter().any(|e| matches!(
        e,
        GridEvent::GridMerged {
            absorbed,
            into
        } if *absorbed == g_small && *into == g_main
    )));
}

#[test]
fn cable_colors_toggle_bus_and_quartz_fiber_power_isolation() {
    let mut graph = GridGraph::new();
    let red = add_cable(&mut graph, 0, 0, 0, false, AEColor::Red);
    let blue = add_cable(&mut graph, 1, 0, 0, false, AEColor::Blue);
    let fluix = add_cable(&mut graph, 2, 0, 0, false, AEColor::Transparent);

    // Mismatched dye colors do not connect; Transparent matches both if bridged properly.
    assert!(!graph.connect(red, blue));
    assert!(graph.connect(red, fluix));
    assert!(graph.connect(fluix, blue));

    // Normal & inverted ToggleBus gating.
    let left = add_cable(&mut graph, 10, 0, 0, false, AEColor::Transparent);
    let right = add_cable(&mut graph, 12, 0, 0, false, AEColor::Transparent);
    let tb = graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(11, 0, 0),
        None,
        GridNodeKind::ToggleBus {
            inverted: false,
            powered: false,
        },
        GridFlags::NONE,
        AEColor::Transparent,
        0,
    );
    assert!(!graph.connect(tb, left));
    assert!(graph.set_toggle_bus_powered(tb, true, &[left, right]));
    assert_eq!(graph.node(left).unwrap().grid_id, graph.node(right).unwrap().grid_id);
    assert!(graph.set_toggle_bus_powered(tb, false, &[left, right]));
    assert_ne!(graph.node(left).unwrap().grid_id, graph.node(right).unwrap().grid_id);

    let inv_tb = graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(11, 1, 0),
        None,
        GridNodeKind::ToggleBus {
            inverted: true,
            powered: false,
        },
        GridFlags::NONE,
        AEColor::Transparent,
        0,
    );
    // Inverted conducts while unpowered, disconnects when powered.
    assert!(graph.connect(inv_tb, left));
    assert!(graph.connect(inv_tb, right));
    assert_eq!(graph.node(left).unwrap().grid_id, graph.node(right).unwrap().grid_id);
    assert!(graph.set_toggle_bus_powered(inv_tb, true, &[left, right]));
    assert_ne!(graph.node(left).unwrap().grid_id, graph.node(right).unwrap().grid_id);

    // Quartz Fiber shares power between separate grids without merging them.
    let sub_a = add_cable(&mut graph, 30, 0, 0, false, AEColor::White);
    let dev_a = add_device(&mut graph, 30, 1, 0, "ae2:drive");
    assert!(graph.connect(sub_a, dev_a));

    let sub_b = add_cable(&mut graph, 32, 0, 0, false, AEColor::Black);
    let dev_b = add_device(&mut graph, 32, 1, 0, "ae2:terminal");
    assert!(graph.connect(sub_b, dev_b));

    let fiber = graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(31, 0, 0),
        None,
        GridNodeKind::QuartzFiber,
        GridFlags::NONE,
        AEColor::Transparent,
        0,
    );
    assert!(!graph.connect(fiber, sub_a));
    assert!(graph.connect_power_only(sub_a, fiber));
    assert!(graph.connect_power_only(fiber, sub_b));

    let ga = graph.node(sub_a).unwrap().grid_id;
    let gb = graph.node(sub_b).unwrap().grid_id;
    assert_ne!(ga, gb);
    let power_group = graph.power_connected_grids(ga);
    assert!(power_group.contains(&ga));
    assert!(power_group.contains(&gb));
    assert_eq!(graph.power_connected_grids(gb), power_group);

    let status = graph.network_status(ga).unwrap();
    assert_eq!(status.total_nodes, 2);
    assert!(status.power_connected_grids.contains(&gb));
}

#[test]
fn controller_multiblock_validation_matches_ae2_rules() {
    // 1. Hollow 7x7x7 frame -> Valid.
    let mut hollow = GridGraph::new();
    let mut frame_nodes = Vec::new();
    for x in 0..7 {
        for y in 0..7 {
            for z in 0..7 {
                let edges = (x == 0 || x == 6) as u8 + (y == 0 || y == 6) as u8 + (z == 0 || z == 6) as u8;
                if edges >= 2 {
                    frame_nodes.push((BlockPos::new(x, y, z), add_controller(&mut hollow, x, y, z)));
                }
            }
        }
    }
    let anchor = frame_nodes[0].1;
    let pos_map: std::collections::BTreeMap<BlockPos, GridNodeId> = frame_nodes.into_iter().collect();
    for (&p, &nid) in &pos_map {
        for f in Facing::ALL {
            if let Some(&nb) = pos_map.get(&f.offset_pos(p)) {
                hollow.connect(nid, nb);
            }
        }
    }
    let gid = hollow.node(anchor).unwrap().grid_id;
    assert!(matches!(
        validate_controllers(&hollow, gid),
        ControllerState::Valid { .. }
    ));

    // 2. Disconnected clusters on same cable grid -> MultipleDisconnectedClusters.
    let mut split_c = GridGraph::new();
    let c1 = add_controller(&mut split_c, 0, 0, 0);
    let cab = add_cable(&mut split_c, 1, 0, 0, false, AEColor::Transparent);
    let c2 = add_controller(&mut split_c, 2, 0, 0);
    split_c.connect(c1, cab);
    split_c.connect(cab, c2);
    assert_eq!(
        validate_controllers(&split_c, split_c.node(c1).unwrap().grid_id),
        ControllerState::Conflict(ControllerConflictReason::MultipleDisconnectedClusters)
    );

    // 3. 8x1x1 line -> Exceeds7x7x7Bounds.
    let mut too_long = GridGraph::new();
    let mut prev = add_controller(&mut too_long, 0, 0, 0);
    for x in 1..8 {
        let cur = add_controller(&mut too_long, x, 0, 0);
        too_long.connect(prev, cur);
        prev = cur;
    }
    assert_eq!(
        validate_controllers(&too_long, too_long.node(prev).unwrap().grid_id),
        ControllerState::Conflict(ControllerConflictReason::Exceeds7x7x7Bounds)
    );

    // 4. Solid 3x3 slab -> CrossAxisIntersection.
    let mut slab = GridGraph::new();
    let mut grid = [[GridNodeId(0); 3]; 3];
    for x in 0..3 {
        for z in 0..3 {
            grid[x][z] = add_controller(&mut slab, x as i32, 0, z as i32);
        }
    }
    for x in 0..3 {
        for z in 0..3 {
            if x + 1 < 3 {
                slab.connect(grid[x][z], grid[x + 1][z]);
            }
            if z + 1 < 3 {
                slab.connect(grid[x][z], grid[x][z + 1]);
            }
        }
    }
    assert_eq!(
        validate_controllers(&slab, slab.node(grid[1][1]).unwrap().grid_id),
        ControllerState::Conflict(ControllerConflictReason::CrossAxisIntersection)
    );
}

#[test]
fn channel_routing_four_modes_dense_branching_max_flow_and_p2p_nesting() {
    let mut scratch = ChannelScratch::new();

    // 1. Ad-hoc 8 vs 9 overload under Default, then X2/X4/Infinite.
    let mut adhoc = GridGraph::new();
    let trunk = add_cable(&mut adhoc, 0, 0, 0, false, AEColor::Transparent);
    let mut devs = Vec::new();
    for i in 1..=10 {
        let d = add_device(&mut adhoc, i, 0, 0, "ae2:drive");
        adhoc.connect(trunk, d);
        devs.push(d);
    }
    let g_ad = adhoc.node(trunk).unwrap().grid_id;

    let res_x2_check = solve_grid_channels(&mut adhoc, g_ad, ChannelMode::Default, true, &[], &mut scratch);
    assert!(res_x2_check.ad_hoc_overloaded);
    assert_eq!(res_x2_check.assigned_channels, 0);

    // Trim to 8 devices -> all 8 online under Default.
    adhoc.remove_node(devs[9]);
    adhoc.remove_node(devs[8]);
    let res8 = solve_grid_channels(&mut adhoc, g_ad, ChannelMode::Default, true, &[], &mut scratch);
    assert!(!res8.ad_hoc_overloaded);
    assert_eq!(res8.assigned_channels, 8);

    // Re-add 9th -> Default fails (overloaded), X2 passes, X4 passes, Infinite passes.
    let d9 = add_device(&mut adhoc, 9, 0, 0, "ae2:drive");
    adhoc.connect(trunk, d9);
    assert!(solve_grid_channels(&mut adhoc, g_ad, ChannelMode::Default, true, &[], &mut scratch).ad_hoc_overloaded);
    let res_x2 = solve_grid_channels(&mut adhoc, g_ad, ChannelMode::X2, true, &[], &mut scratch);
    assert!(!res_x2.ad_hoc_overloaded);
    assert_eq!(res_x2.assigned_channels, 9);
    let res_x4 = solve_grid_channels(&mut adhoc, g_ad, ChannelMode::X4, true, &[], &mut scratch);
    assert_eq!(res_x4.assigned_channels, 9);
    let res_inf = solve_grid_channels(&mut adhoc, g_ad, ChannelMode::Infinite, true, &[], &mut scratch);
    assert_eq!(res_inf.assigned_channels, 9);

    // 2. Single standard cable capped at 8; dense 32 branching into 4x8 normal cables hits 32.
    let mut dense_net = GridGraph::new();
    let ctrl = add_controller(&mut dense_net, 0, 0, 0);
    let d_trunk = add_cable(&mut dense_net, 1, 0, 0, true, AEColor::Transparent);
    dense_net.connect(ctrl, d_trunk);
    for b in 0..4 {
        let branch = add_cable(&mut dense_net, 2, b, 0, false, AEColor::Transparent);
        dense_net.connect(d_trunk, branch);
        for k in 0..8 {
            let dev = add_device(&mut dense_net, 3 + k, b, 0, "ae2:interface");
            dense_net.connect(branch, dev);
        }
    }
    let g_dense = dense_net.node(ctrl).unwrap().grid_id;
    let res_32 = solve_grid_channels(&mut dense_net, g_dense, ChannelMode::Default, true, &[], &mut scratch);
    assert_eq!(res_32.demanded_channels, 32);
    assert_eq!(res_32.assigned_channels, 32);
    assert_eq!(dense_net.node(d_trunk).unwrap().used_channels, 32);

    // Adding a 9th consumer onto branch 0 exceeds branch's 8-channel cap -> 32 assigned, 1 unassigned.
    let branches = dense_net.neighbors(d_trunk).to_vec();
    let branch0 = branches.into_iter().find(|&id| id != ctrl).unwrap();
    let extra = add_device(&mut dense_net, 99, 0, 0, "ae2:interface");
    dense_net.connect(branch0, extra);
    let res_33 = solve_grid_channels(&mut dense_net, g_dense, ChannelMode::Default, true, &[], &mut scratch);
    assert_eq!(res_33.demanded_channels, 33);
    assert_eq!(res_33.assigned_channels, 32);
    assert_eq!(res_33.unassigned_nodes.len(), 1);

    // 3. Multi-face Max-Flow rerouting: 2 controller faces, 48 devices on a redundant dense ring!
    // Pass 1 pushes up to 32 via face_east and exhausts face_east; Pass 2 Dinic reroutes 16 via face_north.
    let mut multiface = GridGraph::new();
    let mc = add_controller(&mut multiface, 0, 0, 0);
    let east_head = add_cable(&mut multiface, 1, 0, 0, true, AEColor::Transparent);
    let east_mid = add_cable(&mut multiface, 2, 0, 0, true, AEColor::Transparent);
    let bridge_mid = add_cable(&mut multiface, 2, 1, 0, true, AEColor::Transparent);
    let north_mid = add_cable(&mut multiface, 0, 2, 0, true, AEColor::Transparent);
    let north_head = add_cable(&mut multiface, 0, 1, 0, true, AEColor::Transparent);

    multiface.connect(mc, east_head);
    multiface.connect(east_head, east_mid);
    multiface.connect(east_mid, bridge_mid);
    multiface.connect(bridge_mid, north_mid);
    multiface.connect(north_mid, north_head);
    multiface.connect(north_head, mc);

    // Attach 24 devices via 3 x 8-ch branches near east_mid and 24 via 3 x 8-ch branches near bridge_mid (48 total!).
    let east_branches: Vec<_> = (0..3)
        .map(|bi| {
            let b = add_cable(&mut multiface, 2, 0, 1 + bi, false, AEColor::Transparent);
            multiface.connect(east_mid, b);
            b
        })
        .collect();
    for i in 0..24 {
        let b = east_branches[(i / 8) as usize];
        let d = add_device(&mut multiface, 10 + i, 0, 1 + i / 8, "ae2:molecular_assembler");
        multiface.connect(b, d);
    }
    let bridge_branches: Vec<_> = (0..3)
        .map(|bi| {
            let b = add_cable(&mut multiface, 2, 2 + bi, 1, false, AEColor::Transparent);
            multiface.connect(bridge_mid, b);
            b
        })
        .collect();
    for i in 0..24 {
        let b = bridge_branches[(i / 8) as usize];
        let d = add_device(&mut multiface, 10 + i, 2 + i / 8, 2, "ae2:molecular_assembler");
        multiface.connect(b, d);
    }
    let g_mf = multiface.node(mc).unwrap().grid_id;
    let res_mf = solve_grid_channels(&mut multiface, g_mf, ChannelMode::Default, true, &[], &mut scratch);
    assert_eq!(res_mf.demanded_channels, 48);
    assert_eq!(res_mf.assigned_channels, 48);
    let used_east = multiface.node(east_head).unwrap().used_channels;
    let used_north = multiface.node(north_head).unwrap().used_channels;
    assert_eq!(used_east + used_north, 48);
    assert!(used_east <= 32 && used_north <= 32);

    // 4. P2P ME 32-ch tunnel & CANNOT_CARRY_COMPRESSED nesting rejection.
    let mut p2p_net = GridGraph::new();
    let pc = add_controller(&mut p2p_net, 0, 0, 0);
    let carrier = add_cable(&mut p2p_net, 1, 0, 0, true, AEColor::Transparent);
    let p1_in = p2p_net.add_node(
        DimensionId::overworld(),
        BlockPos::new(2, 0, 0),
        Some(Facing::East),
        GridNodeKind::P2pTunnel {
            frequency: 0xAA,
            is_input: true,
            tunnel_type: Identifier::unchecked("ae2:me_p2p_tunnel"),
        },
        GridFlags::DENSE_CAPACITY | GridFlags::CANNOT_CARRY_COMPRESSED,
        AEColor::Transparent,
        10,
    );
    let p1_out = p2p_net.add_node(
        DimensionId::overworld(),
        BlockPos::new(10, 0, 0),
        Some(Facing::West),
        GridNodeKind::P2pTunnel {
            frequency: 0xAA,
            is_input: false,
            tunnel_type: Identifier::unchecked("ae2:me_p2p_tunnel"),
        },
        GridFlags::DENSE_CAPACITY | GridFlags::CANNOT_CARRY_COMPRESSED,
        AEColor::Transparent,
        10,
    );
    let sub1 = add_cable(&mut p2p_net, 11, 0, 0, true, AEColor::Transparent);
    let p2_in = p2p_net.add_node(
        DimensionId::overworld(),
        BlockPos::new(12, 0, 0),
        Some(Facing::East),
        GridNodeKind::P2pTunnel {
            frequency: 0xBB,
            is_input: true,
            tunnel_type: Identifier::unchecked("ae2:me_p2p_tunnel"),
        },
        GridFlags::DENSE_CAPACITY | GridFlags::CANNOT_CARRY_COMPRESSED,
        AEColor::Transparent,
        10,
    );
    let p2_out = p2p_net.add_node(
        DimensionId::overworld(),
        BlockPos::new(20, 0, 0),
        Some(Facing::West),
        GridNodeKind::P2pTunnel {
            frequency: 0xBB,
            is_input: false,
            tunnel_type: Identifier::unchecked("ae2:me_p2p_tunnel"),
        },
        GridFlags::DENSE_CAPACITY | GridFlags::CANNOT_CARRY_COMPRESSED,
        AEColor::Transparent,
        10,
    );
    let sub2 = add_cable(&mut p2p_net, 21, 0, 0, true, AEColor::Transparent);

    // Connect into one grid_id via a CANNOT_CARRY anchor so 0 channels bypass P2P physically.
    let carrier_probe = add_device(&mut p2p_net, 99, 99, 99, "ae2:cable_anchor");
    p2p_net.connect(pc, carrier);
    p2p_net.connect(carrier, p1_in);
    p2p_net.connect(carrier, carrier_probe);
    p2p_net.connect(carrier_probe, p1_out);
    p2p_net.connect(p1_out, sub1);
    p2p_net.connect(sub1, p2_in);
    p2p_net.connect(carrier_probe, p2_out);
    p2p_net.connect(p2_out, sub2);

    let sub1_branches = [
        add_cable(&mut p2p_net, 11, 1, 0, false, AEColor::Transparent),
        add_cable(&mut p2p_net, 11, 2, 0, false, AEColor::Transparent),
    ];
    for &br in &sub1_branches {
        p2p_net.connect(sub1, br);
    }
    for k in 0..16 {
        let br = sub1_branches[(k / 8) as usize];
        let d = add_device(&mut p2p_net, 40 + k, 0, 0, "ae2:drive");
        p2p_net.connect(br, d);
    }
    let nested_dev = add_device(&mut p2p_net, 22, 0, 0, "ae2:drive");
    p2p_net.connect(sub2, nested_dev);

    let g_p2p = p2p_net.node(pc).unwrap().grid_id;
    let links = [
        P2pMeLink {
            input: p1_in,
            output: p1_out,
            carrier_online: true,
        },
        P2pMeLink {
            input: p2_in,
            output: p2_out,
            carrier_online: true,
        },
    ];
    let res_p2p = solve_grid_channels(&mut p2p_net, g_p2p, ChannelMode::Default, true, &links, &mut scratch);
    // 16 devices on sub1 route via P1; carrier_probe CANNOT_CARRY takes 1; nested_dev behind nested P2 CANNOT route!
    assert_eq!(res_p2p.assigned_channels, 17);
    assert!(!p2p_net.node(nested_dev).unwrap().assigned_channel);

    // Carrier offline -> P1 link disabled -> zero sub1 channels route.
    let offline_links = [
        P2pMeLink {
            input: p1_in,
            output: p1_out,
            carrier_online: false,
        },
    ];
    let res_p2p_off = solve_grid_channels(&mut p2p_net, g_p2p, ChannelMode::Default, true, &offline_links, &mut scratch);
    assert!(res_p2p_off.assigned_channels <= 1);
}

#[test]
fn energy_grid_conversions_cells_crg_vibration_and_brownout() {
    let cfg = PowerConfig::default();
    assert_eq!(fe_to_mae(200, &cfg), 100 * MAE_PER_AE);
    assert_eq!(mae_to_fe(100 * MAE_PER_AE, &cfg), 200);

    // 1 EU = 4 FE = 2 AE.
    assert_eq!(
        acl_energy_to_mae(
            Quantity::new(10),
            EnergyUnit::Eu {
                tier: EuVoltageTier::Lv
            },
            EuVoltageTier::Lv,
            &cfg
        )
        .unwrap(),
        20 * MAE_PER_AE
    );

    // Overvoltage explodes when EU packet exceeds acceptor tier.
    assert!(
        acl_energy_to_mae(
            Quantity::new(512),
            EnergyUnit::Eu {
                tier: EuVoltageTier::Hv
            },
            EuVoltageTier::Lv,
            &cfg
        )
        .is_err()
    );

    // Cells + Simulate vs Modulate conservation + Creative infinity.
    let mut std_cell = EnergyCellState::standard();
    assert_eq!(std_cell.capacity_mae(), 200_000 * MAE_PER_AE);
    assert_eq!(std_cell.fill_level(), 0);
    assert_eq!(std_cell.inject(50_000 * MAE_PER_AE, Actionable::Simulate), 0);
    assert_eq!(std_cell.stored_mae, 0);
    assert_eq!(std_cell.inject(50_000 * MAE_PER_AE, Actionable::Modulate), 0);
    assert_eq!(std_cell.fill_level(), 1);
    assert_eq!(
        std_cell.extract(100_000 * MAE_PER_AE, Actionable::Simulate),
        50_000 * MAE_PER_AE
    );
    assert_eq!(std_cell.stored_mae, 50_000 * MAE_PER_AE);

    let dense_cell = EnergyCellState::dense();
    assert_eq!(dense_cell.capacity_mae(), 1_600_000 * MAE_PER_AE);

    let mut creative = EnergyCellState::creative();
    assert_eq!(creative.fill_level(), 4);
    assert_eq!(creative.extract(999_999, Actionable::Modulate), 999_999);

    // CRG anti-stacking, Vibration Chamber VirtualScale, Acceptor, Brownout -> Recovery.
    let mut egrid = EnergyGrid::new();
    egrid
        .resonance_generators
        .insert(GridNodeId(1), CrystalResonanceGeneratorState::default());
    egrid
        .resonance_generators
        .insert(GridNodeId(2), CrystalResonanceGeneratorState::default());

    let rep1 = egrid.tick_power_group(5_000, &cfg);
    assert_eq!(rep1.active_resonance_generators, 1);
    assert_eq!(rep1.suppressed_resonance_generators, 1);
    assert_eq!(
        rep1.generated_mae,
        CrystalResonanceGeneratorState::OUTPUT_MAE_PER_TICK
    );
    assert!(rep1.powered);
    assert!(rep1.power_state_changed);

    // Brownout when drain > stored + gen.
    let rep_brown = egrid.tick_power_group(1_000_000, &cfg);
    assert!(!rep_brown.powered);
    assert!(rep_brown.power_state_changed);

    // Recover via Acceptor injecting FE.
    let mut acc = EnergyAcceptorState::new(EuVoltageTier::Hv);
    let accepted = acc
        .accept_external(Quantity::new(2_000), EnergyUnit::Fe, &cfg, Actionable::Modulate)
        .unwrap();
    assert_eq!(accepted, 1_000 * MAE_PER_AE);
    egrid.acceptors.insert(GridNodeId(3), acc);
    let rep_rec = egrid.tick_power_group(5_000, &cfg);
    assert!(rep_rec.powered);
    assert!(rep_rec.power_state_changed);

    // Vibration Chamber obeys VirtualScale; EnergyGrid stays strictly Immune.
    let mut vc = VibrationChamberState::default();
    assert!(vc.insert_fuel(400));
    let mut disp = TickGuardDispatcher::new(256);
    assert_eq!(disp.dispatch(&mut vc, 200), 1);
    assert_eq!(vc.fuel_burn_remaining, 200);
    assert!(vc.internal_buffer_mae > 0);
    assert_eq!(disp.dispatch(&mut egrid, 256), 0);
    assert_eq!(disp.immune_blocks, 1);
}

#[test]
fn sleep_scheduler_parking_alerts_modulation_and_tick_guard() {
    let mut q = SleepableTickQueue::new();
    let n1 = GridNodeId(1);
    let n2 = GridNodeId(2);
    let n3 = GridNodeId(3);

    q.register(
        n1,
        TickingRequest::new(2, 40, false, TickPolicy::StepBounded { max_steps_per_tick: 4 }),
        0,
    );
    q.register(
        n2,
        TickingRequest::new(1, 20, true, TickPolicy::Immune),
        0,
    );
    q.register(
        n3,
        TickingRequest::new(4, 32, false, TickPolicy::VirtualScale { max_scale: 16 }),
        0,
    );

    assert_eq!(q.active_scheduled_count(), 2);
    assert!(q.is_sleeping(n2));

    // Step to tick 2: n1 runs -> Idle doubles interval 2 -> 4; then Sleep removes from heap.
    let s2 = q.tick_due_with(2, |node, _| {
        assert_eq!(node, n1);
        TickRateModulation::Idle
    });
    assert_eq!(s2.due_count, 1);
    assert_eq!(q.current_interval(n1), Some(4));

    let s4 = q.tick_due_with(4, |node, _| {
        assert_eq!(node, n3);
        TickRateModulation::Slower
    });
    assert_eq!(s4.due_count, 1);
    assert_eq!(q.current_interval(n3), Some(6));

    let s6 = q.tick_due_with(6, |node, _| {
        assert_eq!(node, n1);
        TickRateModulation::Sleep
    });
    assert_eq!(s6.due_count, 1);
    assert_eq!(s6.slept_count, 1);
    assert!(q.is_sleeping(n1));
    assert_eq!(q.active_scheduled_count(), 1);

    // Alert wakes n2 for tick 7 at min_ticks = 1.
    assert!(q.alert_device(n2, 6));
    assert!(!q.is_sleeping(n2));
    assert_eq!(q.active_scheduled_count(), 2);

    let s7 = q.tick_due_with(7, |node, _| {
        assert_eq!(node, n2);
        TickRateModulation::Urgent
    });
    assert_eq!(s7.due_count, 1);
    assert_eq!(q.current_interval(n2), Some(1));

    // Faster halves interval toward min_ticks, StepBounded capped by TickGuardDispatcher.
    let mut disp = TickGuardDispatcher::new(256);
    let mut machine = BoundedBusMachine { steps: 0 };
    assert_eq!(q.dispatch_accelerated(&mut disp, &mut machine, 64), 4);
    assert_eq!(machine.steps, 4);
}
