//! Upstream TestPlots #1–#6: `ChannelTests.java` & `SubnetPlots.java`.

use std::collections::BTreeMap;

use ae2_e2e::mk_ae2_domain as domain;
use domain::acl::engine::{BlockPos, DimensionId, Identifier};
use domain::cable_bus::{CableBusState, CablePartKind, CableType, CoreCableState};
use domain::channels::{
    ChannelScratch, ControllerConflictReason, ControllerState, solve_grid_channels,
    validate_controllers,
};
use domain::contracts::{AEColor, ChannelMode, Facing};
use domain::grid_graph::{GridEdgeKind, GridEvent, GridFlags, GridGraph, GridNodeId, GridNodeKind};

fn cable(g: &mut GridGraph, x: i32, y: i32, z: i32, dense: bool, color: AEColor) -> GridNodeId {
    let flags = if dense {
        GridFlags::DENSE_CAPACITY | GridFlags::PREFERRED
    } else {
        GridFlags::NONE
    };
    g.add_node(
        DimensionId::overworld(),
        BlockPos::new(x, y, z),
        None,
        GridNodeKind::Cable { dense, smart: true },
        flags,
        color,
        10,
    )
}

fn ctrl(g: &mut GridGraph, x: i32, y: i32, z: i32) -> GridNodeId {
    g.add_node(
        DimensionId::overworld(),
        BlockPos::new(x, y, z),
        None,
        GridNodeKind::Controller,
        GridFlags::NONE,
        AEColor::Transparent,
        6_000,
    )
}

