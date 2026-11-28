//! SVG output, structured like Graphviz's (`<g class="node">`, titles, comments).

use crate::color::{self, SvgColor};
use crate::graph::{Attrs, Graph};
use crate::html::HtmlLabel;
use crate::label::{Just, TextLabel};
use crate::layout::{Arrow, Label, LabelLayout, Layout, Point, attr_f64};
use crate::record::Field;
use crate::shapes::{self, Deco, Kind};
use std::fmt::Write;

/// Default `pad` around the drawing, in points.
pub const PAD: f64 = 4.0;

/// Formats a number like Graphviz: two decimals, trailing zeros removed.
pub fn num(x: f64) -> String {
    let mut s = format!("{:.2}", x);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" { "0".into() } else { s }
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Escaping used for titles and comments (dot also escapes '-').
fn escape_title(s: &str) -> String {
    escape(s).replace('-', "&#45;")
}

struct W<'a> {
    out: String,
    h: f64,
    warnings: &'a mut Vec<String>,
    scheme: String,
    grad: usize,
}

#[derive(Default, Clone)]
struct Style {
    dashed: bool,
    dotted: bool,
    bold: bool,
    filled: bool,
    rounded: bool,
    invis: bool,
    diagonals: bool,
    striped: bool,
    radial: bool,
    penwidth: Option<f64>,
}

fn parse_style(s: Option<&str>) -> Style {
    let mut st = Style::default();
    let Some(s) = s else { return st };
    for part in s.split(',') {
        let p = part.trim();
        let (name, arg) = match p.split_once('(') {
            Some((n, a)) => (n.trim(), Some(a.trim_end_matches(')'))),
            None => (p, None),
        };
        match name {
            "dashed" => st.dashed = true,
            "dotted" => st.dotted = true,
            "bold" => st.bold = true,
            "filled" => st.filled = true,
            "rounded" => st.rounded = true,
            "invis" | "invisible" => st.invis = true,
            "diagonals" => st.diagonals = true,
            "striped" | "wedged" => {
                st.striped = true;
                st.filled = true;
            }
            "radial" => {
                st.radial = true;
                st.filled = true;
            }
            "setlinewidth" => st.penwidth = arg.and_then(|a| a.parse().ok()),
            _ => {}
        }
    }
    st
}

