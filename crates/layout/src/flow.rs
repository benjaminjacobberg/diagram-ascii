//! Flowchart layout: layered (Sugiyama-lite) drawing on a character grid.
//!
//! Everything is computed in a canonical top-down space (rank = row band,
//! order = column), then mapped to screen space for the diagram's direction.
//! [`layout_flow`] runs the phases in order, each a focused function below:
//! labels -> skip detection -> ranking -> sizing -> dummies -> ordering ->
//! refinement -> anchors -> waypoints -> channel assignment -> coordinates ->
//! segments -> containers -> normalization -> screen transform.

use std::collections::{BTreeMap, HashMap};

use diagram::{Direction, Endpoint, FlowDiagram, RecordSpec, Shape};
use diagram::error::Warnings;

use super::geom::{str_width, wrap_lines, Xform};
use super::{ContainerBox, EdgeRoute, FlowLayout, LayoutOpts, NodeBox, Rect, Segment, E, N, S, W};

/// Minimum free columns between neighbouring boxes in a rank.
const GAP: i32 = 3;

/// Lay out a flowchart by running the phases listed in the module docs, then
/// mapping the canonical result to screen space.
///
/// Recoverable problems — self-reference or empty-subgraph edges that cannot
/// be drawn, containers whose border would overlap unrelated nodes — are
/// appended to `warnings`.
pub fn layout_flow(fd: &FlowDiagram, opts: &LayoutOpts, warnings: &mut Warnings) -> FlowLayout {
    let n = fd.nodes.len();
    if n == 0 {
        return FlowLayout { width: 0, height: 0, nodes: Vec::new(), edges: Vec::new(), containers: Vec::new() };
    }

    let labels = wrap_labels(fd, opts.wrap);
    let members = container_members(fd);
    let (edge_items, pseudo_list) = edge_items(fd, n);
    let skipped = detect_edge_skips(fd, &members, warnings);

    let ranking = rank_nodes(fd, n, &edge_items, &skipped, &members, &pseudo_list);
    let side_counts = attach_side_counts(fd, &skipped, &ranking);
    let sizing = compute_sizing(fd, &labels, &side_counts);
    let (dummies, edge_dummies) = build_dummies(&edge_items, &skipped, &ranking, n);

    let mut order = build_order(n, &edge_items, &skipped, &edge_dummies, &dummies, &ranking, &sizing);
    refine_positions(fd, n, &mut order, &ranking.rank, &sizing);
    straighten_lanes(n, &mut order, &dummies, &sizing);
    let td_width = canonical_width(&order, &sizing);

    let mut node_rect = parametric_rects(n, &order, &sizing);
    let anchors = spread_anchors(fd, &skipped, &ranking, &node_rect, &members);
    let mut waypoints =
        build_waypoints(fd, &skipped, &ranking, &anchors, &dummies, &edge_dummies, &order);
    let channels = assign_channels(fd, &members, &ranking, &waypoints, &order, &sizing);

    let (td_height, extents) =
        place_on_bands(fd, &mut node_rect, &members, &ranking, &order, &sizing, &channels.band_top);

    let routes = Routes {
        ranking: &ranking,
        dummies: &dummies,
        order: &order,
        sizing: &sizing,
        channels: &channels,
        extents: &extents,
    };
    let mut geom = build_segments(fd, &routes, &waypoints);
    add_same_rank_edges(fd, &skipped, &routes, &node_rect, &mut geom, &mut waypoints);
    let containers = build_containers(fd, &members, &node_rect, warnings);
    let mut tdl = TdLayout { fd, labels, node_rect, containers, geom, waypoints };
    tdl.normalize();

    tdl.to_screen(td_width, td_height)
}

/// Wrapped label lines per node. Record labels (class boxes) are member
/// lists: never wrapped.
fn wrap_labels(fd: &FlowDiagram, wrap: Option<usize>) -> Vec<Vec<String>> {
    fd.nodes
        .iter()
        .map(|nd| {
            if nd.record.is_some() {
                nd.label.clone()
            } else {
                wrap_lines(&nd.label, wrap)
            }
        })
        .collect()
}

/// Members per subgraph (node indices in declaration order).
fn container_members(fd: &FlowDiagram) -> Vec<Vec<usize>> {
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); fd.subgraphs.len()];
    for (i, nd) in fd.nodes.iter().enumerate() {
        if let Some(p) = nd.parent {
            members[p].push(i);
        }
    }
    members
}

/// Item index per edge endpoint: nodes keep their index; each subgraph used
/// as an endpoint gets one pseudo item past the node range. Returns the
/// `(source, target)` item pair per edge plus the pseudo items' subgraph
/// indices in claim order.
fn edge_items(fd: &FlowDiagram, n: usize) -> (Vec<(usize, usize)>, Vec<usize>) {
    let mut pseudo_map: HashMap<usize, usize> = HashMap::new();
    let mut pseudo_list: Vec<usize> = Vec::new();
    let mut items = Vec::with_capacity(fd.edges.len());
    for e in &fd.edges {
        let s = match &e.from {
            Endpoint::Node(id) => fd.node_index(&id.0).expect("edge references unknown node"),
            Endpoint::Subgraph(si) => pseudo_item(*si, n, &mut pseudo_map, &mut pseudo_list),
        };
        let t = match &e.to {
            Endpoint::Node(id) => fd.node_index(&id.0).expect("edge references unknown node"),
            Endpoint::Subgraph(si) => pseudo_item(*si, n, &mut pseudo_map, &mut pseudo_list),
        };
        items.push((s, t));
    }
    (items, pseudo_list)
}

fn pseudo_item(
    sgi: usize,
    n: usize,
    pseudo_map: &mut HashMap<usize, usize>,
    pseudo_list: &mut Vec<usize>,
) -> usize {
    *pseudo_map.entry(sgi).or_insert_with(|| {
        pseudo_list.push(sgi);
        n + pseudo_list.len() - 1
    })
}

/// Edges that do not participate in layout: self-loops, container/member
/// self-references, and edges anchored to empty subgraphs.
fn detect_edge_skips(fd: &FlowDiagram, members: &[Vec<usize>], warnings: &mut Warnings) -> Vec<bool> {
    let mut skipped = vec![false; fd.edges.len()];
    for (ei, e) in fd.edges.iter().enumerate() {
        let (s, t) = (&e.from, &e.to);
        let skip = match (s, t) {
            (Endpoint::Node(a), Endpoint::Node(b)) => a == b,
            (Endpoint::Subgraph(sa), Endpoint::Node(b)) => {
                fd.nodes[fd.node_index(&b.0).unwrap()].parent == Some(*sa)
            }
            (Endpoint::Node(a), Endpoint::Subgraph(sb)) => {
                fd.nodes[fd.node_index(&a.0).unwrap()].parent == Some(*sb)
            }
            (Endpoint::Subgraph(sa), Endpoint::Subgraph(sb)) => sa == sb,
        };
        if skip {
            skipped[ei] = true;
            warnings.push(format!("edge {} is a self-reference; not drawn", ei + 1));
        }
        // Empty subgraph endpoints cannot be anchored.
        for ep in [s, t] {
            if let Endpoint::Subgraph(si) = ep
                && members[*si].is_empty() {
                    skipped[ei] = true;
                    warnings.push(format!(
                        "subgraph '{}' is empty; edge {} is not drawn",
                        fd.subgraphs[*si].id.as_ref().map(|i| i.0.as_str()).unwrap_or("?"),
                        ei + 1
                    ));
                }
        }
    }
    skipped
}

/// Vertical order in the canonical top-down space.
struct Ranking {
    /// Rank per node.
    rank: Vec<i32>,
    /// Entry band per subgraph (its topmost member's rank), indexed by
    /// subgraph.
    rank_in: Vec<i32>,
    /// Exit band per subgraph (its bottommost member's rank), indexed by
    /// subgraph.
    rank_out: Vec<i32>,
    /// Pseudo item ordinal -> subgraph index.
    pseudo_sg: Vec<usize>,
}

impl Ranking {
    /// Rank at which an edge leaves item `item` (node index or pseudo item
    /// ordinal; a container is left at its bottommost member's band).
    fn leaving(&self, item: usize, n: usize) -> i32 {
        if item < n {
            self.rank[item]
        } else {
            self.rank_out[self.pseudo_sg[item - n]]
        }
    }

    /// Rank at which an edge enters item `item`.
    fn entering(&self, item: usize, n: usize) -> i32 {
        if item < n {
            self.rank[item]
        } else {
            self.rank_in[self.pseudo_sg[item - n]]
        }
    }

    /// Leaving rank of an edge endpoint.
    fn of_endpoint(&self, ep: &Endpoint, fd: &FlowDiagram) -> i32 {
        match ep {
            Endpoint::Node(id) => self.rank[fd.node_index(&id.0).unwrap()],
            Endpoint::Subgraph(si) => self.rank_out[*si],
        }
    }

