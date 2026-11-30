//! End-to-end checks: every test graph renders, the CLI behaves like dot, and
//! errors point at the right place.

use std::io::Write;
use std::process::{Command, Stdio};

fn graphs() -> Vec<std::path::PathBuf> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/graphs");
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "gv"))
        .collect();
    v.sort();
    v
}

fn run(args: &[&str], stdin: &str) -> (String, String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxidot"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // oxidot may exit without reading its input (e.g. an unknown -T format,
    // like dot), so the write can race with its exit. A broken pipe then is
    // expected; the exit status and output below are what the tests check.
    if let Err(e) = child.stdin.take().unwrap().write_all(stdin.as_bytes()) {
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "{e}");
    }
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
        out.status.success(),
    )
}

#[test]
fn all_test_graphs_render() {
    let files = graphs();
    assert!(files.len() >= 8);
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        let g = oxidot::parse(&src).unwrap();
        let svg = oxidot::render_svg(&src).unwrap();
        assert!(svg.starts_with("<?xml"), "{f:?}");
        assert!(svg.trim_end().ends_with("</svg>"), "{f:?}");
        let visible = g
            .nodes
            .iter()
            .filter(|n| !n.attrs.get("style").is_some_and(|s| s.contains("invis")))
            .count();
        assert_eq!(svg.matches("class=\"node\"").count(), visible, "{f:?}");
        assert!(!svg.contains("NaN") && !svg.contains("inf"), "{f:?}");
        // Deterministic output.
        assert_eq!(svg, oxidot::render_svg(&src).unwrap());
    }
}

#[test]
fn layout_positions_are_sane() {
    for f in graphs() {
        let g = oxidot::parse(&std::fs::read_to_string(&f).unwrap()).unwrap();
        let lay = oxidot::layout(&g);
        for n in &lay.nodes {
            assert!(n.pos.x >= -0.01 && n.pos.y >= -0.01, "{f:?}");
            assert!(
                n.pos.x <= lay.width + 0.01 && n.pos.y <= lay.height + 0.01,
                "{f:?}"
            );
        }
    }
}

#[test]
fn cli_stdin_stdout_and_formats() {
    let (svg, _, ok) = run(&["-Tsvg"], "digraph { a -> b }");
    assert!(ok && svg.contains("<title>a&#45;&gt;b</title>"));
    let (json, _, ok) = run(&["-Tjson"], "digraph { a -> b }");
    assert!(ok && json.contains("\"nodes\"") && json.contains("\"points\""));
    let (plain, _, ok) = run(&["-Tplain", "-Kdot"], "digraph { a -> b }");
    assert!(ok && plain.starts_with("graph 1 ") && plain.ends_with("stop\n"));
    let (_, err, ok) = run(&["-Tpng"], "digraph { a }");
    assert!(!ok && err.contains("not recognized"));
    let (version, _, ok) = run(&["--version"], "");
    assert!(ok && version.starts_with("oxidot "), "{version}");
    let (help, _, ok) = run(&["--help"], "");
    assert!(ok && help.starts_with("Usage: oxidot"), "{help}");
}

#[test]
fn cli_reports_syntax_errors_with_position() {
    let (_, err, ok) = run(&[], "digraph {\n  a -> ;\n}\n");
    assert!(!ok);
    assert!(err.contains("<stdin>:2:8"), "{err}");
    assert!(err.contains("syntax error"), "{err}");
}

#[test]
fn unknown_values_warn_but_render() {
    let (svg, err, ok) = run(&[], "digraph { a [shape=blob color=nosuchcolor] }");
    assert!(ok && svg.contains("class=\"node\""));
    assert!(err.contains("unknown shape blob"), "{err}");
    assert!(err.contains("nosuchcolor is not a known color"), "{err}");
}

#[test]
fn large_graph_lays_out() {
    // A wide layered graph with 3000 nodes (the release benchmarks go to 10k).
    let mut src = String::from("digraph {\n");
    let width = 30;
    for i in 0..3000 {
        for k in 1..=2 {
            let j = ((i / width) + k) * width + (i * 7 + k * 13) % width;
            if j < 3000 {
                src.push_str(&format!("n{i} -> n{j};\n"));
            }
        }
    }
    src.push('}');
    let g = oxidot::parse(&src).unwrap();
    let lay = oxidot::layout(&g);
    assert_eq!(lay.nodes.len(), 3000);
    assert!(lay.edges.iter().all(|e| e.points.len() >= 4));
}

#[test]
fn library_api_builds_graphs() {
    let mut g = oxidot::Graph::new();
    let a = g.add_node("a");
    let b = g.add_node("b");
    g.set_node_attr(a, "shape", "box");
    g.set_node_attr(a, "width", "2");
    let e = g.add_edge(a, b);
    g.set_edge_attr(e, "label", "uses");
    let c = g.add_subgraph("cluster_x", None);
    g.add_to_subgraph(c, b);
    let lay = oxidot::layout(&g);
    assert!((lay.nodes[a].width - 144.0).abs() < 1e-9);
    assert!(lay.nodes[a].pos.y < lay.nodes[b].pos.y);
    assert!(lay.edges[e].label.is_some());
    assert_eq!(lay.clusters.len(), 1);
    let r = lay.clusters[0].rect;
    let p = lay.nodes[b].pos;
    assert!(r.x < p.x && p.x < r.x + r.width && r.y < p.y && p.y < r.y + r.height);
}

