//! `ao which <command>` (T05.6; D05.6 of plan/design/05-software.md): what a command that
//! was not found is, and how to get it. `rang cnf` is the same code under its first name
//! (a verb of `rang`). The shell calls it for every command it does not find
//! (`command_not_found_handle`, /etc/profile.d/cnf.sh).
//!
//! The lookup, in the order of D05.6, all of it local, with no network and no agent:
//! 1. the command is installed after all: on the `PATH`, or in a place that is not on the
//!    `PATH` here (the shims of mise, `~/.local/bin`);
//! 2. its name is in the commands database (`*.cmd`, the format `vw cmd check` checks),
//!    the last layer first: what was learned
//!    (`~/.local/share/<product id>/commands/learned.cmd`), the person's other files in
//!    that directory, the system's own in `/etc/<product id>/commands`, and the shipped
//!    one in `/usr/share/<product id>/commands`;
//! 3. its name is in `alpine.idx` of the shipped directory (`command<TAB>package`), when
//!    that file is there;
//! 4. it is a name of the database or of the `PATH` with one or two letters wrong;
//! 5. an agent was asked about it before and knew nothing (`~/.cache/<product id>/cnf.tsv`).
//!
//! Then, and only where a person is at the terminal (standard input, output and error
//! are all one), the active agent is asked - if it
//! answers on this machine and at no cost (`agent::for_a_miss`; X4: an agent that needs
//! the network or costs something is never asked from here). Its answer is text: it is
//! shown with its control characters made harmless, and it is used only if it is one line
//! of the commands format for the name that was typed, of a route that can be checked
//! here, and the person says yes. Then the line is appended to `learned.cmd`, written out
//! again from what was parsed, never as the agent sent it.
//!
//! Nothing is installed here: where the person chooses to install, `ao add` or `ao try` is
//! run with the package's name, and shows its plan and asks as it always does.
//!
//! Everything is said on stderr (the command that was typed may be one of a pipeline);
//! `--json` prints one object on stdout instead, asks nothing and asks no agent.
use crate::agent::{self, json_string, Asked};
use crate::agentfile::{lex_line, Word};
use crate::{mise, Table};
use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The product id of the recipe (`recipe.conf`), handed over by `build.rs`.
const PRODUCT_ID: &str = env!("RANG_PRODUCT_ID");
const AO: &str = "/usr/bin/ao";
pub const USAGE: &str = "usage: ao which [--json] <command>\n       rang cnf [--json] <command>   (the same)\n";
/// A file of the database is some hundred KiB; one larger than this is not read.
const MAX_FILE: u64 = 8 * 1024 * 1024;
/// Longest description, in characters (D05.6).
const DESCRIPTION_MAX: usize = 80;
/// What is shown of an agent's answer, in characters.
const SHOWN_MAX: usize = 240;
/// How many similar names are offered.
const SIMILAR_MAX: usize = 3;

/// What a line of the database says to do (D05.6).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// `sandbox` is the mark `@box`.
    Apk { package: String, sandbox: bool },
    Deb { package: String, repo: Option<String> },
    /// `tool[@version]`, as it is handed to `ao mise`.
    Mise(String),
    /// The line `mise mise`: the program mise, which the route itself installs.
    MiseItself,
    Alias(String),
    Note(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    target: Target,
    description: Option<String>,
}

/// A command's name: `[A-Za-z0-9._+-]+`.
fn is_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'))
}

/// A package, a repository or a version: a name that starts with a letter or a digit.
fn is_package(s: &str) -> bool {
    is_name(s) && s.as_bytes()[0].is_ascii_alphanumeric()
}

/// A mise tool: a registry name or a `backend:owner/name` form.
fn is_tool(s: &str) -> bool {
    s.len() <= 128
        && s.bytes().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-' | b':' | b'/'))
}

/// A text of the database in quotes, as the lexer reads it back.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The words of one line as an entry: the rules of `entry_line` in
/// views/view-core/src/commands.rs, which is what `vw cmd check` applies. A line this
/// accepts is one the checker accepts.
fn entry(ws: &[Word]) -> Result<Entry, String> {
    let (head, route) = match ws {
        [head, route, ..] if !head.quoted && is_name(&head.text) => (head, route),
        [head, ..] if head.quoted || !is_name(&head.text) => return Err("it does not start with a command's name".to_string()),
        _ => return Err("it names no route (apk, deb, mise, alias, note)".to_string()),
    };
    let name = head.text.clone();
    let route = match route.text.as_str() {
        r @ ("apk" | "deb" | "mise" | "alias" | "note") if !route.quoted => r,
        _ => return Err("its second word is not a route (apk, deb, mise, alias, note)".to_string()),
    };
    let mut args = &ws[2..];
    if route == "note" {
        return match args {
            [t] if !t.text.trim().is_empty() => Ok(Entry { name, target: Target::Note(t.text.clone()), description: None }),
            _ => Err("`note` takes one text, in quotes".to_string()),
        };
    }
    let mut description = None;
    if let Some((last, rest)) = args.split_last().filter(|(w, _)| w.quoted) {
        let n = last.text.chars().count();
        if n == 0 || n > DESCRIPTION_MAX {
            return Err(format!("a description is 1 to {DESCRIPTION_MAX} characters"));
        }
        description = Some(last.text.clone());
        args = rest;
    }
    if args.iter().any(|w| w.quoted) {
        return Err("only the description is quoted, and it comes last".to_string());
    }
    if route == "mise" && name == mise::ROUTE && args.is_empty() {
        return Ok(Entry { name, target: Target::MiseItself, description });
    }
    let Some((first, marks)) = args.split_first() else {
        return Err(format!("`{route}` needs a target"));
    };
    if marks.len() > usize::from(route == "apk" || route == "deb") {
        return Err("too many words (a description must be in quotes)".to_string());
    }
    let mark = match marks.first() {
        Some(m) => match m.text.strip_prefix('@').filter(|r| is_package(r)) {
            Some(r) => Some(r),
            None => return Err("after the target comes `@name` or a description in quotes".to_string()),
        },
        None => None,
    };
    let t = first.text.as_str();
    let target = match route {
        "apk" if is_package(t) && mark.is_none_or(|m| m == "box") => Target::Apk { package: t.to_string(), sandbox: mark.is_some() },
        "deb" if is_package(t) => Target::Deb { package: t.to_string(), repo: mark.map(str::to_string) },
        "mise" if t.split_once('@').map_or(is_tool(t), |(tool, v)| is_tool(tool) && is_package(v)) => Target::Mise(t.to_string()),
        "alias" if is_name(t) && t != name => Target::Alias(t.to_string()),
        _ => return Err(format!("its target is not one of the route `{route}`")),
    };
    Ok(Entry { name, target, description })
}

impl Entry {
    /// The line of this entry, as it is written to `learned.cmd`.
    fn line(&self) -> String {
        let mut s = match &self.target {
            Target::Apk { package, sandbox } => format!("{} apk {package}{}", self.name, if *sandbox { " @box" } else { "" }),
            Target::Deb { package, repo } => format!("{} deb {package}{}", self.name, repo.as_ref().map(|r| format!(" @{r}")).unwrap_or_default()),
            Target::Mise(tool) => format!("{} mise {tool}", self.name),
            Target::MiseItself => format!("{} mise", self.name),
            Target::Alias(command) => format!("{} alias {command}", self.name),
            Target::Note(text) => format!("{} note {}", self.name, quoted(text)),
        };
        if let Some(d) = &self.description {
            s += &format!(" {}", quoted(d));
        }
        s
    }

    fn route(&self) -> &'static str {
        match self.target {
            Target::Apk { .. } => "apk",
            Target::Deb { .. } => "deb",
            Target::Mise(_) | Target::MiseItself => "mise",
            Target::Alias(_) => "alias",
            Target::Note(_) => "note",
        }
    }

    /// The word after the route; none where the route itself is what is meant.
    fn target_word(&self) -> Option<&str> {
        match &self.target {
            Target::Apk { package, .. } | Target::Deb { package, .. } => Some(package),
            Target::Mise(t) | Target::Alias(t) | Target::Note(t) => Some(t),
            Target::MiseItself => None,
        }
    }

    /// What the person can type to get what the entry names: the one place where a command
    /// for the person is made. Every line, question and JSON field that names one takes it
    /// from here. None for the routes that install nothing (alias, note). `ao` is the table
    /// of `ao`: it is read, and nothing in it is run.
    fn hint(&self, ao: &Table) -> Option<Hint> {
        Some(match &self.target {
            // T05.7: a word `ao` refuses as a package name unless the route for packages is
            // named (`ao add mise`), by its own test for it.
            Target::Apk { package, sandbox: false } if mise::word(&["--".to_string(), package.clone()], false) == mise::Word::NotAPackage => Hint::Package {
                add: format!("ao --core {package}"),
                try_it: format!("ao try --core {package}"),
                words: vec!["--core".to_string(), "--".to_string(), package.clone()],
            },
            Target::Apk { package, sandbox: false } => Hint::Package {
                // `ao <package>` is short for `ao add <package>` only for a word that `ao`
                // does not read as something else.
                add: if reserved(ao, package) { format!("ao add -- {package}") } else { format!("ao {package}") },
                try_it: format!("ao try {package}"),
                words: vec!["--".to_string(), package.clone()],
            },
            // D05.6: `@box` is the sandbox route (D05.2). `ao` has none today: `ao --app` is
            // the apps sysroot on /data that the sandbox replaces, and a line that installs
            // into the core is not what the entry says.
            Target::Apk { package, sandbox: true } => {
                Hint::No(format!("the package {package} belongs in the sandbox, and ao has no sandbox route yet ({})", task_of(ao, "--app")))
            }
            // Its archive has to be known to the box first (D05.7), and nothing adds one yet. The task
            // is written out: a look at the table of `rang` links all of `rang` into `ao`.
            Target::Deb { package, repo: Some(repo) } => {
                Hint::No(format!("the package {package} is in the repository {repo}, which `rang repo` will add, and that is not built yet (T05.8)"))
            }
            Target::Deb { package, repo: None } => route_line(ao, "--deb", &[package]),
            Target::Mise(tool) => route_line(ao, "mise", &[tool]),
            Target::MiseItself => route_line(ao, "mise", &[]),
            Target::Alias(_) | Target::Note(_) => return None,
        })
    }
}

/// What to type for an entry, or why there is nothing to type.
#[derive(Debug, PartialEq, Eq)]
enum Hint {
    /// A package of the system: the line that installs it, and the one that tries it; and
    /// what follows `add` or `try` where the lookup itself runs `ao` for one of the two.
    Package { add: String, try_it: String, words: Vec<String> },
    /// Another route: the words of its line that follow `ao`. The lookup does not run it.
    Line(Vec<String>),
    /// Nothing installs it today, and why.
    No(String),
}

impl Hint {
    /// The line to type, where there is one.
    fn line(&self) -> Option<String> {
        match self {
            Hint::Package { add, .. } => Some(add.clone()),
            Hint::Line(words) => Some(format!("ao {}", words.join(" "))),
            Hint::No(_) => None,
        }
    }

    /// The command that installs it, as an argv: the program by its path, then one word an
    /// element. It does what `line` does; it is what this lookup runs on `a`, and what
    /// `--json` gives another program to run (D08.10: the launcher), which then has no
    /// text to split.
    fn install_argv(&self) -> Option<Vec<String>> {
        match self {
            Hint::Package { words, .. } => Some(argv_of("add", words)),
            Hint::Line(words) => words.split_first().map(|(route, rest)| argv_of(route, rest)),
            Hint::No(_) => None,
        }
    }

    /// The same for `t`: only a package of the system can be tried.
    fn try_argv(&self) -> Option<Vec<String>> {
        match self {
            Hint::Package { words, .. } => Some(argv_of("try", words)),
            Hint::Line(_) | Hint::No(_) => None,
        }
    }

