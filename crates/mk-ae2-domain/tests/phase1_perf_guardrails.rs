use std::time::Instant;

use mk_ae2_domain::acl::engine::{BlockPos, DimensionId, Identifier};
use mk_ae2_domain::acl::tick_guard::TickPolicy;
use mk_ae2_domain::channels::{ChannelScratch, P2pMeLink, solve_grid_channels};
use mk_ae2_domain::contracts::{AEColor, ChannelMode, Facing};
use mk_ae2_domain::grid_graph::{GridFlags, GridGraph, GridNodeId, GridNodeKind};
use mk_ae2_domain::sleep_scheduler::{SleepableTickQueue, TickRateModulation, TickingRequest};

fn build_1000_node_me_grid() -> (GridGraph, mk_ae2_domain::grid_graph::GridId, Vec<P2pMeLink>) {
    let mut graph = GridGraph::new();

    // 4-block ME Controller spine (nodes 0..4) -> 16+ exposed controller faces
    let mut ctrls = Vec::new();
    for x in 0..4 {
        let c = graph.add_node(
            DimensionId::overworld(),
            BlockPos::new(x, 64, 0),
            None,
            GridNodeKind::Controller,
            GridFlags::NONE,
            AEColor::Transparent,
            6_000,
        );
        if let Some(&prev) = ctrls.last() {
            graph.connect(prev, c);
        }
        ctrls.push(c);
    }

    // 16 dense trunks branching out (4 per controller, orthogonal North/South/Up/Down).
    // 4 controllers + 16*12 dense hops (192) + P2P subnet + 60 smart branches (cables + <=7 devs each)
    // = 1,000 nodes total, <= 28 ch per 32-ch dense trunk and <= 7 ch per 8-ch smart branch.
    let mut total_nodes = 4usize;
    let trunk_dirs = [
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];

    let mut dense_taps = Vec::new();
    for (ci, &ctrl) in ctrls.iter().enumerate() {
        for (di, &(dx, dy, dz)) in trunk_dirs.iter().enumerate() {
            let mut prev = ctrl;
            for step in 1..=12 {
                let d = graph.add_node(
                    DimensionId::overworld(),
                    BlockPos::new(ci as i32, 64 + dy * step + (di as i32) * 100, dz * step + dx),
                    None,
                    GridNodeKind::Cable {
                        dense: true,
                        smart: true,
                    },
                    GridFlags::DENSE_CAPACITY | GridFlags::PREFERRED,
                    AEColor::Transparent,
                    10,
                );
                graph.connect(prev, d);
                prev = d;
                total_nodes += 1;
                if step % 3 == 0 {
                    dense_taps.push((ci, di, step, d));
                }
            }
        }
    }

    // Add 1 P2P ME link (input at tap 0, output wired to a dedicated 16-device subnet connected via carrier).
    let p_in = graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(500, 64, 0),
        Some(Facing::East),
        GridNodeKind::P2pTunnel {
            frequency: 1,
            is_input: true,
            tunnel_type: Identifier::unchecked("ae2:me_p2p_tunnel"),
        },
        GridFlags::DENSE_CAPACITY | GridFlags::CANNOT_CARRY_COMPRESSED,
        AEColor::Transparent,
        10,
    );
    graph.connect(dense_taps[0].3, p_in);
    let p_out = graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(600, 64, 0),
        Some(Facing::West),
        GridNodeKind::P2pTunnel {
            frequency: 1,
            is_input: false,
            tunnel_type: Identifier::unchecked("ae2:me_p2p_tunnel"),
        },
        GridFlags::DENSE_CAPACITY | GridFlags::CANNOT_CARRY_COMPRESSED,
        AEColor::Transparent,
        10,
    );
    let p2p_anchor = graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(550, 64, 0),
        None,
        GridNodeKind::Machine {
            block_id: Identifier::unchecked("ae2:interface"),
        },
        GridFlags::REQUIRE_CHANNEL | GridFlags::CANNOT_CARRY,
        AEColor::Transparent,
        10,
    );
    graph.connect(dense_taps[1].3, p2p_anchor);
    graph.connect(p2p_anchor, p_out);
    total_nodes += 3;

    let mut links = vec![P2pMeLink {
        input: p_in,
        output: p_out,
        carrier_online: true,
    }];

    // Reserve capacity on trunk 0 via p_out subnet (1 p_bus + up to 24 consumers/cables).
    let p_bus = graph.add_node(
        DimensionId::overworld(),
        BlockPos::new(601, 64, 0),
        None,
        GridNodeKind::Cable {
            dense: true,
            smart: true,
        },
        GridFlags::DENSE_CAPACITY,
        AEColor::Transparent,
        10,
    );
    graph.connect(p_out, p_bus);
    total_nodes += 1;

    // Skip all 4 taps on trunk 0 (dense_taps[0..4]) so trunk 0 only carries p2p_anchor(1) + P2P devices (<= 24).
    // Attach smart cable chains + 7 devices onto each of the remaining 60 taps (15 trunks * 4 taps * 13 = 780 nodes).
    let mut seq = 0i32;
    for &(ci, di, step, tap) in &dense_taps[4..] {
        if total_nodes >= 995 {
            break;
        }
        let mut prev_cable = tap;
        let mut chain_cables = Vec::new();
        for hop in 0..6 {
            if total_nodes >= 1_000 {
                break;
            }
            let c = graph.add_node(
                DimensionId::overworld(),
                BlockPos::new(200 + seq, ci as i32 * 10 + hop, di as i32 * 20 + step),
                None,
                GridNodeKind::Cable {
                    dense: false,
                    smart: true,
                },
                GridFlags::NONE,
                AEColor::Transparent,
                10,
            );
            graph.connect(prev_cable, c);
            prev_cable = c;
            chain_cables.push(c);
            total_nodes += 1;
        }
        for k in 0..7 {
            if total_nodes >= 1_000 || chain_cables.is_empty() {
                break;
            }
            let attach = chain_cables[k as usize % chain_cables.len()];
            let dev = graph.add_node(
                DimensionId::overworld(),
                BlockPos::new(2000 + seq * 10 + k, ci as i32, di as i32),
                None,
                GridNodeKind::Machine {
                    block_id: Identifier::unchecked("ae2:molecular_assembler"),
                },
                GridFlags::REQUIRE_CHANNEL | GridFlags::CANNOT_CARRY,
                AEColor::Transparent,
                1_000,
            );
            graph.connect(attach, dev);
            total_nodes += 1;
        }
        seq += 1;
    }

    // Top up remaining <= 20 nodes onto p_bus behind the P2P ME link (well under 32 ch).
    while total_nodes < 1_000 {
        let dev = graph.add_node(
            DimensionId::overworld(),
            BlockPos::new(9000 + total_nodes as i32, 64, 0),
            None,
            GridNodeKind::Machine {
                block_id: Identifier::unchecked("ae2:import_bus"),
            },
            GridFlags::REQUIRE_CHANNEL | GridFlags::CANNOT_CARRY,
            AEColor::Transparent,
            1_000,
        );
        graph.connect(p_bus, dev);
        total_nodes += 1;
    }

    if links[0].output == GridNodeId(u32::MAX) {
        links.clear();
    }

    let gid = graph.node(ctrls[0]).unwrap().grid_id;
    assert_eq!(graph.grid_members(gid).len(), 1_000);
    (graph, gid, links)
}

