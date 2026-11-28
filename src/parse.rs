//! DOT language parser (https://graphviz.org/doc/info/lang.html).

use crate::graph::{Attrs, Graph, HTML_MARK, NodeId, SubgraphId};
use std::fmt;

/// A parse error with a 1-based line and column.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.col, self.message
        )
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    /// An identifier, number or string. `html` is set for `<...>` strings.
    Id {
        text: String,
        html: bool,
    },
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Semi,
    Comma,
    Eq,
    Colon,
    Arrow,
    DashDash,
    Eof,
}

impl Tok {
    fn describe(&self) -> String {
        match self {
            Tok::Id { text, .. } => format!("'{text}'"),
            Tok::LBrace => "'{'".into(),
            Tok::RBrace => "'}'".into(),
            Tok::LBracket => "'['".into(),
            Tok::RBracket => "']'".into(),
            Tok::Semi => "';'".into(),
            Tok::Comma => "','".into(),
            Tok::Eq => "'='".into(),
            Tok::Colon => "':'".into(),
            Tok::Arrow => "'->'".into(),
            Tok::DashDash => "'--'".into(),
            Tok::Eof => "end of input".into(),
        }
    }
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
    col: usize,
}

impl<'a> Lexer<'a> {
    fn err(&self, line: usize, col: usize, message: impl Into<String>) -> ParseError {
        ParseError {
            line,
            col,
            message: message.into(),
        }
    }

    fn peek_byte(&self, off: usize) -> Option<u8> {
        self.src.get(self.pos + off).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let c = self.src.get(self.pos).copied()?;
        self.pos += 1;
        if c == b'\n' {
            self.line += 1;
            self.col = 1;
        } else if c & 0xC0 != 0x80 {
            self.col += 1;
        }
        Some(c)
    }

