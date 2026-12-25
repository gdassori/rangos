//! `rang agent start|check|login` (T06.1; D06.1 and D06.2 of plan/design/06-agent.md).
//!
//! The agent is Claude Code, installed from its vendor's apk repository by `ao claude-code`
//! (`pkg`, `vendor`) and signed in to with the user's own subscription, on the terminal.
//! - `start` installs it first when it is missing - `ao` shows the plan and asks, as for any
//!   package - and then becomes it;
//! - `check` says in one line whether it is installed and whether it is signed in;
//! - `login` runs its own sign-in on the terminal and then `check`.
//!
//! This program never sees a credential: signing in is Claude Code's own exchange between
//! the terminal and the browser, and what it stores (`~/.claude/.credentials.json`, mode
//! 600, D06.2) is never read here. No API key is used: `ANTHROPIC_API_KEY` is taken out of
//! the environment of everything started here (D06.2).
use crate::{sub, vendor};
use std::io::{IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// The one agent there is so far; `rang agent <verb> [claude]` may name it.
const ID: &str = "claude";
const TITLE: &str = "Claude Code";
const PACKAGE: &str = "claude-code";
const AO: &str = "/usr/bin/ao";
const USAGE: &str = "usage: rang agent start [--yes] [claude] [-- <arguments for the agent>...]\n       rang agent [check] [--json] [claude]\n       rang agent login [claude]\n";

/// The agent's program: what the package installs, as `ao` itself checks it.
fn program() -> &'static str {
    vendor::of_package(PACKAGE).map_or("/usr/bin/claude", |v| v.check[0])
}

/// The agent's program with the environment it is given here.
fn agent() -> Command {
    let mut c = Command::new(program());
    c.env_remove("ANTHROPIC_API_KEY");
    c
}

#[derive(Debug, PartialEq, Eq)]
enum Installed {
    No,
    /// What `--version` printed, one line.
    Yes(String),
    /// The program is there and `--version` does not run.
    Broken,
}

/// One line of a program's output made safe to print: the first line, no control
/// characters, cut at 80.
pub fn one_line(out: &[u8]) -> String {
    String::from_utf8_lossy(out).lines().next().unwrap_or("").trim().chars().filter(|c| !c.is_control()).take(80).collect()
}

fn installed() -> Installed {
    if !Path::new(program()).exists() {
        return Installed::No;
    }
    match sub::capture(agent().arg("--version").stderr(Stdio::null()), 4096, Duration::from_secs(60)) {
        Some((true, out)) if !one_line(&out).is_empty() => Installed::Yes(one_line(&out)),
        _ => Installed::Broken,
    }
}

/// True if the agent says somebody is signed in: `claude auth status` exits 0 then, and 1
/// when nobody is. What it prints (the account) is not kept.
fn logged_in() -> bool {
    matches!(sub::capture(agent().args(["auth", "status"]).stderr(Stdio::null()), 0, Duration::from_secs(60)), Some((true, _)))
}

/// `s` as a JSON string.
pub fn json_string(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            c if (c as u32) < 0x20 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

/// The line `check` prints, and its JSON form.
fn report(state: &Installed, logged_in: bool, json: bool) -> String {
    if json {
        let (installed, version) = match state {
            Installed::Yes(v) => (true, json_string(v)),
            _ => (false, "null".to_string()),
        };
        return format!("{{\"agent\":\"{ID}\",\"installed\":{installed},\"version\":{version},\"logged_in\":{logged_in}}}");
    }
    match state {
        Installed::No => format!("{ID}: not installed (install and start it with: rang agent start)"),
        Installed::Broken => format!("{ID}: installed, but `{} --version` does not run", program()),
        Installed::Yes(v) if logged_in => format!("{ID}: {v}; logged in"),
        Installed::Yes(v) => format!("{ID}: {v}; not logged in (log in with: rang agent login)"),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    yes: bool,
    json: bool,
    /// What follows `--`: handed to the agent as it is.
    rest: Vec<String>,
}

/// Parses what follows `start`, `check` or `login`: the flags the verb has, at most one
/// agent id, and for `start` the agent's own arguments after `--`.
fn parse(verb: &str, args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut named = false;
    for (i, w) in args.iter().enumerate() {
        match w.as_str() {
            "--" if verb == "start" => {
                a.rest = args[i + 1..].to_vec();
                break;
            }
            "--yes" | "-y" if verb == "start" => a.yes = true,
            "--json" if verb == "check" => a.json = true,
            _ if w.starts_with('-') => return Err(format!("unknown flag: {}", one_line(w.as_bytes()))),
            ID if !named => named = true,
            _ => return Err(format!("unknown agent: {} (there is one: {ID})", one_line(w.as_bytes()))),
        }
    }
    Ok(a)
}

/// `rang agent ...`. Exit codes: D03.14.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    // Plain `rang agent`, with or without `check`'s flags, is `rang agent check`.
    let (verb, rest) = match args.first().map(String::as_str) {
        Some("--help") => {
            let _ = write!(out, "{USAGE}");
            return 0;
        }
        Some(v @ ("start" | "check" | "login")) => (v, &args[1..]),
        Some(flag) if flag.starts_with('-') => ("check", args),
        None => ("check", args),
        Some(other) => {
            let _ = write!(err, "rang agent: unknown subcommand: {}\n{USAGE}", one_line(other.as_bytes()));
            return 2;
        }
    };
    let a = match parse(verb, rest) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "rang agent {verb}: {e}");
            return 2;
        }
    };
    match verb {
        "start" => start(&a, err),
        "check" => check(&a, out),
        _ => login(out, err),
    }
}

