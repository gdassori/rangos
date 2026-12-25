//! Shared subcommand-table dispatcher for the `rang` and `ao` binaries (T03.10).
//! Spec: plan/design/03-base-system.md D03.14, plan/design/00-cross-area.md X16.
//!
//! The dispatcher owns argv parsing, `--help`, the man page and exit codes only.
//! A verb's real logic belongs to the task named in its `task` field; until that
//! task lands, the verb runs as a stub here (prints `{}` for `--json`, otherwise
//! a one-line notice, and exits 0). Landed so far: `ao --app` (T05.9, `app`),
//! `ao add`, `ao try`, `ao rm` (T05.2, `pkg`; T06.1, `vendor`: a package from its vendor's
//! own repository), `rang agent` (T06.1, `agent`; T06.8, `agentfile`: the file an agent
//! is defined by), `rang apply` (T05.11, `pkg`) and `ao which` (T05.6, `cnf`).
//!
//! A first word runs something only if it is a row of the binary's table or an alias
//! declared in `ALIASES` (`named`); for `ao`, any other word that is not a flag is a
//! package name for `add`.
use std::io::Write;
use std::process::ExitCode;

pub mod agent;
mod agentfile;
pub mod apkver;
pub mod app;
pub mod audit;
pub mod backup;
mod cnf;
pub mod etcown;
pub mod json;
pub mod pkg;
mod sha256;
mod sub;
pub mod vendor;
pub mod worldlock;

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
        Verb { name: "backup", summary: "back up and restore user data and /etc (restic)", task: "T04.5" },
        Verb { name: "usb", summary: "write and verify an installer image to a USB disk", task: "T11.7" },
        Verb { name: "agent", summary: "list, choose, check, log in to, start and ask the coding agents", task: "T06.1" },
        Verb { name: "channel", summary: "switch the update channel (stable/beta)", task: "T11.6" },
        Verb { name: "update", summary: "check, apply or roll back a signed update", task: "T11.6" },
        Verb { name: "rebuild", summary: "rebuild the OS from /data/recipe into a new slot", task: "T02.13" },
        Verb { name: "apply", summary: "make the installed packages match /etc/apk/world", task: "T05.11" },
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
        Verb { name: "add", summary: "install a package and record it in /etc (bare-word default)", task: "T05.2" },
        Verb { name: "try", summary: "install a package until the session ends, not recorded", task: "T05.2" },
        Verb { name: "rm", summary: "remove a package and record it in /etc", task: "T05.2" },
        Verb { name: "--deb", summary: "install a .deb into the Debian box", task: "T05.3" },
        Verb { name: "--app", summary: "install into the /data apps sysroot", task: "T05.9" },
        Verb { name: "mise", summary: "install a language runtime via mise", task: "T05.7" },
        Verb { name: "search", summary: "search available packages", task: "T05.2" },
        Verb { name: "list", summary: "list installed packages", task: "T05.2" },
        Verb { name: "info", summary: "show package information", task: "T05.2" },
        Verb { name: "which", summary: "say what a command that was not found is and how to get it", task: "T05.6" },
    ],
};

/// Another name for a row: `<bin> <name>` runs what `<of_bin> <of_verb>` runs.
pub struct Alias {
    pub bin: &'static str,
    pub name: &'static str,
    /// The row it stands for: the binary and the verb.
    pub of_bin: &'static str,
    pub of_verb: &'static str,
    /// Why the name is there, as the end of a sentence.
    pub why: &'static str,
}

/// Every alias there is. An alias has no line in `--help`: the row it stands for has one,
/// `<bin> <name> --help` says in one line what it is, and the man page of its binary
/// lists it (ALIASES). A name that is neither a row nor declared here runs nothing.
pub const ALIASES: &[Alias] = &[
    // D05.6: the lookup is `ao which` since ruling 1.27; the name it had before stays.
    Alias { bin: "rang", name: "cnf", of_bin: "ao", of_verb: "which", why: "the name the lookup had first, kept for one release" },
];

