//! Rank assignment: rank constraints, cycle breaking, and network simplex.
//!
//! By default clusters are ranked recursively like classic dot: each cluster is
//! ranked on its own, then treated as one unit (with internal rank offsets) by its
//! parent, which keeps clusters compact. `newrank=true` (or `clusterrank=global`)
//! ranks all nodes in one problem instead.

use super::ns;
use super::{Ctx, attr_bool, attr_f64};
use crate::graph::NodeId;

struct Uf(Vec<usize>);

impl Uf {
    fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            // Keep the smaller index as root so classes follow input order.
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            self.0[hi] = lo;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Same,
    Min,
    Source,
    Max,
    Sink,
}

/// One ranking problem over `n` units.
#[derive(Default)]
struct Level {
    n: usize,
    /// (tail, head, minlen, weight)
    edges: Vec<(usize, usize, i64, i64)>,
    sets: Vec<(Kind, Vec<usize>)>,
}

fn solve(level: &Level, scale: i64) -> Vec<i64> {
    let n = level.n;
    let mut uf = Uf((0..n).collect());
    let mut min_units: Vec<usize> = Vec::new();
    let mut max_units: Vec<usize> = Vec::new();
    let (mut source, mut sink) = (false, false);
    for (kind, units) in &level.sets {
        for w in units.windows(2) {
            uf.union(w[0], w[1]);
        }
        match kind {
            Kind::Min => min_units.extend(units),
            Kind::Source => {
                min_units.extend(units);
                source = true;
            }
            Kind::Max => max_units.extend(units),
            Kind::Sink => {
                max_units.extend(units);
                sink = true;
            }
            Kind::Same => {}
        }
    }
    for w in min_units.windows(2) {
        uf.union(w[0], w[1]);
    }
    for w in max_units.windows(2) {
        uf.union(w[0], w[1]);
    }
    let class: Vec<usize> = (0..n).map(|v| uf.find(v)).collect();
    let min_class = min_units.first().map(|&v| class[v]);
    let max_class = max_units.first().map(|&v| class[v]);
    let mut edges: Vec<(usize, usize, i64, i64)> = Vec::new();
    for &(t, h, minlen, weight) in &level.edges {
        let (mut t, mut h) = (class[t], class[h]);
        if t == h {
            continue;
        }
        let mut minlen = minlen;
        if Some(h) == min_class || Some(t) == max_class {
            std::mem::swap(&mut t, &mut h);
            minlen = minlen.max(0);
        }
        edges.push((t, h, minlen, weight));
    }
    // Break cycles: DFS in input order, reversing edges that point back into the stack.
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, e) in edges.iter().enumerate() {
        out[e.0].push(i);
    }
    let mut state = vec![0u8; n];
    let mut reverse = vec![false; edges.len()];
    for root in 0..n {
        if class[root] != root || state[root] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
        state[root] = 1;
        while let Some(&mut (v, ref mut i)) = stack.last_mut() {
            if *i < out[v].len() {
                let e = out[v][*i];
                *i += 1;
                let h = edges[e].1;
                match state[h] {
                    0 => {
                        state[h] = 1;
                        stack.push((h, 0));
                    }
                    1 => reverse[e] = true,
                    _ => {}
                }
            } else {
                state[v] = 2;
                stack.pop();
            }
        }
    }
    let mut ns_edges: Vec<ns::Edge> = edges
        .iter()
        .zip(&reverse)
        .map(|(&(t, h, minlen, weight), &rev)| {
            if rev {
                // A reversed edge keeps its length requirement in the new direction.
                ns::Edge {
                    tail: h,
                    head: t,
                    minlen: minlen.abs(),
                    weight,
                }
            } else {
                ns::Edge {
                    tail: t,
                    head: h,
                    minlen,
                    weight,
                }
            }
        })
        .collect();
    for v in 0..n {
        if class[v] != v {
            continue;
        }
        if let Some(m) = min_class
            && m != v
        {
            ns_edges.push(ns::Edge {
                tail: m,
                head: v,
                minlen: if source { scale } else { 0 },
                weight: 0,
            });
        }
        if let Some(m) = max_class
            && m != v
        {
            ns_edges.push(ns::Edge {
                tail: v,
                head: m,
                minlen: if sink { scale } else { 0 },
                weight: 0,
            });
        }
    }
    let r = ns::solve(n, &ns_edges, usize::MAX);
    (0..n).map(|v| r[class[v]]).collect()
}

