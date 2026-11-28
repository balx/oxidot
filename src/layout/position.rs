//! Coordinate assignment (section 4): x by network simplex on the auxiliary graph,
//! y from rank heights and separations.

use super::Ctx;
use super::ns;
use super::order::{LGraph, LKind};

pub fn position(ctx: &Ctx, lg: &mut LGraph) {
    xcoords(ctx, lg);
    ycoords(ctx, lg);
    balance(ctx, lg);
}

fn is_real(lg: &LGraph, v: usize) -> bool {
    matches!(lg.nodes[v].kind, LKind::Real(_))
}

fn xcoords(ctx: &Ctx, lg: &mut LGraph) {
    let nl = lg.nodes.len();
    let mut n = nl;
    let mut edges: Vec<ns::Edge> = Vec::new();
    let sep = ctx.s.nodesep;
    // Separation between neighbors in a rank.
    for rank in &lg.ranks {
        for w in rank.windows(2) {
            let (u, v) = (w[0], w[1]);
            let s = if is_real(lg, u) && is_real(lg, v) {
                sep
            } else {
                sep / 2.0
            };
            edges.push(ns::Edge {
                tail: u,
                head: v,
                minlen: (lg.nodes[u].rw + lg.nodes[v].lw + s).ceil() as i64,
                weight: 0,
            });
        }
    }
    // Edge straightening: aux node per layered edge (Omega = 1, 2, 8).
    for e in &lg.edges {
        let (u, v) = (e.tail, e.head);
        let omega = match (is_real(lg, u), is_real(lg, v)) {
            (true, true) => 1.0,
            (false, false) => 8.0,
            _ => 2.0,
        };
        let w = (e.weight * omega).round() as i64;
        if w == 0 {
            continue;
        }
        let c = e.tail_port.max(e.head_port);
        let aux = n;
        n += 1;
        edges.push(ns::Edge {
            tail: aux,
            head: u,
            minlen: (c - e.tail_port).round() as i64,
            weight: w,
        });
        edges.push(ns::Edge {
            tail: aux,
            head: v,
            minlen: (c - e.head_port).round() as i64,
            weight: w,
        });
    }
    // Flat edges pull their endpoints together.
    for f in &lg.flats {
        let w: f64 = f
            .edges
            .iter()
            .map(|&e| {
                super::attr_f64(ctx.g.edges[e].attrs.get("weight"))
                    .unwrap_or(1.0)
                    .max(0.0)
            })
            .sum();
        let w = w.round() as i64;
        if w == 0 {
            continue;
        }
        let aux = n;
        n += 1;
        for v in [f.tail, f.head] {
            edges.push(ns::Edge {
                tail: aux,
                head: v,
                minlen: 0,
                weight: w,
            });
        }
    }
    let x = ns::solve_with(n, &edges, 100 * nl + 1000, true);
    for v in 0..nl {
        lg.nodes[v].x = x[v] as f64;
    }
    // Disconnected parts of the aux graph are normalized independently: lay the
    // components out left to right in rank order so they never overlap.
    pack_components(lg, &edges, n);
}

/// Shifts aux-graph components so that they appear left to right without overlap.
fn pack_components(lg: &mut LGraph, edges: &[ns::Edge], n: usize) {
    let nl = lg.nodes.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for e in edges {
        let (a, b) = (find(&mut parent, e.tail), find(&mut parent, e.head));
        if a != b {
            parent[a.max(b)] = a.min(b);
        }
    }
    let comp: Vec<usize> = (0..nl).map(|v| find(&mut parent, v)).collect();
    let mut comps: Vec<usize> = comp.clone();
    comps.sort_unstable();
    comps.dedup();
    if comps.len() <= 1 {
        return;
    }
    // Rank neighbors always share a component (separation edges), so components
    // only differ for disconnected graphs; place them by first appearance.
    let mut order: Vec<usize> = Vec::new();
    for v in 0..nl {
        if !order.contains(&comp[v]) {
            order.push(comp[v]);
        }
    }
    let mut offset = 0.0;
    for c in order {
        let members: Vec<usize> = (0..nl).filter(|&v| comp[v] == c).collect();
        let min = members
            .iter()
            .map(|&v| lg.nodes[v].x - lg.nodes[v].lw)
            .fold(f64::MAX, f64::min);
        let max = members
            .iter()
            .map(|&v| lg.nodes[v].x + lg.nodes[v].rw)
            .fold(f64::MIN, f64::max);
        for &v in &members {
            lg.nodes[v].x += offset - min;
        }
        offset += max - min + 18.0;
    }
}