fn table_of(bin: &str) -> Option<&'static Table> {
    [&RANG, &AO].into_iter().find(|t| t.bin == bin)
}

/// What the first word of a command line names.
enum Named<'a> {
    Row(&'a Verb),
    /// An alias, and the row it stands for.
    Alias(&'static Alias, &'static Verb),
}

/// The row or the alias `word` is in `table`: the only words that run a verb.
fn named<'a>(table: &'a Table, word: &str) -> Option<Named<'a>> {
    if let Some(v) = table.verbs.iter().find(|v| v.name == word) {
        return Some(Named::Row(v));
    }
    let alias = ALIASES.iter().find(|a| a.bin == table.bin && a.name == word)?;
    let row = table_of(alias.of_bin)?.verbs.iter().find(|v| v.name == alias.of_verb)?;
    Some(Named::Alias(alias, row))
}

/// Runs one invocation: `args` is argv without the program name.
/// `pkg_fallback`: when true (ao), a first word that matches no verb and is not
/// a flag is a package name and routes to the `add` verb (X16: `ao <pkg>...`); so does
/// one of `add`'s own flags in first place (`ao --yes htop`).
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
        None => {
            let _ = writeln!(err, "usage: {} <verb> [--json] [args...]", table.bin);
            return 2;
        }
        _ => {}
    }
    let word = args[0].as_str();
    let rest = &args[1..];
    match named(table, word) {
        Some(Named::Row(v)) => return run_row(table.bin, v, &format!("{} {}", table.bin, v.name), rest, out, err),
        Some(Named::Alias(a, row)) => {
            // An alias says what it is; everything else is the row's own.
            if rest.first().map(String::as_str) == Some("--help") {
                let _ = writeln!(out, "{} {}: the same as {} {} ({}): {}", a.bin, a.name, a.of_bin, a.of_verb, a.why, row.summary);
                return 0;
            }
            return run_row(a.of_bin, row, &format!("{} {}", a.bin, a.name), rest, out, err);
        }
        None => {}
    }
    // `ao htop`, `ao --yes htop`: the package shorthand, with all words handed to `add`.
    let add_flag = matches!(word, "--yes" | "-y" | "--json" | "--core" | "--");
    if pkg_fallback && (add_flag || !word.starts_with('-')) {
        return pkg::run_user(pkg::Verb::Add, args, out, err);
    }
    if word.starts_with('-') {
        let _ = writeln!(err, "{}: unknown flag: {word}", table.bin);
        return 2;
    }
    let _ = writeln!(err, "{}: unknown subcommand: {word}", table.bin);
    2
}

