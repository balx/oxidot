//! HTML-like labels (https://graphviz.org/doc/info/shapes.html#html): text with
//! `<b> <i> <u> <s> <o> <sub> <sup> <font> <br/>`, and `<table>` layouts with
//! rows, cells, spans, borders, padding, colors and ports.

use crate::label::Just;
use crate::layout::Point;
use crate::text::Font;

/// A drawing primitive produced when rendering an HTML label.
pub enum Draw {
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        fill: Option<String>,
        stroke: Option<String>,
        penwidth: f64,
        rounded: bool,
    },
    Text {
        text: String,
        anchor: &'static str,
        pos: Point,
        font: Font,
        color: Option<String>,
        deco: Option<&'static str>,
    },
    Line {
        a: Point,
        b: Point,
        color: String,
    },
}

// ---------------------------------------------------------------------------
// Markup tree

#[derive(Debug, Clone)]
enum Dom {
    Text(String),
    Elem {
        tag: String,
        attrs: Vec<(String, String)>,
        children: Vec<Dom>,
    },
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            "laquo" => Some('«'),
            "raquo" => Some('»'),
            "copy" => Some('©'),
            "reg" => Some('®'),
            "deg" => Some('°'),
            "middot" => Some('·'),
            "bull" => Some('•'),
            "hellip" => Some('…'),
            "ndash" => Some('–'),
            "mdash" => Some('-'),
            "larr" => Some('←'),
            "rarr" => Some('→'),
            "uarr" => Some('↑'),
            "darr" => Some('↓'),
            "harr" => Some('↔'),
            "times" => Some('×'),
            "alpha" => Some('α'),
            "beta" => Some('β'),
            "gamma" => Some('γ'),
            "delta" => Some('δ'),
            "lambda" => Some('λ'),
            "mu" => Some('μ'),
            "pi" => Some('π'),
            "sigma" => Some('σ'),
            _ => {
                let num = name.strip_prefix('#');
                num.and_then(|n| {
                    if let Some(h) = n.strip_prefix(['x', 'X']) {
                        u32::from_str_radix(h, 16).ok()
                    } else {
                        n.parse::<u32>().ok()
                    }
                })
                .and_then(char::from_u32)
            }
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn parse_dom(src: &str) -> Result<Vec<Dom>, String> {
    // Stack of open elements: (tag, attrs, children).
    type Open = (String, Vec<(String, String)>, Vec<Dom>);
    let mut stack: Vec<Open> = vec![(String::new(), vec![], vec![])];
    let mut i = 0;
    let b = src.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            let end = src[i..].find('>').ok_or("unterminated tag")? + i;
            let inner = src[i + 1..end].trim();
            i = end + 1;
            if inner.starts_with("!--") {
                continue;
            }
            if let Some(close) = inner.strip_prefix('/') {
                let tag = close.trim().to_ascii_lowercase();
                let (t, attrs, children) = stack.pop().ok_or("unbalanced tags")?;
                if t != tag || stack.is_empty() {
                    return Err(format!("mismatched </{tag}>"));
                }
                stack.last_mut().expect("parent").2.push(Dom::Elem {
                    tag: t,
                    attrs,
                    children,
                });
                continue;
            }
            let self_close = inner.ends_with('/');
            let inner = inner.trim_end_matches('/').trim();
            let (tag, mut rest) = match inner.find(|c: char| c.is_whitespace()) {
                Some(p) => (&inner[..p], &inner[p..]),
                None => (inner, ""),
            };
            let tag = tag.to_ascii_lowercase();
            let mut attrs = Vec::new();
            loop {
                rest = rest.trim_start();
                if rest.is_empty() {
                    break;
                }
                let eq = rest
                    .find('=')
                    .ok_or_else(|| format!("bad attribute in <{tag}>"))?;
                let name = rest[..eq].trim().to_ascii_lowercase();
                rest = rest[eq + 1..].trim_start();
                let q = rest.chars().next().unwrap_or('"');
                let value;
                if q == '"' || q == '\'' {
                    let close = rest[1..].find(q).ok_or("unterminated attribute value")? + 1;
                    value = &rest[1..close];
                    rest = &rest[close + 1..];
                } else {
                    let close = rest.find(char::is_whitespace).unwrap_or(rest.len());
                    value = &rest[..close];
                    rest = &rest[close..];
                }
                attrs.push((name, decode_entities(value)));
            }
            let void = matches!(tag.as_str(), "br" | "hr" | "vr" | "img");
            if self_close || void {
                stack.last_mut().expect("parent").2.push(Dom::Elem {
                    tag,
                    attrs,
                    children: vec![],
                });
            } else {
                stack.push((tag, attrs, vec![]));
            }
        } else {
            let end = src[i..].find('<').map_or(src.len(), |p| p + i);
            let text = decode_entities(&src[i..end]);
            stack.last_mut().expect("parent").2.push(Dom::Text(text));
            i = end;
        }
    }
    if stack.len() != 1 {
        return Err(format!(
            "unclosed <{}>",
            stack.last().map(|s| s.0.as_str()).unwrap_or("")
        ));
    }
    Ok(stack.pop().expect("root").2)
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn num_attr(attrs: &[(String, String)], name: &str) -> Option<f64> {
    attr(attrs, name).and_then(|v| v.trim().parse::<f64>().ok())
}