    /// Entering rank of an edge endpoint.
    fn of_endpoint_in(&self, ep: &Endpoint, fd: &FlowDiagram) -> i32 {
        match ep {
            Endpoint::Node(id) => self.rank[fd.node_index(&id.0).unwrap()],
            Endpoint::Subgraph(si) => self.rank_in[*si],
        }
    }
}

/// Longest-path ranking over node-to-node edges (back edges excluded via DFS
/// cycle detection), then container-outgoing constraints propagated to a
/// fixpoint.
fn rank_nodes(
    fd: &FlowDiagram,
    n: usize,
    edge_items: &[(usize, usize)],
    skipped: &[bool],
    members: &[Vec<usize>],
    pseudo_list: &[usize],
) -> Ranking {
    // Node-to-node edges, with back edges excluded (DFS cycle detection).
    let mut adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n]; // (to, edge idx)
    for (ei, &(s, t)) in edge_items.iter().enumerate() {
        if skipped[ei] {
            continue;
        }
        if s < n && t < n && s != t {
            adj[s].push((t, ei));
        }
    }
    let mut color = vec![0u8; n]; // 0 white, 1 gray, 2 black
    let mut is_back = vec![false; fd.edges.len()];
    for start in 0..n {
        if color[start] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        color[start] = 1;
        while let Some(&mut (v, ref mut ci)) = stack.last_mut() {
            if *ci < adj[v].len() {
                let (w, ei) = adj[v][*ci];
                *ci += 1;
                match color[w] {
                    0 => {
                        color[w] = 1;
                        stack.push((w, 0));
                    }
                    1 => is_back[ei] = true,
                    _ => {}
                }
            } else {
                color[v] = 2;
                stack.pop();
            }
        }
    }
    let rank_pairs: Vec<(usize, usize)> = (0..fd.edges.len())
        .filter(|&ei| !skipped[ei] && !is_back[ei])
        .filter(|&ei| edge_items[ei].0 < n && edge_items[ei].1 < n)
        .map(|ei| (edge_items[ei].0, edge_items[ei].1))
        .collect();

    let mut rank = vec![0i32; n];
    {
        let mut indeg = vec![0usize; n];
        let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
        for &(a, b) in &rank_pairs {
            out[a].push(b);
            indeg[b] += 1;
        }
        let mut queue: std::collections::VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
        while let Some(v) = queue.pop_front() {
            for &w in &out[v] {
                if rank[w] < rank[v] + 1 {
                    rank[w] = rank[v] + 1;
                }
                indeg[w] -= 1;
                if indeg[w] == 0 {
                    queue.push_back(w);
                }
            }
        }
    }

    // Container-outgoing bounds: an edge leaving a container pushes its
    // targets below the container's deepest member; an edge between two
    // containers pushes every member of the target below the source's
    // deepest member.
    for _ in 0..50 {
        let mut changed = false;
        for (ei, &(s, t)) in edge_items.iter().enumerate() {
            if skipped[ei] {
                continue;
            }
            if s >= n && t < n {
                let sgi = pseudo_list[s - n];
                if members[sgi].is_empty() {
                    continue;
                }
                let maxm = members[sgi].iter().map(|&m| rank[m]).max().unwrap();
                if rank[t] < maxm + 1 {
                    rank[t] = maxm + 1;
                    changed = true;
                }
            } else if s >= n && t >= n {
                let sgi = pseudo_list[s - n];
                let dgi = pseudo_list[t - n];
                if members[sgi].is_empty() || members[dgi].is_empty() {
                    continue;
                }
                let maxm = members[sgi].iter().map(|&m| rank[m]).max().unwrap();
                for &m in &members[dgi] {
                    if rank[m] < maxm + 1 {
                        rank[m] = maxm + 1;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
        loop {
            let mut c2 = false;
            for &(a, b) in &rank_pairs {
                if rank[b] < rank[a] + 1 {
                    rank[b] = rank[a] + 1;
                    c2 = true;
                }
            }
            if !c2 {
                break;
            }
        }
    }

    // Pseudo ranks: containers are entered at their topmost member's band and
    // left at their bottommost member's band. Indexed by subgraph so every
    // read site (`rank_out[sgi]`) agrees regardless of claim order.
    let rank_in: Vec<i32> = (0..fd.subgraphs.len())
        .map(|sgi| members[sgi].iter().map(|&m| rank[m]).min().unwrap_or(0))
        .collect();
    let rank_out: Vec<i32> = (0..fd.subgraphs.len())
        .map(|sgi| members[sgi].iter().map(|&m| rank[m]).max().unwrap_or(0))
        .collect();

    Ranking { rank, rank_in, rank_out, pseudo_sg: pseudo_list.to_vec() }
}

/// Box sizes in screen space plus which axis is the canonical order axis.
/// For LR/RL the axes swap so boxes keep their label-sized shape on screen
/// (the transpose at the end maps them back).
struct Sizing {
    /// Screen-space `(w, h)` per node.
    sizes: Vec<(usize, usize)>,
    /// LR/RL: the canonical order axis runs down the screen.
    sideways: bool,
    /// Node count (items at or past this index are pseudo items of width 1).
    n: usize,
}

impl Sizing {
    /// Size along the canonical order axis.
    fn order_size(&self, item: usize) -> i32 {
        if item < self.n {
            let (w, h) = self.sizes[item];
            if self.sideways {
                h as i32
            } else {
                w as i32
            }
        } else {
            1
        }
    }

    /// Size along the canonical rank axis.
    fn rank_size(&self, item: usize) -> i32 {
        if item < self.n {
            let (w, h) = self.sizes[item];
            if self.sideways {
                w as i32
            } else {
                h as i32
            }
        } else {
            1
        }
    }
}

/// Edge attachment counts per node side `(south, north)`: nodes need enough
/// interior columns to spread the edges attaching to their north/south sides.
fn attach_side_counts(fd: &FlowDiagram, skipped: &[bool], ranking: &Ranking) -> Vec<(usize, usize)> {
    let n = fd.nodes.len();
    let mut side_count: Vec<(usize, usize)> = vec![(0, 0); n];
    for (ei, e) in fd.edges.iter().enumerate() {
        if skipped[ei] {
            continue;
        }
        let rs = ranking.of_endpoint(&e.from, fd);
        let rt = ranking.of_endpoint_in(&e.to, fd);
        if rs == rt {
            continue;
        }
        if let Endpoint::Node(id) = &e.from {
            let i = fd.node_index(&id.0).unwrap();
            if rt > rs {
                side_count[i].0 += 1;
            } else {
                side_count[i].1 += 1;
            }
        }
        if let Endpoint::Node(id) = &e.to {
            let i = fd.node_index(&id.0).unwrap();
            if rt > rs {
                side_count[i].1 += 1;
            } else {
                side_count[i].0 += 1;
            }
        }
    }
    side_count
}

fn compute_sizing(fd: &FlowDiagram, labels: &[Vec<String>], side_counts: &[(usize, usize)]) -> Sizing {
    // In the parametric space the order axis carries `order_size` and the
    // rank axis `rank_size`; for LR/RL they swap so boxes keep their
    // label-sized shape on screen (the transpose then maps them correctly).
    let sideways = matches!(fd.direction, Direction::Lr | Direction::Rl);
    let sizes: Vec<(usize, usize)> = labels
        .iter()
        .zip(&fd.nodes)
        .enumerate()
        .map(|(i, (l, nd))| {
            let (w, h) = node_size(l, nd.shape, nd.record.as_ref());
            let need = side_counts[i].0.max(side_counts[i].1).max(1);
            if sideways {
                (w, h.max(need + 2))
            } else {
                (w.max(need + 2), h)
            }
        })
        .collect();
    Sizing { sizes, sideways, n: fd.nodes.len() }
}

/// One pseudo item per intermediate rank of a multi-rank edge, reserving the
/// edge's lane during ordering (upward edges included).
struct Dummy {
    edge: usize,
    rank: i32,
}

fn build_dummies(
    edge_items: &[(usize, usize)],
    skipped: &[bool],
    ranking: &Ranking,
    n: usize,
) -> (Vec<Dummy>, Vec<Vec<usize>>) {
    let mut dummies: Vec<Dummy> = Vec::new();
    let mut edge_dummies: Vec<Vec<usize>> = vec![Vec::new(); edge_items.len()];
    for (ei, &(s, t)) in edge_items.iter().enumerate() {
        if skipped[ei] {
            continue;
        }
        let rs = ranking.leaving(s, n);
        let rt = ranking.entering(t, n);
        let (lo, hi) = (rs.min(rt), rs.max(rt));
        for r in lo + 1..hi {
            dummies.push(Dummy { edge: ei, rank: r });
            edge_dummies[ei].push(dummies.len() - 1);
        }
    }
    (dummies, edge_dummies)
}

/// Horizontal order in the canonical space: items grouped per rank and their
/// x positions along the order axis.
struct Order {
    /// Item indices per rank, in draw order.
    rank_lists: Vec<Vec<usize>>,
    position: Vec<i32>,
    /// Ordering adjacency: consecutive waypoints of each edge chain.
    neighbors: Vec<Vec<usize>>,
    max_rank: i32,
}

/// Rank of any item (node or dummy).
fn item_rank(item: usize, n: usize, rank: &[i32], dummies: &[Dummy]) -> i32 {
    if item < n {
        rank[item]
    } else {
        dummies[item - n].rank
    }
}

fn build_order(
    n: usize,
    edge_items: &[(usize, usize)],
    skipped: &[bool],
    edge_dummies: &[Vec<usize>],
    dummies: &[Dummy],
    ranking: &Ranking,
    sizing: &Sizing,
) -> Order {
    // Ordering-adjacency: consecutive waypoints of each edge chain.
    let total_items = n + dummies.len();
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); total_items];
    for (ei, &(s, t)) in edge_items.iter().enumerate() {
        if skipped[ei] {
            continue;
        }
        let ds = &edge_dummies[ei];
        // chain items that exist in rank lists: skip pseudo endpoints
        let mut chain: Vec<usize> = Vec::new();
        if s < n {
            chain.push(s);
        }
        chain.extend(ds.iter().map(|&d| n + d));
        if t < n {
            chain.push(t);
        }
        for w in chain.windows(2) {
            neighbors[w[0]].push(w[1]);
            neighbors[w[1]].push(w[0]);
        }
    }

    let max_rank = (0..total_items)
        .map(|i| item_rank(i, n, &ranking.rank, dummies))
        .max()
        .unwrap_or(0);

    let mut rank_lists: Vec<Vec<usize>> = vec![Vec::new(); (max_rank + 1) as usize];
    for i in 0..n {
        rank_lists[ranking.rank[i] as usize].push(i);
    }
    for (d, di) in dummies.iter().enumerate() {
        rank_lists[di.rank as usize].push(n + d);
    }
    let mut position = vec![0i32; total_items];
    {
        for r in 0..=max_rank {
            let list = &rank_lists[r as usize];
            let mut acc = 0i32;
            for (i, &item) in list.iter().enumerate() {
                let xl = if i == 0 { 0 } else { acc };
                position[item] = xl + sizing.order_size(item) / 2;
                acc = xl + sizing.order_size(item) + GAP;
            }
        }
    }
    for sweep in 0..4 {
        let down = sweep % 2 == 0;
        let ranks: Vec<i32> = if down { (0..=max_rank).collect() } else { (0..=max_rank).rev().collect() };
        for r in ranks {
            let other = if down { r - 1 } else { r + 1 };
            if other < 0 || other > max_rank {
                continue;
            }
            let list = &rank_lists[r as usize];
            let mut keyed: Vec<(f64, usize, usize)> = Vec::with_capacity(list.len());
            for (pos, &item) in list.iter().enumerate() {
                let ns: Vec<f64> = neighbors[item]
                    .iter()
                    .filter(|&&nb| item_rank(nb, n, &ranking.rank, dummies) == other)
                    .map(|&nb| position[nb] as f64)
                    .collect();
                let bc = if ns.is_empty() { pos as f64 } else { ns.iter().sum::<f64>() / ns.len() as f64 };
                keyed.push((bc, pos, item));
            }
            keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.cmp(&b.1)));
            rank_lists[r as usize] = keyed.into_iter().map(|(_, _, i)| i).collect();
            // recompute positions for this rank
            let mut acc = 0i32;
            for (i, &item) in rank_lists[r as usize].iter().enumerate() {
                let xl = if i == 0 { 0 } else { acc };
                position[item] = xl + sizing.order_size(item) / 2;
                acc = xl + sizing.order_size(item) + GAP;
            }
        }
    }
    // Final positions from final lists.
    for r in 0..=max_rank {
        let mut acc = 0i32;
        for (i, &item) in rank_lists[r as usize].iter().enumerate() {
            let xl = if i == 0 { 0 } else { acc };
            position[item] = xl + sizing.order_size(item) / 2;
            acc = xl + sizing.order_size(item) + GAP;
        }
    }

    Order { rank_lists, position, neighbors, max_rank }
}

