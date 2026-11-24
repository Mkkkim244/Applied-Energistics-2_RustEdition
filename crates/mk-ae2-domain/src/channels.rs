//! 4-mode ME channel router, Controller multiblock validator, and Dinic max-flow fallback
//! (`channels.rs`).
//!
//! Pass 1 executes a dense-first multi-source shortest-path tree allocation in `O(V + E)` using
//! reusable [`ChannelScratch`] buffers. Only if any consumer cannot be routed along the Pass 1
//! tree does Pass 2 build a compact vertex-split residual graph and run Dinic augmenting paths
//! across controller faces and redundant loops.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, VecDeque};

use super::acl::engine::BlockPos;
use super::contracts::ChannelMode;
use super::grid_graph::{GridFlags, GridGraph, GridId, GridNodeId};

/// Reasons why an ME Controller cluster is invalid / overheated (drops channels to zero).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerConflictReason {
    MultipleDisconnectedClusters,
    Exceeds7x7x7Bounds,
    CrossAxisIntersection,
}

/// Axis-aligned bounding box of a valid ME Controller multiblock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ControllerBounds {
    pub min: BlockPos,
    pub max: BlockPos,
}

/// Multiblock validation state for a grid's Controller blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerState {
    NoController,
    Valid {
        controller_count: u32,
        bounds: ControllerBounds,
    },
    Conflict(ControllerConflictReason),
}

/// Virtual compressed channel link carried between an ME P2P input and output tunnel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct P2pMeLink {
    pub input: GridNodeId,
    pub output: GridNodeId,
    pub carrier_online: bool,
}

/// Complete channel-routing outcome for a single [`GridId`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSolveResult {
    pub grid_id: GridId,
    pub controller_state: ControllerState,
    pub mode: ChannelMode,
    pub ad_hoc_overloaded: bool,
    pub demanded_channels: u32,
    pub assigned_channels: u32,
    pub unassigned_nodes: Vec<GridNodeId>,
    pub used_channels_by_node: Vec<(GridNodeId, u32)>,
}

#[derive(Clone, Copy, Debug)]
struct ResEdge {
    to: u32,
    rev: u32,
    cap: u32,
}

/// Reusable scratch buffers minimizing heap allocations during repeated solves.
#[derive(Debug, Default, Clone)]
pub struct ChannelScratch {
    node_to_local: Vec<u32>,
    local_to_node: Vec<GridNodeId>,
    cap: Vec<u32>,
    used: Vec<u32>,
    is_ctrl: Vec<u8>,
    req_ch: Vec<u8>,
    cannot_carry: Vec<u8>,
    dense_pref: Vec<u8>,
    cannot_carry_compressed: Vec<u8>,
    // CSR physical + active P2P adjacency
    edge_count_tmp: Vec<u32>,
    head: Vec<u32>,
    adj_to: Vec<u32>,
    adj_is_p2p: Vec<u8>,
    // Pass 1 weighted BFS & greedy consumer trace
    dist_cost: Vec<u32>,
    parent: Vec<u32>,
    parent_via_p2p: Vec<u8>,
    crossed_compressed: Vec<u8>,
    exit_face: Vec<u32>,
    face_used: Vec<u32>,
    face_ctrl: Vec<u32>,
    face_first: Vec<u32>,
    consumers: Vec<(u32, u32)>,
    assigned: Vec<u8>,
    buckets: [Vec<u32>; 8],
    // Pass 2 vertex-split Dinic residual network
    dinic_adj: Vec<Vec<ResEdge>>,
    dinic_level: Vec<i32>,
    dinic_it: Vec<usize>,
    dinic_queue: VecDeque<u32>,
    enter_edge_idx: Vec<(u32, usize)>,
    exit_edge_idx: Vec<(u32, usize)>,
    sink_edge_idx: Vec<(u32, usize)>,
    tree_res_edge: Vec<(u32, usize)>,
    face_res_edge: Vec<(u32, usize)>,
    pass1_assigned_locals: Vec<u32>,
    path_trace: Vec<u32>,
}