// ---------------------------------------------------------------------------
// Layout model

#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    pub font: Font,
    pub color: Option<String>,
    pub deco: Option<&'static str>,
    pub width: f64,
    /// Vertical shift for sub/superscripts (positive is down).
    pub shift: f64,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub runs: Vec<Run>,
    pub just: Option<Just>,
    pub width: f64,
    pub height: f64,
    pub ascent: f64,
}

#[derive(Clone, Debug)]
pub struct TextBlock {
    pub lines: Vec<Line>,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub row: usize,
    pub col: usize,
    pub rowspan: usize,
    pub colspan: usize,
    pub content: Item,
    pub attrs: Vec<(String, String)>,
    pub border: f64,
    pub padding: f64,
    /// Placement relative to the label's top-left.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub attrs: Vec<(String, String)>,
    pub cells: Vec<Cell>,
    pub rows: usize,
    pub cols: usize,
    pub border: f64,
    pub spacing: f64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Horizontal/vertical rules between rows/columns (`<hr/>`, `<vr/>`).
    pub hrules: Vec<usize>,
    pub vrules: Vec<(usize, usize)>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Text(TextBlock),
    Table(Box<Table>),
}

#[derive(Clone, Debug)]
pub struct HtmlLabel {
    pub width: f64,
    pub height: f64,
    pub item: Item,
}

#[derive(Clone)]
struct Style {
    font: Font,
    color: Option<String>,
    deco: Option<&'static str>,
    shift: f64,
}

fn collect_runs(nodes: &[Dom], st: &Style, lines: &mut Vec<Line>) {
    for n in nodes {
        match n {
            Dom::Text(t) => {
                // Collapse whitespace like HTML.
                let mut s = String::new();
                let mut space = false;
                for c in t.chars() {
                    if c.is_whitespace() {
                        space = true;
                    } else {
                        if space {
                            s.push(' ');
                        }
                        space = false;
                        s.push(c);
                    }
                }
                if space {
                    s.push(' ');
                }
                if s.is_empty() {
                    continue;
                }
                let line = lines.last_mut().expect("line");
                let width = st.font.width(&s);
                line.runs.push(Run {
                    text: s,
                    font: st.font.clone(),
                    color: st.color.clone(),
                    deco: st.deco,
                    width,
                    shift: st.shift,
                });
            }
            Dom::Elem {
                tag,
                attrs,
                children,
            } => {
                let mut s2 = st.clone();
                match tag.as_str() {
                    "br" => {
                        let just = match attr(attrs, "align").map(|a| a.to_ascii_lowercase()) {
                            Some(a) if a == "left" => Some(Just::Left),
                            Some(a) if a == "right" => Some(Just::Right),
                            Some(a) if a == "center" => Some(Just::Center),
                            _ => None,
                        };
                        lines.last_mut().expect("line").just = just;
                        lines.push(empty_line(&st.font));
                        continue;
                    }
                    "b" => s2.font = st.font.with_style(true, false),
                    "i" => s2.font = st.font.with_style(false, true),
                    "u" => s2.deco = Some("underline"),
                    "o" => s2.deco = Some("overline"),
                    "s" => s2.deco = Some("line-through"),
                    "sub" => {
                        s2.font.size = st.font.size * 0.7;
                        s2.shift = st.shift + st.font.size * 0.3;
                    }
                    "sup" => {
                        s2.font.size = st.font.size * 0.7;
                        s2.shift = st.shift - st.font.size * 0.4;
                    }
                    "font" => {
                        if let Some(face) = attr(attrs, "face") {
                            let f = Font::new(face, st.font.size);
                            s2.font = f.with_style(st.font.bold, st.font.italic);
                        }
                        if let Some(sz) = num_attr(attrs, "point-size") {
                            s2.font.size = sz;
                        }
                        if let Some(c) = attr(attrs, "color") {
                            s2.color = Some(c.to_string());
                        }
                    }
                    _ => {}
                }
                collect_runs(children, &s2, lines);
            }
        }
    }
}

