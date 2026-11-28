//! Layered graph construction (virtual nodes for long edges and edge labels) and
//! crossing minimization: weighted median sweeps plus transposition (section 3),
//! keeping clusters contiguous and consistently ordered across ranks.

use super::{Ctx, attr_f64};
use crate::graph::{EdgeId, NodeId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LKind {
    Real(NodeId),
    Virtual,
    Label,
    /// Placeholder keeping a cluster present on a rank where it has no nodes.
    Skeleton,
}

#[derive(Clone, Debug)]
pub struct LNode {
    pub kind: LKind,
    pub rank: usize,
    /// Half extents in layout orientation (left/right of x, above/below y).
    pub lw: f64,
    pub rw: f64,
    pub ht_above: f64,
    pub ht_below: f64,
    pub cluster: Option<usize>,
    pub order: usize,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug)]
pub struct LEdge {
    pub tail: usize,
    pub head: usize,
    pub weight: f64,
    /// Number of original edges this layered edge stands for.
    pub count: usize,
    /// Port offsets along the order axis at each end (real nodes only).
    pub tail_port: f64,
    pub head_port: f64,
}

/// A routed edge path through the layers: original edges sharing it are parallel
/// multi-edges between the same nodes.
#[derive(Clone, Debug)]
pub struct Chain {
    pub edges: Vec<EdgeId>,
    /// Layered nodes from the upper rank to the lower rank.
    pub nodes: Vec<usize>,
    /// True if the original edges point from the lower rank to the upper rank.
    pub reversed: bool,
    pub label_node: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Flat {
    pub tail: NodeId,
    pub head: NodeId,
    pub edges: Vec<EdgeId>,
}

#[derive(Clone)]
pub struct LGraph {
    pub nodes: Vec<LNode>,
    pub edges: Vec<LEdge>,
    pub out: Vec<Vec<usize>>,
    pub inn: Vec<Vec<usize>>,
    pub ranks: Vec<Vec<usize>>,
    pub chains: Vec<Chain>,
    pub flats: Vec<Flat>,
    pub loops: Vec<(NodeId, Vec<EdgeId>)>,
    /// Same-rank ordering constraints: (left, right) layered nodes.
    pub constraints: Vec<(usize, usize)>,
    /// Cluster path (outermost first) per layered node.
    pub paths: Vec<Vec<usize>>,
    /// Sort key among siblings per cluster.
    pub cl_rank: Vec<usize>,
    /// Left/right cluster bounds from network simplex (layout x), if computed.
    pub cl_bounds: Vec<Option<(f64, f64)>>,
}

/// Parses a port like "p1:n" into a port name and compass direction.
pub fn split_port(p: &str) -> (Option<&str>, Option<&str>) {
    const COMPASS: [&str; 10] = ["n", "ne", "e", "se", "s", "sw", "w", "nw", "c", "_"];
    match p.rsplit_once(':') {
        Some((name, c)) if COMPASS.contains(&c) => (Some(name), Some(c)),
        _ if COMPASS.contains(&p) => (None, Some(p)),
        _ => (Some(p), None),
    }
}

/// The record field / HTML cell a named port refers to: (x, y, w, h) relative to
/// the node center in final orientation.
pub fn port_rect(ctx: &Ctx, n: NodeId, port: Option<&str>) -> Option<(f64, f64, f64, f64)> {
    let (name, _) = split_port(port?);
    match &ctx.nodes[n].label {
        super::Label::Record(f) => f.find_port(name?).map(|f| (f.x, f.y, f.w, f.h)),
        super::Label::Html(h) => h.find_port(name?),
        _ => None,
    }
}

/// Offset of a port from the node center in final (unrotated) orientation.
pub fn port_offset(ctx: &Ctx, n: NodeId, port: Option<&str>) -> Option<(f64, f64)> {
    let port = port?;
    let info = &ctx.nodes[n];
    let (name, compass) = split_port(port);
    let (mut cx, mut cy, mut hw, mut hh) = (0.0, 0.0, info.width / 2.0, info.height / 2.0);
    if let Some(name) = name {
        let r = match &info.label {
            super::Label::Record(f) => f.find_port(name).map(|f| (f.x, f.y, f.w, f.h)),
            super::Label::Html(h) => h.find_port(name),
            _ => None,
        };
        match r {
            Some((x, y, w, h)) => {
                cx = x + w / 2.0;
                cy = y + h / 2.0;
                hw = w / 2.0;
                hh = h / 2.0;
            }
            None if compass.is_none() => return None,
            None => {}
        }
    }
    let (dx, dy) = match compass {
        Some("n") => (0.0, -hh),
        Some("ne") => (hw, -hh),
        Some("e") => (hw, 0.0),
        Some("se") => (hw, hh),
        Some("s") => (0.0, hh),
        Some("sw") => (-hw, hh),
        Some("w") => (-hw, 0.0),
        Some("nw") => (-hw, -hh),
        _ => (0.0, 0.0),
    };
    Some((cx + dx, cy + dy))
}

/// Port offset along the order axis in layout orientation.
fn order_offset(ctx: &Ctx, n: NodeId, port: Option<&str>) -> f64 {
    match port_offset(ctx, n, port) {
        Some((x, y)) => match ctx.s.rankdir {
            super::RankDir::TB | super::RankDir::BT => x,
            super::RankDir::LR | super::RankDir::RL => y,
        },
        None => 0.0,
    }
}

impl LGraph {
    fn add_node(&mut self, n: LNode) -> usize {
        self.nodes.push(n);
        self.out.push(Vec::new());
        self.inn.push(Vec::new());
        self.paths.push(Vec::new());
        self.nodes.len() - 1
    }

