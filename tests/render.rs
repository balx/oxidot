//! End-to-end checks: the CLI behaves like dot, and errors point at the right
//! place.

use std::io::Write;
use std::process::{Command, Stdio};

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
fn cli_writes_the_parsed_graph_back() {
    let (out, _, ok) = run(&["-Nshape=box"], "digraph G { a -> b [color=red] }");
    assert!(ok, "{out}");
    assert!(out.contains("\"a\" [\"shape\"=\"box\"];"), "{out}");
    assert!(out.contains("\"a\" -> \"b\" [\"color\"=\"red\"];"), "{out}");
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