    /// The hint as the end of a one-line answer: `try: <line>`, or why there is no line.
    fn short(&self) -> String {
        match self {
            Hint::No(why) => why.clone(),
            _ => format!("try: {}", self.line().unwrap_or_default()),
        }
    }
}

fn argv_of(verb: &str, rest: &[String]) -> Vec<String> {
    [AO, verb].into_iter().map(str::to_string).chain(rest.iter().cloned()).collect()
}

/// Whether `ao` reads `word`, in the first place, as something other than a package to
/// add: a verb or route of its table (`which`, `mise`, `add`, ...) or a flag.
fn reserved(ao: &Table, word: &str) -> bool {
    word.starts_with('-') || ao.verbs.iter().any(|v| v.name == word)
}

/// The task that owns the verb `verb` of `ao`, from its row.
fn task_of(ao: &Table, verb: &str) -> &'static str {
    ao.verbs.iter().find(|v| v.name == verb).map(|v| v.task).unwrap_or("no task")
}

/// The line of a route of `ao` (its verb and the words after it), if that route is built: a verb that is still a stub
/// installs nothing, and a line that only prints a notice is not a way to get the command.
/// Which it is, its row says (`Verb::run`, what the dispatcher goes by too): the route is
/// never started to find out, since a lookup starts nothing.
fn route_line(ao: &Table, verb: &str, rest: &[&str]) -> Hint {
    if ao.verbs.iter().any(|v| v.name == verb && v.run.is_some()) {
        Hint::Line(std::iter::once(verb).chain(rest.iter().copied()).map(str::to_string).collect())
    } else {
        Hint::No(format!("the route `ao {verb}` installs it, and that route is not built yet ({})", task_of(ao, verb)))
    }
}

/// The entry of `name` in one line of a file, if the line is one for it.
fn entry_in(line: &str, name: &str) -> Option<Entry> {
    let rest = line.trim_start().strip_prefix(name)?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    lex_line(line).ok().and_then(|ws| entry(&ws).ok()).filter(|e| e.name == name)
}

/// Text that is not this program's own - of a file, of an agent, of the command line -
/// made safe to print: a control character is written as `^` and its letter (`^[` for
/// escape), any other character that moves the cursor or the direction of the text as
/// `?`. Nothing a terminal acts on is left.
fn clean(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '\u{0}'..='\u{1f}' => {
                o.push('^');
                o.push(char::from(c as u8 + 64));
            }
            '\u{7f}' => o += "^?",
            c if c.is_control() => o.push('?'),
            '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => o.push('?'),
            c => o.push(c),
        }
    }
    o
}

fn shown(path: &Path) -> String {
    clean(&path.to_string_lossy())
}

/// The text of a file of the database; none if it is not there, too large or unreadable.
fn text_of(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_FILE {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Where everything is.
struct Places {
    /// `/usr/share/<product id>/commands`: the generated database, part of the image.
    shipped: PathBuf,
    /// `/etc/<product id>/commands`: the system's own entries.
    system: PathBuf,
    /// `~/.local/share/<product id>/commands`: the person's, and `learned.cmd`.
    user: Option<PathBuf>,
    /// `~/.cache/<product id>/cnf.tsv`.
    cache: Option<PathBuf>,
    path: Vec<PathBuf>,
    /// Where a command may be installed without being on the `PATH`.
    elsewhere: Vec<PathBuf>,
    /// The table of `ao`: which of its routes are built.
    ao: &'static Table,
}

impl Places {
    fn live() -> Places {
        let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute());
        let path = std::env::var_os("PATH").map(|p| path_dirs(&p)).unwrap_or_default();
        let elsewhere = home.iter().flat_map(|h| [h.join(".local/share/mise/shims"), h.join(".local/bin")]).filter(|d| !path.contains(d)).collect();
        Places {
            shipped: PathBuf::from(format!("/usr/share/{PRODUCT_ID}/commands")),
            system: PathBuf::from(format!("/etc/{PRODUCT_ID}/commands")),
            user: home.as_ref().map(|h| h.join(".local/share").join(PRODUCT_ID).join("commands")),
            cache: home.as_ref().map(|h| h.join(".cache").join(PRODUCT_ID).join("cnf.tsv")),
            path,
            elsewhere,
            ao: &crate::AO,
        }
    }

    fn learned(&self) -> Option<PathBuf> {
        self.user.as_ref().map(|u| u.join("learned.cmd"))
    }

    /// The files of the database, the one that wins first: `learned.cmd`, then the other
    /// files of the person, the system's, the shipped ones; in a directory a later name
    /// wins over an earlier one (D05.6).
    fn files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let learned = self.learned();
        files.extend(learned.clone());
        for dir in self.user.iter().chain([&self.system, &self.shipped]) {
            let Ok(entries) = std::fs::read_dir(dir) else { continue };
            let mut of_dir: Vec<PathBuf> =
                entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "cmd") && Some(p) != learned.as_ref()).collect();
            of_dir.sort();
            files.extend(of_dir.into_iter().rev());
        }
        files
    }

    /// The command in the first of `dirs` that has it.
    fn runs_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
        dirs.iter().find_map(|d| command_in(d, name))
    }

    fn on_path(&self, name: &str) -> Option<PathBuf> {
        Places::runs_in(&self.path, name)
    }
}

/// The directories of a `PATH`, as the shell reads it: an empty element is the current
/// directory, a relative element is relative to the current directory, and none is left
/// out. (With no `PATH` at all there are none: the shell's built-in default is its own.)
pub(crate) fn path_dirs(path: &std::ffi::OsStr) -> Vec<PathBuf> {
    std::env::split_paths(path).map(|d| if d.as_os_str().is_empty() { PathBuf::from(".") } else { d }).collect()
}

/// The one test for "`name` is a command in the directory `dir`", used by everything that
/// walks the `PATH`: a regular file, or a link to one, with an execute bit. A directory, a
/// file nobody may execute and a link that leads nowhere are not commands. The path of the
/// command if it is one.
pub(crate) fn command_in(dir: &Path, name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(name);
    // metadata follows links: a dangling one is an error here.
    std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).then_some(p)
}

/// A database read once: the text of its files, the one that wins first.
struct Database {
    texts: Vec<String>,
    /// `alpine.idx` of the shipped directory, when it is there.
    index: Option<String>,
}

impl Database {
    fn read(places: &Places) -> Database {
        Database { texts: places.files().iter().filter_map(|f| text_of(f)).collect(), index: text_of(&places.shipped.join("alpine.idx")) }
    }

    /// Step 2: the entry of `name`, of the layer that wins.
    fn entry(&self, name: &str) -> Option<Entry> {
        self.texts.iter().find_map(|t| t.lines().find_map(|l| entry_in(l, name)))
    }

    /// Step 3: the package `alpine.idx` names for the command.
    fn indexed(&self, name: &str) -> Option<Entry> {
        let package = self.index.as_ref()?.lines().find_map(|l| l.split_once('\t').filter(|(c, p)| *c == name && is_package(p)).map(|(_, p)| p))?;
        Some(Entry { name: name.to_string(), target: Target::Apk { package: package.to_string(), sandbox: false }, description: None })
    }

    fn known(&self, name: &str) -> Option<Entry> {
        self.entry(name).or_else(|| self.indexed(name))
    }

    /// Every command the files define.
    fn names(&self) -> impl Iterator<Item = &str> {
        self.texts.iter().flat_map(|t| t.lines()).filter_map(|l| l.split_whitespace().next()).filter(|w| is_name(w))
    }

    /// Whether `package` is one the database installs: the target of an `apk` line, or a
    /// package of `alpine.idx`.
    fn has_package(&self, package: &str) -> bool {
        let of_line = |l: &str| {
            let mut w = l.split_whitespace();
            is_name(w.next().unwrap_or("")) && w.next() == Some("apk") && w.next() == Some(package)
        };
        self.texts.iter().flat_map(|t| t.lines()).any(of_line) || self.index.as_ref().is_some_and(|i| i.lines().any(|l| l.split_once('\t').is_some_and(|(_, p)| p == package)))
    }
}

/// How many letters apart two names are, a swap of two neighbours counting as one
/// (the restricted Damerau-Levenshtein distance); none if more than `max`.
fn distance(a: &[u8], b: &[u8], max: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max {
        return None;
    }
    let (mut before, mut prev, mut row) = (vec![0; b.len() + 1], (0..=b.len()).collect::<Vec<usize>>(), vec![0; b.len() + 1]);
    for i in 1..=a.len() {
        row[0] = i;
        for j in 1..=b.len() {
            let same = a[i - 1] == b[j - 1];
            let mut d = (prev[j] + 1).min(row[j - 1] + 1).min(prev[j - 1] + usize::from(!same));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(before[j - 2] + 1);
            }
            row[j] = d;
        }
        std::mem::swap(&mut before, &mut prev);
        std::mem::swap(&mut prev, &mut row);
    }
    Some(prev[b.len()]).filter(|d| *d <= max)
}

/// How many letters of a name may be wrong: none of a name of one or two, one of three
/// or four, two of a longer one (D05.6 says two; two wrong letters of four name half of
/// all commands).
fn slack(name: &str) -> usize {
    match name.len() {
        0..=2 => 0,
        3..=4 => 1,
        _ => 2,
    }
}

/// Step 4: the names closest to `name`, of the `PATH` and of the database: the closest
/// first, an installed one before one that is not, then by name. Only the names as close
/// as the closest are kept.
fn similar(places: &Places, db: &Database, name: &str) -> Vec<String> {
    let max = slack(name);
    if max == 0 {
        return Vec::new();
    }
    let mut found: Vec<(usize, bool, String)> = Vec::new();
    let mut take = |candidate: &str, installed: bool| {
        if candidate == name || !is_name(candidate) {
            return;
        }
        if let Some(d) = distance(name.as_bytes(), candidate.as_bytes(), max) {
            match found.iter_mut().find(|f| f.2 == candidate) {
                Some(f) => f.1 &= !installed,
                None => found.push((d, !installed, candidate.to_string())),
            }
        }
    };
    for dir in &places.path {
        for e in std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()) {
            // A name of the PATH counts only if it is a command there, by the test the
            // exact lookup uses; the test is made for the close names alone.
            if let Some(n) = e.file_name().to_str().filter(|n| distance(name.as_bytes(), n.as_bytes(), max).is_some()) {
                if command_in(dir, n).is_some() {
                    take(n, true);
                }
            }
        }
    }
    for n in db.names() {
        take(n, false);
    }
    found.sort();
    let best = found.first().map(|f| f.0);
    found.into_iter().filter(|f| Some(f.0) == best).map(|f| f.2).take(SIMILAR_MAX).collect()
}

/// What steps 1 to 4 find.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    Installed(PathBuf),
    /// Installed, in a place that is not on the `PATH` here.
    Elsewhere(PathBuf),
    Known(Entry),
    Similar(Vec<String>),
    Nothing,
}

fn find(places: &Places, db: &Database, name: &str) -> Found {
    if let Some(p) = places.on_path(name) {
        return Found::Installed(p);
    }
    if let Some(p) = Places::runs_in(&places.elsewhere, name) {
        return Found::Elsewhere(p);
    }
    if let Some(e) = db.known(name) {
        return Found::Known(e);
    }
    match similar(places, db, name) {
        s if s.is_empty() => Found::Nothing,
        s => Found::Similar(s),
    }
}

/// Step 5: what the cache says of `name`: the date an agent was asked, and the line that
/// was accepted then or `none`.
fn cached(places: &Places, name: &str) -> Option<(String, String)> {
    let text = text_of(places.cache.as_ref()?)?;
    text.lines().rev().find_map(|l| {
        let mut f = l.splitn(3, '\t');
        (f.next() == Some(name)).then(|| (f.next().unwrap_or("").to_string(), f.next().unwrap_or("").to_string()))
    })
}

