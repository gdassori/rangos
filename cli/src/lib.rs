//! Shared subcommand-table dispatcher for the `rang` and `ao` binaries (T03.10).
//! Spec: plan/design/03-base-system.md D03.14, plan/design/00-cross-area.md X16.
//!
//! The dispatcher owns argv parsing, `--help`, the man page and exit codes only.
//! A verb's real logic belongs to the task named in its `task` field; until that
//! task lands, the verb runs as a stub here (prints `{}` for `--json`, otherwise
//! a one-line notice, and exits 0).
use std::io::Write;
use std::process::ExitCode;

pub mod apkver;
pub mod app;
pub mod audit;
pub mod json;

/// One row of a dispatch table.
pub struct Verb {
    pub name: &'static str,
    pub summary: &'static str,
    /// Task id that owns this verb's real implementation, e.g. "T05.2".
    pub task: &'static str,
}

/// A binary's full subcommand table.
pub struct Table {
    pub bin: &'static str,
    pub verbs: &'static [Verb],
}

pub const RANG: Table = Table {
    bin: "rang",
    verbs: &[
        Verb { name: "status", summary: "one-line system status (channel, disk, agent)", task: "T03.10" },
        Verb { name: "doctor", summary: "diagnose common problems and sysroot drift", task: "T03.10" },
        Verb { name: "hw", summary: "hardware report (Wi-Fi, Bluetooth, firmware)", task: "T03.8" },
        Verb { name: "priv", summary: "run one command with elevated privilege", task: "T06.2" },
        Verb { name: "backup", summary: "restic backup init/run/restore", task: "T04.5" },
        Verb { name: "usb", summary: "write and verify an installer image to a USB disk", task: "T11.7" },
        Verb { name: "agent", summary: "manage and run the coding agent (Claude Code, smith)", task: "T06.1" },
        Verb { name: "channel", summary: "switch the update channel (stable/beta)", task: "T11.6" },
        Verb { name: "update", summary: "check, apply or roll back a signed update", task: "T11.6" },
        Verb { name: "rebuild", summary: "rebuild the OS from /data/recipe into a new slot", task: "T02.13" },
        Verb { name: "repo", summary: "add or remove an external apt repository", task: "T05.8" },
        Verb { name: "box", summary: "manage podman/distrobox boxes", task: "T05.3" },
        Verb { name: "sb", summary: "Secure Boot key and revocation management", task: "T11.14" },
        Verb { name: "theme", summary: "switch or inspect the desktop theme and contrast", task: "T08.6" },
        Verb { name: "ui", summary: "adjust UI scale", task: "T08.6" },
        Verb { name: "power", summary: "power profile and suspend control", task: "T03.4" },
        Verb { name: "brightness", summary: "screen brightness control", task: "T03.4" },
        Verb { name: "net", summary: "captive-portal network login helper", task: "T08.5" },
        Verb { name: "clip", summary: "read or write the clipboard", task: "T08.5" },
        Verb { name: "win", summary: "list or act on windows", task: "T08.5" },
        Verb { name: "bug", summary: "file a prefilled hardware/bug report issue", task: "T11.16" },
        Verb { name: "repair", summary: "repair a broken update or ESP", task: "T04.6" },
        Verb { name: "audit", summary: "list installed packages with known security fixes pending", task: "T09.6" },
    ],
};

pub const AO: Table = Table {
    bin: "ao",
    verbs: &[
        Verb { name: "add", summary: "add a package: recipe plus live install (bare-word default)", task: "T05.2" },
        Verb { name: "try", summary: "install a package in RAM only, not persisted", task: "T05.2" },
        Verb { name: "rm", summary: "remove a package", task: "T05.2" },
        Verb { name: "--deb", summary: "install a .deb into the Debian box", task: "T05.3" },
        Verb { name: "--app", summary: "install into the /data apps sysroot", task: "T05.9" },
        Verb { name: "mise", summary: "install a language runtime via mise", task: "T05.7" },
        Verb { name: "search", summary: "search available packages", task: "T05.2" },
        Verb { name: "list", summary: "list installed packages", task: "T05.2" },
        Verb { name: "info", summary: "show package information", task: "T05.2" },
    ],
};

/// Runs one invocation: `args` is argv without the program name.
/// `pkg_fallback`: when true (ao), a first word that matches no verb and is not
/// a flag is a package name and routes to the `add` verb (X16: `ao <pkg>...`).
pub fn run(table: &Table, args: &[String], pkg_fallback: bool) -> ExitCode {
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    ExitCode::from(dispatch(table, args, pkg_fallback, &mut out, &mut err))
}