/// Coordinate refinement: pull each item toward the average position of
/// its neighbours (children under parents, dummy lanes aligned), packing
/// each rank left-to-right without overlaps. Alternating the rank
/// traversal direction lets parents follow children too; the greedy
/// placement itself always runs left-to-right so passes converge instead
/// of oscillating. Non-members are also pushed out of container x-spans
/// so container borders do not end up enclosing unrelated nodes.
fn refine_positions(
    fd: &FlowDiagram,
    n: usize,
    order: &mut Order,
    rank: &[i32],
    sizing: &Sizing,
) {
    // Node sets per container subtree (members + nested descendants), plus
    // the rank range the container occupies.
    let subtree: Vec<std::collections::HashSet<usize>> = (0..fd.subgraphs.len())
        .map(|sgi| {
            let mut set = std::collections::HashSet::new();
            for (i, nd) in fd.nodes.iter().enumerate() {
                let mut p = nd.parent;
                while let Some(pp) = p {
                    if pp == sgi {
                        set.insert(i);
                        break;
                    }
                    p = fd.subgraphs[pp].parent;
                }
            }
            set
        })
        .collect();
    let rank_range: Vec<(i32, i32)> = subtree
        .iter()
        .map(|set| {
            let mut lo = i32::MAX;
            let mut hi = i32::MIN;
            for &m in set {
                lo = lo.min(rank[m]);
                hi = hi.max(rank[m]);
            }
            (lo, hi)
        })
        .collect();

    let Order { rank_lists, position, neighbors, max_rank } = order;
    let rank_lists = &*rank_lists;
    let position = &mut *position;
    let neighbors = &*neighbors;
    let max_rank = *max_rank;

    for pass in 0..8 {
        let down = pass % 2 == 0;
        let ranks: Vec<i32> = if down {
            (0..=max_rank).collect()
        } else {
            (0..=max_rank).rev().collect()
        };
        for r in ranks {
            let list = &rank_lists[r as usize];
            if list.is_empty() {
                continue;
            }
            let mut desired: Vec<i32> = list
                .iter()
                .map(|&item| {
                    let ns: Vec<i32> = neighbors[item].iter().map(|&nb| position[nb]).collect();
                    if ns.is_empty() {
                        position[item]
                    } else {
                        ns.iter().sum::<i32>() / ns.len() as i32
                    }
                })
                .collect();
            // Push non-members out of container x-spans (span from the
            // members' current positions, with one GAP of clearance).
            for (sgi, set) in subtree.iter().enumerate() {
                // Only containers spanning this item's rank can collide with
                // it (a container's box occupies its members' rank range).
                let (rlo, rhi) = rank_range[sgi];
                // The container rect spans the union of all member x-ranges.
                let mut lo = i32::MAX;
                let mut hi = i32::MIN;
                for &m in set {
                    lo = lo.min(position[m] - sizing.order_size(m) / 2);
                    hi = hi.max(position[m] + (sizing.order_size(m) - 1) / 2);
                }
                if lo > hi {
                    continue;
                }
                let (lo, hi) = (lo - GAP, hi + GAP);
                for (i, &item) in list.iter().enumerate() {
                    if item >= n {
                        continue; // dummies may lane through
                    }
                    if item < n && set.contains(&item) {
                        continue;
                    }
                    let item_rank = rank[item];
                    if item_rank < rlo || item_rank > rhi {
                        continue;
                    }
                    let w = sizing.order_size(item);
                    let il = desired[i] - w / 2;
                    let ih = desired[i] + (w - 1) / 2;
                    if il > hi || ih < lo {
                        continue;
                    }
                    // Overlapping: exit on the nearer side.
                    let left_exit = lo - (w + 1) / 2;
                    let right_exit = hi + (w + 1) / 2;
                    desired[i] = if (desired[i] - left_exit).abs() <= (right_exit - desired[i]).abs() {
                        left_exit
                    } else {
                        right_exit
                    };
                }
            }
            let mut cursor = 0i32;
            for (i, &item) in list.iter().enumerate() {
                let w = sizing.order_size(item);
                // Damped move toward the desired position: dummy lanes forced
                // sideways by packing otherwise ratchet the whole layout
                // rightward pass after pass.
                let cur = position[item];
                let target = desired[i] - w / 2;
                let x = (cur + (target - cur).div_euclid(2)).max(cursor);
                position[item] = x + w / 2;
                cursor = x + w + GAP;
            }
        }
        // Re-normalize so drift does not accumulate into huge coordinates.
        let min_x = (0..position.len()).map(|i| position[i] - sizing.order_size(i) / 2).min().unwrap_or(0);
        if min_x > 0 {
            for p in position.iter_mut() {
                *p -= min_x;
            }
        }
    }
    // Normalize so nothing sits left of x=0.
    let min_x = (0..position.len()).map(|i| position[i] - sizing.order_size(i) / 2).min().unwrap_or(0);
    if min_x < 0 {
        for p in position.iter_mut() {
            *p -= min_x;
        }
    }
}

