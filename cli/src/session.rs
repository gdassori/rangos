//! `rang session` (T08.10, D08.2 of plan/design/08-session-ui.md): the tmux layout, started
//! on demand. One tmux session named after the product id, in the person's own tmux server
//! (the one a plain `tmux` talks to), with the windows `agent` and `sh`; run again, the verb
//! goes back to it. Nothing starts it at boot or at login.
//!
//! The configuration is not a file: when this verb starts the server it hands it the options
//! of D08.2 as commands, and then the files a plain `tmux` would read, so the person's own
//! `~/.tmux.conf` has the last word. A server that is already running keeps the
//! configuration it has.
//!
//! Every program is started by argv. The window `sh` is tmux's `default-shell`, which is set
//! to the login shell of the account (finding F71: from the account database, never a name
//! written here and never `$SHELL`). The window `agent` runs this program again
//! (`rang session agent-window`): `rang agent start` as a child, and then that same login
//! shell, so that an agent that is not installed, cannot be fetched or has ended leaves its
//! last words and a prompt, not a closed window.
use crate::agent::json_string;
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// How the launcher finds the login shell of an account: the same rule, from the same file
/// (the two workspaces share no crate).
#[path = "../../views/launcher/src/account.rs"]
mod account;

/// The product id of the recipe (`recipe.conf`), handed over by `build.rs`: the name of the
/// session.
const PRODUCT_ID: &str = env!("RANG_PRODUCT_ID");
const TMUX: &str = "/usr/bin/tmux";
/// What draws the right side of the status line (D08.2), where the system has it.
const STATUS: &str = "/usr/libexec/os/os-status";
/// Tmux's semantic colour names map to the canonical D08.7/D08.10 tokens.
/// The last field is the existing low-colour console fallback.
const COLOURS: [(&str, &str, &str); 10] = [
    ("black", "background", "black"),
    ("dark-grey", "card", "black"),
    ("white", "foreground", "white"),
    ("light-grey", "muted", "white"),
    ("blue", "accent", "cyan"),
    ("green", "accent", "cyan"),
    ("cyan", "accent", "cyan"),
    ("yellow", "warning", "white"),
    ("red", "warning", "white"),
    ("magenta", "warning", "white"),
];
/// How os-status marks a field that wants attention. The colour of the
/// selected theme's ground is used as text on the error colour.
const MARK: &str = "fg=white,bg=red";
fn alert_colours(palette: &crate::theme::Colours) -> [(&str, &str); 2] {
    [(&palette["background"], &palette["error"]), ("brightwhite", "red")]
}
/// What tmux's names are used for, where its own choice is another one: the bar is the ground
/// and not a colour, and what is chosen, or asks, is the accent.
const STYLES: [(&str, &str); 8] = [
    ("status-style", "bg=themeblack,fg=themewhite"),
    ("window-status-current-style", "bg=themeblue,fg=themeblack"),
    ("message-style", "bg=themeblue,fg=themeblack,fill=themeblue"),
    ("message-command-style", "bg=themeblue,fg=themeblack,fill=themeblue"),
    ("mode-style", "noattr,bg=themeblue,fg=themeblack"),
    ("menu-selected-style", "bg=themeblue,fg=themeblack"),
    ("copy-mode-match-style", "bg=themelightgrey,fg=themeblack"),
    ("copy-mode-current-match-style", "bg=themeyellow,fg=themeblack,underscore"),
];
/// The word this program is called with in the window `agent`.
const AGENT_WINDOW: &str = "agent-window";

pub const HELP: &str = "\
usage: rang session [--json]
";