/// `rang agent check`: one line, or one JSON object. 0 if the agent is installed and runs.
fn check(a: &Args, out: &mut dyn Write) -> u8 {
    let state = installed();
    let logged_in = matches!(state, Installed::Yes(_)) && logged_in();
    let _ = writeln!(out, "{}", report(&state, logged_in, a.json));
    u8::from(!matches!(state, Installed::Yes(_)))
}

/// `rang agent start`: installs the agent if it is missing, then becomes it. Everything
/// printed before the agent runs goes to stderr: stdout is the agent's own.
fn start(a: &Args, err: &mut dyn Write) -> u8 {
    match installed() {
        Installed::Yes(_) => {}
        Installed::Broken => {
            let _ = writeln!(err, "rang agent: {}", report(&Installed::Broken, false, false));
            return 1;
        }
        Installed::No => {
            let _ = writeln!(err, "rang agent: {TITLE} is not installed; installing it with: ao {PACKAGE}");
            let _ = err.flush();
            let mut ao = Command::new(AO);
            ao.arg("add");
            if a.yes {
                ao.arg("--yes");
            }
            // ao explains itself, asks, and reports its own failures; its status is passed on.
            match ao.arg("--").arg(PACKAGE).stdout(Stdio::from(std::io::stderr())).status() {
                Ok(s) if s.success() => {}
                Ok(s) => return s.code().and_then(|c| u8::try_from(c).ok()).unwrap_or(1),
                Err(e) => {
                    let _ = writeln!(err, "rang agent: cannot run {AO}: {e}; nothing was changed");
                    return 1;
                }
            }
            if !matches!(installed(), Installed::Yes(_)) {
                let _ = writeln!(err, "rang agent: ao {PACKAGE} succeeded, but `{} --version` does not run", program());
                return 1;
            }
        }
    }
    let _ = err.flush();
    let e = agent().args(&a.rest).exec();
    let _ = writeln!(err, "rang agent: cannot start {}: {e}", program());
    1
}

