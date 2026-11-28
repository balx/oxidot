//! Network simplex (Gansner et al. 1993, section 2.3): finds integer node values
//! `rank` minimizing sum(weight * (rank[head] - rank[tail])) subject to
//! rank[head] - rank[tail] >= minlen. Used for both ranking and x coordinates.

#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub tail: usize,
    pub head: usize,
    pub minlen: i64,
    pub weight: i64,
}

struct Solver<'a> {
    edges: &'a [Edge],
    rank: Vec<i64>,
    /// Incident edge ids per node.
    adj: Vec<Vec<usize>>,
    in_tree: Vec<bool>,
    tree_adj: Vec<Vec<usize>>,
    cut: Vec<i64>,
    /// Net outflow (sum of signed weights) of each node, and of each subtree.
    netout: Vec<i64>,
    xsub: Vec<i64>,
    parent_edge: Vec<Option<usize>>,
    low: Vec<usize>,
    lim: Vec<usize>,
    /// Nodes indexed by `lim`, to enumerate a subtree.
    by_lim: Vec<usize>,
    search_from: usize,
}

const SEARCH_SIZE: usize = 30;

impl Solver<'_> {
    fn slack(&self, e: usize) -> i64 {
        let e = &self.edges[e];
        self.rank[e.head] - self.rank[e.tail] - e.minlen
    }

    fn other(&self, e: usize, v: usize) -> usize {
        let ed = &self.edges[e];
        if ed.tail == v { ed.head } else { ed.tail }
    }

    /// Longest-path initial ranking over the nodes of one component (a DAG).
    fn init_rank(&mut self, comp: &[usize]) {
        let mut indeg = vec![0usize; self.rank.len()];
        for &v in comp {
            for &e in &self.adj[v] {
                if self.edges[e].head == v && self.edges[e].tail != v {
                    indeg[v] += 1;
                }
            }
        }
        let mut stack: Vec<usize> = comp.iter().copied().filter(|&v| indeg[v] == 0).collect();
        for &v in comp {
            self.rank[v] = 0;
        }
        let mut topo: Vec<usize> = Vec::with_capacity(comp.len());
        while let Some(v) = stack.pop() {
            topo.push(v);
            for i in 0..self.adj[v].len() {
                let e = self.adj[v][i];
                let ed = self.edges[e];
                if ed.tail == v && ed.head != v {
                    let r = self.rank[v] + ed.minlen;
                    if r > self.rank[ed.head] {
                        self.rank[ed.head] = r;
                    }
                    indeg[ed.head] -= 1;
                    if indeg[ed.head] == 0 {
                        stack.push(ed.head);
                    }
                }
            }
        }
        debug_assert_eq!(
            topo.len(),
            comp.len(),
            "network simplex input must be acyclic"
        );
        // Longest path packs everything towards the sources. Pull nodes whose
        // out-edges outweigh their in-edges down to their successors: still
        // feasible, cheaper, and it saves many pivots later.
        for &v in topo.iter().rev() {
            let (mut win, mut wout) = (0i64, 0i64);
            let mut lim = i64::MAX;
            for &e in &self.adj[v] {
                let ed = self.edges[e];
                if ed.tail == ed.head {
                    continue;
                }
                if ed.tail == v {
                    wout += ed.weight;
                    lim = lim.min(self.rank[ed.head] - ed.minlen);
                } else {
                    win += ed.weight;
                }
            }
            if wout > win && lim != i64::MAX && lim > self.rank[v] {
                self.rank[v] = lim;
            }
        }
    }

    /// Builds a feasible spanning tree of tight edges (section 2.3, feasible_tree).
    /// Tight subtrees are grown and merged through the min-slack edge between them,
    /// shifting the smaller side, until one tree spans the component.
    fn feasible_tree(&mut self, comp: &[usize]) {
        if comp.len() <= 1 {
            return;
        }
        // Grow tight trees from every node, then merge by min slack edges.
        let n = self.rank.len();
        let mut tree_of = vec![usize::MAX; n];
        let mut trees: Vec<Vec<usize>> = Vec::new();
        for &root in comp {
            if tree_of[root] != usize::MAX {
                continue;
            }
            let t = trees.len();
            tree_of[root] = t;
            let mut members = vec![root];
            let mut i = 0;
            while i < members.len() {
                let v = members[i];
                i += 1;
                for k in 0..self.adj[v].len() {
                    let e = self.adj[v][k];
                    let w = self.other(e, v);
                    if tree_of[w] == usize::MAX && self.slack(e) == 0 {
                        tree_of[w] = t;
                        self.in_tree[e] = true;
                        self.tree_adj[v].push(e);
                        self.tree_adj[w].push(e);
                        members.push(w);
                    }
                }
            }
            trees.push(members);
        }
        // Merge trees: repeatedly take the smallest live tree, find its min-slack
        // incident edge to another tree, shift it to make that edge tight, and union.
        let mut alive: Vec<bool> = vec![true; trees.len()];
        let mut live = trees.len();
        let mut order: std::collections::BinaryHeap<std::cmp::Reverse<(usize, usize)>> = trees
            .iter()
            .enumerate()
            .map(|(i, m)| std::cmp::Reverse((m.len(), i)))
            .collect();
        while live > 1 {
            let std::cmp::Reverse((size, t)) = order.pop().expect("tree heap");
            if !alive[t] || trees[t].len() != size {
                continue;
            }
            let mut best: Option<(i64, usize)> = None;
            for &v in &trees[t] {
                for &e in &self.adj[v] {
                    let w = self.other(e, v);
                    if tree_of[w] != t {
                        let s = self.slack(e);
                        if best.is_none_or(|(bs, _)| s < bs) {
                            best = Some((s, e));
                        }
                    }
                }
            }
            let (s, e) = best.expect("component is connected");
            let ed = self.edges[e];
            // Move tree t so that edge e becomes tight.
            let delta = if tree_of[ed.tail] == t { s } else { -s };
            for &v in &trees[t] {
                self.rank[v] += delta;
            }
            let other_t = if tree_of[ed.tail] == t {
                tree_of[ed.head]
            } else {
                tree_of[ed.tail]
            };
            self.in_tree[e] = true;
            self.tree_adj[ed.tail].push(e);
            self.tree_adj[ed.head].push(e);
            let moved = std::mem::take(&mut trees[t]);
            for &v in &moved {
                tree_of[v] = other_t;
            }
            trees[other_t].extend(moved);
            alive[t] = false;
            live -= 1;
            order.push(std::cmp::Reverse((trees[other_t].len(), other_t)));
        }
    }

    /// Assigns low/lim postorder numbers (and, with `cuts`, subtree outflows and
    /// cut values) for the subtree rooted at `root`, numbering from `start`.
    fn dfs_range(
        &mut self,
        root: usize,
        parent_edge: Option<usize>,
        start: usize,
        cuts: bool,
    ) -> usize {
        // Iterative postorder: (node, parent edge, next child index)
        let mut stack: Vec<(usize, Option<usize>, usize)> = vec![(root, parent_edge, 0)];
        let mut next = start;
        self.parent_edge[root] = parent_edge;
        self.low[root] = start;
        while let Some(&mut (v, pe, ref mut i)) = stack.last_mut() {
            if *i < self.tree_adj[v].len() {
                let e = self.tree_adj[v][*i];
                *i += 1;
                if Some(e) == pe {
                    continue;
                }
                let w = self.other(e, v);
                self.parent_edge[w] = Some(e);
                self.low[w] = next;
                stack.push((w, Some(e), 0));
            } else {
                stack.pop();
                self.lim[v] = next;
                self.by_lim[next] = v;
                next += 1;
                if cuts {
                    self.update_cut(v);
                }
            }
        }
        next
    }

    /// Recomputes the subtree outflow of v from its children and the cut value
    /// of its parent edge: X(v) = netout(v) + sum of the children's X.
    fn update_cut(&mut self, v: usize) {
        let pe = self.parent_edge[v];
        let mut x = self.netout[v];
        for &e in &self.tree_adj[v] {
            if Some(e) != pe {
                x += self.xsub[self.other(e, v)];
            }
        }
        self.xsub[v] = x;
        if let Some(pe) = pe {
            self.cut[pe] = if self.edges[pe].tail == v { x } else { -x };
        }
    }

    fn in_subtree(&self, v: usize, root: usize) -> bool {
        self.low[root] <= self.lim[v] && self.lim[v] <= self.lim[root]
    }

    fn leave_edge(&mut self, tree_edges: &[usize]) -> Option<usize> {
        let mut best: Option<usize> = None;
        let mut found = 0;
        let m = tree_edges.len();
        for k in 0..m {
            let idx = (self.search_from + k) % m;
            let e = tree_edges[idx];
            if self.in_tree[e] && self.cut[e] < 0 {
                if best.is_none_or(|b| self.cut[e] < self.cut[b]) {
                    best = Some(e);
                }
                found += 1;
                if found >= SEARCH_SIZE {
                    self.search_from = idx;
                    return best;
                }
            }
        }
        best
    }

    /// Picks the entering edge for tree edge `f`: a non-tree edge from the head
    /// component to the tail component with minimum slack.
    fn enter_edge(&self, f: usize) -> Option<usize> {
        let fe = &self.edges[f];
        // The subtree side is the endpoint with the smaller lim.
        let (sub, sub_is_tail) = if self.lim[fe.tail] < self.lim[fe.head] {
            (fe.tail, true)
        } else {
            (fe.head, false)
        };
        let mut best: Option<(i64, usize)> = None;
        for l in self.low[sub]..=self.lim[sub] {
            let v = self.by_lim[l];
            for &e in &self.adj[v] {
                if self.in_tree[e] {
                    continue;
                }
                let ed = &self.edges[e];
                let other = if ed.tail == v { ed.head } else { ed.tail };
                if self.in_subtree(other, sub) {
                    continue;
                }
                // Need e from head component to tail component.
                let ok = if sub_is_tail {
                    ed.head == v
                } else {
                    ed.tail == v
                };
                if ok {
                    let s = self.slack(e);
                    if best.is_none_or(|(bs, _)| s < bs) {
                        best = Some((s, e));
                    }
                }
            }
        }
        best.map(|(_, e)| e)
    }

    fn exchange(&mut self, f: usize, e: usize) {
        let fe = self.edges[f];
        let sub = if self.lim[fe.tail] < self.lim[fe.head] {
            fe.tail
        } else {
            fe.head
        };
        // Shift the subtree so e becomes tight.
        let ee = self.edges[e];
        let s = self.slack(e);
        let delta = if self.in_subtree(ee.tail, sub) { s } else { -s };
        if delta != 0 {
            for l in self.low[sub]..=self.lim[sub] {
                let v = self.by_lim[l];
                self.rank[v] += delta;
            }
        }
        // Find the lowest common ancestor of e's endpoints in the old tree.
        let mut lca = ee.tail;
        while !(self.in_subtree(ee.head, lca) && self.in_subtree(ee.tail, lca)) {
            let pe = self.parent_edge[lca].expect("lca exists");
            lca = self.other(pe, lca);
        }
        // Swap edges.
        self.in_tree[f] = false;
        self.tree_adj[fe.tail].retain(|&x| x != f);
        self.tree_adj[fe.head].retain(|&x| x != f);
        self.in_tree[e] = true;
        self.tree_adj[ee.tail].push(e);
        self.tree_adj[ee.head].push(e);
        let pe = self.parent_edge[lca];
        let start = self.low[lca];
        self.dfs_range(lca, pe, start, false);
        // Only subtrees on the cycle closed by e changed: the paths from f's two
        // endpoints up to the common ancestor (in the new tree). Update them
        // children first, i.e. in postorder.
        let mut path = Vec::new();
        for end in [fe.tail, fe.head] {
            let mut v = end;
            while v != lca {
                path.push(v);
                let pe = self.parent_edge[v].expect("path to lca");
                v = self.other(pe, v);
            }
        }
        path.push(lca);
        path.sort_unstable_by_key(|&v| self.lim[v]);
        path.dedup();
        for v in path {
            self.update_cut(v);
        }
        #[cfg(debug_assertions)]
        {
            // The incremental update must match a full recomputation.
            let before = self.cut.clone();
            self.dfs_range(lca, pe, start, true);
            for l in self.low[lca]..=self.lim[lca] {
                if let Some(pe) = self.parent_edge[self.by_lim[l]] {
                    assert_eq!(before[pe], self.cut[pe], "incremental cut value");
                }
            }
        }
    }
}

