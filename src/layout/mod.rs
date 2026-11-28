//! The `dot` layered layout: rank assignment, crossing minimization, coordinate
//! assignment and spline routing (Gansner, Koutsofios, North, Vo 1993).

mod bk;
pub mod ns;
mod order;
mod position;
mod rank;
mod splines;

use crate::graph::{Graph, NodeId, html_value};
use crate::html::{self, HtmlLabel};
use crate::label::{Subst, TextLabel};
use crate::record::Field;
use crate::shapes::{Kind, Shape};
use crate::text::Font;

/// A point in points (1/72 inch), y pointing down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Point {
        Point { x, y }
    }
}

/// An axis-aligned rectangle (top-left corner and size).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A node or edge label's content.
#[derive(Clone, Debug)]
pub enum Label {
    Text(TextLabel),
    Record(Field),
    Html(HtmlLabel),
}

impl Label {
    /// Size of the label content (without node margins).
    pub fn size(&self) -> (f64, f64) {
        match self {
            Label::Text(t) => (t.width, t.height),
            Label::Record(f) => (f.w, f.h),
            Label::Html(h) => (h.width, h.height),
        }
    }
}

/// A placed label.
#[derive(Clone, Debug)]
pub struct LabelLayout {
    pub label: Label,
    /// Center of the label.
    pub pos: Point,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug)]
pub struct NodeLayout {
    /// Center.
    pub pos: Point,
    pub width: f64,
    pub height: f64,
    pub shape: Shape,
    /// The node label, centered at `pos` (records are laid out to fill the node).
    pub label: Label,
    pub xlabel: Option<LabelLayout>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    /// Where the arrow meets the spline.
    pub base: Point,
    /// The arrow tip, at the node boundary.
    pub tip: Point,
}

#[derive(Clone, Debug, Default)]
pub struct EdgeLayout {
    /// Piecewise cubic Bezier: `1 + 3k` points. Empty if the edge is not drawn.
    pub points: Vec<Point>,
    /// Arrow at the head end (`dir=forward/both`).
    pub head_arrow: Option<Arrow>,
    /// Arrow at the tail end (`dir=back/both`).
    pub tail_arrow: Option<Arrow>,
    pub label: Option<LabelLayout>,
    pub head_label: Option<LabelLayout>,
    pub tail_label: Option<LabelLayout>,
    pub xlabel: Option<LabelLayout>,
}

#[derive(Clone, Debug)]
pub struct ClusterLayout {
    /// Index into `Graph::subgraphs`.
    pub subgraph: usize,
    pub rect: Rect,
    pub label: Option<LabelLayout>,
}

/// The result of laying out a graph. Coordinates are in points with the origin at
/// the top-left of the drawing and y pointing down; `width`/`height` exclude `pad`.
#[derive(Clone, Debug)]
pub struct Layout {
    pub width: f64,
    pub height: f64,
    /// Indexed by `NodeId`.
    pub nodes: Vec<NodeLayout>,
    /// Indexed by `EdgeId`.
    pub edges: Vec<EdgeLayout>,
    /// Clusters, outermost first.
    pub clusters: Vec<ClusterLayout>,
    pub label: Option<LabelLayout>,
    /// Warnings such as unknown attributes values.
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankDir {
    TB,
    LR,
    BT,
    RL,
}

impl RankDir {
    pub fn horizontal(self) -> bool {
        matches!(self, RankDir::LR | RankDir::RL)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Splines {
    Spline,
    Line,
    Polyline,
    None,
}

pub(crate) fn attr_f64(v: Option<&str>) -> Option<f64> {
    v.and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|x| x.is_finite())
}

pub(crate) fn attr_bool(v: Option<&str>) -> Option<bool> {
    v.map(|s| {
        let s = s.trim().to_ascii_lowercase();
        s == "true" || s == "yes" || s.parse::<i64>().is_ok_and(|n| n != 0)
    })
}

/// Settings read from graph attributes.
pub(crate) struct Settings {
    pub rankdir: RankDir,
    pub nodesep: f64,
    pub ranksep: f64,
    pub splines: Splines,
    pub ordering_out: bool,
    pub compound: bool,
}

/// Information about one real node used during layout.
pub(crate) struct NodeInfo {
    pub shape: Shape,
    pub label: Label,
    /// Final width/height (not swapped for rankdir).
    pub width: f64,
    pub height: f64,
    pub cluster: Option<usize>,
    /// Extra width on the right for self loops (layout orientation).
    pub loop_width: f64,
}

/// A cluster during layout.
pub(crate) struct Cluster {
    pub subgraph: usize,
    pub parent: Option<usize>,
    pub depth: usize,
    pub label: Option<Label>,
    pub margin: f64,
    /// Top-to-bottom placement of the label: true if at the top.
    pub label_top: bool,
}

pub(crate) struct Ctx<'a> {
    pub g: &'a Graph,
    pub s: Settings,
    pub nodes: Vec<NodeInfo>,
    pub clusters: Vec<Cluster>,
    pub warnings: Vec<String>,
    /// Whether ranks are doubled because some edge has a label.
    pub has_edge_labels: bool,
}

impl Ctx<'_> {
    /// Node size in layout orientation: (extent across ranks, extent along ranks).
    pub fn layout_size(&self, n: NodeId) -> (f64, f64) {
        let info = &self.nodes[n];
        if self.s.rankdir.horizontal() {
            (info.height, info.width)
        } else {
            (info.width, info.height)
        }
    }