#[test]
fn bench_1000_node_channel_solve_budget() {
    let (mut graph, gid, links) = build_1000_node_me_grid();
    let mut scratch = ChannelScratch::new();

    // Warmup allocation in scratch.
    let warm = solve_grid_channels(
        &mut graph,
        gid,
        ChannelMode::Default,
        true,
        &links,
        &mut scratch,
    );
    assert_eq!(warm.assigned_channels, warm.demanded_channels);

    let iters = 1_000usize;
    let start = Instant::now();
    for _ in 0..iters {
        let res = solve_grid_channels(
            &mut graph,
            gid,
            ChannelMode::Default,
            true,
            &links,
            &mut scratch,
        );
        assert_eq!(res.assigned_channels, res.demanded_channels);
    }
    let elapsed_us = start.elapsed().as_secs_f64() * 1_000_000.0;
    let mean_us = elapsed_us / iters as f64;
    println!(
        "[Phase1 Benchmark] 1,000-node ME Grid channel solve: {mean_us:.2} us/solve ({} channels)",
        warm.assigned_channels
    );

    #[cfg(not(debug_assertions))]
    assert!(
        mean_us < 50.0,
        "release guardrail failed: 1,000-node channel solve took {mean_us:.2} us (budget < 50.0 us)"
    );
}

#[test]
fn bench_1000_active_machines_sleep_scheduler_budget() {
    let mut queue = SleepableTickQueue::new();
    let total_devices = 1_000u32;
    for i in 0..total_devices {
        let min_t = (i % 5) + 1;
        let max_t = min_t * 10;
        let policy = match i % 3 {
            0 => TickPolicy::VirtualScale { max_scale: 256 },
            1 => TickPolicy::StepBounded {
                max_steps_per_tick: 4,
            },
            _ => TickPolicy::Immune,
        };
        queue.register(
            GridNodeId(i),
            TickingRequest::new(min_t, max_t, false, policy),
            0,
        );
    }

    let ticks = 2_000u64;
    let mut processed_total = 0usize;
    let start = Instant::now();
    for t in 1..=ticks {
        let stats = queue.tick_due_with(t, |node, _| match (node.0 as u64 + t) % 6 {
            0 => TickRateModulation::Urgent,
            1 => TickRateModulation::Faster,
            2 => TickRateModulation::Slower,
            3 => TickRateModulation::Idle,
            4 => TickRateModulation::Same,
            _ => TickRateModulation::Sleep,
        });
        processed_total += stats.due_count;

        // Wake periodically so queue sustains active churning across 1,000 devices.
        let wake_id = GridNodeId((t as u32 * 7) % total_devices);
        queue.alert_device(wake_id, t);
    }
    let elapsed_us = start.elapsed().as_secs_f64() * 1_000_000.0;
    let mean_us_per_tick = elapsed_us / ticks as f64;
    println!(
        "[Phase1 Benchmark] 1,000 active devices SleepableTickQueue: {mean_us_per_tick:.2} us/tick ({processed_total} dispatches)"
    );

    #[cfg(not(debug_assertions))]
    assert!(
        mean_us_per_tick < 400.0,
        "release guardrail failed: 1,000-device scheduler took {mean_us_per_tick:.2} us/tick (budget < 400.0 us)"
    );
}