/// Straighten dummy lanes: all dummies of one edge share a column where
/// possible (removes 1-cell jogs left by the refinement passes). Try the
/// average column first, then nearby columns; a lane needs one clear cell
/// on each side of every item in its ranks.
fn straighten_lanes(n: usize, order: &mut Order, dummies: &[Dummy], sizing: &Sizing) {
    let Order { rank_lists, position, .. } = order;
    let rank_lists = &*rank_lists;
    let position = &mut *position;
    // BTreeMap (not HashMap): the groups interact — an earlier group's
    // chosen lane shifts the positions later groups search against — so
    // iteration order must be deterministic (by edge index) for stable
    // output.
    let mut by_edge: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (d, di) in dummies.iter().enumerate() {
        by_edge.entry(di.edge).or_default().push(d);
    }
    for ds in by_edge.values() {
        if ds.len() < 2 {
            continue;
        }
        let avg: i32 = ds.iter().map(|&d| position[n + d]).sum::<i32>() / ds.len() as i32;
        let mut chosen: Option<i32> = None;
        'search: for off in [0, -1, 1, -2, 2, -3, 3, -4, 4, -6, 6, -8, 8] {
            let col = avg + off;
            for &d in ds.iter() {
                let r = dummies[d].rank as usize;
                for &other in rank_lists[r].iter() {
                    if other == n + d {
                        continue;
                    }
                    let ow = sizing.order_size(other);
                    let ol = position[other] - ow / 2;
                    let or_ = position[other] + (ow - 1) / 2;
                    // One clear cell between the lane and the item.
                    if col - 1 <= or_ && col + 1 >= ol {
                        continue 'search;
                    }
                }
            }
            chosen = Some(col);
            break;
        }
        if let Some(col) = chosen {
            for &d in ds.iter() {
                position[n + d] = col;
            }
        }
    }
}

/// Canonical x extents: the widest rank determines the top-down width.
fn canonical_width(order: &Order, sizing: &Sizing) -> usize {
    let mut td_width = 1usize;
    for r in 0..=order.max_rank {
        if let Some(&last) = order.rank_lists[r as usize].last() {
            let xl = order.position[last] - sizing.order_size(last) / 2;
            td_width = td_width.max((xl + sizing.order_size(last)) as usize);
        }
    }
    td_width
}

/// Parametric rects (y filled after band heights are known): x spans the
/// order axis, y the rank axis. For LR/RL the transpose at the end maps
/// these to on-screen w/h.
fn parametric_rects(n: usize, order: &Order, sizing: &Sizing) -> Vec<Rect> {
    (0..n)
        .map(|i| Rect {
            x: order.position[i] - sizing.order_size(i) / 2,
            y: 0,
            w: sizing.order_size(i) as usize,
            h: sizing.rank_size(i) as usize,
        })
        .collect()
}

/// Which side of a box/container an edge attaches to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Side {
    N,
    S,
}

/// Anchor-spread groups, keyed by (item, side).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum GroupKey {
    Node(usize, Side),
    Sg(usize, Side),
}

/// Spread multiple edges attaching to the same node/container side across
/// that side's span. Keyed by `(edge index, endpoint: 0 = source, 1 = target)`.
fn spread_anchors(
    fd: &FlowDiagram,
    skipped: &[bool],
    ranking: &Ranking,
    node_rect: &[Rect],
    members: &[Vec<usize>],
) -> HashMap<(usize, usize), i32> {
    let mut anchor_x: HashMap<(usize, usize), i32> = HashMap::new();

    // Build groups in edge order.
    let mut groups: Vec<(GroupKey, Vec<(usize, usize)>)> = Vec::new(); // key -> [(edge, end)]
    let mut group_index: HashMap<GroupKey, usize> = HashMap::new();
    for (ei, e) in fd.edges.iter().enumerate() {
        if skipped[ei] {
            continue;
        }
        let rs = ranking.of_endpoint(&e.from, fd);
        let rt = ranking.of_endpoint_in(&e.to, fd);
        if rs == rt {
            continue; // same-rank edges use E/W sides
        }
        let src_side = if rt > rs { Side::S } else { Side::N };
        let dst_side = if rt > rs { Side::N } else { Side::S };
        for (end, ep, side) in [(0usize, &e.from, src_side), (1usize, &e.to, dst_side)] {
            let gk = match ep {
                Endpoint::Node(id) => GroupKey::Node(fd.node_index(&id.0).unwrap(), side),
                Endpoint::Subgraph(si) => GroupKey::Sg(*si, side),
            };
            let gi = *group_index.entry(gk).or_insert_with(|| {
                groups.push((gk, Vec::new()));
                groups.len() - 1
            });
            groups[gi].1.push((ei, end));
        }
    }
    for (gk, members_) in &groups {
        let k = members_.len();
        match *gk {
            GroupKey::Node(i, _side) => {
                let r = &node_rect[i];
                if k == 1 {
                    anchor_x.insert((members_[0].0, members_[0].1), r.x + r.w as i32 / 2);
                } else {
                    let lo = r.x + 1;
                    let hi = r.x1() - 1;
                    let span = hi - lo;
                    for (j, &(ei, end)) in members_.iter().enumerate() {
                        let col = if span == 0 { lo } else { lo + j as i32 * span / (k as i32 - 1) };
                        anchor_x.insert((ei, end), col);
                    }
                }
            }
            GroupKey::Sg(sgi, _side) => {
                // Container N/S anchors spread around the container centre.
                let (lo, hi) = container_x_extent(sgi, members, node_rect, fd);
                let ccx = (lo + hi) / 2;
                for (j, &(ei, end)) in members_.iter().enumerate() {
                    let col = ccx + j as i32 - (k as i32 - 1) / 2;
                    anchor_x.insert((ei, end), col);
                }
            }
        }
    }
    anchor_x
}

/// A waypoint on an edge's route chain: its rank band, order-axis column,
/// and what it attaches to.
#[derive(Clone, Copy)]
enum WpKind {
    NodeS(usize),
    NodeN(usize),
    SgN(usize),
    SgS(usize),
    Dummy(usize),
}

#[derive(Clone, Copy)]
struct Wp {
    rank: i32,
    x: i32,
    kind: WpKind,
}

/// Per-edge route chains and arrow directions in canonical space.
struct Waypoints {
    wps: Vec<Vec<Wp>>,
    same_rank: Vec<bool>,
    /// Direction the head/tail arrow points, in canonical space.
    head_dir: Vec<(i32, i32)>,
    tail_dir: Vec<(i32, i32)>,
}

fn build_waypoints(
    fd: &FlowDiagram,
    skipped: &[bool],
    ranking: &Ranking,
    anchors: &HashMap<(usize, usize), i32>,
    dummies: &[Dummy],
    edge_dummies: &[Vec<usize>],
    order: &Order,
) -> Waypoints {
    let n = fd.nodes.len();
    let mut wps: Vec<Vec<Wp>> = (0..fd.edges.len()).map(|_| Vec::new()).collect();
    let mut same_rank: Vec<bool> = vec![false; fd.edges.len()];
    let mut head_dir: Vec<(i32, i32)> = vec![(0, 1); fd.edges.len()];
    let mut tail_dir: Vec<(i32, i32)> = vec![(0, -1); fd.edges.len()];
    for (ei, e) in fd.edges.iter().enumerate() {
        if skipped[ei] {
            continue;
        }
        let (src, dst) = (&e.from, &e.to);
        let rs = ranking.of_endpoint(src, fd);
        let rt = ranking.of_endpoint_in(dst, fd);
        if rs == rt {
            same_rank[ei] = true;
            continue;
        }
        let mut chain: Vec<Wp> = Vec::new();
        // source anchor
        let sx = *anchors.get(&(ei, 0)).expect("anchor");
        let s_side_s = rt > rs;
        match src {
            Endpoint::Node(id) => {
                let i = fd.node_index(&id.0).unwrap();
                chain.push(Wp { rank: rs, x: sx, kind: if s_side_s { WpKind::NodeS(i) } else { WpKind::NodeN(i) } });
            }
            Endpoint::Subgraph(si) => {
                chain.push(Wp { rank: rs, x: sx, kind: if s_side_s { WpKind::SgS(*si) } else { WpKind::SgN(*si) } });
            }
        }
        // dummies in rank order between lo and hi
        let mut ds_sorted: Vec<usize> = edge_dummies[ei].clone();
        ds_sorted.sort_by_key(|&d| dummies[d].rank);
        let dummy_wps: Vec<Wp> = ds_sorted
            .iter()
            .map(|&d| Wp { rank: dummies[d].rank, x: order.position[n + d], kind: WpKind::Dummy(d) })
            .collect();
        // For downward edges the chain runs source -> dummies(asc) -> target.
        // For upward edges dummies still sit between lo and hi; traversal goes
        // source(high) -> dummies(desc) -> target(low).
        if rt > rs {
            chain.extend(dummy_wps);
        } else {
            chain.extend(dummy_wps.into_iter().rev());
        }
        // target anchor
        let tx = *anchors.get(&(ei, 1)).expect("anchor");
        match dst {
            Endpoint::Node(id) => {
                let i = fd.node_index(&id.0).unwrap();
                chain.push(Wp { rank: rt, x: tx, kind: if rt > rs { WpKind::NodeN(i) } else { WpKind::NodeS(i) } });
            }
            Endpoint::Subgraph(si) => {
                chain.push(Wp { rank: rt, x: tx, kind: if rt > rs { WpKind::SgN(*si) } else { WpKind::SgS(*si) } });
            }
        }
        wps[ei] = chain;
        // Vertical approach: the head points into the target box, the tail
        // arrow back into the source box.
        if rt > rs {
            head_dir[ei] = (0, 1);
            tail_dir[ei] = (0, -1);
        } else {
            head_dir[ei] = (0, -1);
            tail_dir[ei] = (0, 1);
        }
    }
    Waypoints { wps, same_rank, head_dir, tail_dir }
}