    /// Side of the order axis where edge labels and self loops go: +1 (right in
    /// TB/BT) or -1 (which ends up above the edge in LR/RL, as in dot).
    pub fn side(&self) -> f64 {
        if self.s.rankdir.horizontal() {
            -1.0
        } else {
            1.0
        }
    }

    /// Clusters from outermost to innermost containing node n.
    pub fn cluster_path(&self, c: Option<usize>) -> Vec<usize> {
        let mut path = Vec::new();
        let mut cur = c;
        while let Some(x) = cur {
            path.push(x);
            cur = self.clusters[x].parent;
        }
        path.reverse();
        path
    }

    pub fn lca(&self, a: Option<usize>, b: Option<usize>) -> Option<usize> {
        let (pa, pb) = (self.cluster_path(a), self.cluster_path(b));
        let mut res = None;
        for (x, y) in pa.iter().zip(pb.iter()) {
            if x == y {
                res = Some(*x);
            } else {
                break;
            }
        }
        res
    }
}

pub(crate) fn node_font(attrs: &crate::graph::Attrs) -> Font {
    Font::new(
        attrs.get("fontname").unwrap_or("Times-Roman"),
        attr_f64(attrs.get("fontsize")).unwrap_or(14.0).max(1.0),
    )
}

/// Builds a label from an attribute value (plain text or HTML-like).
pub(crate) fn make_label(
    raw: &str,
    font: Font,
    subst: &Subst,
    warnings: &mut Vec<String>,
) -> Label {
    if let Some(markup) = html_value(raw) {
        match html::parse(markup, &font) {
            Ok(h) => return Label::Html(h),
            Err(e) => {
                warnings.push(format!("Warning: syntax error in HTML label: {e}"));
                return Label::Text(TextLabel::new(markup, font, subst));
            }
        }
    }
    Label::Text(TextLabel::new(raw, font, subst))
}

