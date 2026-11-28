//! Edge routing (section 5): each edge gets a corridor of boxes through the ranks,
//! a shortest polyline through the corridor (funnel algorithm), and a piecewise
//! Bezier fitted inside the corridor. Then everything is mapped to the final
//! orientation, clipped at node boundaries and given arrowheads.

use super::order::{LGraph, LKind, port_offset, port_rect, split_port};
use super::position::{CBox, cluster_boxes};
use super::{
    Arrow, ClusterLayout, Ctx, EdgeLayout, Label, LabelLayout, Layout, NodeLayout, Point, RankDir,
    Rect, Splines, attr_bool, attr_f64, make_label, node_font,
};
use crate::graph::{Attrs, EdgeId, NodeId};
use crate::label::Subst;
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

#[derive(Clone, Copy, Debug)]
struct BoxR {
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
}

/// Shortest path from `start` to `end` through horizontal portals (funnel algorithm).
/// Portals are (left x, right x, y) with increasing y.
fn funnel(start: P, end: P, portals: &[(f64, f64, f64)]) -> Vec<P> {
    // Portal endpoints as (left, right) points from the walker's view going down:
    // with this triangle-area sign convention the left side is the smaller x.
    let mut lefts = vec![start];
    let mut rights = vec![start];
    for &(x0, x1, y) in portals {
        lefts.push(P::new(x0, y));
        rights.push(P::new(x1, y));
    }
    lefts.push(end);
    rights.push(end);
    let tri = |a: P, b: P, c: P| (c.x - a.x) * (b.y - a.y) - (b.x - a.x) * (c.y - a.y);
    let eq = |a: P, b: P| (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9;
    let mut path = vec![start];
    let (mut apex, mut left, mut right) = (start, lefts[0], rights[0]);
    let (mut li, mut ri) = (0usize, 0usize);
    let mut i = 1;
    let n = lefts.len();
    let mut guard = 0;
    while i < n {
        guard += 1;
        if guard > 10 * n + 100 {
            break;
        }
        let (l, r) = (lefts[i], rights[i]);
        // Update right vertex.
        if tri(apex, right, r) <= 0.0 {
            if eq(apex, right) || tri(apex, left, r) > 0.0 {
                right = r;
                ri = i;
            } else {
                // Right crosses left: left becomes new apex.
                path.push(left);
                apex = left;
                let ai = li;
                left = apex;
                right = apex;
                li = ai;
                ri = ai;
                i = ai + 1;
                continue;
            }
        }
        // Update left vertex.
        if tri(apex, left, l) >= 0.0 {
            if eq(apex, left) || tri(apex, right, l) < 0.0 {
                left = l;
                li = i;
            } else {
                path.push(right);
                apex = right;
                let ai = ri;
                left = apex;
                right = apex;
                li = ai;
                ri = ai;
                i = ai + 1;
                continue;
            }
        }
        i += 1;
    }
    if !eq(*path.last().unwrap(), end) {
        path.push(end);
    }
    path.dedup_by(|a, b| eq(*a, *b));
    path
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

fn inside_boxes(boxes: &[BoxR], p: P) -> bool {
    const EPS: f64 = 0.5;
    boxes
        .iter()
        .any(|b| p.y >= b.y0 - EPS && p.y <= b.y1 + EPS && p.x >= b.x0 - EPS && p.x <= b.x1 + EPS)
}

fn cubic_fits(c: &[P], boxes: &[BoxR]) -> bool {
    (1..20).all(|k| inside_boxes(boxes, bez_point(c, k as f64 / 20.0)))
}

/// Fits a piecewise cubic through `path` that stays inside `boxes`.
fn fit(path: &[P], t0: P, t1: P, boxes: &[BoxR], out: &mut Vec<P>) {
    let (p0, p3) = (path[0], path[path.len() - 1]);
    let d = dist(p0, p3);
    for k in [1.0, 0.6, 0.3, 0.1] {
        let c = [
            p0,
            add(p0, mul(t0, d * k / 3.0)),
            sub(p3, mul(t1, d * k / 3.0)),
            p3,
        ];
        if cubic_fits(&c, boxes) {
            out.extend_from_slice(&c[1..]);
            return;
        }
    }
    if path.len() == 2 {
        // The straight segment of the shortest path always stays inside.
        out.extend_from_slice(&[
            add(p0, mul(sub(p3, p0), 1.0 / 3.0)),
            add(p0, mul(sub(p3, p0), 2.0 / 3.0)),
            p3,
        ]);
        return;
    }
    // Split at the path vertex farthest from the chord.
    let chord = sub(p3, p0);
    let mut best = 1;
    let mut bd = -1.0;
    for (i, &p) in path.iter().enumerate().take(path.len() - 1).skip(1) {
        let v = sub(p, p0);
        let dd = (v.x * chord.y - v.y * chord.x).abs();
        if dd > bd {
            bd = dd;
            best = i;
        }
    }
    let tm = norm(sub(path[best + 1], path[best - 1]));
    fit(&path[..=best], t0, tm, boxes, out);
    fit(&path[best..], tm, t1, boxes, out);
}

/// Routes a polyline through boxes and fits a spline; returns Bezier control points.
fn route(
    start: P,
    end: P,
    boxes: &[BoxR],
    splines: Splines,
    tangents: (Option<P>, Option<P>),
) -> Vec<P> {
    // A compass port leaves along its outward direction first: route from a
    // point a little outside the node so the path does not cut through it.
    let lead = |p: P, t: Option<P>, sign: f64| -> Option<P> {
        let t = t?;
        let q = add(p, mul(t, 10.0 * sign));
        let b = boxes
            .iter()
            .find(|b| q.y >= b.y0 - 0.5 && q.y <= b.y1 + 0.5)?;
        Some(P::new(q.x.clamp(b.x0, b.x1), q.y))
    };
    let (s2, e2) = (lead(start, tangents.0, 1.0), lead(end, tangents.1, -1.0));
    if s2.is_some() || e2.is_some() {
        let inner = route_inner(
            s2.unwrap_or(start),
            e2.unwrap_or(end),
            boxes,
            splines,
            (tangents.0, tangents.1),
        );
        if splines == Splines::None || inner.len() < 4 {
            return inner;
        }
        let mut out = vec![start];
        if s2.is_some() {
            out.extend(line_bezier(&[start, inner[0]]).into_iter().skip(1));
        }
        out.extend(inner.into_iter().skip(1));
        if let Some(e2) = e2 {
            out.extend(line_bezier(&[e2, end]).into_iter().skip(1));
        }
        return out;
    }
    route_inner(start, end, boxes, splines, tangents)
}

fn route_inner(
    start: P,
    end: P,
    boxes: &[BoxR],
    splines: Splines,
    tangents: (Option<P>, Option<P>),
) -> Vec<P> {
    let mut portals = Vec::new();
    for w in boxes.windows(2) {
        let (a, b) = (w[0], w[1]);
        let x0 = a.x0.max(b.x0);
        let x1 = a.x1.min(b.x1);
        let (x0, x1) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
        portals.push((x0, x1, a.y1));
    }
    let path = funnel(start, end, &portals);
    match splines {
        // Straight when that stays in the corridor, else bend around nodes.
        Splines::Line => {
            let l = line_bezier(&[start, end]);
            if cubic_fits(&l, boxes) {
                l
            } else {
                line_bezier(&path)
            }
        }
        Splines::Polyline => line_bezier(&path),
        _ => {
            let mut out = vec![path[0]];
            let t0 = tangents.0.unwrap_or_else(|| norm(sub(path[1], path[0])));
            let t1 = tangents
                .1
                .unwrap_or_else(|| norm(sub(path[path.len() - 1], path[path.len() - 2])));
            fit(&path, t0, t1, boxes, &mut out);
            out
        }
    }
}

/// x where a piecewise cubic (layout space) first reaches height `y`.
fn curve_x_at(pts: &[P], y: f64) -> Option<f64> {
    for seg in pts.windows(4).step_by(3) {
        let mut prev = seg[0];
        for k in 1..=32 {
            let p = bez_point(seg, k as f64 / 32.0);
            if (prev.y - y) * (p.y - y) <= 0.0 && (p.y - prev.y).abs() > 1e-9 {
                let t = (y - prev.y) / (p.y - prev.y);
                return Some(prev.x + (p.x - prev.x) * t);
            }
            prev = p;
        }
    }
    None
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

/// Node outline used for clipping, in final orientation relative to the center.
struct Clip {
    kind: ClipKind,
}

enum ClipKind {
    Ellipse(f64, f64),
    Poly(Vec<(f64, f64)>),
    Rect(f64, f64, f64, f64),
    None,
}

impl Clip {
    fn inside(&self, p: P) -> bool {
        match &self.kind {
            ClipKind::Ellipse(rx, ry) => (p.x / rx).powi(2) + (p.y / ry).powi(2) < 1.0,
            ClipKind::Poly(pts) => shapes::point_in_polygon(pts, (p.x, p.y)),
            ClipKind::Rect(x0, y0, x1, y1) => p.x > *x0 && p.x < *x1 && p.y > *y0 && p.y < *y1,
            ClipKind::None => false,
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

fn node_clip(ctx: &Ctx, n: NodeId, port: Option<&str>) -> (P, Clip) {
    let info = &ctx.nodes[n];
    // A record/HTML port clips at the field box.
    if let Some(p) = port {
        let (name, compass) = split_port(p);
        if let Some(name) = name {
            let r = match &info.label {
                Label::Record(f) => f.find_port(name).map(|f| (f.x, f.y, f.w, f.h)),
                Label::Html(h) => h.find_port(name),
                _ => None,
            };
            let (hw, hh) = (info.width / 2.0, info.height / 2.0);
            let touches = |(x, y, w, h): (f64, f64, f64, f64)| {
                x <= -hw + 1.0 || y <= -hh + 1.0 || x + w >= hw - 1.0 || y + h >= hh - 1.0
            };
            if let Some((x, y, w, h)) = r.filter(|&r| touches(r) || compass.is_some()) {
                let c = P::new(x + w / 2.0, y + h / 2.0);
                if compass.is_some() {
                    return (
                        c,
                        Clip {
                            kind: ClipKind::None,
                        },
                    );
                }
                return (
                    c,
                    Clip {
                        kind: ClipKind::Rect(x - c.x, y - c.y, x + w - c.x, y + h - c.y),
                    },
                );
            }
        }
        if compass.is_some_and(|c| c != "c" && c != "_") {
            return (
                P::new(0.0, 0.0),
                Clip {
                    kind: ClipKind::None,
                },
            );
        }
    }
    let (w, h) = (info.width, info.height);
    let kind = match info.shape.kind {
        Kind::Ellipse | Kind::Point => ClipKind::Ellipse(w / 2.0, h / 2.0),
        Kind::Polygon | Kind::Star => ClipKind::Poly(outline(info)),
        _ => ClipKind::Rect(-w / 2.0, -h / 2.0, w / 2.0, h / 2.0),
    };
    (P::new(0.0, 0.0), Clip { kind })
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

/// Final orientation mapping for layout-space points.
struct Orient(RankDir);

impl Orient {
    fn map(&self, p: P) -> P {
        match self.0 {
            RankDir::TB => p,
            RankDir::BT => P::new(p.x, -p.y),
            RankDir::LR => P::new(p.y, p.x),
            RankDir::RL => P::new(-p.y, p.x),
        }
    }

    /// Inverse of `map` for offsets.
    fn unmap(&self, p: P) -> P {
        match self.0 {
            RankDir::TB => p,
            RankDir::BT => P::new(p.x, -p.y),
            RankDir::LR => P::new(p.y, p.x),
            RankDir::RL => P::new(p.y, -p.x),
        }
    }
}

fn make_edge_label(ctx: &Ctx, e: EdgeId, key: &str, font_prefix: &str) -> Option<Label> {
    let edge = &ctx.g.edges[e];
    let a = &edge.attrs;
    let raw = a.get(key).filter(|l| !l.is_empty())?;
    let mut font = node_font(a);
    if !font_prefix.is_empty() {
        if let Some(f) = a.get(&format!("{font_prefix}fontname")) {
            font = crate::text::Font::new(f, font.size);
        }
        if let Some(s) = attr_f64(a.get(&format!("{font_prefix}fontsize"))) {
            font.size = s;
        }
    }
    let tail = &ctx.g.nodes[edge.tail].name;
    let head = &ctx.g.nodes[edge.head].name;
    let ename = format!(
        "{}{}{}",
        tail,
        if ctx.g.directed { "->" } else { "--" },
        head
    );
    let subst = Subst {
        node: "",
        graph: &ctx.g.name,
        edge: &ename,
        tail,
        head,
    };
    Some(make_label(raw, font, &subst, &mut Vec::new()))
}

fn label_at(label: Label, pos: P) -> LabelLayout {
    let (w, h) = label.size();
    LabelLayout {
        label,
        pos,
        width: w,
        height: h,
    }
}

pub fn finish(mut ctx: Ctx, lg: LGraph) -> Layout {
    let orient = Orient(ctx.s.rankdir);
    let g = ctx.g;
    let boxes = cluster_boxes(&ctx, &lg);
    let nr = lg.ranks.len();
    let mut above = vec![0.0f64; nr];
    let mut below = vec![0.0f64; nr];
    let mut ry = vec![0.0f64; nr];
    for nd in &lg.nodes {
        above[nd.rank] = above[nd.rank].max(nd.ht_above);
        below[nd.rank] = below[nd.rank].max(nd.ht_below);
        ry[nd.rank] = nd.y;
    }
    let minx = lg.nodes.iter().map(|n| n.x - n.lw).fold(0.0, f64::min) - 1000.0;
    let maxx = lg.nodes.iter().map(|n| n.x + n.rw).fold(0.0, f64::max) + 1000.0;
    let mut edges: Vec<EdgeLayout> = vec![EdgeLayout::default(); g.edges.len()];

    // Horizontal room for a virtual node: up to its neighbors (or their clusters).
    let bound = |v: usize, left: bool| -> f64 {
        let nd = &lg.nodes[v];
        let row = &lg.ranks[nd.rank];
        let i = nd.order;
        let j = if left {
            i.checked_sub(1)
        } else {
            (i + 1 < row.len()).then_some(i + 1)
        };
        let Some(j) = j else {
            return if left { minx } else { maxx };
        };
        let u = row[j];
        let (pv, pu) = (&lg.paths[v], &lg.paths[u]);
        let k = pv.iter().zip(pu.iter()).take_while(|(a, b)| a == b).count();
        if let Some(&c) = pu.get(k) {
            let b = &boxes[c];
            if b.used {
                return if left { b.x1 + 2.0 } else { b.x0 - 2.0 };
            }
        }
        if let Some(&c) = pv.get(k) {
            let b = &boxes[c];
            if b.used {
                // v is inside a cluster that u is not in: stay inside the cluster.
                return if left { b.x0 + 2.0 } else { b.x1 - 2.0 };
            }
        }
        let un = &lg.nodes[u];
        match un.kind {
            LKind::Virtual | LKind::Skeleton => (un.x + nd.x) / 2.0,
            _ => {
                if left {
                    un.x + un.rw + 2.0
                } else {
                    un.x - un.lw - 2.0
                }
            }
        }
    };

    // Inter-rank boxes are bounded by clusters the edge is not part of.
    let rank_gap_box = |r: usize, x: f64| -> BoxR {
        BoxR {
            x0: minx.min(x - 1.0),
            x1: maxx.max(x + 1.0),
            y0: ry[r] + below[r],
            y1: ry[r + 1] - above[r + 1],
        }
    };

    for chain in &lg.chains {
        let first = chain.edges[0];
        let a = &g.edges[first].attrs;
        let (u, w) = (chain.nodes[0], chain.nodes[chain.nodes.len() - 1]);
        let LKind::Real(un) = lg.nodes[u].kind else {
            continue;
        };
        let LKind::Real(wn) = lg.nodes[w].kind else {
            continue;
        };
        let (up_port, low_port) = if chain.reversed {
            (a.get("headport"), a.get("tailport"))
        } else {
            (a.get("tailport"), a.get("headport"))
        };
        let po = |n: NodeId, p: Option<&str>| {
            port_offset(&ctx, n, p)
                .map(|(x, y)| orient.unmap(P::new(x, y)))
                .unwrap_or_default()
        };
        let (uo, wo) = (po(un, up_port), po(wn, low_port));
        let (ud, wd) = (&lg.nodes[u], &lg.nodes[w]);
        let mut start = P::new(ud.x + uo.x, ud.y + uo.y);
        let mut end = P::new(wd.x + wo.x, wd.y + wo.y);
        // Edges at record/HTML field ports start on the node side facing the next
        // rank and leave perpendicular to it, like dot.
        // Ports deep inside a node (e.g. a nested HTML cell) start at the cell
        // center instead and are clipped at the node boundary.
        let lrect = |n: NodeId, p: Option<&str>| {
            if split_port(p.unwrap_or("")).1.is_some() {
                return None;
            }
            port_rect(&ctx, n, p).map(|(x, y, w, h)| {
                let a = orient.unmap(P::new(x, y));
                let b = orient.unmap(P::new(x + w, y + h));
                (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y))
            })
        };
        let mut tangents = (None, None);
        // Compass ports leave/arrive along their outward direction.
        let compass_dir = |p: Option<&str>| -> Option<P> {
            let (dx, dy) = match split_port(p?).1? {
                "n" => (0.0, -1.0),
                "s" => (0.0, 1.0),
                "e" => (1.0, 0.0),
                "w" => (-1.0, 0.0),
                "ne" => (1.0, -1.0),
                "nw" => (-1.0, -1.0),
                "se" => (1.0, 1.0),
                "sw" => (-1.0, 1.0),
                _ => return None,
            };
            Some(norm(orient.unmap(P::new(dx, dy))))
        };
        if let Some(d) = compass_dir(up_port) {
            tangents.0 = Some(d);
        }
        if let Some(d) = compass_dir(low_port) {
            tangents.1 = Some(mul(d, -1.0));
        }
        let mut up_field = false;
        let mut low_field = false;
        if let Some(r) = lrect(un, up_port)
            && r.3 >= ud.ht_below - 1.0
        {
            start.y = ud.y + ud.ht_below;
            tangents.0 = Some(P::new(0.0, 1.0));
            up_field = true;
        }
        if let Some(r) = lrect(wn, low_port)
            && r.2 <= -wd.ht_above + 1.0
        {
            end.y = wd.y - wd.ht_above;
            tangents.1 = Some(P::new(0.0, 1.0));
            low_field = true;
        }
        // Field ports leave through their field's column, in the rank direction.
        let field_span = |n: NodeId, p: Option<&str>, center: &super::order::LNode| {
            port_rect(&ctx, n, p).map(|(x, y, w, h)| {
                let a = orient.unmap(P::new(x, y));
                let b = orient.unmap(P::new(x + w, y + h));
                (center.x + a.x.min(b.x), center.x + a.x.max(b.x))
            })
        };
        // Otherwise the end boxes span the free space up to the rank neighbors, so
        // edges can approach a node from any angle instead of through its corners.
        let (ux0, ux1) = field_span(un, up_port, ud)
            .filter(|_| up_field)
            .unwrap_or((bound(u, true), bound(u, false)));
        let (wx0, wx1) = field_span(wn, low_port, wd)
            .filter(|_| low_field)
            .unwrap_or((bound(w, true), bound(w, false)));
        // Interior ports near a left/right side leave the node sideways, toward the
        // other end of the edge.
        let side_exit = |n: NodeId, p: Option<&str>, v: usize, toward: f64| -> Option<(f64, f64)> {
            let r = lrect(n, p)?;
            let hw = ctx.layout_size(n).0 / 2.0;
            let x = lg.nodes[v].x;
            match &ctx.nodes[n].label {
                Label::Html(_) => {}
                // A record field reaches the node side it touches (dot enters a
                // field from above/below when it is not on the facing side).
                Label::Record(_) => {
                    let (l, rt) = (r.0 <= -hw + 1.0, r.1 >= hw - 1.0);
                    let dir = match (l, rt) {
                        (true, false) => -1.0,
                        (false, true) => 1.0,
                        (true, true) if toward < x => -1.0,
                        (true, true) => 1.0,
                        _ => return None,
                    };
                    return Some((dir, (r.2 + r.3) / 2.0));
                }
                _ => return None,
            }
            let dir = if toward < x - 1.0 {
                -1.0
            } else if toward > x + 1.0 {
                1.0
            } else if -r.0 < r.1 {
                -1.0
            } else {
                1.0
            };
            Some((dir, (r.2 + r.3) / 2.0))
        };
        let mut ubox = (
            ux0.min(start.x - 1.0),
            ux1.max(start.x + 1.0),
            start.y.min(ud.y),
        );
        if !up_field && let Some((dir, cy)) = side_exit(un, up_port, u, lg.nodes[chain.nodes[1]].x)
        {
            let hw = ctx.layout_size(un).0 / 2.0;
            start = P::new(ud.x + dir * hw, ud.y + cy);
            tangents.0 = Some(P::new(dir, 0.0));
            let far = bound(u, dir < 0.0);
            ubox = if dir < 0.0 {
                (far, start.x, start.y)
            } else {
                (start.x, far, start.y)
            };
        }
        let mut wbox = (wx0.min(end.x - 1.0), wx1.max(end.x + 1.0), end.y.max(wd.y));
        if !low_field
            && let Some((dir, cy)) = side_exit(
                wn,
                low_port,
                w,
                lg.nodes[chain.nodes[chain.nodes.len() - 2]].x,
            )
        {
            let hw = ctx.layout_size(wn).0 / 2.0;
            end = P::new(wd.x + dir * hw, wd.y + cy);
            tangents.1 = Some(P::new(-dir, 0.0));
            let far = bound(w, dir < 0.0);
            wbox = if dir < 0.0 {
                (far, end.x, end.y)
            } else {
                (end.x, far, end.y)
            };
        }
        let mut bx: Vec<BoxR> = Vec::new();
        bx.push(BoxR {
            x0: ubox.0,
            x1: ubox.1,
            y0: ubox.2,
            y1: ud.y + below[ud.rank],
        });
        for k in 1..chain.nodes.len() {
            let v = chain.nodes[k];
            let r = lg.nodes[v].rank;
            bx.push(rank_gap_box(r - 1, lg.nodes[v].x));
            if k + 1 < chain.nodes.len() {
                let vn = &lg.nodes[v];
                let (mut x0, mut x1) = (bound(v, true), bound(v, false));
                if vn.kind == LKind::Label {
                    if ctx.side() > 0.0 {
                        x1 = vn.x + 1.0;
                    } else {
                        x0 = vn.x - 1.0;
                    }
                }
                if x0 > vn.x - 1.0 {
                    x0 = vn.x - 1.0;
                }
                if x1 < vn.x + 1.0 {
                    x1 = vn.x + 1.0;
                }
                bx.push(BoxR {
                    x0,
                    x1,
                    y0: ry[r] - above[r],
                    y1: ry[r] + below[r],
                });
            }
        }
        bx.push(BoxR {
            x0: wbox.0,
            x1: wbox.1,
            y0: wd.y - above[wd.rank],
            y1: wbox.2,
        });
        let base = if ctx.s.splines == Splines::None {
            Vec::new()
        } else {
            route(start, end, &bx, ctx.s.splines, tangents)
        };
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
            let mut pts: Vec<P> = pts.into_iter().map(|p| orient.map(p)).collect();
            if chain.reversed {
                pts.reverse();
            }
            let label = chain.label_node.and_then(|ln| {
                let vn = &lg.nodes[ln];
                make_edge_label(&ctx, e, "label", "").map(|l| {
                    let (lw, lh) = l.size();
                    let across = if ctx.s.rankdir.horizontal() { lh } else { lw };
                    // Hug the edge where it actually crosses the label's rank: the
                    // spline may pass beside the reserved spot, never beyond it.
                    let ex = curve_x_at(&base, vn.y).unwrap_or(vn.x);
                    let anchor = if ctx.side() > 0.0 {
                        ex.min(vn.x)
                    } else {
                        ex.max(vn.x)
                    };
                    let c = orient.map(P::new(anchor + ctx.side() * (2.0 + across / 2.0), vn.y));
                    label_at(l, c)
                })
            });
            edges[e] = EdgeLayout {
                points: pts,
                label,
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
            let po = |n: NodeId, p: Option<&str>| {
                port_offset(&ctx, n, p)
                    .map(|(x, y)| orient.unmap(P::new(x, y)))
                    .unwrap_or_default()
            };
            let so = po(ed.tail, ed.attrs.get("tailport"));
            let dof = po(ed.head, ed.attrs.get("headport"));
            let a = P::new(s.x + so.x, s.y + so.y);
            let b = P::new(d.x + dof.x, d.y + dof.y);
            let label = make_edge_label(&ctx, e, "label", "");
            let mut pts;
            let lab_pos;
            if adjacent && i == 0 && so.y == 0.0 && dof.y == 0.0 {
                pts = line_bezier(&[a, b]);
                lab_pos = P::new((a.x + b.x) / 2.0, a.y - above[rank] - 2.0);
            } else {
                let lvl = if adjacent { i } else { i + 1 } as f64;
                let top = ry[rank] - above[rank] - 6.0 - 14.0 * (lvl - 1.0);
                let lift = (ry[rank] - top) * 4.0 / 3.0;
                pts = vec![a, P::new(a.x, a.y - lift), P::new(b.x, b.y - lift), b];
                lab_pos = P::new((a.x + b.x) / 2.0, top - 2.0);
            }
            let label = label.map(|l| {
                let (lw, lh) = l.size();
                let along = if ctx.s.rankdir.horizontal() { lw } else { lh };
                label_at(l, orient.map(P::new(lab_pos.x, lab_pos.y - along / 2.0)))
            });
            if ctx.s.splines == Splines::None {
                pts.clear();
            }
            edges[e] = EdgeLayout {
                points: pts.into_iter().map(|p| orient.map(p)).collect(),
                label,
                ..Default::default()
            };
        }
    }

    // Self loops on the right side of the node (layout orientation).
    for (n, list) in &lg.loops {
        let nd = &lg.nodes[*n];
        let info = &ctx.nodes[*n];
        let (w, h) = ctx.layout_size(*n);
        let sd = ctx.side();
        // Build the loop on the +x side, then mirror for the other side.
        let mx = |x: f64| nd.x + sd * (x - nd.x);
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
            let pts_l: Vec<P> = raw.iter().map(|&(x, y)| P::new(mx(x), y)).collect();
            let label = make_edge_label(&ctx, e, "label", "").map(|l| {
                let (lw, lh) = l.size();
                let across = if ctx.s.rankdir.horizontal() { lh } else { lw };
                label_at(l, orient.map(P::new(mx(ext + across / 2.0), nd.y)))
            });
            let _ = info;
            edges[e] = EdgeLayout {
                points: if ctx.s.splines == Splines::None {
                    Vec::new()
                } else {
                    pts_l.into_iter().map(|p| orient.map(p)).collect()
                },
                label,
                ..Default::default()
            };
        }
    }

    // Node positions in final orientation.
    let real_pos: Vec<P> = (0..g.nodes.len())
        .map(|n| orient.map(P::new(lg.nodes[n].x, lg.nodes[n].y)))
        .collect();

    // Clip, arrowheads, head/tail labels.
    for (e, el) in edges.iter_mut().enumerate() {
        if el.points.len() < 4 {
            continue;
        }
        let ed = &g.edges[e];
        let st = edge_style(&ctx, &ed.attrs);
        let (tc, tclip) = node_clip(&ctx, ed.tail, ed.attrs.get("tailport"));
        let (hc, hclip) = node_clip(&ctx, ed.head, ed.attrs.get("headport"));
        // compound=true: lhead/ltail clip the edge at a cluster's box instead.
        let cluster_clip = |key: &str, n: NodeId| -> Option<(P, Clip)> {
            if !ctx.s.compound {
                return None;
            }
            let name = ed.attrs.get(key)?;
            let c = ctx
                .clusters
                .iter()
                .position(|c| g.subgraphs[c.subgraph].name == name)?;
            if !ctx.cluster_path(ctx.nodes[n].cluster).contains(&c) || !boxes[c].used {
                return None;
            }
            let b = &boxes[c];
            let (p0, p1) = (
                orient.map(P::new(b.x0, b.y0)),
                orient.map(P::new(b.x1, b.y1)),
            );
            let (x0, x1, y0, y1) = (
                p0.x.min(p1.x),
                p0.x.max(p1.x),
                p0.y.min(p1.y),
                p0.y.max(p1.y),
            );
            let c = P::new((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
            Some((
                c,
                Clip {
                    kind: ClipKind::Rect(-hw, -hh, hw, hh),
                },
            ))
        };
        if let Some((c, clip)) = cluster_clip("ltail", ed.tail) {
            clip_start(&mut el.points, c, &clip);
        } else if st.tail_clip {
            clip_start(&mut el.points, add(real_pos[ed.tail], tc), &tclip);
        }
        if let Some((c, clip)) = cluster_clip("lhead", ed.head) {
            clip_end(&mut el.points, c, &clip);
        } else if st.head_clip {
            clip_end(&mut el.points, add(real_pos[ed.head], hc), &hclip);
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
        // Head/tail labels near the endpoints.
        let angle = attr_f64(ed.attrs.get("labelangle"))
            .unwrap_or(-25.0)
            .to_radians();
        let ldist = attr_f64(ed.attrs.get("labeldistance")).unwrap_or(1.0) * 10.0;
        let place = |at: P, toward: P, l: Label| -> LabelLayout {
            let d = norm(sub(toward, at));
            // Rotate counterclockwise (in y-up terms) by `angle`.
            let (sn, cs) = (angle.sin(), angle.cos());
            let r = P::new(d.x * cs + d.y * sn, -d.x * sn + d.y * cs);
            let (w, h) = l.size();
            let p = add(at, mul(r, ldist + (w.max(h)) / 2.0));
            label_at(l, p)
        };
        if let Some(l) = make_edge_label(&ctx, e, "headlabel", "label") {
            let n = el.points.len();
            let at = el.head_arrow.map(|a| a.tip).unwrap_or(el.points[n - 1]);
            el.head_label = Some(place(at, el.points[n - 2], l));
        }
        if let Some(l) = make_edge_label(&ctx, e, "taillabel", "label") {
            let at = el.tail_arrow.map(|a| a.tip).unwrap_or(el.points[0]);
            el.tail_label = Some(place(at, el.points[1], l));
        }
        if let Some(l) = make_edge_label(&ctx, e, "xlabel", "") {
            let n = el.points.len();
            let seg = (n - 1) / 3 / 2;
            let m = bez_point(
                &el.points[3 * seg..3 * seg + 4],
                if (n - 1) / 3 % 2 == 1 { 0.5 } else { 0.0 },
            );
            let (w, h) = l.size();
            el.xlabel = Some(label_at(l, P::new(m.x - w / 2.0 - 2.0, m.y - h / 2.0)));
        }
    }

    // Nodes.
    let mut nodes: Vec<NodeLayout> = Vec::with_capacity(g.nodes.len());
    let loop_widths = ctx_loop_widths(&lg, &ctx);
    let infos = std::mem::take(&mut ctx.nodes);
    for (n, info) in infos.into_iter().enumerate() {
        let a = &g.nodes[n].attrs;
        let xlabel = a.get("xlabel").filter(|l| !l.is_empty()).map(|raw| {
            let subst = Subst {
                node: &g.nodes[n].name,
                graph: &g.name,
                ..Default::default()
            };
            let l = make_label(raw, node_font(a), &subst, &mut Vec::new());
            let (w, h) = l.size();
            let p = real_pos[n];
            label_at(
                l,
                P::new(
                    p.x - info.width / 2.0 - w / 2.0,
                    p.y - info.height / 2.0 - h / 2.0,
                ),
            )
        });
        nodes.push(NodeLayout {
            pos: real_pos[n],
            width: info.width,
            height: info.height,
            shape: info.shape,
            label: info.label,
            xlabel,
        });
    }

    // Move node xlabels off other nodes: try the corners around the node.
    let rects: Vec<(f64, f64, f64, f64)> = nodes
        .iter()
        .map(|n| {
            (
                n.pos.x - n.width / 2.0,
                n.pos.y - n.height / 2.0,
                n.pos.x + n.width / 2.0,
                n.pos.y + n.height / 2.0,
            )
        })
        .collect();
    let mut placed: Vec<(f64, f64, f64, f64)> = Vec::new();
    for (i, n) in nodes.iter_mut().enumerate() {
        let Some(xl) = &mut n.xlabel else { continue };
        let (w, h) = (xl.width, xl.height);
        let (hw, hh) = (n.width / 2.0, n.height / 2.0);
        let p = n.pos;
        let cands = [
            P::new(p.x - hw - w / 2.0, p.y - hh - h / 2.0),
            P::new(p.x + hw + w / 2.0, p.y - hh - h / 2.0),
            P::new(p.x - hw - w / 2.0, p.y + hh + h / 2.0),
            P::new(p.x + hw + w / 2.0, p.y + hh + h / 2.0),
            P::new(p.x - hw - w / 2.0, p.y),
            P::new(p.x + hw + w / 2.0, p.y),
        ];
        let hits = |c: P| {
            let r = (c.x - w / 2.0, c.y - h / 2.0, c.x + w / 2.0, c.y + h / 2.0);
            rects
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, r)| r)
                .chain(placed.iter())
                .any(|o| r.0 < o.2 && o.0 < r.2 && r.1 < o.3 && o.1 < r.3)
        };
        let c = cands
            .iter()
            .copied()
            .find(|&c| !hits(c))
            .unwrap_or(cands[0]);
        xl.pos = c;
        placed.push((c.x - w / 2.0, c.y - h / 2.0, c.x + w / 2.0, c.y + h / 2.0));
    }

    // Clusters.
    let mut clusters: Vec<ClusterLayout> = Vec::new();
    for (c, cl) in ctx.clusters.iter().enumerate() {
        let b: &CBox = &boxes[c];
        if !b.used {
            continue;
        }
        let (p0, p1) = (
            orient.map(P::new(b.x0, b.y0)),
            orient.map(P::new(b.x1, b.y1)),
        );
        let rect = Rect {
            x: p0.x.min(p1.x),
            y: p0.y.min(p1.y),
            width: (p1.x - p0.x).abs(),
            height: (p1.y - p0.y).abs(),
        };
        let a = &g.subgraphs[cl.subgraph].attrs;
        let label = cl.label.clone().map(|t| {
            let (w, h) = t.size();
            let just = a.get("labeljust").unwrap_or("c");
            let x = if just.starts_with('l') {
                rect.x + 8.0 + w / 2.0
            } else if just.starts_with('r') {
                rect.x + rect.width - 8.0 - w / 2.0
            } else {
                rect.x + rect.width / 2.0
            };
            let top = match ctx.s.rankdir {
                RankDir::BT => !cl.label_top,
                _ => cl.label_top,
            };
            let y = if top {
                rect.y + (h + 8.0) / 2.0
            } else {
                rect.y + rect.height - (h + 8.0) / 2.0
            };
            label_at(t, P::new(x, y))
        });
        clusters.push(ClusterLayout {
            subgraph: cl.subgraph,
            rect,
            label,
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
            let ext = orient.map(P::new(info_w, 0.0));
            let (hw, hh) = (n.width / 2.0, n.height / 2.0);
            grow(
                n.pos.x + ext.x + hw * ext.x.signum(),
                n.pos.y + ext.y + hh * ext.y.signum(),
            );
        }
    }
    for c in &clusters {
        grow(c.rect.x - 8.0, c.rect.y);
        grow(c.rect.x + c.rect.width + 8.0, c.rect.y + c.rect.height);
    }
    for e in &edges {
        for p in &e.points {
            grow(p.x, p.y);
        }
        for a in [e.head_arrow, e.tail_arrow].into_iter().flatten() {
            grow(a.tip.x, a.tip.y);
        }
        for l in [&e.label, &e.head_label, &e.tail_label, &e.xlabel]
            .into_iter()
            .flatten()
        {
            grow(l.pos.x - l.width / 2.0, l.pos.y - l.height / 2.0);
            grow(l.pos.x + l.width / 2.0, l.pos.y + l.height / 2.0);
        }
    }
    for n in &nodes {
        if let Some(l) = &n.xlabel {
            grow(l.pos.x - l.width / 2.0, l.pos.y - l.height / 2.0);
            grow(l.pos.x + l.width / 2.0, l.pos.y + l.height / 2.0);
        }
    }
    if x0 > x1 {
        (x0, y0, x1, y1) = (0.0, 0.0, 0.0, 0.0);
    }
    // Graph label.
    let ga = &g.attrs;
    let mut glabel = ga.get("label").filter(|l| !l.is_empty()).map(|raw| {
        let subst = Subst {
            graph: &g.name,
            ..Default::default()
        };
        make_label(raw, node_font(ga), &subst, &mut ctx.warnings)
    });
    let mut label_layout = None;
    if let Some(l) = glabel.take() {
        let (w, h) = l.size();
        let top = ga.get("labelloc").is_some_and(|v| v.starts_with('t'));
        let need = w + 16.0;
        if x1 - x0 < need {
            let gr = (need - (x1 - x0)) / 2.0;
            x0 -= gr;
            x1 += gr;
        }
        let y = if top {
            y0 -= h + 8.0;
            y0 + (h + 8.0) / 2.0
        } else {
            y1 += h + 8.0;
            y1 - (h + 8.0) / 2.0
        };
        let just = ga.get("labeljust").unwrap_or("c");
        let x = if just.starts_with('l') {
            x0 + 8.0 + w / 2.0
        } else if just.starts_with('r') {
            x1 - 8.0 - w / 2.0
        } else {
            (x0 + x1) / 2.0
        };
        label_layout = Some(label_at(l, P::new(x, y)));
    }
    // Translate so the bounding box starts at the origin.
    let shift = |p: &mut P| {
        p.x -= x0;
        p.y -= y0;
    };
    for n in &mut nodes {
        shift(&mut n.pos);
        if let Some(l) = &mut n.xlabel {
            shift(&mut l.pos);
        }
    }
    for e in &mut edges {
        for p in &mut e.points {
            shift(p);
        }
        for a in [&mut e.head_arrow, &mut e.tail_arrow].into_iter().flatten() {
            shift(&mut a.base);
            shift(&mut a.tip);
        }
        for l in [
            &mut e.label,
            &mut e.head_label,
            &mut e.tail_label,
            &mut e.xlabel,
        ]
        .into_iter()
        .flatten()
        {
            shift(&mut l.pos);
        }
    }
    for c in &mut clusters {
        c.rect.x -= x0;
        c.rect.y -= y0;
        if let Some(l) = &mut c.label {
            shift(&mut l.pos);
        }
    }
    if let Some(l) = &mut label_layout {
        shift(&mut l.pos);
    }
    // Outermost clusters first, as dot draws them.
    clusters.sort_by_key(|c| {
        let mut d = 0;
        let mut p = g.subgraphs[c.subgraph].parent;
        while let Some(x) = p {
            d += 1;
            p = g.subgraphs[x].parent;
        }
        d
    });
    Layout {
        width: x1 - x0,
        height: y1 - y0,
        nodes,
        edges,
        clusters,
        label: label_layout,
        warnings: ctx.warnings,
    }
}

/// Extra extent of self loops per node (signed along the order axis).
fn ctx_loop_widths(lg: &LGraph, ctx: &Ctx) -> Vec<f64> {
    let mut w = vec![0.0; ctx.g.nodes.len()];
    for (n, _) in &lg.loops {
        let half = ctx.layout_size(*n).0 / 2.0;
        w[*n] = if ctx.side() > 0.0 {
            lg.nodes[*n].rw - half
        } else {
            -(lg.nodes[*n].lw - half)
        };
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn funnel_straight_and_bent() {
        // Wide portals: straight line.
        let p = funnel(
            P::new(0.0, 0.0),
            P::new(10.0, 100.0),
            &[(-50.0, 50.0, 30.0), (-50.0, 50.0, 60.0)],
        );
        assert_eq!(p.len(), 2);
        // A narrow portal to the right forces a bend.
        let p = funnel(P::new(0.0, 0.0), P::new(0.0, 100.0), &[(40.0, 60.0, 50.0)]);
        assert_eq!(p.len(), 3, "{p:?}");
        assert!((p[1].x - 40.0).abs() < 1e-9);
        let p = funnel(
            P::new(0.0, 0.0),
            P::new(0.0, 100.0),
            &[(-60.0, -40.0, 50.0)],
        );
        assert!((p[1].x + 40.0).abs() < 1e-9, "{p:?}");
        // Several portals: only the binding one bends the path.
        let portals = [
            (3.0, 57.0, 18.0),
            (-1e3, 1e3, 36.0),
            (80.0, 90.0, 50.0),
            (-1e3, 1e3, 70.0),
            (83.0, 137.0, 82.0),
        ];
        let p = funnel(P::new(30.0, 0.0), P::new(110.0, 100.0), &portals);
        assert_eq!(
            p,
            vec![P::new(30.0, 0.0), P::new(80.0, 50.0), P::new(110.0, 100.0)]
        );
    }
}
