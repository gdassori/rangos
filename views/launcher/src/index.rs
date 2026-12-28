//! The index (D08.10, "Completion sources"): every row the launcher can offer, read once
//! when it opens. All sources are local files; nothing is started and nothing is asked of
//! the network.
//!
//! | Source | Read from | Kind |
//! |---|---|---|
//! | installed programs | the executables in the directories of the login `PATH` | `program` |
//! | applications | the `.desktop` files of the applications directories | `app` |
//! | views | the `.view` files of the shipped and the saved views | `view` |
//! | system actions | a table (`system`) | `system` |
//! | installable commands | the layers of the commands database and `alpine.idx` | `install` |
//! | entries of the vault | the names of the files in `~/.passage/store` | `vault` |
//!
//! The row of the agent is made from the typed line (`rank`); which agent it names is read here.
//!
//! A name or a description is data from a file anyone may have written: `name` is kept as
//! it was read, because it is matched and may become an argv element; `description` is only
//! ever shown, so it is sanitised here (`view_core::sanitize`). A skin sanitises `name`
//! before it draws it.
use crate::cache::{self, Cache};
use crate::desktop;
use crate::history::{History, Settings};
use crate::matcher::{self, Class};
use crate::system::{Sys, SYSTEM};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use view_core::commands;
use view_core::parse::lex_line;
use view_core::sanitize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Program,
    App,
    View,
    System,
    Install,
    /// The one row made from the typed line itself: `Run in a shell`.
    Shell,
    /// A directory, while a path is being typed: it completes, it does not run.
    Directory,
    /// The typed line, for the agent: `Ask <id>`.
    Agent,
    /// An entry of `rang vault`: its name, never what is in it.
    Vault,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Program => "program",
            Kind::App => "app",
            Kind::View => "view",
            Kind::System => "system",
            Kind::Install => "install",
            Kind::Shell => "shell",
            Kind::Directory => "directory",
            Kind::Agent => "agent",
            Kind::Vault => "vault",
        }
    }

    /// The order of the kinds inside a match class: what is installed, then views, then
    /// system actions, then the entries of the vault, then what could be installed.
    pub fn group(self) -> u8 {
        match self {
            Kind::Program | Kind::App | Kind::Shell | Kind::Directory => 0,
            Kind::View => 1,
            Kind::System => 2,
            Kind::Vault => 3,
            Kind::Install => 4,
            Kind::Agent => 5,
        }
    }

    /// A program takes the words after its name as arguments. A view, a system action and an
    /// entry of the vault take none: they are matched against the whole line (`power off`). The agent's row takes
    /// the line itself, not its words.
    pub fn takes_arguments(self) -> bool {
        !matches!(self, Kind::View | Kind::System | Kind::Vault | Kind::Agent)
    }

    /// What is chosen of these is written down nowhere: neither the row nor the typed line.
    pub fn is_private(kind: &str) -> bool {
        kind == Kind::Agent.as_str() || kind == Kind::Vault.as_str()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// An executable file, by its absolute path.
    Program { path: String },
    /// The argv of an `Exec` line, its program already an absolute path.
    App { argv: Vec<String>, terminal: bool },
    /// The view of the row's name.
    View,
    /// `argv: None`: the design names the row and not yet the command it runs. `built`: the
    /// verb of that command does something in this version.
    System { argv: Option<&'static [&'static str]>, built: bool, confirm: bool },
    /// A line of the commands database: the route and what it installs, or an alias, or a note.
    Install(commands::Target),
    /// The typed line, for the login shell of the account to read.
    Shell,
    /// The login shell of the account, by itself: the system action `shell`.
    LoginShell,
    /// The end of the session: the system action `log out`.
    LogOut,
    Directory,
    /// The typed line as one argument of `rang agent start`, or `rang agent login`.
    Agent,
    /// The entry of the row's name.
    Vault,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub kind: Kind,
    /// As read; matched, completed, and shown only after sanitising.
    pub name: String,
    /// `name` in lowercase: what the matcher sees.
    pub lower: String,
    /// A second name the row answers to, in lowercase: the program an application runs.
    pub also: Option<String>,
    /// One line, sanitised. May be empty.
    pub description: String,
    desc_lower: String,
    /// From a place the user (so any process of the user) can write to.
    pub user: bool,
    pub target: Target,
    /// The row's key in the history and in a pin, when it is not its name: an
    /// application's file name without `.desktop`.
    pub id: Option<String>,
    /// The program an application is: its launches count for the application's row.
    pub program: Option<String>,
    /// Pinned, and its place among the pins.
    pub pin: Option<u16>,
    pub frecency: f32,
}

