mod catalog;
mod install;
mod lint;
mod run;
mod sandbox;
mod tui;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage: vw check <file.view>...\n       {}\n       vw preview [--] <file.view | name>\n       vw list [--match <words>...]\n       {}\n       {}\n       vw cmd check <file.cmd|directory>...\n       {}",
        &run::USAGE["usage: ".len()..],
        &install::USAGE["usage: ".len()..],
        &lint::USAGE["usage: ".len()..],
        &catalog::USAGE["usage: ".len()..]
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") if args.len() > 1 => check(&args[1..]),
        Some("cmd") if args.len() > 2 && args[1] == "check" => cmd_check(&args[2..]),
        Some("run") => match run::parse_args(&args[1..]) {
            Some(o) => ExitCode::from(run::run(&o)),
            None => usage(),
        },
        Some("preview") => match preview_opts(&args[1..]) {
            Some(o) => ExitCode::from(run::run(&o)),
            None => usage(),
        },
        Some("list") => list_views(&args[1..]),
        Some("catalog") => match catalog::main(&args[1..]) {
            Some(code) => ExitCode::from(code),
            None => usage(),
        },
        Some("install") => ExitCode::from(install::install(&args[1..])),
        Some("trust") => ExitCode::from(install::trust(&args[1..])),
        Some("lint") => ExitCode::from(lint::main(&args[1..])),
        _ => usage(),
    }
}

/// A preview is the existing one-shot renderer, never an interactive session.
fn preview_opts(args: &[String]) -> Option<run::Opts> {
    let target = match args {
        [target] if !target.starts_with('-') => target,
        [separator, target] if separator == "--" => target,
        _ => return None,
    };
    Some(run::Opts {
        once: true,
        until: None,
        target: target.clone(),
    })
}

/// List active views without starting their commands.
fn list_views(args: &[String]) -> ExitCode {
    let query = match args {
        [] => String::new(),
        [flag, words @ ..] if flag == "--match" && !words.is_empty() => words.join(" "),
        _ => return usage(),
    };
    let Some(id) = view_core::open::product_id(Path::new("/")) else {
        eprintln!("vw list: product id unavailable");
        return ExitCode::from(2);
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dirs = view_core::library::standard_dirs(&id, home.as_deref());
    for entry in view_core::library::scan(&dirs) {
        if view_core::library::matches(&entry, &query) {
            let origin = if entry.user { "saved" } else { "shipped" };
            println!("{}\t{}\t{origin}", entry.name, view_core::sanitize::line(&entry.title));
        }
    }
    ExitCode::SUCCESS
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

/// The `*.cmd` files of a directory in name order (the order the layers are read in), or
/// the file itself.
fn cmd_files(arg: &str) -> Result<Vec<PathBuf>, String> {
    let p = Path::new(arg);
    if !p.is_dir() {
        return Ok(vec![p.to_path_buf()]);
    }
    // An entry that cannot be read is an error, not a file that is quietly left out.
    let entries: Result<Vec<_>, _> = std::fs::read_dir(p).and_then(|d| d.collect());
    let mut v: Vec<PathBuf> = entries
        .map_err(|e| format!("cannot read: {e}"))?
        .into_iter()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "cmd"))
        .collect();
    v.sort();
    if v.is_empty() {
        return Err("no .cmd files in this directory".into());
    }
    Ok(v)
}

/// `vw cmd check`: the commands DSL (D05.6). All the files named are checked as one set, so
/// a repository declared in one file can be used in another. One `file:line: message` per
/// error; exit 1 if there is any.
fn cmd_check(args: &[String]) -> ExitCode {
    let (mut bad, mut files, mut sources) = (false, vec![], vec![]);
    for a in args {
        match cmd_files(a) {
            Ok(v) => {
                for f in v {
                    match std::fs::read_to_string(&f) {
                        Ok(src) => {
                            files.push(f);
                            sources.push(src);
                        }
                        Err(e) => {
                            bad = true;
                            println!("{}:1: cannot read: {e}", f.display());
                        }
                    }
                }
            }
            Err(e) => {
                bad = true;
                println!("{a}:1: {e}");
            }
        }
    }
    let refs: Vec<&str> = sources.iter().map(String::as_str).collect();
    for (f, diags) in files.iter().zip(view_core::commands::check_set(&refs)) {
        for d in diags {
            bad = true;
            println!("{}:{}: {}", f.display(), d.line, d.msg);
        }
    }
    ExitCode::from(bad as u8)
}