/// The section of rang(1).
pub fn man() -> String {
    let mut s = String::from(".SH SESSION\n");
    s += "\\fBrang session\\fR goes to the tmux layout of this system: one tmux session named \\fIproduct id\\fR, with the window \\fBagent\\fR, which runs \\(lqrang agent start\\(rq, and the window \\fBsh\\fR, a login shell of the account. The first call starts it, in the directory it was called in; every later one, from any terminal, attaches to the same session. Nothing else starts it: there is no tmux after a boot or a login. Detach with C\\-Space d; the session goes on.\n";
    s += ".PP\n";
    s += "When \\(lqrang agent start\\(rq ends, for whatever reason (nobody wanted the agent installed, there is no network, the person left it), the window \\fBagent\\fR stays: it says so, with the exit status, and is a login shell from then on. (That window runs \\(lqrang session agent\\-window\\(rq, which is for it only.)\n";
    s += ".PP\n";
    s += "When the call starts the tmux server, the options are: prefix C\\-Space, mouse on, set\\-clipboard on, escape\\-time 10, history\\-limit 50000, default\\-terminal tmux\\-256color, default\\-shell the login shell of the account, the selected palette of this system (theme and the dark\\-theme options, and a few styles), and the status fields on the right of the status line, every 5 seconds. Then the files tmux itself reads are read (/etc/tmux.conf, ~/.tmux.conf, $XDG_CONFIG_HOME/tmux/tmux.conf, ~/.config/tmux/tmux.conf): what they set wins. A tmux server that was running already, because \\fBtmux\\fR was used before, keeps the options it has, and the session is added to it.\n";
    s += ".PP\n";
    s += "M\\-Space, with no prefix, opens the launcher in a popup (LAUNCHER, \\fB\\-\\-popup\\fR): what is chosen there is a new window.\n";
    s += ".PP\n";
    s += "Called inside the session it says so and does nothing; inside another session of the same tmux server it switches this terminal to the layout; inside another tmux server it refuses. When the standard input or output is not a terminal it starts the session if there is none, attaches nothing and says so. With \\-\\-json it does the same and prints one object: \\fBsession\\fR (its name), \\fBstarted\\fR (true when this call started it), \\fBattached\\fR (how many terminals are attached to it) and \\fBwindows\\fR (their names, in order).\n";
    s += ".PP\n";
    s += "Exit status: 0 detached, the session ended, or nothing had to be attached; 1 tmux is not installed or failed, the login shell of the account cannot be run, or this is another tmux; 2 usage error.\n";
    s
}

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut json = false;
    match args.first().map(String::as_str) {
        Some("--help") => {
            let _ = write!(out, "{HELP}");
            return 0;
        }
        Some(AGENT_WINDOW) if args.len() == 1 => return agent_window(err),
        _ => {}
    }
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            other => {
                let what = if other.starts_with('-') { "unknown flag" } else { "unexpected argument" };
                let _ = writeln!(err, "rang session: {what}: {other}");
                return 2;
            }
        }
    }
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    match go(json, terminal, out, err) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "rang session: {e}");
            1
        }
    }
}

fn go(json: bool, terminal: bool, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), String> {
    if !Path::new(TMUX).exists() {
        return Err(format!("{TMUX} is not there; install tmux with: ao tmux"));
    }
    let attach = terminal && !json;
    let place = if attach { place() } else { Place::Outside };
    match &place {
        Place::Here => {
            let _ = writeln!(err, "rang session: this is the session {PRODUCT_ID} already");
            return Ok(());
        }
        Place::Elsewhere(socket) => {
            return Err(format!("this terminal is inside another tmux ({socket}); detach from it first"));
        }
        Place::Beside | Place::Outside => {}
    }
    let started = !exists();
    if started {
        start(err)?;
    }
    if json {
        let line = describe(started)?;
        let _ = writeln!(out, "{line}");
        return Ok(());
    }
    if !attach {
        let state = if started { "started" } else { "is running" };
        let _ = writeln!(err, "rang session: {PRODUCT_ID} {state}; not attached: the standard input and output are not both a terminal");
        return Ok(());
    }
    let _ = err.flush();
    // This process becomes tmux: its exit status is the verb's (0 when the person detaches).
    let e = match place {
        Place::Beside => tmux().args(["switch-client", "-t", &target()]).exec(),
        // -u: no variant sets a locale, and all of the system is UTF-8.
        _ => tmux().args(["-u", "attach-session", "-t", &target()]).exec(),
    };
    Err(format!("cannot run {TMUX}: {e}"))
}

/// tmux, on the server a plain `tmux` talks to, whatever `$TMUX` says.
fn tmux() -> Command {
    let mut c = Command::new(TMUX);
    c.args(["-L", "default"]);
    c
}