fn prepare_nodes(g: &Graph, s: &Settings, warnings: &mut Vec<String>) -> Vec<NodeInfo> {
    let mut out = Vec::with_capacity(g.nodes.len());
    for node in &g.nodes {
        let a = &node.attrs;
        let shape_name = a.get("shape").unwrap_or("ellipse");
        let mut shape = Shape::from_name(shape_name).unwrap_or_else(|| {
            warnings.push(format!("Warning: using box for unknown shape {shape_name}"));
            Shape::from_name("box").expect("box")
        });
        if shape.kind == Kind::Polygon && shape_name.eq_ignore_ascii_case("polygon") {
            shape.sides = attr_f64(a.get("sides"))
                .map(|x| x as usize)
                .unwrap_or(4)
                .max(3);
            shape.skew = attr_f64(a.get("skew")).unwrap_or(0.0);
            shape.distortion = attr_f64(a.get("distortion")).unwrap_or(0.0);
        }
        if let Some(o) = attr_f64(a.get("orientation")) {
            shape.orientation += o;
        }
        if attr_bool(a.get("regular")) == Some(true) {
            shape.regular = true;
        }
        if let Some(p) = attr_f64(a.get("peripheries")) {
            shape.peripheries = p.max(0.0) as usize;
        }
        let font = node_font(a);
        let subst = Subst {
            node: &node.name,
            graph: &g.name,
            ..Default::default()
        };
        let raw = a.get("label").unwrap_or("\\N");
        let mut label = if shape.kind == Kind::Record {
            let (src, is_html) = match html_value(raw) {
                Some(m) => (m, true),
                None => (raw, false),
            };
            match Field::parse_with(src, !s.rankdir.horizontal(), &font, &subst, is_html) {
                Ok(f) => Label::Record(f),
                Err(e) => {
                    warnings.push(format!(
                        "Warning: bad record label for node {}: {e}",
                        node.name
                    ));
                    Label::Text(TextLabel::new(raw, font.clone(), &subst))
                }
            }
        } else {
            make_label(raw, font.clone(), &subst, warnings)
        };
        // Margins around the label (inches -> points, both sides).
        let (mx, my) = match a.get("margin") {
            Some(m) => {
                let parts: Vec<f64> = m.split(',').filter_map(|p| p.trim().parse().ok()).collect();
                match parts.as_slice() {
                    [x] => (*x * 72.0, *x * 72.0),
                    [x, y, ..] => (*x * 72.0, *y * 72.0),
                    _ => (8.0, 4.0),
                }
            }
            None if shape.no_margin => (0.0, 0.0),
            None => (8.0, 4.0),
        };
        let (lw, lh) = match &mut label {
            Label::Record(f) => {
                f.size((mx, my));
                (f.w, f.h)
            }
            Label::Html(h) => (h.width + 2.0 * mx.min(8.0) * 0.0, h.height),
            l => {
                let (w, h) = l.size();
                (w + 2.0 * mx, h + 2.0 * my)
            }
        };
        let (lw, lh) = if let Label::Html(_) = label {
            // HTML labels already include their own padding; nodes add the margin.
            if shape.no_margin {
                (lw, lh)
            } else {
                (lw + 2.0 * mx, lh + 2.0 * my)
            }
        } else {
            (lw, lh)
        };
        let fixed = matches!(a.get("fixedsize"), Some(v) if v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("shape"));
        let wattr = attr_f64(a.get("width")).map(|w| w * 72.0);
        let hattr = attr_f64(a.get("height")).map(|h| h * 72.0);
        let min = match shape.kind {
            Kind::Plain if shape.no_margin => (wattr.unwrap_or(0.0), hattr.unwrap_or(0.0)),
            Kind::Point => (wattr.unwrap_or(0.0).min(hattr.unwrap_or(f64::MAX)), 0.0),
            // Regular shapes default to the smaller of the default width and height.
            _ if shape.regular => {
                let d = match (wattr, hattr) {
                    (Some(w), Some(h)) => w.min(h),
                    (Some(w), None) => w,
                    (None, Some(h)) => h,
                    (None, None) => 36.0,
                };
                (d, d)
            }
            _ => (wattr.unwrap_or(54.0), hattr.unwrap_or(36.0)),
        };
        let min = if shape.kind == Kind::Point {
            let d = match (wattr, hattr) {
                (Some(w), Some(h)) => w.min(h),
                (Some(w), None) => w,
                (None, Some(h)) => h,
                (None, None) => 3.6,
            };
            (d, d)
        } else {
            min
        };
        let (w, h) = shape.size((lw, lh), min, fixed);
        let (w, h) = if shape.kind == Kind::Point {
            let extra = 2.0 * crate::shapes::GAP * shape.peripheries.saturating_sub(1) as f64;
            (min.0 + extra, min.1 + extra)
        } else {
            (w, h)
        };
        let w = if shape.kind == Kind::Polygon && (shape.distortion != 0.0 || shape.skew != 0.0) {
            let inner = w - 2.0 * crate::shapes::GAP * shape.peripheries.saturating_sub(1) as f64;
            shape.poly_w = inner;
            let pts = crate::shapes::polygon_points(&shape, inner, h);
            let mx = pts.iter().map(|p| p.0.abs()).fold(0.0, f64::max);
            w - inner + 2.0 * mx
        } else {
            w
        };
        // Rotated distorted polygons can also be taller than requested.
        let h = if shape.kind == Kind::Polygon && (shape.distortion != 0.0 || shape.skew != 0.0) {
            let inner_w = w - 2.0 * crate::shapes::GAP * shape.peripheries.saturating_sub(1) as f64;
            let inner_h = h - 2.0 * crate::shapes::GAP * shape.peripheries.saturating_sub(1) as f64;
            shape.poly_h = inner_h;
            let pts = crate::shapes::polygon_points(&shape, inner_w, inner_h);
            let my = pts.iter().map(|p| p.1.abs()).fold(0.0, f64::max);
            h - inner_h + (2.0 * my).max(inner_h)
        } else {
            h
        };
        if let Label::Record(f) = &mut label {
            f.place(-w / 2.0, -h / 2.0, w, h);
        }
        out.push(NodeInfo {
            shape,
            label,
            width: w,
            height: h,
            cluster: None,
            loop_width: 0.0,
        });
    }
    out
}