    fn add_edge(&mut self, e: LEdge) -> usize {
        let id = self.edges.len();
        self.out[e.tail].push(id);
        self.inn[e.head].push(id);
        self.edges.push(e);
        id
    }

    fn pos(&self, v: usize) -> usize {
        self.nodes[v].order
    }
}

/// Builds the layered graph from real-node ranks.
pub fn build(ctx: &mut Ctx, ranks: &[i32]) -> LGraph {
    let g = ctx.g;
    let max_rank = ranks.iter().copied().max().unwrap_or(0).max(0) as usize;
    let mut lg = LGraph {
        nodes: Vec::new(),
        edges: Vec::new(),
        out: Vec::new(),
        inn: Vec::new(),
        ranks: vec![Vec::new(); max_rank + 1],
        chains: Vec::new(),
        flats: Vec::new(),
        loops: Vec::new(),
        constraints: Vec::new(),
        paths: Vec::new(),
        cl_rank: (0..ctx.clusters.len()).collect(),
        cl_bounds: vec![None; ctx.clusters.len()],
    };
    for (n, &r) in ranks.iter().enumerate() {
        let (w, h) = ctx.layout_size(n);
        let cluster = ctx.nodes[n].cluster;
        lg.add_node(LNode {
            kind: LKind::Real(n),
            rank: r as usize,
            lw: w / 2.0,
            rw: w / 2.0,
            ht_above: h / 2.0,
            ht_below: h / 2.0,
            cluster,
            order: 0,
            x: 0.0,
            y: 0.0,
        });
    }
    let horizontal = ctx.s.rankdir.horizontal();
    // Rank span of each cluster's real nodes.
    let mut real_span = vec![(usize::MAX, 0usize); ctx.clusters.len()];
    for (n, &r) in ranks.iter().enumerate() {
        for c in ctx.cluster_path(ctx.nodes[n].cluster) {
            real_span[c].0 = real_span[c].0.min(r as usize);
            real_span[c].1 = real_span[c].1.max(r as usize);
        }
    }
    let mut merge: std::collections::HashMap<(usize, usize), usize> =
        std::collections::HashMap::new();
    let mut loop_index: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    let mut flat_index: std::collections::HashMap<(usize, usize), usize> =
        std::collections::HashMap::new();
    for (ei, e) in g.edges.iter().enumerate() {
        let (t, h) = (e.tail, e.head);
        let label = e.attrs.get("label").filter(|l| !l.is_empty());
        if t == h {
            match loop_index.get(&t) {
                Some(&i) => lg.loops[i].1.push(ei),
                None => {
                    loop_index.insert(t, lg.loops.len());
                    lg.loops.push((t, vec![ei]));
                }
            }
            continue;
        }
        let weight = attr_f64(e.attrs.get("weight")).unwrap_or(1.0).max(0.0);
        let group = |n: NodeId| g.nodes[n].attrs.get("group").filter(|s| !s.is_empty());
        let weight = if group(t).is_some() && group(t) == group(h) {
            weight * 100.0
        } else {
            weight
        };
        if ranks[t] == ranks[h] {
            let key = (t.min(h), t.max(h));
            match flat_index.get(&key) {
                Some(&i) => lg.flats[i].edges.push(ei),
                None => {
                    flat_index.insert(key, lg.flats.len());
                    lg.flats.push(Flat {
                        tail: t,
                        head: h,
                        edges: vec![ei],
                    });
                }
            }
            continue;
        }
        let reversed = ranks[t] > ranks[h];
        let (up, low) = if reversed { (h, t) } else { (t, h) };
        let tp = e.attrs.get("tailport");
        let hp = e.attrs.get("headport");
        let (up_port, low_port) = if reversed { (hp, tp) } else { (tp, hp) };
        let mergeable = label.is_none() && tp.is_none() && hp.is_none();
        if mergeable && let Some(&c) = merge.get(&(up, low)) {
            lg.chains[c].edges.push(ei);
            for k in 0..lg.chains[c].nodes.len() - 1 {
                let (a, b) = (lg.chains[c].nodes[k], lg.chains[c].nodes[k + 1]);
                if let Some(&le) = lg.out[a].iter().find(|&&le| lg.edges[le].head == b) {
                    lg.edges[le].count += 1;
                    lg.edges[le].weight += weight;
                }
            }
            continue;
        }
        let chain_id = lg.chains.len();
        let (r0, r1) = (ranks[up] as usize, ranks[low] as usize);
        let lca = ctx.lca(ctx.nodes[up].cluster, ctx.nodes[low].cluster);
        // A bend stays inside the deepest cluster of either endpoint whose ranks
        // cover it, so edges leave clusters through their bottom/top like dot.
        let up_path = ctx.cluster_path(ctx.nodes[up].cluster);
        let low_path = ctx.cluster_path(ctx.nodes[low].cluster);
        let cluster_at = |r: usize| -> Option<usize> {
            let mut best: Option<usize> = lca;
            for &c in up_path.iter().chain(low_path.iter()) {
                let (a, b) = real_span[c];
                if a <= r
                    && r <= b
                    && best.is_none_or(|x| ctx.clusters[c].depth > ctx.clusters[x].depth)
                {
                    best = Some(c);
                }
            }
            best
        };
        let mid = (r0 + r1) / 2;
        let mut nodes = vec![up];
        let mut label_node = None;
        for r in r0 + 1..r1 {
            let is_label = label.is_some() && r == mid;
            let (lw, rw, ht) = if is_label {
                let font = super::node_font(&e.attrs);
                let raw = label.unwrap_or("");
                let l = super::make_label(raw, font, &Default::default(), &mut Vec::new());
                let (w, h) = l.size();
                let (across, along) = if horizontal { (h, w) } else { (w, h) };
                if ctx.side() > 0.0 {
                    (1.0, across + 2.0, along / 2.0)
                } else {
                    (across + 2.0, 1.0, along / 2.0)
                }
            } else {
                (1.0, 1.0, 0.5)
            };
            let v = lg.add_node(LNode {
                kind: if is_label {
                    LKind::Label
                } else {
                    LKind::Virtual
                },
                rank: r,
                lw,
                rw,
                ht_above: ht,
                ht_below: ht,
                cluster: cluster_at(r),
                order: 0,
                x: 0.0,
                y: 0.0,
            });
            if is_label {
                label_node = Some(v);
            }
            nodes.push(v);
        }
        nodes.push(low);
        let up_off = order_offset(ctx, up, up_port);
        let low_off = order_offset(ctx, low, low_port);
        for k in 0..nodes.len() - 1 {
            lg.add_edge(LEdge {
                tail: nodes[k],
                head: nodes[k + 1],
                weight,
                count: 1,
                tail_port: if k == 0 { up_off } else { 0.0 },
                head_port: if k + 2 == nodes.len() { low_off } else { 0.0 },
            });
        }
        if mergeable {
            merge.insert((up, low), chain_id);
        }
        lg.chains.push(Chain {
            edges: vec![ei],
            nodes,
            reversed,
            label_node,
        });
    }
    // Self loops widen their node on the right.
    for (n, edges) in &lg.loops {
        let mut extra = 0.0f64;
        for &e in edges {
            let a = &g.edges[e].attrs;
            let lw = a
                .get("label")
                .filter(|l| !l.is_empty())
                .map(|raw| {
                    let l = super::make_label(
                        raw,
                        super::node_font(a),
                        &Default::default(),
                        &mut Vec::new(),
                    );
                    let (w, h) = l.size();
                    if horizontal { h } else { w }
                })
                .unwrap_or(0.0);
            extra = extra.max(lw);
        }
        let w = 18.0 * edges.len() as f64 + extra;
        if ctx.side() > 0.0 {
            lg.nodes[*n].rw += w;
        } else {
            lg.nodes[*n].lw += w;
        }
        ctx.nodes[*n].loop_width = w;
    }
    // Flat edge constraints: tail left of head, skipping ones that would form cycles.
    let flat_pairs: Vec<(usize, usize)> = lg.flats.iter().map(|f| (f.tail, f.head)).collect();
    for (t, h) in flat_pairs {
        add_constraint(&mut lg, t, h);
    }
    if ctx.s.ordering_out {
        for v in 0..g.nodes.len() {
            let heads: Vec<usize> = lg.out[v].iter().map(|&e| lg.edges[e].head).collect();
            for w in heads.windows(2) {
                if w[0] != w[1] {
                    add_constraint(&mut lg, w[0], w[1]);
                }
            }
        }
    }
    // Cluster paths and skeleton nodes for ranks where a cluster has no nodes.
    for v in 0..lg.nodes.len() {
        lg.paths[v] = ctx.cluster_path(lg.nodes[v].cluster);
    }
    let nc = ctx.clusters.len();
    let mut span = vec![(usize::MAX, 0usize); nc];
    let mut present = vec![std::collections::HashSet::new(); nc];
    for v in 0..lg.nodes.len() {
        let r = lg.nodes[v].rank;
        for &c in &lg.paths[v] {
            span[c].0 = span[c].0.min(r);
            span[c].1 = span[c].1.max(r);
            present[c].insert(r);
        }
    }
    for c in 0..nc {
        if span[c].0 == usize::MAX {
            continue;
        }
        for r in span[c].0..=span[c].1 {
            if !present[c].contains(&r) {
                let v = lg.add_node(LNode {
                    kind: LKind::Skeleton,
                    rank: r,
                    lw: 0.0,
                    rw: 0.0,
                    ht_above: 0.0,
                    ht_below: 0.0,
                    cluster: Some(c),
                    order: 0,
                    x: 0.0,
                    y: 0.0,
                });
                lg.paths[v] = ctx.cluster_path(Some(c));
                for &a in &lg.paths[v] {
                    present[a].insert(r);
                }
            }
        }
    }
    lg
}

fn add_constraint(lg: &mut LGraph, a: usize, b: usize) {
    // Reject if b already reaches a (would form a cycle).
    let mut stack = vec![b];
    let mut seen = std::collections::HashSet::new();
    while let Some(x) = stack.pop() {
        if x == a {
            return;
        }
        if seen.insert(x) {
            for &(l, r) in &lg.constraints {
                if l == x {
                    stack.push(r);
                }
            }
        }
    }
    if !lg.constraints.contains(&(a, b)) {
        lg.constraints.push((a, b));
    }
}

/// Weighted crossings between rank r and r+1 (Barth-Mutzel accumulator tree).
/// Position of an edge end within its rank, refined by the port offset so that
/// edges leaving different record fields of one node are ordered too.
fn end_key(lg: &LGraph, v: usize, port: f64) -> usize {
    let nd = &lg.nodes[v];
    let width = (nd.lw + nd.rw).max(1.0);
    let slot = ((port / width).clamp(-0.45, 0.45) * 64.0 + 32.0) as usize;
    lg.pos(v) * 64 + slot
}

fn crossings_between(lg: &LGraph, r: usize) -> usize {
    let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
    for &v in &lg.ranks[r] {
        for &e in &lg.out[v] {
            let ed = &lg.edges[e];
            pairs.push((
                end_key(lg, v, ed.tail_port),
                end_key(lg, ed.head, ed.head_port),
                ed.count,
            ));
        }
    }
    if pairs.len() < 2 {
        return 0;
    }
    pairs.sort_unstable();
    // Compress head keys to indices for the accumulator tree.
    let mut heads: Vec<usize> = pairs.iter().map(|p| p.1).collect();
    heads.sort_unstable();
    heads.dedup();
    let n = heads.len().max(1);
    let mut size = 1;
    while size < n {
        size *= 2;
    }
    let mut tree = vec![0usize; 2 * size];
    let mut total = 0;
    for &(_, h, w) in &pairs {
        let mut idx = heads.binary_search(&h).expect("head key") + size;
        tree[idx] += w;
        while idx > 1 {
            if idx % 2 == 0 {
                total += tree[idx + 1] * w;
            }
            idx /= 2;
            tree[idx] += w;
        }
    }
    total
}

pub fn total_crossings(lg: &LGraph) -> usize {
    (0..lg.ranks.len().saturating_sub(1))
        .map(|r| crossings_between(lg, r))
        .sum()
}

fn set_orders(lg: &mut LGraph) {
    for r in 0..lg.ranks.len() {
        for i in 0..lg.ranks[r].len() {
            let v = lg.ranks[r][i];
            lg.nodes[v].order = i;
        }
    }
}

/// Initial order: depth-first search from nodes in input order (section 3, init_order).
fn init_order(lg: &mut LGraph, bfs: bool, from_bottom: bool) {
    for r in &mut lg.ranks {
        r.clear();
    }
    let n = lg.nodes.len();
    let mut seen = vec![false; n];
    // Start from nodes without in-edges first so top-down structure is followed.
    let mut flat_adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for f in &lg.flats {
        flat_adj[f.tail].push(f.head);
        flat_adj[f.head].push(f.tail);
    }
    // Start from sources (or sinks when sweeping from the bottom).
    let first = |v: usize| {
        if from_bottom {
            lg.out[v].is_empty()
        } else {
            lg.inn[v].is_empty()
        }
    };
    let mut roots: Vec<usize> = (0..n).filter(|&v| first(v)).collect();
    roots.extend((0..n).filter(|&v| !first(v)));
    for root in roots {
        if seen[root] {
            continue;
        }
        let mut stack = std::collections::VecDeque::from([root]);
        while let Some(v) = if bfs {
            stack.pop_front()
        } else {
            stack.pop_back()
        } {
            if seen[v] {
                continue;
            }
            seen[v] = true;
            let r = lg.nodes[v].rank;
            lg.ranks[r].push(v);
            let mut next: Vec<usize> = Vec::new();
            // Flat neighbors first so they end up adjacent in their rank, then
            // out-edges in input order, then in-edges.
            next.extend(flat_adj[v].iter().copied());
            let down = lg.out[v].iter().map(|&e| lg.edges[e].head);
            let up = lg.inn[v].iter().map(|&e| lg.edges[e].tail);
            if from_bottom {
                next.extend(up);
                next.extend(down);
            } else {
                next.extend(down);
                next.extend(up);
            }
            next.retain(|&u| !seen[u]);
            if bfs {
                stack.extend(next);
            } else {
                // A stack visits the last pushed first.
                stack.extend(next.into_iter().rev());
            }
        }
    }
    set_orders(lg);
}

fn median(mut p: Vec<f64>) -> Option<f64> {
    if p.is_empty() {
        return None;
    }
    p.sort_by(|a, b| a.total_cmp(b));
    let m = p.len() / 2;
    if p.len() % 2 == 1 {
        return Some(p[m]);
    }
    if p.len() == 2 {
        return Some((p[0] + p[1]) / 2.0);
    }
    let left = p[m - 1] - p[0];
    let right = p[p.len() - 1] - p[m];
    if left + right == 0.0 {
        Some((p[m - 1] + p[m]) / 2.0)
    } else {
        Some((p[m - 1] * right + p[m] * left) / (left + right))
    }
}

struct Sorter<'a> {
    lg: &'a LGraph,
    keys: &'a [Option<f64>],
    has_clusters: bool,
}

