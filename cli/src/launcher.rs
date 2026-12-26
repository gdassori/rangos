//! `rang launcher` (plan/design/08-session-ui.md D08.10): the launcher is a program of its
//! own, `/usr/libexec/os/os-launcher`, built from the `views/` workspace next to `vw`.
//! `rang` only starts it with the words that follow the verb, so `rang` links none of it
//! and the two are built, tested and sized apart.
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::Command;

/// Where the image has the launcher (`build.sh` installs it there).
pub const HELPER: &str = "/usr/libexec/os/os-launcher";

/// The section of rang(1) on `rang launcher`; `rang launcher --help` is the short form.
pub const MAN: &str = "\
.SH LAUNCHER
The launcher is the small text box that starts programs. Of it, \\fBrang launcher\\fR has two commands so far; both only read.
.TP
.B rang launcher query \\fR[\\-\\-json] [\\-\\-] \\fItext\\fR
Prints the rows the launcher shows for the typed line \\fItext\\fR (one argument: put it in quotes), best first, eight at most, and what Enter would do on each. Nothing is run. With an empty text it prints the pinned rows and the five most used ones. A row is a \\fBprogram\\fR (an executable in the directories of the login PATH: /usr/local/sbin, /usr/local/bin, /usr/sbin, /usr/bin, /sbin, /bin and ~/.local/bin; the PATH of the calling shell is not read), an \\fBapp\\fR (a .desktop file in /usr/share/applications or ~/.local/share/applications; one with Terminal=false is listed in a graphical session only), a \\fBview\\fR, a \\fBsystem\\fR action, or \\fBinstall\\fR (a command of the commands database that is not installed: Enter installs nothing, it offers the choice). The first word of the line is matched against the names, the other words are the program's arguments. The line is split into words with \\(aq..\\(aq and \\(dq..\\(dq and nothing else: no variable, glob, tilde or command substitution, no pipe.
.IP
The order: a name equal to the word, then a name starting with it, then a word inside the name starting with it, then a name holding its letters in order, then (from three letters on) a description holding it; inside each of these, programs and apps, then views, then system actions, then what can be installed; then pinned rows, then the rows used most and most recently, then the shorter name. A row from the user's own directories is marked \\fBuser\\fR and comes after a row of the system with the same name.
.IP
What Enter would run is an argv whose first element is an absolute path; every other element is a word of the line or of the row's own command, never a string read by a shell. The one exception is the row \\(lqRun in a shell\\(rq, shown first when the line holds |, >, &&, ; or $( outside quotes: it hands the line, as one argument, to bash \\-lc. With \\-\\-json the output is an array, one row per line, each with \\fBkind\\fR, \\fBname\\fR and, for a row that runs something, \\fBargv\\fR first; \\fBaction\\fR is run, offer, alias, note or none (with \\fBerror\\fR saying why).
.TP
.B rang launcher bench \\fR[\\-\\-json]
Measures the launcher on a made-up system of 15000 rows written under the temporary directory and removed afterwards: \\fBindex_ms\\fR, the time to read all the rows when they were read before (the 95th percentile of 20 runs; budget 30), and \\fBkeystroke_p95_ms\\fR, the time from a typed line to its rows (the 95th percentile of 600 lines; budget 16). Exit status 1 when over a budget. It uses no network.
.PP
Files of the user: ~/.config/\\fIid\\fR/launcher (\\(lqpin = program tmux\\(rq pins a row, one line each; \\(lqhistory = off\\(rq), ~/.local/state/\\fIid\\fR/launcher/history.tsv (what was launched, and when) and, under ~/.cache or $XDG_CACHE_HOME, \\fIid\\fR/launcher/index (the names of the programs of the system's directories and the commands database, read again whenever one of those changes; it is never what decides what a row runs). \\fIid\\fR is the ID of /etc/os\\-release on the live system.
";

/// `rang launcher --help`, below the summary line the dispatcher prints for every verb:
/// the usage of the two commands. It is printed here, not by the helper, so that asking
/// what the verb does starts nothing and works where the helper is not installed. The
/// helper prints the same text for `--help`; test/launcher.sh compares the two in the image.
pub const HELP: &str = "\
usage: rang launcher query [--json] [--] <text>
       rang launcher bench [--json]
";

/// `--help` as the first word prints `HELP` and exits 0. Anything else starts the launcher
/// in place of this process, with the words after the verb, and returns only when it could
/// not be started: exit status 1.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if args.first().map(String::as_str) == Some("--help") {
        let _ = write!(out, "{HELP}");
        return 0;
    }
    run_helper(HELPER, args, err)
}

/// A helper that is not there is reported without trying to start it: a failed `exec`
/// leaves this process with the signal dispositions it had set up for the new program
/// (a write to a closed pipe would then kill it), which a caller that goes on must not get.
fn run_helper(helper: &str, args: &[String], err: &mut dyn Write) -> u8 {
    let e = match std::fs::metadata(helper) {
        Err(e) => e,
        Ok(_) => Command::new(helper).args(args).exec(),
    };
    let _ = writeln!(err, "rang launcher: cannot run {helper}: {e}");
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_helper_is_a_failure_that_names_it() {
        let mut err = Vec::new();
        let code = run_helper("/nonexistent/os-launcher", &["query".to_string(), "tm".to_string()], &mut err);
        assert_eq!(code, 1);
        assert!(String::from_utf8(err).unwrap().starts_with("rang launcher: cannot run /nonexistent/os-launcher: "));
    }

    /// `--help` is answered here. Had the helper been started, this process would have been
    /// replaced by it, or the call would have returned 1 with a line on the error stream.
    #[test]
    fn help_is_printed_without_starting_the_helper() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run(&["--help".to_string()], &mut out, &mut err), 0);
        assert_eq!(String::from_utf8(out).unwrap(), HELP);
        assert!(err.is_empty());
        assert!(HELP.lines().all(|l| l.len() <= 80));
    }

    #[test]
    fn the_helper_is_an_absolute_path_under_libexec() {
        assert!(HELPER.starts_with("/usr/libexec/os/"));
    }
}