fn set_kind(r: &str) -> Option<Kind> {
    Some(match r {
        "same" => Kind::Same,
        "min" => Kind::Min,
        "source" => Kind::Source,
        "max" => Kind::Max,
        "sink" => Kind::Sink,
        _ => return None,
    })
}

/// Returns the rank of every real node (0-based, doubled when edges have labels).
pub fn rank(ctx: &Ctx) -> Vec<i32> {
    let g = ctx.g;
    let n = g.nodes.len();
    let scale = if ctx.has_edge_labels { 2 } else { 1 };
    let global = attr_bool(g.attrs.get("newrank")) == Some(true)
        || g.attrs
            .get("clusterrank")
            .is_some_and(|c| c == "global" || c == "none")
        || ctx.clusters.is_empty();
    // Edges usable for ranking: (tail, head, minlen, weight).
    let redges: Vec<(NodeId, NodeId, i64, i64)> = g
        .edges
        .iter()
        .filter(|e| attr_bool(e.attrs.get("constraint")) != Some(false) && e.tail != e.head)
        .map(|e| {
            let minlen = attr_f64(e.attrs.get("minlen")).unwrap_or(1.0).max(0.0) as i64 * scale;
            let weight = attr_f64(e.attrs.get("weight")).unwrap_or(1.0).max(0.0) as i64;
            (e.tail, e.head, minlen, weight)
        })
        .collect();
    // Nearest enclosing cluster of each subgraph (itself if it is one).
    let sg_cluster: Vec<Option<usize>> = {
        let mut by_sg = vec![None; g.subgraphs.len()];
        for (c, cl) in ctx.clusters.iter().enumerate() {
            by_sg[cl.subgraph] = Some(c);
        }
        (0..g.subgraphs.len())
            .map(|s| {
                let mut cur = Some(s);
                while let Some(x) = cur {
                    if let Some(c) = by_sg[x] {
                        return Some(c);
                    }
                    cur = g.subgraphs[x].parent;
                }
                None
            })
            .collect()
    };
    if global {
        let mut level = Level {
            n,
            edges: redges.clone(),
            sets: Vec::new(),
        };
        for sg in &g.subgraphs {
            if let Some(k) = sg.attrs.get("rank").and_then(set_kind)
                && !sg.nodes.is_empty()
            {
                level.sets.push((k, sg.nodes.clone()));
            }
        }
        let mut r = solve(&level, scale);
        balance(ctx, &redges, &mut r);
        return r.into_iter().map(|r| r as i32).collect();
    }
    let paths: Vec<Vec<usize>> = (0..n)
        .map(|v| ctx.cluster_path(ctx.nodes[v].cluster))
        .collect();
    // Group edges by the deepest cluster containing both endpoints.
    let nc = ctx.clusters.len();
    let mut level_edges: Vec<Vec<usize>> = vec![Vec::new(); nc + 1];
    for (i, &(t, h, _, _)) in redges.iter().enumerate() {
        let l = ctx.lca(ctx.nodes[t].cluster, ctx.nodes[h].cluster);
        level_edges[l.unwrap_or(nc)].push(i);
    }
    let mut local = vec![0i64; n];
    // Process clusters deepest first, then the root.
    let mut order: Vec<usize> = (0..nc).collect();
    order.sort_by_key(|&c| std::cmp::Reverse(ctx.clusters[c].depth));
    let levels: Vec<Option<usize>> = order.into_iter().map(Some).chain([None]).collect();
    for lvl in levels {
        let depth = lvl.map_or(0, |c| ctx.clusters[c].depth + 1);
        let in_level = |v: usize| match lvl {
            None => true,
            Some(c) => paths[v].get(depth - 1) == Some(&c),
        };
        // Units: direct nodes and child clusters.
        let mut unit_of_node: Vec<usize> = vec![usize::MAX; n];
        let mut unit_of_cluster: std::collections::HashMap<usize, usize> = Default::default();
        let mut members: Vec<usize> = Vec::new();
        let mut nunits = 0;
        for v in 0..n {
            if !in_level(v) {
                continue;
            }
            members.push(v);
            unit_of_node[v] = match paths[v].get(depth) {
                Some(&child) => *unit_of_cluster.entry(child).or_insert_with(|| {
                    nunits += 1;
                    nunits - 1
                }),
                None => {
                    nunits += 1;
                    nunits - 1
                }
            };
        }
        let mut level = Level {
            n: nunits,
            ..Default::default()
        };
        for &i in &level_edges[lvl.unwrap_or(nc)] {
            let (t, h, minlen, weight) = redges[i];
            let (ut, uh) = (unit_of_node[t], unit_of_node[h]);
            if ut == uh || ut == usize::MAX || uh == usize::MAX {
                continue;
            }
            level
                .edges
                .push((ut, uh, minlen + local[t] - local[h], weight));
        }
        for (s, sg) in g.subgraphs.iter().enumerate() {
            if sg_cluster[s] != lvl || sg.nodes.is_empty() {
                continue;
            }
            if let Some(k) = sg.attrs.get("rank").and_then(set_kind) {
                let mut units: Vec<usize> = sg
                    .nodes
                    .iter()
                    .map(|&v| unit_of_node[v])
                    .filter(|&u| u != usize::MAX)
                    .collect();
                units.dedup();
                if !units.is_empty() {
                    level.sets.push((k, units));
                }
            }
        }
        let r = solve(&level, scale);
        for v in members {
            local[v] += r[unit_of_node[v]];
        }
    }
    let min = local.iter().copied().min().unwrap_or(0);
    for r in &mut local {
        *r -= min;
    }
    balance(ctx, &redges, &mut local);
    local.into_iter().map(|r| r as i32).collect()
}