impl Row {
    pub fn new(kind: Kind, name: impl Into<String>, description: &str, user: bool, target: Target) -> Row {
        let (name, description) = (name.into(), sanitize::line(description));
        Row {
            kind,
            lower: name.to_lowercase(),
            name,
            also: None,
            desc_lower: description.to_lowercase(),
            description,
            user,
            target,
            id: None,
            program: None,
            pin: None,
            frecency: 0.0,
        }
    }

    /// The row's key in the history and in a pin, next to its kind.
    pub fn key(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.name)
    }

    /// The match class of a lowercase word against this row: its name, its second name,
    /// and last its description.
    pub fn class(&self, word: &str) -> Option<Class> {
        let mut class = matcher::name(&self.lower, word);
        if let (Some(also), true) = (&self.also, class != Some(Class::Exact)) {
            class = match (class, matcher::name(also, word)) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
        class.or_else(|| matcher::description(&self.desc_lower, word).then_some(Class::Description))
    }
}

/// The directories of a login `PATH` on this system (the value its `/etc/profile` sets), not
/// the caller's: what the launcher lists does not depend on the shell it was called from.
const LOGIN_PATH: [&str; 6] = ["/usr/local/sbin", "/usr/local/bin", "/usr/sbin", "/usr/bin", "/sbin", "/bin"];

/// Where the sources are. `standard` is the running system; tests point it at fixtures.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// The directories of the login `PATH`, in its order. A relative one is not read.
    pub path: Vec<PathBuf>,
    /// The user's home: what is under it is tagged `user`, and `~/` is this directory.
    pub home: Option<PathBuf>,
    /// The applications directories, the one that wins last.
    pub applications: Vec<PathBuf>,
    /// The views directories, the one that wins last.
    pub views: Vec<PathBuf>,
    /// The layers of the commands database (directories of `*.cmd` files), the one that wins last.
    pub commands: Vec<PathBuf>,
    /// `cmd<TAB>package` for the whole package index.
    pub alpine_idx: Option<PathBuf>,
    /// A graphical session: applications with `Terminal=false` are listed. On a console
    /// they are not, and neither are the programs they run.
    pub graphical: bool,
    /// The names of the running desktop (`XDG_CURRENT_DESKTOP`), for `OnlyShowIn`.
    pub desktops: Vec<String>,
    /// The cache file (see `cache`), or none.
    pub cache: Option<PathBuf>,
    /// The account database and the uid of the user: where the login shell is read from.
    pub passwd: Option<PathBuf>,
    pub uid: Option<u32>,
    /// The files that name the active agent, the one that wins first.
    pub agent: Vec<PathBuf>,
    /// The vault of the user: `<name>.age` for each entry.
    pub vault: Option<PathBuf>,
}

impl Sources {
    /// The sources of the running system, for the product `id` and the user of `home`.
    pub fn standard(id: &str, home: Option<PathBuf>, graphical: bool, desktops: Vec<String>) -> Sources {
        let share = Path::new("/usr/share");
        let mut path: Vec<PathBuf> = LOGIN_PATH.iter().map(PathBuf::from).collect();
        let (mut applications, mut views) = (vec![share.join("applications")], vec![share.join(id).join("views")]);
        let agent = home.as_ref().map(|h| h.join(".config").join(id).join("agent"));
        if let Some(h) = &home {
            path.push(h.join(".local/bin"));
            applications.push(h.join(".local/share/applications"));
            views.push(h.join(".local/share").join(id).join("views"));
        }
        let vault = home.as_ref().map(|h| h.join(".passage/store"));
        Sources {
            vault,
            path,
            home,
            applications,
            views,
            commands: vec![share.join(id).join("commands"), Path::new("/etc").join(id).join("commands")],
            alpine_idx: Some(share.join(id).join("commands/alpine.idx")),
            graphical,
            desktops,
            cache: None,
            passwd: Some(PathBuf::from("/etc/passwd")),
            uid: cache::me(),
            // The choice of `rang agent use`, which is what `rang agent start` goes by; then
            // the state of the system, which says `off` after every boot.
            agent: agent.into_iter().chain([PathBuf::from("/run/os/agent.state")]).collect(),
        }
    }