/// One hop of an edge chain between two adjacent waypoints in a rank band.
struct Hop {
    edge: usize,
    x_from: i32,
    x_to: i32,
    rel_row: Option<usize>,
    /// Label width when this hop's edge is labeled and purely vertical:
    /// the edge gets a private channel row with room for the label
    /// beside the line.
    label_w: i32,
}

/// Channel rows per rank band: which row each hop's horizontal run occupies,
/// and where each band starts vertically.
struct Channels {
    hops_by_band: Vec<Vec<Hop>>,
    band_top: Vec<i32>,
}

fn assign_channels(
    fd: &FlowDiagram,
    members: &[Vec<usize>],
    ranking: &Ranking,
    waypoints: &Waypoints,
    order: &Order,
    sizing: &Sizing,
) -> Channels {
    let n = fd.nodes.len();
    let mut hops_by_band: Vec<Vec<Hop>> = (0..(order.max_rank + 1) as usize).map(|_| Vec::new()).collect();
    for (ei, wps) in waypoints.wps.iter().enumerate() {
        for w in wps.windows(2) {
            let band = w[0].rank.min(w[1].rank);
            let label_w = fd.edges[ei]
                .label
                .as_ref()
                .map(|l| l.iter().map(|line| str_width(line)).max().unwrap_or(0))
                .unwrap_or(0);
            hops_by_band[band as usize].push(Hop {
                edge: ei,
                x_from: w[0].x,
                x_to: w[1].x,
                rel_row: None,
                label_w: label_w as i32,
            });
        }
    }

    let mut band_top = vec![0i32; (order.max_rank + 2) as usize];
    {
        let max_h: Vec<i32> = (0..=order.max_rank)
            .map(|r| {
                order.rank_lists[r as usize]
                    .iter()
                    .filter(|&&i| i < n)
                    .map(|&i| sizing.rank_size(i))
                    .max()
                    .unwrap_or(1)
                    .max(1)
            })
            .collect();
        for b in 0..order.max_rank {
            // A container whose members end in this band draws its bottom
            // border on this band's first channel row; a titled container
            // starting in the next band draws its title on this band's
            // second-to-last channel row. No route or label may run along
            // either.
            let border_here = fd.subgraphs.iter().enumerate().any(|(sgi, _)| {
                !members[sgi].is_empty()
                    && members[sgi].iter().map(|&m| ranking.rank[m]).max() == Some(b)
            });
            let titled_below = b < order.max_rank
                && fd.subgraphs.iter().enumerate().any(|(sgi, sg)| {
                    sg.title.as_ref().is_some_and(|t| !t.is_empty())
                        && members[sgi].iter().map(|&m| ranking.rank[m]).min() == Some(b + 1)
                });
            let row_start = band_top[b as usize] + max_h[b as usize];
            let mut row_intervals: Vec<Vec<(i32, i32)>> = Vec::new();
            for hop in &mut hops_by_band[b as usize] {
                if hop.x_from == hop.x_to {
                    // Pure vertical: no route row needed, but a labeled edge
                    // reserves a private row so its label can sit beside the
                    // line without colliding.
                    if hop.label_w > 0 {
                        let (lo, hi) = (hop.x_from - 1, hop.x_from + hop.label_w + 2);
                        let mut rr = if border_here { 1 } else { 0 };
                        loop {
                            let free = match row_intervals.get(rr) {
                                None => true,
                                Some(intervals) => intervals.iter().all(|&(a, b)| hi < a || lo > b),
                            };
                            if free {
                                break;
                            }
                            rr += 1;
                        }
                        if row_intervals.len() <= rr {
                            row_intervals.resize(rr + 1, Vec::new());
                        }
                        row_intervals[rr].push((lo, hi));
                        hop.rel_row = Some(rr);
                    }
                    continue;
                }
                let (lo, hi) = (hop.x_from.min(hop.x_to) - 1, hop.x_from.max(hop.x_to) + 1);
                let mut rr = if border_here { 1 } else { 0 };
                loop {
                    let free = match row_intervals.get(rr) {
                        None => true,
                        Some(intervals) => intervals.iter().all(|&(a, b)| hi < a || lo > b),
                    };
                    if free {
                        break;
                    }
                    rr += 1;
                }
                if row_intervals.len() <= rr {
                    row_intervals.resize(rr + 1, Vec::new());
                }
                row_intervals[rr].push((lo, hi));
                hop.rel_row = Some(rr);
            }
            // Two channel rows minimum so jogs, arrowheads and labels do not
            // all share one line; three when a border or title row must stay
            // clear.
            let mut used =
                row_intervals.len().max(if border_here || titled_below { 3 } else { 2 });
            if titled_below {
                used = used.max(3);
                loop {
                    let reserved = used - 2;
                    let movers: Vec<usize> = hops_by_band[b as usize]
                        .iter()
                        .enumerate()
                        .filter(|(_, h)| h.rel_row == Some(reserved))
                        .map(|(i, _)| i)
                        .collect();
                    if movers.is_empty() {
                        break;
                    }
                    for i in movers {
                        let h = &hops_by_band[b as usize][i];
                        let (lo, hi) = (h.x_from.min(h.x_to) - 1, h.x_from.max(h.x_to) + 1);
                        // Lowest free row other than the reserved one.
                        let mut target = None;
                        for rr in 0..used {
                            if rr == reserved || (border_here && rr == 0) {
                                continue;
                            }
                            let free = row_intervals
                                .get(rr)
                                .map(|iv| iv.iter().all(|&(a, b)| hi < a || lo > b))
                                .unwrap_or(true);
                            if free {
                                target = Some(rr);
                                break;
                            }
                        }
                        let rr = target.unwrap_or(used + 1);
                        if row_intervals.len() <= rr {
                            row_intervals.resize(rr + 1, Vec::new());
                        }
                        row_intervals[rr].push((lo, hi));
                        hops_by_band[b as usize][i].rel_row = Some(rr);
                    }
                    used = used.max(row_intervals.len()).max(used + 2);
                }
            }
            band_top[b as usize + 1] = row_start + used as i32;
        }
    }

    Channels { hops_by_band, band_top }
}

/// Container extents in canonical space, parallel to `FlowDiagram::subgraphs`.
struct ContainerExtents {
    /// Top border row.
    cy0: Vec<i32>,
    /// Bottom border / outgoing start row.
    cy1: Vec<i32>,
    /// X extent `(left, right)`.
    cxs: Vec<(i32, i32)>,
}

/// Context shared by the routing phases (waypoints, segments, same-rank
/// edges): the ranked, sized, ordered and banded state so far.
struct Routes<'a> {
    ranking: &'a Ranking,
    dummies: &'a [Dummy],
    order: &'a Order,
    sizing: &'a Sizing,
    channels: &'a Channels,
    extents: &'a ContainerExtents,
}

/// Assign y coordinates: nodes sit at their band's top; container borders are
/// derived from member extents. Returns the canonical height plus container
/// extents.
fn place_on_bands(
    fd: &FlowDiagram,
    node_rect: &mut [Rect],
    members: &[Vec<usize>],
    ranking: &Ranking,
    order: &Order,
    sizing: &Sizing,
    band_top: &[i32],
) -> (usize, ContainerExtents) {
    for (i, r) in node_rect.iter_mut().enumerate() {
        r.y = band_top[ranking.rank[i] as usize];
    }
    let td_height =
        (band_top[order.max_rank as usize] + band_height(&order.rank_lists, sizing, order.max_rank)) as usize;

    // Container y extents from member rects.
    let mut cy0: Vec<i32> = vec![0; fd.subgraphs.len()]; // top border row
    let mut cy1: Vec<i32> = vec![0; fd.subgraphs.len()]; // bottom border / outgoing start row
    let mut cxs: Vec<(i32, i32)> = vec![(0, 0); fd.subgraphs.len()];
    for sgi in 0..fd.subgraphs.len() {
        if members[sgi].is_empty() {
            continue;
        }
        let mut bbox = node_rect[members[sgi][0]];
        for &m in &members[sgi] {
            bbox = bbox.union(&node_rect[m]);
        }
        cxs[sgi] = (bbox.x, bbox.x1());
        // A titled container lifts its border one extra row so edge heads
        // land between the border and the members instead of through the
        // title text.
        let titled = fd.subgraphs[sgi].title.as_ref().is_some_and(|t| !t.is_empty());
        cy0[sgi] = bbox.y - 1 - if titled { 1 } else { 0 };
        cy1[sgi] = bbox.y1() + 1;
    }
    (td_height, ContainerExtents { cy0, cy1, cxs })
}

