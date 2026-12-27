//! The ranking (D08.10): which rows a typed line shows, and in what order. A pure function
//! of the index and the line (a path being typed also reads that one directory), so both
//! skins show the same list and the order is tested with fixtures.
//!
//! Rows are ordered by, in turn: the match class of the typed word against the row's name
//! (exact, prefix, start of a word, subsequence; the description last, from three
//! characters on); the kind (`program` and `app`, `view`, `system`, `install`); pinned rows
//! first; frecency; the shorter name; the name; a row of the system before one of the user.
//! One thing is above the kinds: the whole name of a system action is that action (`group`).
//! The row of the agent is always there and always last, so it is the first one, which Enter
//! acts on, only when nothing else matches - or when the line starts with `?`.
use crate::index::{Index, Kind, Row, Target};
use crate::matcher::Class;
use crate::query::Query;
use crate::system;
use std::cmp::Ordering;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

/// Rows shown at most (the agent row, when there is one, is a ninth).
pub const SHOWN: usize = 8;
/// With an empty box: the pins, then this many rows of the highest frecency.
pub const HOME_RECENT: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub row: Row,
    /// `None` in the home state, for the shell row and for a path.
    pub class: Option<Class>,
}

/// The place of the row's kind inside a class. A system action that does something, named in
/// full, is before a program of that name: `reboot` asks, and is not `/sbin/reboot` (F113).
fn group(class: Class, row: &Row) -> u8 {
    let acts = matches!(row.target, Target::System { built: true, .. } | Target::LoginShell | Target::LogOut);
    if acts && class == Class::Exact {
        0
    } else {
        row.kind.group() + 1
    }
}

fn order(ca: Class, a: &Row, cb: Class, b: &Row) -> Ordering {
    ca.cmp(&cb)
        .then(group(ca, a).cmp(&group(cb, b)))
        .then(b.pin.is_some().cmp(&a.pin.is_some()))
        .then(b.frecency.total_cmp(&a.frecency))
        .then_with(|| a.lower.chars().count().cmp(&b.lower.chars().count()))
        .then_with(|| a.lower.cmp(&b.lower))
        .then(a.user.cmp(&b.user))
        .then_with(|| a.key().cmp(b.key()))
}

/// The row of a line that holds shell syntax. It is built from nothing but the fact that
/// such a line was typed; what it runs is `resolve::shell_argv`.
fn shell_row() -> Row {
    Row::new(Kind::Shell, "Run in a shell", "the line, by the login shell", false, Target::Shell)
}

/// The row that hands the line to the agent (X4: explicit only). It names the agent.
fn agent_row(index: &Index) -> Hit {
    let row = match &index.agent {
        Some(id) => Row::new(Kind::Agent, format!("Ask {id}"), "the line, as its first message", false, Target::Agent),
        None => Row::new(Kind::Agent, "Set up an agent", "the line is not sent anywhere", false, Target::Agent),
    };
    Hit { row, class: None }
}

fn is_path(word: &str) -> bool {
    word.starts_with('/') || word.starts_with("./") || word.starts_with("~/")
}

