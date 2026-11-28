//! Coordinate assignment (section 4): x by network simplex on the auxiliary graph,
//! y from rank heights and separations, plus cluster boxes.

use super::Ctx;
use super::ns;
use super::order::{LGraph, LKind};

/// Cluster extents in layout space, filled by `position`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CBox {
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
    pub used: bool,
}

/// Above this many layered nodes, x coordinates use Brandes-Koepf (linear time)
/// instead of network simplex (dot's method, which is superlinear).
const NS_LIMIT: usize = 2500;

pub fn position(ctx: &Ctx, lg: &mut LGraph) {
    if lg.nodes.len() > NS_LIMIT {
        super::bk::xcoords(ctx, lg);
    } else {
        xcoords(ctx, lg);
        ycoords(ctx, lg);
        balance(ctx, lg);
        return;
    }
    ycoords(ctx, lg);
}

/// Minimum distance between the centers of rank neighbors u (left) and v,
/// including the margins of clusters that separate them.
pub fn separation(ctx: &Ctx, lg: &LGraph, u: usize, v: usize) -> f64 {
    let (pu, pv) = (&lg.paths[u], &lg.paths[v]);
    let k = pu.iter().zip(pv.iter()).take_while(|(a, b)| a == b).count();
    let margins: f64 = pu[k..].iter().map(|&c| ctx.clusters[c].margin).sum::<f64>()
        + pv[k..]
            .iter()
            .map(|&c| ctx.clusters[c].margin + cluster_label_across(ctx, c))
            .sum::<f64>();
    let s = if is_real(lg, u) && is_real(lg, v) {
        ctx.s.nodesep
    } else {
        ctx.s.nodesep / 2.0
    };
    lg.nodes[u].rw + lg.nodes[v].lw + s + margins
}

fn is_real(lg: &LGraph, v: usize) -> bool {
    matches!(lg.nodes[v].kind, LKind::Real(_))
}

/// Space the label of cluster c needs across ranks (layout orientation).
pub fn cluster_label_across(ctx: &Ctx, c: usize) -> f64 {
    match &ctx.clusters[c].label {
        Some(l) if ctx.s.rankdir.horizontal() => l.size().1 + 8.0,
        _ => 0.0,
    }
}

/// Space the label of cluster c needs along ranks (layout orientation).
pub fn cluster_label_along(ctx: &Ctx, c: usize) -> f64 {
    match &ctx.clusters[c].label {
        Some(l) if !ctx.s.rankdir.horizontal() => l.size().1 + 8.0,
        _ => 0.0,
    }
}