impl W<'_> {
    fn y(&self, y: f64) -> f64 {
        y - self.h
    }

    fn pt(&self, p: Point) -> String {
        format!("{},{}", num(p.x), num(self.y(p.y)))
    }

    fn color(&mut self, spec: &str) -> SvgColor {
        let first = spec.split(':').next().unwrap_or(spec);
        let scheme = self.scheme.clone();
        color::resolve(first, &scheme, &mut |w| self.warnings.push(w))
    }

    fn paint(&mut self, attr: &str, spec: &str) -> String {
        let c = self.color(spec);
        let mut s = format!(" {attr}=\"{}\"", c.value);
        if let Some(o) = c.opacity {
            write!(s, " {attr}-opacity=\"{:.6}\"", o).ok();
        }
        s
    }

    fn stroke_attrs(&self, st: &Style, penwidth: f64) -> String {
        let mut s = String::new();
        let pw = st
            .penwidth
            .unwrap_or(if st.bold { penwidth.max(2.0) } else { penwidth });
        if (pw - 1.0).abs() > 1e-9 {
            write!(s, " stroke-width=\"{}\"", num(pw)).ok();
        }
        if st.dashed {
            s.push_str(" stroke-dasharray=\"5,2\"");
        } else if st.dotted {
            s.push_str(" stroke-dasharray=\"1,5\"");
        }
        s
    }

    /// Fill attribute for a possibly gradient fill (`a:b`) on an object with the given bounds.
    fn fill(&mut self, spec: &str, id: &str, x0: f64, x1: f64, y: f64, radial: bool) -> String {
        let parts: Vec<&str> = spec.split(':').filter(|s| !s.is_empty()).collect();
        if parts.len() >= 2 {
            let c0 = self.color(parts[0]);
            let c1 = self.color(parts[1]);
            let gid = format!("{id}_{}_{}", if radial { "r" } else { "l" }, self.grad);
            self.grad += 1;
            if radial {
                writeln!(
                    self.out,
                    "<defs>\n<radialGradient id=\"{gid}\" cx=\"50%\" cy=\"50%\" r=\"75%\" fx=\"50%\" fy=\"50%\">\n<stop offset=\"0\" style=\"stop-color:{};stop-opacity:1.;\"/>\n<stop offset=\"1\" style=\"stop-color:{};stop-opacity:1.;\"/>\n</radialGradient>\n</defs>",
                    c0.value, c1.value
                )
                .ok();
            } else {
                writeln!(
                    self.out,
                    "<defs>\n<linearGradient id=\"{gid}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" >\n<stop offset=\"0\" style=\"stop-color:{};stop-opacity:1.;\"/>\n<stop offset=\"1\" style=\"stop-color:{};stop-opacity:1.;\"/>\n</linearGradient>\n</defs>",
                    num(x0),
                    num(self.y(y)),
                    num(x1),
                    num(self.y(y)),
                    c0.value,
                    c1.value
                )
                .ok();
            }
            return format!(" fill=\"url(#{gid})\"");
        }
        self.paint("fill", spec)
    }

    fn text_label(&mut self, t: &TextLabel, center: Point, width: f64, color: Option<&str>) {
        let lh = t.font.line_height();
        let n = t.lines.len() as f64;
        let top = center.y - n * lh / 2.0;
        for (i, line) in t.lines.iter().enumerate() {
            if line.text.is_empty() {
                continue;
            }
            let y = top + i as f64 * lh + t.font.ascent();
            let (anchor, x) = match line.just {
                Just::Center => ("middle", center.x),
                Just::Left => ("start", center.x - width / 2.0),
                Just::Right => ("end", center.x + width / 2.0),
            };
            self.text(&line.text, anchor, Point::new(x, y), &t.font, color, None);
        }
    }

    fn text(
        &mut self,
        s: &str,
        anchor: &str,
        p: Point,
        font: &crate::text::Font,
        color: Option<&str>,
        deco: Option<&str>,
    ) {
        let mut attrs = format!(
            "<text xml:space=\"preserve\" text-anchor=\"{anchor}\" x=\"{}\" y=\"{}\" font-family=\"{}\"",
            num(p.x),
            num(self.y(p.y)),
            escape(&font.svg_family)
        );
        let weight = font.svg_weight.or(
            if font.bold
                && font.svg_weight.is_none()
                && !font.svg_family.to_ascii_lowercase().contains("bold")
            {
                Some("bold")
            } else {
                None
            },
        );
        if let Some(w) = weight {
            write!(attrs, " font-weight=\"{w}\"").ok();
        }
        let style = font.svg_style.or(
            if font.italic
                && font.svg_style.is_none()
                && !font.svg_family.to_ascii_lowercase().contains("italic")
            {
                Some("italic")
            } else {
                None
            },
        );
        if let Some(st) = style {
            write!(attrs, " font-style=\"{st}\"").ok();
        }
        if let Some(d) = deco {
            write!(attrs, " text-decoration=\"{d}\"").ok();
        }
        write!(attrs, " font-size=\"{:.2}\"", font.size).ok();
        if let Some(c) = color {
            let c = self.color(c);
            if c.value != "black" {
                write!(attrs, " fill=\"{}\"", c.value).ok();
                if let Some(o) = c.opacity {
                    write!(attrs, " fill-opacity=\"{:.6}\"", o).ok();
                }
            }
        }
        writeln!(self.out, "{attrs}>{}</text>", escape(s)).ok();
    }

    fn label(&mut self, l: &LabelLayout, color: Option<&str>) {
        match &l.label {
            Label::Text(t) => self.text_label(t, l.pos, l.width, color),
            Label::Html(h) => self.html(h, l.pos, color),
            Label::Record(_) => {}
        }
    }

    fn polygon(&mut self, pts: &[Point], fill: &str, stroke: &str, extra: &str) {
        let mut s = String::new();
        for p in pts.iter().chain(pts.first()) {
            if !s.is_empty() {
                s.push(' ');
            }
            s.push_str(&self.pt(*p));
        }
        writeln!(self.out, "<polygon{fill}{stroke}{extra} points=\"{s}\"/>").ok();
    }

    fn polyline(&mut self, pts: &[Point], stroke: &str, extra: &str) {
        let s: Vec<String> = pts.iter().map(|p| self.pt(*p)).collect();
        writeln!(
            self.out,
            "<polyline fill=\"none\"{stroke}{extra} points=\"{}\"/>",
            s.join(" ")
        )
        .ok();
    }

    fn path(&mut self, pts: &[Point], fill: &str, stroke: &str, extra: &str) {
        let mut d = format!("M{}", self.pt(pts[0]));
        for (i, p) in pts[1..].iter().enumerate() {
            d.push(if i == 0 { 'C' } else { ' ' });
            d.push_str(&self.pt(*p));
        }
        writeln!(self.out, "<path{fill}{stroke}{extra} d=\"{d}\"/>").ok();
    }

    fn html(&mut self, h: &HtmlLabel, center: Point, color: Option<&str>) {
        crate::html::render(h, center, color, &mut |item| match item {
            crate::html::Draw::Rect {
                x,
                y,
                w,
                h,
                fill,
                stroke,
                penwidth,
                rounded,
            } => {
                let fill_s = match fill {
                    Some(f) => self.paint("fill", &f),
                    None => " fill=\"none\"".into(),
                };
                let stroke_s = match &stroke {
                    Some(s) => self.paint("stroke", s),
                    None => " stroke=\"none\"".into(),
                };
                let extra = if stroke.is_some() && (penwidth - 1.0).abs() > 1e-9 {
                    format!(" stroke-width=\"{}\"", num(penwidth))
                } else {
                    String::new()
                };
                let pts = [
                    Point::new(x, y + h),
                    Point::new(x, y),
                    Point::new(x + w, y),
                    Point::new(x + w, y + h),
                ];
                if rounded {
                    let p = rounded_path(x, y, w, h, 12.0);
                    self.path(&p, &fill_s, &stroke_s, &extra);
                } else {
                    self.polygon(&pts, &fill_s, &stroke_s, &extra);
                }
            }
            crate::html::Draw::Text {
                text,
                anchor,
                pos,
                font,
                color,
                deco,
            } => {
                self.text(&text, anchor, pos, &font, color.as_deref(), deco);
            }
            crate::html::Draw::Line { a, b, color } => {
                let stroke = self.paint("stroke", &color);
                self.polyline(&[a, b], &stroke, "");
            }
        });
    }
}

