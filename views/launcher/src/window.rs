//! A program in a window of tmux of its own (D08.10, "What Enter does", inside tmux): what
//! the launcher in a popup does with the row that was chosen, in place of the foreground.
//!
//! `tmux new-window` is given an argv, and three things in it are not taken as they are:
//! - an argv of one element is a line for a shell. There is always more than one here: the
//!   window runs this program (`run`), which runs the argv and holds the output of one that
//!   failed or was over at once, as the launcher does on a console;
//! - an element that ends in `;` ends the command, and what follows is another one: `word`;
//! - the name of a window can hold a format, and a format can hold a command: `name`.
use crate::index::Kind;
use crate::job::{self, Ended, Tty};
use crate::state::Request;
use crate::text::{hold, holds, HOLD_UNDER};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Instant;
use view_core::sanitize;

const TMUX: &str = "/usr/bin/tmux";
const NAME_MAX: usize = 24;

/// An element of an argv, as the command line of tmux gives it back: a `;` at its end has a
/// `\` before it.
fn word(s: &str) -> String {
    match s.strip_suffix(';') {
        Some(rest) => format!("{rest}\\;"),
        None => s.to_string(),
    }
}

/// The name of the window: the program's, of letters, digits and what else is no syntax.
fn name(request: &Request) -> String {
    let of = match request.kind {
        kind if kind == Kind::Agent.as_str() || kind == Kind::Shell.as_str() => kind,
        _ => request.key.rsplit('/').next().unwrap_or(""),
    };
    of.chars().take(NAME_MAX).map(|c| if c.is_alphanumeric() || "-_.+".contains(c) { c } else { '_' }).collect()
}

/// The words after `tmux`. `inside`: `$TMUX`, which ends in the number of the session.
fn args(inside: &str, me: &str, request: &Request) -> Vec<String> {
    let mut args = vec!["new-window".to_string()];
    if let Some(n) = inside.rsplit(',').next().filter(|n| n.parse::<u32>().is_ok()) {
        args.extend(["-t".to_string(), format!("${n}:")]);
    }
    args.extend(["-n".to_string(), name(request), "--".to_string()]);
    // A shell holds nothing: its status is that of the last command typed in it.
    if !request.is_shell() {
        args.extend([me.to_string(), "run".to_string(), "--".to_string()]);
    }
    args.extend(request.argv.iter().map(|a| word(a)));
    args
}

/// Opens the window, in the directory this process is in.
pub fn open(request: &Request) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let inside = std::env::var("TMUX").unwrap_or_default();
    let out = Command::new(TMUX).args(args(&inside, &me.to_string_lossy(), request)).stdin(Stdio::null()).output().map_err(|e| format!("cannot run {TMUX}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!("tmux opened no window: {}", sanitize::line(String::from_utf8_lossy(&out.stderr).trim())))
}

/// `os-launcher run -- <argv>`, in that window: the program in its foreground, and its last
/// lines held as on a console. The exit status is the program's.
pub fn run(args: &[String], err: &mut dyn Write) -> u8 {
    let argv = match args {
        [dashes, argv @ ..] if dashes == "--" && !argv.is_empty() => argv,
        _ => {
            let _ = writeln!(err, "usage: os-launcher run -- <argv>");
            return 2;
        }
    };
    let tty = Tty::here();
    tty.end_on_signals(|| {
        let _ = tui_kit::mark_pastes(false);
    });
    let started = Instant::now();
    let mut program = match job::start(argv, &tty) {
        Ok(program) => program,
        Err(e) => {
            let _ = writeln!(err, "cannot run {}: {e}", sanitize::line(&argv[0]));
            hold(127);
            return 127;
        }
    };
    loop {
        match job::wait(&mut program, &tty) {
            // There is no list here to leave a stopped program in: it goes on, as tmux has it
            // for a program that is a window by itself.
            Ended::Stopped => job::resume(&mut program, &tty),
            Ended::Exited(code) => {
                if holds(code, started.elapsed() < HOLD_UNDER, false) {
                    hold(code);
                }
                return code as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(kind: Kind, key: &str, argv: &[&str]) -> Request {
        Request { argv: argv.iter().map(|s| s.to_string()).collect(), kind: kind.as_str(), key: key.to_string(), line: String::new(), then: None }
    }

    #[test]
    fn the_window_runs_the_argv_and_no_shell() {
        let r = request(Kind::Program, "tool", &["/usr/bin/tool", "a b", "c;", "d\\;", ";", "e;f"]);
        let got = args("/tmp/tmux-1000/default,77,3", "/x/os-launcher", &r);
        let want = ["new-window", "-t", "$3:", "-n", "tool", "--", "/x/os-launcher", "run", "--", "/usr/bin/tool", "a b", "c\\;", "d\\\\;", "\\;", "e;f"];
        assert_eq!(got, want);
        // A program without arguments is still more than one element: tmux gives one to a shell.
        let alone = args("", "/x/os-launcher", &request(Kind::Program, "tool", &["/usr/bin/$(id)"]));
        assert_eq!(alone, ["new-window", "-n", "tool", "--", "/x/os-launcher", "run", "--", "/usr/bin/$(id)"]);
        // The login shell by itself is the window.
        assert_eq!(args("", "/x", &request(Kind::System, "shell", &["/bin/any", "-l"])), ["new-window", "-n", "shell", "--", "/bin/any", "-l"]);
    }

    #[test]
    fn the_name_of_the_window_is_the_programs_and_no_format() {
        let named = |kind, key: &str| name(&request(kind, key, &["/x"]));
        assert_eq!(named(Kind::Program, "tmux"), "tmux");
        assert_eq!(named(Kind::Program, "/home/user/.local/bin/x"), "x");
        assert_eq!(named(Kind::System, "power off"), "power_off");
        assert_eq!(named(Kind::Program, "#(touch pwn)"), "__touch_pwn_");
        assert_eq!(named(Kind::Agent, "Ask one"), "agent");
        assert_eq!(named(Kind::Shell, "Run in a shell"), "shell");
        assert_eq!(named(Kind::Program, &"n".repeat(99)).len(), NAME_MAX);
    }

    #[test]
    fn run_needs_an_argv() {
        let mut err = vec![];
        for args in [&[][..], &["--".to_string()][..], &["x".to_string()][..]] {
            assert_eq!(run(args, &mut err), 2);
        }
    }
}
