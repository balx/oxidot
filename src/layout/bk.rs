//! Brandes-Koepf horizontal coordinate assignment ("Fast and Simple Horizontal
//! Coordinate Assignment", 2001), used for large graphs where network simplex is
//! too slow. Blocks are compacted with a longest-path pass over the block graph,
//! which avoids the class-shift subtleties of the original compaction.

use super::Ctx;
use super::order::{LGraph, LKind};
use super::position::separation;

fn is_virtual(lg: &LGraph, v: usize) -> bool {
    matches!(lg.nodes[v].kind, LKind::Virtual | LKind::Label)
}

/// Marks type 1 conflicts: non-inner segments crossing inner (virtual-virtual) ones.
fn conflicts(lg: &LGraph) -> std::collections::HashSet<(usize, usize)> {
    let mut marked = std::collections::HashSet::new();
    let pos = |v: usize| lg.nodes[v].order as i64;
    for i in 1..lg.ranks.len().saturating_sub(1) {
        let (upper, lower) = (&lg.ranks[i], &lg.ranks[i + 1]);
        let mut k0 = 0i64;
        let mut l = 0usize;
        for l1 in 0..lower.len() {
            let v = lower[l1];
            let inner =
                is_virtual(lg, v) && lg.inn[v].iter().any(|&e| is_virtual(lg, lg.edges[e].tail));
            if l1 + 1 == lower.len() || inner {
                let k1 = if inner {
                    lg.inn[v]
                        .iter()
                        .map(|&e| lg.edges[e].tail)
                        .find(|&u| is_virtual(lg, u))
                        .map(pos)
                        .unwrap_or(upper.len() as i64 - 1)
                } else {
                    upper.len() as i64 - 1
                };
                while l <= l1 {
                    let w = lower[l];
                    for &e in &lg.inn[w] {
                        let u = lg.edges[e].tail;
                        let k = pos(u);
                        if (k < k0 || k > k1) && !(is_virtual(lg, u) && is_virtual(lg, w)) {
                            marked.insert((u, w));
                        }
                    }
                    l += 1;
                }
                k0 = k1;
            }
        }
    }
    marked
}

/// One of the four alignments: `down` aligns with upper neighbors, `left` sweeps
/// left to right. Returns x per node.
fn one(
    ctx: &Ctx,
    lg: &LGraph,
    marked: &std::collections::HashSet<(usize, usize)>,
    down: bool,
    left: bool,
) -> Vec<f64> {
    let n = lg.nodes.len();
    let mut root: Vec<usize> = (0..n).collect();
    let mut align: Vec<usize> = (0..n).collect();
    let nr = lg.ranks.len();
    let layer_seq: Vec<usize> = if down {
        (0..nr).collect()
    } else {
        (0..nr).rev().collect()
    };
    for &i in &layer_seq {
        let row = &lg.ranks[i];
        let mut r: i64 = if left { -1 } else { i64::MAX };
        let idx: Vec<usize> = if left {
            (0..row.len()).collect()
        } else {
            (0..row.len()).rev().collect()
        };
        for k in idx {
            let v = row[k];
            let mut nb: Vec<usize> = if down {
                lg.inn[v].iter().map(|&e| lg.edges[e].tail).collect()
            } else {
                lg.out[v].iter().map(|&e| lg.edges[e].head).collect()
            };
            if nb.is_empty() {
                continue;
            }
            nb.sort_by_key(|&u| lg.nodes[u].order);
            nb.dedup();
            let d = nb.len();
            let mut ms = vec![(d - 1) / 2, d / 2];
            ms.dedup();
            if !left {
                ms.reverse();
            }
            for m in ms {
                if align[v] != v {
                    break;
                }
                let u = nb[m];
                let pu = lg.nodes[u].order as i64;
                let (a, b) = if down { (u, v) } else { (v, u) };
                let ok = if left { r < pu } else { r > pu };
                if !marked.contains(&(a, b)) && ok {
                    align[u] = v;
                    root[v] = root[u];
                    align[v] = root[v];
                    r = pu;
                }
            }
        }
    }
    // Block graph: edge from the block of a node's left neighbor (in sweep order).
    let mut x = vec![f64::NAN; n];
    let mut preds: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut indeg = vec![0usize; n];
    for row in &lg.ranks {
        for w in row.windows(2) {
            let (a, b) = if left { (w[0], w[1]) } else { (w[1], w[0]) };
            let d = separation(ctx, lg, w[0], w[1]);
            let (ra, rb) = (root[a], root[b]);
            preds[rb].push((ra, d));
            indeg[rb] += 1;
        }
    }
    let _ = &mut indeg;
    // Longest path over roots in topological order (Kahn).
    let mut succ: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut deg = vec![0usize; n];
    for b in 0..n {
        for &(a, d) in &preds[b] {
            succ[a].push((b, d));
            deg[b] += 1;
        }
    }
    let mut stack: Vec<usize> = (0..n).filter(|&v| root[v] == v && deg[v] == 0).collect();
    for &v in &stack {
        x[v] = 0.0;
    }
    while let Some(a) = stack.pop() {
        for &(b, d) in &succ[a] {
            let cand = x[a] + d;
            if x[b].is_nan() || cand > x[b] {
                x[b] = cand;
            }
            deg[b] -= 1;
            if deg[b] == 0 {
                stack.push(b);
            }
        }
    }
    (0..n)
        .map(|v| {
            let xr = x[root[v]];
            let xr = if xr.is_nan() { 0.0 } else { xr };
            if left { xr } else { -xr }
        })
        .collect()
}

pub fn xcoords(ctx: &Ctx, lg: &mut LGraph) {
    let marked = conflicts(lg);
    let mut layouts: Vec<Vec<f64>> = Vec::new();
    for down in [true, false] {
        for left in [true, false] {
            layouts.push(one(ctx, lg, &marked, down, left));
        }
    }
    // Align to the narrowest layout, then take the average median.
    let width = |l: &Vec<f64>| {
        let mn = l.iter().cloned().fold(f64::MAX, f64::min);
        let mx = l.iter().cloned().fold(f64::MIN, f64::max);
        (mn, mx)
    };
    let ext: Vec<(f64, f64)> = layouts.iter().map(width).collect();
    let best = (0..4)
        .min_by(|&a, &b| (ext[a].1 - ext[a].0).total_cmp(&(ext[b].1 - ext[b].0)))
        .unwrap_or(0);
    for (i, l) in layouts.iter_mut().enumerate() {
        let left = i % 2 == 0;
        let shift = if left {
            ext[best].0 - ext[i].0
        } else {
            ext[best].1 - ext[i].1
        };
        for x in l.iter_mut() {
            *x += shift;
        }
    }
    let n = lg.nodes.len();
    for v in 0..n {
        let mut xs = [layouts[0][v], layouts[1][v], layouts[2][v], layouts[3][v]];
        xs.sort_by(|a, b| a.total_cmp(b));
        lg.nodes[v].x = ((xs[1] + xs[2]) / 2.0).round();
    }
    // Repair any separation the averaging broke.
    for r in 0..lg.ranks.len() {
        for i in 1..lg.ranks[r].len() {
            let (u, v) = (lg.ranks[r][i - 1], lg.ranks[r][i]);
            let need = lg.nodes[u].x + separation(ctx, lg, u, v).ceil();
            if lg.nodes[v].x < need {
                lg.nodes[v].x = need;
            }
        }
    }
}