/// Runs the row `v` of the table of `bin` with the words after it. `called` is what was
/// typed for it, the binary and the verb or an alias: a verb that names itself in what it
/// says uses that.
fn run_row(bin: &str, v: &Verb, called: &str, rest: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    // Verbs whose owning task has landed run their real implementation (T05.9: `--app`,
    // D05.2; T05.2: `add`, `try`, `rm`, D05.1; T06.1: `rang agent`, D06.1); every other
    // verb is still a stub.
    if bin == "rang" && v.name == "agent" {
        return agent::run(rest, out, err);
    }
    if bin == "ao" {
        match v.name {
            "--app" => return app::run_live(rest, out, err),
            "add" => return pkg::run_user(pkg::Verb::Add, rest, out, err),
            "try" => return pkg::run_user(pkg::Verb::Try, rest, out, err),
            "rm" => return pkg::run_user(pkg::Verb::Rm, rest, out, err),
            // T05.6 (D05.6): the lookup for a command that was not found.
            "which" => return cnf::run(called, rest, out, err),
            _ => {}
        }
    }
    // T05.11 (X22): `rang apply`.
    if bin == "rang" && v.name == "apply" {
        return pkg::run_apply_user(rest, out, err);
    }
    // T04.5: `rang backup` is real too (D04.11); it parses its own words, `--help` included.
    if bin == "rang" && v.name == "backup" {
        return backup::run_live(rest, out, err);
    }
    // T09.6: `rang audit` is real too (D09.10); `rang audit --help` is its own usage.
    if bin == "rang" && v.name == "audit" {
        return audit::run_live(rest, out, err);
    }
    run_stub(bin, v, rest, out, err)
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
    if ALIASES.iter().any(|a| a.bin == table.bin) {
        s += ".SH ALIASES\n";
        s += "A name that is not in the list above and runs a verb all the same. It has no line in \\-\\-help; followed by \\-\\-help it says in one line what it stands for.\n";
        for a in ALIASES.iter().filter(|a| a.bin == table.bin) {
            s += ".TP\n";
            s += &format!(".B {}\n", a.name);
            s += &format!("The same as \\fB{} {}\\fR, with the same arguments and exit status ({}): see \\fB{}\\fR(1).\n", a.of_bin, a.of_verb, a.why, a.of_bin);
        }
    }
    if table.bin == "ao" {
        s += ".SH PACKAGE SHORTHAND\n";
        s += "A bare word that matches no verb and is not a flag is a package name for \\fBao add\\fR: \\(lqao htop\\(rq is short for \\(lqao add htop\\(rq. Only an unrecognized leading flag is a usage error.\n";
        s += ".SH PACKAGES\n";
        s += "\\fBadd\\fR, \\fBtry\\fR and \\fBrm\\fR take one or more package names and the flags \\-\\-yes (do not ask; required where there is no terminal) and \\-\\-json. They print the route and the plan, ask, and then run as root: directly when called by root, otherwise through doas, which asks for the account password. \\fBadd\\fR and \\fBrm\\fR record the change as one commit in the /etc git repository (\\(lqadd: htop\\(rq, \\(lqrm: htop\\(rq). \\fBtry\\fR makes no commit: the package is removed when the session that tried it ends (that session's tries only), by the service os\\-try\\-gc at the next boot, or by \\(lqrc\\-service os\\-try\\-gc start\\(rq (everything still being tried); \\(lqao try \\-\\-promote htop\\(rq or \\(lqao htop\\(rq keeps it instead. A package recorded in /etc is never removed by that cleanup, which removes nothing at all when the record cannot be read.\n";
        s += ".PP\n";
        s += "Each of those commits also holds /etc/apk/world.lock, the exact installed set, written under the same lock and put back with the change when it cannot be recorded (a file that cannot be put back is named); a package that is only being tried is never in it (see \\fBrang\\fR(1), APPLY). A lock file that is there and cannot be read as one stops \\fBadd\\fR, \\fBtry\\fR and \\fBrm\\fR with exit status 1 before anything is changed.\n";
        s += ".PP\n";
        s += "Requests are carried out one at a time, under one lock held from the first look at /etc to the commit or the undoing of the change. A request made while another one is running says so and waits for it, 120 seconds at most; then it gives up with exit status 1 and has changed nothing. The lock is gone when the process that holds it ends, however it ends.\n";
    }
    if table.bin == "ao" {
        s += ".SH VENDOR REPOSITORIES\n";
        s += "\\(lqao claude\\-code\\(rq installs Claude Code from its vendor's own apk repository. Before the install the root half adds the line of that repository to /etc/apk/repositories and its signing key to /etc/apk/keys/claude\\-code.rsa.pub. The key is downloaded without privileges and written only if its SHA\\-256 is the one pinned in ao; a key already at that path with another SHA\\-256 is refused, and nothing is changed. bash is installed with it, in the same transaction: the agent runs commands with it, and its package does not depend on it. The line, the key and both names in /etc/apk/world are one commit, \\(lqadd: claude\\-code bash\\(rq; if the install fails, all of it is taken out again: the repositories file gets back its exact bytes, mode and owner, a file that was not there is gone again, and a failure to undo is reported as that. The line is added to the file as it is, byte for byte. The install is refused, before anything is changed, while /etc/apk/repositories or the key's path has changes that are not committed in /etc: the record would otherwise lack them, or take in an edit nobody asked ao to record. Such a package is installed, not tried: \\fBao try\\fR refuses it.\n";
    }
    if table.bin == "ao" {
        s += &cnf::man();
    }
    if table.bin == "rang" {
        s += &agent::man();
    }
    if table.bin == "rang" {
        s += ".SH APPLY\n";
        s += "\\fBapply\\fR makes the installed packages match /etc/apk/world, after that file was edited by hand or checked out of the /etc git repository: it installs what the file names and is missing, removes what is no longer needed, rewrites /etc/apk/world.lock and commits both files (\\(lqapply: +tree \\-htop\\(rq, or \\(lqapply: 1 installed\\(rq when the world file itself was already committed). It takes \\-\\-commit and \\-\\-json and no other word, asks nothing, and runs as root: directly when called by root, otherwise through doas, which asks for the account password. It holds the lock every \\fBao\\fR package operation holds.\n";
        s += ".PP\n";
        s += "/etc/apk/world.lock is the exact installed set. Its first line names the world file the set was resolved from (\\(lq# world: \\(rq and the entries, sorted); then comes one line per installed package, dependencies included, as name=version, a blank and the checksum apk's database of installed packages records for it (the C: field of /lib/apk/db/installed), sorted. \\fBao add\\fR and \\fBao rm\\fR write it in the same commit as /etc/apk/world, and the installer writes it into the first commit. When the world file and the installed packages are what the lock file says and nothing is uncommitted, \\fBapply\\fR says there is nothing to do and changes nothing: no file is written and apk is not run (while a package is being tried, one simulated removal tells what belongs to the try).\n";
        s += ".PP\n";
        s += "\\fBapply\\fR refuses, with exit status 1 and nothing changed, when /etc has uncommitted changes (what a package being tried changed does not count). With \\-\\-commit, an uncommitted edit of /etc/apk/world is committed together with the result; any other uncommitted file is still refused and has to be committed first. It also refuses a lock file that cannot be read as one, and a world file that no longer lists a protected package. The commit holds the two files and what is established as the change of the packages apk installed, removed or replaced, and nothing else. Established is: a file one of those packages owns under /etc, by apk's database; a change of /etc/shells that adds or removes only whole lines, each the path of a file of those packages; a change of /etc/passwd, /etc/group or /etc/shadow that adds or removes only whole lines for accounts and groups named in the scripts of those packages (in /etc/group also members so named, on a line that stays), with the backup the account tools leave next to the file; a symbolic link, in a directory of such a package that has a script, to a file of those packages (the links of a certificate store); and the files a package script is known to write, the certificate bundle and the machine id. Whatever else changed in /etc while it ran is not committed and stays exactly as it is, on disk and in the index: one line, \\(lqleft uncommitted, cannot tell whose change\\(rq, names the paths (never a line of a file), \\-\\-json lists them as \\(lquncommitted\\(rq, and the exit status is still 0, because the package change is recorded. Every path of the commit is read once, and the commit holds what was read: a file that is changed after that keeps the change, which is not committed and is named in the same line. The next \\fBapply\\fR refuses until root has committed them or taken them back. A path somebody staged meanwhile is neither committed nor unstaged. Staged before the paths of the commit were read, it is left out of the commit (named as a conflict when a script may have changed the same file). Staged after that, the commit holds the path as it was read, what was staged stays staged and the file is not touched: a line \\(lqleft uncommitted, staged by somebody while this ran and left staged\\(rq names the path, and \\-\\-json lists it. While the commit is entered, \\fBapply\\fR holds the lock file of the repository's index (index.lock in /etc/.git) the way git does, for the time of three git commands: a git command that stages or commits in that moment stops with git's own message about that file and can be run again. When that file is there already and stays for a second (another git command is using the repository, or one was stopped and left it behind), \\fBapply\\fR names it, says how root removes it, and changes nothing. If somebody else committed to /etc while it ran, nothing is recorded on top of that commit: the change is taken back and the message says so. When apk fails, the packages are put back as they were and /etc is left as it was; if something cannot be put back, the message names it and does not say so, and the exit status is 1. A package that has to be installed comes in the version the repositories offer now, and the new lock file records it.\n";
        s += ".SH BACKUP\n";
        s += "\\fBrang backup\\fR \\fIcommand\\fR [\\-\\-root \\fIdir\\fR] [\\-\\-json], run as root, with the restic package installed. Commands: \\fBinit\\fR \\fIrepository\\fR [\\-\\-key\\-file \\fIfile\\fR] creates the repository or connects to an existing one and stores its key in a file only root can read; a generated key is shown once. \\fBrun\\fR takes a snapshot and applies the retention rules to the snapshots of this machine only; when the machine has no host name (etc/hostname) the snapshot is taken, retention is skipped, the command says so and still exits 0. \\fBlist\\fR lists the snapshots. \\fBrestore\\fR \\fIsnapshot\\fR [\\fIpath\\fR...] writes a snapshot (\\(lqlatest\\(rq or an id) back, or only the named paths; a file that belongs to the machine (the \\fBlocal\\fR rules: fstab, crypttab, machine\\-id, SSH host keys) is left as it is unless it is named itself \\- naming a directory above it does not restore it \\- and the command lists what it left. \\fBcheck\\fR verifies the repository. \\fBrules\\fR prints the include, exclude, local and keep rules in effect; a machine replaces them with its own rules file, but .claude/.credentials.json is never backed up, in any directory, and no rules file can change that. Exit status: 0 done, 1 failed (not initialised, no restic, restic failed), 2 usage error, 3 not root. \\fBrang backup \\-\\-help\\fR prints the same in short.\n";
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
        assert!(help_text(&RANG).contains("\n  apply      make the installed packages match /etc/apk/world\n"));
        let man = man_page(&RANG);
        assert!(man.contains(".B apply\n") && man.contains(".SH APPLY\n") && man.contains("\\-\\-commit"));
        assert!(man_page(&AO).contains("/etc/apk/world.lock"));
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

    /// Every word that may stand first on a command line of either binary: the rows of
    /// both tables, the aliases, and words that are neither.
    fn first_words() -> Vec<&'static str> {
        let mut words: Vec<&str> = RANG.verbs.iter().chain(AO.verbs).map(|v| v.name).collect();
        words.extend(ALIASES.iter().flat_map(|a| [a.name, a.of_verb]));
        words.extend(["cnf2", "whic", "nosuchcmd", "", "--help", "--man", "CNF", "htop"]);
        words
    }

    // The condition of the alias (T05.6): a name runs a verb only if it is a row of the
    // binary's help or an alias declared in ALIASES, which the man page lists.
    #[test]
    fn only_rows_and_declared_aliases_name_a_verb() {
        for table in [&RANG, &AO] {
            let help = help_text(table);
            let man = man_page(table);
            for word in first_words() {
                let row = table.verbs.iter().any(|v| v.name == word);
                let alias = ALIASES.iter().find(|a| a.bin == table.bin && a.name == word);
                match named(table, word) {
                    Some(Named::Row(v)) => {
                        assert!(row && v.name == word, "{} {word}", table.bin);
                        assert!(help.lines().any(|l| l.split_whitespace().next() == Some(word)), "{} --help has no line for {word}", table.bin);
                    }
                    Some(Named::Alias(a, of)) => {
                        let declared = alias.unwrap_or_else(|| panic!("{} {word} runs a verb and is not declared", table.bin));
                        assert!(a.bin == declared.bin && a.name == declared.name && of.name == a.of_verb);
                        assert!(man.contains(&format!(".SH ALIASES\n")) && man.contains(&format!(".TP\n.B {word}\nThe same as \\fB{} {}\\fR", a.of_bin, a.of_verb)), "{}(1) does not list the alias {word}", table.bin);
                    }
                    None => assert!(!row && alias.is_none(), "{} {word} is a row or an alias and names nothing", table.bin),
                }
                // What `named` does not know is run by nothing: it is an unknown subcommand or
                // flag, or for ao the name of a package (shown by add's own argument check).
                if named(table, word).is_none() && !word.is_empty() && word != "--help" && word != "--man" {
                    let (code, out, err) = run_captured(table, &[word, "--no-such-flag"], table.bin == "ao");
                    assert_eq!(code, 2, "{} {word}", table.bin);
                    assert!(out.is_empty());
                    let want = match (table.bin, word.starts_with('-')) {
                        ("ao", false) => "ao add: unknown flag: --no-such-flag\n".to_string(),
                        (bin, true) => format!("{bin}: unknown flag: {word}\n"),
                        (bin, false) => format!("{bin}: unknown subcommand: {word}\n"),
                    };
                    assert_eq!(err, want, "{} {word}", table.bin);
                }
            }
        }
        // Every alias is sound: its own binary has no row of that name, the row it stands
        // for is there and is a line of that binary's help, and no name is declared twice.
        for (i, a) in ALIASES.iter().enumerate() {
            let own = table_of(a.bin).expect("the binary of an alias");
            let of = table_of(a.of_bin).expect("the binary of the row");
            assert!(!own.verbs.iter().any(|v| v.name == a.name), "{} {} is a row and an alias", a.bin, a.name);
            assert!(of.verbs.iter().any(|v| v.name == a.of_verb), "{} {}: no row {} {}", a.bin, a.name, a.of_bin, a.of_verb);
            assert!(help_text(of).contains(&format!("\n  {:<10} ", a.of_verb)));
            assert!(!help_text(own).lines().any(|l| l.split_whitespace().next() == Some(a.name)), "an alias has no line in --help");
            assert!(!ALIASES[..i].iter().any(|b| b.bin == a.bin && b.name == a.name));
            assert!(matches!(named(own, a.name), Some(Named::Alias(..))));
        }
    }

    #[test]
    fn rang_cnf_is_ao_which() {
        // The alias says what it is, in one line.
        let (code, out, err) = run_captured(&RANG, &["cnf", "--help"], false);
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(out, "rang cnf: the same as ao which (the name the lookup had first, kept for one release): say what a command that was not found is and how to get it\n");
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
        // `ao which --help` is the verb's own usage.
        let (code, out, _) = run_captured(&AO, &["which", "--help"], true);
        assert_eq!((code, out.as_str()), (0, "usage: ao which [--json] <command>\n       rang cnf [--json] <command>   (the same)\n"));
        // Not a stub: with --json and no command it is a usage error, not `{}`.
        let (code, out, _) = run_captured(&AO, &["which", "--json"], true);
        assert_eq!((code, out.as_str()), (2, ""));
        // The other way round there is nothing: rang has no `which`, and for ao `cnf` is a
        // package name like any other word.
        let (code, _, err) = run_captured(&RANG, &["which", "htop"], false);
        assert_eq!((code, err.as_str()), (2, "rang: unknown subcommand: which\n"));
        let (code, _, err) = run_captured(&AO, &["cnf", "--bogus"], true);
        assert_eq!((code, err.as_str()), (2, "ao add: unknown flag: --bogus\n"));
        // The row is in ao's help and both man pages say where the lookup is.
        assert!(help_text(&AO).contains("\n  which      say what a command that was not found is and how to get it\n"));
        assert!(man_page(&AO).contains(".SH WHICH\n") && man_page(&RANG).contains(".SH ALIASES\n"));
        assert!(!man_page(&AO).contains(".SH ALIASES\n"));
    }

    #[test]
    fn man_pages_up_to_date() {
        assert_eq!(man_page(&RANG), include_str!("../../docs/man/rang.1"));
        assert_eq!(man_page(&AO), include_str!("../../docs/man/ao.1"));
    }
}