impl Sorter<'_> {
    /// Sorts `nodes` (all inside the container at `depth`) keeping clusters contiguous.
    fn arrange(&self, nodes: &[usize], depth: usize, out: &mut Vec<usize>) {
        // Items: a node (no members list) or a child cluster with its members.
        let mut items: Vec<(Option<usize>, usize)> = Vec::with_capacity(nodes.len());
        let mut members: Vec<Vec<usize>> = Vec::new();
        let mut cl_item: Vec<(usize, usize)> = Vec::new();
        for &v in nodes {
            match self.lg.paths[v].get(depth) {
                Some(&c) if self.has_clusters => match cl_item.iter().find(|x| x.0 == c) {
                    Some(&(_, m)) => members[m].push(v),
                    None => {
                        cl_item.push((c, members.len()));
                        items.push((Some(c), members.len()));
                        members.push(vec![v]);
                    }
                },
                _ => items.push((None, v)),
            }
        }
        let key = |it: &(Option<usize>, usize)| -> Option<f64> {
            match it.0 {
                None => self.keys[it.1],
                Some(_) => {
                    let (mut sum, mut cnt) = (0.0, 0usize);
                    for &v in &members[it.1] {
                        if let Some(k) = self.keys[v] {
                            sum += k;
                            cnt += 1;
                        }
                    }
                    (cnt > 0).then(|| sum / cnt as f64)
                }
            }
        };
        // Sort keyed items into the slots of keyed items; unkeyed items stay put.
        let item_keys: Vec<Option<f64>> = items.iter().map(key).collect();
        let slots: Vec<usize> = (0..items.len())
            .filter(|&i| item_keys[i].is_some())
            .collect();
        let mut keyed = slots.clone();
        keyed.sort_by(|&a, &b| item_keys[a].unwrap().total_cmp(&item_keys[b].unwrap()));
        let mut perm: Vec<usize> = (0..items.len()).collect();
        for (slot, src) in slots.iter().zip(keyed) {
            perm[*slot] = src;
        }
        // Child clusters keep their global sibling order.
        let cslots: Vec<usize> = (0..perm.len())
            .filter(|&i| items[perm[i]].0.is_some())
            .collect();
        let mut cl: Vec<usize> = cslots.iter().map(|&i| perm[i]).collect();
        cl.sort_by_key(|&i| self.lg.cl_rank[items[i].0.unwrap()]);
        for (slot, src) in cslots.iter().zip(cl) {
            perm[*slot] = src;
        }
        for i in perm {
            match items[i].0 {
                Some(_) => self.arrange(&members[items[i].1], depth + 1, out),
                None => out.push(items[i].1),
            }
        }
    }
}