    fn is_user(&self, p: &Path) -> bool {
        self.home.as_deref().is_some_and(|h| p.starts_with(h))
    }
}

pub(crate) fn executable_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The names in `dir` that end in `.ext`, without it, in name order. A name that is not
/// UTF-8 is left out: it could be neither shown nor printed as it is.
fn stems(dir: &Path, ext: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(ext).filter(|s| !s.is_empty()).map(str::to_string))
        .collect();
    out.sort();
    out
}

struct Programs {
    /// Absolute path (its last component is the name), from a directory of the user.
    found: Vec<(String, bool)>,
    /// name -> the path a launch of that bare name means: the first in the directories
    /// that are not the user's, else the first in the user's.
    which: HashMap<String, String>,
}

/// The names of the executable files of a directory. A name that is not UTF-8 is left out.
fn executables(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else { return vec![] };
    let runs = |e: &fs::DirEntry| match e.file_type() {
        Ok(t) if t.is_symlink() => executable_file(&e.path()),
        Ok(t) if t.is_file() => e.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0),
        _ => false,
    };
    entries.flatten().filter(runs).filter_map(|e| e.file_name().into_string().ok()).collect()
}

fn scan_path(s: &Sources, cache: &mut Cache) -> Programs {
    let (mut found, mut which) = (vec![], HashMap::new());
    // The directories that are not the user's first: there a name is one program, the
    // first in the order of `PATH`.
    for dir in s.path.iter().filter(|d| d.is_absolute() && !s.is_user(d)) {
        let Some(dir_str) = dir.to_str() else { continue };
        for name in cache.programs(dir_str, || executables(dir)) {
            if !which.contains_key(name) {
                let path = format!("{}/{name}", dir_str.trim_end_matches('/'));
                which.insert(name.clone(), path.clone());
                found.push((path, false));
            }
        }
    }
    // A directory of the user is read every time: it is small, and a script made
    // executable there a moment ago must show. Its programs are rows of their own, tagged.
    let mut seen: HashSet<String> = HashSet::new();
    for dir in s.path.iter().filter(|d| d.is_absolute() && s.is_user(d)) {
        let Some(dir_str) = dir.to_str() else { continue };
        for name in executables(dir) {
            if seen.contains(&name) {
                continue;
            }
            let path = format!("{}/{name}", dir_str.trim_end_matches('/'));
            which.entry(name.clone()).or_insert_with(|| path.clone());
            seen.insert(name);
            found.push((path, true));
        }
    }
    Programs { found, which }
}

struct App {
    id: String,
    entry: desktop::Entry,
    user: bool,
}

/// The entries that are shown here. A file name found in a directory of higher precedence
/// is not read again in a lower one, whatever the higher file holds: that is how
/// `Hidden=true` in the user's directory removes an entry of the system.
fn scan_applications(s: &Sources) -> Vec<App> {
    let (mut out, mut seen) = (vec![], HashSet::new());
    for dir in s.applications.iter().rev() {
        let user = s.is_user(dir);
        for id in stems(dir, ".desktop") {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(src) = fs::read_to_string(dir.join(format!("{id}.desktop"))) else { continue };
            match desktop::parse(&src) {
                Ok(e) if !e.hidden && !e.no_display && e.shown_in(&s.desktops) => out.push(App { id, entry: e, user }),
                _ => {}
            }
        }
    }
    out
}