/// The session by its exact name: without the `=` tmux also takes one that only starts with it.
fn target() -> String {
    format!("={PRODUCT_ID}:")
}

fn ask(args: &[&str]) -> Option<String> {
    let o = tmux().args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim_end().to_string())
}

fn exists() -> bool {
    ask(&["has-session", "-t", &target()]).is_some()
}

/// Where the calling terminal is.
#[derive(Debug, PartialEq)]
enum Place {
    /// In no tmux.
    Outside,
    /// In the session itself.
    Here,
    /// In another session of the same server.
    Beside,
    /// In a tmux with another server: its socket.
    Elsewhere(String),
}

fn place() -> Place {
    let var = |n: &str| std::env::var_os(n).map(|v| v.to_string_lossy().into_owned()).filter(|v| !v.is_empty());
    let Some(inside) = var("TMUX") else { return Place::Outside };
    let ours = ask(&["list-sessions", "-F", "#{socket_path}"]);
    let session = var("TMUX_PANE").and_then(|p| ask(&["display-message", "-p", "-t", &p, "#{session_name}"]));
    place_of(&inside, ours.as_deref().and_then(|o| o.lines().next()), session.as_deref())
}

/// `inside`: `$TMUX`, which is `<socket>,<pid>,<session number>`. `ours`: the socket of the
/// default server, if one runs. `session`: the session the pane is in, by that server.
fn place_of(inside: &str, ours: Option<&str>, session: Option<&str>) -> Place {
    let socket = inside.rsplitn(3, ',').last().unwrap_or(inside);
    if ours != Some(socket) {
        return Place::Elsewhere(socket.chars().filter(|c| !c.is_control()).collect());
    }
    if session == Some(PRODUCT_ID) {
        Place::Here
    } else {
        Place::Beside
    }
}

/// Starts the session, detached. Everything is one call of tmux: a server without a session
/// ends, so its options cannot be set by a call of their own.
fn start(err: &mut dyn Write) -> Result<(), String> {
    let shell = login_shell()?;
    let config = if ask(&["list-sessions"]).is_some() {
        None
    } else {
        let palette = crate::theme::current_colours(err)?;
        Some(config(&shell, Path::new(STATUS).exists(), &own_files(), &palette))
    };
    let me = std::env::current_exe().map_err(|e| format!("cannot tell the path of this program: {e}"))?;
    let o = tmux().args(start_args(config, &me)).stdin(Stdio::null()).output().map_err(|e| format!("cannot run {TMUX}: {e}"))?;
    let said = said(&o);
    // Not the exit status: a line of the person's own file that tmux does not take makes it
    // 1, with the session there. Neither is a second call at the same moment a failure.
    if !exists() {
        return Err(format!("tmux did not start the session: {}", if said.is_empty() { o.status.to_string() } else { said }));
    }
    if !said.is_empty() && !said.starts_with("duplicate session") {
        let _ = writeln!(err, "rang session: tmux says: {said}");
    }
    Ok(())
}

/// What tmux wrote on its standard error, on one line.
fn said(o: &Output) -> String {
    let text = String::from_utf8_lossy(&o.stderr);
    let lines: Vec<String> = text.lines().map(|l| l.chars().filter(|c| !c.is_control()).collect()).collect();
    lines.join("; ")
}

/// The files a plain `tmux` reads, in its order; the ones that are not there are passed over.
fn own_files() -> Vec<PathBuf> {
    let dir = |n: &str| std::env::var_os(n).map(PathBuf::from).filter(|p| p.is_absolute());
    own_files_in(dir("HOME"), dir("XDG_CONFIG_HOME"))
}

fn own_files_in(home: Option<PathBuf>, xdg: Option<PathBuf>) -> Vec<PathBuf> {
    let mut files = vec![PathBuf::from("/etc/tmux.conf")];
    files.extend(home.as_ref().map(|h| h.join(".tmux.conf")));
    files.extend(xdg.map(|x| x.join("tmux/tmux.conf")));
    files.extend(home.map(|h| h.join(".config/tmux/tmux.conf")));
    // The third and the fourth are often the same file: it is read once.
    if files.len() == 4 && files[2] == files[3] {
        files.pop();
    }
    files
}