/// Records in the cache what became of the question about `name`. A cache that cannot be
/// written is no failure: the agent is asked again next time.
fn remember(places: &Places, name: &str, today: &str, value: &str) {
    let Some(path) = &places.cache else { return };
    let mut text: String = text_of(path).unwrap_or_default().lines().filter(|l| l.split('\t').next() != Some(name)).map(|l| format!("{l}\n")).collect();
    text += &format!("{name}\t{today}\t{value}\n");
    let tmp = path.with_extension(format!("tsv.{}.tmp", std::process::id()));
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&tmp, text)).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The date of `secs` after the epoch, as `YYYY-MM-DD` (UTC).
pub(crate) fn date(secs: u64) -> String {
    // Days to a civil date, the era being 400 years (146097 days) from 0000-03-01.
    let z = secs / 86400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + u64::from(m <= 2))
}

/// What the agent is asked: the name that was typed and the form of the answer, nothing
/// of the person's (no directory, no history, no arguments; D06.9).
fn prompt(name: &str) -> String {
    format!(
        "The command `{name}` was typed on a Linux system whose packages are Alpine packages, installed with apk. It is not installed.\n\
         Answer with one line and nothing else, in one of these forms:\n\
         {name} apk PACKAGE \"what the command does, in a few words\"\n\
         {name} alias COMMAND\n\
         {name} note \"what to use instead, in one sentence\"\n\
         PACKAGE is the Alpine package that has the command; COMMAND is the name the same program has there.\n\
         If you do not know the command, answer with the one word: none"
    )
}

/// An agent's answer as the entry it gives for `name`, or why it is not used. `Ok(None)`:
/// the agent says it does not know.
fn answer_entry(places: &Places, db: &Database, name: &str, answer: &[u8]) -> Result<Option<Entry>, String> {
    let text = String::from_utf8_lossy(answer);
    let text = text.trim();
    if text.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    if text.is_empty() {
        return Err("it is empty".to_string());
    }
    if text.chars().any(char::is_control) {
        return Err("it is not one line of plain text".to_string());
    }
    let e = lex_line(text).and_then(|ws| entry(&ws)).map_err(|why| format!("it is not a line of the commands format: {why}"))?;
    if e.name != name {
        return Err(format!("it is a line for another command, {}", clean(&e.name)));
    }
    match &e.target {
        Target::Apk { package, sandbox: false } if db.has_package(package) => Ok(Some(e)),
        Target::Apk { package, sandbox: false } => {
            let hint = e.hint(places.ao);
            let line = hint.as_ref().and_then(Hint::line).unwrap_or_default();
            Err(format!("the commands database knows no package {package}, and what an agent says is not installed unchecked (if the package exists: {line})"))
        }
        Target::Alias(command) if places.on_path(command).is_some() || db.known(command).is_some() => Ok(Some(e)),
        Target::Alias(command) => Err(format!("{command} is neither installed nor in the commands database")),
        Target::Note(_) => Ok(Some(e)),
        _ => Err(format!("an answer of the route `{}` cannot be checked here (the routes taken from an agent: apk, alias, note)", e.route())),
    }
}

/// Appends the entry to `learned.cmd` as one line; the path it was written to.
fn learn(places: &Places, e: &Entry) -> Result<PathBuf, String> {
    let path = places.learned().ok_or("there is no home directory (HOME) to keep it in")?;
    let failed = |err: std::io::Error| format!("{} cannot be written: {err}", shown(&path));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    // A file that does not end with a newline gets one first: the entry is a line of its own.
    let open = match std::fs::read(&path) {
        Ok(text) if !text.is_empty() && !text.ends_with(b"\n") => "\n",
        _ => "",
    };
    let mut file = std::fs::OpenOptions::new().append(true).create(true).open(&path).map_err(failed)?;
    file.write_all(format!("{open}{}\n", e.line()).as_bytes()).map_err(failed)?;
    Ok(path)
}

/// What is outside this program: the person, the agent, `ao`, the clock.
struct World<'a> {
    err: &'a mut dyn Write,
    /// What the person types, where there is a terminal to ask on.
    answers: Option<&'a mut dyn BufRead>,
    /// Whom to turn to for a name nothing here knows.
    agent: Asked,
    /// One prompt to the agent `id`: its answer, or why there is none.
    ask: &'a mut dyn FnMut(&str, &str) -> Result<Vec<u8>, String>,
    /// Runs `ao` with these words; its exit status.
    ao: &'a mut dyn FnMut(&[&str]) -> u8,
    today: String,
}

impl World<'_> {
    fn say(&mut self, line: &str) {
        let _ = writeln!(self.err, "{line}");
    }

    /// Asks, and returns the answer in lower case without its blanks; nothing where
    /// nobody can be asked.
    fn question(&mut self, text: &str) -> String {
        let Some(answers) = self.answers.as_mut() else { return String::new() };
        let _ = write!(self.err, "{text} ");
        let _ = self.err.flush();
        let mut line = String::new();
        let _ = answers.read_line(&mut line);
        line.trim().to_ascii_lowercase()
    }
}

/// The description of an entry, as the end of a sentence.
fn described(e: &Entry) -> String {
    e.description.as_ref().map(|d| format!(": {}", clean(d))).unwrap_or_default()
}

/// Says what is known about a command that is not installed, and where a person is at
/// the terminal and a package would bring it, asks whether to install it. `name` is what
/// was typed, `e` the entry that answers it. Every command it names is the entry's hint.
fn offer(w: &mut World, name: &str, e: &Entry, db: &Database, places: &Places) -> u8 {
    let asking = w.answers.is_some();
    match &e.target {
        Target::Note(text) => {
            w.say(&if asking { format!("{name}: command not found. {}", clean(text)) } else { format!("{name}: command not found ({})", clean(text)) });
            0
        }
        Target::Alias(command) => {
            match behind(command, db, places) {
                Some((b, _)) if asking => {
                    w.say(&format!("{name}: command not found. The same program is called {command} here, and {command} is not installed."));
                    install(w, command, &b, places.ao)
                }
                Some((_, h)) => {
                    w.say(&format!("{name}: command not found (it is called {command} here; {})", h.short()));
                    0
                }
                None if asking => {
                    w.say(&format!("{name}: command not found. The same program is called {command} here."));
                    0
                }
                None => {
                    w.say(&format!("{name}: command not found (it is called {command} here)"));
                    0
                }
            }
        }
        _ if asking => {
            w.say(&format!("{name}: command not found."));
            install(w, name, e, places.ao)
        }
        _ => {
            w.say(&format!("{name}: command not found ({})", e.hint(places.ao).map(|h| h.short()).unwrap_or_default()));
            0
        }
    }
}

/// For an entry that is another name of `command`: the entry of `command` and its hint,
/// if `command` is not installed and has a route that installs.
fn behind(command: &str, db: &Database, places: &Places) -> Option<(Entry, Hint)> {
    if places.on_path(command).is_some() {
        return None;
    }
    db.known(command).and_then(|b| b.hint(places.ao).map(|h| (b, h)))
}

/// What brings `command`, in words: its package or its route, with the description.
fn brought_by(e: &Entry) -> String {
    match &e.target {
        Target::Apk { package, .. } => format!("is in the package {package}{}", described(e)),
        _ => format!("is installed by the route {}{}", e.route(), described(e)),
    }
}

/// On a terminal: what brings `command`, then the entry's hint: the install line, and for
/// a package of the system the question; or why there is no line. `ao` is run only on the
/// person's `a` or `t`, and asks its own question after its plan.
fn install(w: &mut World, command: &str, e: &Entry, ao: &Table) -> u8 {
    w.say(&format!("{command} {}", brought_by(e)));
    let hint = e.hint(ao);
    // What follows `ao` in the argv of a choice.
    let words = |argv: Option<Vec<String>>| argv.unwrap_or_default().split_off(1);
    match &hint {
        Some(h @ Hint::Package { add, try_it, .. }) => {
            w.say(&format!("Install with: {add}"));
            match w.question(&format!("[a] {add}   [t] {try_it} (gone when the session ends)   [N] nothing:")).as_str() {
                "a" => (w.ao)(&words(h.install_argv()).iter().map(String::as_str).collect::<Vec<_>>()),
                "t" => (w.ao)(&words(h.try_argv()).iter().map(String::as_str).collect::<Vec<_>>()),
                _ => 0,
            }
        }
        Some(h @ Hint::Line(_)) => {
            w.say(&format!("Install with: {}", h.line().unwrap_or_default()));
            0
        }
        Some(Hint::No(why)) => {
            w.say(&format!("There is no install line: {why}."));
            0
        }
        None => 0,
    }
}

/// Steps 6 and 7: a name nothing here knows. One line where nobody is asked.
fn unknown(w: &mut World, name: &str, db: &Database, places: &Places) -> u8 {
    if let Some((when, _)) = cached(places, name) {
        w.say(&format!("{name}: command not found (not in the commands database; an agent was asked on {} and knew nothing)", clean(&when)));
        return 1;
    }
    if w.answers.is_none() {
        w.say(&format!("{name}: command not found"));
        return 1;
    }
    let id = match &w.agent {
        Asked::Local(id) => id.clone(),
        Asked::ByThePerson(id) => {
            w.say(&format!("{name}: command not found (not in the commands database; {id} is asked only by you: rang agent ask)"));
            return 1;
        }
        Asked::Nobody => {
            w.say(&format!("{name}: command not found (not in the commands database; no agent that could be asked is installed: rang agent list)"));
            return 1;
        }
    };
    w.say(&format!("{name}: command not found, and not in the commands database. Asking {id} ..."));
    let answer = match (w.ask)(&id, &prompt(name)) {
        Ok(a) => a,
        Err(why) => {
            w.say(&format!("{id} gave no answer: {}", clean(&why)));
            return 1;
        }
    };
    let text = String::from_utf8_lossy(&answer);
    let mut said: String = clean(text.trim()).chars().take(SHOWN_MAX).collect();
    if text.trim().chars().count() > SHOWN_MAX {
        said += " ...";
    }
    w.say(&format!("{id} answered: {said}"));
    let e = match answer_entry(places, db, name, &answer) {
        Ok(Some(e)) => e,
        Ok(None) => {
            remember(places, name, &w.today, "none");
            w.say(&format!("{id} does not know {name}; nothing was learned."));
            return 1;
        }
        Err(why) => {
            remember(places, name, &w.today, "none");
            w.say(&format!("That answer is not used: {why}. Nothing was learned, nothing was run."));
            return 1;
        }
    };
    let learned = places.learned().map(|p| shown(&p)).unwrap_or_else(|| "learned.cmd".to_string());
    if w.question(&format!("Is that right? If so it is kept as a line of {learned} [y/N]")) != "y" {
        w.say("Not kept; nothing was changed.");
        return 1;
    }
    match learn(places, &e) {
        Ok(path) => {
            remember(places, name, &w.today, &e.line());
            w.say(&format!("Kept: {} has the line now.", shown(&path)));
        }
        Err(why) => {
            w.say(&format!("Not kept: {why}"));
            return 1;
        }
    }
    offer(w, name, &e, db, places)
}

/// The lookup for `name`, said in words. Exit status: 0 the command is installed or
/// something is known about it, 1 nothing is, or the status of `ao` where the person had
/// it run.
fn lookup(w: &mut World, places: &Places, name: &str) -> u8 {
    if !is_name(name) {
        w.say(&format!("{}: command not found", clean(&name.chars().take(64).collect::<String>())));
        return 1;
    }
    let db = Database::read(places);
    match find(places, &db, name) {
        Found::Installed(p) => {
            w.say(&format!("{name}: installed, {}", shown(&p)));
            0
        }
        Found::Elsewhere(p) => {
            w.say(&format!("{name}: installed, not on the PATH here: {}", shown(&p)));
            0
        }
        Found::Known(e) => offer(w, name, &e, &db, places),
        Found::Similar(names) => {
            let (last, first) = names.split_last().expect("at least one similar name");
            let meant = if first.is_empty() { last.clone() } else { format!("{} or {last}", first.join(", ")) };
            // What to do about a name that is not installed: its entry and the entry's hint.
            // Where nobody is asked, the hint of the first is in the same line.
            let of = |n: &str| if places.on_path(n).is_some() { None } else { db.known(n).and_then(|e| e.hint(places.ao).map(|h| (e, h))) };
            if w.answers.is_none() {
                let hint = of(&names[0]).map(|(_, h)| format!(" {}", h.short())).unwrap_or_default();
                w.say(&format!("{name}: command not found (did you mean {meant}?{hint})"));
                return 0;
            }
            w.say(&format!("{name}: command not found. Did you mean {meant}?"));
            for n in &names {
                if let Some((e, h)) = of(n) {
                    let what = brought_by(&e);
                    w.say(&match h.line() {
                        Some(line) => format!("{n} is not installed: it {what}. Install with: {line}"),
                        None => format!("{n} is not installed: it {what}. There is no install line: {}.", h.short()),
                    });
                }
            }
            0
        }
        Found::Nothing => unknown(w, name, &db, places),
    }
}