/// A view's name is what `vw run <name>` takes: lowercase letters, digits and `-`.
fn view_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
}

/// The title of a view: its first statement, `view "Title"`, read with the views lexer.
pub fn view_title(src: &str) -> Option<String> {
    for (n, line) in src.lines().enumerate() {
        let words = lex_line(line, n + 1).ok()?;
        if words.is_empty() {
            continue;
        }
        let header = words.len() == 2 && !words[0].quoted && words[0].text == "view" && words[1].quoted;
        return (header && words[1].placeholders().next().is_none()).then(|| words[1].text.clone());
    }
    None
}

/// name, title, saved by the user. A saved view hides the shipped one of the same name,
/// as it does for `vw run`. Archived views are in a directory of their own and not read.
fn scan_views(s: &Sources) -> Vec<(String, String, bool)> {
    let (mut out, mut seen) = (vec![], HashSet::new());
    for dir in s.views.iter().rev() {
        let user = s.is_user(dir);
        for name in stems(dir, ".view").into_iter().filter(|n| view_name(n)) {
            if !seen.insert(name.clone()) {
                continue;
            }
            let title = fs::read_to_string(dir.join(format!("{name}.view"))).ok().and_then(|src| view_title(&src));
            if let Some(title) = title {
                out.push((name, title, user));
            }
        }
    }
    out
}

fn command_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// The files of the commands database, in the order they are read, and what says that
/// they are still the same files (`None` while one of them is still settling).
fn command_files(s: &Sources) -> (Vec<PathBuf>, Option<String>) {
    let (mut files, mut stamp) = (vec![], Some(String::new()));
    let mut add = |name: &str, path: &Path| {
        stamp = stamp.take().zip(cache::stamp(path)).map(|(all, one)| format!("{all}{name}={one};"));
    };
    for dir in &s.commands {
        let mut names = stems(dir, ".cmd");
        names.sort_by_key(|f| f == "learned");
        add(&dir.to_string_lossy(), dir);
        for f in names {
            let file = dir.join(format!("{f}.cmd"));
            add(&f, &file);
            files.push(file);
        }
    }
    if let Some(idx) = &s.alpine_idx {
        add(&idx.to_string_lossy(), idx);
    }
    (files, stamp)
}

/// The commands database as `ao which` reads it (D05.6): the `*.cmd` files of each layer in
/// name order, `learned.cmd` last, a later line of the same name replacing an earlier one;
/// then `alpine.idx` for the names no layer has. A line that does not parse is skipped.
fn parse_commands(files: &[PathBuf], alpine_idx: Option<&Path>) -> Vec<commands::Entry> {
    let mut out: Vec<commands::Entry> = vec![];
    let mut at: HashMap<String, usize> = HashMap::new();
    for file in files {
        let Ok(src) = fs::read_to_string(file) else { continue };
        for e in commands::parse(&src).0.entries {
            match at.get(&e.name) {
                Some(&i) => out[i] = e,
                None => {
                    at.insert(e.name.clone(), out.len());
                    out.push(e);
                }
            }
        }
    }
    let idx = alpine_idx.and_then(|p| fs::read_to_string(p).ok()).unwrap_or_default();
    for (n, line) in idx.lines().enumerate() {
        let Some((name, package)) = line.split_once('\t') else { continue };
        let package_ok = command_name(package) && package.starts_with(|c: char| c.is_ascii_alphanumeric());
        if command_name(name) && package_ok && !at.contains_key(name) {
            at.insert(name.to_string(), out.len());
            let target = commands::Target::Apk { package: package.to_string(), sandbox: false };
            out.push(commands::Entry { name: name.to_string(), target, description: None, line: n + 1 });
        }
    }
    out
}

/// The id in a file that names an agent, by the rule of its definition (D06.4): a file that
/// says anything else, `off` among it, names none.
fn agent_id(file: &Path) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    let id = text.trim();
    let word = id.len() <= 32 && id.starts_with(|c: char| c.is_ascii_lowercase()) && id.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'));
    (word && id != "off").then(|| id.to_string())
}