fn xcoords(ctx: &Ctx, lg: &mut LGraph) {
    let nl = lg.nodes.len();
    let nc = ctx.clusters.len();
    let cl_ln = |c: usize| nl + 2 * c;
    let cl_rn = |c: usize| nl + 2 * c + 1;
    let mut n = nl + 2 * nc;
    let mut edges: Vec<ns::Edge> = Vec::new();
    let sep = ctx.s.nodesep;
    let ceil = |x: f64| x.ceil() as i64;
    // Separation between neighbors in a rank.
    for rank in &lg.ranks {
        for w in rank.windows(2) {
            let (u, v) = (w[0], w[1]);
            let (pu, pv) = (&lg.paths[u], &lg.paths[v]);
            let k = pu.iter().zip(pv.iter()).take_while(|(a, b)| a == b).count();
            let (left, lo) = match pu.get(k) {
                Some(&c) => (cl_rn(c), 0.0),
                None => (u, lg.nodes[u].rw),
            };
            let (right, ro) = match pv.get(k) {
                Some(&c) => (cl_ln(c), cluster_label_across(ctx, c)),
                None => (v, lg.nodes[v].lw),
            };
            let mut s = if is_real(lg, u) && is_real(lg, v) {
                sep
            } else {
                sep / 2.0
            };
            // Measured from dot: a node next to a cluster keeps nodesep to the
            // cluster's member, so the cluster margin eats into the gap.
            match (pu.get(k), pv.get(k)) {
                (Some(&c), None) | (None, Some(&c)) => s = (s - ctx.clusters[c].margin).max(2.0),
                _ => {}
            }
            edges.push(ns::Edge {
                tail: left,
                head: right,
                minlen: ceil(lo + ro + s),
                weight: 0,
            });
        }
    }
    // Cluster containment.
    let mut used = vec![false; nc];
    for v in 0..nl {
        if let Some(&c) = lg.paths[v].last() {
            let m = ctx.clusters[c].margin;
            let nd = &lg.nodes[v];
            edges.push(ns::Edge {
                tail: cl_ln(c),
                head: v,
                minlen: ceil(nd.lw + m + cluster_label_across(ctx, c)),
                weight: 0,
            });
            edges.push(ns::Edge {
                tail: v,
                head: cl_rn(c),
                minlen: ceil(nd.rw + m),
                weight: 0,
            });
            for &a in &lg.paths[v] {
                used[a] = true;
            }
        }
    }
    for c in 0..nc {
        if !used[c] {
            continue;
        }
        let along = match &ctx.clusters[c].label {
            Some(l) if !ctx.s.rankdir.horizontal() => l.size().0 + 16.0,
            _ => 0.0,
        };
        // Keep clusters compact.
        edges.push(ns::Edge {
            tail: cl_ln(c),
            head: cl_rn(c),
            minlen: ceil(along),
            weight: 1,
        });
        if let Some(p) = ctx.clusters[c].parent {
            let m = ctx.clusters[p].margin;
            edges.push(ns::Edge {
                tail: cl_ln(p),
                head: cl_ln(c),
                minlen: ceil(m + cluster_label_across(ctx, p)),
                weight: 0,
            });
            edges.push(ns::Edge {
                tail: cl_rn(c),
                head: cl_rn(p),
                minlen: ceil(m),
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
    for c in 0..nc {
        if used[c] {
            lg.cl_bounds[c] = Some((x[cl_ln(c)] as f64, x[cl_rn(c)] as f64));
        }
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
                    room_lo = if un.cluster == nd.cluster {
                        let s = if is_real(lg, u) && is_real(lg, v) {
                            sep
                        } else {
                            sep / 2.0
                        };
                        un.x + un.rw + nd.lw + s
                    } else {
                        x
                    };
                }
                if i + 1 < lg.ranks[r].len() {
                    let u = lg.ranks[r][i + 1];
                    let un = &lg.nodes[u];
                    room_hi = if un.cluster == nd.cluster {
                        let s = if is_real(lg, u) && is_real(lg, v) {
                            sep
                        } else {
                            sep / 2.0
                        };
                        un.x - un.lw - nd.rw - s
                    } else {
                        x
                    };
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

/// Assigns y (in layout orientation, top rank at the smallest y) and returns nothing;
/// cluster boxes are computed in `cluster_boxes`.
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
    // Effective extents including cluster margins and labels.
    let (eff_above, eff_below) = cluster_extents(ctx, lg, &above, &below);
    let mut y = vec![0.0f64; nr];
    for r in 0..nr {
        if r == 0 {
            y[0] = eff_above[0];
        } else {
            let normal = below[r - 1] + ranksep + above[r];
            let clusters = eff_below[r - 1] + eff_above[r] + 8.0;
            y[r] = y[r - 1] + normal.max(clusters);
        }
    }
    for v in 0..lg.nodes.len() {
        let r = lg.nodes[v].rank;
        lg.nodes[v].y = y[r];
    }
}

/// Per-rank extents above/below the rank line, grown by cluster margins and labels
/// for clusters that start or end on that rank.
fn cluster_extents(ctx: &Ctx, lg: &LGraph, above: &[f64], below: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let nr = lg.ranks.len();
    let mut eff_above = above.to_vec();
    let mut eff_below = below.to_vec();
    let nc = ctx.clusters.len();
    if nc == 0 {
        return (eff_above, eff_below);
    }
    let spans = cluster_spans(ctx, lg);
    // Total margin stacked above rank r by clusters starting there.
    for (c, span) in spans.iter().enumerate() {
        let Some((top, bottom)) = *span else { continue };
        let _ = nr;
        // Every ancestor that also starts on this rank adds its own margin;
        // summing per cluster gives the nesting depth naturally.
        let m = ctx.clusters[c].margin;
        let lab = if ctx.clusters[c].label_top {
            cluster_label_along(ctx, c)
        } else {
            0.0
        };
        let lab_b = if !ctx.clusters[c].label_top {
            cluster_label_along(ctx, c)
        } else {
            0.0
        };
        let depth_top = nested_depth(ctx, &spans, c, true);
        let depth_bot = nested_depth(ctx, &spans, c, false);
        eff_above[top] = eff_above[top].max(above[top] + depth_top + m + lab);
        eff_below[bottom] = eff_below[bottom].max(below[bottom] + depth_bot + m + lab_b);
    }
    (eff_above, eff_below)
}

/// Extra extent from descendant clusters sharing the same top (or bottom) rank.
fn nested_depth(ctx: &Ctx, spans: &[Option<(usize, usize)>], c: usize, top: bool) -> f64 {
    let Some((t, b)) = spans[c] else { return 0.0 };
    let mut best = 0.0f64;
    for (d, cl) in ctx.clusters.iter().enumerate() {
        if cl.parent != Some(c) {
            continue;
        }
        if let Some((dt, db)) = spans[d]
            && ((top && dt == t) || (!top && db == b))
        {
            let lab = if top == cl.label_top {
                cluster_label_along(ctx, d)
            } else {
                0.0
            };
            best = best.max(cl.margin + lab + nested_depth(ctx, spans, d, top));
        }
    }
    best
}

pub fn cluster_spans(ctx: &Ctx, lg: &LGraph) -> Vec<Option<(usize, usize)>> {
    let mut spans: Vec<Option<(usize, usize)>> = vec![None; ctx.clusters.len()];
    for v in 0..lg.nodes.len() {
        let r = lg.nodes[v].rank;
        for &c in &lg.paths[v] {
            spans[c] = Some(match spans[c] {
                None => (r, r),
                Some((a, b)) => (a.min(r), b.max(r)),
            });
        }
    }
    spans
}

/// Cluster boxes in layout space (x across ranks, y along ranks).
pub fn cluster_boxes(ctx: &Ctx, lg: &LGraph) -> Vec<CBox> {
    let nc = ctx.clusters.len();
    let mut boxes = vec![CBox::default(); nc];
    let spans = cluster_spans(ctx, lg);
    // Rank heights for vertical extents.
    let nr = lg.ranks.len();
    let mut above = vec![0.0f64; nr];
    let mut below = vec![0.0f64; nr];
    let mut ry = vec![0.0f64; nr];
    for nd in &lg.nodes {
        above[nd.rank] = above[nd.rank].max(nd.ht_above);
        below[nd.rank] = below[nd.rank].max(nd.ht_below);
        ry[nd.rank] = nd.y;
    }
    // Process deepest clusters first so parents can include children.
    let mut idx: Vec<usize> = (0..nc).collect();
    idx.sort_by_key(|&c| std::cmp::Reverse(ctx.clusters[c].depth));
    for c in idx {
        let Some((t, b)) = spans[c] else { continue };
        let m = ctx.clusters[c].margin;
        let mut x0 = f64::MAX;
        let mut x1 = f64::MIN;
        for v in 0..lg.nodes.len() {
            if lg.paths[v].last() == Some(&c) {
                let nd = &lg.nodes[v];
                if matches!(nd.kind, LKind::Skeleton) {
                    continue;
                }
                x0 = x0.min(nd.x - nd.lw - m - cluster_label_across(ctx, c));
                x1 = x1.max(nd.x + nd.rw + m);
            }
        }
        let mut y0 = ry[t] - above[t] - m;
        let mut y1 = ry[b] + below[b] + m;
        if ctx.clusters[c].label_top {
            y0 -= cluster_label_along(ctx, c);
        } else {
            y1 += cluster_label_along(ctx, c);
        }
        for (d, cl) in ctx.clusters.iter().enumerate() {
            if cl.parent == Some(c) && boxes[d].used {
                x0 = x0.min(boxes[d].x0 - m - cluster_label_across(ctx, c));
                x1 = x1.max(boxes[d].x1 + m);
                y0 = y0.min(
                    boxes[d].y0
                        - m
                        - if ctx.clusters[c].label_top {
                            cluster_label_along(ctx, c)
                        } else {
                            0.0
                        },
                );
                y1 = y1.max(
                    boxes[d].y1
                        + m
                        + if !ctx.clusters[c].label_top {
                            cluster_label_along(ctx, c)
                        } else {
                            0.0
                        },
                );
            }
        }
        if x0 > x1 {
            continue;
        }
        // Wide enough for the label.
        if let Some(l) = &ctx.clusters[c].label
            && !ctx.s.rankdir.horizontal()
        {
            let need = l.size().0 + 16.0;
            if x1 - x0 < need {
                let grow = (need - (x1 - x0)) / 2.0;
                x0 -= grow;
                x1 += grow;
                // Stay inside the room network simplex reserved for the cluster.
                if let Some((ln, rn)) = lg.cl_bounds[c] {
                    if x0 < ln {
                        x1 += ln - x0;
                        x0 = ln;
                    }
                    if x1 > rn {
                        x0 -= x1 - rn;
                        x1 = rn;
                    }
                }
            }
        }
        boxes[c] = CBox {
            x0,
            x1,
            y0,
            y1,
            used: true,
        };
    }
    boxes
}