/// The lookup as one JSON object: steps 1 to 5, nothing asked of anybody.
fn lookup_json(places: &Places, name: &str, out: &mut dyn Write) -> u8 {
    let head = format!("{{\"command\":{}", json_string(&clean(name)));
    let db = Database::read(places);
    let found = if is_name(name) { find(places, &db, name) } else { Found::Nothing };
    let (rest, code) = match found {
        Found::Installed(p) => (format!(",\"status\":\"installed\",\"path\":{}", json_string(&shown(&p))), 0),
        Found::Elsewhere(p) => (format!(",\"status\":\"elsewhere\",\"path\":{}", json_string(&shown(&p))), 0),
        Found::Known(e) => {
            let mut s = format!(",\"status\":\"known\",\"route\":\"{}\"", e.route());
            if let Some(target) = e.target_word() {
                s += &format!(",\"target\":{}", json_string(&clean(target)));
            }
            // The entry's hint, or for another name the hint of the entry behind it: the
            // line, or why there is none. The same as the lookup says in words.
            let hint = match &e.target {
                Target::Alias(command) => behind(command, &db, places).map(|(_, h)| h),
                _ => e.hint(places.ao),
            };
            match hint {
                Some(Hint::No(why)) => s += &format!(",\"no_install\":{}", json_string(&why)),
                Some(h) => {
                    s += &format!(",\"install\":{}", json_string(&h.line().unwrap_or_default()));
                    let list = |argv: Vec<String>| argv.iter().map(|w| json_string(w)).collect::<Vec<_>>().join(",");
                    for (field, argv) in [("install_argv", h.install_argv()), ("try_argv", h.try_argv())] {
                        if let Some(argv) = argv {
                            s += &format!(",\"{field}\":[{}]", list(argv));
                        }
                    }
                }
                None => {}
            }
            if let Some(d) = &e.description {
                s += &format!(",\"description\":{}", json_string(&clean(d)));
            }
            (s, 0)
        }
        Found::Similar(names) => (format!(",\"status\":\"similar\",\"similar\":[{}]", names.iter().map(|n| json_string(n)).collect::<Vec<_>>().join(",")), 0),
        Found::Nothing => (",\"status\":\"unknown\"".to_string(), 1),
    };
    let _ = writeln!(out, "{head}{rest}}}");
    code
}

/// `ao which ...` and `rang cnf ...`; `called` is the one of the two that was typed.
/// Exit codes: D03.14 (2: usage).
pub fn run(called: &str, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (mut json, mut names, mut flags) = (false, Vec::new(), true);
    for a in args {
        match a.as_str() {
            "--help" if flags => {
                let _ = write!(out, "{USAGE}");
                return 0;
            }
            "--json" if flags => json = true,
            "--" if flags => flags = false,
            _ if flags && a.starts_with('-') => {
                let _ = write!(err, "{called}: unknown flag: {}\n{USAGE}", clean(&a.chars().take(64).collect::<String>()));
                return 2;
            }
            _ => names.push(a),
        }
    }
    let [name] = names[..] else {
        let _ = write!(err, "{called}: {}\n{USAGE}", if names.is_empty() { "which command?" } else { "one command at a time" });
        return 2;
    };
    let places = Places::live();
    if json {
        return lookup_json(&places, name, out);
    }
    let stdin = std::io::stdin();
    let mut typed = stdin.lock();
    // A person is asked only where all three are the terminal: the output of the command
    // that was typed may go into a pipe or a variable, and a question there is one nobody sees.
    let terminal = stdin.is_terminal() && std::io::stdout().is_terminal() && std::io::stderr().is_terminal();
    let mut world = World {
        err,
        answers: if terminal { Some(&mut typed) } else { None },
        // Nobody is asked where no person can say yes to the answer.
        agent: if terminal { agent::for_a_miss() } else { Asked::Nobody },
        ask: &mut |id, prompt| agent::answer(id, prompt),
        ao: &mut |words| match Command::new(AO).args(words).status() {
            Ok(s) => s.code().and_then(|c| u8::try_from(c).ok()).unwrap_or(1),
            Err(e) => {
                eprintln!("{called}: cannot run {AO}: {e}; nothing was changed");
                1
            }
        },
        today: date(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)),
    };
    lookup(&mut world, &places, name)
}