/// The names of the entries below `dir`, a directory of the vault, that `rang vault` takes: no
/// link is followed, since a remote can send one, and no name starts with a dot or a dash.
fn scan_vault(dir: &Path, before: &str, out: &mut Vec<String>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let (Ok(name), Ok(kind)) = (e.file_name().into_string(), e.file_type()) else { continue };
        if name.starts_with(['.', '-']) || name.chars().any(char::is_control) {
            continue;
        }
        if kind.is_dir() && before.len() + name.len() < 200 {
            scan_vault(&e.path(), &format!("{before}{name}/"), out);
        } else if let (true, Some(name)) = (kind.is_file(), name.strip_suffix(".age")) {
            out.push(format!("{before}{name}"));
        }
    }
}

/// Every row, and what a bare program name means.
#[derive(Debug, Clone, Default)]
pub struct Index {
    pub rows: Vec<Row>,
    which: HashMap<String, String>,
    pub home: Option<PathBuf>,
    /// The login shell of the account, as its line of the account database names it.
    pub shell: Option<String>,
    /// The id of the active agent; none when none was set up.
    pub agent: Option<String>,
    /// This is a graphical session (`Sources::graphical`).
    pub graphical: bool,
}

impl Index {
    pub fn build(s: &Sources) -> Index {
        let mut cache = Cache::open(s.cache.as_deref());
        let programs = scan_path(s, &mut cache);
        let (files, stamp) = command_files(s);
        cache.commands(stamp, || parse_commands(&files, s.alpine_idx.as_deref()));
        cache.save();
        let database = cache.into_database();
        let mut rows = Vec::with_capacity(programs.found.len() + database.len() + 64);

        // Applications first. An entry whose `Exec` is a program of `PATH` and nothing else is
        // that program: one row, the entry's, which also answers to the program's name. An
        // entry that gives its program arguments (`env X=1 app`, `foot -e top`) leaves the
        // program's own row alone.
        let mut taken: HashSet<String> = HashSet::new();
        for app in scan_applications(s) {
            let e = app.entry;
            let resolve = |program: &str| match program.starts_with('/') {
                true => executable_file(Path::new(program)).then(|| program.to_string()),
                false => programs.which.get(program).cloned(),
            };
            let Some(path) = resolve(&e.exec[0]) else { continue };
            if e.try_exec.as_deref().is_some_and(|t| resolve(t).is_none()) {
                continue;
            }
            let alone = e.exec.len() == 1;
            if alone {
                taken.insert(path.clone());
            }
            if !s.graphical && !e.terminal {
                continue;
            }
            let user = app.user || s.is_user(Path::new(&path));
            let program = path.rsplit('/').next().unwrap_or("").to_string();
            let is_program = alone && programs.which.get(&program) == Some(&path);
            let mut argv = e.exec;
            argv[0] = path;
            let mut row = Row::new(Kind::App, &e.name, &e.comment, user, Target::App { argv, terminal: e.terminal });
            row.id = Some(app.id);
            if is_program {
                row.also = Some(program.to_lowercase()).filter(|p| *p != row.lower);
                row.program = Some(program);
            }
            rows.push(row);
        }

        let described: HashMap<&str, &str> = database
            .iter()
            .filter(|e| !matches!(e.target, commands::Target::Alias { .. } | commands::Target::Note { .. }))
            .filter_map(|e| Some((e.name.as_str(), e.description.as_deref()?)))
            .collect();
        for (path, user) in programs.found {
            if !taken.contains(&path) {
                let name = path.rsplit('/').next().unwrap_or("").to_string();
                let description = described.get(name.as_str()).copied().unwrap_or("");
                rows.push(Row::new(Kind::Program, name, description, user, Target::Program { path }));
            }
        }

        for (name, title, user) in scan_views(s) {
            rows.push(Row::new(Kind::View, &name, &title, user, Target::View));
        }

        for (name, description, runs, confirm) in SYSTEM {
            let target = match runs {
                Sys::Verb { argv, built } => Target::System { argv: Some(argv), built, confirm },
                Sys::NotYet => Target::System { argv: None, built: false, confirm },
                Sys::LoginShell => Target::LoginShell,
                Sys::LogOut => Target::LogOut,
            };
            rows.push(Row::new(Kind::System, name, description, false, target));
        }

        if let Some(vault) = &s.vault {
            let mut names = vec![];
            scan_vault(vault, "", &mut names);
            let does = if s.graphical { "a secret: in the clipboard for 45 s" } else { "a secret: shown here, 45 s at most" };
            for name in names {
                let mut row = Row::new(Kind::Vault, name, does, false, Target::Vault);
                // It is the same on every row: nothing to find one by.
                row.desc_lower.clear();
                rows.push(row);
            }
        }

        // What can be installed, unless a program of that name is installed already.
        drop(described);
        for e in database {
            if programs.which.contains_key(&e.name) {
                continue;
            }
            let alias;
            let description = match &e.target {
                commands::Target::Alias { command } => {
                    alias = format!("the same as {command}");
                    &alias
                }
                commands::Target::Note { text } => text,
                _ => e.description.as_deref().unwrap_or(""),
            };
            let description = sanitize::line(description);
            let mut row = Row::new(Kind::Install, e.name, "", false, Target::Install(e.target));
            row.desc_lower = description.to_lowercase();
            row.description = description;
            rows.push(row);
        }

        let passwd = s.passwd.as_ref().and_then(|p| fs::read_to_string(p).ok());
        let shell = passwd.zip(s.uid).and_then(|(db, uid)| crate::account::login_shell(&db, uid));
        let agent = s.agent.iter().find_map(|f| agent_id(f));
        Index { rows, which: programs.which, home: s.home.clone(), shell, agent, graphical: s.graphical }
    }