/// Same as `run`, but returns the raw exit code and writes to the given
/// streams instead of the real stdout/stderr, so tests can inspect both.
fn dispatch(
    table: &Table,
    args: &[String],
    pkg_fallback: bool,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    match args.first().map(String::as_str) {
        Some("--help") => {
            let _ = write!(out, "{}", help_text(table));
            return 0;
        }
        Some("--man") => {
            let _ = write!(out, "{}", man_page(table));
            return 0;
        }
        None => {
            let _ = writeln!(err, "usage: {} <verb> [--json] [args...]", table.bin);
            return 2;
        }
        _ => {}
    }
    let word = args[0].as_str();
    let rest = &args[1..];
    if let Some(v) = table.verbs.iter().find(|v| v.name == word) {
        // T05.9: `--app` graduated from a stub to a real implementation (D05.2); every
        // other verb is still owned by a task that has not landed yet.
        if table.bin == "ao" && v.name == "--app" {
            return app::run_live(rest, out, err);
        }
        // T09.6: `rang audit` is real too (D09.10); `rang audit --help` is its own usage.
        if table.bin == "rang" && v.name == "audit" {
            return audit::run_live(rest, out, err);
        }
        return run_stub(table.bin, v, rest, out, err);
    }
    if word.starts_with('-') {
        let _ = writeln!(err, "{}: unknown flag: {word}", table.bin);
        return 2;
    }
    if pkg_fallback {
        let add = table
            .verbs
            .iter()
            .find(|v| v.name == "add")
            .expect("table has an add verb");
        return run_stub(table.bin, add, args, out, err);
    }
    let _ = writeln!(err, "{}: unknown subcommand: {word}", table.bin);
    2
}

/// Runs one verb as a stub: `--json` prints `{}`, anything else prints a
/// one-line notice to stderr naming the owning task. Both exit 0. An
/// unrecognized flag among `args` is a usage error (exit 2).
fn run_stub(bin: &str, verb: &Verb, args: &[String], out: &mut impl Write, err: &mut impl Write) -> u8 {
    let mut json = false;
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            _ if a.starts_with("--") => {
                let _ = writeln!(err, "{bin}: unknown flag: {a}");
                return 2;
            }
            _ => {} // positional (package names, sub-args): accepted, ignored by the stub
        }
    }
    if json {
        let _ = writeln!(out, "{{}}");
    } else {
        let _ = writeln!(err, "{bin} {}: not implemented yet (owned by {})", verb.name, verb.task);
    }
    0
}

/// `--help` text: at most 25 lines total (usage line plus one per verb).
pub fn help_text(table: &Table) -> String {
    let mut s = format!("usage: {} <verb> [--json] [args...]\n", table.bin);
    for v in table.verbs {
        s += &format!("  {:<10} {}\n", v.name, v.summary);
    }
    s
}

/// The section of rang(1) on `rang audit` (T09.6, D09.10); `rang audit --help` is the short form.
const AUDIT_MAN: &str = "\
.SH AUDIT
.B rang audit
[\\-\\-json] [\\-\\-db \\fIdir\\fR|\\fIfile\\fR|\\fIhttps-url\\fR] [\\-\\-sbom \\fIfile\\fR]
.PP
Lists the installed packages that are below a version with security fixes. The packages
and their versions are read from the apk database of this system; the fixed versions from
the Alpine security database of the installed branch, which names, for each package, the
versions that fixed a vulnerability and the identifiers (CVE) fixed there. A package is
affected when its installed version is lower than a listed one, in apk's own version
ordering. Each affected package is printed with its installed version, the version that
fixes it and the identifiers, one line per fixed version, then one summary line. The
database lists fixed vulnerabilities only: one with no fixed package yet is not in it.
.TP
.B \\-\\-db \\fIsource\\fR
The database: a directory holding main.json and community.json, one such file, or the
https URL of such a directory. Default: https://secdb.alpinelinux.org/\\fIbranch\\fR,
downloaded with wget, never as root (started by root, the download runs as nobody).
Nothing is kept: with no network, give a copy with \\-\\-db.
.TP
.B \\-\\-sbom \\fIfile\\fR
Check the apk packages of a CycloneDX SBOM (the one published with an image) instead of
this system's.
.TP
.B \\-\\-json
One JSON object: branch, source, packages (how many were checked), listed (how many have
an entry in the database), affected (package, installed, origin, fixes: version and ids)
and uncomparable.
.PP
Exit status: 0 no package is affected; 1 at least one is; 2 usage error; 4 no verdict:
the database or the package list could not be read, downloaded or understood, or the
database is of another branch. On 4 nothing is printed on stdout. A listed version that
is not a version cannot be compared: it is a warning on stderr and is counted in the
summary, and does not change the exit status.
";

