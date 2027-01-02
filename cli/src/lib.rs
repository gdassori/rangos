//! Shared subcommand-table dispatcher for the `rang` and `ao` binaries (T03.10).
//! Spec: plan/design/03-base-system.md D03.14, plan/design/00-cross-area.md X16.
//!
//! The dispatcher owns argv parsing, `--help` (the binary's, and the one line of
//! `<verb> --help`), the man page and exit codes only.
//! A verb's real logic belongs to the task named in its `task` field; until that
//! task lands, the verb runs as a stub here (prints `{}` for `--json`, otherwise
//! a one-line notice, and exits 0). Landed so far: `ao --sandbox` (T05.9, `sandbox`),
//! `ao add`, `ao try`, `ao rm` (T05.2, `pkg`; T06.1, `vendor`: a package from its vendor's
//! own repository), `rang agent` (T06.1, `agent`; T06.8, `agentfile`: the file an agent
//! is defined by), `rang apply` (T05.11, `pkg`), `rang diff` (T05.13, `diff`),
//! `rang generations` and `rang rollback` (T05.12, `pkg::rollback`),
//! `rang session` (T08.10, `session`), `rang lock` (T08.25, `lock`), `ao which` with `rang cnf`, the same lookup under
//! two names (T05.6, `cnf`), `ao mise` (T05.7, `mise`), `rang repair` (T04.6, `repair`),
//! `rang priv` (T06.2, `privcmd`, with the root daemon `privd` and its prompt `privtty`),
//! `rang shot`, `win`, `open` and `clip` (T08.5, `desk`, with root's half `deskd`), `rang net login`
//! (T08.5, `netlogin`), `ao --deb` with `rang box` (T05.3, `boxes`) and `rang usb` (T11.7,
//! `usb`).
//! Five are no verbs, but programs of the system under a name of their own (`bin/rang.rs`):
//! `netstate` is the service `os-netstate` (T08.2), `diskwatch` the watcher cron runs (T04.6), `battery` the other one (F106),
//! `installwifi` what the installer does with Wi-Fi networks (T03.1), `diskswait` what `os-data`
//! waits with for the disks of the live medium (F120), `iwdwait` what the service of NetworkManager
//! waits with (F126).
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

pub mod agent;
mod agentfile;
pub mod apkver;
pub mod audit;
pub mod backup;
pub mod battery;
mod boxes;
mod cnf;
pub mod desk;
mod deskd;
pub mod diff;
pub mod diskswait;
pub mod diskwatch;
pub mod etcown;
pub mod json;
pub mod installwifi;
pub mod iwdwait;
mod keys;
pub mod launcher;
pub mod lock;
pub mod mise;
mod netlogin;
pub mod netstate;
mod pgp;
pub mod pkg;
pub mod power;
pub mod privd;
pub mod privcmd;
pub mod privtty;
mod rebuild;
mod remote;
pub mod repair;
mod sandbox;
pub mod session;
mod sha256;
mod sub;
pub mod theme;
mod tokens;
mod usb;
pub mod vault;
mod vaultd;
mod vaultwifi;
pub mod vendor;
pub mod worldlock;

/// What a verb runs: the words after it, stdout, stderr; its exit code.
pub type Run = fn(&[String], &mut dyn Write, &mut dyn Write) -> u8;

/// One row of a dispatch table.
pub struct Verb {
    pub name: &'static str,
    /// One of `GROUPS`: where the compact `--help` lists the verb.
    pub group: &'static str,
    pub summary: &'static str,
    /// Task id that owns this verb's real implementation, e.g. "T05.2".
    pub task: &'static str,
    /// What the verb runs once its task has landed; `None`: it is still a stub. This is the
    /// one statement of which verbs are built: the dispatcher runs it or gives the stub's
    /// answer, and whoever only wants to know (`cnf`) looks whether it is there and calls
    /// nothing.
    pub run: Option<Run>,
}

/// A binary's full subcommand table.
pub struct Table {
    pub bin: &'static str,
    pub verbs: &'static [Verb],
}

/// The groups of the compact `--help`, in the order it prints them (D03.14): the areas of
/// the design a verb belongs to. At most eight, each a lowercase word of at most eight
/// letters; every row of a table names exactly one.
pub const GROUPS: &[&str] = &["system", "software", "agent", "session", "hardware", "data", "network"];

/// The verbs that are built and take no `--help` of their own: `<bin> <verb> --help` prints
/// their row of the table and stops there. A stub needs no entry. A built verb that is not
/// listed is handed `--help` like any other word, below its row: it has to answer it.
const NO_HELP_OF_ITS_OWN: &[(&str, &str)] =
    &[("rang", "apply"), ("rang", "diff"), ("rang", "generations"), ("rang", "rollback"), ("ao", "add"), ("ao", "try"), ("ao", "rm"), ("ao", "--deb"), ("ao", "mise")];

pub const RANG: Table = Table {
    bin: "rang",
    verbs: &[
        Verb { name: "status", group: "system", summary: "one-line system status (channel, disk, agent)", task: "T03.10", run: None },
        Verb { name: "doctor", group: "system", summary: "diagnose common problems and sysroot drift", task: "T03.10", run: None },
        Verb { name: "hw", group: "hardware", summary: "hardware report (Wi-Fi, Bluetooth, firmware)", task: "T03.8", run: None },
        Verb { name: "priv", group: "agent", summary: "ask the person at the machine for one action as root", task: "T06.2", run: Some(privcmd::run) },
        Verb { name: "backup", group: "data", summary: "back up and restore user data and /etc (restic)", task: "T04.5", run: Some(backup::run_live) },
        Verb { name: "vault", group: "data", summary: "passwords and tokens, encrypted one by one, in git", task: "T09.15", run: Some(vault::run) },
        Verb { name: "remote", group: "data", summary: "git remotes of your own: /etc, files of the home, the vault", task: "T09.17", run: Some(remote::run) },
        Verb { name: "usb", group: "system", summary: "write and verify an installer image to a USB disk", task: "T11.7", run: Some(usb::run) },
        Verb { name: "agent", group: "agent", summary: "list, choose, check, log in to, start and ask the coding agents", task: "T06.1", run: Some(agent::run) },
        Verb { name: "channel", group: "system", summary: "switch the update channel (stable/beta)", task: "T11.6", run: None },
        Verb { name: "update", group: "system", summary: "check for signed updates, apply them, say if a restart is due", task: "T11.17", run: Some(pkg::update::run) },
        Verb { name: "rebuild", group: "system", summary: "install a machine from the /etc repository of another one", task: "T11.19", run: Some(rebuild::run) },
        Verb { name: "apply", group: "software", summary: "make the installed packages match /etc/apk/world", task: "T05.11", run: Some(pkg::run_apply_user) },
        Verb { name: "diff", group: "software", summary: "where the system differs from its record: /etc, packages, files", task: "T05.13", run: Some(diff::run) },
        Verb { name: "generations", group: "software", summary: "the recorded states of the system and their package changes", task: "T05.12", run: Some(|args, out, err| pkg::rollback::run_user("generations", args, out, err)) },
        Verb { name: "rollback", group: "software", summary: "go back to a generation, without a network, as a new one", task: "T05.12", run: Some(|args, out, err| pkg::rollback::run_user("rollback", args, out, err)) },
        Verb { name: "repo", group: "software", summary: "add, list or remove a vendor's apt repository of the box `deb`", task: "T05.8", run: Some(boxes::run_repo) },
        Verb { name: "box", group: "software", summary: "list the boxes of .deb software, or make that box anew", task: "T05.3", run: Some(boxes::run_box) },
        Verb { name: "sb", group: "system", summary: "Secure Boot key and revocation management", task: "T11.14", run: None },
        Verb { name: "theme", group: "session", summary: "switch or inspect the desktop theme and contrast", task: "T08.6", run: Some(|args, out, err| theme::run("theme", args, out, err)) },
        Verb { name: "ui", group: "session", summary: "adjust UI scale", task: "T08.6", run: Some(|args, out, err| theme::run("ui", args, out, err)) },
        Verb { name: "session", group: "session", summary: "the tmux layout, the agent and a shell: start or go back to it", task: "T08.10", run: Some(session::run) },
        Verb { name: "launcher", group: "session", summary: "the box that starts programs; its rows for a line; its timings", task: "T08.13", run: Some(launcher::run) },
        Verb { name: "keys", group: "session", summary: "the key bindings of the desktop and of the launcher", task: "T08.7", run: Some(keys::run) },
        Verb { name: "lock", group: "session", summary: "lock the screen of the desktop; the password opens it", task: "T08.25", run: Some(lock::run) },
        Verb { name: "power", group: "hardware", summary: "battery and power profile; suspend, turn off or restart", task: "T03.4", run: Some(power::run_power) },
        Verb { name: "brightness", group: "hardware", summary: "the brightness of the screen and of the keyboard", task: "T03.4", run: Some(power::run_brightness) },
        Verb { name: "net", group: "network", summary: "is there a login page of this network? Opens it", task: "T08.5", run: Some(netlogin::run) },
        Verb { name: "clip", group: "session", summary: "read or write the clipboard", task: "T08.5", run: Some(desk::run_clip) },
        Verb { name: "win", group: "session", summary: "list the windows, or act on one", task: "T08.5", run: Some(desk::run_win) },
        Verb { name: "shot", group: "session", summary: "a picture of a window or of the screen, after a yes", task: "T08.5", run: Some(desk::run_shot) },
        Verb { name: "open", group: "session", summary: "start an application of the desktop", task: "T08.5", run: Some(desk::run_open) },
        Verb { name: "bug", group: "system", summary: "file a prefilled hardware/bug report issue", task: "T11.16", run: None },
        Verb { name: "repair", group: "system", summary: "check and repair an installed system's disk, from the live medium", task: "T04.6", run: Some(repair::run) },
        Verb { name: "audit", group: "software", summary: "list installed packages with known security fixes pending", task: "T09.6", run: Some(audit::run_live) },
        // D05.6: the lookup is `ao which` since ruling 1.27; this is the name it had first.
        Verb { name: "cnf", group: "software", summary: "the same as ao which: what a command that was not found is", task: "T05.6", run: Some(|args, out, err| cnf::run("rang cnf", args, out, err)) },
    ],
};

