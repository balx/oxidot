//! Color parsing: X11/SVG/Brewer names, `#rrggbb[aa]`, and HSV triples.

use crate::color_table::{BREWER, SVG, X11};

/// A color as it should be written into SVG.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgColor {
    /// `none`, a color keyword, or `#rrggbb`.
    pub value: String,
    /// Opacity in 0..1 when the color has an alpha channel below 1.
    pub opacity: Option<f64>,
}

impl SvgColor {
    pub fn none() -> SvgColor {
        SvgColor {
            value: "none".into(),
            opacity: None,
        }
    }

    pub fn is_none(&self) -> bool {
        self.value == "none"
    }
}

fn lookup(table: &[(&str, u32)], name: &str) -> Option<u32> {
    table
        .binary_search_by(|(k, _)| (*k).cmp(name))
        .ok()
        .map(|i| table[i].1)
}

fn hex(rgb: u32) -> String {
    format!("#{rgb:06x}")
}

/// Parses a single color (not a `:`-separated list). `scheme` is the `colorscheme`
/// attribute. Returns `None` for unknown colors.
pub fn parse(spec: &str, scheme: &str) -> Option<SvgColor> {
    let spec = spec.trim();
    // Weighted color list entries look like "red;0.3".
    let spec = spec.split(';').next().unwrap_or(spec);
    let lower = spec.to_ascii_lowercase();
    if lower.is_empty() || lower == "none" || lower == "transparent" || lower == "invis" {
        return Some(SvgColor::none());
    }
    if let Some(h) = lower.strip_prefix('#') {
        let digits: Vec<u32> = h
            .split_whitespace()
            .flat_map(|s| s.chars())
            .map(|c| c.to_digit(16))
            .collect::<Option<_>>()?;
        let byte = |i: usize| digits[i] * 16 + digits[i + 1];
        let (rgb, alpha) = match digits.len() {
            6 => ((byte(0) << 16) | (byte(2) << 8) | byte(4), 255),
            8 => ((byte(0) << 16) | (byte(2) << 8) | byte(4), byte(6)),
            3 => (
                ((digits[0] * 17) << 16) | ((digits[1] * 17) << 8) | (digits[2] * 17),
                255,
            ),
            _ => return None,
        };
        if alpha == 0 {
            return Some(SvgColor {
                value: "transparent".into(),
                opacity: None,
            });
        }
        return Some(SvgColor {
            value: hex(rgb),
            opacity: (alpha < 255).then_some(alpha as f64 / 255.0),
        });
    }
    let scheme_lower = scheme.to_ascii_lowercase();
    if !scheme_lower.is_empty()
        && !lower.starts_with('/')
        && let Some(rgb) = lookup(BREWER, &format!("{scheme_lower}/{lower}"))
    {
        return Some(SvgColor {
            value: hex(rgb),
            opacity: None,
        });
    }
    if lower.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        let v: Vec<f64> = lower
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f64>().ok())
            .collect::<Option<_>>()?;
        if v.len() < 3 {
            return None;
        }
        let (r, g, b) = hsv_to_rgb(v[0], v[1], v[2]);
        let to = |x: f64| (x.clamp(0.0, 1.0) * 255.0) as u32;
        return Some(SvgColor {
            value: hex((to(r) << 16) | (to(g) << 8) | to(b)),
            opacity: (v.len() > 3 && v[3] < 1.0).then(|| v[3].max(0.0)),
        });
    }
    // "/scheme/name", "/name" or a bare name resolved in `scheme`.
    let (scheme, name) = match lower.strip_prefix('/') {
        Some(rest) => match rest.split_once('/') {
            Some((s, n)) => (s.to_string(), n.to_string()),
            None => (String::new(), rest.to_string()),
        },
        None => (scheme.to_ascii_lowercase(), lower.clone()),
    };
    if !scheme.is_empty()
        && scheme != "x11"
        && scheme != "svg"
        && let Some(rgb) = lookup(BREWER, &format!("{scheme}/{name}"))
    {
        return Some(SvgColor {
            value: hex(rgb),
            opacity: None,
        });
    }
    if SVG.binary_search(&name.as_str()).is_ok() && scheme != "x11" {
        return Some(SvgColor {
            value: name,
            opacity: None,
        });
    }
    lookup(X11, &name).map(|rgb| SvgColor {
        value: hex(rgb),
        opacity: None,
    })
}

/// Like `parse`, but warns and falls back to black for unknown colors.
pub fn resolve(spec: &str, scheme: &str, warn: &mut dyn FnMut(String)) -> SvgColor {
    parse(spec, scheme).unwrap_or_else(|| {
        warn(format!("Warning: {spec} is not a known color."));
        SvgColor {
            value: "black".into(),
            opacity: None,
        }
    })
}

/// RGB in 0..1 for a color spec, used for gradients and contrast decisions.
pub fn rgb(c: &SvgColor) -> Option<(f64, f64, f64)> {
    let v = if let Some(h) = c.value.strip_prefix('#') {
        u32::from_str_radix(h, 16).ok()?
    } else {
        lookup(X11, &c.value)?
    };
    Some((
        ((v >> 16) & 255) as f64 / 255.0,
        ((v >> 8) & 255) as f64 / 255.0,
        (v & 255) as f64 / 255.0,
    ))
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    if s <= 0.0 {
        return (v, v, v);
    }
    let h = (h.clamp(0.0, 1.0) * 6.0) % 6.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i as u32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn val(s: &str) -> String {
        parse(s, "").unwrap().value
    }

    #[test]
    fn matches_dot() {
        assert_eq!(val("green"), "green");
        assert_eq!(val("gray95"), "#f2f2f2");
        assert_eq!(val("Crimson"), "crimson");
        assert_eq!(val("#e27dd6ff"), "#e27dd6");
        assert_eq!(val("0.5 0.5 0.5"), "#3f7f7f");
        assert_eq!(val("/blues9/3"), "#c6dbef");
        assert_eq!(parse("3", "blues9").unwrap().value, "#c6dbef");
        let c = parse("#ff000080", "").unwrap();
        assert_eq!(c.value, "#ff0000");
        assert!((c.opacity.unwrap() - 0.501961).abs() < 1e-5);
        assert!(parse("nosuchcolor", "").is_none());
        assert_eq!(val("transparent"), "none");
    }
}