fn bez(c: &[oxidot::layout::Point], t: f64) -> (f64, f64) {
    let mt = 1.0 - t;
    let (a, b, cc, d) = (mt * mt * mt, 3.0 * mt * mt * t, 3.0 * mt * t * t, t * t * t);
    (
        a * c[0].x + b * c[1].x + cc * c[2].x + d * c[3].x,
        a * c[0].y + b * c[1].y + cc * c[2].y + d * c[3].y,
    )
}

fn samples(pts: &[oxidot::layout::Point]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for seg in pts.windows(4).step_by(3) {
        for k in 0..=24 {
            out.push(bez(seg, k as f64 / 24.0));
        }
    }
    out
}

fn load(name: &str) -> (oxidot::Graph, oxidot::Layout) {
    let path = format!("{}/tests/graphs/{name}", env!("CARGO_MANIFEST_DIR"));
    let g = oxidot::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lay = oxidot::layout(&g);
    (g, lay)
}

#[test]
fn edges_do_not_cross_other_nodes() {
    for f in graphs() {
        let g = oxidot::parse(&std::fs::read_to_string(&f).unwrap()).unwrap();
        let lay = oxidot::layout(&g);
        for (ei, e) in g.edges.iter().enumerate() {
            for (x, y) in samples(&lay.edges[ei].points) {
                for (ni, n) in lay.nodes.iter().enumerate() {
                    if ni == e.tail || ni == e.head || n.width < 8.0 {
                        continue;
                    }
                    // The inner 70% of the node box is inside any shape.
                    let (hw, hh) = (n.width * 0.35, n.height * 0.35);
                    let inside = (x - n.pos.x).abs() < hw && (y - n.pos.y).abs() < hh;
                    assert!(
                        !inside,
                        "{f:?}: edge {ei} crosses node {}",
                        g.nodes[ni].name
                    );
                }
            }
        }
    }
}

#[test]
fn html_cluster_label_respects_fixedsize() {
    // Regression (pumlsvg): FIXEDSIZE/WIDTH was ignored for cluster labels.
    let src = r#"digraph { subgraph cluster_x {
        label=<<TABLE BORDER="0" CELLPADDING="0" CELLSPACING="0"><TR><TD FIXEDSIZE="TRUE" WIDTH="150" HEIGHT="20">a very long text that would be wide</TD></TR></TABLE>>;
        a } }"#;
    let lay = oxidot::layout(&oxidot::parse(src).unwrap());
    let w = lay.clusters[0].rect.width;
    assert!((166.0..200.0).contains(&w), "cluster width {w}");
}

#[test]
fn cluster_margins_keep_siblings_apart() {
    // Regression (pumlsvg): wide labels grew clusters into their siblings.
    let src = r#"digraph {
        subgraph cluster_a { margin=14; label="A rather long cluster title"; a1 -> a2 }
        subgraph cluster_b { margin=14; label="Another long cluster title"; b1 -> b2 }
        x -> a1; x -> b1 }"#;
    let g = oxidot::parse(src).unwrap();
    let lay = oxidot::layout(&g);
    let (a, b) = (lay.clusters[0].rect, lay.clusters[1].rect);
    let disjoint = a.x + a.width <= b.x
        || b.x + b.width <= a.x
        || a.y + a.height <= b.y
        || b.y + b.height <= a.y;
    assert!(disjoint, "{a:?} overlaps {b:?}");
    for (c, members) in [(a, ["a1", "a2"]), (b, ["b1", "b2"])] {
        for m in members {
            let n = &lay.nodes[g.find_node(m).unwrap()];
            assert!(
                n.pos.x - n.width / 2.0 >= c.x + 14.0 - 0.01,
                "{m} too close to its cluster's left side"
            );
            assert!(
                n.pos.x + n.width / 2.0 <= c.x + c.width - 14.0 + 0.01,
                "{m} too close to its cluster's right side"
            );
        }
    }
}

#[test]
fn edge_labels_stay_next_to_their_edge() {
    // Regression (pumlsvg state-composite): labels landed far from the spline.
    let (g, lay) = load("plantuml-state-composite.gv");
    for (ei, el) in lay.edges.iter().enumerate() {
        let Some(l) = &el.label else { continue };
        let pts = samples(&el.points);
        let near = pts
            .iter()
            .map(|&(x, y)| {
                let dx = ((x - l.pos.x).abs() - l.width / 2.0).max(0.0);
                let dy = ((y - l.pos.y).abs() - l.height / 2.0).max(0.0);
                dx.hypot(dy)
            })
            .fold(f64::MAX, f64::min);
        assert!(
            near < 8.0,
            "label of edge {ei} ({:?}) is {near:.1}pt from its edge",
            g.edges[ei].attrs.get("label").map(|_| "html")
        );
    }
}

#[test]
fn short_labelled_edge_stays_short() {
    // Regression (pumlsvg class-showcase): Circle -> Point looped far right.
    let (g, lay) = load("plantuml-class-showcase.gv");
    let e = g
        .edges
        .iter()
        .position(|e| g.nodes[e.tail].name == "e2" && g.nodes[e.head].name == "e4")
        .unwrap();
    let (t, h) = (&lay.nodes[g.edges[e].tail], &lay.nodes[g.edges[e].head]);
    let right = (t.pos.x + t.width / 2.0).max(h.pos.x + h.width / 2.0);
    let left = (t.pos.x - t.width / 2.0).min(h.pos.x - h.width / 2.0);
    for (x, _) in samples(&lay.edges[e].points) {
        assert!(x > left - 5.0 && x < right + 5.0, "edge wanders to x={x}");
    }
}
