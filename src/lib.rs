//! oxidot: a clean-room reimplementation of the Graphviz `dot` layout engine.
// Index loops read better than iterator chains in the graph algorithms.
#![allow(clippy::needless_range_loop)]

pub mod color;
mod color_table;
mod font_metrics;
pub mod graph;
pub mod label;
pub mod parse;
pub mod text;

pub use graph::{Attrs, EdgeId, Graph, NodeId, SubgraphId};
pub use parse::{ParseError, parse, parse_all};
