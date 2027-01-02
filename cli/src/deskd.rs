//! Root's half of `rang shot`, `rang win`, `rang open` and `rang clip` (T08.5, D08.5). An agent has
//! neither the Wayland socket nor that of sway; it asks here, by the socket of `rang priv`, and
//! `privd` has the rules, the question and the log. Here is what a request is about, and what is
//! done after a yes.
//!
//! - Nothing of the asker's leads anywhere: the desktop is the sway of the account, found by what
//!   the kernel says of who listens on a socket (`Desk::find`); a window is a number, looked up in
//!   the tree of that sway; an application is a file that only root can change.
//! - The programs of the desktop (grim, slurp, wl-paste, wl-copy, notify-send) run as the account,
//!   with an environment made here, for a limited time, and what they write is limited.
//! - A picture and the clipboard are taken BEFORE the question and kept in memory: what is agreed
//!   to is what is handed out, whatever the window shows by then. They are dropped at a no, when
//!   there is no answer, and when who asked is gone.
//! - A yes for a window holds for its `foreign_toplevel_identifier`, 128 random bits that sway
//!   makes for each window, and not for its number, nor for its name.
//! - The app and the title of a window are what the program in it says: `quote`d and cut wherever
//!   they are shown.
use crate::json::{self, quote as js, Value};
use crate::privd::{chain, only_roots, parent, peer, program_path, quote, Act, Until, DENIED};
use crate::{pkg, sub};
use std::ffi::{c_int, c_uint};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const VERBS: &[&str] = &["shot-window", "shot-region", "shot-output", "win-list", "win-act", "win-agent", "open", "clip-read", "clip-write"];
/// Those that a policy may let through without a question; the shipped one does (D08.5).
pub const FREE: &[&str] = &["win-agent", "open", "clip-write"];
/// The exit status when the account has no desktop.
pub const NO_DESKTOP: u8 = 4;
/// The most bytes of a picture, of the clipboard, and of what sway says of its windows.
const PICTURE: usize = 32 << 20;
pub const CLIP: usize = 1 << 20;
const TREE: usize = 8 << 20;
/// The longest app or title that is shown, in characters.
const SHOWN: usize = 100;
/// For a program, or an answer of sway; for the desktop to be on the screen again after a question;
/// for the person to draw a region.
const TIME: Duration = Duration::from_secs(10);
const DRAW: Duration = Duration::from_secs(60);
const SWAY: &str = "/usr/bin/sway";
const APPLICATIONS: &str = "/usr/share/applications";
/// Messages of sway's IPC.
const COMMAND: u32 = 0;
const OUTPUTS: u32 = 3;
const WINDOWS: u32 = 4;

/// The rules for a line of a `.desktop` file are the launcher's: the two workspaces share no
/// crate, and this file of it needs nothing else of it.
#[allow(dead_code)]
#[path = "../../views/launcher/src/desktop.rs"]
mod desktop;

/// What a request of the desktop is about, beside what `Act` has.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    uid: u32,
    /// Any of these, remembered, is a yes; a yes for the session makes the first one remembered.
    pub keys: Vec<String>,
    /// How the question says what a yes for the session is for; empty: there is none.
    pub until: String,
    /// What the person is told of it when nothing was asked; empty: nothing.
    pub notice: String,
    /// The window a command is for, its identifier, and the command without the window.
    window: u64,
    key: String,
    command: String,
    /// The application to start.
    argv: Vec<String>,
}

type Failed = (u8, String);

fn no<T>(why: impl Into<String>) -> Result<T, Failed> {
    Err((1, why.into()))
}

/// `quote`, after SHOWN characters cut.
fn shown(text: &str) -> String {
    match text.char_indices().nth(SHOWN) {
        Some((at, _)) => format!("{} (cut)", quote(&text[..at])),
        None => quote(text),
    }
}

// --- the desktop of an account ---------------------------------------------------------------

