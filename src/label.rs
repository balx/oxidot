//! Plain text labels: escape sequences (`\N`, `\n`, `\l`, `\r`, ...) and measurement.

use crate::text::Font;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Just {
    Center,
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub struct TextLine {
    pub text: String,
    pub just: Just,
    pub width: f64,
}

#[derive(Clone, Debug)]
pub struct TextLabel {
    pub lines: Vec<TextLine>,
    pub font: Font,
    pub width: f64,
    pub height: f64,
}

/// Values substituted for `\N`, `\G`, `\E`, `\T`, `\H` in labels.
#[derive(Default, Clone, Copy)]
pub struct Subst<'a> {
    pub node: &'a str,
    pub graph: &'a str,
    pub edge: &'a str,
    pub tail: &'a str,
    pub head: &'a str,
}

impl TextLabel {
    /// Splits an escString into justified lines and measures it.
    pub fn new(raw: &str, font: Font, subst: &Subst) -> TextLabel {
        let mut lines = Vec::new();
        let mut cur = String::new();
        let mut chars = raw.chars().peekable();
        let push = |cur: &mut String, just: Just, lines: &mut Vec<TextLine>| {
            let text = std::mem::take(cur);
            let width = font.width(&text);
            lines.push(TextLine { text, just, width });
        };
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => push(&mut cur, Just::Center, &mut lines),
                    Some('l') => push(&mut cur, Just::Left, &mut lines),
                    Some('r') => push(&mut cur, Just::Right, &mut lines),
                    Some('N') => cur.push_str(subst.node),
                    Some('G') => cur.push_str(subst.graph),
                    Some('E') => cur.push_str(subst.edge),
                    Some('T') => cur.push_str(subst.tail),
                    Some('H') => cur.push_str(subst.head),
                    Some('L') => {}
                    Some(o) => cur.push(o),
                    None => cur.push('\\'),
                },
                '\n' => push(&mut cur, Just::Center, &mut lines),
                '\r' => {}
                _ => cur.push(c),
            }
        }
        if !cur.is_empty() || lines.is_empty() {
            push(&mut cur, Just::Center, &mut lines);
        }
        let width = lines.iter().map(|l| l.width).fold(0.0, f64::max);
        let height = lines.len() as f64 * font.line_height();
        let empty = lines.len() == 1 && lines[0].text.is_empty();
        TextLabel {
            lines,
            font,
            width,
            height: if empty { 0.0 } else { height },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|l| l.text.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_justification() {
        let f = Font::new("Times-Roman", 14.0);
        let s = Subst {
            node: "A",
            ..Default::default()
        };
        let l = TextLabel::new("x \\N\\ly\\rz", f, &s);
        let got: Vec<_> = l.lines.iter().map(|l| (l.text.as_str(), l.just)).collect();
        assert_eq!(
            got,
            vec![("x A", Just::Left), ("y", Just::Right), ("z", Just::Center)]
        );
        assert!((l.height - 49.5).abs() < 1e-9);
    }
}
