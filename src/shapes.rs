//! Node shapes: sizing from the label, outline geometry, and point containment
//! (used to clip edges at node boundaries).
//!
//! All geometry is relative to the node center with y pointing down.

use std::f64::consts::{PI, SQRT_2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Box,
    Polygon,
    Ellipse,
    Point,
    Plain,
    Record,
    Cylinder,
    Note,
    Tab,
    Folder,
    Box3d,
    Component,
    Underline,
    Star,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deco {
    None,
    Msquare,
    Mdiamond,
    Mcircle,
}

#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub kind: Kind,
    pub sides: usize,
    pub orientation: f64,
    pub distortion: f64,
    pub skew: f64,
    pub regular: bool,
    pub peripheries: usize,
    pub deco: Deco,
    /// Label margin is zero (shape=plain).
    pub no_margin: bool,
    /// Width and height used to scale distorted/skewed polygons (they may end up
    /// bigger than that, and the node grows to fit them).
    pub poly_w: f64,
    pub poly_h: f64,
}

impl Shape {
    pub fn from_name(name: &str) -> Option<Shape> {
        let base = Shape {
            kind: Kind::Polygon,
            sides: 4,
            orientation: 0.0,
            distortion: 0.0,
            skew: 0.0,
            regular: false,
            peripheries: 1,
            deco: Deco::None,
            no_margin: false,
            poly_w: 0.0,
            poly_h: 0.0,
        };
        let poly = |sides: usize| Shape { sides, ..base };
        let kind = |kind: Kind| Shape { kind, ..base };
        Some(match name.to_ascii_lowercase().as_str() {
            "box" | "rect" | "rectangle" => kind(Kind::Box),
            "square" => Shape {
                regular: true,
                ..kind(Kind::Box)
            },
            "polygon" => poly(4),
            "ellipse" | "oval" => kind(Kind::Ellipse),
            "circle" => Shape {
                regular: true,
                ..kind(Kind::Ellipse)
            },
            "doublecircle" => Shape {
                regular: true,
                peripheries: 2,
                ..kind(Kind::Ellipse)
            },
            "mcircle" => Shape {
                regular: true,
                deco: Deco::Mcircle,
                ..kind(Kind::Ellipse)
            },
            "point" => Shape {
                regular: true,
                ..kind(Kind::Point)
            },
            "egg" => Shape {
                sides: 1,
                distortion: -0.3,
                ..kind(Kind::Ellipse)
            },
            "triangle" => poly(3),
            "invtriangle" => Shape {
                orientation: 180.0,
                ..poly(3)
            },
            "plaintext" | "none" => Shape {
                peripheries: 0,
                ..kind(Kind::Plain)
            },
            "plain" => Shape {
                peripheries: 0,
                no_margin: true,
                ..kind(Kind::Plain)
            },
            "diamond" => Shape {
                orientation: 45.0,
                ..poly(4)
            },
            "mdiamond" => Shape {
                orientation: 45.0,
                deco: Deco::Mdiamond,
                ..poly(4)
            },
            "msquare" => Shape {
                regular: true,
                deco: Deco::Msquare,
                ..kind(Kind::Box)
            },
            "trapezium" => Shape {
                distortion: -0.4,
                ..poly(4)
            },
            "invtrapezium" => Shape {
                distortion: -0.4,
                orientation: 180.0,
                ..poly(4)
            },
            "parallelogram" => Shape {
                skew: 0.6,
                ..poly(4)
            },
            "house" => Shape {
                distortion: -0.64,
                ..poly(5)
            },
            "invhouse" => Shape {
                distortion: -0.64,
                orientation: 180.0,
                ..poly(5)
            },
            "pentagon" => poly(5),
            "hexagon" => poly(6),
            "septagon" => poly(7),
            "octagon" => poly(8),
            "doubleoctagon" => Shape {
                peripheries: 2,
                ..poly(8)
            },
            "tripleoctagon" => Shape {
                peripheries: 3,
                ..poly(8)
            },
            "record" | "mrecord" => kind(Kind::Record),
            "cylinder" => kind(Kind::Cylinder),
            "note" => kind(Kind::Note),
            "tab" => kind(Kind::Tab),
            "folder" => kind(Kind::Folder),
            "box3d" => kind(Kind::Box3d),
            "component" => kind(Kind::Component),
            "underline" => kind(Kind::Underline),
            "star" => kind(Kind::Star),
            // Synthetic biology and other rare shapes render as boxes.
            "cds" | "promoter" | "terminator" | "utr" | "primersite" | "restrictionsite"
            | "fivepoverhang" | "threepoverhang" | "noverhang" | "assembly" | "signature"
            | "insulator" | "ribosite" | "rnastab" | "proteasesite" | "proteinstab"
            | "rpromoter" | "rarrow" | "larrow" | "lpromoter" => kind(Kind::Box),
            _ => return None,
        })
    }