/// Reorders a rank so that same-rank constraints (flat edges) hold, staying as close
/// as possible to the current order.
fn apply_constraints(lg: &mut LGraph, r: usize, cons_by_rank: &[Vec<(usize, usize)>]) {
    let cons = &cons_by_rank[r];
    if cons.is_empty() {
        return;
    }
    let list = lg.ranks[r].clone();
    let idx: std::collections::HashMap<usize, usize> =
        list.iter().enumerate().map(|(i, &v)| (v, i)).collect();
    let mut indeg = vec![0usize; list.len()];
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); list.len()];
    for &(a, b) in cons {
        // Only constrain nodes in the same innermost container.
        if lg.nodes[a].cluster != lg.nodes[b].cluster {
            continue;
        }
        let (ia, ib) = (idx[&a], idx[&b]);
        succ[ia].push(ib);
        indeg[ib] += 1;
    }
    let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<usize>> = (0..list.len())
        .filter(|&i| indeg[i] == 0)
        .map(std::cmp::Reverse)
        .collect();
    let mut out = Vec::with_capacity(list.len());
    while let Some(std::cmp::Reverse(i)) = heap.pop() {
        out.push(list[i]);
        for &j in &succ[i] {
            indeg[j] -= 1;
            if indeg[j] == 0 {
                heap.push(std::cmp::Reverse(j));
            }
        }
    }
    if out.len() == list.len() {
        lg.ranks[r] = out;
        for (i, &v) in lg.ranks[r].iter().enumerate() {
            lg.nodes[v].order = i;
        }
    }
}