fn empty_line(font: &Font) -> Line {
    Line {
        runs: Vec::new(),
        just: None,
        width: 0.0,
        height: font.line_height(),
        ascent: font.ascent(),
    }
}

fn text_block(nodes: &[Dom], st: &Style) -> TextBlock {
    let mut lines = vec![empty_line(&st.font)];
    collect_runs(nodes, st, &mut lines);
    // A trailing <br/> ends the last line without starting a visible one.
    if lines.len() > 1 && lines.last().is_some_and(|l| l.runs.is_empty()) {
        lines.pop();
    }
    for l in &mut lines {
        // Trim spaces at line ends.
        if let Some(r) = l.runs.first_mut() {
            let t = r.text.trim_start().to_string();
            if t.len() != r.text.len() {
                r.width = r.font.width(&t);
                r.text = t;
            }
        }
        if let Some(r) = l.runs.last_mut() {
            let t = r.text.trim_end().to_string();
            if t.len() != r.text.len() {
                r.width = r.font.width(&t);
                r.text = t;
            }
        }
        l.runs.retain(|r| !r.text.is_empty());
        l.width = l.runs.iter().map(|r| r.width).sum();
        if !l.runs.is_empty() {
            l.height = l
                .runs
                .iter()
                .map(|r| r.font.line_height())
                .fold(0.0, f64::max);
            l.ascent = l.runs.iter().map(|r| r.font.ascent()).fold(0.0, f64::max);
        }
    }
    let width = lines.iter().map(|l| l.width).fold(0.0, f64::max);
    let height = lines.iter().map(|l| l.height).sum();
    TextBlock {
        lines,
        width,
        height,
    }
}

/// Finds the table element if the content is a single table (possibly wrapped in
/// font/b/i/u tags, whose style then applies to the table's text).
fn find_table<'a>(nodes: &'a [Dom], st: &Style) -> Option<(&'a Dom, Style)> {
    let significant: Vec<&Dom> = nodes
        .iter()
        .filter(|n| !matches!(n, Dom::Text(t) if t.trim().is_empty()))
        .collect();
    if significant.len() != 1 {
        return None;
    }
    match significant[0] {
        d @ Dom::Elem { tag, .. } if tag == "table" => Some((d, st.clone())),
        Dom::Elem {
            tag,
            attrs,
            children,
        } if matches!(tag.as_str(), "font" | "b" | "i" | "u" | "o" | "s") => {
            let mut s2 = st.clone();
            match tag.as_str() {
                "b" => s2.font = st.font.with_style(true, false),
                "i" => s2.font = st.font.with_style(false, true),
                "u" => s2.deco = Some("underline"),
                "font" => {
                    if let Some(face) = attr(attrs, "face") {
                        s2.font =
                            Font::new(face, st.font.size).with_style(st.font.bold, st.font.italic);
                    }
                    if let Some(sz) = num_attr(attrs, "point-size") {
                        s2.font.size = sz;
                    }
                    if let Some(c) = attr(attrs, "color") {
                        s2.color = Some(c.to_string());
                    }
                }
                _ => {}
            }
            find_table(children, &s2)
        }
        _ => None,
    }
}

fn build_item(nodes: &[Dom], st: &Style) -> Result<Item, String> {
    if let Some((
        Dom::Elem {
            attrs, children, ..
        },
        st2,
    )) = find_table(nodes, st)
    {
        return Ok(Item::Table(Box::new(build_table(attrs, children, &st2)?)));
    }
    Ok(Item::Text(text_block(nodes, st)))
}

