//! Edge drawing: each edge is a polyline through the virtual nodes that reserve
//! its place in every rank it crosses, written as straight Bezier segments. Then
//! everything is clipped at node boundaries and given arrowheads.

use super::order::LGraph;
use super::{Arrow, Ctx, EdgeLayout, Layout, NodeLayout, Point, attr_bool, attr_f64};
use crate::graph::{Attrs, NodeId};
use crate::shapes::{self, Kind};

type P = Point;

fn add(a: P, b: P) -> P {
    P::new(a.x + b.x, a.y + b.y)
}
fn sub(a: P, b: P) -> P {
    P::new(a.x - b.x, a.y - b.y)
}
fn mul(a: P, k: f64) -> P {
    P::new(a.x * k, a.y * k)
}
fn len(a: P) -> f64 {
    a.x.hypot(a.y)
}
fn norm(a: P) -> P {
    let l = len(a);
    if l < 1e-12 {
        P::new(0.0, 0.0)
    } else {
        mul(a, 1.0 / l)
    }
}
fn dist(a: P, b: P) -> f64 {
    len(sub(a, b))
}

fn bez_point(c: &[P], t: f64) -> P {
    let mt = 1.0 - t;
    let a = mt * mt * mt;
    let b = 3.0 * mt * mt * t;
    let cc = 3.0 * mt * t * t;
    let d = t * t * t;
    P::new(
        a * c[0].x + b * c[1].x + cc * c[2].x + d * c[3].x,
        a * c[0].y + b * c[1].y + cc * c[2].y + d * c[3].y,
    )
}

/// Splits a cubic at t, returning (left, right).
fn split(c: &[P], t: f64) -> ([P; 4], [P; 4]) {
    let lerp = |a: P, b: P| add(a, mul(sub(b, a), t));
    let (p01, p12, p23) = (lerp(c[0], c[1]), lerp(c[1], c[2]), lerp(c[2], c[3]));
    let (p012, p123) = (lerp(p01, p12), lerp(p12, p23));
    let m = lerp(p012, p123);
    ([c[0], p01, p012, m], [m, p123, p23, c[3]])
}

/// Straight segments as degenerate cubics.
fn line_bezier(pts: &[P]) -> Vec<P> {
    let mut out = vec![pts[0]];
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        out.push(add(a, mul(sub(b, a), 1.0 / 3.0)));
        out.push(add(a, mul(sub(b, a), 2.0 / 3.0)));
        out.push(b);
    }
    out
}

/// Node outline used for clipping, relative to the center.
struct Clip {
    kind: ClipKind,
}

enum ClipKind {
    Ellipse(f64, f64),
    Poly(Vec<(f64, f64)>),
    Rect(f64, f64, f64, f64),
}

impl Clip {
    fn inside(&self, p: P) -> bool {
        match &self.kind {
            ClipKind::Ellipse(rx, ry) => (p.x / rx).powi(2) + (p.y / ry).powi(2) < 1.0,
            ClipKind::Poly(pts) => shapes::point_in_polygon(pts, (p.x, p.y)),
            ClipKind::Rect(x0, y0, x1, y1) => p.x > *x0 && p.x < *x1 && p.y > *y0 && p.y < *y1,
        }
    }
}

pub fn outline(info: &super::NodeInfo) -> Vec<(f64, f64)> {
    let (w, h) = (info.width, info.height);
    let s = &info.shape;
    match s.kind {
        Kind::Polygon => {
            let inner_w = w - 2.0 * shapes::GAP * s.peripheries.saturating_sub(1) as f64;
            let inner_h = h - 2.0 * shapes::GAP * s.peripheries.saturating_sub(1) as f64;
            let mut pts = shapes::polygon_points(s, inner_w, inner_h);
            for _ in 1..s.peripheries {
                pts = shapes::offset_polygon(&pts, shapes::GAP);
            }
            pts
        }
        Kind::Star => shapes::star_points(w, h),
        _ => vec![
            (w / 2.0, -h / 2.0),
            (-w / 2.0, -h / 2.0),
            (-w / 2.0, h / 2.0),
            (w / 2.0, h / 2.0),
        ],
    }
}