fn sort_rank(lg: &mut LGraph, r: usize, keys: &[Option<f64>], has_clusters: bool) {
    let list = lg.ranks[r].clone();
    let mut out = Vec::with_capacity(list.len());
    Sorter {
        lg,
        keys,
        has_clusters,
    }
    .arrange(&list, 0, &mut out);
    lg.ranks[r] = out;
    for (i, &v) in lg.ranks[r].iter().enumerate() {
        lg.nodes[v].order = i;
    }
}

/// Recomputes the sibling order of clusters from the barycenter of their members.
fn update_cluster_order(ctx: &Ctx, lg: &mut LGraph) {
    let nc = ctx.clusters.len();
    if nc == 0 {
        return;
    }
    let mut sum = vec![0.0f64; nc];
    let mut cnt = vec![0usize; nc];
    for v in 0..lg.nodes.len() {
        let len = lg.ranks[lg.nodes[v].rank].len().max(1) as f64;
        let p = lg.nodes[v].order as f64 / len;
        for &c in &lg.paths[v] {
            sum[c] += p;
            cnt[c] += 1;
        }
    }
    let key: Vec<f64> = (0..nc)
        .map(|c| {
            if cnt[c] > 0 {
                sum[c] / cnt[c] as f64
            } else {
                0.0
            }
        })
        .collect();
    let mut idx: Vec<usize> = (0..nc).collect();
    idx.sort_by(|&a, &b| key[a].total_cmp(&key[b]));
    for (i, c) in idx.into_iter().enumerate() {
        lg.cl_rank[c] = i;
    }
}