fn build_table(attrs: &[(String, String)], children: &[Dom], st: &Style) -> Result<Table, String> {
    let border = num_attr(attrs, "border").unwrap_or(1.0);
    let cellborder = num_attr(attrs, "cellborder").unwrap_or(border);
    let spacing = num_attr(attrs, "cellspacing").unwrap_or(2.0);
    let padding = num_attr(attrs, "cellpadding").unwrap_or(2.0);
    let mut cells = Vec::new();
    let mut occupied: std::collections::HashSet<(usize, usize)> = Default::default();
    let mut row = 0;
    let mut hrules = Vec::new();
    let mut vrules = Vec::new();
    let mut cols = 0;
    for tr in children {
        let Dom::Elem {
            tag, children: tds, ..
        } = tr
        else {
            continue;
        };
        if tag == "hr" {
            hrules.push(row);
            continue;
        }
        if tag != "tr" {
            continue;
        }
        let mut col = 0;
        for td in tds {
            let Dom::Elem {
                tag,
                attrs: ta,
                children: content,
            } = td
            else {
                continue;
            };
            if tag == "vr" {
                vrules.push((row, col));
                continue;
            }
            if tag != "td" {
                continue;
            }
            while occupied.contains(&(row, col)) {
                col += 1;
            }
            let rowspan = num_attr(ta, "rowspan").unwrap_or(1.0).max(1.0) as usize;
            let colspan = num_attr(ta, "colspan").unwrap_or(1.0).max(1.0) as usize;
            for r in row..row + rowspan {
                for c in col..col + colspan {
                    occupied.insert((r, c));
                }
            }
            let item = build_item(content, st)?;
            cells.push(Cell {
                row,
                col,
                rowspan,
                colspan,
                content: item,
                attrs: ta.clone(),
                border: num_attr(ta, "border").unwrap_or(cellborder),
                padding: num_attr(ta, "cellpadding").unwrap_or(padding),
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            });
            col += colspan;
            cols = cols.max(col);
        }
        row += 1;
    }
    let rows = cells
        .iter()
        .map(|c| c.row + c.rowspan)
        .max()
        .unwrap_or(0)
        .max(row);
    let mut t = Table {
        attrs: attrs.to_vec(),
        cells,
        rows,
        cols,
        border,
        spacing,
        x: 0.0,
        y: 0.0,
        w: 0.0,
        h: 0.0,
        hrules,
        vrules,
    };
    size_table(&mut t);
    Ok(t)
}

fn item_size(item: &Item) -> (f64, f64) {
    match item {
        Item::Text(t) => (t.width, t.height),
        Item::Table(t) => (t.w, t.h),
    }
}