fn device(g: &mut GridGraph, x: i32, y: i32, z: i32, id: &str) -> GridNodeId {
    g.add_node(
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
fn plot01_adhoc_8ch_cap_and_plot03_four_channel_modes() {
    let mut g = GridGraph::new();
    let trunk = cable(&mut g, 0, 64, 0, false, AEColor::Transparent);
    let mut devs = Vec::new();
    for i in 1..=9 {
        let d = device(&mut g, i, 64, 0, "ae2:drive");
        assert!(g.connect(trunk, d));
        devs.push(d);
    }
    let gid = g.node(trunk).unwrap().grid_id;
    let mut scratch = ChannelScratch::new();

    // Default ad-hoc fails cleanly at 9 devices.
    let def_9 = solve_grid_channels(&mut g, gid, ChannelMode::Default, true, &[], &mut scratch);
    assert!(def_9.ad_hoc_overloaded);
    assert_eq!(def_9.assigned_channels, 0);

    // X2 / X4 / Infinite allow ad-hoc 9+ devices cleanly.
    let x2 = solve_grid_channels(&mut g, gid, ChannelMode::X2, true, &[], &mut scratch);
    assert!(!x2.ad_hoc_overloaded);
    assert_eq!(x2.assigned_channels, 9);

    let x4 = solve_grid_channels(&mut g, gid, ChannelMode::X4, true, &[], &mut scratch);
    assert_eq!(x4.assigned_channels, 9);

    let inf = solve_grid_channels(&mut g, gid, ChannelMode::Infinite, true, &[], &mut scratch);
    assert_eq!(inf.assigned_channels, 9);

    // Trim to 8 devices -> Default succeeds.
    g.remove_node(devs[8]);
    let def_8 = solve_grid_channels(&mut g, gid, ChannelMode::Default, true, &[], &mut scratch);
    assert!(!def_8.ad_hoc_overloaded);
    assert_eq!(def_8.assigned_channels, 8);
}

#[test]
fn plot02_multicontroller_32ch_dense_branching_and_rules() {
    let mut g = GridGraph::new();
    let c = ctrl(&mut g, 0, 64, 0);
    let dense = cable(&mut g, 1, 64, 0, true, AEColor::Transparent);
    assert!(g.connect(c, dense));
    for b in 0..4 {
        let branch = cable(&mut g, 2, 64 + b, 0, false, AEColor::Transparent);
        assert!(g.connect(dense, branch));
        for d in 0..8 {
            let dev = device(&mut g, 3 + d, 64 + b, 0, "ae2:molecular_assembler");
            assert!(g.connect(branch, dev));
        }
    }
    let gid = g.node(c).unwrap().grid_id;
    let mut scratch = ChannelScratch::new();
    let res = solve_grid_channels(&mut g, gid, ChannelMode::Default, true, &[], &mut scratch);
    assert_eq!(res.assigned_channels, 32);
    assert_eq!(g.node(dense).unwrap().used_channels, 32);

    // Hollow 7x7x7 Controller frame is Valid; 3x3 slab triggers CrossAxisIntersection.
    let mut hollow = GridGraph::new();
    let mut map = BTreeMap::new();
    for x in 0..7 {
        for y in 0..7 {
            for z in 0..7 {
                let edges =
                    (x == 0 || x == 6) as u8 + (y == 0 || y == 6) as u8 + (z == 0 || z == 6) as u8;
                if edges >= 2 {
                    map.insert(BlockPos::new(x, y, z), ctrl(&mut hollow, x, y, z));
                }
            }
        }
    }
    for (&p, &id) in &map {
        for f in Facing::ALL {
            if let Some(&nb) = map.get(&f.offset_pos(p)) {
                hollow.connect(id, nb);
            }
        }
    }
    let hgid = hollow.node(*map.values().next().unwrap()).unwrap().grid_id;
    assert!(matches!(validate_controllers(&hollow, hgid), ControllerState::Valid { .. }));

    let mut slab = GridGraph::new();
    let mut nodes = [[GridNodeId(0); 3]; 3];
    for x in 0..3 {
        for z in 0..3 {
            nodes[x][z] = ctrl(&mut slab, x as i32, 64, z as i32);
        }
    }
    for x in 0..3 {
        for z in 0..3 {
            if x + 1 < 3 {
                slab.connect(nodes[x][z], nodes[x + 1][z]);
            }
            if z + 1 < 3 {
                slab.connect(nodes[x][z], nodes[x][z + 1]);
            }
        }
    }
    assert_eq!(
        validate_controllers(&slab, slab.node(nodes[1][1]).unwrap().grid_id),
        ControllerState::Conflict(ControllerConflictReason::CrossAxisIntersection)
    );
}

#[test]
fn plot04_to_06_subnet_quartz_fiber_toggle_bus_and_cable_colors() {
    // 1. Cable colors & Quartz Fiber power-only subnet isolation
    let mut bus_cyan = CableBusState::new();
    bus_cyan
        .set_core_cable(CoreCableState::new(CableType::Smart, AEColor::Cyan))
        .unwrap();
    let mut bus_lime = CableBusState::new();
    bus_lime
        .set_core_cable(CoreCableState::new(CableType::Covered, AEColor::Lime))
        .unwrap();
    let mut bus_fluix = CableBusState::new();
    bus_fluix
        .set_core_cable(CoreCableState::new(CableType::Glass, AEColor::Transparent))
        .unwrap();

    assert_eq!(bus_cyan.connection_to_neighbor(Facing::East, &bus_lime), None);
    assert_eq!(
        bus_cyan.connection_to_neighbor(Facing::East, &bus_fluix),
        Some(GridEdgeKind::Full)
    );
    bus_cyan
        .attach_part(Facing::East, CablePartKind::QuartzFiber)
        .unwrap();
    assert_eq!(
        bus_cyan.connection_to_neighbor(Facing::East, &bus_lime),
        Some(GridEdgeKind::PowerOnly)
    );
    bus_cyan.remove_part(Facing::East);
    bus_cyan
        .attach_part(Facing::East, CablePartKind::CableAnchor)
        .unwrap();
    assert_eq!(bus_cyan.connection_to_neighbor(Facing::East, &bus_fluix), None);

    // 2. Toggle Bus & Tarjan local split / merge on GridGraph
    let mut g = GridGraph::new();
    let a = cable(&mut g, 0, 64, 0, false, AEColor::Transparent);
    let b = cable(&mut g, 1, 64, 0, false, AEColor::Transparent);
    let c = cable(&mut g, 2, 64, 0, false, AEColor::Transparent);
    let tail = cable(&mut g, 3, 64, 0, false, AEColor::Transparent);
    g.connect(a, b);
    g.connect(b, c);
    g.connect(c, a); // cycle a-b-c
    g.connect(c, tail); // bridge c-tail
    let gid_main = g.node(a).unwrap().grid_id;
    g.recompute_bridges(gid_main);
    g.drain_events();

    // Cutting cycle edge a-b keeps single grid
    assert!(g.disconnect(a, b));
    assert!(!g.drain_events().iter().any(|e| matches!(e, GridEvent::GridSplit { .. })));

    // Cutting bridge c-tail splits only `tail` into new grid
    assert!(g.disconnect(c, tail));
    let gid_tail = g.node(tail).unwrap().grid_id;
    assert_ne!(gid_tail, gid_main);
    assert_eq!(g.node(c).unwrap().grid_id, gid_main);

    // Quartz Fiber node connects power across separated subnetworks without merging channels
    let fiber = g.add_node(
        DimensionId::overworld(),
        BlockPos::new(2, 64, 1),
        None,
        GridNodeKind::QuartzFiber,
        GridFlags::NONE,
        AEColor::Transparent,
        0,
    );
    assert!(g.connect_power_only(c, fiber));
    assert!(g.connect_power_only(fiber, tail));
    let group = g.power_connected_grids(gid_main);
    assert!(group.contains(&gid_main) && group.contains(&gid_tail));
}