impl Solver<'_> {
    /// Centers subtrees hanging off zero-cut-value tree edges within their slack:
    /// moving them does not change the cost, and centering looks balanced.
    fn balance(&mut self, tree_edges: &[usize]) {
        let mut budget: usize = 4_000_000;
        for &f in tree_edges {
            if !self.in_tree[f] || self.cut[f] != 0 {
                continue;
            }
            let fe = self.edges[f];
            let sub = if self.lim[fe.tail] < self.lim[fe.head] {
                fe.tail
            } else {
                fe.head
            };
            let size = self.lim[sub] - self.low[sub] + 1;
            if size > budget {
                continue;
            }
            budget -= size;
            let (mut lo, mut hi) = (i64::MIN, i64::MAX);
            for l in self.low[sub]..=self.lim[sub] {
                let v = self.by_lim[l];
                for &e in &self.adj[v] {
                    let ed = &self.edges[e];
                    let other = if ed.tail == v { ed.head } else { ed.tail };
                    if self.in_subtree(other, sub) {
                        continue;
                    }
                    let s = self.slack(e);
                    if ed.tail == v {
                        hi = hi.min(s);
                    } else {
                        lo = lo.max(-s);
                    }
                }
            }
            if lo == i64::MIN || hi == i64::MAX || lo >= hi {
                continue;
            }
            let delta = (lo + hi).div_euclid(2);
            if delta != 0 {
                for l in self.low[sub]..=self.lim[sub] {
                    let v = self.by_lim[l];
                    self.rank[v] += delta;
                }
            }
        }
    }
}