    /// Whether the label box is used as is (no sqrt(2) growth for curved/slanted outlines).
    fn boxy(&self) -> bool {
        match self.kind {
            Kind::Polygon => {
                self.sides == 4
                    && (self.orientation % 90.0).abs() < 1e-9
                    && self.distortion == 0.0
                    && self.skew == 0.0
            }
            Kind::Ellipse | Kind::Star | Kind::Point => false,
            _ => true,
        }
    }

    /// Node size from the label size (already including margins) and the
    /// width/height attributes (points). `fixed` uses width/height as given.
    pub fn size(&self, label: (f64, f64), min: (f64, f64), fixed: bool) -> (f64, f64) {
        if self.kind == Kind::Point {
            let d = if min.0 > 0.0 { min.0.min(min.1) } else { 3.6 };
            return (d, d);
        }
        let (mut w, mut h) = if fixed {
            min
        } else {
            let (lx, ly) = label;
            let (mut sx, mut sy) = (lx, ly);
            if !self.boxy() {
                let temp = ly * SQRT_2;
                if min.1 > temp && ly > 0.0 {
                    sx = lx * (1.0 / (1.0 - (ly / min.1).powi(2))).sqrt();
                } else {
                    sx = lx * SQRT_2;
                    sy = temp;
                }
                if self.kind == Kind::Polygon && self.sides > 2 {
                    let c = (PI / self.sides as f64).cos();
                    sx /= c;
                    sy /= c;
                }
            }
            (sx.max(min.0), sy.max(min.1))
        };
        if self.kind == Kind::Star && !fixed {
            // Measured from dot: stars are about twice the ellipse around the label.
            w = (w * 2.02).max(109.12);
            h = (w * 0.951).max(h);
        }
        if self.regular {
            let m = if fixed { w.min(h) } else { w.max(h) };
            w = m;
            h = m;
        }
        let extra = 2.0 * GAP * self.peripheries.saturating_sub(1) as f64;
        (w + extra, h + extra)
    }
}

/// Distance between peripheries.
pub const GAP: f64 = 4.0;

/// Vertices of a (possibly distorted/skewed) polygon fitted to w x h, y down.
pub fn polygon_points(s: &Shape, w: f64, h: f64) -> Vec<(f64, f64)> {
    let n = s.sides.max(3);
    let rot = s.orientation.to_radians();
    let distorted = s.distortion != 0.0 || s.skew != 0.0;
    let k = (s.distortion.abs() + s.skew.abs()).hypot(1.0);
    // Angles counterclockwise in y-up space, starting at the vertex after the
    // bottom-right one, so the bottom edge is flat for any side count.
    let unit: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let a = -PI / 2.0 + PI / n as f64 + 2.0 * PI * (i + 1) as f64 / n as f64;
            (a.cos(), a.sin())
        })
        .collect();
    let rotate =
        |(x, y): (f64, f64)| (x * rot.cos() - y * rot.sin(), x * rot.sin() + y * rot.cos());
    if distorted {
        // Measured from dot: distorted polygons are scaled by the unit circle
        // horizontally and rotated after scaling; the node grows to fit them.
        let my = unit.iter().map(|p| p.1.abs()).fold(0.0, f64::max);
        let sw = if s.poly_w > 0.0 { s.poly_w } else { w };
        let h = if s.poly_h > 0.0 { s.poly_h } else { h };
        return unit
            .iter()
            .map(|&(x, y)| {
                let xd = x * (k + y * s.distortion) + y * s.skew / 2.0;
                let (rx, ry) = rotate((xd * sw / 2.0, y * h / 2.0 / my));
                (rx, -ry)
            })
            .collect();
    }
    let pts: Vec<(f64, f64)> = unit.iter().map(|&p| rotate(p)).collect();
    let mx = pts.iter().map(|p| p.0.abs()).fold(0.0, f64::max);
    let my = pts.iter().map(|p| p.1.abs()).fold(0.0, f64::max);
    pts.iter()
        .map(|&(x, y)| (x * w / 2.0 / mx, -y * h / 2.0 / my))
        .collect()
}

