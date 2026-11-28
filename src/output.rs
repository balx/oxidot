//! Text output formats: `-Tplain` and `-Tjson` (positions in inches/points like dot).

use crate::graph::Graph;
use crate::layout::{Label, Layout};
use crate::svg::num;
use std::fmt::Write;

fn q(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    {
        s.to_string()
    } else {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn label_text(l: &Label) -> String {
    match l {
        Label::Text(t) => t
            .lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\\n"),
        _ => String::new(),
    }
}

/// Graphviz `plain` format: inches, y up.
pub fn plain(g: &Graph, lay: &Layout) -> String {
    let inch = |x: f64| num(x / 72.0);
    let y = |v: f64| num((lay.height - v) / 72.0);
    let mut out = format!("graph 1 {} {}\n", inch(lay.width), inch(lay.height));
    for (i, n) in g.nodes.iter().enumerate() {
        let nl = &lay.nodes[i];
        let a = &n.attrs;
        writeln!(
            out,
            "node {} {} {} {} {} {} {} {} {} {}",
            q(&n.name),
            inch(nl.pos.x),
            y(nl.pos.y),
            inch(nl.width),
            inch(nl.height),
            q(&label_text(&nl.label)),
            a.get("style").unwrap_or("solid"),
            a.get("shape").unwrap_or("ellipse"),
            a.get("color").unwrap_or("black"),
            a.get("fillcolor").unwrap_or("lightgrey"),
        )
        .ok();
    }
    for (i, e) in g.edges.iter().enumerate() {
        let el = &lay.edges[i];
        let mut pts = el.points.clone();
        if let Some(a) = el.head_arrow {
            if let Some(last) = pts.last_mut() {
                *last = a.tip;
            }
        }
        write!(
            out,
            "edge {} {} {}",
            q(&g.nodes[e.tail].name),
            q(&g.nodes[e.head].name),
            pts.len()
        )
        .ok();
        for p in &pts {
            write!(out, " {} {}", inch(p.x), y(p.y)).ok();
        }
        if let Some(l) = &el.label {
            write!(
                out,
                " {} {} {}",
                q(&label_text(&l.label)),
                inch(l.pos.x),
                y(l.pos.y)
            )
            .ok();
        }
        writeln!(
            out,
            " {} {}",
            e.attrs.get("style").unwrap_or("solid"),
            e.attrs.get("color").unwrap_or("black")
        )
        .ok();
    }
    out.push_str("stop\n");
    out
}

fn js(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => {
                write!(o, "\\u{:04x}", c as u32).ok();
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// JSON with positions in points, y down (origin top-left).
pub fn json(g: &Graph, lay: &Layout) -> String {
    let mut out = String::new();
    write!(out, "{{\n  \"name\": {},\n  \"directed\": {},\n  \"width\": {},\n  \"height\": {},\n  \"nodes\": [", js(&g.name), g.directed, num(lay.width), num(lay.height)).ok();
    for (i, n) in g.nodes.iter().enumerate() {
        let nl = &lay.nodes[i];
        write!(
            out,
            "{}\n    {{\"id\": {}, \"name\": {}, \"x\": {}, \"y\": {}, \"width\": {}, \"height\": {}}}",
            if i > 0 { "," } else { "" },
            i,
            js(&n.name),
            num(nl.pos.x),
            num(nl.pos.y),
            num(nl.width),
            num(nl.height)
        )
        .ok();
    }
    out.push_str("\n  ],\n  \"edges\": [");
    for (i, e) in g.edges.iter().enumerate() {
        let el = &lay.edges[i];
        let pts: Vec<String> = el
            .points
            .iter()
            .map(|p| format!("[{}, {}]", num(p.x), num(p.y)))
            .collect();
        write!(
            out,
            "{}\n    {{\"id\": {}, \"tail\": {}, \"head\": {}, \"points\": [{}]",
            if i > 0 { "," } else { "" },
            i,
            e.tail,
            e.head,
            pts.join(", ")
        )
        .ok();
        if let Some(a) = el.head_arrow {
            write!(
                out,
                ", \"head_arrow\": [[{}, {}], [{}, {}]]",
                num(a.base.x),
                num(a.base.y),
                num(a.tip.x),
                num(a.tip.y)
            )
            .ok();
        }
        if let Some(a) = el.tail_arrow {
            write!(
                out,
                ", \"tail_arrow\": [[{}, {}], [{}, {}]]",
                num(a.base.x),
                num(a.base.y),
                num(a.tip.x),
                num(a.tip.y)
            )
            .ok();
        }
        if let Some(l) = &el.label {
            write!(
                out,
                ", \"label\": {{\"x\": {}, \"y\": {}, \"width\": {}, \"height\": {}}}",
                num(l.pos.x),
                num(l.pos.y),
                num(l.width),
                num(l.height)
            )
            .ok();
        }
        out.push('}');
    }
    out.push_str("\n  ],\n  \"clusters\": [");
    for (i, c) in lay.clusters.iter().enumerate() {
        write!(
            out,
            "{}\n    {{\"name\": {}, \"x\": {}, \"y\": {}, \"width\": {}, \"height\": {}}}",
            if i > 0 { "," } else { "" },
            js(&g.subgraphs[c.subgraph].name),
            num(c.rect.x),
            num(c.rect.y),
            num(c.rect.width),
            num(c.rect.height)
        )
        .ok();
    }
    out.push_str("\n  ]\n}\n");
    out
}
