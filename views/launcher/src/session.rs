//! The launcher itself (`rang launcher` with no verb): the text skin in a terminal that
//! can address the cursor, the plain line prompt everywhere else (D08.10, "A third mode,
//! plain"), and what the two share: starting a program in the foreground and writing the
//! launch to the history.
//!
//! Exit status: 0 the launcher was left (`Esc` in an empty box, the end of the input;
//! with `--home` the row `log out`),
//! 2 usage error, 3 the terminal could not be set up or was lost, `128 + n` ended by
//! signal `n` (SIGTERM, SIGHUP, SIGINT: `job::Tty::end_on_signals`).
use crate::cli::{self, Setup, USAGE};
use crate::history::{self, Launch};
use crate::index::Kind;
use crate::state::Request;
use crate::{plain, text};
use std::io::{IsTerminal, Write};
use std::path::PathBuf;

/// The flags of `rang launcher`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Opts {
    /// The line prompt, whatever the terminal is.
    pub plain: bool,
    /// Say what would run; run nothing and record nothing.
    pub dry_run: bool,
    /// On leaving, print to standard error how long the first frame took.
    pub timings: bool,
    /// The launcher is the first screen of its console: `Esc` in an empty box leaves nothing.
    pub home: bool,
    /// In a popup of tmux: a program gets a window of its own, and the popup is over.
    pub popup: bool,
    /// In a window of the desktop that is only for it (`resident`): a program gets a window of
    /// its own, and this one is over.
    pub window: bool,
    /// Files whose text is shown above the box, while they are there.
    pub notices: Vec<PathBuf>,
}

pub fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts::default();
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--notice" => o.notices.push(args.next().map(PathBuf::from).ok_or("--notice: the name of a file is missing")?),
            "--plain" => o.plain = true,
            "--dry-run" => o.dry_run = true,
            "--print-timings" => o.timings = true,
            "--home" => o.home = true,
            "--popup" => o.popup = true,
            "--window" => o.window = true,
            other if other.starts_with('-') => return Err(format!("unknown flag: {other}")),
            other => return Err(format!("unexpected argument: {other} (the line is typed, not given)")),
        }
    }
    Ok(o)
}

/// Write a launch to the history of this user. Not being able to is not an error of the
/// launch: the home of a live session may not be writable.
pub fn record(setup: &Setup, request: &Request) {
    // What is said to the agent, and which secret was used, are not the launcher's to keep
    // (D08.10, "Security").
    if Kind::is_private(request.kind) {
        return;
    }
    if let (Some(path), false) = (&setup.history, request.line.is_empty()) {
        let launch = Launch { time: cli::now(), kind: request.kind.to_string(), key: request.key.clone(), line: request.line.clone() };
        let _ = history::append(path, &launch);
    }
}

/// The launcher, on the standard input and output of this process.
pub fn run(args: &[String], setup: &Setup, err: &mut dyn Write) -> u8 {
    let opts = match parse(args) {
        Ok(o) => o,
        Err(e) => {
            let _ = writeln!(err, "rang launcher: {e}");
            let _ = write!(err, "{USAGE}");
            return 2;
        }
    };
    if opts.popup && std::env::var_os("TMUX").is_none() {
        let _ = writeln!(err, "rang launcher: --popup is for the popup of a tmux, and this is not one");
        return 2;
    }
    let term = std::env::var("TERM").unwrap_or_default();
    let full_screen = std::io::stdin().is_terminal() && std::io::stdout().is_terminal() && !term.is_empty() && term != "dumb";
    let plain = opts.plain || !full_screen;
    if opts.popup && plain {
        // The line prompt runs a program in the foreground, and the popup would be its window.
        let _ = writeln!(err, "rang launcher: --popup needs a terminal that can place the cursor, and no --plain");
        return 2;
    }
    if plain {
        plain::run_on_stdio(&opts, setup)
    } else {
        text::run(&opts, setup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flags() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(parse(&[]), Ok(Opts::default()));
        assert_eq!(parse(&args(&["--plain", "--dry-run", "--print-timings", "--home"])), Ok(Opts { plain: true, dry_run: true, timings: true, home: true, ..Opts::default() }));
        assert_eq!(parse(&args(&["--popup"])), Ok(Opts { popup: true, ..Opts::default() }));
        assert_eq!(parse(&args(&["--home", "--notice", "/a", "--notice", "b c"])), Ok(Opts { home: true, notices: vec!["/a".into(), "b c".into()], ..Opts::default() }));
        assert_eq!(parse(&args(&["--notice"])), Err("--notice: the name of a file is missing".to_string()));
        assert_eq!(parse(&args(&["--plain", "--bogus"])), Err("unknown flag: --bogus".to_string()));
        assert_eq!(parse(&args(&["--plain", "tm"])), Err("unexpected argument: tm (the line is typed, not given)".to_string()));
    }
}