/// Centers nodes whose position is not determined by the objective: each node is
/// moved to the middle of its optimal interval, within the room its neighbors leave.
fn balance(ctx: &Ctx, lg: &mut LGraph) {
    let sep = ctx.s.nodesep;
    // Packed runs of virtual nodes free up from the outside in, so sweep in both
    // directions until nothing moves.
    for pass in 0..40 {
        let mut moved = false;
        for r in 0..lg.ranks.len() {
            let len = lg.ranks[r].len();
            for k in 0..len {
                let i = if pass % 2 == 0 { k } else { len - 1 - k };
                let v = lg.ranks[r][i];
                // Real nodes keep the network simplex balance; virtual nodes (edge
                // bends and labels) are centered between their neighbors.
                // Sources and sinks (all edges on one side) are centered too.
                let one_sided = lg.inn[v].is_empty() || lg.out[v].is_empty();
                if !matches!(lg.nodes[v].kind, LKind::Virtual | LKind::Label) && !one_sided {
                    continue;
                }
                // Targets: neighbor x adjusted by ports, weighted.
                let mut targets: Vec<(f64, f64)> = Vec::new();
                for &e in lg.out[v].iter().chain(lg.inn[v].iter()) {
                    let ed = &lg.edges[e];
                    let omega = match (is_real(lg, ed.tail), is_real(lg, ed.head)) {
                        (true, true) => 1.0,
                        (false, false) => 8.0,
                        _ => 2.0,
                    };
                    let w = ed.weight * omega;
                    if w <= 0.0 {
                        continue;
                    }
                    let t = if ed.tail == v {
                        lg.nodes[ed.head].x + ed.head_port - ed.tail_port
                    } else {
                        lg.nodes[ed.tail].x + ed.tail_port - ed.head_port
                    };
                    targets.push((t, w));
                }
                if targets.is_empty() {
                    continue;
                }
                targets.sort_by(|a, b| a.0.total_cmp(&b.0));
                let total: f64 = targets.iter().map(|t| t.1).sum();
                let mut acc = 0.0;
                let (mut lo, mut hi) = (targets[0].0, targets[targets.len() - 1].0);
                for k in 0..targets.len() {
                    acc += targets[k].1;
                    if (acc - total / 2.0).abs() < 1e-9 {
                        lo = targets[k].0;
                        hi = targets[k + 1].0;
                        break;
                    }
                    if acc > total / 2.0 {
                        lo = targets[k].0;
                        hi = targets[k].0;
                        break;
                    }
                }
                let x = lg.nodes[v].x;
                if x < lo - 1e-9 || x > hi + 1e-9 {
                    continue; // not on a plateau; NS already chose the best
                }
                // A bend with one edge up and one down sits on the straight line
                // between its neighbors (y is already known), so chains stay straight.
                let mut ideal = (lo + hi) / 2.0;
                if lg.inn[v].len() == 1 && lg.out[v].len() == 1 {
                    let a = &lg.nodes[lg.edges[lg.inn[v][0]].tail];
                    let b = &lg.nodes[lg.edges[lg.out[v][0]].head];
                    let (ax, bx) = (
                        a.x + lg.edges[lg.inn[v][0]].tail_port,
                        b.x + lg.edges[lg.out[v][0]].head_port,
                    );
                    if b.y > a.y {
                        let t = (lg.nodes[v].y - a.y) / (b.y - a.y);
                        ideal = (ax + (bx - ax) * t).clamp(lo, hi);
                    }
                }
                // Room left by the neighbors in the rank.
                let nd = &lg.nodes[v];
                let mut room_lo = f64::MIN;
                let mut room_hi = f64::MAX;
                if i > 0 {
                    let u = lg.ranks[r][i - 1];
                    let un = &lg.nodes[u];
                    let s = if is_real(lg, u) && is_real(lg, v) {
                        sep
                    } else {
                        sep / 2.0
                    };
                    room_lo = un.x + un.rw + nd.lw + s;
                }
                if i + 1 < lg.ranks[r].len() {
                    let u = lg.ranks[r][i + 1];
                    let un = &lg.nodes[u];
                    let s = if is_real(lg, u) && is_real(lg, v) {
                        sep
                    } else {
                        sep / 2.0
                    };
                    room_hi = un.x - un.lw - nd.rw - s;
                }
                let (a, b) = (lo.max(room_lo), hi.min(room_hi));
                if a > b {
                    continue;
                }
                let target = ideal.clamp(a, b).round();
                let target = target.clamp(a.ceil().min(b), b.floor().max(a));
                if (target - x).abs() >= 1.0 {
                    lg.nodes[v].x = target;
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

/// Assigns y (in layout orientation, top rank at the smallest y): each rank is
/// as tall as its tallest node, and ranks are `ranksep` apart.
fn ycoords(ctx: &Ctx, lg: &mut LGraph) {
    let nr = lg.ranks.len();
    let ranksep = if ctx.has_edge_labels {
        ctx.s.ranksep / 2.0
    } else {
        ctx.s.ranksep
    };
    let mut above = vec![0.0f64; nr];
    let mut below = vec![0.0f64; nr];
    for v in 0..lg.nodes.len() {
        let nd = &lg.nodes[v];
        above[nd.rank] = above[nd.rank].max(nd.ht_above);
        below[nd.rank] = below[nd.rank].max(nd.ht_below);
    }
    let mut y = vec![0.0f64; nr];
    for r in 0..nr {
        y[r] = if r == 0 {
            above[0]
        } else {
            y[r - 1] + below[r - 1] + ranksep + above[r]
        };
    }
    for v in 0..lg.nodes.len() {
        let r = lg.nodes[v].rank;
        lg.nodes[v].y = y[r];
    }
}