/// The section of ao(1).
pub fn man() -> String {
    let mut s = String::from(".SH WHICH\n");
    s += "\\fBao which\\fR \\fIcommand\\fR says what a command that was not found is and how to get it. The shell runs it for every command it does not find (/etc/profile.d/cnf.sh defines the function the shell calls then, \\fBcommand_not_found_handle\\fR); \\fBrang cnf\\fR is the same under its earlier name. It looks, in this order and without the network: whether the command is installed after all, on the PATH (read as the shell reads it: an empty element is the current directory, a relative one is relative to it) or in a place that is not on the PATH here (the shims of mise, ~/.local/bin), a command being a file with an execute bit, or a link to one; for its name in the commands database, the last of these first: /usr/share/\\fIproduct id\\fR/commands (shipped), /etc/\\fIproduct id\\fR/commands (the system's own), ~/.local/share/\\fIproduct id\\fR/commands (the person's own, and in it learned.cmd, which wins over all); for its name in alpine.idx of the shipped directory, where that file is there; for a name of the database or a command of the PATH that differs from it by one letter (a name of three or four letters) or two (a longer one), a swap of two neighbours counting as one. The files of the database are text, one command per line: a name, a route (apk, deb, mise, alias, note), a target and a description in quotes; \\(lqvw cmd check\\(rq checks them.\n";
    s += ".PP\n";
    s += "What it finds it says on stderr. Where standard input, output and error are not all a terminal that is one line, \\(lqhtop: command not found (try: ao htop)\\(rq. On a terminal it prints the package, the description and the line \\(lqInstall with: ao htop\\(rq, and for a package of the system asks: a runs \\(lqao add\\(rq, t runs \\(lqao try\\(rq, anything else nothing. \\fBao\\fR then shows its plan and asks its own question: nothing is installed by the lookup itself. The install line is one that does what it says: \\(lqao \\fIpackage\\fR\\(rq, or \\(lqao add \\-\\- \\fIpackage\\fR\\(rq for a package whose name \\fBao\\fR reads as a verb or a flag (which, add); for the package named mise, which \\fBao\\fR installs only where the route for packages is named, it is \\(lqao \\-\\-core mise\\(rq. Where nothing installs the command today there is no install line and no question, and the reason is said instead: an entry of the sandbox (@box), which \\fBao\\fR has no route for yet, and a route that is still a stub (\\-\\-deb). A command that comes with a language toolchain has the line of its route, \\(lqao mise \\fItool\\fR\\(rq, and the command mise the line of the route itself, \\(lqao mise\\(rq; the lookup prints it and starts neither the route nor mise. For another name of an installed program it says the name it has here; for a similar name it asks \\(lqDid you mean\\(rq and runs nothing.\n";
    s += ".PP\n";
    s += "A name that nothing above knows is one line on stderr, and exit status 1. Only on such a terminal, and only if the active agent (\\fBrang\\fR(1), AGENT) answers one prompt on this machine at no cost (\\(lqneeds none\\(rq, \\(lqcaps oneshot\\(rq without \\(lqcost\\(rq, no model to name), that agent is asked first, with a prompt that holds the name and nothing else of the person's. An agent that needs the network or costs something is never asked from here. The answer is shown with its control characters made harmless. It is used only if it is one line of the format above for the name that was typed, of the route apk (a package the database knows), alias (a command that is installed or in the database) or note, and the person answers y: then the line is appended to learned.cmd, written out again from what was read, and the lookup goes on as for any known command. Otherwise nothing is kept and nothing is run. A name the agent did not know is recorded in ~/.cache/\\fIproduct id\\fR/cnf.tsv with the date, and the agent is not asked about it again until that line is removed.\n";
    s += ".PP\n";
    s += "\\-\\-json prints one object on stdout instead, asks nothing and asks no agent: command, status (installed, elsewhere, known, similar, unknown), and with them path, or route, target (none for the command mise), description and either install (the same line), install_argv (the command that does it, as a list of words, the path of \\fBao\\fR first: what a program runs without a shell) and, for a package of the system, try_argv (the same for \\(lqao try\\(rq), or no_install (why there is none), or similar. Exit status: 0 the command is installed or something is known about it, 1 nothing is, 2 usage error; where the person had \\fBao\\fR run, the exit status of \\fBao\\fR.\n";
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    /// The words of a line.
    fn entry_of(line: &str) -> Result<Entry, String> {
        lex_line(line).and_then(|ws| entry(&ws))
    }

    fn apk(name: &str, package: &str, description: Option<&str>) -> Entry {
        Entry { name: name.into(), target: Target::Apk { package: package.into(), sandbox: false }, description: description.map(str::to_string) }
    }

    /// A directory of this test, removed when the value is dropped.
    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let d = std::env::temp_dir().join(format!("cnf-test-{}-{tag}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn file(&self, rel: &str, text: &str) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p
        }
        fn program(&self, rel: &str) {
            use std::os::unix::fs::PermissionsExt;
            let p = self.file(rel, "#!/bin/sh\n");
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The database of the repository as the shipped one, the rest in `d`: nothing on the
    /// PATH but what a test puts into `bin`.
    fn places(d: &Dir) -> Places {
        Places {
            shipped: Path::new(env!("CARGO_MANIFEST_DIR")).join("../commands/generated"),
            system: d.0.join("etc"),
            user: Some(d.0.join("home/commands")),
            cache: Some(d.0.join("home/cache/cnf.tsv")),
            path: vec![d.0.join("bin")],
            elsewhere: vec![d.0.join("shims")],
            ao: &crate::AO,
        }
    }

    /// What a run said and did.
    struct Ran {
        code: u8,
        said: String,
        asked: Vec<String>,
        ao: Vec<String>,
    }

    /// A lookup with a person who types `typed` (none: no terminal) and an agent that
    /// answers `answer`.
    fn ran(p: &Places, name: &str, typed: Option<&str>, agent: Asked, answer: Result<&[u8], &str>) -> Ran {
        let (mut err, mut asked, mut ao) = (Vec::new(), Vec::new(), Vec::new());
        let mut input = typed.map(|t| Cursor::new(t.as_bytes().to_vec()));
        let code = {
            let mut w = World {
                err: &mut err,
                answers: input.as_mut().map(|c| c as &mut dyn BufRead),
                agent,
                ask: &mut |id, prompt| {
                    asked.push(format!("{id}: {prompt}"));
                    answer.map(<[u8]>::to_vec).map_err(str::to_string)
                },
                ao: &mut |words| {
                    ao.push(words.join(" "));
                    0
                },
                today: "2026-12-25".to_string(),
            };
            lookup(&mut w, p, name)
        };
        Ran { code, said: String::from_utf8(err).unwrap(), asked, ao }
    }

    fn local() -> Asked {
        Asked::Local("stub".to_string())
    }

    #[test]
    fn the_five_routes_and_what_is_no_line() {
        assert_eq!(entry_of("htop      apk   htop   \"process monitor\"").unwrap(), apk("htop", "htop", Some("process monitor")));
        assert_eq!(entry_of("chromium apk chromium @box").unwrap().target, Target::Apk { package: "chromium".into(), sandbox: true });
        assert_eq!(entry_of("code deb code @microsoft \"VS Code\"").unwrap().target, Target::Deb { package: "code".into(), repo: Some("microsoft".into()) });
        assert_eq!(entry_of("node mise node@lts 'JavaScript runtime'").unwrap().target, Target::Mise("node@lts".into()));
        assert_eq!(entry_of("x mise aqua:owner/tool").unwrap().target, Target::Mise("aqua:owner/tool".into()));
        assert_eq!(entry_of("mise mise 'toolchains'"), Ok(Entry { name: "mise".into(), target: Target::MiseItself, description: Some("toolchains".into()) }));
        assert_eq!(entry_of("mise mise").unwrap().target, Target::MiseItself);
        assert_eq!(entry_of("mise mise mise").unwrap().target, Target::Mise("mise".into()));
        assert_eq!(entry_of("fdfind alias fd").unwrap().target, Target::Alias("fd".into()));
        assert_eq!(entry_of("apt note \"use: ao <name> # not a comment\" # a comment").unwrap().target, Target::Note("use: ao <name> # not a comment".into()));
        assert_eq!(entry_of("g++ apk g++").unwrap().name, "g++");
        for bad in [
            "htop",
            "htop apt htop",
            "htop \"apk\" htop",
            "\"htop\" apk htop",
            "ht;op apk htop",
            "htop apk",
            "htop apk htop extra",
            "htop apk -htop",
            "htop apk htop @other",
            "htop apk \"htop\" \"d\"",
            "htop apk htop \"\"",
            "x mise",
            "x mise \"d\"",
            "mise apk",
            "x mise node@",
            "x mise node@lts extra",
            "fd alias fd",
            "fd alias a b",
            "apt note two words",
            "apt note \"  \"",
            "apt note \"a\" \"b\"",
            "htop apk htop \"unterminated",
        ] {
            assert!(entry_of(bad).is_err(), "{bad}");
        }
        let long = format!("htop apk htop \"{}\"", "d".repeat(81));
        assert!(entry_of(&long).is_err());
        assert!(entry_of(&long.replacen('d', "", 1)).is_ok());
    }

    /// Every entry of the database of the repository is read, and written out again as a
    /// line that reads as the same entry: what is learned is written with `line`.
    #[test]
    fn the_shipped_database_is_read_whole_and_lines_round_trip() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../commands/generated");
        let mut n = 0;
        for f in ["apk.cmd", "deb.cmd", "mise.cmd", "overrides.cmd"] {
            let text = std::fs::read_to_string(dir.join(f)).unwrap();
            for (i, line) in text.lines().enumerate() {
                let ws = lex_line(line).unwrap_or_else(|e| panic!("{f}:{}: {e}", i + 1));
                if ws.first().is_none_or(|w| w.text.starts_with('@')) {
                    continue;
                }
                let e = entry(&ws).unwrap_or_else(|e| panic!("{f}:{}: {e}", i + 1));
                assert_eq!(entry_of(&e.line()).as_ref(), Ok(&e), "{f}:{}", i + 1);
                assert_eq!(entry_in(line, &e.name).as_ref(), Some(&e), "{f}:{}", i + 1);
                n += 1;
            }
        }
        assert!(n >= 900, "{n} entries");
        let tricky = Entry { name: "x".into(), target: Target::Note("say \"hi\" \\ # not a comment".into()), description: None };
        assert_eq!(entry_of(&tricky.line()), Ok(tricky));
    }

    #[test]
    fn distance_counts_a_swap_as_one() {
        let d = |a: &str, b: &str| distance(a.as_bytes(), b.as_bytes(), 2);
        assert_eq!(d("htpo", "htop"), Some(1));
        assert_eq!(d("htop", "htop"), Some(0));
        assert_eq!(d("htop", "top"), Some(1));
        assert_eq!(d("htpo", "http"), Some(2));
        assert_eq!(d("gerp", "grep"), Some(1));
        assert_eq!(d("abcd", "badc"), Some(2));
        assert_eq!(d("kitten", "sitting"), None);
        assert_eq!(d("ab", "abcde"), None);
        assert_eq!((slack("ls"), slack("top"), slack("htpo"), slack("mkdri")), (0, 1, 1, 2));
    }

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_798_156_800), "2026-12-25");
        assert_eq!(date(1_798_761_599), "2026-12-31");
    }

    #[test]
    fn control_characters_are_made_harmless() {
        assert_eq!(clean("a\x1b]0;x\x07b\x7f\u{9b}c\u{202e}d\n"), "a^[]0;x^Gb^??c?d^J");
        assert_eq!(clean("plain \"text\" é"), "plain \"text\" é");
    }

    // The Done-check's four names, against the database of the repository, with nobody at
    // a terminal: one line each.
    #[test]
    fn one_line_where_there_is_no_terminal() {
        let d = Dir::new("line");
        let p = places(&d);
        let line = |name: &str| {
            let r = ran(&p, name, None, local(), Err("never asked"));
            assert!(r.asked.is_empty() && r.ao.is_empty(), "{name}: an agent or ao was run");
            (r.code, r.said)
        };
        assert_eq!(line("htop"), (0, "htop: command not found (try: ao htop)\n".to_string()));
        assert_eq!(line("fdfind"), (0, "fdfind: command not found (it is called fd here; try: ao fd)\n".to_string()));
        assert_eq!(line("htpo"), (0, "htpo: command not found (did you mean htop? try: ao htop)\n".to_string()));
        assert_eq!(line("xyzzy"), (1, "xyzzy: command not found\n".to_string()));
        // A package of a repository nothing can add today: no line that would install nothing.
        // The route mise is built: its line.
        assert_eq!(line("code"), (0, "code: command not found (the package code is in the repository microsoft, which `rang repo` will add, and that is not built yet (T05.8))\n".to_string()));
        assert_eq!(line("node"), (0, "node: command not found (try: ao mise node@lts)\n".to_string()));
        assert_eq!(line("docker"), (0, "docker: command not found (use podman: ao podman)\n".to_string()));
        assert_eq!(line("a;b\x1b"), (1, "a;b^[: command not found\n".to_string()));
        // fd installed: the other name is all there is to say.
        d.program("bin/fd");
        assert_eq!(line("fdfind"), (0, "fdfind: command not found (it is called fd here)\n".to_string()));
        assert_eq!(line("fd"), (0, format!("fd: installed, {}\n", d.0.join("bin/fd").display())));
        // A command in a place that is not on the PATH.
        d.program("shims/node");
        assert_eq!(line("node"), (0, format!("node: installed, not on the PATH here: {}\n", d.0.join("shims/node").display())));
    }

    #[test]
    fn on_a_terminal_the_install_line_and_a_question() {
        let d = Dir::new("tty");
        let p = places(&d);
        let said = "htop: command not found.\n\
                    htop is in the package htop: Display dynamic real-time information about running processes\n\
                    Install with: ao htop\n\
                    [a] ao htop   [t] ao try htop (gone when the session ends)   [N] nothing: ";
        for (typed, ao) in [("a\n", vec!["add -- htop"]), ("T\n", vec!["try -- htop"]), ("\n", vec![]), ("y\n", vec![]), ("n\n", vec![]), ("", vec![]), ("add\n", vec![])] {
            let r = ran(&p, "htop", Some(typed), local(), Err("never asked"));
            assert_eq!((r.code, r.said.as_str(), &r.ao), (0, said, &ao.iter().map(|s| s.to_string()).collect()), "typed {typed:?}");
            assert!(r.asked.is_empty());
        }
        let r = ran(&p, "fdfind", Some("a\n"), local(), Err("never asked"));
        assert!(r.said.starts_with("fdfind: command not found. The same program is called fd here, and fd is not installed.\nfd is in the package fd: "), "{}", r.said);
        assert!(r.said.contains("\nInstall with: ao fd\n"));
        assert_eq!(r.ao, ["add -- fd"]);
        let r = ran(&p, "htpo", Some("a\n"), local(), Err("never asked"));
        assert_eq!(r.said, "htpo: command not found. Did you mean htop?\nhtop is not installed: it is in the package htop: Display dynamic real-time information about running processes. Install with: ao htop\n");
        assert!(r.ao.is_empty() && r.asked.is_empty() && r.code == 0);
        // A package of a repository nothing can add today: why there is no line, and no question.
        let r = ran(&p, "code", Some("a\n"), local(), Err("never asked"));
        assert_eq!(r.said, "code: command not found.\ncode is installed by the route deb: VS Code\nThere is no install line: the package code is in the repository microsoft, which `rang repo` will add, and that is not built yet (T05.8).\n");
        assert!(r.ao.is_empty());
        // The route mise: its line, and no question: the lookup does not run it.
        let r = ran(&p, "node", Some("a\n"), local(), Err("never asked"));
        assert_eq!((r.code, r.said.as_str()), (0, "node: command not found.\nnode is installed by the route mise: JavaScript runtime\nInstall with: ao mise node@lts\n"));
        assert!(r.ao.is_empty());
        let r = ran(&p, "apt", Some("a\n"), local(), Err("never asked"));
        assert_eq!(r.said, "apt: command not found. use: ao <package>, or ao --deb <package> for a .deb\n");
    }

    /// Places with a database of the test's own: the files of `d`'s `share`.
    fn own_places(d: &Dir) -> Places {
        Places { shipped: d.0.join("share"), ..places(d) }
    }

    // The hint is one function: a package whose name `ao` reads as something else gets the
    // explicit form, an entry of the sandbox gets no line that installs into the core, and
    // the one line, the terminal, the question, the typo, the alias and the JSON agree.
    #[test]
    fn the_hint_is_a_command_that_does_what_it_says() {
        let d = Dir::new("hint");
        d.file(
            "share/a.cmd",
            "plainly apk htop \"A monitor\"\nwhichly apk which \"Locate a program\"\nmisely apk mise\naddly apk add\nflagly apk --deb\n\
             boxly apk jq @box \"A JSON processor\"\nboxalias alias boxly\nwhichalias alias whichly\n",
        );
        let p = own_places(&d);
        let db = Database::read(&p);
        let hint = |name: &str| db.entry(name).and_then(|e| e.hint(p.ao));
        let package = |add: &str, package: &str| Some(Hint::Package { add: add.to_string(), try_it: format!("ao try {package}"), words: vec!["--".to_string(), package.to_string()] });
        assert_eq!(hint("plainly"), package("ao htop", "htop"));
        // `ao which` and `ao add` are verbs of ao: the bare word would run them.
        assert_eq!(hint("whichly"), package("ao add -- which", "which"));
        // `ao mise` is a route and `ao add mise` is refused: the route for packages is named.
        let core = Hint::Package { add: "ao --core mise".to_string(), try_it: "ao try --core mise".to_string(), words: args(&["--core", "--", "mise"]) };
        assert_eq!(hint("misely"), Some(core));
        assert_eq!(hint("addly"), package("ao add -- add", "add"));
        // Every verb of ao's table is reserved, and nothing else that is a plain word.
        for v in crate::AO.verbs {
            assert!(reserved(p.ao, v.name), "{} is a verb of ao", v.name);
        }
        let word = |w: &str| reserved(p.ao, w);
        assert!(word("--core") && word("-y") && !word("htop") && !word("cnf") && !word("whichever"));
        // A word that starts with a dash is no package name: the line is not an entry.
        assert_eq!(hint("flagly"), None);
        let sandbox = "the package jq belongs in the sandbox, and ao has no sandbox route yet (T05.9)";
        assert_eq!(hint("boxly"), Some(Hint::No(sandbox.to_string())));
        assert_eq!(hint("boxalias"), None);

        let line = |name: &str| {
            let r = ran(&p, name, None, local(), Err("never asked"));
            assert!(r.asked.is_empty() && r.ao.is_empty(), "{name}: an agent or ao was run");
            (r.code, r.said)
        };
        assert_eq!(line("whichly"), (0, "whichly: command not found (try: ao add -- which)\n".to_string()));
        assert_eq!(line("misely"), (0, "misely: command not found (try: ao --core mise)\n".to_string()));
        assert_eq!(line("addly"), (0, "addly: command not found (try: ao add -- add)\n".to_string()));
        assert_eq!(line("boxly"), (0, format!("boxly: command not found ({sandbox})\n")));
        // Through another name and through a typo: the same hint.
        assert_eq!(line("whichalias"), (0, "whichalias: command not found (it is called whichly here; try: ao add -- which)\n".to_string()));
        assert_eq!(line("boxalias"), (0, format!("boxalias: command not found (it is called boxly here; {sandbox})\n")));
        assert_eq!(line("whichlx"), (0, "whichlx: command not found (did you mean whichly? try: ao add -- which)\n".to_string()));
        assert_eq!(line("boxlx"), (0, format!("boxlx: command not found (did you mean boxly? {sandbox})\n")));

        // On a terminal: the line of the question is the line that is printed, and what is
        // run on `a` is that line's words.
        let r = ran(&p, "whichly", Some("a\n"), local(), Err("never asked"));
        assert_eq!(
            r.said,
            "whichly: command not found.\nwhichly is in the package which: Locate a program\nInstall with: ao add -- which\n\
             [a] ao add -- which   [t] ao try which (gone when the session ends)   [N] nothing: "
        );
        assert_eq!(r.ao, ["add -- which"]);
        let r = ran(&p, "misely", Some("t\n"), local(), Err("never asked"));
        assert_eq!(
            r.said,
            "misely: command not found.\nmisely is in the package mise\nInstall with: ao --core mise\n\
             [a] ao --core mise   [t] ao try --core mise (gone when the session ends)   [N] nothing: "
        );
        assert_eq!(r.ao, ["try --core -- mise"]);
        let r = ran(&p, "misely", Some("a\n"), local(), Err("never asked"));
        assert_eq!(r.ao, ["add --core -- mise"]);
        let r = ran(&p, "addly", Some("a\n"), local(), Err("never asked"));
        assert!(r.said.contains("\nInstall with: ao add -- add\n[a] ao add -- add   [t] ao try add "), "{}", r.said);
        assert_eq!(r.ao, ["add -- add"]);
        // The sandbox: no install line, no question, nothing run whatever is typed.
        for name in ["boxly", "boxalias", "boxlx"] {
            let r = ran(&p, name, Some("a\n"), local(), Err("never asked"));
            assert!(r.said.ends_with(&format!("There is no install line: {sandbox}.\n")), "{name}: {}", r.said);
            assert!(!r.said.contains("Install with") && !r.said.contains("[a]") && !r.said.contains("ao jq"), "{name}: {}", r.said);
            assert!(r.ao.is_empty() && r.asked.is_empty() && r.code == 0, "{name}");
        }
        let r = ran(&p, "boxly", Some("a\n"), local(), Err("never asked"));
        assert_eq!(r.said, format!("boxly: command not found.\nboxly is in the package jq: A JSON processor\nThere is no install line: {sandbox}.\n"));
        let r = ran(&p, "boxlx", Some("a\n"), local(), Err("never asked"));
        assert_eq!(r.said, format!("boxlx: command not found. Did you mean boxly?\nboxly is not installed: it is in the package jq: A JSON processor. There is no install line: {sandbox}.\n"));

        // The JSON: `install` is the same line, `no_install` says why there is none.
        let json = |name: &str| {
            let mut out = Vec::new();
            (lookup_json(&p, name, &mut out), String::from_utf8(out).unwrap())
        };
        assert_eq!(json("whichly"), (0, "{\"command\":\"whichly\",\"status\":\"known\",\"route\":\"apk\",\"target\":\"which\",\"install\":\"ao add -- which\",\"install_argv\":[\"/usr/bin/ao\",\"add\",\"--\",\"which\"],\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--\",\"which\"],\"description\":\"Locate a program\"}\n".to_string()));
        assert_eq!(json("misely"), (0, "{\"command\":\"misely\",\"status\":\"known\",\"route\":\"apk\",\"target\":\"mise\",\"install\":\"ao --core mise\",\"install_argv\":[\"/usr/bin/ao\",\"add\",\"--core\",\"--\",\"mise\"],\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--core\",\"--\",\"mise\"]}\n".to_string()));
        assert_eq!(json("addly"), (0, "{\"command\":\"addly\",\"status\":\"known\",\"route\":\"apk\",\"target\":\"add\",\"install\":\"ao add -- add\",\"install_argv\":[\"/usr/bin/ao\",\"add\",\"--\",\"add\"],\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--\",\"add\"]}\n".to_string()));
        assert_eq!(json("whichalias"), (0, "{\"command\":\"whichalias\",\"status\":\"known\",\"route\":\"alias\",\"target\":\"whichly\",\"install\":\"ao add -- which\",\"install_argv\":[\"/usr/bin/ao\",\"add\",\"--\",\"which\"],\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--\",\"which\"]}\n".to_string()));
        assert_eq!(json("boxalias"), (0, format!("{{\"command\":\"boxalias\",\"status\":\"known\",\"route\":\"alias\",\"target\":\"boxly\",\"no_install\":\"{sandbox}\"}}\n")));
        assert_eq!(json("boxly"), (0, format!("{{\"command\":\"boxly\",\"status\":\"known\",\"route\":\"apk\",\"target\":\"jq\",\"no_install\":\"{sandbox}\",\"description\":\"A JSON processor\"}}\n")));
        // The database of the repository: its line for the package `which` is not `ao which`.
        let repo = places(&d);
        let mut out = Vec::new();
        lookup_json(&repo, "which", &mut out);
        assert!(String::from_utf8(out).unwrap().contains("\"install\":\"ao add -- which\",\"install_argv\":[\"/usr/bin/ao\",\"add\",\"--\",\"which\"],\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--\",\"which\"]"));
    }

    // A lookup starts no route: whether `ao mise` and `ao --deb` are built is read from their
    // rows. In this table both are built, and what they run panics.
    #[test]
    fn a_lookup_of_a_built_route_does_not_run_it() {
        fn started(args: &[String], _: &mut dyn Write, _: &mut dyn Write) -> u8 {
            panic!("the lookup started a route, with {args:?}");
        }
        let verbs = crate::AO.verbs.iter().map(|v| crate::Verb { name: v.name, group: v.group, summary: v.summary, task: v.task, run: Some(started) });
        let built: &'static Table = Box::leak(Box::new(Table { bin: "ao", verbs: Vec::leak(verbs.collect()) }));
        let d = Dir::new("built");
        d.file("share/a.cmd", "nodely mise node@22 \"JavaScript runtime\"\ncodely deb code\nnodalias alias nodely\n");
        let p = Places { ao: built, ..own_places(&d) };
        let json = |name: &str| {
            let mut out = Vec::new();
            (lookup_json(&p, name, &mut out), String::from_utf8(out).unwrap())
        };
        for (name, one_line, on_a_terminal, object) in [
            (
                "nodely",
                "(try: ao mise node@22)",
                "nodely: command not found.\nnodely is installed by the route mise: JavaScript runtime\nInstall with: ao mise node@22\n",
                "\"status\":\"known\",\"route\":\"mise\",\"target\":\"node@22\",\"install\":\"ao mise node@22\",\"install_argv\":[\"/usr/bin/ao\",\"mise\",\"node@22\"],\"description\":\"JavaScript runtime\"",
            ),
            (
                "codely",
                "(try: ao --deb code)",
                "codely: command not found.\ncodely is installed by the route deb\nInstall with: ao --deb code\n",
                "\"status\":\"known\",\"route\":\"deb\",\"target\":\"code\",\"install\":\"ao --deb code\",\"install_argv\":[\"/usr/bin/ao\",\"--deb\",\"code\"]",
            ),
            (
                "nodalias",
                "(it is called nodely here; try: ao mise node@22)",
                "nodalias: command not found. The same program is called nodely here, and nodely is not installed.\n\
                 nodely is installed by the route mise: JavaScript runtime\nInstall with: ao mise node@22\n",
                "\"status\":\"known\",\"route\":\"alias\",\"target\":\"nodely\",\"install\":\"ao mise node@22\",\"install_argv\":[\"/usr/bin/ao\",\"mise\",\"node@22\"]",
            ),
            (
                "nodelx",
                "(did you mean nodely? try: ao mise node@22)",
                "nodelx: command not found. Did you mean nodely?\n\
                 nodely is not installed: it is installed by the route mise: JavaScript runtime. Install with: ao mise node@22\n",
                "\"status\":\"similar\",\"similar\":[\"nodely\"]",
            ),
        ] {
            let r = ran(&p, name, None, local(), Err("never asked"));
            assert_eq!((r.code, r.said), (0, format!("{name}: command not found {one_line}\n")));
            assert!(r.asked.is_empty() && r.ao.is_empty(), "{name}");
            // On a terminal the line is shown, and whatever is typed nothing is run.
            let r = ran(&p, name, Some("a\n"), local(), Err("never asked"));
            assert_eq!((r.code, r.said.as_str()), (0, on_a_terminal));
            assert!(r.asked.is_empty() && r.ao.is_empty(), "{name}");
            assert_eq!(json(name), (0, format!("{{\"command\":\"{name}\",{object}}}\n")));
        }
    }

    // The line and the argv of a hint ask `ao` for the same thing, for every entry of the
    // database of the repository: the line's words, read as `ao` reads them, are the request
    // the argv makes.
    #[test]
    fn the_line_and_the_argv_are_the_same_request() {
        use crate::pkg::{parse, Verb};
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../commands/generated");
        let (mut packages, mut routes) = (0, 0);
        let extra = "misely apk mise\nwhichly apk which\naddly apk add\n".to_string();
        let files = ["apk.cmd", "deb.cmd", "mise.cmd", "overrides.cmd"].map(|f| std::fs::read_to_string(dir.join(f)).unwrap());
        for line in files.iter().chain([&extra]).flat_map(|t| t.lines()) {
            let Some(e) = lex_line(line).ok().and_then(|ws| entry(&ws).ok()) else { continue };
            let Some(hint) = e.hint(&crate::AO) else { continue };
            let Some(line) = hint.line() else {
                assert_eq!((hint.install_argv(), hint.try_argv()), (None, None), "{line}");
                continue;
            };
            let said = args(&line.split(' ').collect::<Vec<_>>());
            let argv = hint.install_argv().unwrap();
            assert_eq!((said[0].as_str(), argv[0].as_str()), ("ao", AO), "{line}");
            if let Some(tried) = hint.try_argv() {
                // `ao <package>` is short for `ao add <package>`.
                let words = if said[1] == "add" { &said[2..] } else { &said[1..] };
                assert!(!reserved(&crate::AO, &words[0]) || words[0].starts_with("--"), "{line}");
                assert_eq!((argv[1].as_str(), tried[1].as_str()), ("add", "try"));
                let request = parse(Verb::Add, &argv[2..]).unwrap();
                assert_eq!(parse(Verb::Add, words).unwrap(), request, "{line}");
                assert_eq!(Some(request.names[0].as_str()), e.target_word(), "{line}");
                assert_eq!(request.names.len(), 1, "{line}");
                assert_eq!(tried[2..], argv[2..], "{line}");
                assert!(!request.yes, "{line}: ao is to ask its own question");
                packages += 1;
            } else {
                assert_eq!(said[1..], argv[1..], "{line}");
                routes += 1;
            }
        }
        assert!(packages >= 900 && routes >= 1, "{packages} packages, {routes} other routes");
    }

    // F75: the word `mise` is the route that puts mise in the home (D05.4), in the database of
    // the repository; the package of that name is what a person's own entry may still name.
    #[test]
    fn the_word_mise_is_the_route_itself() {
        let d = Dir::new("mise");
        d.file("home/commands/mine.cmd", "misely apk mise\ntoolman alias mise\n");
        let p = places(&d);
        let said = |name: &str, typed: Option<&str>| {
            let r = ran(&p, name, typed, local(), Err("never asked"));
            assert!(r.asked.is_empty() && r.ao.is_empty() && r.code == 0, "{name}: an agent or ao was run");
            r.said
        };
        let json = |name: &str| {
            let mut out = Vec::new();
            (lookup_json(&p, name, &mut out), String::from_utf8(out).unwrap())
        };
        let what = "Install and manage language toolchains: node, python, go and others";
        assert_eq!(said("mise", None), "mise: command not found (try: ao mise)\n");
        // Whatever is typed on the terminal: there is no question, and nothing is run.
        assert_eq!(said("mise", Some("a\n")), format!("mise: command not found.\nmise is installed by the route mise: {what}\nInstall with: ao mise\n"));
        assert_eq!(json("mise"), (0, format!("{{\"command\":\"mise\",\"status\":\"known\",\"route\":\"mise\",\"install\":\"ao mise\",\"install_argv\":[\"/usr/bin/ao\",\"mise\"],\"description\":\"{what}\"}}\n")));
        // Through another name and through a typo.
        assert_eq!(said("toolman", None), "toolman: command not found (it is called mise here; try: ao mise)\n");
        assert_eq!(said("mies", None), "mies: command not found (did you mean mise? try: ao mise)\n");
        assert_eq!(said("misely", None), "misely: command not found (try: ao --core mise)\n");
        // The person's own line for the word itself wins, as for any other.
        d.file("home/commands/mine.cmd", "mise apk mise\n");
        assert_eq!(said("mise", None), "mise: command not found (try: ao --core mise)\n");
        // The line is one `ao` takes as the route.
        assert_eq!(mise::word(&args(&["mise"]), true), mise::Word::Route(vec![]));
    }

    // The explicit form is one `ao` takes for a package of that name, and the bare word is
    // not: `ao which` is the lookup, `ao add -- which` reaches `add` with the name.
    #[test]
    fn the_explicit_form_reaches_add() {
        let run = |words: &[&str]| {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
            (crate::dispatch(&crate::AO, &words, true, &mut out, &mut err), String::from_utf8(err).unwrap())
        };
        let (code, err) = run(&["which"]);
        assert_eq!(code, 2);
        assert!(err.starts_with("ao which: which command?"), "{err}");
        // `--bogus` makes `add` stop at its own parsing: the words got there.
        let (code, err) = run(&["add", "--bogus", "--", "which"]);
        assert_eq!((code, err.as_str()), (2, "ao add: unknown flag: --bogus\n"));
    }

    // What the hint of a package prints and what the answers a and t run are requests `ao`
    // takes, for that package and that verb, whatever the package is called: neither is
    // refused as a word of ao, and both are the same request.
    #[test]
    fn what_the_answers_run_is_what_the_lines_say() {
        // The request `ao` reads from its words, as the dispatcher tells one verb, the
        // shorthand and the word mise apart.
        let request = |words: &[String]| {
            let (verb, rest) = match words[0].as_str() {
                "add" => (crate::pkg::Verb::Add, &words[1..]),
                "try" => (crate::pkg::Verb::Try, &words[1..]),
                w => {
                    assert!(w == "--core" || !reserved(&crate::AO, w), "{words:?} is not the shorthand");
                    assert_eq!(mise::word(words, true), mise::Word::Package, "{words:?}");
                    (crate::pkg::Verb::Add, words)
                }
            };
            assert_eq!(mise::word(rest, false), mise::Word::Package, "{words:?} is refused");
            // `--bogus` stops the real `ao` at the parsing of that verb, before anything else.
            let mut stopped = words.to_vec();
            stopped.insert(words.len() - rest.len(), "--bogus".to_string());
            let (mut out, mut err) = (Vec::new(), Vec::new());
            // In first place a flag that `ao` does not know is not the shorthand: `--core` first.
            if stopped[0] == "--bogus" {
                stopped.insert(0, "--core".to_string());
            }
            assert_eq!(crate::dispatch(&crate::AO, &stopped, true, &mut out, &mut err), 2);
            assert_eq!(String::from_utf8(err).unwrap(), format!("ao {}: unknown flag: --bogus\n", verb.word()), "{stopped:?}");
            crate::pkg::parse(verb, rest).unwrap()
        };
        for package in ["htop", "which", "add", "try", "mise"] {
            let e = apk("x", package, None);
            let Some(Hint::Package { add, try_it, words }) = e.hint(&crate::AO) else { panic!("{package}: no hint") };
            for (line, verb) in [(&add, "add"), (&try_it, "try")] {
                let line: Vec<String> = line.split(' ').skip(1).map(str::to_string).collect();
                let run: Vec<String> = std::iter::once(verb.to_string()).chain(words.iter().cloned()).collect();
                let asked = request(&line);
                assert_eq!((asked.verb.word(), asked.names.as_slice()), (verb, [package.to_string()].as_slice()), "{line:?}");
                assert_eq!(asked, request(&run), "{line:?} and {run:?}");
            }
        }
    }

    // The PATH as the shell reads it, and one test for what a command is.
    #[test]
    fn the_path_is_the_shells_and_a_command_is_a_file_that_runs() {
        use std::ffi::OsStr;
        use std::os::unix::fs::PermissionsExt;
        let dirs = |p: &str| path_dirs(OsStr::new(p));
        assert_eq!(dirs("bin"), [PathBuf::from("bin")]);
        assert_eq!(dirs("bin::/usr/bin:"), [PathBuf::from("bin"), PathBuf::from("."), PathBuf::from("/usr/bin"), PathBuf::from(".")]);
        assert_eq!(dirs(":/bin"), [PathBuf::from("."), PathBuf::from("/bin")]);
        assert_eq!(dirs(""), [PathBuf::from(".")]);

        let d = Dir::new("path");
        d.file("share/a.cmd", "htop apk htop\n");
        d.program("bin/rang-demo");
        d.program("bin/browsed");
        // Near names that are not commands: a file nobody may execute, a directory, a
        // link that leads nowhere. And a link to a command, which is one.
        d.file("bin/browser", "not a program\n");
        std::fs::create_dir(d.0.join("bin/browsers")).unwrap();
        std::fs::set_permissions(d.0.join("bin/browsers"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink(d.0.join("nowhere"), d.0.join("bin/browesrx")).unwrap();
        std::os::unix::fs::symlink(d.0.join("bin/browsed"), d.0.join("bin/browsee")).unwrap();
        let bin = d.0.join("bin");
        assert_eq!(command_in(&bin, "rang-demo"), Some(bin.join("rang-demo")));
        assert_eq!(command_in(&bin, "browsee"), Some(bin.join("browsee")));
        for not in ["browser", "browsers", "browesrx", "absent"] {
            assert_eq!(command_in(&bin, not), None, "{not}");
        }

        // A relative element of the PATH: the directory as it is reached from where the
        // tests run, without its leading slash, behind enough `..`.
        let here = std::env::current_dir().unwrap();
        let mut relative = PathBuf::new();
        for _ in here.components().skip(1) {
            relative.push("..");
        }
        let relative = relative.join(bin.strip_prefix("/").unwrap());
        assert!(relative.is_relative());
        let p = Places { path: vec![relative.clone()], elsewhere: vec![], ..own_places(&d) };
        let db = Database::read(&p);
        assert_eq!(find(&p, &db, "rang-demo"), Found::Installed(relative.join("rang-demo")));
        let mut out = Vec::new();
        assert_eq!(lookup_json(&p, "rang-demo", &mut out), 0);
        assert!(String::from_utf8(out).unwrap().starts_with("{\"command\":\"rang-demo\",\"status\":\"installed\",\"path\":"));

        // The exact lookup and the typo scan agree: what is not a command is neither
        // found nor suggested; the commands of the directory are.
        for not in ["browser", "browsers", "browesrx"] {
            assert_ne!(find(&p, &db, not), Found::Installed(relative.join(not)), "{not}");
            assert!(p.on_path(not).is_none(), "{not}");
        }
        assert_eq!(similar(&p, &db, "browesr"), ["browsed", "browsee"]);
        assert_eq!(find(&p, &db, "browesr"), Found::Similar(vec!["browsed".to_string(), "browsee".to_string()]));
        // Without the two commands nothing of the directory is near enough to be named.
        std::fs::remove_file(bin.join("browsed")).unwrap();
        assert_eq!(similar(&p, &db, "browesr"), Vec::<String>::new());
        assert_eq!(find(&p, &db, "browesr"), Found::Nothing);
        let r = ran(&p, "browesr", None, local(), Err("never asked"));
        assert_eq!((r.code, r.said.as_str()), (1, "browesr: command not found\n"));
    }

    #[test]
    fn a_later_layer_wins_and_a_broken_line_is_passed_over() {
        let d = Dir::new("layers");
        let p = places(&d);
        let db = |p: &Places| Database::read(p);
        assert_eq!(db(&p).entry("htop").unwrap().target_word(), Some("htop"));
        d.file("etc/site.cmd", "htop apk htop-system\nonlysystem note \"s\"\n");
        assert_eq!(db(&p).entry("htop").unwrap().target_word(), Some("htop-system"));
        d.file("home/commands/a.cmd", "htop apk from-a\n");
        d.file("home/commands/b.cmd", "# a comment\nhtop apk from-b \"mine\"\nhtopx apk other\n");
        assert_eq!(db(&p).entry("htop").unwrap().target_word(), Some("from-b"));
        d.file("home/commands/learned.cmd", "htop apk learned-one\n");
        assert_eq!(db(&p).entry("htop").unwrap().target_word(), Some("learned-one"));
        d.file("home/commands/learned.cmd", "htop apk \"broken\nhtop apk\n");
        assert_eq!(db(&p).entry("htop").unwrap().target_word(), Some("from-b"));
        assert_eq!(db(&p).entry("onlysystem").unwrap().route(), "note");
        assert_eq!(db(&p).entry("hto"), None);
        d.file("home/commands/notes.txt", "htop apk not-a-cmd-file\n");
        assert_eq!(db(&p).entry("htop").unwrap().target_word(), Some("from-b"));
        // alpine.idx, where it is shipped: after the database.
        let q = Places { shipped: d.0.join("shipped"), ..places(&d) };
        d.file("shipped/alpine.idx", "nethack\tnethack\nxyzzy\tcolossal-cave\nbad\t-x\n");
        assert_eq!(find(&q, &db(&q), "xyzzy"), Found::Known(apk("xyzzy", "colossal-cave", None)));
        assert_eq!(find(&q, &db(&q), "bad"), Found::Nothing);
        assert_eq!(db(&q).entry("htop").unwrap().target_word(), Some("from-b"));
        assert!(db(&q).has_package("colossal-cave") && db(&q).has_package("from-a") && !db(&q).has_package("xyzzy"));
    }

    #[test]
    fn similar_names_the_closest_and_installed_first() {
        let d = Dir::new("similar");
        let p = places(&d);
        let db = Database::read(&p);
        assert_eq!(similar(&p, &db, "htpo"), ["htop"]);
        assert_eq!(similar(&p, &db, "ls"), Vec::<String>::new());
        assert_eq!(similar(&p, &db, "xyzzy"), Vec::<String>::new());
        d.program("bin/htoq");
        d.program("bin/htop");
        // htop is at one swap, htoq at two letters: only the closest are named; and an
        // installed htop is not offered for install.
        assert_eq!(similar(&p, &db, "htpo"), ["htop"]);
        let r = ran(&p, "htpo", Some(""), local(), Err("never asked"));
        assert_eq!(r.said, "htpo: command not found. Did you mean htop?\n");
        let r = ran(&p, "htoo", None, local(), Err("never asked"));
        assert_eq!(r.said, "htoo: command not found (did you mean htop or htoq?)\n");
    }

    #[test]
    fn nobody_to_ask_is_one_line_and_exit_1() {
        let d = Dir::new("nobody");
        let p = places(&d);
        let r = ran(&p, "xyzzy", Some("y\n"), Asked::Nobody, Err("never asked"));
        assert_eq!((r.code, r.said.as_str()), (1, "xyzzy: command not found (not in the commands database; no agent that could be asked is installed: rang agent list)\n"));
        let r = ran(&p, "xyzzy", Some("y\n"), Asked::ByThePerson("claude".into()), Err("never asked"));
        assert_eq!((r.code, r.said.as_str()), (1, "xyzzy: command not found (not in the commands database; claude is asked only by you: rang agent ask)\n"));
        assert!(r.asked.is_empty() && r.ao.is_empty());
        assert!(!d.0.join("home").exists(), "something was written");
    }

    #[test]
    fn an_accepted_answer_is_one_line_of_learned_cmd() {
        let d = Dir::new("learn");
        let p = places(&d);
        let learned = d.0.join("home/commands/learned.cmd");
        let answer: &[u8] = b"  xyzzy apk moreutils   'A \"dungeon\" game'  # so it says\n";
        // Refused by the person: shown, nothing kept, the agent is asked again next time.
        let r = ran(&p, "xyzzy", Some("n\n"), local(), Ok(answer));
        assert_eq!(r.code, 1);
        assert_eq!(
            r.said,
            format!(
                "xyzzy: command not found, and not in the commands database. Asking stub ...\n\
                 stub answered: xyzzy apk moreutils   'A \"dungeon\" game'  # so it says\n\
                 Is that right? If so it is kept as a line of {} [y/N] Not kept; nothing was changed.\n",
                learned.display()
            )
        );
        assert_eq!(r.asked.len(), 1);
        assert!(r.asked[0].starts_with("stub: The command `xyzzy` was typed") && r.asked[0].ends_with("answer with the one word: none"), "{}", r.asked[0]);
        assert!(!learned.exists() && !p.cache.as_ref().unwrap().exists() && r.ao.is_empty());
        // Accepted: exactly one line, written out from what was parsed; then the offer.
        let r = ran(&p, "xyzzy", Some("y\nt\n"), local(), Ok(answer));
        assert_eq!(std::fs::read_to_string(&learned).unwrap(), "xyzzy apk moreutils \"A \\\"dungeon\\\" game\"\n");
        assert!(r.said.contains(&format!("[y/N] Kept: {} has the line now.\nxyzzy: command not found.\nxyzzy is in the package moreutils: A \"dungeon\" game\nInstall with: ao moreutils\n", learned.display())), "{}", r.said);
        assert_eq!((r.code, r.ao.as_slice()), (0, ["try -- moreutils".to_string()].as_slice()));
        assert_eq!(std::fs::read_to_string(p.cache.as_ref().unwrap()).unwrap(), "xyzzy\t2026-12-25\txyzzy apk moreutils \"A \\\"dungeon\\\" game\"\n");
        // The next miss of the name costs nothing: the line answers it, no agent is asked.
        let r = ran(&p, "xyzzy", Some("\n"), local(), Err("never asked"));
        assert!(r.asked.is_empty() && r.said.starts_with("xyzzy: command not found.\nxyzzy is in the package moreutils"), "{}", r.said);
        // A second accepted answer is a second line; a file without a final newline gets one.
        std::fs::write(&learned, "xyzzy apk moreutils \"A \\\"dungeon\\\" game\"").unwrap();
        let r = ran(&p, "frobnicate", Some("y\n"), local(), Ok(b"frobnicate note \"a magic word\""));
        assert_eq!(r.code, 0);
        assert_eq!(std::fs::read_to_string(&learned).unwrap(), "xyzzy apk moreutils \"A \\\"dungeon\\\" game\"\nfrobnicate note \"a magic word\"\n");
        let r = ran(&p, "quuxly", Some("y\n"), local(), Ok(b"quuxly alias htop\n"));
        assert_eq!(r.code, 0);
        assert_eq!(std::fs::read_to_string(&learned).unwrap().lines().count(), 3);
    }

    #[test]
    fn an_answer_that_is_no_line_is_shown_harmless_and_not_used() {
        let d = Dir::new("refuse");
        let p = places(&d);
        let learned = d.0.join("home/commands/learned.cmd");
        let cases: [(&[u8], &str); 14] = [
            (b"The command `xyzzy` was typed on a Linux system", "it is not a line of the commands format: its second word is not a route (apk, deb, mise, alias, note)"),
            (b"`xyzzy` is in moreutils", "it is not a line of the commands format: it does not start with a command's name"),
            (b"xyzzy apk moreutils\nxyzzy apk other\n", "it is not one line of plain text"),
            (b"xyzzy apk moreutils \"\x1b]0;pwned\x07\"", "it is not one line of plain text"),
            (b"frobnicate apk moreutils", "it is a line for another command, frobnicate"),
            (b"xyzzy apk no-such-package-zz9", "the commands database knows no package no-such-package-zz9, and what an agent says is not installed unchecked (if the package exists: ao no-such-package-zz9)"),
            (b"xyzzy apk mise", "the commands database knows no package mise, and what an agent says is not installed unchecked (if the package exists: ao --core mise)"),
            (b"xyzzy apk moreutils @box", "an answer of the route `apk` cannot be checked here (the routes taken from an agent: apk, alias, note)"),
            (b"xyzzy deb moreutils", "an answer of the route `deb` cannot be checked here (the routes taken from an agent: apk, alias, note)"),
            (b"xyzzy mise node@lts", "an answer of the route `mise` cannot be checked here (the routes taken from an agent: apk, alias, note)"),
            (b"xyzzy alias no-such-command-zz9", "no-such-command-zz9 is neither installed nor in the commands database"),
            (b"xyzzy apk moreutils; rm -rf ~", "it is not a line of the commands format: too many words (a description must be in quotes)"),
            (b"xyzzy apk $(id)", "it is not a line of the commands format: its target is not one of the route `apk`"),
            (b"   \n", "it is empty"),
        ];
        for (i, (answer, why)) in cases.iter().enumerate() {
            let name = "xyzzy";
            let _ = std::fs::remove_file(p.cache.as_ref().unwrap());
            let r = ran(&p, name, Some("y\ny\na\n"), local(), Ok(answer));
            assert_eq!(r.code, 1, "case {i}");
            assert!(r.said.ends_with(&format!("That answer is not used: {why}. Nothing was learned, nothing was run.\n")), "case {i}: {}", r.said);
            assert!(!r.said.contains('\x1b') && !r.said.contains('\x07'), "case {i}: a control character was printed");
            assert!(!learned.exists() && r.ao.is_empty(), "case {i}");
            assert_eq!(std::fs::read_to_string(p.cache.as_ref().unwrap()).unwrap(), "xyzzy\t2026-12-25\tnone\n", "case {i}");
        }
        // The escape sequence is shown as text, and a long answer is cut.
        let r = ran(&p, "frobnicate", Some("y\n"), local(), Ok(b"frobnicate apk moreutils \"\x1b]0;pwned\x07\""));
        assert!(r.said.contains("stub answered: frobnicate apk moreutils \"^[]0;pwned^G\"\n"), "{}", r.said);
        let r = ran(&p, "quuxly", Some("y\n"), local(), Ok("é".repeat(1000).as_bytes()));
        assert!(r.said.contains(&format!("stub answered: {} ...\n", "é".repeat(SHOWN_MAX))), "{}", r.said);
        // The agent does not know, or does not answer.
        let _ = std::fs::remove_file(p.cache.as_ref().unwrap());
        let r = ran(&p, "xyzzy", Some("y\n"), local(), Ok(b"None\n"));
        assert!(r.code == 1 && r.said.ends_with("stub answered: None\nstub does not know xyzzy; nothing was learned.\n"), "{}", r.said);
        // Step 5: asked before, not asked again; one line.
        let r = ran(&p, "xyzzy", Some("y\n"), local(), Ok(b"xyzzy apk moreutils"));
        assert_eq!((r.code, r.said.as_str()), (1, "xyzzy: command not found (not in the commands database; an agent was asked on 2026-12-25 and knew nothing)\n"));
        assert!(r.asked.is_empty());
        let r = ran(&p, "zz9zz9", Some("y\n"), local(), Err("rang agent ask: stub failed\x1b[2J"));
        assert!(r.code == 1 && r.said.ends_with("stub gave no answer: rang agent ask: stub failed^[[2J\n"), "{}", r.said);
        assert_eq!(cached(&p, "zz9zz9"), None);
        assert!(!learned.exists());
    }

    #[test]
    fn json_is_one_object_and_asks_nobody() {
        let d = Dir::new("json");
        let p = places(&d);
        let json = |name: &str| {
            let mut out = Vec::new();
            let code = lookup_json(&p, name, &mut out);
            (code, String::from_utf8(out).unwrap())
        };
        assert_eq!(
            json("htop"),
            (0, "{\"command\":\"htop\",\"status\":\"known\",\"route\":\"apk\",\"target\":\"htop\",\"install\":\"ao htop\",\"install_argv\":[\"/usr/bin/ao\",\"add\",\"--\",\"htop\"],\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--\",\"htop\"],\"description\":\"Display dynamic real-time information about running processes\"}\n".to_string())
        );
        assert_eq!(json("fdfind"), (0, "{\"command\":\"fdfind\",\"status\":\"known\",\"route\":\"alias\",\"target\":\"fd\",\"install\":\"ao fd\",\"install_argv\":[\"/usr/bin/ao\",\"add\",\"--\",\"fd\"],\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--\",\"fd\"]}\n".to_string()));
        assert_eq!(json("htpo"), (0, "{\"command\":\"htpo\",\"status\":\"similar\",\"similar\":[\"htop\"]}\n".to_string()));
        assert_eq!(json("xyzzy"), (1, "{\"command\":\"xyzzy\",\"status\":\"unknown\"}\n".to_string()));
        assert_eq!(json("a\"b\x1b"), (1, "{\"command\":\"a\\\"b^[\",\"status\":\"unknown\"}\n".to_string()));
        assert_eq!(json("code").1, "{\"command\":\"code\",\"status\":\"known\",\"route\":\"deb\",\"target\":\"code\",\"no_install\":\"the package code is in the repository microsoft, which `rang repo` will add, and that is not built yet (T05.8)\",\"description\":\"VS Code\"}\n");
        d.program("bin/htop");
        assert_eq!(json("htop"), (0, format!("{{\"command\":\"htop\",\"status\":\"installed\",\"path\":\"{}\"}}\n", d.0.join("bin/htop").display())));
        // The other name of an installed command: nothing to install.
        d.program("bin/fd");
        assert_eq!(json("fdfind"), (0, "{\"command\":\"fdfind\",\"status\":\"known\",\"route\":\"alias\",\"target\":\"fd\"}\n".to_string()));
    }

    #[test]
    fn arguments() {
        let run = |args: &[&str]| {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = super::run("ao which", &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &mut out, &mut err);
            (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        };
        assert_eq!(run(&["--help"]), (0, USAGE.to_string(), String::new()));
        assert_eq!(run(&[]), (2, String::new(), format!("ao which: which command?\n{USAGE}")));
        assert_eq!(run(&["--json"]), (2, String::new(), format!("ao which: which command?\n{USAGE}")));
        assert_eq!(run(&["a", "b"]), (2, String::new(), format!("ao which: one command at a time\n{USAGE}")));
        assert_eq!(run(&["--yes", "a"]), (2, String::new(), format!("ao which: unknown flag: --yes\n{USAGE}")));
        // After `--` a word that starts with `-` is a name, and no command's: one line.
        let (code, out, err) = run(&["--json", "--", "--help"]);
        assert_eq!((code, out.as_str(), err.as_str()), (1, "{\"command\":\"--help\",\"status\":\"unknown\"}\n", ""));
    }
}
