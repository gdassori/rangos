// SPDX-License-Identifier: Apache-2.0
use std::process::ExitCode;

const USAGE: &str = "usage: vw check <file.view>...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") if args.len() > 1 => check(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn check(files: &[String]) -> ExitCode {
    let mut bad = false;
    for f in files {
        let diags = match std::fs::read_to_string(f) {
            Ok(src) => view_core::load(&src).1,
            Err(e) => vec![view_core::Diag::err(1, 1, format!("cannot read: {e}"))],
        };
        for d in diags {
            bad |= !d.warn;
            let sev = if d.warn { "warning" } else { "error" };
            println!("{f}:{}:{}: {sev}: {}", d.line, d.col, d.msg);
        }
    }
    ExitCode::from(bad as u8)
}
