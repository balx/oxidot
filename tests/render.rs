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
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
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
    assert!(files.len() >= 3);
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