/// Computes column widths and row heights, then the table size.
fn size_table(t: &mut Table) {
    let mut colw = vec![0.0f64; t.cols];
    let mut rowh = vec![0.0f64; t.rows];
    let natural: Vec<(f64, f64)> = t
        .cells
        .iter()
        .map(|c| {
            let (w, h) = item_size(&c.content);
            let pad = 2.0 * (c.padding + c.border);
            let mut w = w + pad;
            let mut h = h + pad;
            let fixed = attr(&c.attrs, "fixedsize").is_some_and(|v| v.eq_ignore_ascii_case("true"));
            if let Some(mw) = num_attr(&c.attrs, "width") {
                w = if fixed { mw } else { w.max(mw) };
            }
            if let Some(mh) = num_attr(&c.attrs, "height") {
                h = if fixed { mh } else { h.max(mh) };
            }
            (w, h)
        })
        .collect();
    // Single-span cells first, then spread spanning cells' excess evenly.
    for (c, &(w, h)) in t.cells.iter().zip(&natural) {
        if c.colspan == 1 {
            colw[c.col] = colw[c.col].max(w);
        }
        if c.rowspan == 1 {
            rowh[c.row] = rowh[c.row].max(h);
        }
    }
    for (c, &(w, h)) in t.cells.iter().zip(&natural) {
        if c.colspan > 1 {
            let span: f64 = colw[c.col..c.col + c.colspan].iter().sum::<f64>()
                + t.spacing * (c.colspan - 1) as f64;
            if w > span {
                let add = (w - span) / c.colspan as f64;
                for x in &mut colw[c.col..c.col + c.colspan] {
                    *x += add;
                }
            }
        }
        if c.rowspan > 1 {
            let span: f64 = rowh[c.row..c.row + c.rowspan].iter().sum::<f64>()
                + t.spacing * (c.rowspan - 1) as f64;
            if h > span {
                let add = (h - span) / c.rowspan as f64;
                for x in &mut rowh[c.row..c.row + c.rowspan] {
                    *x += add;
                }
            }
        }
    }
    let mut w = colw.iter().sum::<f64>() + t.spacing * (t.cols + 1) as f64 + 2.0 * t.border;
    let mut h = rowh.iter().sum::<f64>() + t.spacing * (t.rows + 1) as f64 + 2.0 * t.border;
    // Minimum table size from width/height attributes: grow columns/rows evenly.
    if let Some(mw) = num_attr(&t.attrs, "width")
        && mw > w
        && t.cols > 0
    {
        let add = (mw - w) / t.cols as f64;
        colw.iter_mut().for_each(|x| *x += add);
        w = mw;
    }
    if let Some(mh) = num_attr(&t.attrs, "height")
        && mh > h
        && t.rows > 0
    {
        let add = (mh - h) / t.rows as f64;
        rowh.iter_mut().for_each(|x| *x += add);
        h = mh;
    }
    t.w = w;
    t.h = h;
    // Cell offsets relative to the table's top-left.
    let mut colx = vec![0.0; t.cols + 1];
    colx[0] = t.border + t.spacing;
    for i in 0..t.cols {
        colx[i + 1] = colx[i] + colw[i] + t.spacing;
    }
    let mut rowy = vec![0.0; t.rows + 1];
    rowy[0] = t.border + t.spacing;
    for i in 0..t.rows {
        rowy[i + 1] = rowy[i] + rowh[i] + t.spacing;
    }
    for c in &mut t.cells {
        c.x = colx[c.col];
        c.y = rowy[c.row];
        c.w = colx[c.col + c.colspan] - colx[c.col] - t.spacing;
        c.h = rowy[c.row + c.rowspan] - rowy[c.row] - t.spacing;
    }
}

/// Moves a table (and nested tables) so that its top-left is at (x, y).
fn place_table(t: &mut Table, x: f64, y: f64) {
    t.x = x;
    t.y = y;
    for c in &mut t.cells {
        c.x += x;
        c.y += y;
        if let Item::Table(inner) = &mut c.content {
            let (iw, ih) = (inner.w, inner.h);
            let inset = c.border + c.padding;
            let avail_w = c.w - 2.0 * inset;
            let avail_h = c.h - 2.0 * inset;
            let ax = match attr(&c.attrs, "align").map(|a| a.to_ascii_lowercase()) {
                Some(a) if a == "left" => 0.0,
                Some(a) if a == "right" => avail_w - iw,
                _ => (avail_w - iw) / 2.0,
            };
            let ay = match attr(&c.attrs, "valign").map(|a| a.to_ascii_lowercase()) {
                Some(a) if a == "top" => 0.0,
                Some(a) if a == "bottom" => avail_h - ih,
                _ => (avail_h - ih) / 2.0,
            };
            place_table(inner, c.x + inset + ax, c.y + inset + ay);
        }
    }
}

/// Parses an HTML-like label (the markup between the outer `<` `>`).
pub fn parse(markup: &str, font: &Font) -> Result<HtmlLabel, String> {
    let dom = parse_dom(markup)?;
    let st = Style {
        font: font.clone(),
        color: None,
        deco: None,
        shift: 0.0,
    };
    let mut item = build_item(&dom, &st)?;
    let (width, height) = item_size(&item);
    if let Item::Table(t) = &mut item {
        place_table(t, 0.0, 0.0);
    }
    Ok(HtmlLabel {
        width,
        height,
        item,
    })
}

impl HtmlLabel {
    /// Port cell rectangle (x, y, w, h) relative to the label center.
    pub fn find_port(&self, port: &str) -> Option<(f64, f64, f64, f64)> {
        fn find(t: &Table, port: &str) -> Option<(f64, f64, f64, f64)> {
            if attr(&t.attrs, "port") == Some(port) {
                return Some((t.x, t.y, t.w, t.h));
            }
            for c in &t.cells {
                if attr(&c.attrs, "port") == Some(port) {
                    return Some((c.x, c.y, c.w, c.h));
                }
                if let Item::Table(inner) = &c.content
                    && let Some(r) = find(inner, port)
                {
                    return Some(r);
                }
            }
            None
        }
        let Item::Table(t) = &self.item else {
            return None;
        };
        find(t, port).map(|(x, y, w, h)| (x - self.width / 2.0, y - self.height / 2.0, w, h))
    }
}