/// Per-edge geometry in canonical space, parallel to `FlowDiagram::edges`.
struct EdgeGeom {
    segments: Vec<Vec<Segment>>,
    /// `(x, y)` of the label block when the edge got a private channel row.
    label_row: Vec<Option<(i32, i32)>>,
    head_cell: Vec<(i32, i32)>,
    tail_cell: Vec<(i32, i32)>,
    /// Bend bits for absorbed zero-length verticals (see [`EdgeRoute::corners`]).
    corners: Vec<Vec<(i32, i32, u8)>>,
}

fn build_segments(fd: &FlowDiagram, routes: &Routes, waypoints: &Waypoints) -> EdgeGeom {
    let ranking = routes.ranking;
    let dummies = routes.dummies;
    let channels = routes.channels;
    let sizing = routes.sizing;
    let cy0 = &routes.extents.cy0;
    let cy1 = &routes.extents.cy1;
    // Node anchors sit on the rows directly above/below the box borders:
    // arrowheads touch the box without intersecting it.
    let resolve_y = |k: &WpKind| -> i32 {
        match k {
            WpKind::NodeS(i) => channels.band_top[ranking.rank[*i] as usize] + sizing.rank_size(*i),
            WpKind::NodeN(i) => channels.band_top[ranking.rank[*i] as usize] - 1,
            WpKind::SgN(sgi) => cy0[*sgi],
            WpKind::SgS(sgi) => cy1[*sgi],
            WpKind::Dummy(d) => channels.band_top[dummies[*d].rank as usize],
        }
    };
    let row_start =
        |b: i32| -> i32 { channels.band_top[b as usize] + band_height(&routes.order.rank_lists, sizing, b) };

    let mut segments: Vec<Vec<Segment>> = vec![Vec::new(); fd.edges.len()];
    let mut label_row: Vec<Option<(i32, i32)>> = vec![None; fd.edges.len()];
    let mut head_cell: Vec<(i32, i32)> = vec![(0, 0); fd.edges.len()];
    let mut tail_cell: Vec<(i32, i32)> = vec![(0, 0); fd.edges.len()];
    let mut corners: Vec<Vec<(i32, i32, u8)>> = (0..fd.edges.len()).map(|_| Vec::new()).collect();
    for (ei, wps) in waypoints.wps.iter().enumerate() {
        if let (Some(first), Some(last)) = (wps.first(), wps.last()) {
            tail_cell[ei] = (first.x, resolve_y(&first.kind));
            head_cell[ei] = (last.x, resolve_y(&last.kind));
        }
    }
    // Which way a box lies relative to its anchor cell.
    let box_bit = |k: &WpKind| -> u8 {
        match k {
            WpKind::NodeS(_) | WpKind::SgS(_) => N, // box above the anchor
            WpKind::NodeN(_) | WpKind::SgN(_) => S, // box below the anchor
            WpKind::Dummy(_) => 0,
        }
    };
    for (ei, wps) in waypoints.wps.iter().enumerate() {
        for w in wps.windows(2) {
            let band = w[0].rank.min(w[1].rank);
            let ya = resolve_y(&w[0].kind);
            let yb = resolve_y(&w[1].kind);
            let (xa, xb) = (w[0].x, w[1].x);
            if xa == xb {
                segments[ei].push(Segment { x1: xa, y1: ya, x2: xb, y2: yb });
                if label_row[ei].is_none()
                    && let Some(hop) = channels.hops_by_band[band as usize]
                        .iter()
                        .find(|h| h.edge == ei && h.x_from == xa && h.x_to == xb)
                        && let Some(rr) = hop.rel_row {
                            label_row[ei] = Some((xa + 2, row_start(band) + rr as i32));
                        }
            } else {
                let hop = channels.hops_by_band[band as usize]
                    .iter()
                    .find(|h| h.edge == ei && h.x_from == xa && h.x_to == xb)
                    .expect("hop");
                let cr = row_start(band) + hop.rel_row.unwrap_or(0) as i32;
                // A zero-length vertical at either end is absorbed into the
                // horizontal run; record its box-attachment bit so the bend
                // still renders as a corner (└/┘) instead of a floating stub.
                if ya == cr {
                    let bit = box_bit(&w[0].kind);
                    if bit != 0 {
                        corners[ei].push((xa, cr, bit));
                    }
                } else {
                    segments[ei].push(Segment { x1: xa, y1: ya, x2: xa, y2: cr });
                }
                if yb == cr {
                    let bit = box_bit(&w[1].kind);
                    if bit != 0 {
                        corners[ei].push((xb, cr, bit));
                    }
                } else {
                    segments[ei].push(Segment { x1: xb, y1: cr, x2: xb, y2: yb });
                }
                segments[ei].push(Segment { x1: xa, y1: cr, x2: xb, y2: cr });
            }
        }
    }

    // Coalesce segments: merge collinear runs and drop degenerate
    // single-cell segments absorbed by a perpendicular neighbour (they would
    // otherwise inject spurious direction bits and corrupt corner glyphs).
    for segs in segments.iter_mut() {
        *segs = coalesce(std::mem::take(segs));
    }

    EdgeGeom { segments, label_row, head_cell, tail_cell, corners }
}

/// Same-rank edges: straight horizontal between side anchors.
fn add_same_rank_edges(
    fd: &FlowDiagram,
    skipped: &[bool],
    routes: &Routes,
    node_rect: &[Rect],
    geom: &mut EdgeGeom,
    waypoints: &mut Waypoints,
) {
    for (ei, e) in fd.edges.iter().enumerate() {
        if skipped[ei] || !waypoints.same_rank[ei] {
            continue;
        }
        let sx = match &e.from {
            Endpoint::Node(id) => node_rect[fd.node_index(&id.0).unwrap()].x1() + 1,
            Endpoint::Subgraph(si) => routes.extents.cxs[*si].1 + 1,
        };
        let tx = match &e.to {
            Endpoint::Node(id) => node_rect[fd.node_index(&id.0).unwrap()].x - 1,
            Endpoint::Subgraph(si) => routes.extents.cxs[*si].0 - 1,
        };
        // Route through the band's vertical middle.
        let r0 = routes.ranking.of_endpoint(&e.from, fd);
        let mid = routes.channels.band_top[r0 as usize]
            + band_height(&routes.order.rank_lists, routes.sizing, r0) / 2;
        geom.segments[ei].push(Segment { x1: sx, y1: mid, x2: tx, y2: mid });
        // Horizontal edge: arrows point into their boxes.
        if sx <= tx {
            waypoints.tail_dir[ei] = (-1, 0);
            waypoints.head_dir[ei] = (1, 0);
        } else {
            waypoints.tail_dir[ei] = (1, 0);
            waypoints.head_dir[ei] = (-1, 0);
        }
    }
}

