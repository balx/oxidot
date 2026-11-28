#![doc = include_str!("../README.md")]
// Index loops read better than iterator chains in the graph algorithms.
#![allow(clippy::needless_range_loop)]

pub mod color;
mod color_table;
mod font_metrics;
pub mod graph;
pub mod html;
pub mod label;
pub mod layout;
pub mod output;
pub mod parse;
pub mod record;
pub mod shapes;
pub mod svg;
pub mod text;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

pub use graph::{Attrs, EdgeId, Graph, NodeId, SubgraphId};
pub use layout::{Layout, layout};
pub use parse::{ParseError, parse, parse_all};

/// Parses DOT source and renders the first graph to SVG.
pub fn render_svg(src: &str) -> Result<String, ParseError> {
    let g = parse(src)?;
    let lay = layout(&g);
    let mut warnings = lay.warnings.clone();
    Ok(svg::render(&g, &lay, &mut warnings))
}