pub const AO: Table = Table {
    bin: "ao",
    verbs: &[
        Verb { name: "add", group: "software", summary: "install a package and record it in /etc (bare-word default)", task: "T05.2", run: Some(|args, out, err| add_or_try(pkg::Verb::Add, args, out, err)) },
        Verb { name: "try", group: "software", summary: "install a package until the session ends, not recorded", task: "T05.2", run: Some(|args, out, err| add_or_try(pkg::Verb::Try, args, out, err)) },
        Verb { name: "rm", group: "software", summary: "remove a package and record it in /etc", task: "T05.2", run: Some(|args, out, err| pkg::run_user(pkg::Verb::Rm, args, out, err)) },
        Verb { name: "--deb", group: "software", summary: "install a .deb file or package in the box `deb`", task: "T05.3", run: Some(boxes::run_deb) },
        Verb { name: "--sandbox", group: "software", summary: "run a package apart from your files, in a root of its own", task: "T05.9", run: Some(sandbox::run) },
        Verb { name: "mise", group: "software", summary: "install mise, and language toolchains through it", task: "T05.7", run: Some(mise::run) },
        Verb { name: "search", group: "software", summary: "search available packages", task: "T05.2", run: None },
        Verb { name: "list", group: "software", summary: "list installed packages", task: "T05.2", run: None },
        Verb { name: "info", group: "software", summary: "show package information", task: "T05.2", run: None },
        Verb { name: "which", group: "software", summary: "say what a command that was not found is and how to get it", task: "T05.6", run: Some(|args, out, err| cnf::run("ao which", args, out, err)) },
    ],
};

/// Runs one invocation: `args` is argv without the program name.
/// `pkg_fallback`: when true (ao), a first word that matches no verb and is not
/// a flag is a package name and routes to the `add` verb (X16: `ao <pkg>...`); so does
/// one of `add`'s own flags in first place (`ao --yes htop`).
pub fn run(table: &Table, args: &[String], pkg_fallback: bool) -> ExitCode {
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    ExitCode::from(dispatch(table, args, pkg_fallback, &mut out, &mut err))
}

/// The arguments of the program `name`, which takes only text. `None`, and a line that says so, if one
/// of them is none.
pub fn text(name: &str, args: impl IntoIterator<Item = OsString>, err: &mut dyn Write) -> Option<Vec<String>> {
    let all: Result<Vec<_>, _> = args.into_iter().map(OsString::into_string).collect();
    all.inspect_err(|_| drop(writeln!(err, "{name}: an argument is not UTF-8 text"))).ok()
}

/// Same as `run`, but returns the raw exit code and writes to the given
/// streams instead of the real stdout/stderr, so tests can inspect both.
fn dispatch(
    table: &Table,
    args: &[String],
    pkg_fallback: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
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
        Some("--version") => {
            let _ = writeln!(out, "{}", version_line(table.bin, option_env!("BUILD_ID")));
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
        // `<bin> <verb> --help` says what the verb does, for every verb: its row of the table
        // (F73). That line is all there is for a stub and for a verb of NO_HELP_OF_ITS_OWN;
        // any other verb gets the words as they are and prints its own help below the line.
        let help = rest.first().map(String::as_str) == Some("--help");
        if help {
            let _ = writeln!(out, "{} {}: {}", table.bin, v.name, v.summary);
            if NO_HELP_OF_ITS_OWN.contains(&(table.bin, v.name)) {
                return 0;
            }
        }
        return match v.run {
            Some(run) => run(rest, out, err),
            None if help => 0,
            None => run_stub(table.bin, v, rest, out, err),
        };
    }
    // F74: `ao --yes add htop` is `ao add --yes htop`, not a request for a package `add`.
    if let Some(words) = Some(args).filter(|_| pkg_fallback).and_then(|args| verb_after_flags(table, args)) {
        return dispatch(table, &words, pkg_fallback, out, err);
    }
    // `ao htop`, `ao --yes htop`: the package shorthand, with all words handed to `add`.
    let add_flag = matches!(word, "--yes" | "-y" | "--json" | "--core" | "--");
    if pkg_fallback && (add_flag || !word.starts_with('-')) {
        // T05.7: `ao --yes mise` is `ao mise --yes`: the word of a route after the flags is
        // that route, not a package of the same name (`mise::word` is where that is decided).
        return match mise::word(args, true) {
            mise::Word::Route(words) => mise::run(&words, out, err),
            _ => add_or_try(pkg::Verb::Add, args, out, err),
        };
    }
    if word.starts_with('-') {
        let _ = writeln!(err, "{}: unknown flag: {word}", table.bin);
        return 2;
    }
    let _ = writeln!(err, "{}: unknown subcommand: {word}", table.bin);
    2
}

/// `args` with the verb in first place, if nothing but flags of `add` stands before it (F74).
/// `--core` names the route for packages: after it only a verb that takes packages is one, and
/// any other word is the package of that name (`ao --core which`, as `ao --core mise`). After
/// `--` every word is a package.
fn verb_after_flags(table: &Table, args: &[String]) -> Option<Vec<String>> {
    let at = args.iter().position(|a| !matches!(a.as_str(), "--yes" | "-y" | "--json" | "--core"))?;
    let (flags, rest) = args.split_at(at);
    let verb = table.verbs.iter().find(|v| v.name == rest[0])?;
    let core = flags.iter().any(|f| f == "--core");
    if flags.is_empty() || (core && !matches!(verb.name, "add" | "try" | "rm")) {
        return None;
    }
    Some(rest[..1].iter().chain(flags).chain(&rest[1..]).cloned().collect())
}

/// `<bin> --version` (F146): the version of the recipe these programs were built from, and the
/// commit, which build.sh hands over as it does for BUILD_ID of os-release. Both are in the
/// program because the os-release of an installed system is that of its packages.
fn version_line(bin: &str, build: Option<&str>) -> String {
    let (id, dirty) = match build.unwrap_or_default() {
        b if b.ends_with("-dirty") => (b.trim_end_matches("-dirty"), "-dirty"),
        b => (b, ""),
    };
    let version = env!("RANG_PRODUCT_VERSION");
    if id.len() < 12 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return format!("{bin} {version}");
    }
    format!("{bin} {version} (build {}{dirty})", &id[..12])
}

/// `ao add` and `ao try`, and `ao <package>`. T05.7: `mise` is a route, never a package by a slip: where
/// `mise::word` says so the request is refused, before anything of it is looked at.
fn add_or_try(verb: pkg::Verb, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if mise::word(args, false) == mise::Word::NotAPackage {
        let _ = writeln!(err, "{}", mise::NOT_A_PACKAGE);
        return 2;
    }
    pkg::run_user(verb, args, out, err)
}