/// Offsets a convex polygon outward by `d` (for peripheries).
pub fn offset_polygon(pts: &[(f64, f64)], d: f64) -> Vec<(f64, f64)> {
    let n = pts.len();
    // Orientation: positive area means clockwise in y-down screen space.
    let area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    let sign = if area > 0.0 { -1.0 } else { 1.0 };
    let line = |i: usize| {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy).max(1e-12);
        let (nx, ny) = (sign * dy / len, -sign * dx / len);
        ((a.0 + nx * d, a.1 + ny * d), (dx, dy))
    };
    (0..n)
        .map(|i| {
            let (p1, d1) = line((i + n - 1) % n);
            let (p2, d2) = line(i);
            let den = d1.0 * d2.1 - d1.1 * d2.0;
            if den.abs() < 1e-12 {
                return p2;
            }
            let t = ((p2.0 - p1.0) * d2.1 - (p2.1 - p1.1) * d2.0) / den;
            (p1.0 + d1.0 * t, p1.1 + d1.1 * t)
        })
        .collect()
}

/// Five-pointed star fitted to w x h.
pub fn star_points(w: f64, h: f64) -> Vec<(f64, f64)> {
    let mut pts = Vec::with_capacity(10);
    let inner = 0.381_966;
    for i in 0..10 {
        let a = PI / 2.0 + i as f64 * PI / 5.0;
        let r = if i % 2 == 0 { 1.0 } else { inner };
        pts.push((r * a.cos(), -r * a.sin()));
    }
    let (minx, maxx) = (
        pts.iter().map(|p| p.0).fold(f64::MAX, f64::min),
        pts.iter().map(|p| p.0).fold(f64::MIN, f64::max),
    );
    let (miny, maxy) = (
        pts.iter().map(|p| p.1).fold(f64::MAX, f64::min),
        pts.iter().map(|p| p.1).fold(f64::MIN, f64::max),
    );
    let (cx, cy) = ((minx + maxx) / 2.0, (miny + maxy) / 2.0);
    pts.iter()
        .map(|&(x, y)| ((x - cx) * w / (maxx - minx), (y - cy) * h / (maxy - miny)))
        .collect()
}

pub fn point_in_polygon(pts: &[(f64, f64)], p: (f64, f64)) -> bool {
    let mut inside = false;
    let n = pts.len();
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (pts[i], pts[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 0.02 && (a.1 - b.1).abs() < 0.02
    }

    #[test]
    fn sizes_match_dot() {
        let ell = Shape::from_name("ellipse").unwrap();
        let (w, h) = ell.size((154.75, 24.5), (54.0, 36.0), false);
        assert!(close((w, h), (211.2, 36.0)), "{w} {h}");
        let hex = Shape::from_name("hexagon").unwrap();
        let (w, _) = hex.size((110.5, 24.5), (54.0, 36.0), false);
        assert!((w - 174.14).abs() < 0.05, "{w}");
        let tri = Shape::from_name("triangle").unwrap();
        assert!(close(
            tri.size((22.0, 24.5), (54.0, 36.0), false),
            (60.05, 49.0)
        ));
        let circ = Shape::from_name("circle").unwrap();
        let (w, h) = circ.size((76.0, 24.5), (54.0, 36.0), false);
        assert!(close((w, h), (103.72, 103.72)), "{w}");
    }

    #[test]
    fn polygon_vertices_match_dot() {
        let pent = polygon_points(&Shape::from_name("pentagon").unwrap(), 54.0, 36.0);
        // dot: 54,-23.56 27,-36 0,-23.56 10.31,-3.44 43.69,-3.44 with center (27,-18)
        assert!(close(pent[0], (27.0, -5.56)), "{:?}", pent);
        assert!(close(pent[1], (0.0, -18.0)));
        assert!(close(pent[3], (-16.69, 14.56)));
    }
}