/// Connects to a socket in a directory of the account's: whoever listens there may never take the
/// connection, and then this must not wait for ever.
fn connect(path: &Path) -> Option<UnixStream> {
    #[repr(C)]
    struct Address(u16, [u8; 108]);
    extern "C" {
        fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
        fn connect(fd: c_int, address: *const Address, len: c_uint) -> c_int;
    }
    let mut to = Address(1, [0; 108]);
    let bytes = path.as_os_str().as_bytes();
    to.1.get_mut(..bytes.len()).filter(|room| room.len() < 108)?.copy_from_slice(bytes);
    // SAFETY: AF_UNIX (1), SOCK_STREAM (1) with SOCK_CLOEXEC; a new descriptor, which gets one
    // owner. The address is a whole `struct sockaddr_un`, its path ended by a NUL.
    unsafe {
        let fd = socket(1, 1 | 0o2000000, 0);
        if fd < 0 {
            return None;
        }
        let s = UnixStream::from_raw_fd(fd);
        s.set_write_timeout(Some(Duration::from_secs(1))).ok()?;
        (connect(s.as_raw_fd(), &to, 110) == 0).then_some(s)
    }
}

/// The desktop session of an account: its sway, and a connection to it.
struct Desk {
    account: Vec<String>,
    dir: String,
    wayland: String,
    ipc: UnixStream,
    socket: String,
    /// The process of sway, and when it started.
    pid: i32,
    since: u64,
}

impl Desk {
    fn find(uid: u32) -> Result<Desk, Failed> {
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let account: Vec<String> = passwd.lines().map(|l| l.split(':').map(str::to_string).collect::<Vec<_>>()).find(|f| f.len() > 6 && f[2] == uid.to_string()).ok_or((1, "there is no account with this uid".into()))?;
        let dir = format!("/run/user/{uid}");
        // The first that was started: only one can have the screen (session-sway).
        let sway = sockets(&dir, "sway-ipc.").into_iter().filter_map(|(socket, ipc)| {
            let (of, pid) = peer(&ipc)?;
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let is_sway = match std::fs::read_link(format!("/proc/{pid}/exe")) {
                Ok(exe) => exe.to_string_lossy().trim_end_matches(" (deleted)") == SWAY,
                // The file of sway has a capability, so only root may ask this: the account itself
                // (`rang lock`) goes by the name.
                Err(e) => e.kind() == io::ErrorKind::PermissionDenied && stat.contains("(sway)"),
            };
            (of == uid && is_sway).then_some((pkg::stat_field(&stat, 22)?.parse().ok()?, pid, socket, ipc))
        });
        let found = sway.min_by_key(|s| s.0).and_then(|(since, pid, socket, ipc)| {
            let wayland = sockets(&dir, "wayland-").into_iter().find(|(_, s)| peer(s) == Some((uid, pid)))?.0;
            Some(Desk { account, dir, wayland, ipc, socket, pid, since })
        });
        found.ok_or((NO_DESKTOP, "no desktop of this account is running".into()))
    }

    fn ask(&self, kind: u32, text: &str) -> Result<Value, Failed> {
        let mut to = Until(&self.ipc, Instant::now() + TIME);
        let mut talk = || {
            to.write_all(&[b"i3-ipc", &(text.len() as u32).to_ne_bytes()[..], &kind.to_ne_bytes(), text.as_bytes()].concat())?;
            let mut head = [0u8; 14];
            to.read_exact(&mut head)?;
            let len = u32::from_ne_bytes([head[6], head[7], head[8], head[9]]) as usize;
            if len > TREE {
                return Err(io::Error::other("its answer is too long"));
            }
            let mut body = vec![0; len];
            to.read_exact(&mut body)?;
            Ok(body)
        };
        let failed = |e: String| (1, format!("sway does not answer: {e}"));
        let body = talk().map_err(|e| failed(e.to_string()))?;
        json::parse(&String::from_utf8_lossy(&body)).map_err(failed)
    }

    /// Without a screen sway has no windows in its tree: right after a question, and as long as
    /// another console is in front.
    fn windows(&self) -> Result<Vec<Window>, Failed> {
        self.in_front()?;
        let mut found = Vec::new();
        collect(&self.ask(WINDOWS, "")?, "", &mut found);
        Ok(found)
    }

    /// The window with this number, or the one in front.
    fn window(&self, id: Option<&str>) -> Result<Window, Failed> {
        let is = |w: &Window| id.map_or(w.focused, |id| id.parse() == Ok(w.id));
        self.windows()?.into_iter().find(is).ok_or((1, "there is no such window: rang win list has them".into()))
    }

