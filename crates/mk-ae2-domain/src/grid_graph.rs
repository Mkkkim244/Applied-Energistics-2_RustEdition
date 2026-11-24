//! Incremental ME network topology graph (`grid_graph.rs`).
//!
//! Maintains undirected full ME edges (`Full`) alongside power-only Quartz Fiber bridges
//! (`PowerOnly`), using Tarjan bridge detection + lockstep dual-BFS for local O(smaller_comp)
//! splits and small-to-large merges without full-graph rescans.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::acl::engine::{BlockPos, DimensionId, Identifier};
use super::acl::tick_guard::TickPolicy;
use super::contracts::{AEColor, Facing};

/// Compact handle identifying a single node inside [`GridGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GridNodeId(pub u32);

/// Compact handle identifying a connected ME network inside [`GridGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GridId(pub u32);

/// Bitflags matching AE2 `GridFlags` behavior for channel & pathing constraints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GridFlags(pub u16);

impl GridFlags {
    pub const NONE: Self = Self(0);
    pub const REQUIRE_CHANNEL: Self = Self(1 << 0);
    pub const DENSE_CAPACITY: Self = Self(1 << 1);
    pub const CANNOT_CARRY: Self = Self(1 << 2);
    pub const CANNOT_CARRY_COMPRESSED: Self = Self(1 << 3);
    pub const PREFERRED: Self = Self(1 << 4);
    pub const MULTIBLOCK: Self = Self(1 << 5);

    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    pub fn insert(&mut self, flag: Self) {
        self.0 |= flag.0;
    }

    pub fn remove(&mut self, flag: Self) {
        self.0 &= !flag.0;
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for GridFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for GridFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl std::ops::BitAnd for GridFlags {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

/// Relationship between two connected grid nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridEdgeKind {
    /// Shares grid identity, channels, storage, and energy.
    Full,
    /// Shares only electrical power across separate ME grids (Quartz Fiber / Energy Acceptor).
    PowerOnly,
}

/// Functional category of a node in the ME network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridNodeKind {
    Controller,
    Cable {
        dense: bool,
        smart: bool,
    },
    QuartzFiber,
    ToggleBus {
        inverted: bool,
        powered: bool,
    },
    Machine {
        block_id: Identifier,
    },
    Part {
        part_id: Identifier,
        host_face: Facing,
    },
    P2pTunnel {
        frequency: u64,
        is_input: bool,
        tunnel_type: Identifier,
    },
    QuantumBridge {
        link_id: u64,
    },
}

impl GridNodeKind {
    pub const fn is_cable(&self) -> bool {
        matches!(self, Self::Cable { .. })
    }

    pub const fn is_controller(&self) -> bool {
        matches!(self, Self::Controller)
    }

    pub const fn is_quartz_fiber(&self) -> bool {
        matches!(self, Self::QuartzFiber)
    }

    /// Whether a `ToggleBus` currently conducts full ME traffic (`powered ^ inverted`).
    pub const fn is_conducting(&self) -> bool {
        match self {
            Self::ToggleBus { inverted, powered } => *powered ^ *inverted,
            _ => true,
        }
    }

    pub const fn kind_label(&self) -> &'static str {
        match self {
            Self::Controller => "controller",
            Self::Cable { dense: true, .. } => "dense_cable",
            Self::Cable { dense: false, .. } => "cable",
            Self::QuartzFiber => "quartz_fiber",
            Self::ToggleBus { .. } => "toggle_bus",
            Self::Machine { .. } => "machine",
            Self::Part { .. } => "part",
            Self::P2pTunnel { .. } => "p2p_tunnel",
            Self::QuantumBridge { .. } => "quantum_bridge",
        }
    }
}

/// Stored metadata and channel-routing state for a single grid node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridNode {
    pub id: GridNodeId,
    pub grid_id: GridId,
    pub dim: DimensionId,
    pub pos: BlockPos,
    pub face: Option<Facing>,
    pub kind: GridNodeKind,
    pub flags: GridFlags,
    pub color: AEColor,
    /// Passive energy draw in milli-AE per tick (`1 AE = 1_000 mAE`).
    pub idle_power_mae: u64,
    pub active: bool,
    pub assigned_channel: bool,
    pub used_channels: u32,
    pub max_channels: u32,
}