/// Rank balancing (section 2.4): a node with equal in- and out-edge weight can sit
/// on any rank between its neighbors; move it to the least crowded one.
fn balance(ctx: &Ctx, edges: &[(NodeId, NodeId, i64, i64)], rank: &mut [i64]) {
    let n = rank.len();
    // Nodes in rank constraints or clusters keep their rank.
    let mut fixed = vec![false; n];
    for sg in &ctx.g.subgraphs {
        if sg.attrs.get("rank").and_then(set_kind).is_some() {
            for &v in &sg.nodes {
                fixed[v] = true;
            }
        }
    }
    for v in 0..n {
        if ctx.nodes[v].cluster.is_some() {
            fixed[v] = true;
        }
    }
    let mut inw = vec![0i64; n];
    let mut outw = vec![0i64; n];
    // (neighbor, minlen, neighbor is above)
    let mut adj: Vec<Vec<(usize, i64, bool)>> = vec![Vec::new(); n];
    for &(t, h, minlen, w) in edges {
        let (a, b) = if rank[t] <= rank[h] { (t, h) } else { (h, t) };
        if rank[a] == rank[b] {
            fixed[a] = true;
            fixed[b] = true;
            continue;
        }
        outw[a] += w;
        inw[b] += w;
        adj[a].push((b, minlen, false));
        adj[b].push((a, minlen, true));
    }
    let maxr = rank.iter().copied().max().unwrap_or(0).max(0) as usize;
    let mut count = vec![0usize; maxr + 1];
    for &r in rank.iter() {
        count[r as usize] += 1;
    }
    for v in 0..n {
        if fixed[v] || inw[v] != outw[v] || inw[v] == 0 {
            continue;
        }
        let (mut lo, mut hi) = (i64::MIN, i64::MAX);
        for &(u, minlen, above) in &adj[v] {
            if above {
                lo = lo.max(rank[u] + minlen);
            } else {
                hi = hi.min(rank[u] - minlen);
            }
        }
        let mut best = rank[v];
        for r in lo.max(0)..=hi.min(maxr as i64) {
            if count[r as usize] < count[best as usize] {
                best = r;
            }
        }
        if best != rank[v] {
            count[rank[v] as usize] -= 1;
            count[best as usize] += 1;
            rank[v] = best;
        }
    }
}