    /// The window that the process `pid` was started in: of the processes above it the first that
    /// has one, as the kernel knows them.
    fn own(&self, pid: i32) -> Result<Window, Failed> {
        let mut all = self.windows()?;
        let mut at = pid;
        for _ in 0..64 {
            let (mut its, others): (Vec<_>, _) = all.into_iter().partition(|w| w.pid == at);
            match its.len() {
                0 => all = others,
                1 => return Ok(its.remove(0)),
                _ => return no("the program whose window this was started in has several windows"),
            }
            at = parent(at);
            if at <= 1 {
                break;
            }
        }
        no("this was not started in a window of the desktop")
    }

    /// A program of the system as the account, with what a program of the session has.
    fn program(&self, path: &str) -> Command {
        let of = |n: usize| self.account[n].as_str();
        let mut c = Command::new(path);
        c.env_clear().envs([("HOME", of(5)), ("USER", of(0)), ("LOGNAME", of(0)), ("SHELL", of(6)), ("LANG", "C.UTF-8"), ("PATH", "/usr/local/bin:/usr/bin:/bin")]);
        c.envs([("XDG_RUNTIME_DIR", self.dir.as_str()), ("WAYLAND_DISPLAY", &self.wayland), ("SWAYSOCK", &self.socket)]);
        c.envs([("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "sway"), ("XDG_SESSION_DESKTOP", "sway")]);
        c.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}/bus", self.dir));
        c.current_dir("/").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        extern "C" {
            fn setgroups(n: usize, list: *const u32) -> c_int;
            fn setgid(gid: u32) -> c_int;
            fn setuid(uid: u32) -> c_int;
        }
        // The account's own groups in place of root's: `uid` of std would leave it none, and in a
        // terminal of `rang open` it could not ask for anything as root. An id that is no number is nobody's.
        let (uid, gid) = (of(2).parse().unwrap_or(65534), of(3).parse().unwrap_or(65534));
        let groups = groups(of(0), gid, &std::fs::read_to_string("/etc/group").unwrap_or_default());
        // SAFETY: between fork and exec only three system calls are made, on memory that was made before.
        unsafe {
            c.pre_exec(move || match setgroups(groups.len(), groups.as_ptr()) == 0 && setgid(gid) == 0 && setuid(uid) == 0 {
                true => Ok(()),
                false => Err(io::Error::last_os_error()),
            });
        }
        c
    }

    /// Of what the session has set, which sway was started with: where a program finds its
    /// configuration. For the applications; what runs here for a request does not get it.
    fn session(&self) -> Vec<(String, String)> {
        let of = std::fs::read(format!("/proc/{}/environ", self.pid)).unwrap_or_default();
        let set = of.split(|b| *b == 0).filter_map(|v| std::str::from_utf8(v).ok()?.split_once('='));
        set.filter(|(k, _)| ["PATH", "LANG", "XDG_CONFIG_HOME", "XDG_CONFIG_DIRS", "XDG_DATA_DIRS"].contains(k)).map(|(k, v)| (k.into(), v.into())).collect()
    }

    /// Waits until the desktop is on the screen: right after another question it is not yet.
    fn in_front(&self) -> Result<Value, Failed> {
        let end = Instant::now() + TIME;
        loop {
            let outputs = self.ask(OUTPUTS, "")?;
            if outputs.as_arr().unwrap_or_default().iter().any(|o| yes(o, "active")) {
                return Ok(outputs);
            }
            if Instant::now() > end {
                return no("the desktop is not on the screen");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// What grim draws with `args`, and its size in words.
    fn picture(&self, args: &[&str]) -> Result<(Vec<u8>, String), Failed> {
        let end = Instant::now() + TIME;
        loop {
            match sub::capture(self.program("/usr/bin/grim").args(["-t", "png"]).args(args).arg("-"), PICTURE, TIME) {
                Some((true, png)) if png.len() > PICTURE => return no(format!("the picture has more than {} MiB", PICTURE >> 20)),
                Some((true, png)) => {
                    let (w, h) = size(&png).ok_or((1, "grim wrote no picture".into()))?;
                    return Ok((png, format!("{w} x {h}")));
                }
                _ if Instant::now() > end => return no("the desktop gives no picture"),
                _ => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    }
}

/// The groups of an account: its first one, and those of `/etc/group` that name it.
fn groups(name: &str, first: u32, group: &str) -> Vec<u32> {
    let named = group.lines().map(|l| l.split(':').collect::<Vec<_>>()).filter(|f| f.len() == 4 && f[3].split(',').any(|m| m == name));
    std::iter::once(first).chain(named.filter_map(|f| f[2].parse().ok()).filter(|g| *g != first)).collect()
}

/// The sockets in `dir` whose name starts so, by their paths, each with a connection to it.
fn sockets(dir: &str, start: &str) -> Vec<(String, UnixStream)> {
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
    let mut names: Vec<String> = names.filter(|n| n.starts_with(start) && !n.ends_with(".lock")).collect();
    names.sort();
    names.truncate(8);
    names.into_iter().map(|n| format!("{dir}/{n}")).filter_map(|p| Some((connect(Path::new(&p))?, p))).map(|(s, p)| (p, s)).collect()
}

#[derive(Debug, Clone, PartialEq)]
struct Window {
    id: u64,
    key: String,
    pid: i32,
    app: String,
    title: String,
    workspace: String,
    focused: bool,
    visible: bool,
    floating: bool,
    /// x, y, width, height
    place: [i64; 4],
}

fn word<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}
fn yes(v: &Value, key: &str) -> bool {
    v.get(key) == Some(&Value::Bool(true))
}
fn number(v: &Value, key: &str) -> i64 {
    if let Some(Value::Num(n)) = v.get(key) { n.parse().unwrap_or(0) } else { 0 }
}

/// The windows below a node of sway's tree. (How deep that goes, `json` has limited.)
fn collect(node: &Value, workspace: &str, found: &mut Vec<Window>) {
    let workspace = match (word(node, "type"), word(node, "name")) {
        ("workspace", "__i3_scratch") => "",
        ("workspace", name) => name,
        _ => workspace,
    };
    let key = word(node, "foreign_toplevel_identifier");
    if number(node, "pid") > 0 && !key.is_empty() {
        let at = |k| node.get("rect").map_or(0, |r| number(r, k));
        found.push(Window {
            id: number(node, "id") as u64,
            key: key.into(),
            pid: number(node, "pid") as i32,
            app: word(node, "app_id").into(),
            title: word(node, "name").into(),
            workspace: workspace.into(),
            focused: yes(node, "focused"),
            visible: yes(node, "visible"),
            floating: word(node, "type") == "floating_con",
            place: ["x", "y", "width", "height"].map(at),
        });
    }
    for kind in ["nodes", "floating_nodes"] {
        for n in node.get(kind).and_then(Value::as_arr).unwrap_or_default() {
            collect(n, workspace, found);
        }
    }
}

impl Window {
    /// For the person: the program is what the kernel says, the rest what the program says.
    fn shown(&self) -> String {
        let chain = chain(self.pid);
        self.named(chain.split(" < ").next().unwrap_or(""))
    }
    fn named(&self, by: &str) -> String {
        format!("window {} of {by}, which calls itself {} and the window {}", self.id, shown(&self.app), shown(&self.title))
    }
    fn json(&self, titles: bool) -> String {
        let [x, y, w, h] = self.place;
        let title = if titles { js(&self.title) } else { "null".into() };
        format!("{{\"id\":{},\"app\":{},\"title\":{title},\"workspace\":{},\"focused\":{},\"visible\":{},\"floating\":{},\"x\":{x},\"y\":{y},\"width\":{w},\"height\":{h}}}", self.id, js(&self.app), js(&self.workspace), self.focused, self.visible, self.floating)
    }
}

/// Width and height of a PNG.
pub fn size(png: &[u8]) -> Option<(u32, u32)> {
    let head = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?.get(4..16)?.strip_prefix(b"IHDR")?;
    let n = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    Some((n(0), n(4)))
}

// --- the requests ----------------------------------------------------------------------------

/// A command of sway for a window, and what it does, in words. Only these, with numbers in them.
fn command(words: &[&str]) -> Option<(String, String)> {
    let n = |w: &str, most: u32| w.parse::<u32>().ok().filter(|n| (1..=most).contains(n));
    Some(match words {
        ["close"] => ("kill".into(), "the window is asked to close; what is not saved in it can be lost".into()),
        ["focus"] => ("focus".into(), "the window comes to the front, and the keys go to it".into()),
        ["attention"] => ("urgent enable".into(), "the window is marked".into()),
        ["move", to] => n(to, 99).map(|to| (format!("move container to workspace number {to}"), format!("the window goes to workspace {to}")))?,
        ["resize", w, h] => {
            let (w, h) = (n(w, 16384)?, n(h, 16384)?);
            (format!("resize set width {w} px height {h} px"), format!("the window becomes {w} x {h}"))
        }
        _ => return None,
    })
}

/// The program and its arguments that the launcher would start for an application of the system.
fn application(id: &str) -> Result<Vec<String>, String> {
    let id = id.strip_suffix(".desktop").unwrap_or(id);
    let there = format!("there is no application {} in {APPLICATIONS}", quote(id));
    if id.is_empty() || id.starts_with('.') || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return Err(there);
    }
    let path = Path::new(APPLICATIONS).join(format!("{id}.desktop"));
    let mut text = String::new();
    match only_roots(&path) {
        None => return Err(there),
        Some(false) => return Err(format!("{} can be changed by somebody else than root", path.display())),
        Some(true) => std::fs::File::open(&path).and_then(|f| f.take(1 << 16).read_to_string(&mut text)).map_err(|e| format!("{}: {e}", path.display()))?,
    };
    let entry = desktop::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if entry.hidden || entry.no_display || !entry.shown_in(&["sway".to_string()]) {
        return Err(format!("{id} is not in the launcher"));
    }
    let mut argv = entry.exec;
    let program = if argv[0].starts_with('/') { Some(argv[0].clone()) } else { program_path(&argv[0]) };
    argv[0] = program.filter(|p| only_roots(Path::new(p)) == Some(true)).ok_or(format!("{id}: its program {} is not one of the system", quote(&argv[0])))?;
    if entry.terminal {
        argv.splice(0..0, ["/usr/bin/foot".to_string(), "--".into()]);
    }
    Ok(argv)
}

/// `x,y WxH` as slurp writes it.
fn region(said: &str) -> Option<String> {
    let (at, wide) = said.trim_end().split_once(' ')?;
    let ((x, y), (w, h)) = (at.split_once(',')?, wide.split_once('x')?);
    let (x, y): (i32, i32) = (x.parse().ok()?, y.parse().ok()?);
    let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
    (w > 0 && h > 0).then(|| format!("{x},{y} {w}x{h}"))
}

/// What the person is asked about, of the process `pid` of the account `uid`.
pub fn plan(act: &mut Act, uid: u32, pid: i32) -> Result<(), Failed> {
    let args: Vec<&str> = act.args.iter().map(String::as_str).collect();
    let usage = || (2, format!("not a request for {}: rang shot, rang win, rang open and rang clip make them", act.verb));
    let desk = Desk::find(uid)?;
    let mut plan = Plan { uid, ..Plan::default() };
    let session = format!("of {} {}", desk.pid, desk.since);
    match (act.verb.as_str(), args.as_slice()) {
        ("shot-window", id @ ([] | [_])) => {
            let w = desk.window(id.first().copied())?;
            let (png, size) = desk.picture(&["-T", &w.key])?;
            act.effect = vec![w.shown(), format!("a picture of it, {size}, {}", if w.visible { "as it was on the screen just before this question" } else { "taken now. IT WAS NOT ON THE SCREEN" })];
            plan.until = "for this window until it is closed, WHATEVER IT SHOWS THEN".into();
            plan.notice = format!("A program got a picture of {}", w.shown());
            plan.keys = vec![format!("window {}", w.key)];
            act.data = png;
        }
        ("shot-region", []) => {
            desk.in_front()?;
            notify(uid, "A program asks for a picture of a part of the screen. Draw it with the mouse, or press Escape".into());
            let drawn = sub::capture(&mut desk.program("/usr/bin/slurp"), 100, DRAW).filter(|s| s.0).and_then(|s| region(&String::from_utf8_lossy(&s.1)));
            // As a no at the question: the account waits before it can ask again.
            let drawn = drawn.ok_or((DENIED, "denied: no part of the screen was chosen".to_string()))?;
            let (png, size) = desk.picture(&["-g", &drawn])?;
            act.effect = vec![format!("a picture of the part of the screen that was drawn just now, {size}, as it was then")];
            act.data = png;
        }
        ("shot-output", []) => {
            let outputs = desk.in_front()?;
            let name = outputs.as_arr().unwrap_or_default().iter().find(|o| yes(o, "focused")).map_or("", |o| word(o, "name"));
            let (png, size) = desk.picture(&["-o", name])?;
            act.effect = vec![format!("a picture of the WHOLE SCREEN {}, {size}, as it was just before this question", shown(name))];
            act.data = png;
        }
        ("win-list", on @ ([] | ["titles"])) => {
            let titles = !on.is_empty();
            let all = desk.windows()?;
            act.effect = vec![format!("the list of the {} windows that are open: program, workspace, place{}", all.len(), if titles { ", AND THEIR TITLES" } else { "; not their titles" })];
            act.data = format!("[{}]", all.iter().map(|w| w.json(titles)).collect::<Vec<_>>().join(",")).into_bytes();
            plan.until = "for this list until the desktop session ends".into();
            plan.notice = format!("A program got the list of the windows{}", if titles { " with their titles" } else { "" });
            // A yes to the titles is one to the list without them.
            plan.keys = if titles { vec![format!("titles {session}")] } else { vec![format!("list {session}"), format!("titles {session}")] };
        }
        ("win-act", [id, words @ ..]) if words != ["attention"] => {
            let (command, does) = command(words).ok_or_else(usage)?;
            let w = desk.window(Some(id))?;
            act.effect = vec![w.shown(), does];
            (plan.window, plan.key, plan.command) = (w.id, w.key, command);
        }
        // Never the focus: what the person types at that moment would go to the agent.
        ("win-agent", words @ ([] | ["attention"] | ["move", _])) => {
            let w = desk.own(pid)?;
            if words.is_empty() {
                act.data = w.json(true).into_bytes();
                act.effect = vec!["what sway says of the window the asker runs in".into()];
            } else {
                let (command, does) = command(words).ok_or_else(usage)?;
                act.effect = vec![w.shown(), does];
                plan.command = command;
            }
            (plan.window, plan.key) = (w.id, w.key);
        }
        ("open", [id]) => {
            plan.argv = application(id).map_err(|e| (1, e))?;
            act.effect = vec![format!("this program starts, as {}: {}", quote(&desk.account[0]), crate::privd::quoted(&plan.argv))];
        }
        ("clip-read", []) => {
            let text = sub::capture(desk.program("/usr/bin/wl-paste").args(["--no-newline", "--type", "text"]), CLIP, TIME);
            let text = text.filter(|t| t.0).ok_or((1, "there is no text on the clipboard".into()))?.1;
            if text.len() > CLIP {
                return no(format!("the clipboard has more than {} MiB", CLIP >> 20));
            }
            act.effect = vec![format!("the text on the clipboard, as it is now: {} characters. A PASSWORD THAT WAS COPIED IS ONE", String::from_utf8_lossy(&text).chars().count())];
            act.data = text;
        }
        ("clip-write", []) => {
            let text = std::str::from_utf8(&act.data).map_err(|_| (1, "the clipboard takes text, UTF-8".into()))?;
            let what = format!("a text of {} characters", text.chars().count());
            plan.notice = format!("A program put {what} on the clipboard");
            act.effect = vec![format!("{what} takes the place of what is on the clipboard")];
        }
        _ => return Err(usage()),
    }
    act.desk = plan;
    Ok(())
}

/// Does what is to be done after the yes. What is handed out, `plan` has taken.
pub fn act(act: &Act) -> Result<(), String> {
    let plan = &act.desk;
    if plan.command.is_empty() && plan.argv.is_empty() && act.verb != "clip-write" {
        return Ok(());
    }
    let desk = Desk::find(plan.uid).map_err(|e| e.1)?;
    if act.verb == "clip-write" {
        // It serves the text from a file: in memory, and gone with the session.
        let mut c = desk.program("/usr/bin/wl-copy");
        let done = sub::capture_fed(c.env("TMPDIR", &desk.dir).args(["--type", "text/plain;charset=utf-8"]), Some(act.data.clone()), 0, TIME);
        return done.filter(|d| d.0).map(|_| ()).ok_or("wl-copy failed".into());
    }
    if let Some((program, args)) = plan.argv.split_first() {
        // Of its own: it does not end with this daemon, and a signal for that is none for it.
        let mut child = desk.program(program).args(args).envs(desk.session()).current_dir(&desk.account[5]).process_group(0).spawn().map_err(|e| format!("{program}: {e}"))?;
        std::thread::spawn(move || child.wait());
        return Ok(());
    }
    // The number may be another window's by now.
    let there = desk.windows().map_err(|e| e.1)?.into_iter().any(|w| (w.id, &w.key) == (plan.window, &plan.key));
    if !there {
        return Err("the window is gone".into());
    }
    let said = desk.ask(COMMAND, &format!("[con_id={}] {}", plan.window, plan.command)).map_err(|e| e.1)?;
    match said.as_arr().unwrap_or_default() {
        [all @ ..] if !all.is_empty() && all.iter().all(|r| yes(r, "success")) => Ok(()),
        all => Err(format!("sway refused: {}", shown(all.first().map_or("", |r| word(r, "error"))))),
    }
}

/// Tells the person, on the desktop, and waits for nothing. It is the title of the notification,
/// in which nothing is markup.
pub fn notify(uid: u32, text: String) {
    std::thread::spawn(move || tell(uid, &text));
}

/// The same, and waits until it is sent; an account without a desktop gets nothing.
pub fn tell(uid: u32, text: &str) {
    if let Ok(desk) = Desk::find(uid) {
        sub::status(desk.program("/usr/bin/notify-send").args(["--app-name", "rang", "--", text]), TIME);
    }
}

/// Everybody who is logged in, and so may have a desktop.
pub fn everybody() -> Vec<u32> {
    let users = std::fs::read_dir("/run/user").into_iter().flatten().flatten();
    users.filter_map(|d| d.file_name().to_str()?.parse().ok()).collect()
}

/// Locks the desktop of this account, for root, and waits until it is locked; whether it is, or
/// `None` when there is no desktop.
pub fn lock(uid: u32) -> Option<bool> {
    let desk = Desk::find(uid).ok()?;
    Some(sub::status(desk.program("/usr/bin/rang").arg("lock").envs(desk.session()), TIME) == Some(true))
}

/// Has the screens lit again. The first time after they were dark does nothing on a card that has
/// no table of colours, and sway says so in its log only (wlroots 0.20.2: it sends the table anew
/// then, and a card without one refuses all of it). So this asks until they are.
pub fn light(uid: u32) -> Result<(), String> {
    let desk = Desk::find(uid).map_err(|e| e.1)?;
    let end = Instant::now() + TIME;
    loop {
        desk.ask(COMMAND, "output * power on").map_err(|e| e.1)?;
        let outputs = desk.ask(OUTPUTS, "").map_err(|e| e.1)?;
        if !outputs.as_arr().unwrap_or_default().iter().any(|o| yes(o, "active") && !yes(o, "power")) {
            return Ok(());
        }
        if Instant::now() > end {
            return Err("the screens stay dark".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Where a program of this account finds its desktop, for the environment to start it with.
pub fn environment(uid: u32) -> Result<Vec<(&'static str, String)>, String> {
    let desk = Desk::find(uid).map_err(|(_, e)| e)?;
    let bus = format!("unix:path={}/bus", desk.dir);
    Ok(vec![("XDG_RUNTIME_DIR", desk.dir), ("WAYLAND_DISPLAY", desk.wayland), ("SWAYSOCK", desk.socket), ("DBUS_SESSION_BUS_ADDRESS", bus)])
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &str = r#"{"id":1,"type":"root","name":"root","rect":{"x":0,"y":0,"width":0,"height":0},"nodes":[
        {"id":2,"type":"output","name":"__i3","nodes":[{"id":3,"type":"workspace","name":"__i3_scratch","nodes":[],"floating_nodes":[
            {"id":9,"type":"floating_con","name":"agent","pid":90,"app_id":"x.agent","foreign_toplevel_identifier":"cc","visible":false,"focused":false,"nodes":[],"floating_nodes":[]}]}]},
        {"id":4,"type":"output","name":"V-1","nodes":[{"id":5,"type":"workspace","name":"1","nodes":[
            {"id":6,"type":"con","name":null,"nodes":[
                {"id":7,"type":"con","name":"a \"title\"\u001b[2J","pid":70,"app_id":"foot","foreign_toplevel_identifier":"aa","visible":true,"focused":true,"rect":{"x":-5,"y":25,"width":640,"height":695},"nodes":[],"floating_nodes":[]}]},
            {"id":8,"type":"con","name":"old","pid":80,"app_id":null,"nodes":[],"floating_nodes":[]}],"floating_nodes":[]}]}]}"#;

    #[test]
    fn the_windows_of_a_tree_and_what_is_shown_of_them() {
        let mut found = Vec::new();
        collect(&json::parse(TREE).unwrap(), "", &mut found);
        // A window without an identifier is none: nothing could be agreed to for it.
        assert_eq!(found.iter().map(|w| (w.id, w.key.as_str(), w.pid, w.workspace.as_str(), w.floating)).collect::<Vec<_>>(), [(9, "cc", 90, "", true), (7, "aa", 70, "1", false)]);
        let w = &found[1];
        assert_eq!(w.named("/usr/bin/foot (70)"), r#"window 7 of /usr/bin/foot (70), which calls itself foot and the window "a \"title\"\u{1b}[2J""#);
        assert_eq!(w.json(false), r#"{"id":7,"app":"foot","title":null,"workspace":"1","focused":true,"visible":true,"floating":false,"x":-5,"y":25,"width":640,"height":695}"#);
        assert_eq!(json::parse(&w.json(true)).unwrap().get("title").unwrap().as_str(), Some("a \"title\"\u{1b}[2J"));
        assert_eq!(shown(&"\u{e9}".repeat(SHOWN)).matches("\\u{e9}").count(), SHOWN);
        let cut = shown(&"\u{e9}".repeat(SHOWN + 1));
        assert!(cut.ends_with("\" (cut)") && cut.matches("\\u{e9}").count() == SHOWN, "{cut}");
    }

    #[test]
    fn sway_gets_commands_with_numbers_in_them_and_nothing_else() {
        let say = |w: &[&str]| command(w).map(|c| c.0);
        assert_eq!(say(&["close"]).unwrap(), "kill");
        assert_eq!(say(&["move", "3"]).unwrap(), "move container to workspace number 3");
        assert_eq!(say(&["resize", "800", "600"]).unwrap(), "resize set width 800 px height 600 px");
        for bad in [&["move", "3; exec x"][..], &["move", "0"], &["move", ""], &["move", "100"], &["resize", "800", "-1"], &["resize", "1"], &["exec", "x"], &["kill"], &[], &["close", "x"]] {
            assert_eq!(say(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn what_slurp_and_grim_say_is_read_strictly() {
        assert_eq!(region("10,-20 300x200\n").as_deref(), Some("10,-20 300x200"));
        for bad in ["", "10,20", "10,20 0x5", "10,20 3x5 -o x", "a,b 3x5", "-g,1 3x5", "1,2 3x-5"] {
            assert_eq!(region(bad), None, "{bad}");
        }
        assert_eq!(size(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x05\0\0\0\x02\xd0\x08"), Some((1280, 720)));
        for bad in [&b""[..], b"P6 1 1 255\n", b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x05\0"] {
            assert_eq!(size(bad), None);
        }
    }

    #[test]
    fn a_program_has_the_groups_of_the_account() {
        let group = "root:x:0:root\nwheel:x:10:root,ann\nann:x:1000:\nnetdev:x:28:annex,ann\nusers:x:100:annex\nbad:x\n";
        assert_eq!(groups("ann", 1000, group), [1000, 10, 28]);
        assert_eq!(groups("bob", 1001, group), [1001]);
    }

    #[test]
    fn only_an_application_of_the_system_by_its_name() {
        for bad in ["", "../x", "/etc/x", ".hidden", "a b", "a;b", "no-such-application"] {
            assert!(application(bad).unwrap_err().starts_with("there is no application"), "{bad}");
        }
    }

    #[test]
    fn who_listens_and_never_answers_holds_nothing_up() {
        let path = std::env::temp_dir().join(format!("deskd-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        // Nobody takes a connection: the queue of the listener is full after some of them. It is made
        // short here: on some machines it takes more than a process can open.
        extern "C" {
            fn listen(fd: c_int, backlog: c_int) -> c_int;
        }
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        // SAFETY: the descriptor is the listener's, which lives to the end of the test.
        assert_eq!(unsafe { listen(listener.as_raw_fd(), 8) }, 0);
        let start = Instant::now();
        let mut held = Vec::new();
        while let Some(s) = connect(&path) {
            held.push(s);
            assert!(held.len() < 10_000 && start.elapsed() < Duration::from_secs(20));
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::fs::remove_file(&path).unwrap();
        assert!(connect(&path).is_none() && connect(Path::new(&"/x".repeat(60))).is_none());
    }
}
