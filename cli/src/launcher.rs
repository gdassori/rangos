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
The launcher is the small text box that starts programs.
.TP
.B rang launcher \\fR[\\-\\-plain] [\\-\\-dry\\-run] [\\-\\-print\\-timings] [\\-\\-home] [\\-\\-popup] [\\-\\-notice \\fIfile\\fR]
The launcher, in this terminal: a box 76 columns wide with the typed line, the rows for it (as \\fBquery\\fR below orders them) and a last line that says what Enter will run, as an argv; the status fields are on the last row of the screen. Typing filters; Up and Down (Ctrl\\-p, Ctrl\\-n) move; Tab completes the name of the selected row and, pressed again, goes to the next row; Enter runs the selected row with the words typed after the name as its arguments; Alt+1 to Alt+9 run the row of that number (on that of the agent they only select it); Alt+Enter runs the selected row too (never that of the agent) and, in an empty box, starts the login shell of the account; Up in an empty box brings back earlier lines; a pasted text goes into the line and runs nothing, a line end in it is a blank (where the terminal marks a paste, as nearly all do); Ctrl\\-u clears the box, Ctrl\\-w deletes a word; Esc and Ctrl\\-c clear the box and, in an empty box, leave the launcher; F1 lists the keys.
.IP
A program runs in the foreground of the terminal, on the screen the launcher was started from, and the box comes back when it ends. When it ends with a status other than 0, or after less than 1.5 seconds, its output stays with the line \\(lq[exit N] press a key\\(rq until a key is pressed. (The login shell by itself holds the screen only when both are so: its status is that of the last command typed in it.) Ctrl\\-Z stops it and shows it as a row \\fBsuspended\\fR: Enter there resumes it, Ctrl\\-k ends it, and no other program is started meanwhile. Enter on a view opens it with \\fBvw run\\fR. A system action runs its \\fBrang\\fR verb, and \\fBsuspend\\fR, \\fBreboot\\fR and \\fBpower off\\fR ask first: y runs it, any other key does not. \\fBupdate\\fR lists what an update of the system would change, and that stays until a key is pressed. The actions that do nothing in this version (\\fBlock\\fR, \\fBdisplay\\fR and \\fBnetwork\\fR) and graphical programs are listed and run nothing; the last line says so. A launch is written to the history file below unless the line started with a blank.
.IP
A command that is not installed has a row \\fBinstall\\fR. Enter there installs nothing: the launcher asks \\(lqao which \\-\\-json\\(rq (\\fBao\\fR(1), WHICH) how the command gets here, and the last line becomes the choice \\(lq[a] install  [t] try  Esc\\(rq, or says why it cannot be installed from here. a and t run the command \\fBao\\fR gave for each, in the foreground: \\fBao\\fR shows its plan, asks its own question and asks for the password. When it ends with status 0 the command that was typed runs, with its arguments; otherwise nothing more does. A route other than the system's packages has no \\(lqtry\\(rq. Any other key leaves the choice where it is.
.IP
The last row, \\(lqAsk \\fIagent\\fR\\(rq, hands the typed line to the active agent (the one chosen with \\(lqrang agent use\\(rq): Enter there, and nothing else, runs \\(lqrang agent start \\fIagent\\fR \\-\\-message \\fIline\\fR\\(rq with the line as one argument, as it was typed, and the agent starts with it. It is the first row, which Enter acts on, only when nothing else matches or when the line starts with \\fB?\\fR, which is not part of what is handed over. A line its definition has no safe way to hand over is refused, and nothing is run (AGENT, \\fB\\-\\-message\\fR). Nothing is sent, and no agent is asked, while the line is typed; what was sent is not written to the history. With no agent chosen the row reads \\(lqSet up an agent\\(rq, runs \\(lqrang agent login\\(rq, and the line goes nowhere.
.IP
An entry of the vault (VAULT) is a row \\fBvault\\fR, by its name alone. On the desktop Enter runs \\(lqrang vault copy \\fIname\\fR\\(rq: console 12 asks, and after the yes the first line of the secret is in the clipboard for 45 seconds, also when the launcher has ended meanwhile. A console has no clipboard: Enter runs \\(lqrang vault show \\-\\-briefly \\fIname\\fR\\(rq there, which takes the secret off the screen again. The launcher never has the secret, and which entry was chosen is not written to the history; these rows cannot be pinned and are not among the most used.
.IP
\\fB\\-\\-popup\\fR is for the popup of tmux that M\\-Space opens inside \\(lqrang session\\(rq: what is chosen runs in a window of its own, named after it, in the directory of the pane the popup was opened over, and the popup closes. Its output is held as above. An install stays in the popup until the command it was for can run. (Such a window runs \\(lqos\\-launcher run\\(rq, which is for it only.) It is refused with \\fB\\-\\-plain\\fR and when the terminal cannot place the cursor: the line prompt below opens no window.
.IP
With \\fB\\-\\-plain\\fR, or when the terminal cannot place the cursor (TERM is dumb or not set, the input or the output is not a terminal), the launcher is a line prompt that writes no escape sequence: \\(lq> \\(rq and the line; Tab prints the rows as numbered lines; Enter runs the first, Alt+1 to Alt+9 (or Esc, then the digit) the one of that number, and the agent gets a line only when it starts with ?, and on Enter only; the choice of an install is a question of its own, where Enter is for nothing; Ctrl\\-d or the end of the input leaves. \\fB\\-\\-dry\\-run\\fR says what would run (\\(lqwould run: \\(rq and the argv) and runs nothing. \\fB\\-\\-print\\-timings\\fR prints on leaving, to the standard error, \\fBfirst_frame_ms\\fR (from the start of the program to its first frame) and \\fBrows_frame_ms\\fR (to the first frame that has the rows). \\fB\\-\\-home\\fR is for a launcher that is the first screen of its console: Esc in an empty box does not leave it, and the system action \\fBlog out\\fR does. The first console starts it so after a login: \\fBlog out\\fR ends the session, \\fBexit\\fR in a shell started from it comes back to it, and if it ends in any other way the login shell of the account is started in its place, with a line that says so. \\fB\\-\\-notice\\fR \\fIfile\\fR (as often as needed) shows the text of the file above the box, for as long as the file is there; the line prompt shows it once, when it starts. Exit status: 0 left, 2 usage, 3 the terminal could not be used.
.TP
.B rang launcher \\fRshow | hide | toggle | shown
On the desktop the launcher lies over the windows and is none itself. It is there when the session starts and is brought back by its key (\\fBrang keys\\fR). These say so to the program that keeps it, over a socket of the user in XDG_RUNTIME_DIR, and return when it is done. What is chosen hides it: a text program and an install run in a terminal window, as in the popup of tmux, an application with a window of its own is started by itself (what it says is in ~/.local/state/\\fIid\\fR/sway.log), and Alt+Enter runs that in a terminal too. \\fBlog out\\fR asks, and ends the desktop with every window on it. Exit status: 0 done, 1 there is no such launcher, 2 usage.
.TP
.B rang launcher query \\fR[\\-\\-json] [\\-\\-] \\fItext\\fR
Prints the rows the launcher shows for the typed line \\fItext\\fR (one argument: put it in quotes), best first, eight at most and the one of the agent, and what Enter would do on each. Nothing is run. With an empty text it prints the pinned rows and the five most used ones. A row is a \\fBprogram\\fR (an executable in the directories of the login PATH: /usr/local/sbin, /usr/local/bin, /usr/sbin, /usr/bin, /sbin, /bin and ~/.local/bin; the PATH of the calling shell is not read), an \\fBapp\\fR (a .desktop file in /usr/share/applications or ~/.local/share/applications; one with Terminal=false is listed in a graphical session only), a \\fBview\\fR, a \\fBsystem\\fR action, a \\fBvault\\fR entry, or \\fBinstall\\fR (a command of the commands database that is not installed: Enter installs nothing, it offers the choice). The first word of the line is matched against the names, the other words are the program's arguments. The line is split into words with \\(aq..\\(aq and \\(dq..\\(dq and nothing else: no variable, glob, tilde or command substitution, no pipe.
.IP
The order: a name equal to the word, then a name starting with it, then a word inside the name starting with it, then a name holding its letters in order, then (from three letters on) a description holding it; inside each of these, programs and apps, then views, then system actions, then the entries of the vault, then what can be installed; then pinned rows, then the rows used most and most recently, then the shorter name. The whole name of a system action that does something in this version is that action first, above a program with the same name, which is the next row: \\fBreboot\\fR asks and runs \\fBrang power reboot\\fR. \\fBpoweroff\\fR, \\fBhalt\\fR and \\fBshutdown\\fR are names of \\fBpower off\\fR, \\fBlogout\\fR of \\fBlog out\\fR. With arguments, or not typed in full, the program is first. A row from the user's own directories is marked \\fBuser\\fR and comes after a row of the system with the same name.
.IP
What Enter would run is an argv whose first element is an absolute path; every other element is a word of the line or of the row's own command, never a string read by a shell. The one exception is the row \\(lqRun in a shell\\(rq, shown first when the line holds |, >, &&, ; or $( outside quotes: it hands the line, as one argument after \\-lc, to the login shell of the account, which is read from /etc/passwd for the user the launcher runs as (when that names no shell that can be run, the row says so and runs nothing). With \\-\\-json the output is an array, one row per line, each with \\fBkind\\fR, \\fBname\\fR and, for a row that runs something, \\fBargv\\fR first; \\fBaction\\fR is run, offer, alias, note or none (with \\fBerror\\fR saying why; the \\fBargv\\fR of a system action that is not built is there too). For an offer \\fBao\\fR is asked: the row has \\fBinstall_argv\\fR and \\fBtry_argv\\fR as \\(lqao which \\-\\-json\\(rq gives them, or \\fBno_install\\fR with the reason. The first row, on which Enter acts when no other was chosen, has \\fBdefault\\fR with its place, 0.
.TP
.B rang launcher query --json --state
Reports the current configured theme, palette, gradient and motion duration from the same read-only UI state as rang theme --json. It does not open a window or measure a frame. The foot-hosted skin uses the generated palette and does not animate; the surface skin is a separate task.
.TP
.B rang launcher bench \\fR[\\-\\-json]
Measures the launcher on a made-up system of 15000 rows written under the temporary directory and removed afterwards: \\fBindex_ms\\fR, the time to read all the rows when they were read before (the 95th percentile of 20 runs; budget 30), and \\fBkeystroke_p95_ms\\fR, the time from a typed line to its rows (the 95th percentile of 600 lines; budget 16). Exit status 1 when over a budget. It uses no network.
.PP
Files of the user: ~/.config/\\fIid\\fR/launcher (\\(lqpin = program tmux\\(rq pins a row, one line each; \\(lqhistory = off\\(rq), ~/.local/state/\\fIid\\fR/launcher/history.tsv (what was launched, and when) and, under ~/.cache or $XDG_CACHE_HOME, \\fIid\\fR/launcher/index (the names of the programs of the system's directories and the commands database, read again whenever one of those changes; it is never what decides what a row runs). \\fIid\\fR is the ID of /etc/os\\-release on the live system.
";

/// `rang launcher --help`, below the summary line the dispatcher prints for every verb:
/// the usage. It is printed here, not by the helper, so that asking
/// what the verb does starts nothing and works where the helper is not installed. The
/// helper prints the same text for `--help`; test/launcher.sh compares the two in the image.
pub const HELP: &str = "\
usage: rang launcher [--plain] [--dry-run] [--print-timings] [--home]
                     [--popup] [--notice <file>]
       rang launcher show | hide | toggle | shown
       rang launcher query [--json] [--] <text>
       rang launcher query --json --state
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

/// The launcher's table of system actions, read where it is written: the two workspaces
/// share no crate, and the file is a table and nothing else.
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../views/launcher/src/system.rs"]
mod system;

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of the launcher runs a verb of `rang` only if that verb does something: the
    /// launcher's `built` is what `Verb::run` says. The task that builds the verb changes
    /// the row, in views/launcher/src/system.rs.
    #[test]
    fn the_system_rows_run_the_verbs_that_are_built() {
        let mut built = vec![];
        for (row, _, runs, _) in system::SYSTEM {
            if let system::Sys::Verb { argv, built: says } = runs {
                assert_eq!(argv[0], "rang", "{row}");
                let does = crate::RANG.verbs.iter().any(|v| v.name == argv[1] && v.run.is_some());
                assert_eq!(says, does, "the row {row}: rang {} (views/launcher/src/system.rs)", argv[1]);
                if says {
                    built.push(argv.join(" "));
                }
            }
        }
        assert_eq!(built, ["rang session", "rang agent start", "rang power suspend", "rang power reboot", "rang power off", "rang keys", "rang update check"]);
    }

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
