//! A program in a window of its own (D08.10, "What Enter does"): what the launcher in a popup
//! of tmux, and the one on the desktop, do with the row that was chosen, in place of the
//! foreground.
//!
//! On the desktop a text program gets a terminal (`foot -- os-launcher run -- <argv>`) and a
//! graphical one is started by itself. Both are in a session of their own: they do not end
//! with the launcher, and what they say goes to the log of the desktop session.
//!
//! `tmux new-window` is given an argv, and three things in it are not taken as they are:
//! - an argv of one element is a line for a shell. There is always more than one here: the
//!   window runs this program (`run`), which runs the argv and holds the output of one that
//!   failed or was over at once, as the launcher does on a console;
//! - an element that ends in `;` ends the command, and what follows is another one: `word`;
//! - the name of a window can hold a format, and a format can hold a command: `name`.
use crate::ao;
use crate::cli::Setup;
use crate::index::Kind;
use crate::job::{self, Ended, Tty};
use crate::session;
use crate::state::{Request, Then};
use crate::text::{hold, holds, is_report, HOLD_UNDER};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;
use view_core::sanitize;

const TMUX: &str = "/usr/bin/tmux";
pub(crate) const FOOT: &str = "/usr/bin/foot";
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

/// Starts the argv and does not wait for it: in a session of its own, without a terminal, with
/// what it says in the log of the desktop session (`session-sway`), next to the history.
pub fn detached(setup: &Setup, argv: &[String]) -> io::Result<()> {
    let Some(program) = argv.first() else { return Err(io::Error::other("an empty argv")) };
    let log = setup.history.as_deref().and_then(Path::parent).and_then(Path::parent).map(|state| state.join("sway.log"));
    let said = || log.as_ref().and_then(|log| OpenOptions::new().append(true).open(log).ok()).map_or_else(Stdio::null, Stdio::from);
    let mut cmd = Command::new(program);
    cmd.args(&argv[1..]).stdin(Stdio::null()).stdout(said()).stderr(said());
    // Of the terminal the launcher is in, which is not the program's.
    cmd.env_remove("TERM").env_remove("COLORTERM");
    // SAFETY: the closure runs in the child between fork and exec and makes only
    // async-signal-safe system calls.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            // What the launcher ignores (`Tty::here`), a program gets as it was by default.
            libc::signal(libc::SIGTTOU, libc::SIG_DFL);
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The argv of a terminal window that runs the request, and after an install the command it
/// was for.
fn in_foot(me: &str, request: &Request) -> Vec<String> {
    let mut argv: Vec<String> = [FOOT, "--"].map(String::from).into();
    if !request.is_shell() {
        argv.extend([me.to_string(), "run".to_string()]);
        if let Some(then) = &request.then {
            argv.extend(["--then".to_string(), then.line.clone(), request.argv.len().to_string()]);
        }
        argv.push("--".to_string());
    }
    argv.extend(request.argv.iter().cloned());
    argv.extend(request.then.iter().flat_map(|then| then.words.iter().cloned()));
    argv
}

/// Opens that window on the desktop.
pub fn terminal(setup: &Setup, request: &Request) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    detached(setup, &in_foot(&me.to_string_lossy(), request)).map_err(|e| format!("cannot run {FOOT}: {e}"))
}

/// The words of `os-launcher run`: the argv, and what runs after it when it ends well.
fn parse(args: &[String]) -> Option<(&[String], Option<Then>)> {
    let (argv, then) = match args {
        [dashes, argv @ ..] if dashes == "--" => (argv, None),
        [flag, line, n, dashes, words @ ..] if flag == "--then" && dashes == "--" => {
            let (argv, then) = words.split_at_checked(n.parse().ok()?)?;
            (argv, Some(Then { words: then.to_vec(), line: line.clone() }))
        }
        _ => return None,
    };
    (!argv.is_empty() && then.as_ref().is_none_or(|t| !t.words.is_empty())).then_some((argv, then))
}