fn node_clip(ctx: &Ctx, n: NodeId) -> Clip {
    let info = &ctx.nodes[n];
    let (w, h) = (info.width, info.height);
    let kind = match info.shape.kind {
        Kind::Ellipse | Kind::Point => ClipKind::Ellipse(w / 2.0, h / 2.0),
        Kind::Polygon | Kind::Star => ClipKind::Poly(outline(info)),
        _ => ClipKind::Rect(-w / 2.0, -h / 2.0, w / 2.0, h / 2.0),
    };
    Clip { kind }
}

/// Removes the part of the curve inside `clip` (centered at `c`) at the start.
fn clip_start(pts: &mut Vec<P>, c: P, clip: &Clip) {
    let inside = |p: P| clip.inside(sub(p, c));
    if pts.len() < 4 || !inside(pts[0]) {
        return;
    }
    let nseg = (pts.len() - 1) / 3;
    for s in 0..nseg {
        let seg = [pts[3 * s], pts[3 * s + 1], pts[3 * s + 2], pts[3 * s + 3]];
        if inside(seg[3]) {
            continue;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if inside(bez_point(&seg, mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let (_, right) = split(&seg, hi);
        let mut out = right.to_vec();
        out.extend_from_slice(&pts[3 * s + 4..]);
        *pts = out;
        return;
    }
}

fn reverse_curve(pts: &mut [P]) {
    pts.reverse();
}

fn clip_end(pts: &mut Vec<P>, c: P, clip: &Clip) {
    reverse_curve(pts);
    clip_start(pts, c, clip);
    reverse_curve(pts);
}

/// Shortens the curve at its end by `d` (along the curve); returns the removed tip point.
fn shorten_end(pts: &mut [P], d: f64) {
    let n = pts.len();
    if n < 4 || d <= 0.0 {
        return;
    }
    let end = pts[n - 1];
    let seg = [pts[n - 4], pts[n - 3], pts[n - 2], pts[n - 1]];
    if dist(seg[0], end) <= d {
        // Segment too short: pull the end point back along the chord.
        let dir = norm(sub(end, seg[0]));
        let ne = sub(end, mul(dir, d.min(dist(seg[0], end) * 0.9)));
        pts[n - 1] = ne;
        pts[n - 2] = add(seg[0], mul(sub(ne, seg[0]), 2.0 / 3.0));
        pts[n - 3] = add(seg[0], mul(sub(ne, seg[0]), 1.0 / 3.0));
        return;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if dist(bez_point(&seg, mid), end) > d {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let (left, _) = split(&seg, lo);
    pts[n - 4..].copy_from_slice(&left);
}

/// Removes zero-length Bezier segments (left over when a path bends exactly on a
/// clipping boundary).
fn drop_degenerate(pts: &mut Vec<P>) {
    if pts.len() < 4 {
        return;
    }
    let mut out = vec![pts[0]];
    for s in 0..(pts.len() - 1) / 3 {
        let seg = &pts[3 * s..3 * s + 4];
        let tiny = seg.iter().all(|p| dist(*p, seg[0]) < 0.01);
        if !tiny {
            out.extend_from_slice(&seg[1..]);
        }
    }
    if out.len() >= 4 {
        *pts = out;
    }
}

/// Length of an arrowhead (or 0 for none).
pub fn arrow_length(name: &str, size: f64) -> f64 {
    if name == "none" || name.is_empty() {
        0.0
    } else {
        10.0 * size
    }
}

/// How far the drawn tip sits back from the boundary so the stroke miter does not overshoot.
fn tip_back(name: &str, penwidth: f64) -> f64 {
    let base = name.trim_start_matches('o').trim_start_matches(['l', 'r']);
    match base {
        "normal" | "inv" | "" => penwidth / 2.0 / (0.35f64.atan()).sin(),
        "vee" => penwidth / 2.0 / (0.35f64.atan()).sin(),
        _ => 0.0,
    }
}

struct EdgeStyle {
    head: String,
    tail: String,
    size: f64,
    penwidth: f64,
    dir_head: bool,
    dir_tail: bool,
    head_clip: bool,
    tail_clip: bool,
}

fn edge_style(ctx: &Ctx, a: &Attrs) -> EdgeStyle {
    let dir = a
        .get("dir")
        .map(|d| d.to_ascii_lowercase())
        .unwrap_or_else(|| {
            if ctx.g.directed {
                "forward".into()
            } else {
                "none".into()
            }
        });
    let head = a
        .get("arrowhead")
        .filter(|s| !s.is_empty())
        .unwrap_or("normal")
        .to_string();
    let tail = a
        .get("arrowtail")
        .filter(|s| !s.is_empty())
        .unwrap_or("normal")
        .to_string();
    let penwidth = attr_f64(a.get("penwidth")).unwrap_or(1.0);
    let bold = a.get("style").is_some_and(|s| s.contains("bold"));
    EdgeStyle {
        dir_head: (dir == "forward" || dir == "both") && head != "none",
        dir_tail: (dir == "back" || dir == "both") && tail != "none",
        head,
        tail,
        size: attr_f64(a.get("arrowsize")).unwrap_or(1.0).max(0.0),
        penwidth: if bold { penwidth.max(2.0) } else { penwidth },
        head_clip: attr_bool(a.get("headclip")).unwrap_or(true),
        tail_clip: attr_bool(a.get("tailclip")).unwrap_or(true),
    }
}

pub fn finish(mut ctx: Ctx, lg: LGraph) -> Layout {
    let g = ctx.g;
    let nr = lg.ranks.len();
    let mut above = vec![0.0f64; nr];
    let mut ry = vec![0.0f64; nr];
    for nd in &lg.nodes {
        above[nd.rank] = above[nd.rank].max(nd.ht_above);
        ry[nd.rank] = nd.y;
    }
    let mut edges: Vec<EdgeLayout> = vec![EdgeLayout::default(); g.edges.len()];

    for chain in &lg.chains {
        // A polyline through the chain: the virtual nodes reserved a slot for the
        // edge in every rank it crosses.
        let path: Vec<P> = chain
            .nodes
            .iter()
            .map(|&v| P::new(lg.nodes[v].x, lg.nodes[v].y))
            .collect();
        let base = line_bezier(&path);
        let k = chain.edges.len();
        for (i, &e) in chain.edges.iter().enumerate() {
            let mut pts = base.clone();
            if k > 1 && pts.len() >= 4 {
                // Spread parallel multi-edges apart.
                let off = (i as f64 - (k as f64 - 1.0) / 2.0) * 12.0;
                let last = pts.len() - 1;
                for (j, p) in pts.iter_mut().enumerate() {
                    if j != 0 && j != last {
                        p.x += off;
                    }
                }
            }
            if chain.reversed {
                pts.reverse();
            }
            edges[e] = EdgeLayout {
                points: pts,
                ..Default::default()
            };
        }
    }

    // Flat edges (same rank).
    for f in &lg.flats {
        let (t, h) = (f.tail, f.head);
        let (tn, hn) = (&lg.nodes[t], &lg.nodes[h]);
        let (l, r) = if tn.x <= hn.x { (tn, hn) } else { (hn, tn) };
        let adjacent = r.order == l.order + 1;
        let rank = tn.rank;
        for (i, &e) in f.edges.iter().enumerate() {
            let ed = &g.edges[e];
            let (s, d) = (&lg.nodes[ed.tail], &lg.nodes[ed.head]);
            let a = P::new(s.x, s.y);
            let b = P::new(d.x, d.y);
            let pts = if adjacent && i == 0 {
                line_bezier(&[a, b])
            } else {
                // Arc above the rank, higher for each further edge.
                let lvl = if adjacent { i } else { i + 1 } as f64;
                let top = ry[rank] - above[rank] - 6.0 - 14.0 * (lvl - 1.0);
                let lift = (ry[rank] - top) * 4.0 / 3.0;
                vec![a, P::new(a.x, a.y - lift), P::new(b.x, b.y - lift), b]
            };
            edges[e] = EdgeLayout {
                points: pts,
                ..Default::default()
            };
        }
    }

    // Self loops on the right side of the node.
    for (n, list) in &lg.loops {
        let nd = &lg.nodes[*n];
        let (w, h) = (ctx.nodes[*n].width, ctx.nodes[*n].height);
        let right = nd.x + w / 2.0;
        for (i, &e) in list.iter().enumerate() {
            let reach = 18.0 * (i + 1) as f64;
            let dy = (h / 2.0) * 0.45;
            let ext = right + reach;
            let raw = [
                (nd.x + w / 2.0 * 0.6, nd.y - dy),
                (right + reach * 0.6, nd.y - dy * 1.1),
                (ext, nd.y - dy * 0.75),
                (ext, nd.y),
                (ext, nd.y + dy * 0.5),
                (right + reach * 0.6, nd.y + dy * 0.95),
                (nd.x + w / 2.0 * 0.6, nd.y + dy),
            ];
            edges[e] = EdgeLayout {
                points: raw.iter().map(|&(x, y)| P::new(x, y)).collect(),
                ..Default::default()
            };
        }
    }

    let real_pos: Vec<P> = (0..g.nodes.len())
        .map(|n| P::new(lg.nodes[n].x, lg.nodes[n].y))
        .collect();

    // Clip and arrowheads.
    for (e, el) in edges.iter_mut().enumerate() {
        if el.points.len() < 4 {
            continue;
        }
        let ed = &g.edges[e];
        let st = edge_style(&ctx, &ed.attrs);
        let tclip = node_clip(&ctx, ed.tail);
        let hclip = node_clip(&ctx, ed.head);
        if st.tail_clip {
            clip_start(&mut el.points, real_pos[ed.tail], &tclip);
        }
        if st.head_clip {
            clip_end(&mut el.points, real_pos[ed.head], &hclip);
        }
        drop_degenerate(&mut el.points);
        if el.points.len() < 4 {
            continue;
        }
        if st.dir_head {
            let n = el.points.len();
            let tip0 = el.points[n - 1];
            let back = tip_back(&st.head, st.penwidth);
            let l = arrow_length(&st.head, st.size);
            shorten_end(&mut el.points, l + back);
            let basep = el.points[el.points.len() - 1];
            let dir = norm(sub(tip0, basep));
            el.head_arrow = Some(Arrow {
                base: basep,
                tip: sub(tip0, mul(dir, back)),
            });
        }
        if st.dir_tail {
            el.points.reverse();
            let n = el.points.len();
            let tip0 = el.points[n - 1];
            let back = tip_back(&st.tail, st.penwidth);
            let l = arrow_length(&st.tail, st.size);
            shorten_end(&mut el.points, l + back);
            let basep = el.points[el.points.len() - 1];
            let dir = norm(sub(tip0, basep));
            el.tail_arrow = Some(Arrow {
                base: basep,
                tip: sub(tip0, mul(dir, back)),
            });
            el.points.reverse();
        }
    }

    // Nodes.
    let mut nodes: Vec<NodeLayout> = Vec::with_capacity(g.nodes.len());
    let loop_widths = ctx_loop_widths(&lg, &ctx);
    let infos = std::mem::take(&mut ctx.nodes);
    for (n, info) in infos.into_iter().enumerate() {
        nodes.push(NodeLayout {
            pos: real_pos[n],
            width: info.width,
            height: info.height,
            shape: info.shape,
            label: info.label,
        });
    }

    // Bounding box.
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut grow = |x: f64, y: f64| {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    };
    for n in &nodes {
        grow(n.pos.x - n.width / 2.0, n.pos.y - n.height / 2.0);
        grow(n.pos.x + n.width / 2.0, n.pos.y + n.height / 2.0);
    }
    for (n, &info_w) in nodes.iter().zip(&loop_widths) {
        if info_w != 0.0 {
            grow(n.pos.x + n.width / 2.0 + info_w, n.pos.y);
        }
    }
    for e in &edges {
        for p in &e.points {
            grow(p.x, p.y);
        }
        for a in [e.head_arrow, e.tail_arrow].into_iter().flatten() {
            grow(a.tip.x, a.tip.y);
        }
    }
    if x0 > x1 {
        (x0, y0, x1, y1) = (0.0, 0.0, 0.0, 0.0);
    }
    // Translate so the bounding box starts at the origin.
    let shift = |p: &mut P| {
        p.x -= x0;
        p.y -= y0;
    };
    for n in &mut nodes {
        shift(&mut n.pos);
    }
    for e in &mut edges {
        for p in &mut e.points {
            shift(p);
        }
        for a in [&mut e.head_arrow, &mut e.tail_arrow].into_iter().flatten() {
            shift(&mut a.base);
            shift(&mut a.tip);
        }
    }
    Layout {
        width: x1 - x0,
        height: y1 - y0,
        nodes,
        edges,
        warnings: ctx.warnings,
    }
}

/// Extra extent of self loops per node, to the right of the node.
fn ctx_loop_widths(lg: &LGraph, ctx: &Ctx) -> Vec<f64> {
    let mut w = vec![0.0; ctx.g.nodes.len()];
    for (n, _) in &lg.loops {
        w[*n] = lg.nodes[*n].rw - ctx.nodes[*n].width / 2.0;
    }
    w
}
