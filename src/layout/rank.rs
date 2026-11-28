//! Rank assignment: rank constraints, cycle breaking, and network simplex.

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
    r.into_iter().map(|r| r as i32).collect()
}

/// Rank balancing (section 2.4): a node with equal in- and out-edge weight can sit
/// on any rank between its neighbors; move it to the least crowded one.
fn balance(ctx: &Ctx, edges: &[(NodeId, NodeId, i64, i64)], rank: &mut [i64]) {
    let n = rank.len();
    // Nodes in rank constraints keep their rank.
    let mut fixed = vec![false; n];
    for sg in &ctx.g.subgraphs {
        if sg.attrs.get("rank").and_then(set_kind).is_some() {
            for &v in &sg.nodes {
                fixed[v] = true;
            }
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