// ---------------------------------------------------------------------------
// Rendering

#[allow(clippy::too_many_arguments)]
fn draw_text(
    t: &TextBlock,
    x0: f64,
    y0: f64,
    w: f64,
    h: f64,
    cell_align: Option<&str>,
    balign: Option<&str>,
    color: Option<&str>,
    out: &mut dyn FnMut(Draw),
) {
    // The block is placed inside (x0, y0, w, h); lines align within the block or cell.
    let block_x = match cell_align {
        Some("left") => x0,
        Some("right") => x0 + w - t.width,
        _ => x0 + (w - t.width) / 2.0,
    };
    let mut y = y0 + (h - t.height) / 2.0;
    let default_just = match balign {
        Some("left") => Just::Left,
        Some("right") => Just::Right,
        _ => Just::Center,
    };
    for line in &t.lines {
        let just = line.just.unwrap_or(default_just);
        let mut x = match just {
            Just::Left => block_x,
            Just::Right => block_x + t.width - line.width,
            Just::Center => block_x + (t.width - line.width) / 2.0,
        };
        let base = y + line.ascent;
        for r in &line.runs {
            out(Draw::Text {
                text: r.text.clone(),
                anchor: "start",
                pos: Point::new(x, base + r.shift),
                font: r.font.clone(),
                color: r.color.clone().or(color.map(|c| c.to_string())),
                deco: r.deco,
            });
            x += r.width;
        }
        y += line.height;
    }
}

fn lower(attrs: &[(String, String)], k: &str) -> Option<String> {
    attr(attrs, k).map(|v| v.to_ascii_lowercase())
}

fn draw_table(t: &Table, dx: f64, dy: f64, color: Option<&str>, out: &mut dyn FnMut(Draw)) {
    let tcolor = attr(&t.attrs, "color")
        .map(|s| s.to_string())
        .or(color.map(|c| c.to_string()));
    let rounded = lower(&t.attrs, "style").is_some_and(|s| s.contains("rounded"));
    if let Some(bg) = attr(&t.attrs, "bgcolor") {
        out(Draw::Rect {
            x: t.x + dx,
            y: t.y + dy,
            w: t.w,
            h: t.h,
            fill: Some(bg.to_string()),
            stroke: None,
            penwidth: 1.0,
            rounded,
        });
    }
    if t.border > 0.0 {
        let b = t.border;
        out(Draw::Rect {
            x: t.x + dx + b / 2.0 - 0.5,
            y: t.y + dy + b / 2.0 - 0.5,
            w: t.w - b + 1.0,
            h: t.h - b + 1.0,
            fill: None,
            stroke: Some(tcolor.clone().unwrap_or_else(|| "black".into())),
            penwidth: b,
            rounded,
        });
    }
    for c in &t.cells {
        let (x, y) = (c.x + dx, c.y + dy);
        let ccolor = attr(&c.attrs, "color")
            .map(|s| s.to_string())
            .or(tcolor.clone());
        if let Some(bg) = attr(&c.attrs, "bgcolor") {
            out(Draw::Rect {
                x,
                y,
                w: c.w,
                h: c.h,
                fill: Some(bg.to_string()),
                stroke: None,
                penwidth: 1.0,
                rounded: false,
            });
        }
        if c.border > 0.0 {
            let sides = lower(&c.attrs, "sides");
            let stroke = ccolor.clone().unwrap_or_else(|| "black".into());
            match sides {
                Some(s) if s.len() < 4 => {
                    let b = c.border / 2.0 - 0.5;
                    let (l, r, tp, bt) = (x + b, x + c.w - b, y + b, y + c.h - b);
                    for side in s.chars() {
                        let (a, bb) = match side {
                            'l' => (Point::new(l, tp), Point::new(l, bt)),
                            'r' => (Point::new(r, tp), Point::new(r, bt)),
                            't' => (Point::new(l, tp), Point::new(r, tp)),
                            'b' => (Point::new(l, bt), Point::new(r, bt)),
                            _ => continue,
                        };
                        out(Draw::Line {
                            a,
                            b: bb,
                            color: stroke.clone(),
                        });
                    }
                }
                _ => {
                    let b = c.border;
                    out(Draw::Rect {
                        x: x + b / 2.0 - 0.5,
                        y: y + b / 2.0 - 0.5,
                        w: c.w - b + 1.0,
                        h: c.h - b + 1.0,
                        fill: None,
                        stroke: Some(stroke),
                        penwidth: b,
                        rounded: false,
                    });
                }
            }
        }
        let inset = c.border + c.padding;
        match &c.content {
            Item::Text(tb) => {
                let font_color = color;
                draw_text(
                    tb,
                    x + inset,
                    y + inset,
                    c.w - 2.0 * inset,
                    c.h - 2.0 * inset,
                    lower(&c.attrs, "align").as_deref(),
                    lower(&c.attrs, "balign").as_deref(),
                    font_color,
                    out,
                );
            }
            Item::Table(inner) => draw_table(inner, dx, dy, color, out),
        }
    }
    // Rules between rows/columns.
    let rule_color = tcolor.unwrap_or_else(|| "black".into());
    for &r in &t.hrules {
        if let Some(c) = t.cells.iter().find(|c| c.row == r) {
            let y = c.y + dy - t.spacing / 2.0;
            out(Draw::Line {
                a: Point::new(t.x + dx + t.border, y),
                b: Point::new(t.x + dx + t.w - t.border, y),
                color: rule_color.clone(),
            });
        }
    }
    for &(r, col) in &t.vrules {
        if let Some(c) = t.cells.iter().find(|c| c.row == r && c.col == col) {
            let x = c.x + dx - t.spacing / 2.0;
            out(Draw::Line {
                a: Point::new(x, c.y + dy),
                b: Point::new(x, c.y + dy + c.h),
                color: rule_color.clone(),
            });
        }
    }
}