/// `os-launcher run -- <argv>`, in that window: the program in its foreground, and its last
/// lines held as on a console. With `--then <line> <n>` the first n words are an install, and
/// the others the command it is for. The exit status is the program's.
pub fn run(args: &[String], setup: &Setup, err: &mut dyn Write) -> u8 {
    let Some((argv, then)) = parse(args) else {
        let _ = writeln!(err, "usage: os-launcher run [--then <line> <n>] -- <argv>");
        return 2;
    };
    let tty = Tty::here();
    tty.end_on_signals(|| {
        let _ = tui_kit::mark_pastes(false);
    });
    let code = foreground(argv, &tty, then.is_some(), err);
    let (0, Some(then)) = (code, then) else { return code };
    let index = setup.at_now().index();
    match ao::installed(&index, &then.words, &mut |name| ao::ask(&index, name)) {
        Ok(argv) => {
            session::record(setup, &then.request(argv.clone()));
            foreground(&argv, &tty, false, err)
        }
        Err(why) => {
            let _ = writeln!(err, "{}", sanitize::line(&why));
            hold(1);
            1
        }
    }
}

/// The program, waited for. `more`: something comes after it, so that one that ended well
/// holds nothing.
fn foreground(argv: &[String], tty: &Tty, more: bool, err: &mut dyn Write) -> u8 {
    let started = Instant::now();
    let mut program = match job::start(argv, tty) {
        Ok(program) => program,
        Err(e) => {
            let _ = writeln!(err, "cannot run {}: {e}", sanitize::line(&argv[0]));
            hold(127);
            return 127;
        }
    };
    loop {
        match job::wait(&mut program, tty) {
            // There is no list here to leave a stopped program in: it goes on, as tmux has it
            // for a program that is a window by itself.
            Ended::Stopped => job::resume(&mut program, tty),
            Ended::Exited(code) => {
                if holds(code, is_report(argv) || started.elapsed() < HOLD_UNDER, false) && !(more && code == 0) {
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
    fn a_terminal_of_the_desktop_runs_the_argv_and_no_shell() {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let r = request(Kind::Program, "tool", &["/usr/bin/tool", "a b", "$(id);", "--"]);
        assert_eq!(in_foot("/x/os-launcher", &r), [FOOT, "--", "/x/os-launcher", "run", "--", "/usr/bin/tool", "a b", "$(id);", "--"]);
        assert_eq!(in_foot("/x", &request(Kind::System, "shell", &["/bin/any", "-l"])), [FOOT, "--", "/bin/any", "-l"]);
        // An install, then the command: what is read back is what was meant.
        let mut r = request(Kind::Install, "dig", &["/usr/bin/ao", "install", "--", "bind-tools"]);
        let then = Then { words: words(&["dig", "+short", "a; b"]), line: "dig +short 'a; b'".into() };
        r.then = Some(then.clone());
        let argv = in_foot("/x/os-launcher", &r);
        assert_eq!(argv[..4], [FOOT, "--", "/x/os-launcher", "run"]);
        assert_eq!(parse(&argv[4..]), Some((&r.argv[..], Some(then))));
    }

    #[test]
    fn run_needs_an_argv() {
        let mut err = vec![];
        for args in [&[][..], &["--"], &["x"], &["--then", "l", "1", "--", "a"], &["--then", "l", "9", "--", "a"], &["--then", "l", "0", "--", "a"]] {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            assert_eq!(run(&args, &Setup::default(), &mut err), 2, "{args:?}");
        }
    }

    /// Not a test: what the next one starts, this binary again. It says the words after its own
    /// name, the terminal it was told, and whether its session is its own.
    #[test]
    fn says_what_it_got() {
        // SAFETY: a system call about this process, which only reads.
        let lead = if unsafe { libc::getsid(0) } == std::process::id() as libc::pid_t { "leader" } else { "" };
        let words: Vec<String> = std::env::args().skip_while(|a| a != ME).skip(1).collect();
        println!("got {words:?} {:?} {lead}.", std::env::var("TERM").ok());
    }

    const ME: &str = "window::tests::says_what_it_got";

    #[test]
    fn a_detached_program_has_a_session_of_its_own_and_the_words_of_its_argv() {
        let dir = std::env::temp_dir().join(format!("launcher-detached-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("launcher")).unwrap();
        let log = dir.join("sway.log");
        std::fs::write(&log, "").unwrap();
        let setup = Setup { history: Some(dir.join("launcher/history.tsv")), ..Setup::default() };
        let me = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let argv = [&me, "--exact", "--nocapture", ME, "a b", "$(id)"];
        detached(&setup, &argv.map(String::from)).unwrap();
        let end = Instant::now() + std::time::Duration::from_secs(5);
        let mut said = String::new();
        while !said.contains("leader.") && Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(10));
            said = std::fs::read_to_string(&log).unwrap();
        }
        assert!(said.contains(r#"got ["a b", "$(id)"] None leader."#), "{said}");
        assert!(detached(&setup, &["/nonexistent/x".to_string()]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