fn build_containers(
    fd: &FlowDiagram,
    members: &[Vec<usize>],
    node_rect: &[Rect],
    warnings: &mut Warnings,
) -> Vec<ContainerBox> {
    // Build bottom-up (parents before children are known) so parent
    // bounding boxes include the expanded child rects.
    let mut rects: Vec<Option<Rect>> = vec![None; fd.subgraphs.len()];
    let mut skips: Vec<bool> = vec![false; fd.subgraphs.len()];
    let order = subgraph_topo(fd);
    let in_subtree = |i: usize, sgi: usize| -> bool {
        let mut p = fd.nodes[i].parent;
        while let Some(pp) = p {
            if pp == sgi {
                return true;
            }
            p = fd.subgraphs[pp].parent;
        }
        false
    };
    for &sgi in &order {
        let mut bbox: Option<Rect> = None;
        for &m in &members[sgi] {
            bbox = Some(match bbox {
                None => node_rect[m],
                Some(b) => b.union(&node_rect[m]),
            });
        }
        for (csi, c) in fd.subgraphs.iter().enumerate() {
            if c.parent == Some(sgi)
                && let Some(cr) = rects[csi] {
                    bbox = Some(match bbox {
                        None => cr,
                        Some(b) => b.union(&cr),
                    });
                }
        }
        let Some(mut r) = bbox else {
            continue;
        };
        let titled = fd.subgraphs[sgi].title.as_ref().is_some_and(|t| !t.is_empty());
        r.x -= 1;
        r.y -= 1 + if titled { 1 } else { 0 };
        r.w += 2;
        r.h += 2 + if titled { 1 } else { 0 };
        if let Some(t) = &fd.subgraphs[sgi].title {
            let joined = t.join(" ");
            let tw = str_width(&joined);
            let need = tw + 4;
            if need > r.w {
                // Widen around the centre so the box does not stretch
                // into a neighbour on one side only.
                let extra = (need - r.w) as i32;
                r.x -= extra / 2;
                r.w = need;
            }
        }
        // Overlap with unrelated nodes or containers -> omit border.
        let mut skip = false;
        for (i, nr) in node_rect.iter().enumerate() {
            if !in_subtree(i, sgi) && nr.intersects(&r) {
                skip = true;
            }
        }
        for (csi, cr) in rects.iter().enumerate() {
            let Some(cr) = cr else { continue };
            if csi == sgi {
                continue;
            }
            let nested = fd.subgraphs[csi].parent == Some(sgi)
                || fd.subgraphs[sgi].parent == Some(csi);
            if !nested && cr.intersects(&r) {
                skip = true;
            }
        }
        if skip {
            warnings.push(format!(
                "subgraph '{}' overlaps unrelated nodes; border omitted",
                fd.subgraphs[sgi].id.as_ref().map(|i| i.0.as_str()).unwrap_or("?")
            ));
        }
        rects[sgi] = Some(r);
        skips[sgi] = skip;
    }
    (0..fd.subgraphs.len())
        .map(|sgi| ContainerBox {
            rect: rects[sgi].unwrap_or(Rect { x: 0, y: 0, w: 0, h: 0 }),
            title: fd.subgraphs[sgi]
                .title
                .as_ref()
                .map(|l| l.join(" "))
                .filter(|s| !s.is_empty()),
            skip_border: skips[sgi] || rects[sgi].is_none(),
        })
        .collect()
}

/// The canonical-space layout after routing, ready to be normalized and
/// transformed to screen space.
struct TdLayout<'a> {
    fd: &'a FlowDiagram,
    labels: Vec<Vec<String>>,
    node_rect: Vec<Rect>,
    containers: Vec<ContainerBox>,
    geom: EdgeGeom,
    waypoints: Waypoints,
}

impl TdLayout<'_> {
    /// Shift everything so nothing sits at a negative coordinate. (Container
    /// expansion and edge anchors can reach left of / above the leftmost/topmost
    /// node.)
    fn normalize(&mut self) {
        let mut min_x = 0i32;
        let mut min_y = 0i32;
        for r in self.node_rect.iter() {
            min_x = min_x.min(r.x);
            min_y = min_y.min(r.y);
        }
        for c in self.containers.iter().filter(|c| !c.skip_border) {
            min_x = min_x.min(c.rect.x);
            min_y = min_y.min(c.rect.y);
        }
        for segs in self.geom.segments.iter() {
            for s in segs {
                min_x = min_x.min(s.x1).min(s.x2);
                min_y = min_y.min(s.y1).min(s.y2);
            }
        }
        let (dx, dy) = (-min_x.min(0), -min_y.min(0));
        if dx > 0 || dy > 0 {
            for r in self.node_rect.iter_mut() {
                r.x += dx;
                r.y += dy;
            }
            for c in self.containers.iter_mut() {
                c.rect.x += dx;
                c.rect.y += dy;
            }
            for segs in self.geom.segments.iter_mut() {
                for s in segs.iter_mut() {
                    s.x1 += dx;
                    s.x2 += dx;
                    s.y1 += dy;
                    s.y2 += dy;
                }
            }
            // The remaining TD-space geometry consumed downstream (arrowhead
            // anchors, label rows, bend bits) must shift with everything else.
            for cell in self.geom.head_cell.iter_mut().chain(self.geom.tail_cell.iter_mut()) {
                cell.0 += dx;
                cell.1 += dy;
            }
            for lr in self.geom.label_row.iter_mut().flatten() {
                lr.0 += dx;
                lr.1 += dy;
            }
            for cs in self.geom.corners.iter_mut() {
                for (x, y, _) in cs.iter_mut() {
                    *x += dx;
                    *y += dy;
                }
            }
        }
    }

    fn to_screen(&self, mut td_width: usize, mut td_height: usize) -> FlowLayout {
        let fd = self.fd;
        let n = fd.nodes.len();
        // Containers may extend past the node extents (title widening).
        for c in &self.containers {
            if !c.skip_border {
                td_width = td_width.max((c.rect.x + c.rect.w as i32).max(0) as usize);
                td_height = td_height.max((c.rect.y + c.rect.h as i32).max(0) as usize);
            }
        }
        let xform = Xform::of(fd.direction);
        let (sw, sh) = xform.size(td_width, td_height);

        // Screen-space rows that labels must not be placed on: container borders
        // (titles ride the top border row) and every row a node box occupies.
        let mut reserved_rows: Vec<i32> = self
            .containers
            .iter()
            .filter(|c| !c.skip_border)
            .map(|c| xform.rect(c.rect, td_height))
            .flat_map(|r| [r.y, r.y + r.h as i32 - 1])
            .collect();
        for r in &self.node_rect {
            let sr = xform.rect(*r, td_height);
            reserved_rows.extend(sr.y..=sr.y1());
        }
        // Screen-space rectangles of already-placed labels, so later labels
        // nudge off them instead of concatenating into one blob.
        let mut label_rects: Vec<(i32, i32, i32, i32)> = Vec::new();

        let nodes_out: Vec<NodeBox> = (0..n)
            .map(|i| NodeBox {
                rect: xform.rect(self.node_rect[i], td_height),
                label: self.labels[i].clone(),
                shape: fd.nodes[i].shape,
                record: fd.nodes[i].record.clone(),
            })
            .collect();

        let mut edges_out: Vec<EdgeRoute> = Vec::with_capacity(fd.edges.len());
        for (ei, e) in fd.edges.iter().enumerate() {
            let segments: Vec<Segment> = self.geom.segments[ei]
                .iter()
                .map(|s| xform.segment(*s, td_height))
                .collect();
            let label = e.label.clone();
            let label_w = label
                .as_ref()
                .map(|ls| ls.iter().map(|l| str_width(l)).max().unwrap_or(0) as i32)
                .unwrap_or(0);
            let label_h = label.as_ref().map(|ls| ls.len() as i32).unwrap_or(0);
            let (label_pos, label_embedded) = match (&label, self.geom.label_row[ei]) {
                (Some(_), Some(p)) => {
                    // Private channel row: exclusive against other hops, but
                    // record it so place_label candidates avoid it too.
                    let sp = xform.point(p.0, p.1, td_height);
                    label_rects.push((sp.0, sp.1, label_w, label_h));
                    (Some(sp), None)
                }
                (Some(l), None) => label
                    .as_ref()
                    .and_then(|_| place_label(l, &segments, &reserved_rows))
                    .map(|(p, emb)| {
                        // Nudge off other labels (and reserved rows).
                        let mut best = p;
                        'search: for d in 0..=4i32 {
                            for y in if d == 0 { vec![p.1] } else { vec![p.1 + d, p.1 - d] } {
                                if label_fits(p.0, y, label_w, label_h, &label_rects, &reserved_rows) {
                                    best = (p.0, y);
                                    break 'search;
                                }
                            }
                        }
                        if emb.is_some() {
                            label_rects.push((best.0 - 1, best.1, label_w + 2, label_h));
                        } else {
                            label_rects.push((best.0, best.1, label_w, label_h));
                        }
                        (Some(best), emb)
                    })
                    .unwrap_or((None, None)),
                _ => (None, None),
            };
            let screen_bit = |bit: u8| -> u8 {
                let (dx, dy) = match bit {
                    N => (0, -1),
                    S => (0, 1),
                    E => (1, 0),
                    _ => (-1, 0),
                };
                let (tx, ty) = xform.dir_vec(dx, dy);
                match (tx, ty) {
                    (0, -1) => N,
                    (0, 1) => S,
                    (1, 0) => E,
                    _ => W,
                }
            };
            let corners: Vec<(i32, i32, u8)> = self.geom.corners[ei]
                .iter()
                .map(|(x, y, bit)| {
                    let (sx, sy) = xform.point(*x, *y, td_height);
                    (sx, sy, screen_bit(*bit))
                })
                .collect();
            let (hx, hy) = xform.point(self.geom.head_cell[ei].0, self.geom.head_cell[ei].1, td_height);
            let (tx, ty) = xform.point(self.geom.tail_cell[ei].0, self.geom.tail_cell[ei].1, td_height);
            edges_out.push(EdgeRoute {
                edge_idx: ei,
                segments,
                label,
                label_pos,
                label_embedded,
                style: e.style,
                head_dir: xform.dir_vec(self.waypoints.head_dir[ei].0, self.waypoints.head_dir[ei].1),
                tail_dir: xform.dir_vec(self.waypoints.tail_dir[ei].0, self.waypoints.tail_dir[ei].1),
                head_cell: (hx, hy),
                tail_cell: (tx, ty),
                corners,
            });
        }

        let containers_out: Vec<ContainerBox> = self
            .containers
            .iter()
            .map(|c| ContainerBox {
                rect: xform.rect(c.rect, td_height),
                title: c.title.clone(),
                skip_border: c.skip_border,
            })
            .collect();

        FlowLayout { width: sw, height: sh, nodes: nodes_out, edges: edges_out, containers: containers_out }
    }
}