/// The options of D08.2, as tmux commands, then the person's own files.
fn config(shell: &str, status: bool, files: &[PathBuf], palette: &crate::theme::Colours) -> Vec<Vec<OsString>> {
    let words = |w: &[&str]| w.iter().map(OsString::from).collect::<Vec<_>>();
    let mut commands = vec![
        words(&["start-server"]),
        words(&["set-option", "-g", "prefix", "C-Space"]),
        words(&["unbind-key", "C-b"]),
        words(&["bind-key", "C-Space", "send-prefix"]),
        words(&["set-option", "-g", "mouse", "on"]),
        words(&["set-option", "-g", "set-clipboard", "on"]),
        words(&["set-option", "-g", "escape-time", "10"]),
        words(&["set-option", "-g", "history-limit", "50000"]),
        words(&["set-option", "-g", "default-terminal", "tmux-256color"]),
        words(&["set-option", "-g", "default-shell", shell]),
        words(&["set-option", "-g", "status-interval", "5"]),
    ];
    commands.push(words(&["set-option", "-g", "theme", "dark"]));
    for (name, token, few) in COLOURS {
        commands.push(words(&["set-option", "-g", &format!("dark-theme-{name}"), &by_colours(&palette[token], few)]));
    }
    for (option, style) in STYLES {
        commands.push(words(&["set-option", "-g", option, style]));
    }
    if status {
        // tmux cuts the right side at 40 columns otherwise: less than the four fields take.
        commands.push(words(&["set-option", "-g", "status-right-length", "80"]));
        let alert = alert_colours(palette).map(|(fg, bg)| format!("fg={fg},bg={bg}").replace('#', "##").replace(',', "#,"));
        commands.push(words(&["set-option", "-g", "@os-status", &format!("#({STATUS})")]));
        commands.push(words(&["set-option", "-g", "@os-alert", &by_colours(&alert[0], &alert[1])]));
        commands.push(words(&["set-option", "-g", "status-right", &format!("#{{s/{MARK}/#{{E:@os-alert}}/;E:@os-status}}")]));
    }
    // M-Space, with no prefix: the launcher (D08.10), as wide as its box and high enough for
    // all its rows. Its words are an argv, and it starts where the pane under it is. One that
    // could not run (-EE: a status that is not 0) stays, with what it said.
    let popup = ["bind-key", "-n", "M-Space", "display-popup", "-EE", "-B", "-w", "76", "-h", "20", "-d", "#{pane_current_path}", crate::launcher::HELPER, "--popup"];
    commands.push(words(&popup));
    for f in files {
        commands.push(vec!["source-file".into(), "-q".into(), f.clone().into_os_string()]);
    }
    commands
}

/// A tmux format: `many` on a terminal of 256 colours or more, `few` on another.
fn by_colours(many: &str, few: &str) -> String {
    format!("#{{?#{{e|>=:#{{client_colours}},256}},{many},{few}}}")
}

/// The words after `tmux -L default`. `config`: only for a server this call starts; it then
/// reads no file by itself (`-f /dev/null`), the commands name them.
fn start_args(config: Option<Vec<Vec<OsString>>>, me: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![];
    if let Some(commands) = config {
        args.extend(["-f".into(), "/dev/null".into()]);
        for c in commands {
            args.extend(c);
            args.push(";".into());
        }
    }
    args.extend(["new-session", "-d", "-s", PRODUCT_ID, "-n", "agent", "--"].map(OsString::from));
    args.push(me.into());
    args.extend(["session", AGENT_WINDOW, ";", "new-window", "-d", "-t", &target(), "-n", "sh"].map(OsString::from));
    args
}

/// The login shell of the account this runs as, by the launcher's rule (F71).
fn login_shell() -> Result<String, String> {
    let uid = std::fs::metadata("/proc/self").map(|m| m.uid()).map_err(|e| format!("/proc/self: {e}"))?;
    let db = std::fs::read_to_string("/etc/passwd").map_err(|e| format!("/etc/passwd: {e}"))?;
    let shell = account::login_shell(&db, uid).ok_or("the account database names no login shell for this user")?;
    let runs = std::fs::metadata(&shell).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false);
    if !shell.starts_with('/') || !runs {
        return Err(format!("{shell}: the login shell of the account is not there or cannot be run"));
    }
    Ok(shell)
}