/// Sorted neighbor keys of x towards one neighboring rank.
fn neighbor_keys(lg: &LGraph, x: usize, down: bool, buf: &mut Vec<(usize, usize)>) {
    buf.clear();
    let list = if down { &lg.out[x] } else { &lg.inn[x] };
    buf.extend(list.iter().map(|&e| {
        let ed = &lg.edges[e];
        let k = if down {
            end_key(lg, ed.head, ed.head_port)
        } else {
            end_key(lg, ed.tail, ed.tail_port)
        };
        (k, ed.count)
    }));
    if buf.len() > 1 {
        buf.sort_unstable();
    }
}

/// Crossings between sorted neighbor key lists of u and v towards one rank:
/// (with u left of v, with v left of u).
fn pair_crossings(a: &[(usize, usize)], b: &[(usize, usize)]) -> (usize, usize) {
    if a.is_empty() || b.is_empty() {
        return (0, 0);
    }
    // uv: pairs with pa > pb; vu: pairs with pa < pb.
    let (mut uv, mut vu) = (0, 0);
    let (mut j, mut acc_lt) = (0, 0);
    let mut k = 0;
    let mut acc_le = 0;
    let total_b: usize = b.iter().map(|x| x.1).sum();
    for &(pa, wa) in a {
        while j < b.len() && b[j].0 < pa {
            acc_lt += b[j].1;
            j += 1;
        }
        while k < b.len() && b[k].0 <= pa {
            acc_le += b[k].1;
            k += 1;
        }
        uv += wa * acc_lt;
        vu += wa * (total_b - acc_le);
    }
    (uv, vu)
}