/// Man page text for `table`: also used by `--man` and to check that the
/// committed `docs/man/*.1` files are up to date (see the tests below).
pub fn man_page(table: &Table) -> String {
    let mut s = String::new();
    s += &format!(".TH {} 1 \"\" \"Rang OS\" \"Rang OS Manual\"\n", table.bin.to_uppercase());
    s += ".SH NAME\n";
    s += &format!("{} \\- Rang OS command\n", table.bin);
    s += ".SH SYNOPSIS\n";
    s += &format!(".B {} \\fIverb\\fR [\\-\\-json] [args...]\n", table.bin);
    s += ".SH VERBS\n";
    for v in table.verbs {
        s += ".TP\n";
        s += &format!(".B {}\n", v.name);
        s += &format!("{} (owned by {}).\n", v.summary, v.task);
    }
    if table.bin == "ao" {
        s += ".SH PACKAGE SHORTHAND\n";
        s += "A bare word that matches no verb and is not a flag is a package name for \\fBao add\\fR: \\(lqao htop\\(rq is short for \\(lqao add htop\\(rq. Only an unrecognized leading flag is a usage error.\n";
    }
    if table.bin == "rang" {
        s += AUDIT_MAN;
    }
    s += ".SH JSON\n";
    s += "Every verb accepts \\-\\-json. A verb not yet implemented by its owning task is a stub: with \\-\\-json it prints {} and exits 0; otherwise it prints a one-line notice to stderr and exits 0.\n";
    s += ".SH EXIT STATUS\n";
    s += "0 ok, 1 the verb's own failure, 2 usage error (unknown subcommand or bad flag), 3 denied.\n";
    if table.bin == "rang" {
        s += "\\fBrang audit\\fR: 0 no package is affected, 1 at least one is, 2 usage error, 4 no verdict.\n";
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_captured(table: &Table, args: &[&str], pkg_fallback: bool) -> (u8, String, String) {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = dispatch(table, &args, pkg_fallback, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn help_fits_budget() {
        assert!(help_text(&RANG).lines().count() <= 25, "rang --help too long");
        assert!(help_text(&AO).lines().count() <= 25, "ao --help too long");
    }

    #[test]
    fn help_exits_zero() {
        let (code, out, _) = run_captured(&RANG, &["--help"], false);
        assert_eq!(code, 0);
        assert!(out.starts_with("usage: rang"));
    }

    #[test]
    fn unknown_subcommand_is_usage_error() {
        let (code, _, err) = run_captured(&RANG, &["nosuchcmd"], false);
        assert_eq!(code, 2);
        assert!(err.contains("nosuchcmd"));
    }

    #[test]
    fn bad_flag_is_usage_error() {
        let (code, _, _) = run_captured(&AO, &["--bogus"], true);
        assert_eq!(code, 2);
    }

    #[test]
    fn stub_json_prints_empty_object() {
        let (code, out, _) = run_captured(&RANG, &["status", "--json"], false);
        assert_eq!(code, 0);
        assert_eq!(out, "{}\n");
    }

    #[test]
    fn stub_without_json_notices_on_stderr() {
        let (code, out, err) = run_captured(&RANG, &["status"], false);
        assert_eq!(code, 0);
        assert!(out.is_empty());
        assert!(err.contains("not implemented yet (owned by T03.10)"));
    }

    #[test]
    fn ao_search_json_is_empty_object() {
        let (code, out, _) = run_captured(&AO, &["search", "--json"], true);
        assert_eq!(code, 0);
        assert_eq!(out, "{}\n");
    }

    #[test]
    fn ao_bare_word_routes_to_add() {
        // "ao nosuchcmd" cannot be a usage error: a bare word is a package name.
        let (code, _, err) = run_captured(&AO, &["nosuchcmd"], true);
        assert_eq!(code, 0);
        assert!(err.contains("ao add: not implemented yet"));
    }

    #[test]
    fn ao_multi_word_package_list_routes_to_add() {
        let (code, _, err) = run_captured(&AO, &["htop", "vim"], true);
        assert_eq!(code, 0);
        assert!(err.contains("ao add:"));
    }

    #[test]
    fn audit_is_dispatched_to_its_own_code() {
        // `rang audit --help` is the verb's usage, not the stub's "unknown flag".
        let (code, out, _) = run_captured(&RANG, &["audit", "--help"], false);
        assert_eq!(code, 0);
        assert_eq!(out, audit::HELP);
        let (code, out, err) = run_captured(&RANG, &["audit", "--bogus"], false);
        assert_eq!(code, 2);
        assert!(out.is_empty());
        assert!(err.contains("rang audit: unknown flag: --bogus"));
        // A database that is not there: no verdict (4), never the stub's exit 0.
        let (code, out, err) = run_captured(&RANG, &["audit", "--db", "/nonexistent/secdb.json"], false);
        assert_eq!(code, audit::EXIT_NO_VERDICT);
        assert!(out.is_empty());
        assert!(err.contains("no verdict"));
        // The verb is in the help and in the man page, with its exit codes.
        assert!(help_text(&RANG).contains("\n  audit "));
        let man = man_page(&RANG);
        assert!(man.contains(".SH AUDIT\n") && man.contains("4 no verdict"));
        assert!(!man_page(&AO).contains("AUDIT"));
    }

    #[test]
    fn man_pages_up_to_date() {
        assert_eq!(man_page(&RANG), include_str!("../../docs/man/rang.1"));
        assert_eq!(man_page(&AO), include_str!("../../docs/man/ao.1"));
    }
}