/// The object of `--json`.
fn describe(started: bool) -> Result<String, String> {
    let gone = || "the session has ended".to_string();
    let attached = ask(&["display-message", "-p", "-t", &target(), "#{session_attached}"]).and_then(|n| n.parse().ok()).ok_or_else(gone)?;
    let windows = ask(&["list-windows", "-t", &target(), "-F", "#{window_name}"]).ok_or_else(gone)?;
    Ok(object(started, attached, &windows))
}

fn object(started: bool, attached: u32, windows: &str) -> String {
    let names: Vec<String> = windows.lines().map(json_string).collect();
    format!("{{\"session\":{},\"started\":{started},\"attached\":{attached},\"windows\":[{}]}}", json_string(PRODUCT_ID), names.join(","))
}

extern "C" {
    /// signal(3) of the C library std is linked with.
    fn signal(sig: i32, handler: usize) -> usize;
}
const SIGINT: i32 = 2;
const SIGQUIT: i32 = 3;
const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;

/// What the window `agent` runs: `rang agent start`, waited for, then the login shell in
/// place of this process. Ctrl-C at the agent, or at `ao`'s question before it, is for that
/// program: this one, in the same process group, does not end by it and close the window.
fn agent_window(err: &mut dyn Write) -> u8 {
    let ended = std::env::current_exe().and_then(|me| {
        let mut c = Command::new(me);
        c.args(["agent", "start"]);
        run_apart(&mut c)
    });
    // The agent may have left the terminal in any mode.
    let _ = Command::new("stty").arg("sane").stderr(Stdio::null()).status();
    let how = match ended {
        Ok(s) => match (s.code(), s.signal()) {
            (Some(n), _) => format!("ended with exit status {n}"),
            (None, n) => format!("was ended by signal {}", n.unwrap_or(0)),
        },
        Err(e) => format!("could not be started: {e}"),
    };
    let _ = writeln!(err, "\nrang session: rang agent start {how}.\nThis window is a shell now; rang agent start tries again.");
    let _ = err.flush();
    match login_shell() {
        Ok(shell) => {
            let e = Command::new(&shell).arg("-l").exec();
            let _ = writeln!(err, "rang session: cannot run {shell}: {e}");
        }
        Err(e) => {
            let _ = writeln!(err, "rang session: {e}");
        }
    }
    1
}

