//! Text measurement without a font library: embedded advance-width tables for the
//! three standard families (Times, Helvetica, Courier), selected from the font name.

use crate::font_metrics as fm;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Serif,
    Sans,
    Mono,
}

/// A resolved font: what to measure with and what to write into SVG.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
    pub size: f64,
    /// The SVG `font-family` value.
    pub svg_family: String,
    /// The SVG `font-weight` / `font-style` values, if any.
    pub svg_weight: Option<&'static str>,
    pub svg_style: Option<&'static str>,
}

/// PostScript base names dot knows, with the generic family it maps them to in SVG.
const PS_FAMILIES: &[(&str, &str, Family)] = &[
    ("AvantGarde", "URW Gothic,sans-Serif", Family::Sans),
    ("Bookman", "URW Bookman L,serif", Family::Serif),
    ("Courier", "Courier,monospace", Family::Mono),
    ("Helvetica", "Helvetica,sans-Serif", Family::Sans),
    (
        "NewCenturySchlbk",
        "Century Schoolbook L,serif",
        Family::Serif,
    ),
    ("Palatino", "Palatino Linotype,serif", Family::Serif),
    ("Symbol", "Symbol,fantasy", Family::Serif),
    ("Times", "Times,serif", Family::Serif),
    ("ZapfChancery", "URW Chancery L,serif", Family::Serif),
    ("ZapfDingbats", "Dingbats,fantasy", Family::Serif),
];

impl Font {
    pub fn new(name: &str, size: f64) -> Font {
        // PostScript names: "Times-Roman", "Helvetica-BoldOblique", ...
        let (base, suffix) = name.split_once('-').unwrap_or((name, ""));
        const SUFFIXES: [&str; 14] = [
            "",
            "Roman",
            "Bold",
            "Italic",
            "Oblique",
            "BoldItalic",
            "BoldOblique",
            "Light",
            "LightItalic",
            "Demi",
            "DemiItalic",
            "Book",
            "BookOblique",
            "Medium",
        ];
        if let Some((_, svg, family)) = PS_FAMILIES.iter().find(|(b, _, _)| *b == base)
            && SUFFIXES.contains(&suffix)
        {
            let bold = suffix.contains("Bold");
            let style = if suffix.contains("Italic") {
                Some("italic")
            } else if suffix.contains("Oblique") {
                Some("oblique")
            } else {
                None
            };
            return Font {
                family: *family,
                bold,
                italic: style.is_some(),
                size,
                svg_family: svg.to_string(),
                svg_weight: bold.then_some("bold"),
                svg_style: style,
            };
        }
        let lower = name.to_ascii_lowercase();
        let has = |w: &str| lower.contains(w);
        let family = if has("mono") || has("courier") || has("consol") || has("menlo") {
            Family::Mono
        } else if (has("serif") && !has("sans")) || has("times") || has("georgia") || has("roman") {
            Family::Serif
        } else {
            Family::Sans
        };
        Font {
            family,
            bold: has("bold") || has("black") || has("heavy"),
            italic: has("italic") || has("oblique"),
            size,
            svg_family: name.to_string(),
            svg_weight: None,
            svg_style: None,
        }
    }

    pub fn with_style(&self, bold: bool, italic: bool) -> Font {
        Font {
            bold: self.bold || bold,
            italic: self.italic || italic,
            ..self.clone()
        }
    }

    fn table(&self) -> &'static [u16; 224] {
        match (self.family, self.bold, self.italic) {
            (Family::Serif, false, false) => &fm::SERIF_REGULAR,
            (Family::Serif, true, false) => &fm::SERIF_BOLD,
            (Family::Serif, false, true) => &fm::SERIF_ITALIC,
            (Family::Serif, true, true) => &fm::SERIF_BOLDITALIC,
            (Family::Sans, false, false) => &fm::SANS_REGULAR,
            (Family::Sans, true, false) => &fm::SANS_BOLD,
            (Family::Sans, false, true) => &fm::SANS_ITALIC,
            (Family::Sans, true, true) => &fm::SANS_BOLDITALIC,
            (Family::Mono, false, false) => &fm::MONO_REGULAR,
            (Family::Mono, true, false) => &fm::MONO_BOLD,
            (Family::Mono, false, true) => &fm::MONO_ITALIC,
            (Family::Mono, true, true) => &fm::MONO_BOLDITALIC,
        }
    }

    /// Width of one line of text in points.
    pub fn width(&self, text: &str) -> f64 {
        let table = self.table();
        let mut units = 0u32;
        for c in text.chars() {
            let cp = c as u32;
            units += if (fm::FIRST..=fm::LAST).contains(&cp) {
                table[(cp - fm::FIRST) as usize] as u32
            } else if cp < fm::FIRST {
                0
            } else if is_wide(cp) {
                1000
            } else if self.family == Family::Mono {
                600
            } else {
                // Average lowercase advance for other scripts.
                550
            };
        }
        units as f64 * self.size / 1000.0
    }

    /// Distance between baselines of consecutive lines.
    pub fn line_height(&self) -> f64 {
        // Measured from dot's output: Helvetica lines are tighter than Times/Courier.
        match self.family {
            Family::Sans => self.size * (15.0 / 14.0),
            _ => self.size * (16.5 / 14.0),
        }
    }

    /// Distance from the top of a line box to its baseline.
    pub fn ascent(&self) -> f64 {
        self.size * 0.95
    }
}

/// East Asian wide characters and emoji take a full em.
fn is_wide(cp: u32) -> bool {
    matches!(cp,
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF |
        0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF | 0x20000..=0x3FFFD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_families() {
        assert_eq!(Font::new("Times-Roman", 14.0).svg_family, "Times,serif");
        let f = Font::new("Helvetica-Bold", 14.0);
        assert_eq!(
            (f.family, f.bold, f.svg_weight),
            (Family::Sans, true, Some("bold"))
        );
        assert_eq!(Font::new("Courier New", 14.0).family, Family::Mono);
        assert_eq!(
            Font::new("Helvetica,Arial,sans-serif", 14.0).family,
            Family::Sans
        );
    }

    #[test]
    fn widths_are_close_to_dot() {
        // Reference values measured from dot 15 (Times 14pt).
        let w = Font::new("Times-Roman", 14.0).width("Hello World, a long label");
        assert!((w - 138.75).abs() < 4.0, "{w}");
        let w = Font::new("Courier", 14.0).width("Hello World");
        assert!((w - 92.4).abs() < 0.01, "{w}");
    }
}