/// Emits the drawing primitives for a label centered at `center`.
pub fn render(h: &HtmlLabel, center: Point, color: Option<&str>, out: &mut dyn FnMut(Draw)) {
    let (dx, dy) = (center.x - h.width / 2.0, center.y - h.height / 2.0);
    match &h.item {
        Item::Text(t) => draw_text(t, dx, dy, h.width, h.height, None, None, color, out),
        Item::Table(t) => draw_table(t, dx, dy, color, out),
    }
}

/// Lays out inline HTML text only (used for record fields with HTML labels).
pub fn parse_text(markup: &str, font: &Font) -> Result<HtmlLabel, String> {
    parse(markup, font)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_sizes_match_dot() {
        let f = Font::new("Times-Roman", 14.0);
        // dot: one cell "x" with default border/spacing/padding is 18.75 x 28.5.
        let h = parse("<table><tr><td port=\"p\">x</td></tr></table>", &f).unwrap();
        assert!((h.height - 28.5).abs() < 0.01, "{}", h.height);
        let (x, y, w, hh) = h.find_port("p").unwrap();
        assert!((y + h.height / 2.0 - 3.0).abs() < 1e-9);
        assert!((hh - 22.5).abs() < 0.01 && w > 0.0 && x < 0.0);
    }

    #[test]
    fn text_runs_and_breaks() {
        let f = Font::new("Times-Roman", 14.0);
        let h = parse("a <b>b</b><br align=\"left\"/>c &amp; d", &f).unwrap();
        let Item::Text(t) = &h.item else { panic!() };
        assert_eq!(t.lines.len(), 2);
        assert_eq!(t.lines[0].just, Some(Just::Left));
        assert!(t.lines[0].runs[1].font.bold);
        assert_eq!(t.lines[1].runs[0].text, "c & d");
    }

    #[test]
    fn spans_and_errors() {
        let f = Font::new("Times-Roman", 14.0);
        let h = parse(
            "<table><tr><td rowspan=\"2\">a</td><td>b</td></tr><tr><td>c</td></tr></table>",
            &f,
        )
        .unwrap();
        let Item::Table(t) = &h.item else { panic!() };
        assert_eq!((t.rows, t.cols), (2, 2));
        assert_eq!(t.cells[2].col, 1);
        assert!(parse("<table><tr><td>a</tr></table>", &f).is_err());
    }
}