fn prepare_clusters(g: &Graph, nodes: &mut [NodeInfo], warnings: &mut Vec<String>) -> Vec<Cluster> {
    let mut clusters: Vec<Cluster> = Vec::new();
    // Walk subgraphs depth-first in declaration order, tracking the nearest cluster.
    fn walk(
        g: &Graph,
        sg: usize,
        parent: Option<usize>,
        depth: usize,
        clusters: &mut Vec<Cluster>,
        nodes: &mut [NodeInfo],
        warnings: &mut Vec<String>,
    ) {
        let sub = &g.subgraphs[sg];
        let mut here = parent;
        let mut d = depth;
        if sub.is_cluster() && !sub.nodes.is_empty() {
            let a = &sub.attrs;
            let label = a.get("label").filter(|l| !l.is_empty()).map(|raw| {
                let font = node_font(a);
                let subst = Subst {
                    graph: &sub.name,
                    ..Default::default()
                };
                make_label(raw, font, &subst, warnings)
            });
            let id = clusters.len();
            clusters.push(Cluster {
                subgraph: sg,
                parent,
                depth,
                label,
                margin: attr_f64(a.get("margin")).unwrap_or(8.0),
                label_top: !a.get("labelloc").is_some_and(|l| l.starts_with('b')),
            });
            here = Some(id);
            d += 1;
            for &n in &sub.nodes {
                // A node belongs to the first (and deepest) cluster that claims it.
                let cur = nodes[n].cluster;
                if cur.is_none() || cur == parent {
                    nodes[n].cluster = Some(id);
                }
            }
        }
        for &c in &sub.children {
            walk(g, c, here, d, clusters, nodes, warnings);
        }
    }
    for &r in &g.roots {
        walk(g, r, None, 0, &mut clusters, nodes, warnings);
    }
    clusters
}

fn settings(g: &Graph) -> Settings {
    let a = &g.attrs;
    let rankdir = match a.get("rankdir").map(|s| s.to_ascii_uppercase()) {
        Some(ref s) if s == "LR" => RankDir::LR,
        Some(ref s) if s == "BT" => RankDir::BT,
        Some(ref s) if s == "RL" => RankDir::RL,
        _ => RankDir::TB,
    };
    let splines = match a.get("splines").map(|s| s.to_ascii_lowercase()) {
        Some(s) if s == "line" || s == "false" || s == "no" => Splines::Line,
        Some(s) if s == "polyline" || s == "ortho" => Splines::Polyline,
        Some(s) if s == "none" || s.is_empty() => Splines::None,
        _ => Splines::Spline,
    };
    let ranksep = a
        .get("ranksep")
        .and_then(|v| {
            v.split(|c: char| !(c.is_ascii_digit() || c == '.'))
                .find(|p| !p.is_empty())
        })
        .and_then(|v| v.parse::<f64>().ok())
        .map(|x| (x * 72.0).max(0.02 * 72.0))
        .unwrap_or(36.0);
    Settings {
        rankdir,
        nodesep: attr_f64(a.get("nodesep"))
            .map(|x| (x * 72.0).max(0.02 * 72.0))
            .unwrap_or(18.0),
        ranksep,
        splines,
        ordering_out: a
            .get("ordering")
            .is_some_and(|o| o.eq_ignore_ascii_case("out")),
        compound: attr_bool(a.get("compound")).unwrap_or(false),
    }
}

/// Lays out a graph with the dot algorithm.
pub fn layout(g: &Graph) -> Layout {
    // Debug aid for embedders: OXIDOT_DUMP=dir writes each laid-out graph as DOT.
    if let Some(dir) = std::env::var_os("OXIDOT_DUMP") {
        let n = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
        std::fs::write(
            std::path::Path::new(&dir).join(format!("graph{n}.gv")),
            g.to_dot(),
        )
        .ok();
    }
    let mut warnings = Vec::new();
    let s = settings(g);
    let mut nodes = prepare_nodes(g, &s, &mut warnings);
    let clusters = prepare_clusters(g, &mut nodes, &mut warnings);
    let has_edge_labels = g
        .edges
        .iter()
        .any(|e| e.attrs.get("label").is_some_and(|l| !l.is_empty()));
    let mut ctx = Ctx {
        g,
        s,
        nodes,
        clusters,
        warnings,
        has_edge_labels,
    };
    let timing = std::env::var_os("OXIDOT_TIMING").is_some();
    // Instant::now is unavailable on wasm32-unknown-unknown, so only read the clock on request.
    let t0 = timing.then(std::time::Instant::now);
    let lap = |name: &str| {
        if let Some(t0) = t0 {
            eprintln!("{name}: {:?}", t0.elapsed());
        }
    };
    let ranks = rank::rank(&ctx);
    lap("rank");
    let mut lg = order::build(&mut ctx, &ranks);
    lap("build");
    order::mincross(&ctx, &mut lg);
    lap("mincross");
    position::position(&ctx, &mut lg);
    lap("position");
    let out = splines::finish(ctx, lg);
    lap("splines");
    out
}