fn transpose(lg: &mut LGraph, cons: &std::collections::HashSet<(usize, usize)>, reverse: bool) {
    let nranks = lg.ranks.len();
    // Large graphs get fewer passes: each pass is linear in the graph size.
    let max_passes = if lg.nodes.len() > 4000 { 4 } else { 12 };
    let mut candidate = vec![true; nranks];
    let mut passes = 0;
    type Keys = [Vec<(usize, usize)>; 2];
    let (mut a, mut b): (Keys, Keys) = Default::default();
    while candidate.iter().any(|&c| c) && passes < max_passes {
        passes += 1;
        let mut next = vec![false; nranks];
        for r in 0..nranks {
            if !candidate[r] {
                continue;
            }
            // Neighbor key lists ([down, up]) of the left node of the current
            // pair, carried over from the previous pair.
            let mut left_of: Option<usize> = None;
            for i in 0..lg.ranks[r].len().saturating_sub(1) {
                let (v, w) = (lg.ranks[r][i], lg.ranks[r][i + 1]);
                if lg.nodes[v].cluster != lg.nodes[w].cluster
                    || (!cons.is_empty() && cons.contains(&(v, w)))
                {
                    continue;
                }
                if left_of != Some(v) {
                    neighbor_keys(lg, v, true, &mut a[0]);
                    neighbor_keys(lg, v, false, &mut a[1]);
                }
                neighbor_keys(lg, w, true, &mut b[0]);
                neighbor_keys(lg, w, false, &mut b[1]);
                let (d0, d1) = pair_crossings(&a[0], &b[0]);
                let (u0, u1) = pair_crossings(&a[1], &b[1]);
                let c = (d0 + u0, d1 + u1);
                let (c0, c1) = c;
                if c1 < c0 || (reverse && c1 == c0 && c0 > 0) {
                    lg.ranks[r].swap(i, i + 1);
                    lg.nodes[v].order = i + 1;
                    lg.nodes[w].order = i;
                    // v moves right and is the next pair's left node; its lists
                    // (positions of its neighbors) did not change.
                    left_of = Some(v);
                    if c1 < c0 {
                        next[r] = true;
                        if r > 0 {
                            next[r - 1] = true;
                        }
                        if r + 1 < nranks {
                            next[r + 1] = true;
                        }
                    }
                } else {
                    std::mem::swap(&mut a, &mut b);
                    left_of = Some(w);
                }
            }
        }
        candidate = next;
    }
}

const MAX_ITER: usize = 24;
const MIN_QUIT: usize = 8;

/// Minimizes crossings from several initial orders (depth- and breadth-first,
/// from the sources and from the sinks) and keeps the best result.
pub fn mincross(ctx: &Ctx, lg: &mut LGraph) {
    let starts: &[(bool, bool)] = if lg.nodes.len() > 4000 {
        &[(false, false)]
    } else {
        &[(false, false), (true, false), (false, true), (true, true)]
    };
    let iters = if starts.len() > 1 {
        MAX_ITER
    } else {
        MAX_ITER / 2
    };
    let run = |&(bfs, bottom): &(bool, bool)| {
        let mut l = lg.clone();
        init_order(&mut l, bfs, bottom);
        let c = refine(ctx, &mut l, iters, MIN_QUIT);
        (c, l.ranks, l.cl_rank)
    };
    // The starts are independent: run them on threads where there are threads
    // and the graph is big enough to pay for them. Ties go to the earlier start,
    // so the result does not depend on scheduling.
    let parallel = cfg!(not(target_arch = "wasm32")) && starts.len() > 1 && lg.nodes.len() >= 64;
    let results: Vec<(usize, Vec<Vec<usize>>, Vec<usize>)> = if parallel {
        std::thread::scope(|sc| {
            let handles: Vec<_> = starts.iter().map(|st| sc.spawn(move || run(st))).collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("mincross thread"))
                .collect()
        })
    } else {
        let mut out = Vec::new();
        for st in starts {
            let r = run(st);
            let done = r.0 == 0;
            out.push(r);
            if done {
                break;
            }
        }
        out
    };
    let (_, ranks, cl_rank) = results
        .into_iter()
        .reduce(|best, r| if r.0 < best.0 { r } else { best })
        .expect("at least one start");
    lg.ranks = ranks;
    lg.cl_rank = cl_rank;
    set_orders(lg);
}