/// Bezier control points for a rounded rectangle (radius r), dot style.
fn rounded_path(x: f64, y: f64, w: f64, h: f64, r: f64) -> Vec<Point> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = r / 2.0;
    let (x0, y0, x1, y1) = (x, y, x + w, y + h);
    let p = Point::new;
    let mut v = vec![p(x1 - r, y0)];
    let seg = |a: Point, b: Point, v: &mut Vec<Point>| {
        v.push(a);
        v.push(b);
        v.push(b);
    };
    // top edge leftwards, then corners counterclockwise (in screen space).
    seg(p(x1 - r, y0), p(x0 + r, y0), &mut v);
    v.extend([p(x0 + r - k, y0), p(x0, y0 + r - k), p(x0, y0 + r)]);
    seg(p(x0, y0 + r), p(x0, y1 - r), &mut v);
    v.extend([p(x0, y1 - r + k), p(x0 + r - k, y1), p(x0 + r, y1)]);
    seg(p(x0 + r, y1), p(x1 - r, y1), &mut v);
    v.extend([p(x1 - r + k, y1), p(x1, y1 - r + k), p(x1, y1 - r)]);
    seg(p(x1, y1 - r), p(x1, y0 + r), &mut v);
    v.extend([p(x1, y0 + r - k), p(x1 - r + k, y0), p(x1 - r, y0)]);
    v
}

/// Shifts every control point sideways by `d` along the local normal.
fn offset_curve(pts: &[Point], d: f64) -> Vec<Point> {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let a = pts[i.saturating_sub(1)];
            let b = pts[(i + 1).min(n - 1)];
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let l = dx.hypot(dy);
            if l < 1e-9 {
                return pts[i];
            }
            Point::new(pts[i].x - dy / l * d, pts[i].y + dx / l * d)
        })
        .collect()
}

/// Draws one arrowhead (possibly several shapes like "veevee") from base to tip.
fn arrow(w: &mut W, a: &Arrow, name: &str, size: f64, color: &str, extra: &str) {
    let dir = Point::new(a.tip.x - a.base.x, a.tip.y - a.base.y);
    let total = dir.x.hypot(dir.y);
    if total < 1e-9 {
        return;
    }
    let u = Point::new(dir.x / total, dir.y / total);
    let nrm = Point::new(u.y, -u.x);
    let shapes = split_arrow(name);
    let count = shapes.len().max(1) as f64;
    let seg = total / count;
    let at = |base: Point, along: f64, side: f64| {
        Point::new(
            base.x + u.x * along + nrm.x * side,
            base.y + u.y * along + nrm.y * side,
        )
    };
    let stroke = w.paint("stroke", color);
    let solid = w.paint("fill", color);
    // Draw from the tip backwards so the first shape is at the tip.
    for (i, (open, side, shape)) in shapes.iter().enumerate() {
        let tip = at(a.tip, -(i as f64) * seg, 0.0);
        let base = at(tip, -seg, 0.0);
        let fill = if *open {
            " fill=\"none\"".to_string()
        } else {
            solid.clone()
        };
        let half = 3.5 * size * (seg / (10.0 * size)).clamp(0.35, 1.0);
        let (l, r) = match side {
            Some('l') => (half, 0.0),
            Some('r') => (0.0, half),
            _ => (half, half),
        };
        match shape.as_str() {
            "inv" => {
                let pts = [at(tip, 0.0, l), base, at(tip, 0.0, -r)];
                w.polygon(&pts, &fill, &stroke, extra);
            }
            "dot" => {
                let rad = seg / 2.0;
                let c = at(base, rad, 0.0);
                writeln!(
                    w.out,
                    "<ellipse{fill}{stroke}{extra} cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\"/>",
                    num(c.x),
                    num(w.y(c.y)),
                    num(rad),
                    num(rad)
                )
                .ok();
            }
            "box" => {
                let s = seg * 0.8 / 2.0;
                let pts = [
                    at(base, 0.0, l.min(s)),
                    at(base, seg * 0.8, l.min(s)),
                    at(base, seg * 0.8, -r.min(s)),
                    at(base, 0.0, -r.min(s)),
                ];
                w.polygon(&pts, &fill, &stroke, extra);
                w.polyline(&[at(base, seg * 0.8, 0.0), tip], &stroke, extra);
            }
            "diamond" => {
                let mid = at(base, seg / 2.0, 0.0);
                let hw = seg / 3.0;
                let pts = [
                    base,
                    at(mid, 0.0, if l > 0.0 { hw } else { 0.0 }),
                    tip,
                    at(mid, 0.0, if r > 0.0 { -hw } else { 0.0 }),
                ];
                w.polygon(&pts, &fill, &stroke, extra);
            }
            "tee" => {
                let pts = [
                    at(tip, -seg * 0.2, l * 1.4),
                    at(tip, -seg * 0.4, l * 1.4),
                    at(tip, -seg * 0.4, -r * 1.4),
                    at(tip, -seg * 0.2, -r * 1.4),
                ];
                w.polygon(&pts, &fill, &stroke, extra);
                w.polyline(&[base, at(tip, -seg * 0.4, 0.0)], &stroke, extra);
            }
            "vee" => {
                let pts = [
                    at(base, 0.0, l),
                    tip,
                    at(base, 0.0, -r),
                    at(base, seg * 0.4, 0.0),
                ];
                w.polygon(&pts, &fill, &stroke, extra);
            }
            "crow" => {
                let pts = [
                    at(tip, 0.0, l),
                    base,
                    at(tip, 0.0, -r),
                    at(tip, -seg * 0.4, 0.0),
                ];
                w.polygon(&pts, &fill, &stroke, extra);
            }
            "curve" | "icurve" => {
                w.polyline(&[base, tip], &stroke, extra);
            }
            _ => {
                let pts = [at(base, 0.0, l), tip, at(base, 0.0, -r)];
                w.polygon(&pts, &fill, &stroke, extra);
            }
        }
    }
}

