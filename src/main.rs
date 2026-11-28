//! `oxidot`: a command-line replacement for Graphviz `dot`. There is no layout
//! yet, so the only output format is `canon`: the parsed graph written back as
//! DOT, with every default applied to the elements it reaches.

use oxidot::{Graph, parse_all};
use std::io::{Read, Write};
use std::process::ExitCode;

const HELP: &str = "Usage: oxidot [-Tformat] [-Kdot] [-o outfile | -O] [-Gname=value] [-Nname=value] [-Ename=value] [-q] [-V] [files]
Formats: canon (default). Reads stdin when no files are given.";

struct Opts {
    format: String,
    out: Option<String>,
    auto_out: bool,
    quiet: bool,
    gattrs: Vec<(String, String)>,
    nattrs: Vec<(String, String)>,
    eattrs: Vec<(String, String)>,
    files: Vec<String>,
}

fn kv(s: &str) -> (String, String) {
    match s.split_once('=') {
        Some((k, v)) => (k.to_string(), v.to_string()),
        None => (s.to_string(), "true".to_string()),
    }
}

fn parse_args() -> Result<Opts, String> {
    let mut o = Opts {
        format: "canon".into(),
        out: None,
        auto_out: false,
        quiet: false,
        gattrs: Vec::new(),
        nattrs: Vec::new(),
        eattrs: Vec::new(),
        files: Vec::new(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "-" || !a.starts_with('-') {
            o.files.push(a);
            continue;
        }
        let (flag, rest) = a.split_at(2.min(a.len()));
        match flag {
            "-T" => {
                o.format = rest.to_string();
            }
            "-K" => {
                if rest != "dot" {
                    eprintln!("Warning: layout engine '{rest}' is not supported; using dot");
                }
            }
            "-o" => {
                o.out = Some(if rest.is_empty() {
                    args.next().ok_or("-o needs a file name")?
                } else {
                    rest.to_string()
                })
            }
            "-O" => o.auto_out = true,
            "-q" => o.quiet = true,
            "-G" => o.gattrs.push(kv(rest)),
            "-N" => o.nattrs.push(kv(rest)),
            "-E" => o.eattrs.push(kv(rest)),
            "-V" => {
                eprintln!("oxidot version {} (dot layout)", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-?" | "-h" | "--" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            _ if a == "--help" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            _ if a == "--version" => {
                println!("oxidot {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            _ => eprintln!("Warning: ignoring unsupported option {a}"),
        }
    }
    if !matches!(o.format.as_str(), "canon" | "dot" | "gv") {
        return Err(format!(
            "Format: \"{}\" not recognized. Use one of: canon",
            o.format
        ));
    }
    Ok(o)
}

/// Applies the command-line defaults (`-G`, `-N`, `-E`) and writes the graph back.
fn render(g: &mut Graph, o: &Opts) -> String {
    for (k, v) in &o.gattrs {
        g.attrs.set(k, v);
    }
    for n in &mut g.nodes {
        for (k, v) in &o.nattrs {
            if n.attrs.get(k).is_none() {
                n.attrs.set(k, v);
            }
        }
    }
    for e in &mut g.edges {
        for (k, v) in &o.eattrs {
            if e.attrs.get(k).is_none() {
                e.attrs.set(k, v);
            }
        }
    }
    g.to_dot()
}

fn main() -> ExitCode {
    let o = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let inputs: Vec<String> = if o.files.is_empty() {
        vec!["-".into()]
    } else {
        o.files.clone()
    };
    let mut status = ExitCode::SUCCESS;
    let mut combined = String::new();
    for file in &inputs {
        let (name, src) = if file == "-" {
            let mut s = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut s) {
                eprintln!("Error: <stdin>: {e}");
                return ExitCode::FAILURE;
            }
            ("<stdin>".to_string(), s)
        } else {
            match std::fs::read(file) {
                Ok(b) => (file.clone(), String::from_utf8_lossy(&b).into_owned()),
                Err(e) => {
                    eprintln!("Error: {file}: {e}");
                    status = ExitCode::FAILURE;
                    continue;
                }
            }
        };
        let graphs = match parse_all(&src) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("Error: {name}:{}:{}: {}", e.line, e.col, e.message);
                status = ExitCode::FAILURE;
                continue;
            }
        };
        let mut file_out = String::new();
        for mut g in graphs {
            file_out.push_str(&render(&mut g, &o));
        }
        if o.auto_out {
            let base = if file == "-" {
                "noname.gv"
            } else {
                file.as_str()
            };
            let path = format!("{base}.{}", o.format);
            if let Err(e) = std::fs::write(&path, &file_out) {
                eprintln!("Error: {path}: {e}");
                status = ExitCode::FAILURE;
            }
        } else {
            combined.push_str(&file_out);
        }
    }
    if !o.auto_out {
        let res = match &o.out {
            Some(p) => std::fs::write(p, &combined),
            None => std::io::stdout().lock().write_all(combined.as_bytes()),
        };
        if let Err(e) = res {
            eprintln!("Error: {e}");
            return ExitCode::FAILURE;
        }
    }
    status
}
