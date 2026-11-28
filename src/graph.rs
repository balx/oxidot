//! The graph model: what the DOT parser produces and what the layout consumes.
//!
//! Attributes are kept as strings, exactly like DOT. Defaults set with `node [...]`,
//! `edge [...]` and graph attributes are already applied by the parser (or by the
//! builder methods), so every element carries its effective attributes.

/// HTML-like labels (`label=<...>`) are stored with this prefix so they can be told
/// apart from quoted strings that happen to start with `<`.
pub const HTML_MARK: char = '\u{1}';

/// Returns the markup of an HTML-like attribute value, if it is one.
pub fn html_value(v: &str) -> Option<&str> {
    v.strip_prefix(HTML_MARK)
}

/// An ordered attribute list. Later `set` calls overwrite earlier values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attrs(pub Vec<(String, String)>);

impl Attrs {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn set(&mut self, key: &str, value: &str) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value.to_string(),
            None => self.0.push((key.to_string(), value.to_string())),
        }
    }

    /// Sets an HTML-like value, the equivalent of DOT's `key=<markup>`.
    pub fn set_html(&mut self, key: &str, markup: &str) {
        self.set(key, &format!("{HTML_MARK}{markup}"));
    }

    pub fn merge(&mut self, other: &Attrs) {
        for (k, v) in &other.0 {
            self.set(k, v);
        }
    }
}

pub type NodeId = usize;
pub type EdgeId = usize;
pub type SubgraphId = usize;

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub attrs: Attrs,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub tail: NodeId,
    pub head: NodeId,
    pub attrs: Attrs,
}

#[derive(Clone, Debug)]
pub struct Subgraph {
    pub name: String,
    pub attrs: Attrs,
    pub parent: Option<SubgraphId>,
    pub children: Vec<SubgraphId>,
    /// Nodes in this subgraph or any of its descendants, in first-seen order.
    pub nodes: Vec<NodeId>,
}

impl Subgraph {
    /// Clusters are subgraphs whose name starts with "cluster" (or that set `cluster=true`).
    pub fn is_cluster(&self) -> bool {
        self.name.starts_with("cluster")
            || self
                .attrs
                .get("cluster")
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub name: String,
    pub directed: bool,
    pub strict: bool,
    pub attrs: Attrs,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub subgraphs: Vec<Subgraph>,
    /// Top-level subgraphs.
    pub roots: Vec<SubgraphId>,
    index: std::collections::HashMap<String, NodeId>,
    members: std::collections::HashSet<(SubgraphId, NodeId)>,
}

impl Graph {
    /// An empty directed graph (`digraph`).
    pub fn new() -> Self {
        Graph {
            directed: true,
            ..Default::default()
        }
    }

    pub fn find_node(&self, name: &str) -> Option<NodeId> {
        self.index.get(name).copied()
    }

    /// Returns the existing node with this name, or creates it with `defaults`.
    pub fn node_with(&mut self, name: &str, defaults: &Attrs) -> (NodeId, bool) {
        if let Some(&id) = self.index.get(name) {
            return (id, false);
        }
        let id = self.nodes.len();
        self.nodes.push(Node {
            name: name.to_string(),
            attrs: defaults.clone(),
        });
        self.index.insert(name.to_string(), id);
        (id, true)
    }

    /// Returns the node with this name, creating it if needed.
    pub fn add_node(&mut self, name: &str) -> NodeId {
        self.node_with(name, &Attrs::default()).0
    }

    pub fn add_edge(&mut self, tail: NodeId, head: NodeId) -> EdgeId {
        self.edges.push(Edge {
            tail,
            head,
            attrs: Attrs::default(),
        });
        self.edges.len() - 1
    }

    /// Adds a subgraph (a cluster if the name starts with "cluster") under `parent`.
    /// It starts with a copy of the parent's graph attributes, as in DOT.
    pub fn add_subgraph(&mut self, name: &str, parent: Option<SubgraphId>) -> SubgraphId {
        let attrs = match parent {
            Some(p) => self.subgraphs[p].attrs.clone(),
            None => self.attrs.clone(),
        };
        let id = self.subgraphs.len();
        self.subgraphs.push(Subgraph {
            name: name.to_string(),
            attrs,
            parent,
            children: Vec::new(),
            nodes: Vec::new(),
        });
        match parent {
            Some(p) => self.subgraphs[p].children.push(id),
            None => self.roots.push(id),
        }
        id
    }

    /// Puts `node` into subgraph `sg` (and all its ancestors).
    pub fn add_to_subgraph(&mut self, sg: SubgraphId, node: NodeId) {
        let mut cur = Some(sg);
        while let Some(s) = cur {
            if !self.members.insert((s, node)) {
                break;
            }
            self.subgraphs[s].nodes.push(node);
            cur = self.subgraphs[s].parent;
        }
    }

    pub fn set_node_attr(&mut self, n: NodeId, key: &str, value: &str) {
        self.nodes[n].attrs.set(key, value);
    }

    pub fn set_edge_attr(&mut self, e: EdgeId, key: &str, value: &str) {
        self.edges[e].attrs.set(key, value);
    }

    pub fn set_graph_attr(&mut self, key: &str, value: &str) {
        self.attrs.set(key, value);
    }

    pub fn set_subgraph_attr(&mut self, s: SubgraphId, key: &str, value: &str) {
        self.subgraphs[s].attrs.set(key, value);
    }
}

fn quote(s: &str) -> String {
    if let Some(m) = html_value(s) {
        return format!("<{m}>");
    }
    let mut o = String::from("\"");
    for c in s.chars() {
        if c == '"' {
            o.push('\\');
        }
        o.push(c);
    }
    o.push('"');
    o
}

fn attr_list(a: &Attrs) -> String {
    let parts: Vec<String> =
        a.0.iter()
            .map(|(k, v)| format!("{}={}", quote(k), quote(v)))
            .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!(" [{}]", parts.join(", "))
    }
}

impl Graph {
    /// Writes the graph back as DOT (attributes as stored, subgraphs nested).
    pub fn to_dot(&self) -> String {
        use std::fmt::Write;
        let mut out = format!(
            "{}{} {} {{\n",
            if self.strict { "strict " } else { "" },
            if self.directed { "digraph" } else { "graph" },
            quote(&self.name)
        );
        for (k, v) in &self.attrs.0 {
            writeln!(out, "  {}={};", quote(k), quote(v)).ok();
        }
        for n in &self.nodes {
            writeln!(out, "  {}{};", quote(&n.name), attr_list(&n.attrs)).ok();
        }
        fn sub(g: &Graph, s: SubgraphId, depth: usize, out: &mut String) {
            let pad = "  ".repeat(depth);
            let sg = &g.subgraphs[s];
            writeln!(out, "{pad}subgraph {} {{", quote(&sg.name)).ok();
            for (k, v) in &sg.attrs.0 {
                writeln!(out, "{pad}  {}={};", quote(k), quote(v)).ok();
            }
            for &n in &sg.nodes {
                writeln!(out, "{pad}  {};", quote(&g.nodes[n].name)).ok();
            }
            for &c in &sg.children {
                sub(g, c, depth + 1, out);
            }
            writeln!(out, "{pad}}}").ok();
        }
        for &r in &self.roots {
            sub(self, r, 1, &mut out);
        }
        let op = if self.directed { "->" } else { "--" };
        for e in &self.edges {
            writeln!(
                out,
                "  {} {op} {}{};",
                quote(&self.nodes[e.tail].name),
                quote(&self.nodes[e.head].name),
                attr_list(&e.attrs)
            )
            .ok();
        }
        out.push_str("}\n");
        out
    }
}