impl ChannelScratch {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Validates all ME Controller blocks on `grid_id` against AE2's 7×7×7 bounds, single-cluster
/// connectivity, and cross-axis neighbor intersection rules.
pub fn validate_controllers(graph: &GridGraph, grid_id: GridId) -> ControllerState {
    let ctrls = graph.grid_controllers(grid_id);
    if ctrls.is_empty() {
        return ControllerState::NoController;
    }

    let mut positions = Vec::with_capacity(ctrls.len());
    let mut dim_opt = None;
    for &cid in ctrls {
        let Some(node) = graph.node(cid) else {
            continue;
        };
        if let Some(ref expected_dim) = dim_opt {
            if &node.dim != expected_dim {
                return ControllerState::Conflict(
                    ControllerConflictReason::MultipleDisconnectedClusters,
                );
            }
        } else {
            dim_opt = Some(node.dim.clone());
        }
        positions.push(node.pos);
    }

    if positions.is_empty() {
        return ControllerState::NoController;
    }

    let pos_set: BTreeSet<BlockPos> = positions.iter().copied().collect();
    let mut visited: BTreeSet<BlockPos> = BTreeSet::new();
    let mut queue = VecDeque::new();
    let start = positions[0];
    visited.insert(start);
    queue.push_back(start);

    const DIRS: [(i32, i32, i32); 6] = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];

    while let Some(p) = queue.pop_front() {
        for (dx, dy, dz) in DIRS {
            let np = p.offset(dx, dy, dz);
            if pos_set.contains(&np) && visited.insert(np) {
                queue.push_back(np);
            }
        }
    }

    if visited.len() != pos_set.len() {
        return ControllerState::Conflict(
            ControllerConflictReason::MultipleDisconnectedClusters,
        );
    }

    let mut min = start;
    let mut max = start;
    for &p in &pos_set {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        min.z = min.z.min(p.z);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
        max.z = max.z.max(p.z);
    }

    if (max.x - min.x + 1) > 7 || (max.y - min.y + 1) > 7 || (max.z - min.z + 1) > 7 {
        return ControllerState::Conflict(ControllerConflictReason::Exceeds7x7x7Bounds);
    }

    for &p in &pos_set {
        let x_both =
            pos_set.contains(&p.offset(1, 0, 0)) && pos_set.contains(&p.offset(-1, 0, 0));
        let y_both =
            pos_set.contains(&p.offset(0, 1, 0)) && pos_set.contains(&p.offset(0, -1, 0));
        let z_both =
            pos_set.contains(&p.offset(0, 0, 1)) && pos_set.contains(&p.offset(0, 0, -1));
        if (x_both as u8 + y_both as u8 + z_both as u8) >= 2 {
            return ControllerState::Conflict(ControllerConflictReason::CrossAxisIntersection);
        }
    }

    ControllerState::Valid {
        controller_count: pos_set.len() as u32,
        bounds: ControllerBounds { min, max },
    }
}