/// Solves the problem for all components. `max_iter` bounds the pivots per component.
/// Returns values normalized so that the minimum is zero within each component.
pub fn solve(n: usize, edges: &[Edge], max_iter: usize) -> Vec<i64> {
    solve_with(n, edges, max_iter, false)
}

/// Like `solve`, optionally centering free subtrees afterwards (for x coordinates).
pub fn solve_with(n: usize, edges: &[Edge], max_iter: usize, balance: bool) -> Vec<i64> {
    let mut adj = vec![Vec::new(); n];
    for (i, e) in edges.iter().enumerate() {
        adj[e.tail].push(i);
        if e.head != e.tail {
            adj[e.head].push(i);
        }
    }
    let mut s = Solver {
        edges,
        rank: vec![0; n],
        adj,
        in_tree: vec![false; edges.len()],
        tree_adj: vec![Vec::new(); n],
        cut: vec![0; edges.len()],
        netout: vec![0; n],
        xsub: vec![0; n],
        parent_edge: vec![None; n],
        low: vec![0; n],
        lim: vec![0; n],
        by_lim: vec![0; n],
        search_from: 0,
    };
    for e in edges {
        if e.tail != e.head {
            s.netout[e.tail] += e.weight;
            s.netout[e.head] -= e.weight;
        }
    }
    // Weakly connected components.
    let mut comp_of = vec![usize::MAX; n];
    let mut comps: Vec<Vec<usize>> = Vec::new();
    for root in 0..n {
        if comp_of[root] != usize::MAX {
            continue;
        }
        let c = comps.len();
        comp_of[root] = c;
        let mut members = vec![root];
        let mut i = 0;
        while i < members.len() {
            let v = members[i];
            i += 1;
            for &e in &s.adj[v] {
                let w = s.other(e, v);
                if comp_of[w] == usize::MAX {
                    comp_of[w] = c;
                    members.push(w);
                }
            }
        }
        comps.push(members);
    }
    let mut next_lim = 0;
    for comp in &comps {
        s.init_rank(comp);
        s.feasible_tree(comp);
        let root = comp[0];
        let base = next_lim;
        next_lim = s.dfs_range(root, None, base, true);
        let mut tree_edges: Vec<usize> = Vec::new();
        for &v in comp {
            for &e in &s.adj[v] {
                if edges[e].tail == v {
                    tree_edges.push(e);
                }
            }
        }
        s.search_from = 0;
        let mut iter = 0;
        while iter < max_iter {
            let Some(f) = s.leave_edge(&tree_edges) else {
                break;
            };
            let Some(e) = s.enter_edge(f) else {
                break;
            };
            s.exchange(f, e);
            iter += 1;
        }
        if balance {
            s.balance(&tree_edges);
        }
        let min = comp.iter().map(|&v| s.rank[v]).min().unwrap_or(0);
        for &v in comp {
            s.rank[v] -= min;
        }
    }
    s.rank
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(tail: usize, head: usize, minlen: i64, weight: i64) -> Edge {
        Edge {
            tail,
            head,
            minlen,
            weight,
        }
    }

    fn cost(r: &[i64], edges: &[Edge]) -> i64 {
        edges
            .iter()
            .map(|e| e.weight * (r[e.head] - r[e.tail]))
            .sum()
    }

    #[test]
    fn paper_example() {
        // Figure 2-1 style graph: a->b->c->d->h, a->e->g->h, a->f->g
        let edges = vec![
            e(0, 1, 1, 1),
            e(1, 2, 1, 1),
            e(2, 3, 1, 1),
            e(3, 7, 1, 1),
            e(0, 4, 1, 1),
            e(0, 5, 1, 1),
            e(4, 6, 1, 1),
            e(5, 6, 1, 1),
            e(6, 7, 1, 1),
        ];
        let r = solve(8, &edges, usize::MAX);
        for ed in &edges {
            assert!(r[ed.head] - r[ed.tail] >= ed.minlen);
        }
        assert_eq!(cost(&r, &edges), 10);
    }

    #[test]
    fn pulls_nodes_together() {
        // A long chain and a short edge between the ends: the optimum stretches only the short edge.
        let edges = vec![
            e(0, 1, 1, 1),
            e(1, 2, 1, 1),
            e(2, 3, 1, 1),
            e(0, 3, 1, 5),
            e(4, 3, 1, 1),
        ];
        let r = solve(5, &edges, usize::MAX);
        assert_eq!(r[3] - r[0], 3);
        assert_eq!(r[3] - r[4], 1);
    }

    #[test]
    fn brute_force_agrees() {
        // Small random DAGs: compare against exhaustive search over ranks 0..4.
        let mut seed = 12345u64;
        let mut rnd = |m: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        for _ in 0..200 {
            let n = 5;
            let mut edges = Vec::new();
            for _ in 0..6 {
                let a = rnd(n as u64) as usize;
                let b = rnd(n as u64) as usize;
                if a < b {
                    edges.push(e(a, b, 1, 1 + rnd(3) as i64));
                }
            }
            let r = solve(n, &edges, usize::MAX);
            for ed in &edges {
                assert!(r[ed.head] - r[ed.tail] >= ed.minlen);
            }
            let mut best = i64::MAX;
            for code in 0..5usize.pow(n as u32) {
                let mut rr = vec![0i64; n];
                let mut c = code;
                for x in rr.iter_mut() {
                    *x = (c % 5) as i64;
                    c /= 5;
                }
                if edges
                    .iter()
                    .all(|ed| rr[ed.head] - rr[ed.tail] >= ed.minlen)
                {
                    best = best.min(cost(&rr, &edges));
                }
            }
            assert_eq!(cost(&r, &edges), best, "{edges:?}");
        }
    }
}
