//! Layered graph construction (virtual nodes for long edges) and the initial
//! order of the nodes within their ranks (section 3).

use super::Ctx;
use crate::graph::{EdgeId, NodeId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LKind {
    Real(NodeId),
    Virtual,
}

#[derive(Clone, Debug)]
pub struct LNode {
    pub kind: LKind,
    pub rank: usize,
    /// Half extents (left/right of x, above/below y).
    pub lw: f64,
    pub rw: f64,
    pub ht_above: f64,
    pub ht_below: f64,
    pub order: usize,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug)]
pub struct LEdge {
    pub tail: usize,
    pub head: usize,
}

/// A routed edge path through the layers: original edges sharing it are parallel
/// multi-edges between the same nodes.
#[derive(Clone, Debug)]
pub struct Chain {
    pub edges: Vec<EdgeId>,
    /// Layered nodes from the upper rank to the lower rank.
    pub nodes: Vec<usize>,
    /// True if the original edges point from the lower rank to the upper rank.
    pub reversed: bool,
}

#[derive(Clone, Debug)]
pub struct Flat {
    pub tail: NodeId,
    pub head: NodeId,
    pub edges: Vec<EdgeId>,
}

#[derive(Clone)]
pub struct LGraph {
    pub nodes: Vec<LNode>,
    pub edges: Vec<LEdge>,
    pub out: Vec<Vec<usize>>,
    pub inn: Vec<Vec<usize>>,
    pub ranks: Vec<Vec<usize>>,
    pub chains: Vec<Chain>,
    pub flats: Vec<Flat>,
    pub loops: Vec<(NodeId, Vec<EdgeId>)>,
}

impl LGraph {
    fn add_node(&mut self, n: LNode) -> usize {
        self.nodes.push(n);
        self.out.push(Vec::new());
        self.inn.push(Vec::new());
        self.nodes.len() - 1
    }

    fn add_edge(&mut self, e: LEdge) -> usize {
        let id = self.edges.len();
        self.out[e.tail].push(id);
        self.inn[e.head].push(id);
        self.edges.push(e);
        id
    }
}

/// Builds the layered graph from real-node ranks.
pub fn build(ctx: &mut Ctx, ranks: &[i32]) -> LGraph {
    let g = ctx.g;
    let max_rank = ranks.iter().copied().max().unwrap_or(0).max(0) as usize;
    let mut lg = LGraph {
        nodes: Vec::new(),
        edges: Vec::new(),
        out: Vec::new(),
        inn: Vec::new(),
        ranks: vec![Vec::new(); max_rank + 1],
        chains: Vec::new(),
        flats: Vec::new(),
        loops: Vec::new(),
    };
    for (n, &r) in ranks.iter().enumerate() {
        let (w, h) = (ctx.nodes[n].width, ctx.nodes[n].height);
        lg.add_node(LNode {
            kind: LKind::Real(n),
            rank: r as usize,
            lw: w / 2.0,
            rw: w / 2.0,
            ht_above: h / 2.0,
            ht_below: h / 2.0,
            order: 0,
            x: 0.0,
            y: 0.0,
        });
    }
    let mut merge: std::collections::HashMap<(usize, usize), usize> =
        std::collections::HashMap::new();
    let mut loop_index: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    let mut flat_index: std::collections::HashMap<(usize, usize), usize> =
        std::collections::HashMap::new();
    for (ei, e) in g.edges.iter().enumerate() {
        let (t, h) = (e.tail, e.head);
        if t == h {
            match loop_index.get(&t) {
                Some(&i) => lg.loops[i].1.push(ei),
                None => {
                    loop_index.insert(t, lg.loops.len());
                    lg.loops.push((t, vec![ei]));
                }
            }
            continue;
        }
        if ranks[t] == ranks[h] {
            let key = (t.min(h), t.max(h));
            match flat_index.get(&key) {
                Some(&i) => lg.flats[i].edges.push(ei),
                None => {
                    flat_index.insert(key, lg.flats.len());
                    lg.flats.push(Flat {
                        tail: t,
                        head: h,
                        edges: vec![ei],
                    });
                }
            }
            continue;
        }
        let reversed = ranks[t] > ranks[h];
        let (up, low) = if reversed { (h, t) } else { (t, h) };
        // Parallel edges between the same two nodes share one chain.
        if let Some(&c) = merge.get(&(up, low)) {
            lg.chains[c].edges.push(ei);
            continue;
        }
        let chain_id = lg.chains.len();
        let (r0, r1) = (ranks[up] as usize, ranks[low] as usize);
        let mut nodes = vec![up];
        for r in r0 + 1..r1 {
            let v = lg.add_node(LNode {
                kind: LKind::Virtual,
                rank: r,
                lw: 1.0,
                rw: 1.0,
                ht_above: 0.5,
                ht_below: 0.5,
                order: 0,
                x: 0.0,
                y: 0.0,
            });
            nodes.push(v);
        }
        nodes.push(low);
        for k in 0..nodes.len() - 1 {
            lg.add_edge(LEdge {
                tail: nodes[k],
                head: nodes[k + 1],
            });
        }
        merge.insert((up, low), chain_id);
        lg.chains.push(Chain {
            edges: vec![ei],
            nodes,
            reversed,
        });
    }
    // Self loops widen their node on the right.
    for (n, edges) in &lg.loops {
        let w = 18.0 * edges.len() as f64;
        lg.nodes[*n].rw += w;
        ctx.nodes[*n].loop_width = w;
    }
    lg
}

fn set_orders(lg: &mut LGraph) {
    for r in 0..lg.ranks.len() {
        for i in 0..lg.ranks[r].len() {
            let v = lg.ranks[r][i];
            lg.nodes[v].order = i;
        }
    }
}

/// Initial order: depth-first search from the sources in input order (section 3,
/// init_order). A node is appended to its rank when first visited, so nodes
/// reached from the same parent end up next to each other.
pub fn init_order(lg: &mut LGraph) {
    for r in &mut lg.ranks {
        r.clear();
    }
    let n = lg.nodes.len();
    let mut seen = vec![false; n];
    let mut flat_adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for f in &lg.flats {
        flat_adj[f.tail].push(f.head);
        flat_adj[f.head].push(f.tail);
    }
    // Start from nodes without in-edges first so top-down structure is followed.
    let source = |v: usize| lg.inn[v].is_empty();
    let mut roots: Vec<usize> = (0..n).filter(|&v| source(v)).collect();
    roots.extend((0..n).filter(|&v| !source(v)));
    for root in roots {
        let mut stack = vec![root];
        while let Some(v) = stack.pop() {
            if seen[v] {
                continue;
            }
            seen[v] = true;
            let r = lg.nodes[v].rank;
            lg.ranks[r].push(v);
            let mut next: Vec<usize> = Vec::new();
            // Flat neighbors first so they end up adjacent in their rank, then
            // out-edges in input order, then in-edges.
            next.extend(flat_adj[v].iter().copied());
            next.extend(lg.out[v].iter().map(|&e| lg.edges[e].head));
            next.extend(lg.inn[v].iter().map(|&e| lg.edges[e].tail));
            next.retain(|&u| !seen[u]);
            // A stack visits the last pushed first.
            stack.extend(next.into_iter().rev());
        }
    }
    set_orders(lg);
}
