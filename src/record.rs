//! Record labels (`shape=record` / `Mrecord`): `<port> text | { nested | fields }`.

use crate::label::{Subst, TextLabel};
use crate::text::Font;

#[derive(Clone, Debug)]
pub struct Field {
    pub port: Option<String>,
    pub label: Option<TextLabel>,
    /// Field text when the record label is HTML-like.
    pub html: Option<crate::html::HtmlLabel>,
    pub children: Vec<Field>,
    /// Children are laid out left-to-right when true, top-to-bottom otherwise.
    pub horizontal: bool,
    /// Size and position (top-left, relative to the node's top-left) after layout.
    pub w: f64,
    pub h: f64,
    pub x: f64,
    pub y: f64,
}

struct P<'a> {
    s: Vec<char>,
    i: usize,
    font: &'a Font,
    subst: &'a Subst<'a>,
    html: bool,
}

impl P<'_> {
    fn fields(&mut self, horizontal: bool) -> Result<Field, String> {
        let mut children = Vec::new();
        loop {
            children.push(self.field(horizontal)?);
            match self.s.get(self.i) {
                Some('|') => self.i += 1,
                _ => break,
            }
        }
        Ok(Field {
            port: None,
            label: None,
            html: None,
            children,
            horizontal,
            w: 0.0,
            h: 0.0,
            x: 0.0,
            y: 0.0,
        })
    }

    fn field(&mut self, horizontal: bool) -> Result<Field, String> {
        while self.s.get(self.i).is_some_and(|c| *c == ' ') {
            self.i += 1;
        }
        if self.s.get(self.i) == Some(&'{') {
            self.i += 1;
            let f = self.fields(!horizontal)?;
            if self.s.get(self.i) != Some(&'}') {
                return Err("missing '}' in record label".into());
            }
            self.i += 1;
            while self.s.get(self.i).is_some_and(|c| *c == ' ') {
                self.i += 1;
            }
            return Ok(f);
        }
        let mut port: Option<String> = None;
        let mut text = String::new();
        let mut in_port = false;
        while let Some(&c) = self.s.get(self.i) {
            if self.html && c == '<' {
                // Markup tags are part of the field text in HTML records.
                while let Some(&t) = self.s.get(self.i) {
                    text.push(t);
                    self.i += 1;
                    if t == '>' {
                        break;
                    }
                }
                continue;
            }
            match c {
                '\\' if matches!(
                    self.s.get(self.i + 1),
                    Some('{' | '}' | '|' | '<' | '>' | ' ')
                ) =>
                {
                    let n = self.s[self.i + 1];
                    if in_port {
                        port.get_or_insert_default().push(n);
                    } else {
                        text.push(n);
                    }
                    self.i += 2;
                    continue;
                }
                '\\' => {
                    let target = if in_port {
                        port.get_or_insert_default()
                    } else {
                        &mut text
                    };
                    target.push('\\');
                    if let Some(&n) = self.s.get(self.i + 1) {
                        target.push(n);
                    }
                    self.i += 2;
                    continue;
                }
                '<' if !in_port => {
                    in_port = true;
                    port = Some(String::new());
                }
                '>' if in_port => in_port = false,
                '{' | '}' | '|' => break,
                _ => {
                    if in_port {
                        port.get_or_insert_default().push(c);
                    } else {
                        text.push(c);
                    }
                }
            }
            self.i += 1;
        }
        // Leading/trailing unescaped spaces collapse; a field with no text shows as empty.
        let trimmed = text.trim();
        let shown = if trimmed.is_empty() && !text.is_empty() {
            " "
        } else {
            trimmed
        };
        let (label, html) = if self.html {
            let h = crate::html::parse_text(shown, self.font)?;
            (None, Some(h))
        } else {
            (
                Some(TextLabel::new(shown, self.font.clone(), self.subst)),
                None,
            )
        };
        Ok(Field {
            port: port.map(|p| p.trim().to_string()),
            label,
            html,
            children: Vec::new(),
            horizontal,
            w: 0.0,
            h: 0.0,
            x: 0.0,
            y: 0.0,
        })
    }
}

impl Field {
    /// Parses a record label. `horizontal` is true for rankdir TB/BT.
    pub fn parse(raw: &str, horizontal: bool, font: &Font, subst: &Subst) -> Result<Field, String> {
        Self::parse_with(raw, horizontal, font, subst, false)
    }

    /// Parses a record label; with `html`, field texts are HTML-like markup.
    pub fn parse_with(
        raw: &str,
        horizontal: bool,
        font: &Font,
        subst: &Subst,
        html: bool,
    ) -> Result<Field, String> {
        let mut p = P {
            s: raw.chars().collect(),
            i: 0,
            font,
            subst,
            html,
        };
        let f = p.fields(horizontal)?;
        if p.i < p.s.len() {
            return Err(format!("unexpected '{}' in record label", p.s[p.i]));
        }
        Ok(f)
    }

    /// Computes natural sizes bottom-up. `margin` is the (x, y) padding around text.
    pub fn size(&mut self, margin: (f64, f64)) {
        if let Some(h) = &self.html {
            let empty = h.width == 0.0;
            self.w = h.width + 2.0 * margin.0;
            self.h = if empty { 16.5 } else { h.height } + 2.0 * margin.1;
            return;
        }
        if let Some(l) = &self.label {
            let empty = l.is_empty() || (l.lines.len() == 1 && l.lines[0].text == " ");
            self.w = l.width + 2.0 * margin.0;
            self.h = if empty {
                l.font.line_height()
            } else {
                l.height
            } + 2.0 * margin.1;
            return;
        }
        let (mut w, mut h) = (0.0f64, 0.0f64);
        for c in &mut self.children {
            c.size(margin);
            if self.horizontal {
                w += c.w;
                h = h.max(c.h);
            } else {
                w = w.max(c.w);
                h += c.h;
            }
        }
        self.w = w;
        self.h = h;
    }

    /// Stretches the field to (w, h) at (x, y), distributing extra space evenly.
    pub fn place(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let (extra, n) = if self.horizontal {
            (w - self.w, self.children.len() as f64)
        } else {
            (h - self.h, self.children.len() as f64)
        };
        self.x = x;
        self.y = y;
        self.w = w;
        self.h = h;
        let mut pos = if self.horizontal { x } else { y };
        for c in &mut self.children {
            if self.horizontal {
                let cw = c.w + extra / n;
                c.place(pos, y, cw, h);
                pos += cw;
            } else {
                let ch = c.h + extra / n;
                c.place(x, pos, w, ch);
                pos += ch;
            }
        }
    }

    /// Finds the field with this port name.
    pub fn find_port(&self, port: &str) -> Option<&Field> {
        if self.port.as_deref() == Some(port) {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find_port(port))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_fields() {
        let f = Font::new("Times-Roman", 14.0);
        let mut r = Field::parse("<f0> left|{x|<p> y}|right", true, &f, &Subst::default()).unwrap();
        assert_eq!(r.children.len(), 3);
        assert!(!r.children[1].horizontal);
        r.size((8.0, 4.0));
        r.place(0.0, 0.0, r.w + 10.0, 60.0);
        let p = r.find_port("p").unwrap();
        assert_eq!(p.label.as_ref().unwrap().lines[0].text, "y");
        assert!((p.h - 30.0).abs() < 1e-9);
        assert_eq!(r.find_port("f0").unwrap().x, 0.0);
    }
}