/// Splits "oboxveelnormal" into (open, side, shape) parts. "empty" means "onormal".
pub fn split_arrow(name: &str) -> Vec<(bool, Option<char>, String)> {
    const SHAPES: [&str; 11] = [
        "normal", "inv", "dot", "box", "diamond", "tee", "vee", "crow", "curve", "icurve", "none",
    ];
    let mut out = Vec::new();
    let mut s = name.trim();
    while !s.is_empty() && out.len() < 4 {
        let mut open = false;
        let mut side = None;
        // Legacy names.
        for (old, new) in [
            ("empty", "onormal"),
            ("invempty", "oinv"),
            ("ediamond", "odiamond"),
            ("open", "vee"),
            ("halfopen", "lvee"),
            ("invdot", "invdot"),
            ("invodot", "invodot"),
        ] {
            if s == old {
                s = new;
            }
        }
        if let Some(r) = s.strip_prefix('o') {
            open = true;
            s = r;
        }
        if let Some(r) = s.strip_prefix('l') {
            side = Some('l');
            s = r;
        } else if let Some(r) = s.strip_prefix('r') {
            side = Some('r');
            s = r;
        }
        let Some(shape) = SHAPES.iter().find(|sh| s.starts_with(*sh)) else {
            break;
        };
        s = &s[shape.len()..];
        if *shape != "none" {
            out.push((open, side, shape.to_string()));
        }
    }
    out
}