/// `rang agent login`: the agent's own sign-in with the Claude subscription (it prints an
/// address to open in any browser and reads the code that page gives), then `check`.
fn login(out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if !std::io::stdin().is_terminal() {
        let _ = writeln!(err, "rang agent login: needs a terminal: signing in shows an address to open in a browser and reads the code that page gives; nothing was done");
        return 2;
    }
    let state = installed();
    if !matches!(state, Installed::Yes(_)) {
        let _ = writeln!(err, "rang agent login: {}", report(&state, false, false));
        return 1;
    }
    let signed_in = agent().args(["auth", "login", "--claudeai"]).status().map(|s| s.success()).unwrap_or(false);
    let logged_in = logged_in();
    let _ = writeln!(out, "{}", report(&state, logged_in, false));
    u8::from(!(signed_in && logged_in))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn run_captured(v: &[&str]) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&args(v), &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn the_program_is_the_one_ao_checks_after_the_install() {
        assert_eq!(program(), "/usr/bin/claude");
        assert!(vendor::of_package(PACKAGE).is_some());
    }

    #[test]
    fn start_takes_yes_one_agent_and_the_agents_own_arguments() {
        assert_eq!(parse("start", &args(&[])).unwrap(), Args::default());
        let a = parse("start", &args(&["--yes", "claude", "--", "--version", "--yes", "--"])).unwrap();
        assert_eq!(a, Args { yes: true, json: false, rest: args(&["--version", "--yes", "--"]) });
        assert!(parse("start", &args(&["-y"])).unwrap().yes);
        assert_eq!(parse("start", &args(&["--json"])).unwrap_err(), "unknown flag: --json");
        assert_eq!(parse("start", &args(&["--version"])).unwrap_err(), "unknown flag: --version");
        assert_eq!(parse("start", &args(&["smith"])).unwrap_err(), "unknown agent: smith (there is one: claude)");
        assert_eq!(parse("start", &args(&["claude", "claude"])).unwrap_err(), "unknown agent: claude (there is one: claude)");
    }

    #[test]
    fn check_and_login_take_their_own_flags_only() {
        assert!(parse("check", &args(&["--json", "claude"])).unwrap().json);
        assert_eq!(parse("check", &args(&["--yes"])).unwrap_err(), "unknown flag: --yes");
        assert_eq!(parse("check", &args(&["--", "x"])).unwrap_err(), "unknown flag: --");
        assert_eq!(parse("login", &args(&["claude"])).unwrap(), Args::default());
        assert_eq!(parse("login", &args(&["--json"])).unwrap_err(), "unknown flag: --json");
        assert_eq!(parse("login", &args(&["--yes"])).unwrap_err(), "unknown flag: --yes");
    }

    #[test]
    fn usage_errors_exit_2_and_help_exits_0() {
        let (code, out, err) = run_captured(&["--help"]);
        assert_eq!((code, out.as_str(), err.as_str()), (0, USAGE, ""));
        let (code, out, err) = run_captured(&["use", "claude"]);
        assert_eq!((code, out.as_str()), (2, ""));
        assert_eq!(err, format!("rang agent: unknown subcommand: use\n{USAGE}"));
        let (code, _, err) = run_captured(&["start", "--bogus"]);
        assert_eq!((code, err.as_str()), (2, "rang agent start: unknown flag: --bogus\n"));
        let (code, _, err) = run_captured(&["check", "smith"]);
        assert_eq!((code, err.as_str()), (2, "rang agent check: unknown agent: smith (there is one: claude)\n"));
        // a flag in first place belongs to `check`
        let (code, _, err) = run_captured(&["--yes"]);
        assert_eq!((code, err.as_str()), (2, "rang agent check: unknown flag: --yes\n"));
    }

    #[test]
    fn the_report_is_one_line_in_every_state() {
        let yes = Installed::Yes("2.1.352 (Claude Code)".to_string());
        assert_eq!(report(&yes, true, false), "claude: 2.1.352 (Claude Code); logged in");
        assert_eq!(report(&yes, false, false), "claude: 2.1.352 (Claude Code); not logged in (log in with: rang agent login)");
        assert_eq!(report(&Installed::No, false, false), "claude: not installed (install and start it with: rang agent start)");
        assert_eq!(report(&Installed::Broken, false, false), "claude: installed, but `/usr/bin/claude --version` does not run");
        assert_eq!(report(&yes, false, true), "{\"agent\":\"claude\",\"installed\":true,\"version\":\"2.1.352 (Claude Code)\",\"logged_in\":false}");
        assert_eq!(report(&yes, true, true), "{\"agent\":\"claude\",\"installed\":true,\"version\":\"2.1.352 (Claude Code)\",\"logged_in\":true}");
        assert_eq!(report(&Installed::No, false, true), "{\"agent\":\"claude\",\"installed\":false,\"version\":null,\"logged_in\":false}");
        assert_eq!(report(&Installed::Broken, false, true), "{\"agent\":\"claude\",\"installed\":false,\"version\":null,\"logged_in\":false}");
    }

    #[test]
    fn a_version_line_is_one_printable_line() {
        assert_eq!(one_line(b"2.1.352 (Claude Code)\n"), "2.1.352 (Claude Code)");
        assert_eq!(one_line(b"  1.0\x1b[31m\r\nsecond line\n"), "1.0[31m");
        assert_eq!(one_line(b""), "");
        assert_eq!(one_line(&[b'a'; 200]).len(), 80);
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json_string("2.1.352 (Claude Code)"), "\"2.1.352 (Claude Code)\"");
        assert_eq!(json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
