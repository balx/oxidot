//! Coordinate assignment, simplified: nodes are packed left to right in their
//! rank order and every rank is centered under the widest one; y comes from rank
//! heights and `ranksep`.

use super::Ctx;
use super::order::{LGraph, LKind};

pub fn position(ctx: &Ctx, lg: &mut LGraph) {
    xcoords(ctx, lg);
    ycoords(ctx, lg);
}

fn is_real(lg: &LGraph, v: usize) -> bool {
    matches!(lg.nodes[v].kind, LKind::Real(_))
}

fn xcoords(ctx: &Ctx, lg: &mut LGraph) {
    let sep = ctx.s.nodesep;
    let mut widths = vec![0.0f64; lg.ranks.len()];
    for (r, rank) in lg.ranks.iter().enumerate() {
        let mut x = 0.0;
        for (i, &v) in rank.iter().enumerate() {
            if i > 0 {
                // Virtual nodes (edge bends) only need half the separation.
                x += if is_real(lg, rank[i - 1]) && is_real(lg, v) {
                    sep
                } else {
                    sep / 2.0
                };
            }
            x += lg.nodes[v].lw;
            lg.nodes[v].x = x;
            x += lg.nodes[v].rw;
        }
        widths[r] = x;
    }
    let widest = widths.iter().copied().fold(0.0, f64::max);
    for (r, rank) in lg.ranks.iter().enumerate() {
        let shift = ((widest - widths[r]) / 2.0).round();
        for &v in rank {
            lg.nodes[v].x += shift;
        }
    }
}

/// Assigns y (top rank at the smallest y): each rank is
/// as tall as its tallest node, and ranks are `ranksep` apart.
fn ycoords(ctx: &Ctx, lg: &mut LGraph) {
    let nr = lg.ranks.len();
    let ranksep = ctx.s.ranksep;
    let mut above = vec![0.0f64; nr];
    let mut below = vec![0.0f64; nr];
    for v in 0..lg.nodes.len() {
        let nd = &lg.nodes[v];
        above[nd.rank] = above[nd.rank].max(nd.ht_above);
        below[nd.rank] = below[nd.rank].max(nd.ht_below);
    }
    let mut y = vec![0.0f64; nr];
    for r in 0..nr {
        y[r] = if r == 0 {
            above[0]
        } else {
            y[r - 1] + below[r - 1] + ranksep + above[r]
        };
    }
    for v in 0..lg.nodes.len() {
        let r = lg.nodes[v].rank;
        lg.nodes[v].y = y[r];
    }
}