fn node_shape(w: &mut W, g: &Graph, lay: &Layout, n: usize, id: &str) {
    let node = &lay.nodes[n];
    let a = &g.nodes[n].attrs;
    let st = parse_style(a.get("style"));
    let penwidth = attr_f64(a.get("penwidth")).unwrap_or(1.0);
    let color_spec = a.get("color").unwrap_or("black").to_string();
    let filled = st.filled || node.shape.kind == Kind::Point;
    let fill_spec = a
        .get("fillcolor")
        .or(a.get("color"))
        .unwrap_or(if node.shape.kind == Kind::Point {
            "black"
        } else {
            "lightgrey"
        })
        .to_string();
    let (cx, cy, wd, ht) = (node.pos.x, node.pos.y, node.width, node.height);
    let extra = w.stroke_attrs(&st, penwidth);
    let stroke = if node.shape.peripheries == 0 && node.shape.kind == Kind::Plain {
        String::new()
    } else {
        let pc = a
            .get("pencolor")
            .map(|s| s.to_string())
            .unwrap_or(color_spec.clone());
        w.paint("stroke", &pc)
    };
    let fill_for = |w: &mut W, x0: f64, x1: f64| -> String {
        if filled {
            w.fill(&fill_spec, id, x0, x1, cy, st.radial)
        } else {
            " fill=\"none\"".into()
        }
    };
    let rel = |pts: &[(f64, f64)]| -> Vec<Point> {
        pts.iter()
            .map(|&(x, y)| Point::new(cx + x, cy + y))
            .collect()
    };
    let shape = node.shape;
    let gap = shapes::GAP;
    let per = shape.peripheries;
    match shape.kind {
        Kind::Plain => {
            if filled {
                let f = fill_for(w, cx - wd / 2.0, cx + wd / 2.0);
                let pts = rel(&[
                    (wd / 2.0, -ht / 2.0),
                    (-wd / 2.0, -ht / 2.0),
                    (-wd / 2.0, ht / 2.0),
                    (wd / 2.0, ht / 2.0),
                ]);
                w.polygon(&pts, &f, " stroke=\"transparent\"", "");
            }
        }
        Kind::Ellipse | Kind::Point => {
            let inner = (per.max(1) - 1) as f64 * gap;
            for k in 0..per.max(1) {
                let (rx, ry) = (
                    wd / 2.0 - inner + k as f64 * gap,
                    ht / 2.0 - inner + k as f64 * gap,
                );
                let f = if k == 0 {
                    fill_for(w, cx - rx, cx + rx)
                } else {
                    " fill=\"none\"".into()
                };
                if per == 0 && !filled {
                    continue;
                }
                let s = if per == 0 {
                    " stroke=\"transparent\"".to_string()
                } else {
                    stroke.clone()
                };
                writeln!(
                    w.out,
                    "<ellipse{f}{s}{extra} cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\"/>",
                    num(cx),
                    num(w.y(cy)),
                    num(rx),
                    num(ry)
                )
                .ok();
            }
            if shape.deco == Deco::Mcircle {
                let r = wd / 2.0;
                let yy = r * 0.75;
                let xx = (r * r - yy * yy).sqrt();
                w.polyline(
                    &[Point::new(cx + xx, cy - yy), Point::new(cx - xx, cy - yy)],
                    &stroke,
                    &extra,
                );
                w.polyline(
                    &[Point::new(cx + xx, cy + yy), Point::new(cx - xx, cy + yy)],
                    &stroke,
                    &extra,
                );
            }
        }
        Kind::Record => {
            let f = fill_for(w, cx - wd / 2.0, cx + wd / 2.0);
            let rounded = a
                .get("shape")
                .is_some_and(|s| s.eq_ignore_ascii_case("mrecord"))
                || st.rounded;
            if rounded {
                let p = rounded_path(cx - wd / 2.0, cy - ht / 2.0, wd, ht, 12.0);
                w.path(&p, &f, &stroke, &extra);
            } else {
                let pts = rel(&[
                    (-wd / 2.0, ht / 2.0),
                    (-wd / 2.0, -ht / 2.0),
                    (wd / 2.0, -ht / 2.0),
                    (wd / 2.0, ht / 2.0),
                ]);
                w.polygon(&pts, &f, &stroke, &extra);
            }
        }
        _ => {
            let pts = match shape.kind {
                Kind::Polygon => {
                    let inner_w = wd - 2.0 * gap * per.saturating_sub(1) as f64;
                    let inner_h = ht - 2.0 * gap * per.saturating_sub(1) as f64;
                    shapes::polygon_points(&shape, inner_w, inner_h)
                }
                Kind::Star => shapes::star_points(wd, ht),
                _ => vec![
                    (wd / 2.0, -ht / 2.0),
                    (-wd / 2.0, -ht / 2.0),
                    (-wd / 2.0, ht / 2.0),
                    (wd / 2.0, ht / 2.0),
                ],
            };
            let (hw, hh) = (wd / 2.0, ht / 2.0);
            let f = fill_for(w, cx - hw, cx + hw);
            match shape.kind {
                Kind::Note => {
                    let p = rel(&[
                        (hw - 6.0, -hh),
                        (-hw, -hh),
                        (-hw, hh),
                        (hw, hh),
                        (hw, -hh + 6.0),
                    ]);
                    w.polygon(&p, &f, &stroke, &extra);
                    w.polyline(
                        &rel(&[(hw - 6.0, -hh), (hw - 6.0, -hh + 6.0)]),
                        &stroke,
                        &extra,
                    );
                    w.polyline(
                        &rel(&[(hw, -hh + 6.0), (hw - 6.0, -hh + 6.0)]),
                        &stroke,
                        &extra,
                    );
                }
                Kind::Tab => {
                    let p = rel(&[
                        (hw, -hh),
                        (-hw + 12.0, -hh),
                        (-hw + 12.0, -hh - 4.0),
                        (-hw, -hh - 4.0),
                        (-hw, hh),
                        (hw, hh),
                    ]);
                    w.polygon(&p, &f, &stroke, &extra);
                    w.polyline(&rel(&[(-hw, -hh), (-hw + 12.0, -hh)]), &stroke, &extra);
                }
                Kind::Folder => {
                    let p = rel(&[
                        (hw, -hh),
                        (hw - 3.0, -hh - 4.0),
                        (hw - 24.0, -hh - 4.0),
                        (hw - 27.0, -hh),
                        (-hw, -hh),
                        (-hw, hh),
                        (hw, hh),
                    ]);
                    w.polygon(&p, &f, &stroke, &extra);
                }
                Kind::Box3d => {
                    let p = rel(&[
                        (hw, -hh),
                        (-hw + 4.0, -hh),
                        (-hw, -hh + 4.0),
                        (-hw, hh),
                        (hw - 4.0, hh),
                        (hw, hh - 4.0),
                    ]);
                    w.polygon(&p, &f, &stroke, &extra);
                    w.polyline(
                        &rel(&[(hw - 4.0, -hh + 4.0), (-hw, -hh + 4.0)]),
                        &stroke,
                        &extra,
                    );
                    w.polyline(
                        &rel(&[(hw - 4.0, -hh + 4.0), (hw - 4.0, hh)]),
                        &stroke,
                        &extra,
                    );
                    w.polyline(&rel(&[(hw - 4.0, -hh + 4.0), (hw, -hh)]), &stroke, &extra);
                }
                Kind::Component => {
                    let p = rel(&[
                        (hw, -hh),
                        (-hw, -hh),
                        (-hw, -hh + 4.0),
                        (-hw - 4.0, -hh + 4.0),
                        (-hw - 4.0, -hh + 8.0),
                        (-hw, -hh + 8.0),
                        (-hw, hh - 8.0),
                        (-hw - 4.0, hh - 8.0),
                        (-hw - 4.0, hh - 4.0),
                        (-hw, hh - 4.0),
                        (-hw, hh),
                        (hw, hh),
                    ]);
                    w.polygon(&p, &f, &stroke, &extra);
                    w.polyline(
                        &rel(&[
                            (-hw, -hh + 4.0),
                            (-hw + 4.0, -hh + 4.0),
                            (-hw + 4.0, -hh + 8.0),
                            (-hw, -hh + 8.0),
                        ]),
                        &stroke,
                        &extra,
                    );
                    w.polyline(
                        &rel(&[
                            (-hw, hh - 8.0),
                            (-hw + 4.0, hh - 8.0),
                            (-hw + 4.0, hh - 4.0),
                            (-hw, hh - 4.0),
                        ]),
                        &stroke,
                        &extra,
                    );
                }
                Kind::Underline => {
                    w.polygon(&rel(&pts), &f, " stroke=\"transparent\"", "");
                    w.polyline(&rel(&[(-hw, hh), (hw, hh)]), &stroke, &extra);
                }
                Kind::Cylinder => {
                    let ry = (ht / 11.0).min(hw);
                    let k = 0.5523;
                    let (x0, x1, y0, y1) = (cx - hw, cx + hw, cy - hh, cy + hh);
                    let p = Point::new;
                    let body = vec![
                        p(x1, y0 + ry),
                        p(x1, y0 + ry * (1.0 - k)),
                        p(cx + hw * k, y0),
                        p(cx, y0),
                        p(cx - hw * k, y0),
                        p(x0, y0 + ry * (1.0 - k)),
                        p(x0, y0 + ry),
                        p(x0, y0 + ry),
                        p(x0, y1 - ry),
                        p(x0, y1 - ry),
                        p(x0, y1 - ry * (1.0 - k)),
                        p(cx - hw * k, y1),
                        p(cx, y1),
                        p(cx + hw * k, y1),
                        p(x1, y1 - ry * (1.0 - k)),
                        p(x1, y1 - ry),
                        p(x1, y1 - ry),
                        p(x1, y0 + ry),
                        p(x1, y0 + ry),
                    ];
                    w.path(&body, &f, &stroke, &extra);
                    let lip = vec![
                        p(x1, y0 + ry),
                        p(x1, y0 + ry * (1.0 + k)),
                        p(cx + hw * k, y0 + 2.0 * ry),
                        p(cx, y0 + 2.0 * ry),
                        p(cx - hw * k, y0 + 2.0 * ry),
                        p(x0, y0 + ry * (1.0 + k)),
                        p(x0, y0 + ry),
                    ];
                    w.path(&lip, " fill=\"none\"", &stroke, &extra);
                }
                _ => {
                    if st.rounded && shape.kind == Kind::Box {
                        let p = rounded_path(cx - hw, cy - hh, wd, ht, 12.0);
                        w.path(&p, &f, &stroke, &extra);
                    } else {
                        w.polygon(&rel(&pts), &f, &stroke, &extra);
                        let mut outer = pts.clone();
                        for _ in 1..per {
                            outer = shapes::offset_polygon(&outer, gap);
                            w.polygon(&rel(&outer), " fill=\"none\"", &stroke, &extra);
                        }
                    }
                    if st.diagonals || shape.deco == Deco::Msquare {
                        let d = 12.0f64.min(wd / 3.0).min(ht / 3.0);
                        w.polyline(&rel(&[(-hw + d, -hh), (-hw, -hh + d)]), &stroke, &extra);
                        w.polyline(&rel(&[(-hw, hh - d), (-hw + d, hh)]), &stroke, &extra);
                        w.polyline(&rel(&[(hw - d, hh), (hw, hh - d)]), &stroke, &extra);
                        w.polyline(&rel(&[(hw, -hh + d), (hw - d, -hh)]), &stroke, &extra);
                    }
                    if shape.deco == Deco::Mdiamond && pts.len() == 4 {
                        // Ticks cutting each corner, at most 12 along the side.
                        for i in 0..4 {
                            let v = pts[i];
                            let a = pts[(i + 3) % 4];
                            let b = pts[(i + 1) % 4];
                            let side = ((a.0 - v.0).hypot(a.1 - v.1)).max(1e-9);
                            let t = (12.0f64.min(side / 3.0)) / side;
                            let p1 = (v.0 + (a.0 - v.0) * t, v.1 + (a.1 - v.1) * t);
                            let p2 = (v.0 + (b.0 - v.0) * t, v.1 + (b.1 - v.1) * t);
                            w.polyline(&rel(&[p1, p2]), &stroke, &extra);
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn record_fields(
    w: &mut W,
    f: &Field,
    center: Point,
    color: Option<&str>,
    stroke: &str,
    extra: &str,
    first: bool,
    parent_horizontal: bool,
) {
    let (x, y) = (center.x + f.x, center.y + f.y);
    if !first {
        // Separator on the leading edge.
        let line = if parent_horizontal {
            [Point::new(x, y), Point::new(x, y + f.h)]
        } else {
            [Point::new(x, y), Point::new(x + f.w, y)]
        };
        w.polyline(&line, stroke, extra);
    }
    if let Some(l) = &f.label {
        let c = Point::new(x + f.w / 2.0, y + f.h / 2.0);
        w.text_label(l, c, f.w - 16.0, color);
    }
    if let Some(h) = &f.html {
        let c = Point::new(x + f.w / 2.0, y + f.h / 2.0);
        w.html(h, c, color);
    }
    for (i, c) in f.children.iter().enumerate() {
        record_fields(w, c, center, color, stroke, extra, i == 0, f.horizontal);
    }
}

fn link_open(w: &mut W, a: &Attrs, id: &str, title: &str) -> bool {
    let href = a.get("URL").or(a.get("href"));
    let tooltip = a.get("tooltip");
    if href.is_none() && tooltip.is_none() {
        return false;
    }
    write!(w.out, "<g id=\"a_{id}\"><a").ok();
    if let Some(h) = href {
        write!(w.out, " xlink:href=\"{}\"", escape(h)).ok();
    }
    write!(
        w.out,
        " xlink:title=\"{}\"",
        escape(tooltip.unwrap_or(title))
    )
    .ok();
    if let Some(t) = a.get("target") {
        write!(w.out, " target=\"{}\"", escape(t)).ok();
    }
    writeln!(w.out, ">").ok();
    true
}

fn link_close(w: &mut W, open: bool) {
    if open {
        writeln!(w.out, "</a>\n</g>").ok();
    }
}

/// Renders a laid-out graph to SVG.
pub fn render(g: &Graph, lay: &Layout, warnings: &mut Vec<String>) -> String {
    // `pad` is in inches ("x,y" or one value).
    let pad: Vec<f64> = g
        .attrs
        .get("pad")
        .map(|p| {
            p.split(',')
                .filter_map(|x| x.trim().parse::<f64>().ok())
                .map(|x| x * 72.0)
                .collect()
        })
        .unwrap_or_default();
    let (px, py) = match pad.as_slice() {
        [x] => (*x, *x),
        [x, y, ..] => (*x, *y),
        _ => (PAD, PAD),
    };
    let (mut total_w, mut total_h) = (lay.width + 2.0 * px, lay.height + 2.0 * py);
    // `size="w,h"` (inches) scales the drawing down to fit, or up with a trailing '!'.
    let mut scale = 1.0;
    if let Some(sz) = g.attrs.get("size") {
        let fill = sz.trim_end().ends_with('!');
        let v: Vec<f64> = sz
            .trim_end_matches('!')
            .split(',')
            .filter_map(|x| x.trim().parse::<f64>().ok())
            .filter(|x| *x > 0.0)
            .collect();
        if let Some(&sw) = v.first() {
            let sh = *v.get(1).unwrap_or(&sw);
            let f = (sw * 72.0 / total_w).min(sh * 72.0 / total_h);
            if f < 1.0 || (fill && f > 1.0) {
                scale = f;
            }
        }
    }
    total_w *= scale;
    total_h *= scale;
    let mut w = W {
        out: String::with_capacity(4096 + 600 * (g.nodes.len() + g.edges.len())),
        h: lay.height,
        warnings,
        scheme: g.attrs.get("colorscheme").unwrap_or("").to_string(),
        grad: 0,
    };
    let title = escape_title(&g.name);
    write!(
        w.out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\"\n \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">\n<!-- Generated by oxidot {} -->\n<!-- Title: {} Pages: 1 -->\n<svg width=\"{}pt\" height=\"{}pt\"\n viewBox=\"0.00 0.00 {:.2} {:.2}\" xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">\n<g id=\"graph0\" class=\"graph\" transform=\"scale({} {}) rotate(0) translate({} {})\">\n<title>{}</title>\n",
        env!("CARGO_PKG_VERSION"),
        title,
        total_w.round(),
        total_h.round(),
        total_w,
        total_h,
        if scale == 1.0 { "1".to_string() } else { format!("{scale:.6}") },
        if scale == 1.0 { "1".to_string() } else { format!("{scale:.6}") },
        num(px),
        num(lay.height + py),
        title
    )
    .ok();
    let bg = g.attrs.get("bgcolor").unwrap_or("white").to_string();
    let bgfill = w.paint("fill", &bg);
    let corners = [
        Point::new(-px, lay.height + py),
        Point::new(-px, -py),
        Point::new(lay.width + px, -py),
        Point::new(lay.width + px, lay.height + py),
    ];
    w.polygon(&corners, &bgfill, " stroke=\"none\"", "");
    if let Some(l) = &lay.label {
        w.label(l, g.attrs.get("fontcolor"));
    }
    // Clusters.
    for (i, c) in lay.clusters.iter().enumerate() {
        let sg = &g.subgraphs[c.subgraph];
        let a = &sg.attrs;
        let st = parse_style(a.get("style"));
        let id = format!("clust{}", i + 1);
        writeln!(
            w.out,
            "<g id=\"{id}\" class=\"cluster\">\n<title>{}</title>",
            escape_title(&sg.name)
        )
        .ok();
        let link = link_open(&mut w, a, &id, &sg.name);
        if !st.invis {
            let r = c.rect;
            let pencolor = a
                .get("pencolor")
                .or(a.get("color"))
                .unwrap_or("black")
                .to_string();
            let fill_spec = a
                .get("fillcolor")
                .or(a.get("color"))
                .or(a.get("bgcolor"))
                .unwrap_or("lightgrey")
                .to_string();
            let fill = if st.filled {
                w.fill(
                    &fill_spec,
                    &id,
                    r.x,
                    r.x + r.width,
                    r.y + r.height / 2.0,
                    st.radial,
                )
            } else if let Some(bg) = a.get("bgcolor") {
                let bg = bg.to_string();
                w.paint("fill", &bg)
            } else {
                " fill=\"none\"".to_string()
            };
            let stroke = w.paint("stroke", &pencolor);
            let penwidth = attr_f64(a.get("penwidth")).unwrap_or(1.0);
            let extra = w.stroke_attrs(&st, penwidth);
            if st.rounded {
                let p = rounded_path(r.x, r.y, r.width, r.height, 12.0);
                w.path(&p, &fill, &stroke, &extra);
            } else {
                let pts = [
                    Point::new(r.x, r.y + r.height),
                    Point::new(r.x, r.y),
                    Point::new(r.x + r.width, r.y),
                    Point::new(r.x + r.width, r.y + r.height),
                ];
                w.polygon(&pts, &fill, &stroke, &extra);
            }
            if let Some(l) = &c.label {
                w.label(l, a.get("fontcolor"));
            }
        }
        link_close(&mut w, link);
        writeln!(w.out, "</g>").ok();
    }
    // Nodes, each followed by the edges whose endpoints have both been drawn.
    let mut edges_at: Vec<Vec<usize>> = vec![Vec::new(); g.nodes.len()];
    for (i, e) in g.edges.iter().enumerate() {
        edges_at[e.tail.max(e.head)].push(i);
    }
    for n in 0..g.nodes.len() {
        let node = &g.nodes[n];
        let a = &node.attrs;
        let st = parse_style(a.get("style"));
        if !st.invis {
            let id = format!("node{}", n + 1);
            let t = escape_title(&node.name);
            writeln!(
                w.out,
                "<!-- {t} -->\n<g id=\"{id}\" class=\"node\">\n<title>{t}</title>"
            )
            .ok();
            let link = link_open(&mut w, a, &id, &node.name);
            node_shape(&mut w, g, lay, n, &id);
            let nl = &lay.nodes[n];
            let fontcolor = a.get("fontcolor");
            match &nl.label {
                Label::Text(_) if nl.shape.kind == Kind::Point => {}
                Label::Text(t) => {
                    let inner = nl.width - 16.0;
                    w.text_label(t, nl.pos, inner.max(t.width), fontcolor);
                }
                Label::Record(f) => {
                    let st2 = parse_style(a.get("style"));
                    let penwidth = attr_f64(a.get("penwidth")).unwrap_or(1.0);
                    let extra = w.stroke_attrs(&st2, penwidth);
                    let pc = a
                        .get("pencolor")
                        .or(a.get("color"))
                        .unwrap_or("black")
                        .to_string();
                    let stroke = w.paint("stroke", &pc);
                    for (i, c) in f.children.iter().enumerate() {
                        record_fields(
                            &mut w,
                            c,
                            nl.pos,
                            fontcolor,
                            &stroke,
                            &extra,
                            i == 0,
                            f.horizontal,
                        );
                    }
                }
                Label::Html(h) => w.html(h, nl.pos, fontcolor),
            }
            if let Some(x) = &nl.xlabel {
                w.label(x, fontcolor);
            }
            link_close(&mut w, link);
            writeln!(w.out, "</g>").ok();
        }
        for &e in &edges_at[n] {
            edge(&mut w, g, lay, e);
        }
    }
    writeln!(w.out, "</g>\n</svg>").ok();
    w.out
}

fn edge(w: &mut W, g: &Graph, lay: &Layout, e: usize) {
    let ed = &g.edges[e];
    let a = &ed.attrs;
    let st = parse_style(a.get("style"));
    if st.invis {
        return;
    }
    let el = &lay.edges[e];
    let op = if g.directed { "->" } else { "--" };
    let mut name = format!("{}{}{}", g.nodes[ed.tail].name, op, g.nodes[ed.head].name);
    if let Some(k) = a.get("key") {
        name = format!("{name}[{k}]");
    }
    let t = escape_title(&name);
    let id = format!("edge{}", e + 1);
    writeln!(
        w.out,
        "<!-- {t} -->\n<g id=\"{id}\" class=\"edge\">\n<title>{t}</title>"
    )
    .ok();
    let link = link_open(w, a, &id, &name);
    let color = a.get("color").unwrap_or("black").to_string();
    let first_color = color.split(':').next().unwrap_or("black").to_string();
    let penwidth = attr_f64(a.get("penwidth")).unwrap_or(1.0);
    let extra = w.stroke_attrs(&st, penwidth);
    let colors: Vec<&str> = color.split(':').filter(|c| !c.is_empty()).collect();
    if el.points.len() >= 4 && colors.len() > 1 && !color.contains(';') {
        // A color list draws parallel strands, one per color.
        let k = colors.len() as f64;
        let gap = penwidth.max(1.0) + 1.0;
        for (i, c) in colors.iter().enumerate() {
            let off = (i as f64 - (k - 1.0) / 2.0) * gap;
            let pts = offset_curve(&el.points, off);
            let stroke = w.paint("stroke", c);
            w.path(&pts, " fill=\"none\"", &stroke, &extra);
        }
    } else if el.points.len() >= 4 {
        let stroke = w.paint("stroke", &first_color);
        w.path(&el.points, " fill=\"none\"", &stroke, &extra);
    }
    let size = attr_f64(a.get("arrowsize")).unwrap_or(1.0);
    let arrow_extra = {
        let mut s = st.clone();
        s.dashed = false;
        s.dotted = false;
        w.stroke_attrs(&s, penwidth)
    };
    if let Some(ar) = &el.head_arrow {
        let name = a
            .get("arrowhead")
            .filter(|s| !s.is_empty())
            .unwrap_or("normal")
            .to_string();
        arrow(w, ar, &name, size, &first_color, &arrow_extra);
    }
    if let Some(ar) = &el.tail_arrow {
        let name = a
            .get("arrowtail")
            .filter(|s| !s.is_empty())
            .unwrap_or("normal")
            .to_string();
        arrow(w, ar, &name, size, &first_color, &arrow_extra);
    }
    let fc = a.get("fontcolor");
    if let Some(l) = &el.label {
        w.label(l, fc);
    }
    let lfc = a.get("labelfontcolor").or(fc);
    if let Some(l) = &el.head_label {
        w.label(l, lfc);
    }
    if let Some(l) = &el.tail_label {
        w.label(l, lfc);
    }
    if let Some(l) = &el.xlabel {
        w.label(l, fc);
    }
    link_close(w, link);
    writeln!(w.out, "</g>").ok();
}