/// Solves channel allocation for `grid_id` under `mode`, updates nodes inside `graph`, and returns
/// a complete [`ChannelSolveResult`].
pub fn solve_grid_channels(
    graph: &mut GridGraph,
    grid_id: GridId,
    mode: ChannelMode,
    powered: bool,
    p2p_links: &[P2pMeLink],
    scratch: &mut ChannelScratch,
) -> ChannelSolveResult {
    let members_len = graph.grid_members(grid_id).len();
    if members_len == 0 {
        graph.clear_dirty_channels(grid_id);
        return ChannelSolveResult {
            grid_id,
            controller_state: ControllerState::NoController,
            mode,
            ad_hoc_overloaded: false,
            demanded_channels: 0,
            assigned_channels: 0,
            unassigned_nodes: Vec::new(),
            used_channels_by_node: Vec::new(),
        };
    }

    let controller_state = validate_controllers(graph, grid_id);

    // Prepare local indexing in O(grid_size).
    let needed_cap = graph.node_capacity();
    if scratch.node_to_local.len() < needed_cap {
        scratch.node_to_local.resize(needed_cap, u32::MAX);
    }

    scratch.local_to_node.clear();
    scratch.cap.clear();
    scratch.used.clear();
    scratch.is_ctrl.clear();
    scratch.req_ch.clear();
    scratch.cannot_carry.clear();
    scratch.dense_pref.clear();
    scratch.cannot_carry_compressed.clear();

    let norm_limit = mode.cable_limit().unwrap_or(u32::MAX);
    let dense_limit = mode.dense_cable_limit().unwrap_or(u32::MAX);

    {
        let members = graph.grid_members(grid_id);
        for &nid in members {
            let Some(node) = graph.node(nid) else {
                continue;
            };
            let local = scratch.local_to_node.len() as u32;
            scratch.node_to_local[nid.0 as usize] = local;
            scratch.local_to_node.push(nid);

            let is_ctrl = node.kind.is_controller();
            let req = node.flags.contains(GridFlags::REQUIRE_CHANNEL);
            let no_carry = node.flags.contains(GridFlags::CANNOT_CARRY);
            let is_dense = node.flags.contains(GridFlags::DENSE_CAPACITY)
                || matches!(node.kind, super::grid_graph::GridNodeKind::Cable { dense: true, .. });
            let pref = is_dense || node.flags.contains(GridFlags::PREFERRED);
            let no_comp = node.flags.contains(GridFlags::CANNOT_CARRY_COMPRESSED);

            let node_cap = if is_ctrl {
                u32::MAX
            } else if is_dense {
                dense_limit
            } else if no_carry {
                u32::from(req)
            } else {
                norm_limit
            };

            scratch.cap.push(node_cap);
            scratch.used.push(0);
            scratch.is_ctrl.push(u8::from(is_ctrl));
            scratch.req_ch.push(u8::from(req));
            scratch.cannot_carry.push(u8::from(no_carry));
            scratch.dense_pref.push(u8::from(pref));
            scratch.cannot_carry_compressed.push(u8::from(no_comp));
        }
    }

    let n = scratch.local_to_node.len();
    let mut demanded_channels = 0u32;
    for &r in &scratch.req_ch {
        demanded_channels += r as u32;
    }

    scratch.assigned.clear();
    scratch.assigned.resize(n, 0);

    let mut ad_hoc_overloaded = false;
    let mut assigned_channels = 0u32;

    if !powered || matches!(controller_state, ControllerState::Conflict(_)) {
        // Everything channel-dependent stays offline; non-controller power failure deactivates all.
    } else if mode == ChannelMode::Infinite {
        for i in 0..n {
            if scratch.req_ch[i] != 0 {
                scratch.assigned[i] = 1;
            }
            if scratch.is_ctrl[i] == 0 && scratch.cannot_carry[i] == 0 {
                scratch.used[i] = demanded_channels;
            } else if scratch.req_ch[i] != 0 {
                scratch.used[i] = 1;
            }
        }
        assigned_channels = demanded_channels;
    } else {
        match controller_state {
            ControllerState::NoController => {
                let limit = mode.ad_hoc_limit().expect("finite mode checked above");
                let has_bottleneck = scratch.cannot_carry.iter().any(|&c| c != 0);
                if demanded_channels <= 1 || !has_bottleneck {
                    for i in 0..n {
                        if scratch.is_ctrl[i] == 0 && scratch.cannot_carry[i] == 0 {
                            scratch.cap[i] = scratch.cap[i].min(limit);
                        }
                    }
                    if demanded_channels <= limit {
                        for i in 0..n {
                            if scratch.req_ch[i] != 0 {
                                scratch.assigned[i] = 1;
                            }
                            if scratch.cannot_carry[i] == 0 {
                                scratch.used[i] = demanded_channels;
                            } else if scratch.req_ch[i] != 0 {
                                scratch.used[i] = 1;
                            }
                        }
                        assigned_channels = demanded_channels;
                    } else {
                        ad_hoc_overloaded = true;
                    }
                } else {
                    // Group channel-carrying nodes into connected carrier components separated by `CANNOT_CARRY` barriers.
                    let mut comp = vec![u32::MAX; n];
                    let mut comp_counts: Vec<(u32, u32, u32)> = Vec::new();
                    let mut queue = VecDeque::new();
                    for start in 0..n {
                        if scratch.cannot_carry[start] != 0 || comp[start] != u32::MAX {
                            continue;
                        }
                        let cid = comp_counts.len() as u32;
                        comp[start] = cid;
                        queue.clear();
                        queue.push_back(start);
                        let mut members = 0u32;
                        let mut direct_consumers = 0u32;
                        while let Some(u) = queue.pop_front() {
                            members += 1;
                            if scratch.req_ch[u] != 0 {
                                direct_consumers += 1;
                            }
                            let nid = scratch.local_to_node[u];
                            for &nb in graph.neighbors(nid) {
                                let ni = nb.0 as usize;
                                if ni >= scratch.node_to_local.len() {
                                    continue;
                                }
                                let nl = scratch.node_to_local[ni];
                                if nl == u32::MAX {
                                    continue;
                                }
                                let nli = nl as usize;
                                if scratch.cannot_carry[nli] == 0 && comp[nli] == u32::MAX {
                                    comp[nli] = cid;
                                    queue.push_back(nli);
                                }
                            }
                        }
                        comp_counts.push((direct_consumers, members, start as u32));
                    }

                    // Map each `CANNOT_CARRY` consumer to its first adjacent carrier component.
                    let mut consumer_comp = vec![u32::MAX; n];
                    let mut comp_consumers: Vec<u32> = vec![0; comp_counts.len()];
                    for i in 0..n {
                        if scratch.req_ch[i] == 0 {
                            continue;
                        }
                        if scratch.cannot_carry[i] == 0 {
                            let c = comp[i];
                            consumer_comp[i] = c;
                            if (c as usize) < comp_consumers.len() {
                                comp_consumers[c as usize] += 1;
                            }
                        } else {
                            let nid = scratch.local_to_node[i];
                            for &nb in graph.neighbors(nid) {
                                let ni = nb.0 as usize;
                                if ni >= scratch.node_to_local.len() {
                                    continue;
                                }
                                let nl = scratch.node_to_local[ni];
                                if nl != u32::MAX && comp[nl as usize] != u32::MAX {
                                    let c = comp[nl as usize];
                                    consumer_comp[i] = c;
                                    if (c as usize) < comp_consumers.len() {
                                        comp_consumers[c as usize] += 1;
                                    }
                                    break;
                                }
                            }
                        }
                    }

                    if let Some((primary_cid, _)) = comp_counts
                        .iter()
                        .enumerate()
                        .max_by_key(|&(cid, &(_, members, min_idx))| {
                            (comp_consumers[cid], members, std::cmp::Reverse(min_idx))
                        })
                    {
                        let primary_cid = primary_cid as u32;
                        let primary_demand = comp_consumers[primary_cid as usize];
                        for i in 0..n {
                            if scratch.is_ctrl[i] == 0 && scratch.cannot_carry[i] == 0 {
                                scratch.cap[i] = scratch.cap[i].min(limit);
                            }
                        }
                        if primary_demand <= limit {
                            for i in 0..n {
                                if scratch.req_ch[i] != 0 && consumer_comp[i] == primary_cid {
                                    scratch.assigned[i] = 1;
                                    assigned_channels += 1;
                                    if scratch.cannot_carry[i] != 0 {
                                        scratch.used[i] = 1;
                                    }
                                }
                            }
                            for i in 0..n {
                                if scratch.cannot_carry[i] == 0 && comp[i] == primary_cid {
                                    scratch.used[i] = assigned_channels;
                                }
                            }
                        } else {
                            ad_hoc_overloaded = true;
                        }
                    } else if demanded_channels <= limit {
                        // Edge case: only `CANNOT_CARRY` nodes on grid — allow 1-hop pair without further relay.
                        for i in 0..n {
                            if scratch.req_ch[i] != 0 {
                                scratch.assigned[i] = 1;
                                scratch.used[i] = 1;
                            }
                        }
                        assigned_channels = demanded_channels;
                    } else {
                        ad_hoc_overloaded = true;
                    }
                }
            }
            ControllerState::Valid { .. } => {
                solve_controller_channels(
                    graph,
                    dense_limit,
                    p2p_links,
                    scratch,
                );
                for i in 0..n {
                    if scratch.req_ch[i] != 0 && scratch.assigned[i] != 0 {
                        assigned_channels += 1;
                    }
                }
            }
            ControllerState::Conflict(_) => {}
        }
    }

    // Write solved state back into GridGraph and build result snapshot.
    let mut unassigned_nodes = Vec::new();
    let mut used_channels_by_node = Vec::with_capacity(n);

    for i in 0..n {
        let nid = scratch.local_to_node[i];
        let req = scratch.req_ch[i] != 0;
        let got = scratch.assigned[i] != 0;
        let used = scratch.used[i];
        let max_ch = if scratch.is_ctrl[i] != 0 {
            u32::MAX
        } else {
            scratch.cap[i]
        };

        if req && !got {
            unassigned_nodes.push(nid);
        }
        used_channels_by_node.push((nid, used));

        if let Some(node) = graph.node_mut(nid) {
            node.assigned_channel = req && got;
            node.used_channels = used;
            node.max_channels = max_ch;
            node.active = powered
                && !matches!(controller_state, ControllerState::Conflict(_))
                && (!req || got);
        }

        // Clean only touched slots in node_to_local so cleanup stays strictly O(n).
        scratch.node_to_local[nid.0 as usize] = u32::MAX;
    }

    graph.clear_dirty_channels(grid_id);

    ChannelSolveResult {
        grid_id,
        controller_state,
        mode,
        ad_hoc_overloaded,
        demanded_channels,
        assigned_channels,
        unassigned_nodes,
        used_channels_by_node,
    }
}