/// A path being typed: the executables and the directories of its directory whose names
/// start with what follows the last `/`. A name starting with a dot shows only once the
/// dot is typed. The row's name is the path as typed, completed.
fn complete_path(index: &Index, typed: &str) -> Vec<Hit> {
    let cut = typed.rfind('/').map_or(0, |i| i + 1);
    let (shown_dir, prefix) = typed.split_at(cut);
    let dir: PathBuf = if let Some(rest) = shown_dir.strip_prefix("~/") {
        match &index.home {
            Some(h) => h.join(rest),
            None => return vec![],
        }
    } else if let Some(rest) = shown_dir.strip_prefix("./") {
        match std::env::current_dir() {
            Ok(d) => d.join(rest),
            Err(_) => return vec![],
        }
    } else {
        PathBuf::from(shown_dir)
    };
    let (Ok(entries), Some(dir_str)) = (fs::read_dir(&dir), dir.to_str()) else { return vec![] };
    let user = index.home.as_deref().is_some_and(|h| dir.starts_with(h));
    let mut rows: Vec<Row> = vec![];
    for e in entries.flatten() {
        let Ok(name) = e.file_name().into_string() else { continue };
        if !name.starts_with(prefix) || (name.starts_with('.') && !prefix.starts_with('.')) {
            continue;
        }
        let Ok(meta) = fs::metadata(e.path()) else { continue };
        let path = format!("{}/{name}", dir_str.trim_end_matches('/'));
        if meta.is_dir() {
            rows.push(Row::new(Kind::Directory, format!("{shown_dir}{name}/"), "", user, Target::Directory));
        } else if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
            // Its key in a history is the path, never the name of a program found in `PATH`.
            let mut row = Row::new(Kind::Program, format!("{shown_dir}{name}"), "", user, Target::Program { path: path.clone() });
            row.id = Some(path);
            rows.push(row);
        }
    }
    // The name that is typed in full first, then by name.
    rows.sort_by(|a, b| (b.name == typed).cmp(&(a.name == typed)).then_with(|| a.name.cmp(&b.name)));
    rows.into_iter().map(|row| Hit { row, class: None }).collect()
}

fn matches(index: &Index, q: &Query, room: usize) -> Vec<Hit> {
    let first = q.first.to_lowercase();
    let whole = if q.args.is_empty() { first.clone() } else { q.whole().to_lowercase() };
    let action = system::named(&whole);
    let mut found: Vec<(Class, u32)> = vec![];
    for (i, r) in index.rows.iter().enumerate() {
        let word = if r.kind.takes_arguments() { &first } else { &whole };
        let class = if r.kind == Kind::System && r.lower == action { Some(Class::Exact) } else { r.class(word) };
        if let Some(class) = class {
            found.push((class, i as u32));
        }
    }
    let row = |i: u32| &index.rows[i as usize];
    let by = |a: &(Class, u32), b: &(Class, u32)| order(a.0, row(a.1), b.0, row(b.1));
    if room > 0 && found.len() > room {
        found.select_nth_unstable_by(room - 1, by);
    }
    found.truncate(room);
    found.sort_by(by);
    found.into_iter().map(|(class, i)| Hit { row: row(i).clone(), class: Some(class) }).collect()
}

/// The home state: the pins in their order, then the rows of the highest frecency.
fn home(index: &Index) -> Vec<Hit> {
    let mut pins: Vec<&Row> = index.rows.iter().filter(|r| r.pin.is_some()).collect();
    pins.sort_by(|a, b| a.pin.cmp(&b.pin).then(a.user.cmp(&b.user)).then_with(|| a.key().cmp(b.key())));
    let mut recent: Vec<&Row> = index.rows.iter().filter(|r| r.pin.is_none() && r.frecency > 0.0).collect();
    recent.sort_by(|a, b| {
        b.frecency.total_cmp(&a.frecency).then_with(|| a.lower.cmp(&b.lower)).then(a.user.cmp(&b.user)).then_with(|| a.key().cmp(b.key()))
    });
    recent.truncate(HOME_RECENT);
    pins.into_iter().chain(recent).take(SHOWN).map(|r| Hit { row: r.clone(), class: None }).collect()
}

/// The rows of a typed line, best first, `SHOWN` at most, and the row of the agent.
pub fn rank(index: &Index, q: &Query) -> Vec<Hit> {
    if q.is_empty() {
        return if q.ask_agent { vec![agent_row(index)] } else { home(index) };
    }
    let mut hits = Vec::with_capacity(SHOWN + 1);
    // A line with shell syntax is, most likely, meant for a shell: that row comes first.
    // It is the only row that hands the line to a shell, and only this typed line makes it.
    if q.shell_syntax && !q.ask_agent {
        hits.push(Hit { row: shell_row(), class: None });
    }
    let room = SHOWN - hits.len();
    if is_path(&q.first) {
        hits.extend(complete_path(index, &q.first).into_iter().take(room));
    } else {
        hits.extend(matches(index, q, room));
    }
    hits.insert(if q.ask_agent { 0 } else { hits.len() }, agent_row(index));
    hits
}
