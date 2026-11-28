//! oxidot: a clean-room reimplementation of the Graphviz `dot` layout engine.
// Index loops read better than iterator chains in the graph algorithms.
#![allow(clippy::needless_range_loop)]

pub mod graph;
pub mod parse;

pub use graph::{Attrs, EdgeId, Graph, NodeId, SubgraphId};
pub use parse::{ParseError, parse, parse_all};