/// Merge collinear segments and drop degenerate ones that touch a
/// perpendicular neighbour on the same route.
fn coalesce(segs: Vec<Segment>) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    for s in segs {
        let s_degen = s.x1 == s.x2 && s.y1 == s.y2;
        if let Some(last) = out.last_mut() {
            let last_degen = last.x1 == last.x2 && last.y1 == last.y2;
            // Merge collinear verticals / horizontals.
            if !s_degen
                && s.x1 == s.x2
                && last.x1 == last.x2
                && last.x1 == s.x1
                && last.y1 != last.y2
            {
                let lo = last.y1.min(last.y2).min(s.y1).min(s.y2);
                let hi = last.y1.max(last.y2).max(s.y1).max(s.y2);
                last.y1 = lo;
                last.y2 = hi;
                continue;
            }
            if !s_degen
                && s.y1 == s.y2
                && last.y1 == last.y2
                && last.y1 == s.y1
                && last.x1 != last.x2
            {
                let lo = last.x1.min(last.x2).min(s.x1).min(s.x2);
                let hi = last.x1.max(last.x2).max(s.x1).max(s.x2);
                last.x1 = lo;
                last.x2 = hi;
                continue;
            }
            // A degenerate segment absorbed by the perpendicular segment
            // that follows it.
            if last_degen && !s_degen {
                let (cx, cy) = (last.x1, last.y1);
                let touches = (s.x1 == cx && s.x2 == cx) || (s.y1 == cy && s.y2 == cy);
                if touches {
                    out.pop();
                }
            }
        }
        // A degenerate segment absorbed by the perpendicular segment before
        // it.
        if s_degen
            && let Some(last) = out.last() {
                let touches_v = last.x1 == s.x1 && last.x2 == s.x1 && last.y1 != last.y2;
                let touches_h = last.y1 == s.y1 && last.y2 == s.y1 && last.x1 != last.x2;
                if touches_v || touches_h {
                    continue;
                }
            }
        out.push(s);
    }
    out
}

/// Height of the tallest node in rank band `r` (dummies excluded).
fn band_height(rank_lists: &[Vec<usize>], sizing: &Sizing, r: i32) -> i32 {
    rank_lists[r as usize]
        .iter()
        .filter(|&&i| i < sizing.n)
        .map(|&i| sizing.rank_size(i))
        .max()
        .unwrap_or(1)
        .max(1)
}

fn container_x_extent(sgi: usize, members: &[Vec<usize>], node_rect: &[Rect], fd: &FlowDiagram) -> (i32, i32) {
    let mut lo = i32::MAX;
    let mut hi = i32::MIN;
    for &m in &members[sgi] {
        lo = lo.min(node_rect[m].x);
        hi = hi.max(node_rect[m].x1());
    }
    // Include child containers.
    for (csi, c) in fd.subgraphs.iter().enumerate() {
        if c.parent == Some(sgi) {
            let (clo, chi) = container_x_extent(csi, members, node_rect, fd);
            if clo <= chi {
                lo = lo.min(clo);
                hi = hi.max(chi);
            }
        }
    }
    if lo > hi {
        (0, 0)
    } else {
        (lo, hi)
    }
}

/// Subgraph indices in dependency order (parents before children).
fn subgraph_topo(fd: &FlowDiagram) -> Vec<usize> {
    let mut order = Vec::new();
    let mut visited = vec![false; fd.subgraphs.len()];
    for i in 0..fd.subgraphs.len() {
        let mut stack = vec![i];
        while let Some(s) = stack.pop() {
            if visited[s] {
                continue;
            }
            if let Some(p) = fd.subgraphs[s].parent
                && !visited[p] {
                    stack.push(s);
                    stack.push(p);
                    continue;
                }
            visited[s] = true;
            order.push(s);
        }
    }
    order
}

/// Place an edge label relative to its (screen-space) segments.
/// Returns the top-left cell plus the index of the label line embedded in a
/// horizontal run (if any).
fn place_label(
    lines: &[String],
    segments: &[Segment],
    reserved: &[i32],
) -> Option<((i32, i32), Option<usize>)> {
    if lines.is_empty() || segments.is_empty() {
        return None;
    }
    let lw = lines.iter().map(|l| str_width(l)).max().unwrap_or(0) as i32;
    let nlines = lines.len() as i32;
    // Longest horizontal run.
    let h = segments
        .iter()
        .filter(|s| s.y1 == s.y2)
        .max_by_key(|s| (s.x1 - s.x2).abs())
        .copied();
    if let Some(s) = h {
        let len = (s.x1 - s.x2).abs() + 1;
        // lw + 4: text plus one pad cell on each side, keeping both end
        // cells (corners/tees) intact.
        if len >= lw + 4 {
            let mid = (s.x1.min(s.x2) + s.x1.max(s.x2)) / 2;
            let y = avoid_reserved(s.y1 - (nlines - 1), nlines, reserved);
            return Some(((mid - lw / 2, y), Some((nlines - 1) as usize)));
        }
    }
    // Longest vertical run: label to the right.
    let v = segments
        .iter()
        .filter(|s| s.x1 == s.x2)
        .max_by_key(|s| (s.y1 - s.y2).abs())
        .copied();
    if let Some(s) = v {
        let len = (s.y1 - s.y2).abs() + 1;
        if len >= nlines + 2 {
            // Beside the run, on a row clear of this edge's own horizontal
            // runs (a jog at the run's top row would be overwritten) and of
            // reserved rows. The end rows are skipped: they carry the
            // arrowheads and bend corners. If no row inside the run
            // qualifies, fall through to the horizontal strategies.
            let top = s.y1.min(s.y2);
            let bottom = s.y1.max(s.y2);
            let x = s.x1 + 1;
            for cand in (top + 1)..=(bottom - nlines) {
                let clear = segments
                    .iter()
                    .filter(|seg| seg.y1 == seg.y2 && seg.y1 == cand)
                    .all(|seg| {
                        let a = seg.x1.min(seg.x2);
                        let b = seg.x1.max(seg.x2);
                        x + lw <= a || x > b
                    });
                if clear && avoid_reserved(cand, nlines, reserved) == cand {
                    return Some(((x, cand), None));
                }
            }
        }
    }
    // Beside the horizontal run's far end (away from the arrowhead).
    if let Some(s) = h {
        let right_end = s.x1.max(s.x2);
        return Some(((right_end + 2, avoid_reserved(s.y1, 1, reserved)), None));
    }
    // Last resort: above the head end.
    let last = segments.last().unwrap();
    Some(((last.x2 - lw / 2, avoid_reserved(last.y2 - nlines, nlines, reserved)), None))
}

/// Nudge the top row `y` of an `nlines`-tall label off reserved rows
/// (container borders, which may carry titles).
fn avoid_reserved(y: i32, nlines: i32, reserved: &[i32]) -> i32 {
    let hits = |yy: i32| (0..nlines).any(|k| reserved.contains(&(yy + k)));
    if !hits(y) {
        return y;
    }
    for d in 1..=4i32 {
        if !hits(y + d) {
            return y + d;
        }
        if !hits(y - d) {
            return y - d;
        }
    }
    y
}

/// Does a `w`-wide, `h`-tall label block at `(x, y)` clear all placed labels
/// and reserved rows?
fn label_fits(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    placed: &[(i32, i32, i32, i32)],
    reserved: &[i32],
) -> bool {
    if (y..y + h).any(|r| reserved.contains(&r)) {
        return false;
    }
    !placed
        .iter()
        .any(|&(px, py, pw, ph)| x < px + pw && px < x + w && y < py + ph && py < y + h)
}

fn node_size(label: &[String], shape: Shape, record: Option<&RecordSpec>) -> (usize, usize) {
    let lw = label.iter().map(|l| str_width(l)).max().unwrap_or(0).max(1);
    let lines = label.len().max(1);
    match shape {
        Shape::Rect | Shape::Round | Shape::Stadium => (lw + 2, lines + 2),
        Shape::Subroutine | Shape::Circle | Shape::Hexagon | Shape::Para | Shape::ParaBack => (lw + 4, lines + 2),
        Shape::Cylinder => (lw + 4, lines + 3),
        Shape::Diamond => {
            let mut w = lw + 4;
            if w % 2 == 0 {
                w += 1;
            }
            (w, lines + 4)
        }
        Shape::Record => {
            let dividers = record.map(|r| r.dividers.len()).unwrap_or(0);
            (lw + 2, lines + 2 + dividers)
        }
    }
}