    fn skip_space(&mut self) -> Result<(), ParseError> {
        loop {
            match self.peek_byte(0) {
                Some(c) if c.is_ascii_whitespace() => {
                    self.bump();
                }
                Some(b'/') if self.peek_byte(1) == Some(b'/') => {
                    while !matches!(self.peek_byte(0), None | Some(b'\n')) {
                        self.bump();
                    }
                }
                Some(b'/') if self.peek_byte(1) == Some(b'*') => {
                    let (l, c) = (self.line, self.col);
                    self.bump();
                    self.bump();
                    loop {
                        match self.bump() {
                            None => return Err(self.err(l, c, "unterminated comment")),
                            Some(b'*') if self.peek_byte(0) == Some(b'/') => {
                                self.bump();
                                break;
                            }
                            _ => {}
                        }
                    }
                }
                // C preprocessor output lines: '#' at the start of a line.
                Some(b'#') if self.col == 1 => {
                    while !matches!(self.peek_byte(0), None | Some(b'\n')) {
                        self.bump();
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn text(&self, start: usize) -> String {
        String::from_utf8_lossy(&self.src[start..self.pos]).into_owned()
    }

    fn next(&mut self) -> Result<(Tok, usize, usize), ParseError> {
        self.skip_space()?;
        let (line, col) = (self.line, self.col);
        let Some(c) = self.peek_byte(0) else {
            return Ok((Tok::Eof, line, col));
        };
        let simple = match c {
            b'{' => Some(Tok::LBrace),
            b'}' => Some(Tok::RBrace),
            b'[' => Some(Tok::LBracket),
            b']' => Some(Tok::RBracket),
            b';' => Some(Tok::Semi),
            b',' => Some(Tok::Comma),
            b'=' => Some(Tok::Eq),
            b':' => Some(Tok::Colon),
            _ => None,
        };
        if let Some(t) = simple {
            self.bump();
            return Ok((t, line, col));
        }
        if c == b'-' && self.peek_byte(1) == Some(b'>') {
            self.bump();
            self.bump();
            return Ok((Tok::Arrow, line, col));
        }
        if c == b'-' && self.peek_byte(1) == Some(b'-') {
            self.bump();
            self.bump();
            return Ok((Tok::DashDash, line, col));
        }
        if c == b'"' {
            let mut s = self.quoted(line, col)?;
            // String concatenation: "a" + "b"
            loop {
                let save = (self.pos, self.line, self.col);
                self.skip_space()?;
                if self.peek_byte(0) == Some(b'+') {
                    self.bump();
                    self.skip_space()?;
                    if self.peek_byte(0) == Some(b'"') {
                        let (l2, c2) = (self.line, self.col);
                        s.push_str(&self.quoted(l2, c2)?);
                        continue;
                    }
                }
                (self.pos, self.line, self.col) = save;
                break;
            }
            return Ok((
                Tok::Id {
                    text: s,
                    html: false,
                },
                line,
                col,
            ));
        }
        if c == b'<' {
            self.bump();
            let start = self.pos;
            let mut depth = 1;
            loop {
                match self.bump() {
                    None => return Err(self.err(line, col, "unterminated HTML string")),
                    Some(b'<') => depth += 1,
                    Some(b'>') => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let text = String::from_utf8_lossy(&self.src[start..self.pos - 1]).into_owned();
            return Ok((Tok::Id { text, html: true }, line, col));
        }
        if c == b'-' || c == b'.' || c.is_ascii_digit() {
            let start = self.pos;
            self.bump();
            while matches!(self.peek_byte(0), Some(b'0'..=b'9' | b'.')) {
                self.bump();
            }
            if self.pos == start + 1 && (c == b'-' || c == b'.') {
                return Err(self.err(line, col, format!("unexpected character '{}'", c as char)));
            }
            return Ok((
                Tok::Id {
                    text: self.text(start),
                    html: false,
                },
                line,
                col,
            ));
        }
        if c == b'_' || c.is_ascii_alphabetic() || c >= 0x80 {
            let start = self.pos;
            while matches!(self.peek_byte(0), Some(b) if b == b'_' || b.is_ascii_alphanumeric() || b >= 0x80)
            {
                self.bump();
            }
            return Ok((
                Tok::Id {
                    text: self.text(start),
                    html: false,
                },
                line,
                col,
            ));
        }
        let ch = std::str::from_utf8(&self.src[self.pos..])
            .ok()
            .and_then(|s| s.chars().next())
            .unwrap_or(c as char);
        Err(self.err(line, col, format!("unexpected character '{ch}'")))
    }

    fn quoted(&mut self, line: usize, col: usize) -> Result<String, ParseError> {
        self.bump();
        let mut out = Vec::new();
        loop {
            match self.bump() {
                None => return Err(self.err(line, col, "unterminated string")),
                Some(b'"') => break,
                Some(b'\\') => match self.peek_byte(0) {
                    Some(b'"') => {
                        self.bump();
                        out.push(b'"');
                    }
                    Some(b'\n') => {
                        self.bump();
                    }
                    Some(b'\r') if self.peek_byte(1) == Some(b'\n') => {
                        self.bump();
                        self.bump();
                    }
                    _ => out.push(b'\\'),
                },
                Some(c) => out.push(c),
            }
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

#[derive(Clone)]
struct Scope {
    sub: Option<SubgraphId>,
    node_defaults: Attrs,
    edge_defaults: Attrs,
}

struct Parser<'a> {
    lex: Lexer<'a>,
    tok: Tok,
    line: usize,
    col: usize,
    g: Graph,
    scopes: Vec<Scope>,
    anon: usize,
}

/// One endpoint of an edge statement: a node (with optional port) or a set of nodes.
enum Endpoint {
    Node(NodeId, Option<String>),
    Group(Vec<NodeId>),
}

fn keyword(t: &Tok, kw: &str) -> bool {
    matches!(t, Tok::Id { text, html: false } if text.eq_ignore_ascii_case(kw))
}

impl<'a> Parser<'a> {
    fn advance(&mut self) -> Result<Tok, ParseError> {
        let (t, l, c) = self.lex.next()?;
        let old = std::mem::replace(&mut self.tok, t);
        self.line = l;
        self.col = c;
        Ok(old)
    }

    fn unexpected(&self, expected: &str) -> ParseError {
        ParseError {
            line: self.line,
            col: self.col,
            message: format!(
                "syntax error: expected {expected}, found {}",
                self.tok.describe()
            ),
        }
    }

    fn expect(&mut self, t: Tok, what: &str) -> Result<(), ParseError> {
        if self.tok == t {
            self.advance()?;
            Ok(())
        } else {
            Err(self.unexpected(what))
        }
    }

    fn id(&mut self) -> Result<String, ParseError> {
        match &self.tok {
            Tok::Id { .. } => match self.advance()? {
                Tok::Id { text, html } => Ok(if html {
                    format!("{HTML_MARK}{text}")
                } else {
                    text
                }),
                _ => unreachable!(),
            },
            _ => Err(self.unexpected("an identifier")),
        }
    }

    fn scope(&self) -> &Scope {
        self.scopes.last().expect("scope")
    }

    fn graph(&mut self) -> Result<Option<Graph>, ParseError> {
        if self.tok == Tok::Eof {
            return Ok(None);
        }
        let mut strict = false;
        if keyword(&self.tok, "strict") {
            strict = true;
            self.advance()?;
        }
        let directed = if keyword(&self.tok, "digraph") {
            true
        } else if keyword(&self.tok, "graph") {
            false
        } else {
            return Err(self.unexpected("'graph' or 'digraph'"));
        };
        self.advance()?;
        let name = if matches!(self.tok, Tok::Id { .. }) {
            self.id()?
        } else {
            String::new()
        };
        self.expect(Tok::LBrace, "'{'")?;
        self.g = Graph::new();
        self.g.name = name;
        self.g.directed = directed;
        self.g.strict = strict;
        self.scopes = vec![Scope {
            sub: None,
            node_defaults: Attrs::default(),
            edge_defaults: Attrs::default(),
        }];
        self.stmt_list()?;
        self.expect(Tok::RBrace, "'}'")?;
        Ok(Some(std::mem::take(&mut self.g)))
    }

    fn stmt_list(&mut self) -> Result<(), ParseError> {
        while !matches!(self.tok, Tok::RBrace | Tok::Eof) {
            self.stmt()?;
            if self.tok == Tok::Semi {
                self.advance()?;
            }
        }
        Ok(())
    }

    fn attr_list(&mut self) -> Result<Attrs, ParseError> {
        let mut attrs = Attrs::default();
        while self.tok == Tok::LBracket {
            self.advance()?;
            while self.tok != Tok::RBracket {
                let k = self.id()?;
                let v = if self.tok == Tok::Eq {
                    self.advance()?;
                    self.id()?
                } else {
                    "true".to_string()
                };
                attrs.set(&k, &v);
                if matches!(self.tok, Tok::Comma | Tok::Semi) {
                    self.advance()?;
                }
            }
            self.advance()?;
        }
        Ok(attrs)
    }

    fn set_graph_attr(&mut self, k: &str, v: &str) {
        match self.scope().sub {
            Some(s) => self.g.subgraphs[s].attrs.set(k, v),
            None => self.g.attrs.set(k, v),
        }
    }

    fn stmt(&mut self) -> Result<(), ParseError> {
        for (kw, which) in [("graph", 0), ("node", 1), ("edge", 2)] {
            if keyword(&self.tok, kw) {
                self.advance()?;
                let attrs = self.attr_list()?;
                let scope = self.scopes.last_mut().expect("scope");
                match which {
                    0 => {
                        for (k, v) in &attrs.0 {
                            self.set_graph_attr(k, v);
                        }
                    }
                    1 => scope.node_defaults.merge(&attrs),
                    _ => scope.edge_defaults.merge(&attrs),
                }
                return Ok(());
            }
        }
        let first = if self.tok == Tok::LBrace || keyword(&self.tok, "subgraph") {
            Endpoint::Group(self.subgraph()?)
        } else {
            let id = self.id()?;
            if self.tok == Tok::Eq {
                self.advance()?;
                let v = self.id()?;
                self.set_graph_attr(&id, &v);
                return Ok(());
            }
            let port = self.port()?;
            let n = self.node(&id);
            Endpoint::Node(n, port)
        };
        if matches!(self.tok, Tok::Arrow | Tok::DashDash) {
            let mut chain = vec![first];
            while matches!(self.tok, Tok::Arrow | Tok::DashDash) {
                self.advance()?;
                if self.tok == Tok::LBrace || keyword(&self.tok, "subgraph") {
                    chain.push(Endpoint::Group(self.subgraph()?));
                } else {
                    let id = self.id()?;
                    let port = self.port()?;
                    let n = self.node(&id);
                    chain.push(Endpoint::Node(n, port));
                }
            }
            let attrs = self.attr_list()?;
            for w in chain.windows(2) {
                self.edges(&w[0], &w[1], &attrs);
            }
        } else if let Endpoint::Node(n, _) = first {
            let attrs = self.attr_list()?;
            self.g.nodes[n].attrs.merge(&attrs);
        }
        Ok(())
    }

    fn port(&mut self) -> Result<Option<String>, ParseError> {
        if self.tok != Tok::Colon {
            return Ok(None);
        }
        self.advance()?;
        let mut p = self.id()?;
        if self.tok == Tok::Colon {
            self.advance()?;
            p.push(':');
            p.push_str(&self.id()?);
        }
        Ok(Some(p))
    }

    fn node(&mut self, name: &str) -> NodeId {
        let defaults = &self.scopes.last().expect("scope").node_defaults;
        let (n, _) = self.g.node_with(name, defaults);
        if let Some(s) = self.scope().sub {
            self.g.add_to_subgraph(s, n);
        }
        n
    }

    fn edges(&mut self, a: &Endpoint, b: &Endpoint, attrs: &Attrs) {
        let expand = |e: &Endpoint| -> Vec<(NodeId, Option<String>)> {
            match e {
                Endpoint::Node(n, p) => vec![(*n, p.clone())],
                Endpoint::Group(v) => v.iter().map(|&n| (n, None)).collect(),
            }
        };
        let mut eattrs = self.scope().edge_defaults.clone();
        eattrs.merge(attrs);
        for (t, tp) in expand(a) {
            for (h, hp) in expand(b) {
                let mut at = eattrs.clone();
                if let Some(p) = &tp {
                    at.set("tailport", p);
                }
                if let Some(p) = &hp {
                    at.set("headport", p);
                }
                if self.g.strict {
                    let undirected = !self.g.directed;
                    if let Some(e) = self.g.edges.iter_mut().find(|e| {
                        (e.tail == t && e.head == h) || (undirected && e.tail == h && e.head == t)
                    }) {
                        e.attrs.merge(&at);
                        continue;
                    }
                }
                let id = self.g.add_edge(t, h);
                self.g.edges[id].attrs = at;
            }
        }
    }

    fn subgraph(&mut self) -> Result<Vec<NodeId>, ParseError> {
        let mut name = None;
        if keyword(&self.tok, "subgraph") {
            self.advance()?;
            if matches!(self.tok, Tok::Id { .. }) {
                name = Some(self.id()?);
            }
        }
        let parent = self.scope().sub;
        let existing = name.as_ref().and_then(|n| {
            self.g
                .subgraphs
                .iter()
                .position(|s| &s.name == n && s.parent == parent)
        });
        if self.tok != Tok::LBrace {
            // `subgraph name` without a body refers to an existing subgraph.
            return match existing {
                Some(s) => Ok(self.g.subgraphs[s].nodes.clone()),
                None => Err(self.unexpected("'{'")),
            };
        }
        self.advance()?;
        let sid = match existing {
            Some(s) => s,
            None => {
                let n = name.unwrap_or_else(|| {
                    self.anon += 1;
                    format!("%{}", self.anon)
                });
                self.g.add_subgraph(&n, parent)
            }
        };
        let mut scope = self.scope().clone();
        scope.sub = Some(sid);
        self.scopes.push(scope);
        self.stmt_list()?;
        self.scopes.pop();
        self.expect(Tok::RBrace, "'}'")?;
        Ok(self.g.subgraphs[sid].nodes.clone())
    }
}

/// Parses every graph in a DOT source string.
pub fn parse_all(src: &str) -> Result<Vec<Graph>, ParseError> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut p = Parser {
        lex: Lexer {
            src: src.as_bytes(),
            pos: 0,
            line: 1,
            col: 1,
        },
        tok: Tok::Eof,
        line: 1,
        col: 1,
        g: Graph::new(),
        scopes: Vec::new(),
        anon: 0,
    };
    p.advance()?;
    let mut out = Vec::new();
    while let Some(g) = p.graph()? {
        out.push(g);
    }
    if out.is_empty() {
        return Err(ParseError {
            line: p.line,
            col: p.col,
            message: "syntax error: empty input, expected 'graph' or 'digraph'".into(),
        });
    }
    Ok(out)
}

/// Parses a single graph (the first one in the source).
pub fn parse(src: &str) -> Result<Graph, ParseError> {
    Ok(parse_all(src)?.swap_remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_graph() {
        let g = parse("digraph G { a -> b -> c [color=red]; b [shape=box] }").unwrap();
        assert_eq!(g.name, "G");
        assert_eq!(g.nodes.len(), 3);
        assert_eq!(g.edges.len(), 2);
        assert_eq!(g.edges[1].attrs.get("color"), Some("red"));
        assert_eq!(g.nodes[1].attrs.get("shape"), Some("box"));
    }

    #[test]
    fn defaults_apply_only_to_new_nodes() {
        let g = parse("digraph { a; node [shape=box]; b; a }").unwrap();
        assert_eq!(g.nodes[0].attrs.get("shape"), None);
        assert_eq!(g.nodes[1].attrs.get("shape"), Some("box"));
    }

    #[test]
    fn subgraph_edges_and_clusters() {
        let g = parse("graph { a -- {b c}; subgraph cluster_x { label=X; d } }").unwrap();
        assert!(!g.directed);
        assert_eq!(g.edges.len(), 2);
        let c = g.subgraphs.iter().find(|s| s.is_cluster()).unwrap();
        assert_eq!(c.attrs.get("label"), Some("X"));
        assert_eq!(c.nodes, vec![3]);
    }

    #[test]
    fn strings_ports_comments_html() {
        let src = "/* c */ digraph { // x\n\"a b\":p1:n -> c:s [label=<<b>hi</b>>]; d [label=\"x\" + \"y\\\"z\"] }";
        let g = parse(src).unwrap();
        assert_eq!(g.nodes[0].name, "a b");
        assert_eq!(g.edges[0].attrs.get("tailport"), Some("p1:n"));
        assert_eq!(g.edges[0].attrs.get("headport"), Some("s"));
        assert_eq!(g.edges[0].attrs.get("label"), Some("\u{1}<b>hi</b>"));
        assert_eq!(g.nodes[2].attrs.get("label"), Some("xy\"z"));
    }

    #[test]
    fn strict_merges_multi_edges() {
        let g = parse("strict digraph { a -> b; a -> b [color=red] }").unwrap();
        assert_eq!(g.edges.len(), 1);
    }

    #[test]
    fn error_has_position() {
        let e = parse("digraph {\n  a -> ;\n}").unwrap_err();
        assert_eq!((e.line, e.col), (2, 8));
        assert!(
            e.message.contains("expected an identifier"),
            "{}",
            e.message
        );
    }

    #[test]
    fn multiple_graphs() {
        assert_eq!(parse_all("graph{a} digraph{b}").unwrap().len(), 2);
    }
}