    /// The absolute path a bare program name means, in the login `PATH`.
    pub fn which(&self, name: &str) -> Option<&str> {
        self.which.get(name).map(String::as_str)
    }

    /// Give every row its frecency at `now` and its pin. A row of the user that has the
    /// name of a row of the system, in the same group of kinds, gets no more of either than
    /// that row: whatever a history or a settings file says, it sorts below it.
    pub fn apply(&mut self, history: &History, settings: &Settings, now: i64) {
        let frecency = history.frecency(now);
        let score = |kind: &str, key: &str| frecency.get(&(kind, key)).copied().unwrap_or(0.0);
        let place = |kind: &str, key: &str| {
            settings.pins.iter().position(|(k, v)| k == kind && v == key).map(|i| i.min(u16::MAX as usize) as u16)
        };
        let program = Kind::Program.as_str();
        // A row that can be installed was never launched and cannot be pinned; that of a secret
        // would be on the screen before anybody asks for it.
        for r in self.rows.iter_mut().filter(|r| !matches!(r.kind, Kind::Install | Kind::Vault)) {
            let (kind, also) = (r.kind.as_str(), r.program.as_deref());
            r.frecency = score(kind, r.key()) + also.map_or(0.0, |p| score(program, p));
            r.pin = [place(kind, r.key()), also.and_then(|p| place(program, p))].into_iter().flatten().min();
        }
        let raised = |r: &Row| r.pin.is_some() || r.frecency > 0.0;
        let names: HashSet<String> = self.rows.iter().filter(|r| r.user && raised(r)).map(|r| r.lower.clone()).collect();
        if names.is_empty() {
            return;
        }
        // (group of kinds, name) -> pinned and frecency of the best row of the system.
        let mut system: HashMap<(u8, String), (bool, f32)> = HashMap::new();
        for r in self.rows.iter().filter(|r| !r.user && r.kind != Kind::Install && names.contains(r.lower.as_str())) {
            let best = system.entry((r.kind.group(), r.lower.clone())).or_insert((false, 0.0));
            *best = (best.0 || r.pin.is_some(), best.1.max(r.frecency));
        }
        for r in self.rows.iter_mut().filter(|r| r.user && raised(r)) {
            if let Some(&(pinned, frecency)) = system.get(&(r.kind.group(), r.lower.clone())) {
                r.frecency = r.frecency.min(frecency);
                if !pinned {
                    r.pin = None;
                }
            }
        }
    }
}