impl GridNode {
    /// Checks AE2 `Full` connection rules between two nodes.
    ///
    /// - `QuartzFiber` never creates `Full` connections (power-only via [`GridGraph::connect_power_only`]).
    /// - `ToggleBus` conducts `Full` edges only when active (`powered ^ inverted`).
    /// - Two nodes connect iff their colors match (`Transparent` matches all).
    pub const fn can_connect(&self, other: &Self) -> bool {
        if self.kind.is_quartz_fiber() || other.kind.is_quartz_fiber() {
            return false;
        }
        if !self.kind.is_conducting() || !other.kind.is_conducting() {
            return false;
        }
        self.color.matches(other.color)
    }
}

/// Lifecycle and topology change events emitted by [`GridGraph`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridEvent {
    NodeAdded {
        node: GridNodeId,
        grid: GridId,
    },
    NodeRemoved {
        node: GridNodeId,
        grid: GridId,
    },
    GridCreated {
        grid: GridId,
    },
    GridDestroyed {
        grid: GridId,
    },
    GridMerged {
        absorbed: GridId,
        into: GridId,
    },
    GridSplit {
        original: GridId,
        spawned: GridId,
        moved_nodes: usize,
    },
    ChannelsChanged {
        grid: GridId,
    },
    PowerStateChanged {
        grid: GridId,
        powered: bool,
    },
    ControllerConflictChanged {
        grid: GridId,
        conflicted: bool,
    },
}

/// Summary snapshot backing the Network Status & Network Tool screens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkStatusSnapshot {
    pub grid_id: GridId,
    pub total_nodes: usize,
    pub online_nodes: usize,
    pub total_channels_used: u32,
    pub idle_power_mae: u64,
    pub power_connected_grids: Vec<GridId>,
    pub per_kind_counts: BTreeMap<String, u32>,
}

#[derive(Clone, Debug)]
struct GridMeta {
    members: Vec<GridNodeId>,
    controllers: Vec<GridNodeId>,
    dirty_channels: bool,
    dirty_bridges: bool,
    bridges: BTreeSet<(GridNodeId, GridNodeId)>,
}

impl GridMeta {
    fn new(initial: GridNodeId, is_controller: bool) -> Self {
        Self {
            members: vec![initial],
            controllers: if is_controller { vec![initial] } else { Vec::new() },
            dirty_channels: true,
            dirty_bridges: false,
            bridges: BTreeSet::new(),
        }
    }
}

#[inline]
fn norm_edge(a: GridNodeId, b: GridNodeId) -> (GridNodeId, GridNodeId) {
    if a.0 <= b.0 { (a, b) } else { (b, a) }
}

/// Pure-Rust incremental ME grid topology manager.
#[derive(Debug, Clone)]
pub struct GridGraph {
    nodes: Vec<Option<GridNode>>,
    free_ids: Vec<u32>,
    spatial: BTreeMap<(DimensionId, BlockPos, Option<Facing>), GridNodeId>,
    adj: Vec<Vec<GridNodeId>>,
    power_adj: Vec<Vec<GridNodeId>>,
    grids: BTreeMap<GridId, GridMeta>,
    next_grid_id: u32,
    events: Vec<GridEvent>,
    // Scratch state for O(smaller_component) dual-BFS splits without O(V) clearing.
    split_stamp_a: Vec<u32>,
    split_stamp_b: Vec<u32>,
    split_moved_stamp: Vec<u32>,
    split_epoch: u32,
    moved_epoch: u32,
    split_q_a: VecDeque<GridNodeId>,
    split_q_b: VecDeque<GridNodeId>,
    split_comp_a: Vec<GridNodeId>,
    split_comp_b: Vec<GridNodeId>,
}

