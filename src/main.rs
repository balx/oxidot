//! `oxidot`: a command-line replacement for Graphviz `dot`. This first version
//! only knows its name and version; the next steps teach it to read DOT.

use std::process::ExitCode;

const HELP: &str = "Usage: oxidot [-V] [-?]";

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None | Some("-?" | "-h" | "--help") => println!("{HELP}"),
        Some("-V") => eprintln!("oxidot version {} (dot layout)", env!("CARGO_PKG_VERSION")),
        Some("--version") => println!("oxidot {}", env!("CARGO_PKG_VERSION")),
        Some(a) => {
            eprintln!("Error: cannot read graphs yet: {a}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