fn solve_controller_channels(
    graph: &GridGraph,
    dense_limit: u32,
    p2p_links: &[P2pMeLink],
    s: &mut ChannelScratch,
) {
    let n = s.local_to_node.len();

    // 1. Build compact CSR adjacency from GridGraph + valid online P2pMeLinks in this grid.
    s.edge_count_tmp.clear();
    s.edge_count_tmp.resize(n, 0);

    for i in 0..n {
        let nid = s.local_to_node[i];
        for &nb in graph.neighbors(nid) {
            let nb_i = nb.0 as usize;
            if nb_i < s.node_to_local.len() && s.node_to_local[nb_i] != u32::MAX {
                s.edge_count_tmp[i] += 1;
            }
        }
    }

    for link in p2p_links {
        if !link.carrier_online {
            continue;
        }
        let ui = link.input.0 as usize;
        let vi = link.output.0 as usize;
        if ui < s.node_to_local.len()
            && vi < s.node_to_local.len()
            && s.node_to_local[ui] != u32::MAX
            && s.node_to_local[vi] != u32::MAX
        {
            let u = s.node_to_local[ui] as usize;
            if u != s.node_to_local[vi] as usize {
                s.edge_count_tmp[u] += 1;
            }
        }
    }

    s.head.clear();
    s.head.resize(n + 1, 0);
    for i in 0..n {
        s.head[i + 1] = s.head[i] + s.edge_count_tmp[i];
    }
    let total_edges = s.head[n] as usize;
    s.adj_to.clear();
    s.adj_to.resize(total_edges, 0);
    s.adj_is_p2p.clear();
    s.adj_is_p2p.resize(total_edges, 0);

    s.edge_count_tmp.copy_from_slice(&s.head[..n]);
    for i in 0..n {
        let nid = s.local_to_node[i];
        for &nb in graph.neighbors(nid) {
            let nb_i = nb.0 as usize;
            if nb_i < s.node_to_local.len() {
                let nb_l = s.node_to_local[nb_i];
                if nb_l != u32::MAX {
                    let pos = s.edge_count_tmp[i] as usize;
                    s.edge_count_tmp[i] += 1;
                    s.adj_to[pos] = nb_l;
                    s.adj_is_p2p[pos] = 0;
                }
            }
        }
    }

    for link in p2p_links {
        if !link.carrier_online {
            continue;
        }
        let ui = link.input.0 as usize;
        let vi = link.output.0 as usize;
        if ui < s.node_to_local.len() && vi < s.node_to_local.len() {
            let u = s.node_to_local[ui];
            let v = s.node_to_local[vi];
            if u != u32::MAX && v != u32::MAX && u != v {
                let pos = s.edge_count_tmp[u as usize] as usize;
                s.edge_count_tmp[u as usize] += 1;
                s.adj_to[pos] = v;
                s.adj_is_p2p[pos] = 1;
            }
        }
    }

    // 2. Pass 1: Dense-first multi-source circular Dial BFS (dense weight = 1, normal weight = 4).
    s.dist_cost.clear();
    s.dist_cost.resize(n, u32::MAX);
    s.parent.clear();
    s.parent.resize(n, u32::MAX);
    s.parent_via_p2p.clear();
    s.parent_via_p2p.resize(n, 0);
    s.crossed_compressed.clear();
    s.crossed_compressed.resize(n, 0);
    s.exit_face.clear();
    s.exit_face.resize(n, u32::MAX);
    s.face_used.clear();
    s.face_ctrl.clear();
    s.face_first.clear();
    s.consumers.clear();
    for b in &mut s.buckets {
        b.clear();
    }

    let mut remaining_in_buckets = 0usize;
    for i in 0..n {
        if s.is_ctrl[i] != 0 {
            s.dist_cost[i] = 0;
            s.buckets[0].push(i as u32);
            remaining_in_buckets += 1;
        }
    }

    let mut cur_cost = 0u32;
    while remaining_in_buckets > 0 {
        while s.buckets[(cur_cost & 7) as usize].is_empty() {
            cur_cost += 1;
        }
        while let Some(u) = s.buckets[(cur_cost & 7) as usize].pop() {
            remaining_in_buckets -= 1;
            let ui = u as usize;
            if cur_cost != s.dist_cost[ui] {
                continue;
            }
            if s.is_ctrl[ui] == 0 && s.cannot_carry[ui] != 0 {
                continue;
            }

            let start = s.head[ui] as usize;
            let end = s.head[ui + 1] as usize;
            let parent_crossed_comp = s.crossed_compressed[ui];

            for e in start..end {
                let v = s.adj_to[e];
                let vi = v as usize;
                if s.is_ctrl[vi] != 0 {
                    continue;
                }
                let is_p2p = s.adj_is_p2p[e] != 0;
                // Enforce AE2 CANNOT_CARRY_COMPRESSED non-nesting across P2P ME tunnels.
                if is_p2p && parent_crossed_comp != 0 {
                    continue;
                }

                let step_cost = if is_p2p || s.dense_pref[vi] != 0 {
                    1
                } else {
                    4
                };
                let new_cost = cur_cost + step_cost;

                let child_crossed_comp = if is_p2p
                    || parent_crossed_comp != 0
                    || (s.is_ctrl[ui] == 0 && s.cannot_carry_compressed[ui] != 0)
                {
                    1
                } else {
                    0
                };

                // Prefer lower cost, or cleanly avoiding crossed_compressed on ties.
                let better = new_cost < s.dist_cost[vi]
                    || (new_cost == s.dist_cost[vi]
                        && child_crossed_comp < s.crossed_compressed[vi]);
                if better {
                    let face_id = if s.is_ctrl[ui] != 0 {
                        let fid = s.face_used.len() as u32;
                        s.face_used.push(0);
                        s.face_ctrl.push(u);
                        s.face_first.push(v);
                        fid
                    } else {
                        s.exit_face[ui]
                    };

                    s.dist_cost[vi] = new_cost;
                    s.parent[vi] = u;
                    s.parent_via_p2p[vi] = u8::from(is_p2p);
                    s.crossed_compressed[vi] = child_crossed_comp;
                    s.exit_face[vi] = face_id;

                    s.buckets[(new_cost & 7) as usize].push(v);
                    remaining_in_buckets += 1;
                }
            }
        }
    }

    for i in 0..n {
        if s.req_ch[i] != 0 && s.is_ctrl[i] == 0 && s.dist_cost[i] != u32::MAX {
            s.consumers.push((s.dist_cost[i], i as u32));
        }
    }
    s.consumers.sort_unstable();

    s.pass1_assigned_locals.clear();
    let total_reachable_consumers = s.consumers.len();
    for idx in 0..total_reachable_consumers {
        let (_, target) = s.consumers[idx];
        let fid = s.exit_face[target as usize];
        if fid == u32::MAX || s.face_used[fid as usize] >= dense_limit {
            continue;
        }

        let mut ok = true;
        let mut cur = target;
        while cur != u32::MAX && s.is_ctrl[cur as usize] == 0 {
            let ci = cur as usize;
            if s.used[ci] >= s.cap[ci] {
                ok = false;
                break;
            }
            cur = s.parent[ci];
        }
        if !ok {
            continue;
        }

        s.face_used[fid as usize] += 1;
        cur = target;
        while cur != u32::MAX && s.is_ctrl[cur as usize] == 0 {
            let ci = cur as usize;
            s.used[ci] += 1;
            cur = s.parent[ci];
        }
        s.assigned[target as usize] = 1;
        s.pass1_assigned_locals.push(target);
    }

    let total_demanded: usize = s.req_ch.iter().filter(|&&r| r != 0).count();
    if s.pass1_assigned_locals.len() == total_demanded {
        return;
    }

    // 3. Pass 2: Compact vertex-split Dinic max-flow ONLY when Pass 1 left any consumer unassigned.
    // Vertex indexing:
    //   for non-controller node i in 0..n: enter = 3*i, core = 3*i + 1, exit = 3*i + 2
    //   source = 3*n, sink = 3*n + 1
    let src = 3 * n;
    let sink = 3 * n + 1;
    let total_v = 3 * n + 2;

    if s.dinic_adj.len() < total_v {
        s.dinic_adj.resize_with(total_v, Vec::new);
    }
    for adj_list in &mut s.dinic_adj[..total_v] {
        adj_list.clear();
    }

    #[inline]
    fn add_dinic_edge(adj: &mut [Vec<ResEdge>], u: usize, v: usize, cap: u32) -> (u32, usize) {
        let fwd_idx = adj[u].len();
        let rev_idx = adj[v].len();
        adj[u].push(ResEdge {
            to: v as u32,
            rev: rev_idx as u32,
            cap,
        });
        adj[v].push(ResEdge {
            to: u as u32,
            rev: fwd_idx as u32,
            cap: 0,
        });
        (u as u32, fwd_idx)
    }

    s.enter_edge_idx.clear();
    s.enter_edge_idx.resize(n, (0, 0));
    s.exit_edge_idx.clear();
    s.exit_edge_idx.resize(n, (u32::MAX, 0));
    s.sink_edge_idx.clear();
    s.sink_edge_idx.resize(n, (0, 0));

    for i in 0..n {
        if s.is_ctrl[i] != 0 {
            continue;
        }
        let enter = 3 * i;
        let core = 3 * i + 1;
        let exit = 3 * i + 2;
        s.enter_edge_idx[i] = add_dinic_edge(&mut s.dinic_adj, enter, core, s.cap[i]);
        if s.req_ch[i] != 0 {
            s.sink_edge_idx[i] = add_dinic_edge(&mut s.dinic_adj, core, sink, 1);
        }
        if s.cannot_carry[i] == 0 {
            s.exit_edge_idx[i] = add_dinic_edge(&mut s.dinic_adj, core, exit, s.cap[i]);
        }
    }

    s.tree_res_edge.clear();
    s.tree_res_edge.resize(n, (u32::MAX, 0));
    s.face_res_edge.clear();
    s.face_res_edge.resize(s.face_used.len(), (u32::MAX, 0));

    // Track controller faces and non-controller edges separately; respect non-nesting for P2P.
    for ui in 0..n {
        if s.is_ctrl[ui] != 0 {
            let start = s.head[ui] as usize;
            let end = s.head[ui + 1] as usize;
            for e in start..end {
                let vi = s.adj_to[e] as usize;
                if s.is_ctrl[vi] != 0 {
                    continue;
                }
                let edge_ref = add_dinic_edge(&mut s.dinic_adj, src, 3 * vi, dense_limit);
                // Record matching Pass 1 face if any so warm-start finds it cleanly.
                for (fid, (&fc, &ff)) in s.face_ctrl.iter().zip(s.face_first.iter()).enumerate() {
                    if fc as usize == ui && ff as usize == vi {
                        s.face_res_edge[fid] = edge_ref;
                        if s.parent[vi] as usize == ui {
                            s.tree_res_edge[vi] = edge_ref;
                        }
                    }
                }
            }
            continue;
        }

        if s.cannot_carry[ui] != 0 {
            continue;
        }
        let u_exit = 3 * ui + 2;
        let start = s.head[ui] as usize;
        let end = s.head[ui + 1] as usize;
        let parent_comp_blocked = s.crossed_compressed[ui] != 0;

        for e in start..end {
            let vi = s.adj_to[e] as usize;
            if s.is_ctrl[vi] != 0 {
                continue;
            }
            let is_p2p = s.adj_is_p2p[e] != 0;
            // Prevent nested compressed P2P propagation in Pass 2 as well.
            if is_p2p && parent_comp_blocked && s.parent_via_p2p[vi] == 0 {
                continue;
            }
            let edge_cap = dense_limit;
            let edge_ref = add_dinic_edge(&mut s.dinic_adj, u_exit, 3 * vi, edge_cap);
            if s.parent[vi] as usize == ui && (s.parent_via_p2p[vi] != 0) == is_p2p {
                s.tree_res_edge[vi] = edge_ref;
            }
        }
    }

    // Warm-start Dinic residual graph with feasible Pass 1 paths so reverse edges can rebalance.
    #[inline]
    fn push_one(adj: &mut [Vec<ResEdge>], u: u32, idx: usize) {
        let rev = adj[u as usize][idx].rev as usize;
        let to = adj[u as usize][idx].to as usize;
        adj[u as usize][idx].cap -= 1;
        adj[to][rev].cap += 1;
    }

    for idx in 0..s.pass1_assigned_locals.len() {
        let target = s.pass1_assigned_locals[idx] as usize;
        s.path_trace.clear();
        let mut cur = target as u32;
        let mut valid_chain = true;
        while cur != u32::MAX && s.is_ctrl[cur as usize] == 0 {
            let ci = cur as usize;
            s.path_trace.push(cur);
            if s.tree_res_edge[ci].0 == u32::MAX {
                valid_chain = false;
                break;
            }
            cur = s.parent[ci];
        }
        if !valid_chain {
            continue;
        }
        // Push (core -> sink) for consumer.
        let (su, sidx) = s.sink_edge_idx[target];
        push_one(&mut s.dinic_adj, su, sidx);

        // Push along nodes root-ward -> target-ward.
        for &node_l in &s.path_trace {
            let ni = node_l as usize;
            let (tu, tidx) = s.tree_res_edge[ni];
            push_one(&mut s.dinic_adj, tu, tidx);
            let (eu, eidx) = s.enter_edge_idx[ni];
            push_one(&mut s.dinic_adj, eu, eidx);
            if ni != target {
                let (xu, xidx) = s.exit_edge_idx[ni];
                push_one(&mut s.dinic_adj, xu, xidx);
            }
        }
    }

    // Standard Dinic loop on remaining unassigned flow.
    s.dinic_level.clear();
    s.dinic_level.resize(total_v, -1);
    s.dinic_it.clear();
    s.dinic_it.resize(total_v, 0);

    loop {
        s.dinic_level[..total_v].fill(-1);
        s.dinic_queue.clear();
        s.dinic_level[src] = 0;
        s.dinic_queue.push_back(src as u32);

        while let Some(u) = s.dinic_queue.pop_front() {
            let ui = u as usize;
            let next_lvl = s.dinic_level[ui] + 1;
            for e in &s.dinic_adj[ui] {
                if e.cap > 0 && s.dinic_level[e.to as usize] < 0 {
                    s.dinic_level[e.to as usize] = next_lvl;
                    s.dinic_queue.push_back(e.to);
                }
            }
        }

        if s.dinic_level[sink] < 0 {
            break;
        }

        s.dinic_it[..total_v].fill(0);
        loop {
            let pushed = dinic_dfs(
                src as u32,
                sink as u32,
                u32::MAX,
                &mut s.dinic_adj,
                &s.dinic_level,
                &mut s.dinic_it,
            );
            if pushed == 0 {
                break;
            }
        }
    }

    // Read exact flow from vertex-split residual capacities.
    for i in 0..n {
        if s.is_ctrl[i] != 0 {
            s.used[i] = 0;
            s.assigned[i] = 0;
            continue;
        }
        let (eu, eidx) = s.enter_edge_idx[i];
        let rem_enter = s.dinic_adj[eu as usize][eidx].cap;
        s.used[i] = s.cap[i].saturating_sub(rem_enter);

        if s.req_ch[i] != 0 {
            let (su, sidx) = s.sink_edge_idx[i];
            let rem_sink = s.dinic_adj[su as usize][sidx].cap;
            s.assigned[i] = u8::from(rem_sink == 0);
        } else {
            s.assigned[i] = 0;
        }
    }
}

fn dinic_dfs(
    u: u32,
    sink: u32,
    pushed: u32,
    adj: &mut [Vec<ResEdge>],
    level: &[i32],
    it: &mut [usize],
) -> u32 {
    if pushed == 0 || u == sink {
        return pushed;
    }
    let ui = u as usize;
    let cur_level = level[ui];
    while it[ui] < adj[ui].len() {
        let idx = it[ui];
        let e = adj[ui][idx];
        if e.cap > 0 && level[e.to as usize] == cur_level + 1 {
            let tr = dinic_dfs(e.to, sink, pushed.min(e.cap), adj, level, it);
            if tr > 0 {
                adj[ui][idx].cap -= tr;
                let rev = e.rev as usize;
                adj[e.to as usize][rev].cap += tr;
                return tr;
            }
        }
        it[ui] += 1;
    }
    0
}
