//! Rank assignment, simplified: break cycles by reversing the back edges of a
//! depth-first search, then place every node one rank below its lowest
//! predecessor (the longest path from a source).

use super::Ctx;

/// Returns the rank of every real node (0-based).
pub fn rank(ctx: &Ctx) -> Vec<i32> {
    let g = ctx.g;
    let n = g.nodes.len();
    let edges: Vec<(usize, usize)> = g
        .edges
        .iter()
        .filter(|e| e.tail != e.head)
        .map(|e| (e.tail, e.head))
        .collect();
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, e) in edges.iter().enumerate() {
        out[e.0].push(i);
    }
    // Break cycles: DFS in input order, reversing edges that point back into the stack.
    let mut state = vec![0u8; n];
    let mut reverse = vec![false; edges.len()];
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
        state[root] = 1;
        while let Some(&mut (v, ref mut i)) = stack.last_mut() {
            if *i < out[v].len() {
                let e = out[v][*i];
                *i += 1;
                let h = edges[e].1;
                match state[h] {
                    0 => {
                        state[h] = 1;
                        stack.push((h, 0));
                    }
                    1 => reverse[e] = true,
                    _ => {}
                }
            } else {
                state[v] = 2;
                stack.pop();
            }
        }
    }
    // Longest path: visit the DAG in topological order, pushing each head at
    // least one rank below its tail.
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut indeg = vec![0usize; n];
    for (&(t, h), &rev) in edges.iter().zip(&reverse) {
        let (t, h) = if rev { (h, t) } else { (t, h) };
        succ[t].push(h);
        indeg[h] += 1;
    }
    let mut rank = vec![0i32; n];
    let mut ready: Vec<usize> = (0..n).filter(|&v| indeg[v] == 0).collect();
    while let Some(v) = ready.pop() {
        for &h in &succ[v] {
            rank[h] = rank[h].max(rank[v] + 1);
            indeg[h] -= 1;
            if indeg[h] == 0 {
                ready.push(h);
            }
        }
    }
    rank
}