/// Runs one verb as a stub: `--json` prints `{}`, anything else prints a
/// one-line notice to stderr naming the owning task. Both exit 0. An
/// unrecognized flag among `args` is a usage error (exit 2).
fn run_stub(bin: &str, verb: &Verb, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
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

/// The most lines `--help` may print (D03.14).
const HELP_LINES: usize = 25;
/// The column the compact `--help` wraps the names of a group at.
const HELP_WRAP: usize = 78;

/// `--help` text: at most 25 lines total, in one of two forms (D03.14, F73). The full
/// form is the usage line plus one line per verb, name and summary. A table it does not
/// fit in 25 lines is printed in the compact form: the usage line, then per group of
/// `GROUPS` the names of its verbs in the table's order, wrapped with a hanging indent,
/// then one line that says where the summaries are (`<verb> --help`, the man page).
pub fn help_text(table: &Table) -> String {
    let bin = table.bin;
    let mut s = format!("usage: {bin} <verb> [--json] [args...]\n");
    // The usage line and one line per verb: the full form, where that fits.
    if table.verbs.len() < HELP_LINES {
        for v in table.verbs {
            s += &format!("  {:<10} {}\n", v.name, v.summary);
        }
        return s;
    }
    for group in GROUPS {
        // "  hardware:" and then " name" per verb: the names start in column 13.
        let mut line = format!("  {:<9}", format!("{group}:"));
        let indent = line.len();
        let mut names = 0;
        for v in table.verbs.iter().filter(|v| v.group == *group) {
            if line.len() > indent && line.len() + 1 + v.name.len() > HELP_WRAP {
                s += &line;
                s.push('\n');
                line = " ".repeat(indent);
            }
            line.push(' ');
            line += v.name;
            names += 1;
        }
        if names > 0 {
            s += &line;
            s.push('\n');
        }
    }
    s += &format!("{bin} <verb> --help says what a verb does; the man page ({bin} --man) lists all.\n");
    s
}

/// The section of rang(1) on `rang audit` (T09.6, D09.10); `rang audit --help` is the short form.
const AUDIT_MAN: &str = "\
.SH AUDIT
.B rang audit
[\\-\\-json] [\\-\\-db \\fIdir\\fR|\\fIfile\\fR|\\fIhttps-url\\fR] [\\-\\-sbom \\fIfile\\fR] [\\-\\-branch \\fIbranch\\fR]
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
A download of more than 64 MiB, or one that takes longer than two minutes, is stopped.
Nothing is kept: with no network, give a copy with \\-\\-db.
.TP
.B \\-\\-sbom \\fIfile\\fR
Check the apk packages of a CycloneDX SBOM (the one published with an image) instead of
this system's.
.TP
.B \\-\\-branch \\fIbranch\\fR
The Alpine branch of the packages (v3.25, edge), for a system or an SBOM that does not say
it. The system says it in /etc/apk/repositories or in /etc/os/apps-sysroot.conf, the SBOM
in its metadata. The branch has to be known with \\-\\-db too: every database file states
the branch it is for, and one for another branch than the packages' is refused. A branch
named here that is not the one the system or the SBOM states is refused as well.
.TP
.B \\-\\-json
One JSON object: branch, source, packages (how many were checked), listed (how many have
an entry in the database), affected (package, installed, origin, fixes: version and ids)
and uncomparable.
.PP
Exit status: 0 no package is affected; 1 at least one is; 2 usage error; 4 no verdict:
the database or the package list could not be read, downloaded or understood, or the
branch of the packages is not known, or the database is of another branch, or lists no
package. A package list with a name or a
version that is not one is not understood: nothing can be compared with it. On 4 nothing
is printed on stdout, and one line on stderr says why. A version listed in the database
that is not a version cannot be compared either: that one is a warning on stderr and is
counted in the summary, and does not change the exit status.
";

/// rang(1), GENERATIONS and ROLLBACK (T05.12).
const ROLLBACK_MAN: &str = r#".SH GENERATIONS
.B rang generations
[\-\-all] [\-\-json]
.PP
A generation is a commit of the /etc git repository: every \fBao add\fR, \fBao rm\fR,
\fBrang apply\fR and \fBrang rollback\fR makes one, and so does a commit by hand. The list
has one line for each, the last one first and marked with *: its id, its date, what it
changed in the packages (+ came, \- went, ~ another version or build) and its subject.
\(lqneeds the network\(rq stands behind a generation of which packages are neither
installed nor kept on this disk. The last 20 are shown; \-\-all shows every one.
.PP
Runs as root, as only root may read that repository: directly when called by root,
otherwise through doas, which asks for the account password.
.TP
.B \-\-json
One JSON object, always with every generation: id, date, subject, packages (how many;
null: this commit has no usable lock file), added, removed, changed, and missing (the
packages that need the network).
.PP
Exit status: 0; 1 when the list, or whether a rollback was not finished, cannot be read;
2 usage error.
.SH ROLLBACK
.B rang rollback
\fIgeneration\fR [\-\-json]
.PP
Makes the system what a generation says: exactly the packages of its
/etc/apk/world.lock, to the build, and its files of /etc. \fIgeneration\fR is an id as
\fBrang generations\fR shows it, or the first characters of one, four at least. The result
is recorded as a new generation; none is ever removed, so a rollback is taken back by
another one. It asks nothing. Files outside /etc that no package owns, the homes among
them, are not touched. What is running goes on as it was started: restart the machine to
run all of the generation, its kernel too.
.PP
The packages of the last 3 generations that differ in their packages are kept in
/var/cache/apk, 2 GiB at most, and need no network. Every package is checked, by its
signature and its checksum, before anything is changed. One that is not there is
downloaded; when that is not possible, the command names it and changes nothing. A
package removed from /var/cache/apk, by hand or to make room on a full disk, is not
downloaded again until a rollback needs it.
.PP
It refuses, with exit status 1 and nothing changed: when \fBrang diff\fR would report
something (older secrets in the history do not count; of an update that was cut off,
\fBrang update apply\fR records what it did), while a package is being tried, when
the generation has no lock file or lacks a package the system cannot do without, when it lacks
/etc/passwd, group, inittab, fstab or kernel/cmdline and the last commit has it, and when
nobody could log in and administer the system after it.
.PP
Left as they are on the disk, whatever the generation holds: password hashes, keys and the
machine id (the list is in DIFF), and /etc/.gitignore. A generation that holds such a file
is named with it. Of /etc/shadow only whole lines change: an account the generation does
not have loses its line, and one that comes back gets a line without a password, until
\fBpasswd\fR gives it one. git does not record who may read a file: one that is on the disk
keeps its mode, one that comes back gets the mode of its package, and one of no package is
made readable for root only, and named.
.PP
When it is stopped in the middle, by a power cut too, or fails after it began to change
packages, the system is between two generations. \fBao\fR and \fBrang apply\fR then refuse,
and say the two ways out: the same \fBrang rollback\fR goes on, and \fBrang rollback\fR to
the generation it came from goes back. Neither needs the network. A commit made in /etc
meanwhile ends nothing: both ways undo what it changed, and it stays in the history. After
a power cut the packages in question are installed again, because their files may be
damaged. A file of /etc in which the two generations differ gets what the chosen one has;
if it held something else, that is kept, and the command to read it is printed.
.PP
What this relies on is a disk that keeps what it reports as written. And a power cut while
a package is replaced without which the machine does not start (the C library, busybox) can
leave a machine that does not start, as with any other way to change packages.
.TP
.B \-\-json
One JSON object: to, commit (null: there was nothing to record), installed, removed,
changed, not_taken (files of the generation that no commit may hold), uncommitted (paths
somebody else changed meanwhile, left as they are) and boot_image_failed.
.PP
Exit status: 0 done; 1 refused or failed; 2 usage error; 5 done and recorded, but the
boot image could not be made or the boot loader not be renewed: the machine still starts with
the one it had, and \fBrang apply\fR tries it again.
"#;

/// The section of rang(1) on `rang diff` (T05.13, X22).
const DIFF_MAN: &str = "\
.SH DIFF
.B rang diff
[\\-\\-json]
.PP
Says where the running system differs from its record, and changes nothing. It needs no
network. A system that is what its record says prints nothing. Otherwise there is one
section per kind; only names are printed, never a line of a file.
.TP
.B error: secrets
A file that does not belong in the /etc repository (password hashes, SSH host keys,
network and disk keys, the machine id, what is under the secrets directory of the system)
and is staged there, is in its last commit (\\(lqcommitted\\(rq) or in one before it
(\\(lqolder\\(rq, on any branch or tag), or is there and named by no ignore rule
(\\(lqunignored\\(rq). The installer writes the ignore rules (/etc/.gitignore), and neither
\\fBao\\fR nor \\fBrang apply\\fR commits such a file, so a changed password is no
difference. What to do about one that was committed is in SECRETS IN THE HISTORY.
.TP
.B etc
What /etc has that its last commit does not. \\fBrang apply\\fR refuses for the same paths.
.TP
.B packages
Packages installed, missing or of another version or build than /etc/apk/world.lock says,
and the entries of /etc/apk/world (\\(lqworld\\(rq) that the lock file was not made from.
When this section and the one above are empty, \\fBrang apply\\fR has nothing to do.
.TP
.B files
Files of packages outside /etc whose content is not the package's, or that are missing
(\\fBapk audit \\-\\-system\\fR). Their mode and owner are not compared, and a file no
package owns is not reported. \\fBrang apply\\fR does not put these back.
.PP
What a package that is only being tried (\\fBao try\\fR) installed and changed is not reported.
.PP
Only root may read the /etc repository, and some files of packages. Started by another
account, \\fBrang diff\\fR looks at the rest, names on stderr what it did not look at, and
does not exit with 0. It never asks for a password; root's answer is
\\(lqdoas /usr/libexec/os/ao\\-priv diff\\(rq.
.TP
.B \\-\\-json
One JSON object: clean, complete, secrets (path, kind, state), etc (path, state, staged),
packages (added, removed, changed, world_added, world_removed), files (path, state) and
unchecked (section, paths, why). A section that was not looked at is null, not empty.
.PP
Exit status: 0 nothing differs; 1 something does, whatever else could not be looked at;
2 usage error; 4 nothing was found, but not everything was looked at.
.SH SECRETS IN THE HISTORY
A file that does not belong in the /etc repository (the list is in DIFF) and was committed
there stays in that commit for good. While the last commit holds one, \\fBao add\\fR,
\\fBao rm\\fR, \\fBao try \\-\\-promote\\fR and \\fBrang apply\\fR refuse, with exit status 1 and
nothing changed: the next commit would hold it too. They do not take it out unasked: when
somebody then goes to an older commit and back, git deletes the file from the disk. As root,
name it in /etc/.gitignore, take it out with \\(lqgit \\-C /etc rm \\-\\-cached
\\fIfile\\fR\\(rq, which leaves it on the disk, and commit both.
.PP
The older commits hold it all the same. Which ones, for shadow, with the one that took it
out: \\(lqgit \\-C /etc log \\-\\-all \\-\\-oneline \\-\\- shadow\\(rq. Therefore:
.PP
Change the passwords of the accounts whose hashes were in it, and replace the keys: host
keys, network passphrases, disk keys. The machine id opens nothing and can stay.
.PP
Until the history was made anew, do not push or export the repository, and do not rebuild
a machine from it. Do not check out a commit that holds the file: git would put the old
file in place of the one on the disk, and the way back would delete it.
.PP
To make the history anew, as root, with nothing uncommitted (the first command prints
nothing) and no package operation running:
.PP
.nf
git \\-C /etc status \\-\\-short
umask 077
mv /etc/.git /root/etc.git.old
git init \\-q \\-b main \\-\\-shared=0600 /etc
cp /root/etc.git.old/config /etc/.git/config
git \\-C /etc add \\-A
git \\-C /etc commit \\-q \\-m \"a new history\"
rang diff
rm \\-rf /root/etc.git.old
.fi
.PP
The files of /etc are not touched. The new repository has one commit, the state of /etc as
it is, and the settings of the old one; every older generation is gone with the old
repository. \\fBrang diff\\fR names nothing under \\(lqerror: secrets\\(rq any more; if it
does, go no further. A copy of the old repository made before (a clone, a backup) still
holds what was in it.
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
    s += ".SH OPTIONS\n";
    s += &format!("\\fB\\-\\-help\\fR lists the verbs, and after a verb says what it does; \\fB\\-\\-man\\fR prints this page; \\fB\\-\\-version\\fR prints the version {} was built as, with the commit where that is known.\n", table.bin);
    s += ".SH VERBS\n";
    for v in table.verbs {
        s += ".TP\n";
        s += &format!(".B {}\n", v.name);
        s += &format!("{} (owned by {}).\n", v.summary, v.task);
    }
    if table.bin == "ao" {
        s += ".SH PACKAGE SHORTHAND\n";
        s += "A bare word that matches no verb and is not a flag is a package name for \\fBao add\\fR: \\(lqao htop\\(rq is short for \\(lqao add htop\\(rq. Only an unrecognized leading flag is a usage error. The flags \\-\\-yes, \\-y and \\-\\-json may also stand before a verb: \\(lqao \\-\\-yes add htop\\(rq is \\(lqao add \\-\\-yes htop\\(rq. After \\-\\-core only \\fBadd\\fR, \\fBtry\\fR and \\fBrm\\fR are verbs; any other word is a package name.\n";
        s += ".SH PACKAGES\n";
        s += "\\fBadd\\fR, \\fBtry\\fR and \\fBrm\\fR take one or more package names and the flags \\-\\-yes (do not ask; required where there is no terminal) and \\-\\-json. They print the route and the plan, ask, and then run as root: directly when called by root, otherwise through doas, which asks for the account password. \\fBadd\\fR and \\fBrm\\fR record the change as one commit in the /etc git repository (\\(lqadd: htop\\(rq, \\(lqrm: htop\\(rq). \\fBtry\\fR makes no commit: the package is removed when the session that tried it ends (that session's tries only), by the service os\\-try\\-gc at the next boot, or by \\(lqrc\\-service os\\-try\\-gc start\\(rq (everything still being tried); \\(lqao try \\-\\-promote htop\\(rq or \\(lqao htop\\(rq keeps it instead. A package recorded in /etc is never removed by that cleanup, which removes nothing at all when the record cannot be read.\n";
        s += ".PP\n";
        s += "Each of those commits also holds /etc/apk/world.lock, the exact installed set, written under the same lock and put back with the change when it cannot be recorded (a file that cannot be put back is named); a package that is only being tried is never in it (see \\fBrang\\fR(1), APPLY). Of /etc a commit holds what the packages changed, by the rule of \\fBrang apply\\fR: whatever else changed while apk ran stays as it is, and one line names it. A name of the last commit that is missing from /etc/apk/world, taken out by hand, stops \\fBadd\\fR, \\fBtry\\fR and \\fBrm\\fR with exit status 1 before anything is changed, because apk would remove that package with the request; \\(lqrang apply \\-\\-commit\\(rq records such an edit. A lock file that is there and cannot be read as one stops \\fBadd\\fR, \\fBtry\\fR and \\fBrm\\fR with exit status 1 before anything is changed. So does, for \\fBadd\\fR, \\fBrm\\fR and \\fBtry \\-\\-promote\\fR, a last commit of /etc that holds a file no commit may hold (password hashes, keys, the machine id): the message names it and says what to do (see \\fBrang\\fR(1), SECRETS IN THE HISTORY). So do a rollback that is not finished, and an update that was cut off as long as something it changed is not recorded: the message names the command that finishes it. The packages of the last generations stay in /var/cache/apk, so that \\fBrang rollback\\fR brings them back without a network (see \\fBrang\\fR(1), ROLLBACK).\n";
        s += ".PP\n";
        s += "\\(lqao add \\fIproduct id\\fR\\-desktop\\(rq installs the desktop on a system that has none: the name stands for the packages it is made of (/usr/share/\\fIproduct id\\fR/desktop.packages), which the route line, the plan and the commit name one by one, some 300 MiB on the disk. The services in /usr/share/\\fIproduct id\\fR/desktop.services (bluetooth) are enabled with the desktop and disabled when it goes; removing one package of that list while the others stay disables them too. The next login on the first console starts it; its session files are part of every system. \\(lqao rm \\fIproduct id\\fR\\-desktop\\(rq removes those of them that /etc/apk/world lists, also one that was once installed by its own name (the file does not tell the two apart; to keep one, name the others), and the next login is the text session again. \\fBrm\\fR refuses to remove sway, by this name or its own, while a desktop is running: log out of it, then log in on a text console (Ctrl+Alt+F2) and remove it there.\n";
        s += ".PP\n";
        s += "Requests are carried out one at a time, under one lock held from the first look at /etc to the commit or the undoing of the change. A request made while another one is running says so and waits for it, 120 seconds at most; then it gives up with exit status 1 and has changed nothing. The lock is gone when the process that holds it ends, however it ends.\n";
        s += ".PP\n";
        s += "A request that is stopped in the middle, by a kill or a loss of power, is finished by the next operation that changes packages or records a change of /etc, before its own work: it waits for an apk that is still at work, does what is missing, and makes the commit the request would have made. An install that cannot be finished, for want of a network perhaps, is taken back; what \\fBtry\\fR had not finished is taken back too. What else has changed in /etc by then is named, is in no commit, and stays as it is. Collecting the tries at the start of the machine does not do this, and neither does a list of \\fBrang generations\\fR: there may be no network yet, and nothing is lost by waiting.\n";
    }
    if table.bin == "ao" {
        s += ".SH VENDOR REPOSITORIES\n";
        s += "\\(lqao claude\\-code\\(rq installs Claude Code from its vendor's own apk repository. Before the install the root half adds the line of that repository to /etc/apk/repositories and its signing key to /etc/apk/keys/claude\\-code.rsa.pub. The key is downloaded without privileges and written only if its SHA\\-256 is the one pinned in ao; a key already at that path with another SHA\\-256 is refused, and nothing is changed. bash is installed with it, in the same transaction: the agent runs commands with it, and its package does not depend on it. The line, the key and both names in /etc/apk/world are one commit, \\(lqadd: claude\\-code bash\\(rq; if the install fails, all of it is taken out again: the repositories file gets back its exact bytes, mode and owner, a file that was not there is gone again, and a failure to undo is reported as that. The line is added to the file as it is, byte for byte. The install is refused, before anything is changed, while /etc/apk/repositories or the key's path has changes that are not committed in /etc: the record would otherwise lack them, or take in an edit nobody asked ao to record. Such a package is installed, not tried: \\fBao try\\fR refuses it.\n";
    }
    if table.bin == "ao" {
        s += ".SH MISE\n";
        s += &format!("\\(lqao mise\\(rq installs mise, the tool that installs language toolchains (node, python, go and others), for the account that runs it: the program goes to ~/.local/bin/mise, and what mise installs later to ~/.local/share/mise. It is release {} of mise, the build for musl, downloaded from github.com; it is put in place only if the archive has the SHA\\-256 that the release's own SHASUMS256.txt lists for it and the program in it starts and reports that release. Nothing runs as root, nothing is written outside the home, and /etc does not change. A mise that is already there and starts is left as it is: \\(lqmise self\\-update\\(rq updates it. It takes \\-\\-yes and \\-\\-json like \\fBadd\\fR, shows the plan and asks.\n", mise::VERSION);
        s += ".PP\n";
        s += "\\(lqao mise node@22\\(rq installs mise when it is missing and then runs \\(lqmise use \\-g node@22\\(rq, which installs the tool and records it in ~/.config/mise/config.toml; so does typing that command.\n";
        s += ".PP\n";
        s += "The word mise is always this route when it is the first word of a request that is not a flag: \\(lqao \\-\\-yes mise\\(rq, \\(lqao \\-y mise node@22\\(rq and \\(lqao \\-\\-json mise\\(rq are \\(lqao mise\\(rq with those flags. Where a package name is expected the word is refused, with exit status 2 and nothing installed: \\(lqao add mise\\(rq, \\(lqao try mise\\(rq, \\(lqao htop mise\\(rq. The package repositories have a package of that name; it is not what this system takes its toolchains from, and the one way to ask ao for it is to name the route for packages: \\(lqao \\-\\-core mise\\(rq.\n";
        s += ".PP\n";
        s += "The installer writes /etc/profile.d/mise.sh, which every login shell reads: MISE_ALL_COMPILE=false, and the same for each language mise can also build from source, MISE_NODE_COMPILE, MISE_PYTHON_COMPILE, MISE_RUBY_COMPILE and MISE_ERLANG_COMPILE (prebuilt toolchains only: none of the four is compiled on this machine, and one with no prebuilt build for musl, as ruby and erlang have none today, fails with a message instead; a tool that is always built from its source, such as a crate asked for as cargo:\\fIname\\fR, is not covered), MISE_NODE_NPM_SHIM=false while bash is not installed (the wrapper mise puts around npm is a bash script; without it, run \\(lqmise reshim\\(rq after \\(lqnpm install \\-g\\(rq), and ~/.local/bin and ~/.local/share/mise/shims at the end of the PATH, after the directories of the system. \\(lqao mise \\fItool\\fR\\(rq gives mise these MISE_ settings itself, whatever the environment it is called from has (a service has read no login profile; a caller may ask for a compile); for a compile, call mise with the setting of that language set to true.\n";
        s += &boxes::man_deb();
        s += &sandbox::man();
        s += &cnf::man();
    }
    if table.bin == "rang" {
        s += &agent::man();
    }
    if table.bin == "rang" {
        s += launcher::MAN;
        s += &session::man();
        s += theme::MAN;
        s += keys::MAN;
        s += lock::MAN;
    }
    if table.bin == "rang" {
        s += ".SH APPLY\n";
        s += "\\fBapply\\fR makes the installed packages match /etc/apk/world, after that file was edited by hand or checked out of the /etc git repository: it installs what the file names and is missing, removes what is no longer needed, rewrites /etc/apk/world.lock and commits both files (\\(lqapply: +tree \\-htop\\(rq, or \\(lqapply: 1 installed\\(rq when the world file itself was already committed). It takes \\-\\-commit and \\-\\-json and no other word, asks nothing, and runs as root: directly when called by root, otherwise through doas, which asks for the account password. It holds the lock every \\fBao\\fR package operation holds.\n";
        s += ".PP\n";
        s += "/etc/apk/world.lock is the exact installed set. Its first line names the world file the set was resolved from (\\(lq# world: \\(rq and the entries, sorted); then comes one line per installed package, dependencies included, as name=version, a blank and the checksum apk's database of installed packages records for it (the C: field of /lib/apk/db/installed), sorted. \\fBao add\\fR and \\fBao rm\\fR write it in the same commit as /etc/apk/world, and the installer writes it into the first commit. When the world file and the installed packages are what the lock file says and nothing is uncommitted, \\fBapply\\fR says there is nothing to do and changes nothing: no file is written and apk is not run (while a package is being tried, one simulated removal tells what belongs to the try).\n";
        s += ".PP\n";
        s += "\\fBapply\\fR refuses, with exit status 1 and nothing changed, when /etc has uncommitted changes (what a package being tried changed does not count). With \\-\\-commit, an uncommitted edit of /etc/apk/world is committed together with the result; any other uncommitted file is still refused and has to be committed first. It also refuses a lock file that cannot be read as one, and a world file that no longer lists a protected package. The commit holds the two files and what is established as the change of the packages apk installed, removed or replaced, and nothing else. Established is: a file one of those packages owns under /etc, by apk's database; a change of /etc/shells that adds or removes only whole lines, each the path of a file of those packages; a change of /etc/passwd or /etc/group that adds or removes only whole lines for accounts and groups named in the scripts of those packages (in /etc/group also members so named, on a line that stays), with the backup the account tools leave next to the file; a symbolic link, in a directory of such a package that has a script, to a file of those packages (the links of a certificate store); a file that came or went and that a script of those packages names with its full path; and a few files that package scripts are known to write (the certificate bundles, the link /etc/postgresql). Never in the commit is a file that does not belong in the repository: password hashes (/etc/shadow), host, network and disk keys, the machine id. While the last commit holds one, \\fBapply\\fR refuses before it changes anything (see SECRETS IN THE HISTORY). Whatever else changed in /etc while it ran is not committed and stays exactly as it is, on disk and in the index: one line, \\(lqleft uncommitted, cannot tell whose change\\(rq, names the paths (never a line of a file), \\-\\-json lists them as \\(lquncommitted\\(rq, and the exit status is still 0, because the package change is recorded. Every path of the commit is read once, and the commit holds what was read: a file that is changed after that keeps the change, which is not committed and is named in the same line. The next \\fBapply\\fR refuses until root has committed them or taken them back. A path somebody staged meanwhile is neither committed nor unstaged. Staged before the paths of the commit were read, it is left out of the commit (named as a conflict when a script may have changed the same file). Staged after that, the commit holds the path as it was read, what was staged stays staged and the file is not touched: a line \\(lqleft uncommitted, staged by somebody while this ran and left staged\\(rq names the path, and \\-\\-json lists it. While the commit is entered, \\fBapply\\fR holds the lock file of the repository's index (index.lock in /etc/.git) the way git does, for the time of three git commands: a git command that stages or commits in that moment stops with git's own message about that file and can be run again. When that file is there already and stays for a second (another git command is using the repository, or one was stopped and left it behind), \\fBapply\\fR names it, says how root removes it, and changes nothing. A lock file that \\fBao\\fR, \\fBapply\\fR or \\fBrollback\\fR left itself, killed while it recorded its change, is no such case: the next one of them completes that record first, or takes the lock away when the record was not ready, and says so. When it cannot tell whose staged changes it finds after that, it changes nothing and says what to type. If somebody else committed to /etc while it ran, nothing is recorded on top of that commit: the change is taken back and the message says so. When apk fails, the packages are put back as they were and /etc is left as it was; if something cannot be put back, the message names it and does not say so, and the exit status is 1. A package that has to be installed comes in the version the repositories offer now, and the new lock file records it.\n";
        s += ".PP\n";
        s += "After its own work \\fBapply\\fR, like every operation that changes packages, looks whether the boot image is the one of the installed kernel, whether what else is in it (the microcode, the programs and libraries that open the disk, the firmware and the configuration of mkinitfs) is what is installed now, and whether the last try to make it worked, and makes it again when not: it takes some ten seconds and says so, and the machine starts with it at the next restart. An edit of /etc/kernel/cmdline is not looked at: the file says what to do. When that fails, what it did is done and recorded, and the exit status is 5: the machine still starts with the image it had, and the message says why (nothing is written to a partition that was not found in order at this boot) and what to do. The same holds for the boot loader: each of them looks whether both copies on that partition are the loader of the installed package systemd\\-boot, signed with the key of this machine, and replaces them, one after the other, when they are not. While a rollback is not finished (ROLLBACK) \\fBapply\\fR refuses, and while something is not recorded of an update that was cut off (UPDATE).\n";
        s += pkg::update::MAN;
        s += DIFF_MAN;
        s += ROLLBACK_MAN;
        s += &boxes::man_box();
        s += &boxes::man_repo();
        s += ".SH BACKUP\n";
        s += "\\fBrang backup\\fR \\fIcommand\\fR [\\-\\-root \\fIdir\\fR] [\\-\\-json], run as root, with the restic package installed. Commands: \\fBinit\\fR \\fIrepository\\fR [\\-\\-key\\-file \\fIfile\\fR] creates the repository or connects to an existing one and stores its key in a file only root can read; a generated key is shown once. \\fBrun\\fR takes a snapshot and applies the retention rules to the snapshots of this machine only; when the machine has no host name (etc/hostname) the snapshot is taken, retention is skipped, the command says so and still exits 0. \\fBlist\\fR lists the snapshots. \\fBrestore\\fR \\fIsnapshot\\fR [\\fIpath\\fR...] writes a snapshot (\\(lqlatest\\(rq or an id) back, or only the named paths; a file that belongs to the machine (the \\fBlocal\\fR rules: fstab, crypttab, machine\\-id, SSH host keys) is left as it is unless it is named itself \\- naming a directory above it does not restore it \\- and the command lists what it left. \\fBcheck\\fR verifies the repository. \\fBrules\\fR prints the include, exclude, local and keep rules in effect; a machine replaces them with its own rules file, but .claude/.credentials.json is never backed up, in any directory, and no rules file can change that. A snapshot holds the key of \\fBrang vault\\fR (in /etc) and the vault (in the home): whoever has the key of the repository can read every secret that was ever in the vault, so keep that key as you keep the copy of the other. Exit status: 0 done, 1 failed (not initialised, no restic, restic failed), 2 usage error, 3 not root. \\fBrang backup \\-\\-help\\fR prints the same in short.\n";
    }
    if table.bin == "rang" {
        s += AUDIT_MAN;
        s += repair::MAN;
        s += power::MAN;
        s += privcmd::MAN;
        s += desk::MAN;
        s += netlogin::MAN;
        s += vault::MAN;
        s += remote::MAN;
        s += rebuild::MAN;
        s += usb::MAN;
    }
    s += ".SH JSON\n";
    s += "Every verb accepts \\-\\-json. A verb not yet implemented by its owning task is a stub: with \\-\\-json it prints {} and exits 0; otherwise it prints a one-line notice to stderr and exits 0.\n";
    s += ".SH EXIT STATUS\n";
    s += "0 ok, 1 the verb's own failure, 2 usage error (unknown subcommand or bad flag), 3 denied.\n";
    if table.bin == "ao" {
        s += "\\fBadd\\fR, \\fBtry\\fR and \\fBrm\\fR of packages also exit with 5: the change is done and recorded, but the boot image could not be made again for what is installed now, or the boot loader could not be made that of its package, and the machine still starts with what it had. When what was reported is put right, \\fBrang apply\\fR does it.\n";
    }
    if table.bin == "rang" {
        s += "\\fBrang apply\\fR, \\fBrang rollback\\fR: 5 done and recorded, but the boot image could not be made or the boot loader not be renewed: the machine still starts with the one it had.\n";
        s += "\\fBrang repair\\fR: 0 clean, 5 repaired and clean now, 4 not repaired, 1 not checked, 2 usage error, 3 not root.\n";
        s += "\\fBrang update\\fR: as its section says; 4 no verdict, 5 done without a new boot image or boot loader.\n";
        s += "\\fBrang usb write\\fR: 0 written and read back, 1 nothing was written, 2 usage error, 4 the disk was written to and is not good.\n";
        s += "\\fBrang audit\\fR: 0 no package is affected, 1 at least one is, 2 usage error, 4 no verdict.\n";
        s += "\\fBrang diff\\fR: 0 nothing differs, 1 something does, 2 usage error, 4 nothing was found but not everything was looked at.\n";
    }
    s
}

/// A test that cannot be made where it runs says so, past cargo, which shows only what a failed
/// test prints. Where every test has to run (`NO_SKIP`, test/cli-tests.sh) it fails (finding F79).
#[cfg(test)]
pub(crate) fn skipped(test: &str, why: &str) {
    assert!(std::env::var_os("NO_SKIP").is_none(), "{test} cannot run here: {why}");
    let _ = writeln!(std::io::stderr(), "SKIPPED {test}: {why}");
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

    // T05.7: the word of the route mise, with flags before it, never becomes a package
    // request. What is checked here ends before anything is done: a word the route refuses
    // is the route's own usage error, and a package request for it is refused by ao.
    #[test]
    fn mise_after_flags_is_the_route_and_never_a_package_by_a_slip() {
        for flags in [&["--yes"][..], &["-y"], &["--json"], &["--json", "--yes"], &["--"]] {
            let mut words = flags.to_vec();
            words.extend(["mise", "node;id"]);
            let (code, out, err) = run_captured(&AO, &words, true);
            assert_eq!((code, out.as_str(), err.as_str()), (2, "", "ao mise: not a tool name: node;id\n"), "{words:?}");
        }
        let (code, out, err) = run_captured(&AO, &["--yes", "--promote", "mise"], true);
        assert_eq!((code, out.as_str(), err.as_str()), (2, "", "ao mise: unknown flag: --promote\n"));
        for words in [&["add", "mise"][..], &["add", "--yes", "mise"], &["try", "mise"], &["add", "htop", "mise"], &["htop", "mise"], &["--yes", "htop", "mise"], &["--json", "htop", "--", "mise"]] {
            let (code, out, err) = run_captured(&AO, words, true);
            assert_eq!((code, out.as_str()), (2, ""), "{words:?}");
            assert_eq!(err, format!("{}\n", mise::NOT_A_PACKAGE), "{words:?}");
        }
        // rang has no such route: there the word is what it was
        let (code, _, err) = run_captured(&RANG, &["mise"], false);
        assert_eq!((code, err.as_str()), (2, "rang: unknown subcommand: mise\n"));
    }

    /// A table that is not one of the two real ones. The rows live as long as the test
    /// binary does: `Table` holds `'static` data, as the real tables do.
    fn made_up(bin: &'static str, verbs: Vec<Verb>) -> Table {
        Table { bin, verbs: Vec::leak(verbs) }
    }

    /// `n` verbs, `v01`, `v02`, ...: one after the other into the groups, in `GROUPS`' order.
    fn numbered(n: usize) -> Vec<Verb> {
        (0..n)
            .map(|i| Verb {
                name: String::leak(format!("v{:02}", i + 1)),
                group: GROUPS[i % GROUPS.len()],
                summary: "does something",
                task: "T00.0",
                run: None,
            })
            .collect()
    }

    /// The full form, written out here a second time: the usage line and one line per verb.
    fn full_form(table: &Table) -> String {
        let mut s = format!("usage: {} <verb> [--json] [args...]\n", table.bin);
        for v in table.verbs {
            s += &format!("  {:<10} {}\n", v.name, v.summary);
        }
        s
    }

    /// Whether a help text is in the compact form: its second line starts with a group.
    fn is_compact(help: &str) -> bool {
        help.lines().nth(1).and_then(|l| l.split_whitespace().next()).is_some_and(|w| w.ends_with(':'))
    }

    /// The verbs a help text names, in the order it names them, in either form: the first
    /// word of every indented line of the full form; in the compact form every word of the
    /// indented lines but the group's, which ends in a colon.
    fn named_verbs(help: &str) -> Vec<&str> {
        let compact = is_compact(help);
        let mut names = Vec::new();
        for line in help.lines().skip(1).filter(|l| l.starts_with("  ")) {
            let mut words = line.split_whitespace();
            if compact {
                names.extend(words.filter(|w| !w.ends_with(':')));
            } else {
                names.extend(words.next());
            }
        }
        names
    }

    /// What every help text has to hold, in either form: the budget of D03.14, the width,
    /// and every verb of the table, once.
    fn check_help(table: &Table) -> String {
        let help = help_text(table);
        let bin = table.bin;
        assert_eq!(help.lines().next(), Some(format!("usage: {bin} <verb> [--json] [args...]").as_str()));
        assert!(
            help.lines().count() <= 25,
            "{bin} --help is {} lines in the compact form, over the 25 of D03.14: the groups must be \
             rebalanced (GROUPS and the group of each row), so that fewer lines are left half empty",
            help.lines().count()
        );
        for line in help.lines() {
            assert!(line.chars().count() <= 80, "{bin} --help: a line of {} columns: {line}", line.chars().count());
            assert_eq!(line, line.trim_end(), "{bin} --help: a line ends in a blank");
        }
        let mut named = named_verbs(&help);
        let mut verbs: Vec<&str> = table.verbs.iter().map(|v| v.name).collect();
        if !is_compact(&help) {
            assert_eq!(named, verbs, "{bin} --help: the full form names the verbs in the table's order");
        }
        named.sort_unstable();
        verbs.sort_unstable();
        assert_eq!(named, verbs, "{bin} --help does not name every verb of its table exactly once");
        help
    }

    #[test]
    fn groups_are_few_and_every_verb_is_in_one() {
        assert!(GROUPS.len() <= 8, "more than eight groups");
        for (i, g) in GROUPS.iter().enumerate() {
            assert!(!g.is_empty() && g.len() <= 8 && g.bytes().all(|b| b.is_ascii_lowercase()), "group {g}");
            assert!(!GROUPS[..i].contains(g), "group {g} is listed twice");
        }
        for table in [&RANG, &AO] {
            for v in table.verbs {
                assert!(GROUPS.contains(&v.group), "{} {}: {} is not one of GROUPS", table.bin, v.name, v.group);
            }
        }
    }

    #[test]
    fn help_names_every_verb_within_25_lines_of_80_columns() {
        for table in [&RANG, &AO] {
            let help = check_help(table);
            // The compact form exactly when the full one, of one line more than there are
            // verbs, does not fit.
            if table.verbs.len() <= 24 {
                assert_eq!(help, full_form(table), "{} --help fits in the full form", table.bin);
            } else {
                assert!(is_compact(&help), "{} --help does not fit in the full form", table.bin);
            }
        }
    }

    #[test]
    fn help_is_full_up_to_24_verbs_and_compact_from_25() {
        let t24 = made_up("demo", numbered(24));
        let help = check_help(&t24);
        assert_eq!(help, full_form(&t24));
        assert_eq!(help.lines().count(), 25);
        assert!(help.contains("\n  v24        does something\n"));

        let t25 = made_up("demo", numbered(25));
        assert_eq!(full_form(&t25).lines().count(), 26);
        assert_eq!(
            check_help(&t25),
            "usage: demo <verb> [--json] [args...]\n\
             \x20 system:   v01 v08 v15 v22\n\
             \x20 software: v02 v09 v16 v23\n\
             \x20 agent:    v03 v10 v17 v24\n\
             \x20 session:  v04 v11 v18 v25\n\
             \x20 hardware: v05 v12 v19\n\
             \x20 data:     v06 v13 v20\n\
             \x20 network:  v07 v14 v21\n\
             demo <verb> --help says what a verb does; the man page (demo --man) lists all.\n"
        );
    }

    #[test]
    fn compact_help_leaves_out_an_empty_group_and_keeps_the_tables_order() {
        let mut verbs = numbered(25);
        for v in &mut verbs {
            v.group = if v.name < "v11" { "network" } else { "system" };
        }
        assert_eq!(
            check_help(&made_up("demo", verbs)),
            "usage: demo <verb> [--json] [args...]\n\
             \x20 system:   v11 v12 v13 v14 v15 v16 v17 v18 v19 v20 v21 v22 v23 v24 v25\n\
             \x20 network:  v01 v02 v03 v04 v05 v06 v07 v08 v09 v10\n\
             demo <verb> --help says what a verb does; the man page (demo --man) lists all.\n"
        );
    }

    #[test]
    fn compact_help_wraps_at_78_columns_with_a_hanging_indent() {
        // 60 verbs, 36 of them in one group: its names do not fit on one line.
        let mut verbs = numbered(60);
        for v in &mut verbs[28..] {
            v.group = "system";
        }
        let help = check_help(&made_up("demo", verbs));
        assert!(is_compact(&help));
        let system: Vec<&str> = help.lines().skip(1).take_while(|l| !l.starts_with("  software:")).collect();
        assert_eq!(
            system,
            [
                "  system:   v01 v08 v15 v22 v29 v30 v31 v32 v33 v34 v35 v36 v37 v38 v39 v40",
                "            v41 v42 v43 v44 v45 v46 v47 v48 v49 v50 v51 v52 v53 v54 v55 v56",
                "            v57 v58 v59 v60",
            ]
        );
        assert!(help.lines().all(|l| l.len() <= 78), "a line is wider than 78 columns");
        assert_eq!(help.lines().count(), 1 + 3 + 6 + 1);

        // A name that ends in column 78 stays on its line; one column more and it starts the next.
        let one_group = |sixteenth: &'static str| {
            let mut verbs = numbered(25);
            for v in &mut verbs {
                v.group = "data";
            }
            verbs[15].name = sixteenth;
            check_help(&made_up("demo", verbs))
        };
        let help = one_group("v16-78");
        let lines: Vec<&str> = help.lines().collect();
        assert_eq!(lines[1].len(), 78);
        assert!(lines[1].starts_with("  data:     v01 v02 ") && lines[1].ends_with(" v15 v16-78"));
        assert_eq!(lines[2], "            v17 v18 v19 v20 v21 v22 v23 v24 v25");
        let help = one_group("v16-079");
        let lines: Vec<&str> = help.lines().collect();
        assert!(lines[1].ends_with(" v14 v15"));
        assert_eq!(lines[2], "            v16-079 v17 v18 v19 v20 v21 v22 v23 v24 v25");
    }

    // What `rang --help` prints once the table has one verb more than today: shown by
    // `cargo test rang_with_one_more_verb -- --nocapture`.
    #[test]
    fn rang_with_one_more_verb_is_compact_and_names_them_all() {
        let mut verbs: Vec<Verb> =
            RANG.verbs.iter().map(|v| Verb { name: v.name, group: v.group, summary: v.summary, task: v.task, run: v.run }).collect();
        verbs.push(Verb { name: "extra", group: "session", summary: "a verb made up for this test", task: "T00.0", run: None });
        let n = verbs.len();
        let help = check_help(&made_up("rang", verbs));
        assert!(n < 25 || is_compact(&help));
        println!("{help}");
    }

    #[test]
    fn verb_help_prints_the_summary_of_every_verb() {
        fn own_help(run: fn(&[String], &mut dyn Write, &mut dyn Write) -> u8) -> String {
            let mut out = Vec::new();
            assert_eq!(run(&["--help".to_string()], &mut out, &mut Vec::new()), 0);
            String::from_utf8(out).unwrap()
        }
        for (table, pkg_fallback) in [(&RANG, false), (&AO, true)] {
            for v in table.verbs {
                let (code, out, err) = run_captured(table, &[v.name, "--help"], pkg_fallback);
                let line = format!("{} {}: {}\n", table.bin, v.name, v.summary);
                assert!(line.len() <= 81, "{} {} --help: a line of more than 80 columns", table.bin, v.name);
                assert_eq!(
                    (code, err.as_str()),
                    (0, ""),
                    "{} {} --help: a built verb either answers --help itself or is in NO_HELP_OF_ITS_OWN",
                    table.bin,
                    v.name
                );
                // A verb with a longer help of its own prints it below the line, as it is.
                let below = match (table.bin, v.name) {
                    ("rang", "agent") => own_help(agent::run),
                    ("rang", "backup") => own_help(backup::run_live),
                    ("rang", "audit") => own_help(audit::run_live),
                    ("rang", "launcher") => own_help(launcher::run),
                    ("rang", "session") => own_help(session::run),
                    ("rang", "repair") => repair::USAGE.to_string(),
                    ("rang", "update") => pkg::update::HELP.to_string(),
                    ("rang", "priv") => privcmd::HELP.to_string(),
                    ("rang", "vault") => vault::HELP.to_string(),
                    ("rang", "remote") => remote::HELP.to_string(),
                    ("rang", "rebuild") => rebuild::HELP.to_string(),
                    ("rang", "usb") => own_help(usb::run),
                    ("rang", "box") => boxes::USAGE.to_string(),
                    ("ao", "--sandbox") => sandbox::USAGE.to_string(),
                    ("rang", "repo") => own_help(boxes::run_repo),
                    ("rang", "power") => power::USAGE.to_string(),
                    ("rang", "brightness") => power::BRIGHTNESS_USAGE.to_string(),
                    ("rang", "cnf") | ("ao", "which") => cnf::USAGE.to_string(),
                    ("rang", "theme") => own_help(|args, out, err| theme::run("theme", args, out, err)),
                    ("rang", "ui") => own_help(|args, out, err| theme::run("ui", args, out, err)),
                    ("rang", "keys") => own_help(keys::run),
                    ("rang", "lock") => own_help(lock::run),
                    ("rang", "net") => own_help(netlogin::run),
                    ("rang", "clip") => own_help(desk::run_clip),
                    ("rang", "win") => own_help(desk::run_win),
                    ("rang", "shot") => own_help(desk::run_shot),
                    ("rang", "open") => own_help(desk::run_open),
                    _ => String::new(),
                };
                assert_eq!(out, format!("{line}{below}"), "{} {} --help", table.bin, v.name);
            }
        }
        // The list names verbs of the two tables.
        for (bin, name) in NO_HELP_OF_ITS_OWN {
            let table = if *bin == "rang" { &RANG } else { &AO };
            assert!(table.bin == *bin && table.verbs.iter().any(|v| v.name == *name), "{bin} {name} is not a verb");
        }
        assert_eq!(own_help(audit::run_live), audit::HELP);
        assert_eq!(own_help(launcher::run), launcher::HELP);
        // Only as the first word after the verb: further on it is the verb's own business.
        let (code, out, err) = run_captured(&RANG, &["status", "--json", "--help"], false);
        assert_eq!((code, out.as_str(), err.as_str()), (2, "", "rang: unknown flag: --help\n"));
        let (code, _, err) = run_captured(&AO, &["add", "htop", "--help"], true);
        assert_eq!((code, err.as_str()), (2, "ao add: unknown flag: --help\n"));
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

    // The table's `run` is what the dispatcher goes by, for every verb of both tables: a row
    // without one gives the stub's answer, a row with one runs that and never answers as a
    // stub. No handler is run here: in the copy of the table each is replaced by one that
    // only says it was called.
    #[test]
    fn a_verb_is_a_stub_exactly_where_its_row_runs_nothing() {
        fn called(args: &[String], out: &mut dyn Write, _: &mut dyn Write) -> u8 {
            let _ = write!(out, "called with {}", args.join(" "));
            7
        }
        for (table, pkg_fallback) in [(&RANG, false), (&AO, true)] {
            let copy = |run: fn(&Verb) -> Option<Run>| {
                made_up(table.bin, table.verbs.iter().map(|v| Verb { name: v.name, group: v.group, summary: v.summary, task: v.task, run: run(v) }).collect())
            };
            let as_it_is = copy(|v| v.run.map(|_| called as Run));
            // The other way round: what is built is a stub here, and what is a stub is built.
            let turned = copy(|v| if v.run.is_some() { None } else { Some(called) });
            for (t, turned) in [(&as_it_is, false), (&turned, true)] {
                for (v, real) in t.verbs.iter().zip(table.verbs) {
                    let built = real.run.is_some() != turned;
                    let expected = if built { (7, "called with --json") } else { (0, "{}\n") };
                    let (code, out, err) = run_captured(t, &[v.name, "--json"], pkg_fallback);
                    assert_eq!((code, out.as_str(), err.as_str()), (expected.0, expected.1, ""), "{} {}", t.bin, v.name);
                }
            }
            // The table itself, where nothing acts: its stubs answer as stubs.
            for v in table.verbs.iter().filter(|v| v.run.is_none()) {
                let (code, out, err) = run_captured(table, &[v.name, "--json"], pkg_fallback);
                assert_eq!((code, out.as_str(), err.as_str()), (0, "{}\n", ""), "{} {}", table.bin, v.name);
            }
        }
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

    // The three tests below stop at `add`'s own argument check (exit 2), before anything is
    // resolved or installed: what they show is where the words were routed.
    #[test]
    fn ao_bare_word_routes_to_add() {
        // "ao nosuchcmd" cannot be an unknown subcommand: a bare word is a package name.
        let (code, _, err) = run_captured(&AO, &["nosuchcmd", "--bogus"], true);
        assert_eq!(code, 2);
        assert_eq!(err, "ao add: unknown flag: --bogus\n");
    }

    #[test]
    fn ao_multi_word_package_list_routes_to_add() {
        let (code, _, err) = run_captured(&AO, &["htop", "vim", "not;a;name"], true);
        assert_eq!(code, 2);
        assert_eq!(err, "ao add: not a package name: not;a;name\n");
    }

    #[test]
    fn ao_add_flag_in_first_place_routes_to_add() {
        let (code, _, err) = run_captured(&AO, &["--yes"], true);
        assert_eq!(code, 2);
        assert_eq!(err, "ao add: missing package name\n");
        // rang has no package shorthand: there the same word is an unknown flag
        let (code, _, err) = run_captured(&RANG, &["--yes"], false);
        assert_eq!(code, 2);
        assert_eq!(err, "rang: unknown flag: --yes\n");
    }

    // F74: a verb after flags is that verb. Every line ends before anything is done.
    #[test]
    fn ao_verb_after_flags_is_the_verb() {
        for (words, want) in [
            (&["--yes", "add"][..], "ao add: missing package name\n"),
            (&["--yes", "rm"], "ao rm: missing package name\n"),
            (&["-y", "--json", "try"], "ao try: missing package name\n"),
            (&["--core", "rm", "not;a;name"], "ao rm: not a package name: not;a;name\n"),
            (&["--yes", "search", "htop"], "ao: unknown flag: --yes\n"),
            // what is a package stays one: after --core, after --, and after another package
            (&["--core", "which", "not;a;name"], "ao add: not a package name: not;a;name\n"),
            (&["--yes", "--", "rm", "not;a;name"], "ao add: not a package name: not;a;name\n"),
            (&["--yes", "htop", "rm", "not;a;name"], "ao add: not a package name: not;a;name\n"),
        ] {
            let (code, out, err) = run_captured(&AO, words, true);
            assert_eq!((code, out.as_str(), err.as_str()), (2, "", want), "{words:?}");
        }
        let (code, out, err) = run_captured(&RANG, &["--json", "status"], false);
        assert_eq!((code, out.as_str(), err.as_str()), (2, "", "rang: unknown flag: --json\n"));
    }

    // F146
    #[test]
    fn version_is_the_recipes_with_the_commit_where_it_is_known() {
        let version = include_str!("../../recipe.conf").lines().find_map(|l| l.strip_prefix("PRODUCT_VERSION=")).unwrap();
        for (table, fallback) in [(&RANG, false), (&AO, true)] {
            let (code, out, err) = run_captured(table, &["--version"], fallback);
            assert_eq!((code, err.as_str()), (0, ""));
            assert!(out.starts_with(&format!("{} {version}", table.bin)) && out.lines().count() == 1, "{out}");
        }
        let plain = format!("rang {version}");
        for none in [None, Some(""), Some("unknown"), Some("unknown-dirty")] {
            assert_eq!(version_line("rang", none), plain);
        }
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(version_line("rang", Some(commit)), format!("{plain} (build 0123456789ab)"));
        assert_eq!(version_line("rang", Some(&format!("{commit}-dirty"))), format!("{plain} (build 0123456789ab-dirty)"));
    }

    #[test]
    fn ao_verbs_check_their_arguments() {
        for verb in ["add", "try", "rm"] {
            let (code, out, err) = run_captured(&AO, &[verb], true);
            assert_eq!(code, 2);
            assert!(out.is_empty());
            assert_eq!(err, format!("ao {verb}: missing package name\n"));
        }
        let (code, _, err) = run_captured(&AO, &["rm", "--promote", "jq"], true);
        assert_eq!(code, 2);
        assert_eq!(err, "ao rm: unknown flag: --promote\n");
    }

    // `rang apply` stops at its own argument check (exit 2) before it looks at the system.
    #[test]
    fn rang_apply_checks_its_arguments() {
        let (code, out, err) = run_captured(&RANG, &["apply", "--bogus"], false);
        assert_eq!(code, 2);
        assert!(out.is_empty());
        assert_eq!(err, "rang apply: unknown flag: --bogus\n");
        let (code, _, err) = run_captured(&RANG, &["apply", "htop"], false);
        assert_eq!(code, 2);
        assert_eq!(err, "rang apply: unexpected argument: htop (the packages are the ones /etc/apk/world names)\n");
        let (code, _, err) = run_captured(&RANG, &["apply", "--commit", "--", "x;id"], false);
        assert_eq!(code, 2);
        assert_eq!(err, "rang apply: unknown flag: --\n");
        // ao has no apply: there the word is a package name, for `add`
        let (code, _, err) = run_captured(&AO, &["apply", "--commit"], true);
        assert_eq!(code, 2);
        assert_eq!(err, "ao add: unknown flag: --commit\n");
    }

    #[test]
    fn help_and_man_page_name_apply() {
        // In the help in either of its forms, and with its summary in `rang apply --help`.
        assert!(named_verbs(&help_text(&RANG)).contains(&"apply"));
        let (code, out, _) = run_captured(&RANG, &["apply", "--help"], false);
        assert_eq!((code, out.as_str()), (0, "rang apply: make the installed packages match /etc/apk/world\n"));
        let man = man_page(&RANG);
        assert!(man.contains(".B apply\n") && man.contains(".SH APPLY\n") && man.contains("\\-\\-commit"));
        assert!(man_page(&AO).contains("/etc/apk/world.lock"));
    }

    #[test]
    fn audit_is_dispatched_to_its_own_code() {
        // `rang audit --help` is the verb's usage, not the stub's "unknown flag", below the
        // line every verb gets from the dispatcher.
        let (code, out, _) = run_captured(&RANG, &["audit", "--help"], false);
        assert_eq!(code, 0);
        assert_eq!(out, format!("rang audit: list installed packages with known security fixes pending\n{}", audit::HELP));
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
        assert!(named_verbs(&help_text(&RANG)).contains(&"audit"));
        let man = man_page(&RANG);
        assert!(man.contains(".SH AUDIT\n") && man.contains("4 no verdict"));
        assert!(!man_page(&AO).contains("AUDIT"));
    }

    #[test]
    fn rang_cnf_is_ao_which() {
        // Both names run the same code, each under the name that was typed: the usage error.
        let (code, out, err) = run_captured(&RANG, &["cnf"], false);
        assert_eq!((code, out.as_str()), (2, ""));
        assert!(err.starts_with("rang cnf: which command?\nusage: ao which [--json] <command>\n"), "{err}");
        let (code, _, err) = run_captured(&AO, &["which"], true);
        assert_eq!(code, 2);
        assert!(err.starts_with("ao which: which command?\n"), "{err}");
        let (code, _, err) = run_captured(&RANG, &["cnf", "--bogus", "htop"], false);
        assert_eq!(code, 2);
        assert!(err.starts_with("rang cnf: unknown flag: --bogus\n"), "{err}");
        // `--help` of either: its row, then the usage of the lookup.
        let usage = "usage: ao which [--json] <command>\n       rang cnf [--json] <command>   (the same)\n";
        let (code, out, _) = run_captured(&AO, &["which", "--help"], true);
        assert_eq!((code, out), (0, format!("ao which: say what a command that was not found is and how to get it\n{usage}")));
        let (code, out, _) = run_captured(&RANG, &["cnf", "--help"], false);
        assert_eq!((code, out), (0, format!("rang cnf: the same as ao which: what a command that was not found is\n{usage}")));
        // Not a stub: with --json and no command it is a usage error, not `{}`.
        let (code, out, _) = run_captured(&AO, &["which", "--json"], true);
        assert_eq!((code, out.as_str()), (2, ""));
        let (code, out, _) = run_captured(&RANG, &["cnf", "--json"], false);
        assert_eq!((code, out.as_str()), (2, ""));
        // The other way round there is nothing: rang has no `which`, and for ao `cnf` is a
        // package name like any other word.
        let (code, _, err) = run_captured(&RANG, &["which", "htop"], false);
        assert_eq!((code, err.as_str()), (2, "rang: unknown subcommand: which\n"));
        let (code, _, err) = run_captured(&AO, &["cnf", "--bogus"], true);
        assert_eq!((code, err.as_str()), (2, "ao add: unknown flag: --bogus\n"));
        // Each is a row of its table, and ao(1) has the section.
        assert!(help_text(&AO).contains("\n  which      say what a command that was not found is and how to get it\n"));
        assert!(named_verbs(&help_text(&RANG)).contains(&"cnf"));
        assert!(man_page(&AO).contains(".SH WHICH\n") && man_page(&RANG).contains(".B cnf\nthe same as ao which"));
    }

    #[test]
    fn man_pages_up_to_date() {
        assert_eq!(man_page(&RANG), include_str!("../../docs/man/rang.1"));
        assert_eq!(man_page(&AO), include_str!("../../docs/man/ao.1"));
    }
}