impl Default for GridGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl GridGraph {
    /// Grid topology & channel updates are immune to external block-accelerator time dilation.
    pub const fn tick_policy() -> TickPolicy {
        TickPolicy::Immune
    }

    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            free_ids: Vec::new(),
            spatial: BTreeMap::new(),
            adj: Vec::new(),
            power_adj: Vec::new(),
            grids: BTreeMap::new(),
            next_grid_id: 1,
            events: Vec::new(),
            split_stamp_a: Vec::new(),
            split_stamp_b: Vec::new(),
            split_moved_stamp: Vec::new(),
            split_epoch: 1,
            moved_epoch: 1,
            split_q_a: VecDeque::new(),
            split_q_b: VecDeque::new(),
            split_comp_a: Vec::new(),
            split_comp_b: Vec::new(),
        }
    }

    fn alloc_grid_id(&mut self) -> GridId {
        let id = GridId(self.next_grid_id);
        self.next_grid_id = self.next_grid_id.saturating_add(1);
        id
    }

    fn ensure_node_slot(&mut self, idx: usize) {
        if idx >= self.nodes.len() {
            self.nodes.resize_with(idx + 1, || None);
            self.adj.resize_with(idx + 1, Vec::new);
            self.power_adj.resize_with(idx + 1, Vec::new);
            self.split_stamp_a.resize(idx + 1, 0);
            self.split_stamp_b.resize(idx + 1, 0);
            self.split_moved_stamp.resize(idx + 1, 0);
        }
    }

    fn bump_split_epoch(&mut self) -> u32 {
        self.split_epoch = self.split_epoch.wrapping_add(1);
        if self.split_epoch == 0 {
            self.split_stamp_a.fill(0);
            self.split_stamp_b.fill(0);
            self.split_epoch = 1;
        }
        self.split_epoch
    }

    fn bump_moved_epoch(&mut self) -> u32 {
        self.moved_epoch = self.moved_epoch.wrapping_add(1);
        if self.moved_epoch == 0 {
            self.split_moved_stamp.fill(0);
            self.moved_epoch = 1;
        }
        self.moved_epoch
    }

    /// Inserts a new node in its own singleton grid and returns its [`GridNodeId`].
    #[allow(clippy::too_many_arguments)]
    pub fn add_node(
        &mut self,
        dim: DimensionId,
        pos: BlockPos,
        face: Option<Facing>,
        kind: GridNodeKind,
        flags: GridFlags,
        color: AEColor,
        idle_power_mae: u64,
    ) -> GridNodeId {
        if let Some(existing) = self.spatial.get(&(dim.clone(), pos, face)).copied() {
            self.remove_node(existing);
        }

        let raw = self.free_ids.pop().unwrap_or(self.nodes.len() as u32);
        let idx = raw as usize;
        self.ensure_node_slot(idx);

        let id = GridNodeId(raw);
        let grid_id = self.alloc_grid_id();
        let is_controller = kind.is_controller();
        let max_channels = match &kind {
            GridNodeKind::Controller => u32::MAX,
            GridNodeKind::Cable { dense: true, .. } => 32,
            GridNodeKind::Cable { dense: false, .. } => 8,
            _ if flags.contains(GridFlags::CANNOT_CARRY) => 0,
            GridNodeKind::P2pTunnel { .. } | GridNodeKind::QuantumBridge { .. } => 32,
            _ if flags.contains(GridFlags::DENSE_CAPACITY) => 32,
            _ => 8,
        };

        let node = GridNode {
            id,
            grid_id,
            dim: dim.clone(),
            pos,
            face,
            kind,
            flags,
            color,
            idle_power_mae,
            active: false,
            assigned_channel: false,
            used_channels: 0,
            max_channels,
        };

        self.nodes[idx] = Some(node);
        self.adj[idx].clear();
        self.power_adj[idx].clear();
        self.spatial.insert((dim, pos, face), id);
        self.grids.insert(grid_id, GridMeta::new(id, is_controller));

        self.events.push(GridEvent::GridCreated { grid: grid_id });
        self.events.push(GridEvent::NodeAdded { node: id, grid: grid_id });
        id
    }

    /// Removes a node cleanly, disconnecting all Full and PowerOnly edges and emitting split/destroy events.
    pub fn remove_node(&mut self, id: GridNodeId) -> Option<GridNode> {
        let idx = id.0 as usize;
        if self.nodes.get(idx).and_then(Option::as_ref).is_none() {
            return None;
        }

        let full_neighbors = self.adj[idx].clone();
        for nb in full_neighbors {
            self.disconnect(id, nb);
        }

        let power_neighbors = self.power_adj[idx].clone();
        for nb in power_neighbors {
            self.disconnect_power_only(id, nb);
        }

        let node = self.nodes[idx].take()?;
        self.spatial.remove(&(node.dim.clone(), node.pos, node.face));
        let gid = node.grid_id;

        self.events.push(GridEvent::NodeRemoved { node: id, grid: gid });

        let mut destroy_grid = false;
        if let Some(meta) = self.grids.get_mut(&gid) {
            meta.members.retain(|&m| m != id);
            meta.controllers.retain(|&c| c != id);
            meta.dirty_channels = true;
            meta.dirty_bridges = true;
            destroy_grid = meta.members.is_empty();
        }
        if destroy_grid {
            self.grids.remove(&gid);
            self.events.push(GridEvent::GridDestroyed { grid: gid });
        }

        self.free_ids.push(id.0);
        Some(node)
    }

    /// Adds a full bidirectional ME edge between `a` and `b`, merging grids small-to-large if needed.
    pub fn connect(&mut self, a: GridNodeId, b: GridNodeId) -> bool {
        if a == b {
            return false;
        }
        let (Some(na), Some(nb)) = (self.node(a), self.node(b)) else {
            return false;
        };
        if !na.can_connect(nb) {
            return false;
        }
        let ai = a.0 as usize;
        let bi = b.0 as usize;
        if self.adj[ai].contains(&b) {
            return false;
        }
        let ga = na.grid_id;
        let gb = nb.grid_id;

        self.adj[ai].push(b);
        self.adj[bi].push(a);

        if ga == gb {
            if let Some(meta) = self.grids.get_mut(&ga) {
                meta.dirty_bridges = true;
                meta.dirty_channels = true;
            }
            return true;
        }

        let len_a = self.grids.get(&ga).map_or(0, |m| m.members.len());
        let len_b = self.grids.get(&gb).map_or(0, |m| m.members.len());
        let (keep, absorb) = if len_a > len_b || (len_a == len_b && ga.0 <= gb.0) {
            (ga, gb)
        } else {
            (gb, ga)
        };

        if let Some(absorbed_meta) = self.grids.remove(&absorb) {
            for &member in &absorbed_meta.members {
                if let Some(n) = self.node_mut(member) {
                    n.grid_id = keep;
                }
            }
            if let Some(keep_meta) = self.grids.get_mut(&keep) {
                keep_meta.members.extend(absorbed_meta.members);
                keep_meta.controllers.extend(absorbed_meta.controllers);
                keep_meta.dirty_bridges = true;
                keep_meta.dirty_channels = true;
            }
        }

        self.events.push(GridEvent::GridMerged {
            absorbed: absorb,
            into: keep,
        });
        self.events.push(GridEvent::GridDestroyed { grid: absorb });
        self.events.push(GridEvent::ChannelsChanged { grid: keep });
        true
    }

    /// Removes a full ME edge between `a` and `b`.
    ///
    /// Uses cached Tarjan bridge knowledge when clean for an O(1) non-split fast path, and falls
    /// back to a lockstep dual-BFS migrating only the smaller split component.
    pub fn disconnect(&mut self, a: GridNodeId, b: GridNodeId) -> bool {
        if a == b {
            return false;
        }
        let ai = a.0 as usize;
        let bi = b.0 as usize;
        if self.node(a).is_none() || self.node(b).is_none() {
            return false;
        }
        let Some(pos_b) = self.adj[ai].iter().position(|&x| x == b) else {
            return false;
        };
        self.adj[ai].swap_remove(pos_b);
        if let Some(pos_a) = self.adj[bi].iter().position(|&x| x == a) {
            self.adj[bi].swap_remove(pos_a);
        }

        let gid = self.nodes[ai].as_ref().expect("checked above").grid_id;
        let edge_key = norm_edge(a, b);
        if let Some(meta) = self.grids.get_mut(&gid)
            && !meta.dirty_bridges
            && !meta.bridges.contains(&edge_key)
        {
            meta.dirty_bridges = true;
            meta.dirty_channels = true;
            self.events.push(GridEvent::ChannelsChanged { grid: gid });
            return true;
        }

        // Lockstep dual-BFS to detect whether `a` and `b` remain connected and isolate the smaller side.
        let epoch = self.bump_split_epoch();
        self.split_q_a.clear();
        self.split_q_b.clear();
        self.split_comp_a.clear();
        self.split_comp_b.clear();

        self.split_stamp_a[ai] = epoch;
        self.split_stamp_b[bi] = epoch;
        self.split_q_a.push_back(a);
        self.split_q_b.push_back(b);
        self.split_comp_a.push(a);
        self.split_comp_b.push(b);

        let mut met = false;
        let mut a_exhausted = false;
        let mut b_exhausted = false;

        while !met {
            if let Some(u) = self.split_q_a.pop_front() {
                for &v in &self.adj[u.0 as usize] {
                    let vi = v.0 as usize;
                    if self.split_stamp_b[vi] == epoch {
                        met = true;
                        break;
                    }
                    if self.split_stamp_a[vi] != epoch {
                        self.split_stamp_a[vi] = epoch;
                        self.split_q_a.push_back(v);
                        self.split_comp_a.push(v);
                    }
                }
            } else {
                a_exhausted = true;
                break;
            }
            if met {
                break;
            }

            if let Some(u) = self.split_q_b.pop_front() {
                for &v in &self.adj[u.0 as usize] {
                    let vi = v.0 as usize;
                    if self.split_stamp_a[vi] == epoch {
                        met = true;
                        break;
                    }
                    if self.split_stamp_b[vi] != epoch {
                        self.split_stamp_b[vi] = epoch;
                        self.split_q_b.push_back(v);
                        self.split_comp_b.push(v);
                    }
                }
            } else {
                b_exhausted = true;
                break;
            }
        }

        if met || (!a_exhausted && !b_exhausted) {
            if let Some(meta) = self.grids.get_mut(&gid) {
                meta.dirty_bridges = true;
                meta.dirty_channels = true;
            }
            self.events.push(GridEvent::ChannelsChanged { grid: gid });
            return true;
        }

        let moved_epoch = self.bump_moved_epoch();
        let moved_nodes: Vec<GridNodeId> = if a_exhausted {
            self.split_comp_a.clone()
        } else {
            self.split_comp_b.clone()
        };

        let new_gid = self.alloc_grid_id();
        let mut moved_controllers = Vec::new();
        for &nid in &moved_nodes {
            self.split_moved_stamp[nid.0 as usize] = moved_epoch;
            if let Some(node) = self.node_mut(nid) {
                node.grid_id = new_gid;
                if node.kind.is_controller() {
                    moved_controllers.push(nid);
                }
            }
        }

        if let Some(orig_meta) = self.grids.get_mut(&gid) {
            orig_meta
                .members
                .retain(|m| self.split_moved_stamp[m.0 as usize] != moved_epoch);
            orig_meta
                .controllers
                .retain(|c| self.split_moved_stamp[c.0 as usize] != moved_epoch);
            orig_meta.dirty_bridges = true;
            orig_meta.dirty_channels = true;
        }

        let moved_count = moved_nodes.len();
        let new_meta = GridMeta {
            members: moved_nodes,
            controllers: moved_controllers,
            dirty_channels: true,
            dirty_bridges: true,
            bridges: BTreeSet::new(),
        };
        self.grids.insert(new_gid, new_meta);

        self.events.push(GridEvent::GridCreated { grid: new_gid });
        self.events.push(GridEvent::GridSplit {
            original: gid,
            spawned: new_gid,
            moved_nodes: moved_count,
        });
        self.events.push(GridEvent::ChannelsChanged { grid: gid });
        self.events.push(GridEvent::ChannelsChanged { grid: new_gid });
        true
    }

    /// Connects two nodes via a `PowerOnly` edge (Quartz Fiber / Energy Acceptor) without merging grids.
    pub fn connect_power_only(&mut self, a: GridNodeId, b: GridNodeId) -> bool {
        if a == b || self.node(a).is_none() || self.node(b).is_none() {
            return false;
        }
        let ai = a.0 as usize;
        let bi = b.0 as usize;
        if self.power_adj[ai].contains(&b) {
            return false;
        }
        self.power_adj[ai].push(b);
        self.power_adj[bi].push(a);
        true
    }

    /// Removes a `PowerOnly` edge between `a` and `b`.
    pub fn disconnect_power_only(&mut self, a: GridNodeId, b: GridNodeId) -> bool {
        if a == b || self.node(a).is_none() || self.node(b).is_none() {
            return false;
        }
        let ai = a.0 as usize;
        let bi = b.0 as usize;
        let Some(pos_b) = self.power_adj[ai].iter().position(|&x| x == b) else {
            return false;
        };
        self.power_adj[ai].swap_remove(pos_b);
        if let Some(pos_a) = self.power_adj[bi].iter().position(|&x| x == a) {
            self.power_adj[bi].swap_remove(pos_a);
        }
        true
    }

    /// Updates a `ToggleBus` redstone powered state and connects/disconnects its candidate neighbors.
    pub fn set_toggle_bus_powered(
        &mut self,
        node_id: GridNodeId,
        powered: bool,
        potential_neighbors: &[GridNodeId],
    ) -> bool {
        let Some(node) = self.node_mut(node_id) else {
            return false;
        };
        let GridNodeKind::ToggleBus {
            inverted,
            powered: cur_powered,
        } = &mut node.kind
        else {
            return false;
        };
        if *cur_powered == powered {
            return false;
        }
        *cur_powered = powered;
        let conducting = *cur_powered ^ *inverted;

        if conducting {
            for &nb in potential_neighbors {
                self.connect(node_id, nb);
            }
        } else {
            let current_nbs = self.adj[node_id.0 as usize].clone();
            for nb in current_nbs {
                self.disconnect(node_id, nb);
            }
        }
        true
    }

    /// Runs iterative Tarjan bridge detection on `grid_id`, caches bridges, and returns sorted pairs.
    pub fn recompute_bridges(&mut self, grid_id: GridId) -> Vec<(GridNodeId, GridNodeId)> {
        let Some(members) = self.grids.get(&grid_id).map(|m| m.members.clone()) else {
            return Vec::new();
        };
        let n = members.len();
        if n <= 1 {
            if let Some(meta) = self.grids.get_mut(&grid_id) {
                meta.bridges.clear();
                meta.dirty_bridges = false;
            }
            return Vec::new();
        }

        let mut local_of = vec![u32::MAX; self.nodes.len()];
        for (li, &nid) in members.iter().enumerate() {
            local_of[nid.0 as usize] = li as u32;
        }

        let mut local_adj: Vec<Vec<u32>> = vec![Vec::new(); n];
        for (li, &nid) in members.iter().enumerate() {
            for &nb in &self.adj[nid.0 as usize] {
                let nb_l = local_of[nb.0 as usize];
                if nb_l != u32::MAX {
                    local_adj[li].push(nb_l);
                }
            }
        }

        let mut disc = vec![0u32; n];
        let mut low = vec![0u32; n];
        let mut parent = vec![u32::MAX; n];
        let mut timer = 0u32;
        let mut bridges = BTreeSet::new();
        let mut stack: Vec<(u32, usize)> = Vec::new();

        for start in 0..n {
            if disc[start] != 0 {
                continue;
            }
            timer += 1;
            disc[start] = timer;
            low[start] = timer;
            stack.push((start as u32, 0));

            while let Some((u, cursor)) = stack.last_mut() {
                let ui = *u as usize;
                if *cursor < local_adj[ui].len() {
                    let v = local_adj[ui][*cursor];
                    *cursor += 1;
                    if v == parent[ui] {
                        continue;
                    }
                    let vi = v as usize;
                    if disc[vi] == 0 {
                        parent[vi] = *u;
                        timer += 1;
                        disc[vi] = timer;
                        low[vi] = timer;
                        stack.push((v, 0));
                    } else {
                        low[ui] = low[ui].min(disc[vi]);
                    }
                } else {
                    let (finished, _) = stack.pop().expect("non-empty");
                    let fi = finished as usize;
                    let p = parent[fi];
                    if p != u32::MAX {
                        let pi = p as usize;
                        low[pi] = low[pi].min(low[fi]);
                        if low[fi] > disc[pi] {
                            bridges.insert(norm_edge(members[pi], members[fi]));
                        }
                    }
                }
            }
        }

        let result: Vec<(GridNodeId, GridNodeId)> = bridges.iter().copied().collect();
        if let Some(meta) = self.grids.get_mut(&grid_id) {
            meta.bridges = bridges;
            meta.dirty_bridges = false;
        }
        result
    }

    /// Returns all unique sorted [`GridId`]s sharing electrical power with `grid_id` via `Full` + `PowerOnly` bridges.
    pub fn power_connected_grids(&self, grid_id: GridId) -> Vec<GridId> {
        if !self.grids.contains_key(&grid_id) {
            return Vec::new();
        }
        let mut visited_grids = BTreeSet::new();
        let mut visited_nodes = vec![false; self.nodes.len()];
        let mut queue = VecDeque::new();

        visited_grids.insert(grid_id);
        if let Some(meta) = self.grids.get(&grid_id) {
            for &m in &meta.members {
                visited_nodes[m.0 as usize] = true;
                queue.push_back(m);
            }
        }

        while let Some(u) = queue.pop_front() {
            let ui = u.0 as usize;
            for &nb in self.adj[ui].iter().chain(self.power_adj[ui].iter()) {
                let nbi = nb.0 as usize;
                if !visited_nodes[nbi] {
                    visited_nodes[nbi] = true;
                    if let Some(node) = self.node(nb) {
                        if visited_grids.insert(node.grid_id)
                            && let Some(other_meta) = self.grids.get(&node.grid_id)
                        {
                            for &om in &other_meta.members {
                                let omi = om.0 as usize;
                                if !visited_nodes[omi] {
                                    visited_nodes[omi] = true;
                                    queue.push_back(om);
                                }
                            }
                        }
                    }
                    queue.push_back(nb);
                }
            }
        }

        visited_grids.into_iter().collect()
    }

    pub fn node(&self, id: GridNodeId) -> Option<&GridNode> {
        self.nodes.get(id.0 as usize).and_then(Option::as_ref)
    }

    pub fn node_mut(&mut self, id: GridNodeId) -> Option<&mut GridNode> {
        self.nodes.get_mut(id.0 as usize).and_then(Option::as_mut)
    }

    pub fn node_at(
        &self,
        dim: &DimensionId,
        pos: BlockPos,
        face: Option<Facing>,
    ) -> Option<GridNodeId> {
        self.spatial.get(&(dim.clone(), pos, face)).copied()
    }

    pub fn neighbors(&self, id: GridNodeId) -> &[GridNodeId] {
        self.adj.get(id.0 as usize).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn power_neighbors(&self, id: GridNodeId) -> &[GridNodeId] {
        self.power_adj
            .get(id.0 as usize)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn grid_members(&self, grid_id: GridId) -> &[GridNodeId] {
        self.grids
            .get(&grid_id)
            .map(|m| m.members.as_slice())
            .unwrap_or(&[])
    }

    pub fn grid_controllers(&self, grid_id: GridId) -> &[GridNodeId] {
        self.grids
            .get(&grid_id)
            .map(|m| m.controllers.as_slice())
            .unwrap_or(&[])
    }

    pub fn grid_ids(&self) -> Vec<GridId> {
        self.grids.keys().copied().collect()
    }

    pub fn is_dirty_channels(&self, grid_id: GridId) -> bool {
        self.grids.get(&grid_id).is_some_and(|m| m.dirty_channels)
    }

    pub fn clear_dirty_channels(&mut self, grid_id: GridId) {
        if let Some(meta) = self.grids.get_mut(&grid_id) {
            meta.dirty_channels = false;
        }
    }

    pub fn drain_events(&mut self) -> Vec<GridEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn network_status(&self, grid_id: GridId) -> Option<NetworkStatusSnapshot> {
        let meta = self.grids.get(&grid_id)?;
        let mut online_nodes = 0usize;
        let mut total_channels_used = 0u32;
        let mut idle_power_mae = 0u64;
        let mut per_kind_counts: BTreeMap<String, u32> = BTreeMap::new();

        for &nid in &meta.members {
            let Some(node) = self.node(nid) else {
                continue;
            };
            if node.active {
                online_nodes += 1;
            }
            if node.flags.contains(GridFlags::REQUIRE_CHANNEL) && node.assigned_channel {
                total_channels_used = total_channels_used.saturating_add(1);
            }
            idle_power_mae = idle_power_mae.saturating_add(node.idle_power_mae);
            *per_kind_counts
                .entry(node.kind.kind_label().to_owned())
                .or_insert(0) += 1;
        }

        Some(NetworkStatusSnapshot {
            grid_id,
            total_nodes: meta.members.len(),
            online_nodes,
            total_channels_used,
            idle_power_mae,
            power_connected_grids: self.power_connected_grids(grid_id),
            per_kind_counts,
        })
    }

    pub fn node_capacity(&self) -> usize {
        self.nodes.len()
    }
}