/// Median/transpose iterations from the current order; returns the crossings.
fn refine(ctx: &Ctx, lg: &mut LGraph, max_iter: usize, min_quit: usize) -> usize {
    let has_clusters = !ctx.clusters.is_empty();
    let nranks = lg.ranks.len();
    let mut cons_by_rank: Vec<Vec<(usize, usize)>> = vec![Vec::new(); nranks];
    for &(a, b) in &lg.constraints {
        cons_by_rank[lg.nodes[a].rank].push((a, b));
    }
    let cons: std::collections::HashSet<(usize, usize)> = lg.constraints.iter().copied().collect();
    // Make clusters contiguous from the initial order.
    if has_clusters {
        update_cluster_order(ctx, lg);
        let keys: Vec<Option<f64>> = lg.nodes.iter().map(|n| Some(n.order as f64)).collect();
        for r in 0..nranks {
            sort_rank(lg, r, &keys, true);
        }
    }
    for r in 0..nranks {
        apply_constraints(lg, r, &cons_by_rank);
    }
    // (flat neighbor, this node comes after it)
    let mut flat_nb: Vec<Vec<(usize, bool)>> = vec![Vec::new(); lg.nodes.len()];
    for f in &lg.flats {
        flat_nb[f.head].push((f.tail, true));
        flat_nb[f.tail].push((f.head, false));
    }
    let snapshot = |lg: &LGraph| (lg.ranks.clone(), lg.cl_rank.clone());
    let mut best = snapshot(lg);
    let mut best_cross = total_crossings(lg);
    if best_cross == 0 && !has_clusters {
        return 0;
    }
    let mut stale = 0;
    for iter in 0..max_iter {
        if has_clusters {
            update_cluster_order(ctx, lg);
        }
        let down = iter % 2 == 0;
        let rank_seq: Vec<usize> = if down {
            (1..nranks).collect()
        } else {
            (0..nranks.saturating_sub(1)).rev().collect()
        };
        let mut keys: Vec<Option<f64>> = vec![None; lg.nodes.len()];
        for r in rank_seq {
            for &v in &lg.ranks[r] {
                let adj = if down { &lg.inn[v] } else { &lg.out[v] };
                let p: Vec<f64> = adj
                    .iter()
                    .map(|&e| {
                        let ed = &lg.edges[e];
                        let (u, port) = if down {
                            (ed.tail, ed.tail_port)
                        } else {
                            (ed.head, ed.head_port)
                        };
                        // Ports shift the position within the neighbor's slot.
                        let nd = &lg.nodes[u];
                        let width = (nd.lw + nd.rw).max(1.0);
                        lg.pos(u) as f64 + (port / width).clamp(-0.45, 0.45)
                    })
                    .collect();
                keys[v] = median(p);
            }
            // Nodes attached only by flat edges follow their flat neighbor.
            for &v in &lg.ranks[r] {
                if keys[v].is_none() {
                    for &(u, after) in &flat_nb[v] {
                        if let Some(k) = keys[u] {
                            keys[v] = Some(k + if after { 0.01 } else { -0.01 });
                            break;
                        }
                    }
                }
            }
            sort_rank(lg, r, &keys, has_clusters);
            apply_constraints(lg, r, &cons_by_rank);
        }
        transpose(lg, &cons, iter % 4 >= 2);
        let c = total_crossings(lg);
        if c < best_cross {
            best = snapshot(lg);
            best_cross = c;
            stale = 0;
        } else {
            stale += 1;
        }
        if best_cross == 0 || stale >= min_quit {
            break;
        }
    }
    (lg.ranks, lg.cl_rank) = best;
    set_orders(lg);
    transpose(lg, &cons, false);
    total_crossings(lg)
}
