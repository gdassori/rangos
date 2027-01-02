// SPDX-License-Identifier: Apache-2.0
//! `vw lint --policy`: `check` plus the extra rules for shipped views and the gallery (D07.10).

pub const USAGE: &str = "usage: vw lint --policy <file.view>...";

fn usage() -> u8 {
    eprintln!("{USAGE}");
    2
}

pub fn main(args: &[String]) -> u8 {
    let files = match args.split_first() {
        Some((flag, files)) if flag == "--policy" && !files.is_empty() => files,
        _ => return usage(),
    };
    let mut bad = false;
    for f in files {
        let diags = match std::fs::read_to_string(f) {
            Ok(src) => view_core::policy::lint(&src),
            Err(e) => vec![view_core::Diag::err(1, 1, format!("cannot read: {e}"))],
        };
        for d in diags {
            bad |= !d.warn;
            let sev = if d.warn { "warning" } else { "error" };
            println!(
                "{}:{}:{}: {sev}: {}",
                view_core::sanitize::line(f),
                d.line,
                d.col,
                view_core::sanitize::line(&d.msg)
            );
        }
    }
    bad as u8
}