/// Runs `c` with the two signals of the keyboard as they are by default, and ignores them
/// here until it has ended.
fn run_apart(c: &mut Command) -> std::io::Result<std::process::ExitStatus> {
    let set = |to: usize| {
        // SAFETY: signal(2) with a constant disposition; no handler of ours is installed. It
        // is async-signal-safe, as what runs between fork and exec has to be.
        unsafe {
            signal(SIGINT, to);
            signal(SIGQUIT, to);
        }
    };
    set(SIG_IGN);
    // SAFETY: the closure makes only the two calls above.
    unsafe {
        c.pre_exec(move || {
            set(SIG_DFL);
            Ok(())
        });
    }
    let ended = c.status();
    set(SIG_DFL);
    ended
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(args: &[OsString]) -> Vec<String> {
        args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    fn lines(commands: &[Vec<OsString>]) -> Vec<String> {
        commands.iter().map(|c| text(c).join(" ")).collect()
    }

    /// The layout of D08.2 on a server that is there already: two windows, in this order,
    /// the first one this program; no option of that server is touched.
    #[test]
    fn a_running_server_gets_the_two_windows_and_nothing_else() {
        let args = text(&start_args(None, Path::new("/usr/bin/rang")));
        let t = format!("={PRODUCT_ID}:");
        assert_eq!(
            args,
            ["new-session", "-d", "-s", PRODUCT_ID, "-n", "agent", "--", "/usr/bin/rang", "session", "agent-window", ";", "new-window", "-d", "-t", &t, "-n", "sh"]
        );
    }

    /// The options come before the person's files, and the files before the session: what
    /// they set wins, for the first windows too.
    #[test]
    fn the_persons_files_are_read_after_the_options_and_before_the_session() {
        let files = [PathBuf::from("/etc/tmux.conf"), PathBuf::from("/home/user/.tmux.conf")];
        let palette = crate::theme::embedded_palette("os-dark");
        let c = config("/bin/any-shell", true, &files, &palette);
        let l = lines(&c);
        for want in [
            "bind-key -n M-Space display-popup -EE -B -w 76 -h 20 -d #{pane_current_path} /usr/libexec/os/os-launcher --popup",
            "set-option -g prefix C-Space",
            "set-option -g mouse on",
            "set-option -g set-clipboard on",
            "set-option -g escape-time 10",
            "set-option -g history-limit 50000",
            "set-option -g default-terminal tmux-256color",
            "set-option -g default-shell /bin/any-shell",
            "set-option -g status-interval 5",
            "set-option -g @os-status #(/usr/libexec/os/os-status)",
            "set-option -g dark-theme-blue #{?#{e|>=:#{client_colours},256},#6fb1ff,cyan}",
            "set-option -g status-style bg=themeblack,fg=themewhite",
        ] {
            assert!(l.iter().any(|x| x == want), "{want}");
        }
        assert_eq!(l[l.len() - 2..], ["source-file -q /etc/tmux.conf", "source-file -q /home/user/.tmux.conf"]);
        assert!(!lines(&config("/bin/any-shell", false, &[], &palette)).iter().any(|x| x.contains("status-right") || x.contains("@os-")), "a system without os-status keeps tmux's own");
        let args = text(&start_args(Some(c), Path::new("/usr/bin/rang")));
        assert_eq!(args[..4], ["-f", "/dev/null", "start-server", ";"]);
        let at = |w: &str| args.iter().position(|a| a == w).unwrap();
        assert!(at("prefix") < at("source-file") && at("/home/user/.tmux.conf") < at("new-session"));
    }

    /// The WCAG contrast of two colours, `#rrggbb` or a name as the text console draws it.
    fn contrast(a: &str, b: &str) -> f64 {
        let light = |c: &str| {
            let hex = match c {
                "black" => "#000000",
                "red" => "#aa0000",
                "cyan" => "#00aaaa",
                "white" => "#aaaaaa",
                "brightwhite" => "#ffffff",
                c => c,
            };
            let part = |i: usize| {
                let v = f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * part(1) + 0.7152 * part(3) + 0.0722 * part(5)
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Text is 7:1 or better (T08.6), on both kinds of terminal: every colour on the ground
    /// and on the card, the ground on every colour that is one, and the alert. The pairs of
    /// `STYLES` are among them.
    #[test]
    fn every_text_has_a_contrast_of_seven() {
        for theme in ["os-dark", "os-light", "high-contrast"] {
            let palette = crate::theme::embedded_palette(theme);
            let of = |name: &str| COLOURS.iter().find(|c| c.0 == name)
                .map(|c| [palette[c.1].as_str(), c.2]).unwrap();
            let alert = alert_colours(&palette);
            for i in 0..2 {
                for (name, token, few) in &COLOURS[2..] {
                    for ground in [of("black")[i], of("dark-grey")[i]] {
                        let c = contrast([palette[*token].as_str(), few][i], ground);
                        assert!(c >= 7.0, "{theme}, {name} with {ground}: {c:.2}");
                    }
                }
                let c = contrast(alert[i].0, alert[i].1);
                assert!(c >= 7.0, "{theme}, {:?}: {c:.2}", alert[i]);
            }
        }
        for (option, style) in STYLES {
            let named: Vec<&str> = style.split(',').filter_map(|p| p.split_once("=theme")).map(|(_, c)| c).collect();
            assert!(named.iter().any(|c| *c == "black"), "{option}: one of the two is the ground");
        }
        assert!((contrast("#000000", "#ffffff") - 21.0).abs() < 0.01 && contrast("white", "red") < 3.4);
    }

    #[test]
    fn new_tmux_servers_use_each_selected_palette() {
        for theme in ["os-dark", "os-light", "high-contrast"] {
            let palette = crate::theme::embedded_palette(theme);
            let commands = config("/bin/sh", true, &[], &palette);
            let rendered = lines(&commands);
            for (name, token, few) in COLOURS {
                let expected = format!("set-option -g dark-theme-{name} {}", by_colours(&palette[token], few));
                assert!(rendered.contains(&expected), "{theme}: {expected}");
            }
            assert!(rendered.iter().any(|line| line.starts_with("set-option -g @os-alert ")
                && line.contains(&palette["error"].replace('#', "##"))));
        }
    }

    #[test]
    fn the_files_are_the_ones_tmux_reads() {
        let p = |s: &str| Some(PathBuf::from(s));
        let all = |h, x| own_files_in(h, x).iter().map(|f| f.display().to_string()).collect::<Vec<_>>();
        assert_eq!(all(None, None), ["/etc/tmux.conf"]);
        assert_eq!(all(p("/home/user"), None), ["/etc/tmux.conf", "/home/user/.tmux.conf", "/home/user/.config/tmux/tmux.conf"]);
        assert_eq!(all(p("/home/user"), p("/home/user/.config")), ["/etc/tmux.conf", "/home/user/.tmux.conf", "/home/user/.config/tmux/tmux.conf"]);
        assert_eq!(all(p("/home/user"), p("/x")), ["/etc/tmux.conf", "/home/user/.tmux.conf", "/x/tmux/tmux.conf", "/home/user/.config/tmux/tmux.conf"]);
    }

    #[test]
    fn where_the_terminal_is() {
        let ours = Some("/tmp/tmux-1000/default");
        assert_eq!(place_of("/tmp/tmux-1000/default,77,0", ours, Some(PRODUCT_ID)), Place::Here);
        assert_eq!(place_of("/tmp/tmux-1000/default,77,0", ours, Some("work")), Place::Beside);
        assert_eq!(place_of("/tmp/tmux-1000/default,77,0", ours, None), Place::Beside);
        // Another server, also one whose path has commas, also when ours does not run.
        assert_eq!(place_of("/tmp/a,b/other,77,0", ours, Some(PRODUCT_ID)), Place::Elsewhere("/tmp/a,b/other".into()));
        assert_eq!(place_of("/tmp/tmux-1000/other,77,0", None, None), Place::Elsewhere("/tmp/tmux-1000/other".into()));
    }

    #[test]
    fn the_object_of_json() {
        let text = object(true, 2, "agent\nsh\na \"b\"");
        assert_eq!(text, format!("{{\"session\":\"{PRODUCT_ID}\",\"started\":true,\"attached\":2,\"windows\":[\"agent\",\"sh\",\"a \\\"b\\\"\"]}}"));
        let v = crate::json::parse(&text).unwrap();
        assert_eq!(v.get("windows").unwrap().as_arr().unwrap().len(), 3);
    }

    #[test]
    fn arguments() {
        let run = |a: &[&str]| {
            let (mut out, mut err) = (vec![], vec![]);
            let code = run(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &mut out, &mut err);
            (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        };
        assert_eq!(run(&["--help"]), (0, HELP.to_string(), String::new()));
        assert_eq!(run(&["--bogus"]), (2, String::new(), "rang session: unknown flag: --bogus\n".into()));
        assert_eq!(run(&["--json", "x;id"]), (2, String::new(), "rang session: unexpected argument: x;id\n".into()));
        // The window's own word is not one to add to.
        assert_eq!(run(&["agent-window", "x"]).0, 2);
    }

    /// The child gets Ctrl-C, this process does not, and has it back afterwards.
    #[test]
    fn a_program_run_apart_has_the_signals_of_the_keyboard() {
        let mut c = Command::new("sh");
        c.args(["-c", "kill -INT $$; exit 5"]);
        assert_eq!(run_apart(&mut c).unwrap().signal(), Some(SIGINT));
        let mut c = Command::new("sh");
        c.args(["-c", "exit 5"]);
        assert_eq!(run_apart(&mut c).unwrap().code(), Some(5));
        // SAFETY: as in run_apart.
        assert_eq!(unsafe { signal(SIGINT, SIG_DFL) }, SIG_DFL);
    }
}
