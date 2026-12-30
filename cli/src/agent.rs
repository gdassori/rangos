//! `rang agent` (T06.1, T06.8; D06.1, D06.2 and D06.4 of plan/design/06-agent.md).
//!
//! An agent is described by one file, `<id>.agent` (`agentfile`): the commands that check,
//! sign in to, start and ask it, and what it can do. The definitions the system ships are
//! in `/usr/share/<product id>/agents.d/`, the person's own in
//! `~/.config/<product id>/agents.d/`. One is shipped, Claude Code: it is installed from its
//! vendor's apk repository by `ao claude-code` (`pkg`, `vendor`) and signed in to with the
//! person's own subscription, on the terminal. Its definition is also built into this
//! program, for a system that lacks the file. A file of the person's cannot take the id of
//! a shipped agent: it is reported and not used.
//! - `list` prints the definitions; `use` records the active agent, the one the other
//!   verbs mean when none is named (`~/.config/<product id>/agent`; Claude Code before any
//!   choice), and writes its id to `/run/os/agent.state`, which the status line shows;
//! - `check` says in one line whether an agent is installed and, for Claude Code, whether
//!   somebody is signed in; given a file, it says whether that is a definition;
//! - `start` installs the agent first when it is missing and `ao` can - `ao` shows the
//!   plan and asks, as for any package - and then becomes it; with `--message`, it is started
//!   with that text as its first message, by the definition's `message` line;
//! - `login` runs its own sign-in on the terminal and then `check`; where nothing was chosen
//!   yet, the agent it signed in to is the choice from then on;
//! - `ask` hands one prompt, read from standard input, to an agent that answers one
//!   (`caps oneshot`), and prints the answer.
//!
//! A command of a definition is run as the words it is made of, never through a shell; a
//! prompt is one of those words, or the agent's standard input, whatever it contains.
//!
//! This program never sees a credential: signing in is the agent's own exchange between
//! the terminal and the browser, and what Claude Code stores
//! (`~/.claude/.credentials.json`, mode 600, D06.2) is never read here. No API key is used:
//! `ANTHROPIC_API_KEY` is taken out of the environment of everything started here (D06.2),
//! with the session's own variables (`agentfile::SCRUBBED`; D06.7 point 7).
//!
//! What a definition has no line for stays here: how to tell whether somebody is signed
//! in (`LOGIN_STATE`, Claude Code's `auth status`).
// T06.3 first stage: exercise the pure sizing policy before wiring setup.
#[cfg(test)]
mod local_model;

use crate::agentfile::{self, Arg, AskIn, Definition, Needs, Perm, Ph, Piece, Values};
use crate::sub;
use std::ffi::{OsStr, OsString};
use std::io::{IsTerminal, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The product id of the recipe (`recipe.conf`), handed over by `build.rs`.
const PRODUCT_ID: &str = env!("RANG_PRODUCT_ID");
const AO: &str = "/usr/bin/ao";
/// The id of the live agent, or `off`: read by the status line (D08.2).
const STATE: &str = "/run/os/agent.state";
/// The active agent before any `rang agent use`.
const DEFAULT: &str = "claude";
/// The shipped definitions, as this program was built with them.
const BUILT_IN: &[(&str, &str)] = &[("claude", include_str!("../data/agents.d/claude.agent"))];
/// Agents that can be asked whether somebody is signed in: the arguments their program
/// (the first word of `check`) takes for it. It exits 0 then; what it prints is not kept.
const LOGIN_STATE: &[(&str, &[&str])] = &[("claude", &["auth", "status"])];
/// `check`, and the question whether somebody is signed in, may take this long.
const CHECK_TIME: Duration = Duration::from_secs(60);
/// An answer to one prompt may take this long.
const ASK_TIME: Duration = Duration::from_secs(300);
/// A prompt is one argument of a command: the kernel takes 128 KiB at most for one.
const MAX_PROMPT: usize = 64 * 1024;
const MAX_ANSWER: usize = 1024 * 1024;
const USAGE: &str = "usage: rang agent list\n       rang agent use <id>\n       rang agent [check] [--json] [<id> | <file>.agent]...\n       rang agent login [<id>]\n       rang agent start [--yes] [<id>] [--message <text> | -- <arguments for the agent>...]\n       rang agent ask [--model <name>] [<id>] < prompt\n";

/// Where the definitions, the choice and the state are.
struct Places {
    shipped: PathBuf,
    /// `~/.config/<product id>`; none without a home directory.
    config: Option<PathBuf>,
    state: PathBuf,
    home: Option<OsString>,
}

impl Places {
    fn live() -> Places {
        let home = std::env::var_os("HOME").filter(|h| Path::new(h).is_absolute());
        Places {
            shipped: PathBuf::from(format!("/usr/share/{PRODUCT_ID}/agents.d")),
            config: home.as_ref().map(|h| Path::new(h).join(".config").join(PRODUCT_ID)),
            state: PathBuf::from(STATE),
            home,
        }
    }

    fn user_dir(&self) -> Option<PathBuf> {
        self.config.as_ref().map(|c| c.join("agents.d"))
    }

    fn values(&self) -> Values {
        Values { home: self.home.clone(), project: std::env::current_dir().ok().map(PathBuf::into_os_string), prompt: None, model: None }
    }
}

/// A definition and where it was read.
struct Agent {
    def: Definition,
    /// The file, or `built into rang`.
    from: String,
}

/// One line of a program's output made safe to print: the first line, no control
/// characters, cut at 80.
pub fn one_line(out: &[u8]) -> String {
    String::from_utf8_lossy(out).lines().next().unwrap_or("").trim().chars().filter(|c| !c.is_control()).take(80).collect()
}

/// A path made safe to print.
fn shown(path: &Path) -> String {
    path.to_string_lossy().chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// The definition in `path`, or what is wrong with it as `file:line: message`.
fn read_def(path: &Path) -> Result<Definition, String> {
    let name = path.file_name().and_then(OsStr::to_str).and_then(|n| n.strip_suffix(".agent")).unwrap_or("");
    if !agentfile::is_id(name) {
        return Err(format!("{}:1: the file is not named <id>.agent ([a-z][a-z0-9-]*)", shown(path)));
    }
    let mut text = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(agentfile::MAX_FILE as u64 + 1).read_to_end(&mut text))
        .map_err(|e| format!("{}:1: cannot be read: {e}", shown(path)))?;
    agentfile::parse(&text, name).map_err(|e| format!("{}:{}: {}", shown(path), e.line, e.msg))
}

fn built_in(id: &str) -> Option<Result<Agent, String>> {
    let (_, text) = BUILT_IN.iter().find(|(n, _)| *n == id)?;
    Some(match agentfile::parse(text.as_bytes(), id) {
        Ok(def) => Ok(Agent { def, from: "built into rang".to_string() }),
        Err(e) => Err(format!("the definition of {id} built into rang:{}: {}", e.line, e.msg)),
    })
}

/// The `.agent` files of a directory, by name. A directory that is not there has none.
fn agent_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: cannot be read: {e}", shown(dir))),
    };
    let mut files: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension() == Some(OsStr::new("agent"))).collect();
    files.sort();
    Ok(files)
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Why the person's file for a shipped id is not used.
fn not_replaced(path: &Path, id: &str) -> String {
    format!("{}:1: {id} is a shipped agent: a file of yours cannot replace its definition; this file is not used", shown(path))
}

/// The agent `id` (which is an id): the shipped definition if there is one, else the
/// person's. The second value is a note, when a file of the person's claims a shipped id.
fn find(places: &Places, id: &str) -> Result<Option<(Agent, Option<String>)>, String> {
    let file = format!("{id}.agent");
    let user = places.user_dir().map(|d| d.join(&file)).filter(|p| p.is_file());
    let shipped = places.shipped.join(&file);
    let found = if shipped.is_file() {
        Some(read_def(&shipped).map(|def| Agent { def, from: shown(&shipped) }))
    } else {
        built_in(id)
    };
    if let Some(agent) = found {
        return Ok(Some((agent?, user.map(|u| not_replaced(&u, id)))));
    }
    match user {
        Some(u) => Ok(Some((Agent { def: read_def(&u)?, from: shown(&u) }, None))),
        None => Ok(None),
    }
}

/// Every definition there is, the shipped ones first, and what is wrong with the files
/// that are none, one line each.
fn all(places: &Places) -> (Vec<Agent>, Vec<String>) {
    let (mut agents, mut errors, mut shipped_ids) = (Vec::new(), Vec::new(), Vec::new());
    for path in agent_files(&places.shipped).unwrap_or_else(|e| {
        errors.push(e);
        Vec::new()
    }) {
        // A shipped file that does not parse still holds its id.
        shipped_ids.push(stem(&path));
        match read_def(&path) {
            Ok(def) => agents.push(Agent { def, from: shown(&path) }),
            Err(e) => errors.push(e),
        }
    }
    for (id, _) in BUILT_IN {
        if !shipped_ids.iter().any(|s| s == id) {
            shipped_ids.push(id.to_string());
            match built_in(id) {
                Some(Ok(agent)) => agents.push(agent),
                Some(Err(e)) => errors.push(e),
                None => {}
            }
        }
    }
    agents.sort_by(|a, b| a.def.id.cmp(&b.def.id));
    let user_files = places.user_dir().map(|d| agent_files(&d)).unwrap_or_else(|| Ok(Vec::new()));
    for path in user_files.unwrap_or_else(|e| {
        errors.push(e);
        Vec::new()
    }) {
        let id = stem(&path);
        if shipped_ids.contains(&id) {
            errors.push(not_replaced(&path, &id));
            continue;
        }
        match read_def(&path) {
            Ok(def) => agents.push(Agent { def, from: shown(&path) }),
            Err(e) => errors.push(e),
        }
    }
    (agents, errors)
}

/// The id of the active agent: the word in `~/.config/<product id>/agent`, or `claude`
/// where nothing was chosen.
fn active(places: &Places) -> Result<String, String> {
    let Some(path) = places.config.as_ref().map(|c| c.join("agent")) else {
        return Ok(DEFAULT.to_string());
    };
    match std::fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DEFAULT.to_string()),
        Err(e) => Err(format!("{}: cannot be read: {e}", shown(&path))),
        Ok(text) => match std::str::from_utf8(&text).map(str::trim) {
            Ok(id) if agentfile::is_id(id) => Ok(id.to_string()),
            _ => Err(format!("{}: not the id of an agent (choose one with: rang agent use <id>)", shown(&path))),
        },
    }
}

/// The program `name` as it would be run: a path as it is, a bare name where `PATH` has it.
fn find_program(name: &OsStr) -> Option<PathBuf> {
    if name.as_bytes().contains(&b'/') {
        return Path::new(name).exists().then(|| PathBuf::from(name));
    }
    let runs = |p: &PathBuf| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    };
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(runs)
}

/// A command of the definition with its values, and the environment an agent is given:
/// the variables of `agentfile::SCRUBBED` taken out, those of the `env` lines set. A
/// variable made of the prompt is set where there is a prompt.
fn command(def: &Definition, line: &[Arg], v: &Values) -> Result<Command, String> {
    let argv = agentfile::argv(line, v)?;
    let (program, args) = argv.split_first().ok_or("an empty command")?;
    let mut c = Command::new(program);
    c.args(args);
    for name in agentfile::SCRUBBED {
        c.env_remove(name);
    }
    for (name, pieces) in &def.env {
        if v.prompt.is_none() && pieces.contains(&Piece::Ph(Ph::Prompt)) {
            continue;
        }
        c.env(name, agentfile::env_value(pieces, v)?);
    }
    Ok(c)
}

#[derive(Debug, PartialEq, Eq)]
enum Installed {
    No,
    /// What `check` printed, one line.
    Yes(String),
    /// The program is there and `check` does not run.
    Broken,
}

fn installed(places: &Places, def: &Definition) -> Installed {
    if find_program(agentfile::program(&def.check)).is_none() {
        return Installed::No;
    }
    let Ok(mut c) = command(def, &def.check, &places.values()) else {
        return Installed::Broken;
    };
    match sub::capture(c.stderr(Stdio::null()), 4096, CHECK_TIME) {
        Some((true, out)) if !one_line(&out).is_empty() => Installed::Yes(one_line(&out)),
        _ => Installed::Broken,
    }
}

/// Whether the agent says somebody is signed in, for an agent that can be asked: Claude
/// Code's `claude auth status` exits 0 then, and 1 when nobody is. What it prints (the
/// account) is not kept.
fn logged_in(def: &Definition, state: &Installed) -> Option<bool> {
    let (_, args) = LOGIN_STATE.iter().find(|(id, _)| *id == def.id)?;
    if !matches!(state, Installed::Yes(_)) {
        return Some(false);
    }
    let mut c = Command::new(agentfile::program(&def.check));
    for name in agentfile::SCRUBBED {
        c.env_remove(name);
    }
    Some(matches!(sub::capture(c.args(*args).stderr(Stdio::null()), 0, CHECK_TIME), Some((true, _))))
}

/// `s` as a JSON string.
pub fn json_string(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            c if (c as u32) < 0x20 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

/// How an agent that is not installed gets there.
fn install_hint(def: &Definition, named: &str) -> String {
    match &def.route {
        Some(("apk", _)) if def.start.is_some() => format!("install and start it with: rang agent start{named}"),
        Some(("apk", target)) => format!("install it with: ao {target}"),
        Some(("deb", target)) => format!("install it with: ao --deb {target}"),
        Some((route, target)) => format!("install it with: ao {route} {target}"),
        None => "its definition names no way to install it".to_string(),
    }
}

/// The line `check` prints, and its JSON form. `is_active`: the agent is the one the verbs
/// mean when none is named, so the commands the line suggests do not name it.
fn report(def: &Definition, state: &Installed, logged_in: Option<bool>, is_active: bool, json: bool) -> String {
    let id = &def.id;
    if json {
        let (installed, version) = match state {
            Installed::Yes(v) => (true, json_string(v)),
            _ => (false, "null".to_string()),
        };
        let logged_in = logged_in.map_or("null".to_string(), |l| l.to_string());
        return format!("{{\"agent\":\"{id}\",\"installed\":{installed},\"version\":{version},\"logged_in\":{logged_in}}}");
    }
    let named = if is_active { String::new() } else { format!(" {id}") };
    match (state, logged_in) {
        (Installed::No, _) => format!("{id}: not installed ({})", install_hint(def, &named)),
        (Installed::Broken, _) => format!("{id}: installed, but `{}` does not run", agentfile::shown(&def.check)),
        (Installed::Yes(v), Some(true)) => format!("{id}: {v}; logged in"),
        (Installed::Yes(v), Some(false)) => format!("{id}: {v}; not logged in (log in with: rang agent login{named})"),
        (Installed::Yes(v), None) => format!("{id}: {v}"),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    yes: bool,
    json: bool,
    model: Option<String>,
    /// The first message of a session, whatever it starts with.
    message: Option<String>,
    /// The agents named: ids, and for `check` files.
    names: Vec<String>,
    /// What follows `--`: handed to the agent as it is.
    rest: Vec<String>,
}

/// A model's name is one argument of the agent's command: a plain word.
fn is_model(s: &str) -> bool {
    let mut c = s.chars();
    s.len() <= 128 && matches!(c.next(), Some(f) if f.is_ascii_alphanumeric()) && c.all(|c| c.is_ascii_alphanumeric() || "._:/@[]-".contains(c))
}

/// Parses what follows a verb: the flags the verb has, the agents it may name, and for
/// `start` the agent's own arguments after `--`.
fn parse(verb: &str, args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut words = args.iter().enumerate();
    while let Some((i, w)) = words.next() {
        match w.as_str() {
            "--" if verb == "start" => {
                a.rest = args[i + 1..].to_vec();
                break;
            }
            "--yes" | "-y" if verb == "start" => a.yes = true,
            "--message" if verb == "start" => match words.next() {
                Some((_, m)) if !m.is_empty() => a.message = Some(m.clone()),
                _ => return Err("--message needs a text".to_string()),
            },
            "--json" if verb == "check" => a.json = true,
            "--model" if verb == "ask" => match words.next() {
                Some((_, m)) if is_model(m) => a.model = Some(m.clone()),
                Some((_, m)) => return Err(format!("not a model's name: {}", one_line(m.as_bytes()))),
                None => return Err("--model needs a name".to_string()),
            },
            _ if w.starts_with('-') => return Err(format!("unknown flag: {}", one_line(w.as_bytes()))),
            _ if verb == "list" => return Err(format!("takes no argument: {}", one_line(w.as_bytes()))),
            _ if verb != "check" && !a.names.is_empty() => return Err(format!("one agent at most: {}", one_line(w.as_bytes()))),
            _ => a.names.push(w.clone()),
        }
    }
    if a.message.is_some() && !a.rest.is_empty() {
        return Err("--message and arguments after -- do not go together".to_string());
    }
    if verb == "use" && a.names.is_empty() {
        return Err("which agent? (rang agent list)".to_string());
    }
    Ok(a)
}

/// `rang agent ...`. Exit codes: D03.14.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    run_in(&Places::live(), args, &mut std::io::stdin(), out, err)
}

fn run_in(places: &Places, args: &[String], input: &mut dyn Read, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    // Plain `rang agent`, with or without `check`'s flags, is `rang agent check`.
    let (verb, rest) = match args.first().map(String::as_str) {
        Some("--help") => {
            let _ = write!(out, "{USAGE}");
            return 0;
        }
        Some(v @ ("list" | "use" | "check" | "login" | "start" | "ask")) => (v, &args[1..]),
        Some(flag) if flag.starts_with('-') => ("check", args),
        None => ("check", args),
        Some(other) => {
            let _ = write!(err, "rang agent: unknown subcommand: {}\n{USAGE}", one_line(other.as_bytes()));
            return 2;
        }
    };
    let a = match parse(verb, rest) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "rang agent {verb}: {e}");
            return 2;
        }
    };
    match verb {
        "list" => return list(places, out, err),
        "check" => return check(places, &a, out, err),
        _ => {}
    }
    let agent = match resolve(places, verb, a.names.first().map(String::as_str), err) {
        Ok(agent) => agent,
        Err(code) => return code,
    };
    match verb {
        "use" => use_agent(places, &agent, out, err),
        "start" => start(places, &agent, &a, err),
        "login" => login(places, &agent, out, err),
        _ => ask(places, &agent, &a, input, out, err),
    }
}

/// The agent a verb means: the one named, else the active one. What is wrong is said on
/// `err`, and the exit code returned: 2 for a name that is no agent's, 1 for a definition
/// that cannot be used.
fn resolve(places: &Places, verb: &str, named: Option<&str>, err: &mut dyn Write) -> Result<Agent, u8> {
    let id = match named {
        Some(id) => id.to_string(),
        None => active(places).map_err(|e| {
            let _ = writeln!(err, "rang agent {verb}: {e}");
            1
        })?,
    };
    let found = if agentfile::is_id(&id) { find(places, &id) } else { Ok(None) };
    match found {
        Ok(Some((agent, note))) => {
            if let Some(note) = note {
                let _ = writeln!(err, "{note}");
            }
            Ok(agent)
        }
        Ok(None) => {
            let known: Vec<String> = all(places).0.into_iter().map(|a| a.def.id).collect();
            let known = known.join(", ");
            if named.is_some() {
                let _ = writeln!(err, "rang agent {verb}: unknown agent: {} (there is: {known})", one_line(id.as_bytes()));
                Err(2)
            } else {
                let _ = writeln!(err, "rang agent {verb}: the active agent, {id}, has no definition (there is: {known}; choose one with: rang agent use <id>)");
                Err(1)
            }
        }
        Err(e) => {
            let _ = writeln!(err, "{e}");
            Err(1)
        }
    }
}

/// `rang agent list`: one line for each definition, `*` before the active one. 1 if a file
/// is not a definition: it is named on `err`, as `file:line: message`.
fn list(places: &Places, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (agents, mut errors) = all(places);
    let active = active(places).unwrap_or_else(|e| {
        errors.push(e);
        String::new()
    });
    for a in &agents {
        let d = &a.def;
        let mark = if d.id == active { '*' } else { ' ' };
        let needs = if d.needs == Needs::Net { "net" } else { "none" };
        let perm = if d.perm == Perm::Own { "own" } else { "os" };
        let _ = writeln!(out, "{mark} {}: {}; caps {}; needs {needs}; perm {perm}; {}", d.id, d.title, d.caps.join(" "), a.from);
    }
    for e in &errors {
        let _ = writeln!(err, "{e}");
    }
    u8::from(!errors.is_empty())
}

/// `rang agent check`: one line, or one JSON object, for each agent named - for every
/// agent when none is. A file is only read: one line says that it is a definition, or
/// what is wrong with it as `file:line: message`, on `err`. 0 if every agent named is
/// installed and runs and every file is a definition; with none named, if the active
/// agent is installed and runs and every file of the two directories is a definition.
fn check(places: &Places, a: &Args, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut code = 0;
    let say = |agent: &Agent, is_active: bool, out: &mut dyn Write| {
        let state = installed(places, &agent.def);
        let logged_in = logged_in(&agent.def, &state);
        let _ = writeln!(out, "{}", report(&agent.def, &state, logged_in, is_active, a.json));
        matches!(state, Installed::Yes(_))
    };
    if a.names.is_empty() {
        let (agents, mut errors) = all(places);
        let active = active(places).unwrap_or_else(|e| {
            errors.push(e);
            String::new()
        });
        let mut active_runs = None;
        for agent in &agents {
            let is_active = agent.def.id == active;
            let runs = say(agent, is_active, out);
            if is_active {
                active_runs = Some(runs);
            }
        }
        for e in &errors {
            let _ = writeln!(err, "{e}");
        }
        if active_runs.is_none() && !active.is_empty() {
            let _ = writeln!(err, "rang agent check: the active agent, {active}, has no definition (choose one with: rang agent use <id>)");
        }
        return u8::from(!errors.is_empty() || active_runs != Some(true));
    }
    let active = active(places).unwrap_or_default();
    for name in &a.names {
        if name.contains('/') || name.ends_with(".agent") {
            match read_def(Path::new(name)) {
                Ok(d) if a.json => {
                    let _ = writeln!(out, "{{\"file\":{},\"agent\":\"{}\",\"title\":{}}}", json_string(&shown(Path::new(name))), d.id, json_string(&d.title));
                }
                Ok(d) => {
                    let _ = writeln!(out, "{}: a definition: {} ({})", shown(Path::new(name)), d.id, d.title);
                }
                Err(e) => {
                    let _ = writeln!(err, "{e}");
                    code = 1;
                }
            }
            continue;
        }
        match resolve(places, "check", Some(name), err) {
            Ok(agent) => {
                if !say(&agent, agent.def.id == active, out) {
                    code = 1;
                }
            }
            Err(c) => return c,
        }
    }
    code
}

/// What is written to the state file: one word and a newline. The file is the system's:
/// it is written where it is, never created.
fn write_state(path: &Path, word: &str) -> std::io::Result<()> {
    std::fs::OpenOptions::new().write(true).truncate(true).open(path)?.write_all(format!("{word}\n").as_bytes())
}

/// Writes the choice, `~/.config/<product id>/agent`. `over`: also where there is one already;
/// otherwise a choice that is there, whatever the file holds, is an error (`AlreadyExists`).
fn choose(config: &Path, id: &str, over: bool) -> std::io::Result<()> {
    let (path, tmp) = (config.join("agent"), config.join(format!(".agent.{}.tmp", std::process::id())));
    std::fs::create_dir_all(config)?;
    let written = std::fs::write(&tmp, format!("{id}\n")).and_then(|()| if over { std::fs::rename(&tmp, &path) } else { std::fs::hard_link(&tmp, &path) });
    let _ = std::fs::remove_file(&tmp);
    written
}

/// After a sign-in that ended well: the agent is the active one, where nothing was chosen
/// yet (F111). A choice that is there stays. The state file is not written: it is not about
/// the choice (D06.4).
fn first_choice(places: &Places, id: &str, out: &mut dyn Write, err: &mut dyn Write) {
    let Some(config) = &places.config else { return };
    match choose(config, id, false) {
        Ok(()) => {
            let _ = writeln!(out, "rang agent: {id} is the active agent now: none was chosen before (another one: rang agent use <id>)");
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => {
            let _ = writeln!(err, "rang agent login: cannot record {id} as the active agent in {}: {e}", shown(&config.join("agent")));
        }
    }
}

/// `rang agent use <id>`: records the active agent, and writes the state the status line
/// shows: the id if the agent is installed and runs, `off` if it is not.
fn use_agent(places: &Places, agent: &Agent, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let id = &agent.def.id;
    let Some(config) = &places.config else {
        let _ = writeln!(err, "rang agent use: no home directory (HOME) to record the choice in; nothing was changed");
        return 1;
    };
    if let Err(e) = choose(config, id, true) {
        let _ = writeln!(err, "rang agent use: cannot write {}: {e}; nothing was changed", shown(&config.join("agent")));
        return 1;
    }
    let runs = matches!(installed(places, &agent.def), Installed::Yes(_));
    let (word, why) = if runs { (id.as_str(), String::new()) } else { ("off", format!(" ({id} is not installed)")) };
    let state = shown(&places.state);
    match write_state(&places.state, word) {
        Ok(()) => {
            let _ = writeln!(out, "rang agent: {id} is the active agent now; {state} says {word}{why}");
            0
        }
        // No such file: a system without the session's status line. Nothing shows the state.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let _ = writeln!(out, "rang agent: {id} is the active agent now; there is no {state} to say so");
            0
        }
        Err(e) => {
            let _ = writeln!(out, "rang agent: {id} is the active agent now");
            let _ = writeln!(err, "rang agent use: cannot write {state}: {e}; the status line still shows what it showed");
            1
        }
    }
}

/// `rang agent start`: installs the agent if it is missing and `ao` has a route to it that
/// installs by name, then becomes it. Everything printed before the agent runs goes to
/// stderr: stdout is the agent's own. A first message goes where the definition's `message`
/// line has `{prompt}`. Without that line nothing is known of how the agent takes one: after
/// the words of `start` it could be a subcommand or an option, so nothing is run (F112).
fn start(places: &Places, agent: &Agent, a: &Args, err: &mut dyn Write) -> u8 {
    let d = &agent.def;
    let Some(line) = &d.start else {
        let _ = writeln!(err, "rang agent start: {} has no `start` line: it is not started, it is asked (rang agent ask {})", d.id, d.id);
        return 1;
    };
    let line = match (&a.message, &d.message) {
        (None, _) => line,
        (Some(_), None) => {
            let _ = writeln!(err, "rang agent start: the definition of {} has no `message` line, which says how it takes a first message; nothing was run (rang agent start {} starts it, to type there)", d.id, d.id);
            return 2;
        }
        (Some(m), Some(with)) if m.starts_with('-') && agentfile::prompt_unguarded(with) => {
            let _ = writeln!(err, "rang agent start: the message starts with `-` and the `message` line of {} has no `--` before {{prompt}}: it would be read as an option; nothing was run", d.id);
            return 2;
        }
        (Some(_), Some(with)) => with,
    };
    match installed(places, d) {
        Installed::Yes(_) => {}
        Installed::Broken => {
            let _ = writeln!(err, "rang agent: {}", report(d, &Installed::Broken, None, true, false));
            return 1;
        }
        Installed::No => {
            let Some(("apk", package)) = &d.route else {
                let _ = writeln!(err, "rang agent: {}", report(d, &Installed::No, None, true, false));
                return 1;
            };
            let _ = writeln!(err, "rang agent: {} is not installed; installing it with: ao {package}", d.title);
            let _ = err.flush();
            let mut ao = Command::new(AO);
            ao.arg("add");
            if a.yes {
                ao.arg("--yes");
            }
            // ao explains itself, asks, and reports its own failures; its status is passed on.
            match ao.arg("--").arg(package).stdout(Stdio::from(std::io::stderr())).status() {
                Ok(s) if s.success() => {}
                Ok(s) => return s.code().and_then(|c| u8::try_from(c).ok()).unwrap_or(1),
                Err(e) => {
                    let _ = writeln!(err, "rang agent: cannot run {AO}: {e}; nothing was changed");
                    return 1;
                }
            }
            if !matches!(installed(places, d), Installed::Yes(_)) {
                let _ = writeln!(err, "rang agent: ao {package} succeeded, but `{}` does not run", agentfile::shown(&d.check));
                return 1;
            }
        }
    }
    let values = Values { prompt: a.message.clone().map(String::into_bytes), ..places.values() };
    let mut c = match command(d, line, &values) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "rang agent start: {}: {e}", d.id);
            return 1;
        }
    };
    let _ = err.flush();
    let e = c.args(&a.rest).exec();
    let _ = writeln!(err, "rang agent: cannot start {}: {e}", agentfile::program(line).to_string_lossy());
    1
}

/// `rang agent login`: the agent's own sign-in (Claude Code's, with the Claude
/// subscription, prints an address to open in any browser and reads the code that page
/// gives), then `check`; and the first choice, if it ended well.
fn login(places: &Places, agent: &Agent, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if !std::io::stdin().is_terminal() {
        let _ = writeln!(err, "rang agent login: needs a terminal: signing in is the agent's own exchange with the person at it; nothing was done");
        return 2;
    }
    sign_in(places, agent, out, err)
}

fn sign_in(places: &Places, agent: &Agent, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let d = &agent.def;
    let Some(line) = &d.login else {
        let _ = writeln!(err, "rang agent login: {} has no `login` line: it is not signed in to from here", d.id);
        return 1;
    };
    let is_active = active(places).is_ok_and(|a| a == d.id);
    let state = installed(places, d);
    if !matches!(state, Installed::Yes(_)) {
        let _ = writeln!(err, "rang agent login: {}", report(d, &state, None, is_active, false));
        return 1;
    }
    let signed_in = command(d, line, &places.values()).and_then(|mut c| c.status().map_err(|e| e.to_string())).map(|s| s.success()).unwrap_or(false);
    let logged_in = logged_in(d, &state);
    let _ = writeln!(out, "{}", report(d, &state, logged_in, is_active, false));
    if !signed_in || logged_in == Some(false) {
        return 1;
    }
    first_choice(places, &d.id, out, err);
    0
}

/// `rang agent ask`: one prompt, read from standard input (without its last newline), to
/// an agent that answers one (`caps oneshot`); the answer is what it prints. The prompt is
/// one argument of the agent's command, or its standard input (`askin`): it is never
/// split, and nothing in it is read as anything but text. A prompt that starts with `-`
/// is refused where the command has no `--` before it (D06.4): it would be an option.
fn ask(places: &Places, agent: &Agent, a: &Args, input: &mut dyn Read, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let d = &agent.def;
    let refused = |err: &mut dyn Write, why: String| {
        let _ = writeln!(err, "rang agent ask: {why}; nothing was run");
        2
    };
    let Some(line) = d.ask.as_ref().filter(|_| d.has("oneshot")) else {
        return refused(err, format!("{} does not answer one prompt (no `oneshot` in its caps: {})", d.id, d.caps.join(" ")));
    };
    match (line.contains(&Arg::Ph(Ph::Model)), &a.model) {
        (true, None) => return refused(err, format!("{} is asked with a model: name it with --model", d.id)),
        (false, Some(_)) => return refused(err, format!("{} takes no model (its `ask` line has no {{model}})", d.id)),
        _ => {}
    }
    let mut read = Vec::new();
    if let Err(e) = input.take(MAX_PROMPT as u64 + 2).read_to_end(&mut read) {
        let _ = writeln!(err, "rang agent ask: cannot read the prompt from standard input: {e}; nothing was run");
        return 1;
    }
    let prompt = read.strip_suffix(b"\n").unwrap_or(&read);
    if prompt.is_empty() {
        return refused(err, "no prompt on standard input".to_string());
    }
    if prompt.len() > MAX_PROMPT {
        return refused(err, format!("the prompt is longer than {} KiB", MAX_PROMPT / 1024));
    }
    if prompt.contains(&0) {
        return refused(err, "the prompt has a NUL byte".to_string());
    }
    if d.askin == AskIn::Arg && prompt.starts_with(b"-") && agentfile::prompt_unguarded(line) {
        return refused(err, format!("the prompt starts with `-` and the `ask` line of {} has no `--` before {{prompt}}: it would be read as an option", d.id));
    }
    if find_program(agentfile::program(line)).is_none() {
        let is_active = active(places).is_ok_and(|a| a == d.id);
        let _ = writeln!(err, "rang agent ask: {}", report(d, &Installed::No, None, is_active, false));
        return 1;
    }
    let values = Values { prompt: Some(prompt.to_vec()), model: a.model.clone(), ..places.values() };
    let mut c = match command(d, line, &values) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "rang agent ask: {}: {e}; nothing was run", d.id);
            return 1;
        }
    };
    // On its standard input the agent reads what was read here, byte for byte.
    let fed = (d.askin == AskIn::Stdin).then_some(read);
    let _ = err.flush();
    match sub::capture_fed(&mut c, fed, MAX_ANSWER, ASK_TIME) {
        Some((true, answer)) if answer.len() <= MAX_ANSWER => {
            let _ = out.write_all(&answer);
            0
        }
        Some((true, _)) => {
            let _ = writeln!(err, "rang agent ask: the answer of {} is longer than {} KiB; it was not used", d.id, MAX_ANSWER / 1024);
            1
        }
        Some((false, _)) => {
            let _ = writeln!(err, "rang agent ask: {} failed (`{}` did not exit 0); what it printed was not used", d.id, agentfile::shown(line));
            1
        }
        None => {
            let _ = writeln!(err, "rang agent ask: {} gave no answer: `{}` could not be run, or was not done after {} s", d.id, agentfile::shown(line), ASK_TIME.as_secs());
            1
        }
    }
}

/// Whom `ao which` may turn to for a command that is in no list (D05.6 steps 6 and 7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    /// The active agent answers one prompt on this machine, at no cost: it is asked.
    Local(String),
    /// The active agent is installed and answers one prompt, but over the network, at a
    /// cost or with a model to name: it is asked only by the person (X4).
    ByThePerson(String),
    /// No agent that answers one prompt is installed.
    Nobody,
}

/// The active agent as the one to ask about a command nobody asked it about: `Local` if
/// its definition says `needs none` and `caps oneshot` without `cost`, its `ask` line
/// names no model, and its program is installed.
pub(crate) fn for_a_miss() -> Asked {
    for_a_miss_in(&Places::live())
}

fn for_a_miss_in(places: &Places) -> Asked {
    let Ok(id) = active(places) else { return Asked::Nobody };
    let Ok(Some((agent, _))) = find(places, &id) else { return Asked::Nobody };
    let d = &agent.def;
    let Some(line) = d.ask.as_ref().filter(|_| d.has("oneshot")) else { return Asked::Nobody };
    if find_program(agentfile::program(line)).is_none() {
        return Asked::Nobody;
    }
    if d.needs == Needs::None && !d.has("cost") && !line.contains(&Arg::Ph(Ph::Model)) {
        Asked::Local(id)
    } else {
        Asked::ByThePerson(id)
    }
}

/// One prompt to the agent `id`, handed over as `rang agent ask <id>` does it: the answer,
/// or the line that says why there is none. The agent runs in `/`, not in the directory
/// the person is in: nothing of a project there is the agent's to read for a question
/// the person did not ask (D06.7 point 10).
pub(crate) fn answer(id: &str, prompt: &str) -> Result<Vec<u8>, String> {
    let _ = std::env::set_current_dir("/");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    match run_in(&Places::live(), &["ask".to_string(), id.to_string()], &mut prompt.as_bytes(), &mut out, &mut err) {
        0 => Ok(out),
        _ => Err(String::from_utf8_lossy(&err).lines().next().unwrap_or("no answer").to_string()),
    }
}

/// The section of the manual page.
pub fn man() -> String {
    let mut s = String::from(".SH AGENT\n");
    s += "\\fBagent\\fR lists, chooses, checks, signs in to, starts and asks the coding agents. An agent is described by one file, \\fIid\\fR.agent: the system's are in /usr/share/\\fIproduct id\\fR/agents.d (one is shipped, \\fBclaude\\fR, Claude Code), a person's own in ~/.config/\\fIproduct id\\fR/agents.d. A file there cannot take the id of a shipped agent: it is reported and not used. Where no agent is named, the active one is meant: the one chosen with \\fBuse\\fR, Claude Code before any choice.\n";
    s += ".TP\n.B rang agent list\n";
    s += "Prints one line for each definition: the id (after a * for the active agent), the title, what the definition says of the agent (caps, needs, perm) and the file. A file that is not a definition is named on standard error as \\fIfile\\fR:\\fIline\\fR: \\fImessage\\fR, and the exit status is 1.\n";
    s += ".TP\n.B rang agent use \\fIid\\fR\n";
    s += "Makes \\fIid\\fR the active agent: the id is recorded in ~/.config/\\fIproduct id\\fR/agent, and written to /run/os/agent.state, which the status line shows, if the agent is installed and runs; \\(lqoff\\(rq is written there if it is not.\n";
    s += ".TP\n.B rang agent start \\fR[\\-\\-yes] [\\fIid\\fR] [\\-\\-message \\fItext\\fR | \\-\\- \\fIarguments\\fR...]\n";
    s += "Starts the agent. When Claude Code is not installed yet, \\(lqao claude\\-code\\(rq is run first (it installs bash with it, which the agent runs commands with): it shows the plan and asks (\\-\\-yes: do not ask; required where there is no terminal). \\-\\-message starts it with \\fItext\\fR (one argument: put it in quotes) as the first message, by the line \\(lqmessage\\(rq of its definition, which hands it over so that it is read as nothing else; an agent whose definition has no such line is not started with a message (exit status 2). What follows \\-\\- are arguments of the agent's own, a subcommand or an option too: \\(lqrang agent start \\-\\- \\-\\-version\\(rq. An agent is installed like that only where its definition names a package (\\(lqroute apk\\(rq); for any other the command to install it is printed.\n";
    s += ".TP\n.B rang agent check \\fR[\\-\\-json] [\\fIid\\fR | \\fIfile\\fR.agent]...\n";
    s += "Prints one line for each agent named, for every agent when none is: the version its own check command prints, and for Claude Code whether somebody is logged in. A \\fIfile\\fR (a name with a / in it, or one that ends in .agent) is only read: one line says that it is a definition, or what is wrong with it, as \\fIfile\\fR:\\fIline\\fR: \\fImessage\\fR on standard error. Exits 0 if every agent named is installed and runs and every file named is a definition; with nothing named, if the active agent is installed and runs and every file of the two directories is a definition. Plain \\(lqrang agent\\(rq is the same.\n";
    s += ".TP\n.B rang agent login \\fR[\\fIid\\fR]\n";
    s += "Runs the agent's own sign\\-in, on a terminal. Claude Code's is with a Claude subscription: it prints an address to open in any browser and reads the code that page shows. Then prints the line of \\fBcheck\\fR. Where no agent was chosen yet, the one that was signed in to is recorded as the active agent, as \\fBuse\\fR records it; a choice that is there stays, and so does /run/os/agent.state.\n";
    s += ".TP\n.B rang agent ask \\fR[\\-\\-model \\fIname\\fR] [\\fIid\\fR]\n";
    s += "Reads one prompt from standard input, without its last newline, hands it to the agent and prints the agent's answer. Only an agent whose definition says \\(lqcaps oneshot\\(rq is asked; any other is refused. The prompt is one argument of the agent's command, or its standard input, as the definition says: it is never split and never read by a shell. A prompt that starts with \\- is refused where the definition's command has no \\-\\- before it. \\-\\-model names the model for an agent whose command takes one (Claude Code's does). Exit status: 0 with the answer, 1 if the agent is not installed, fails or has not answered after 300 seconds, 2 if the request is refused.\n";
    s += ".PP\n";
    s += "Claude Code keeps its credentials in ~/.claude/.credentials.json (mode 600); rang never reads them. No API key is used: ANTHROPIC_API_KEY is removed from the environment of every agent, and so are WAYLAND_DISPLAY, SWAYSOCK, DBUS_SESSION_BUS_ADDRESS and SSH_AUTH_SOCK. docs/agents.md of the sources describes the file an agent is defined by.\n";
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vendor;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// The directories of one test, removed when the value is dropped: `share` for the
    /// shipped definitions, `home`, and a state file that says `off`.
    struct Dirs(PathBuf);

    impl Dirs {
        fn new(name: &str) -> Dirs {
            let dir = std::env::temp_dir().join(format!("rang-agent-{name}-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("share")).unwrap();
            std::fs::create_dir_all(dir.join("home")).unwrap();
            std::fs::write(dir.join("agent.state"), "off\n").unwrap();
            Dirs(dir)
        }

        fn places(&self) -> Places {
            let home = self.0.join("home");
            Places { shipped: self.0.join("share"), config: Some(home.join(".config").join(PRODUCT_ID)), state: self.0.join("agent.state"), home: Some(home.into_os_string()) }
        }

        fn user(&self, id: &str, text: &str) -> PathBuf {
            let dir = self.places().user_dir().unwrap();
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("{id}.agent"));
            std::fs::write(&path, text).unwrap();
            path
        }

        fn state(&self) -> String {
            std::fs::read_to_string(self.0.join("agent.state")).unwrap()
        }

        fn run(&self, v: &[&str], input: &[u8]) -> (u8, String, String) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = run_in(&self.places(), &args(v), &mut &input[..], &mut out, &mut err);
            (code, String::from_utf8_lossy(&out).into_owned(), String::from_utf8(err).unwrap())
        }
    }

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const ECHO: &str = "agent echo-agent\ntitle \"Echo\"\ncheck echo echo-agent 1\nask echo {prompt}\nneeds none\ncaps oneshot offline\nperm os\n";
    /// Prints the number of its arguments and each of them between brackets.
    const ARGV: &str = "agent argv-agent\ncheck echo argv 1\nask sh -c 'printf \"[%s]\" \"$#\" \"$@\"' sh -- {prompt}\nneeds none\ncaps oneshot\nperm os\n";
    const CAT: &str = "agent cat-agent\ncheck echo cat 1\nask cat\naskin stdin\nneeds none\ncaps oneshot\nperm os\n";
    const CHAT: &str = "agent chat-agent\ncheck echo chat 1\nstart sh\nneeds none\ncaps interactive\nperm os\n";

    // D05.6 step 6, X4: whom `ao which` asks without having been told to.
    #[test]
    fn only_a_local_agent_at_no_cost_is_asked_for_a_miss() {
        let d = Dirs::new("miss");
        let chosen = |id: &str| {
            let (code, _, err) = d.run(&["use", id], b"");
            assert_eq!(code, 0, "{err}");
            for_a_miss_in(&d.places())
        };
        // Before any choice the active agent is Claude Code: it needs the network and
        // costs something, so it is never the one, installed or not.
        assert_ne!(for_a_miss_in(&d.places()), Asked::Local("claude".to_string()));
        d.user("echo-agent", ECHO);
        assert_eq!(chosen("echo-agent"), Asked::Local("echo-agent".to_string()));
        d.user("chat-agent", CHAT);
        assert_eq!(chosen("chat-agent"), Asked::Nobody);
        d.user("net-agent", &ECHO.replace("echo-agent", "net-agent").replace("needs none", "needs net").replace("caps oneshot offline", "caps oneshot"));
        assert_eq!(chosen("net-agent"), Asked::ByThePerson("net-agent".to_string()));
        d.user("cost-agent", &ECHO.replace("echo-agent", "cost-agent").replace("caps oneshot offline", "caps oneshot cost"));
        assert_eq!(chosen("cost-agent"), Asked::ByThePerson("cost-agent".to_string()));
        d.user("model-agent", &ECHO.replace("echo-agent", "model-agent").replace("ask echo {prompt}", "ask echo {model} -- {prompt}").replace("caps oneshot offline", "caps oneshot model"));
        assert_eq!(chosen("model-agent"), Asked::ByThePerson("model-agent".to_string()));
        d.user("gone-agent", &ECHO.replace("echo-agent", "gone-agent").replace("ask echo", "ask /nonexistent/zz9"));
        assert_eq!(chosen("gone-agent"), Asked::Nobody);
        // A choice that names no definition.
        std::fs::write(d.places().config.unwrap().join("agent"), "nobody-there\n").unwrap();
        assert_eq!(for_a_miss_in(&d.places()), Asked::Nobody);
    }

    #[test]
    fn the_shipped_definition_is_what_the_code_did_and_what_ao_checks_after_the_install() {
        let d = built_in("claude").unwrap().unwrap().def;
        let v = vendor::of_package("claude-code").unwrap();
        assert_eq!(d.route, Some(("apk", v.package.to_string())));
        assert_eq!(agentfile::shown(&d.check), v.check.join(" "));
        assert_eq!(agentfile::program(&d.check), "/usr/bin/claude");
        assert_eq!(d.title, "Claude Code");
        assert_eq!(agentfile::shown(d.start.as_ref().unwrap()), "/usr/bin/claude");
        assert_eq!(agentfile::shown(d.login.as_ref().unwrap()), "/usr/bin/claude auth login --claudeai");
        // D06.4, with the program's path
        assert_eq!(agentfile::shown(d.ask.as_ref().unwrap()), "/usr/bin/claude -p {prompt} --output-format json --model {model} --max-turns 1");
        assert_eq!(d.caps, ["interactive", "oneshot", "tools", "mcp", "skills", "cost", "model"]);
        assert_eq!((d.needs, d.perm, d.askin), (Needs::Net, Perm::Own, AskIn::Arg));
        assert!(d.env.is_empty());
        assert!(LOGIN_STATE.iter().all(|(id, _)| BUILT_IN.iter().any(|(b, _)| b == id)));
        assert!(BUILT_IN.iter().any(|(id, _)| *id == DEFAULT));
    }

    #[test]
    fn verbs_take_their_own_flags_and_agents() {
        assert_eq!(parse("start", &args(&[])).unwrap(), Args::default());
        let a = parse("start", &args(&["--yes", "claude", "--", "--version", "--yes", "--"])).unwrap();
        assert_eq!(a, Args { yes: true, names: args(&["claude"]), rest: args(&["--version", "--yes", "--"]), ..Args::default() });
        assert!(parse("start", &args(&["-y"])).unwrap().yes);
        assert_eq!(parse("start", &args(&["--json"])).unwrap_err(), "unknown flag: --json");
        assert_eq!(parse("start", &args(&["--version"])).unwrap_err(), "unknown flag: --version");
        assert_eq!(parse("start", &args(&["claude", "claude"])).unwrap_err(), "one agent at most: claude");
        // the message is the next word, whatever it is
        for m in ["update", "--yes", "--", "a; b"] {
            assert_eq!(parse("start", &args(&["claude", "--message", m])).unwrap(), Args { message: Some(m.to_string()), names: args(&["claude"]), ..Args::default() });
        }
        assert_eq!(parse("start", &args(&["--message"])).unwrap_err(), "--message needs a text");
        assert_eq!(parse("start", &args(&["--message", ""])).unwrap_err(), "--message needs a text");
        assert_eq!(parse("start", &args(&["--message", "a", "--", "b"])).unwrap_err(), "--message and arguments after -- do not go together");
        assert_eq!(parse("login", &args(&["--message", "a"])).unwrap_err(), "unknown flag: --message");
        assert!(parse("check", &args(&["--json", "claude"])).unwrap().json);
        assert_eq!(parse("check", &args(&["a", "./b.agent", "c"])).unwrap().names, args(&["a", "./b.agent", "c"]));
        assert_eq!(parse("check", &args(&["--yes"])).unwrap_err(), "unknown flag: --yes");
        assert_eq!(parse("check", &args(&["--", "x"])).unwrap_err(), "unknown flag: --");
        assert_eq!(parse("login", &args(&["claude"])).unwrap().names, args(&["claude"]));
        assert_eq!(parse("login", &args(&["--json"])).unwrap_err(), "unknown flag: --json");
        assert_eq!(parse("login", &args(&["--yes"])).unwrap_err(), "unknown flag: --yes");
        assert_eq!(parse("list", &args(&["claude"])).unwrap_err(), "takes no argument: claude");
        assert_eq!(parse("list", &args(&["--json"])).unwrap_err(), "unknown flag: --json");
        assert_eq!(parse("use", &args(&[])).unwrap_err(), "which agent? (rang agent list)");
        assert_eq!(parse("use", &args(&["a", "b"])).unwrap_err(), "one agent at most: b");
        assert_eq!(parse("ask", &args(&["--model", "haiku", "claude"])).unwrap(), Args { model: Some("haiku".to_string()), names: args(&["claude"]), ..Args::default() });
        assert_eq!(parse("ask", &args(&["--model"])).unwrap_err(), "--model needs a name");
        assert_eq!(parse("ask", &args(&["--model", "--max-turns"])).unwrap_err(), "not a model's name: --max-turns");
        assert_eq!(parse("ask", &args(&["--model", "a b"])).unwrap_err(), "not a model's name: a b");
        assert_eq!(parse("ask", &args(&["--budget", "cnf"])).unwrap_err(), "unknown flag: --budget");
        assert_eq!(parse("ask", &args(&["--max-tokens", "40"])).unwrap_err(), "unknown flag: --max-tokens");
        assert_eq!(parse("check", &args(&["--model", "x"])).unwrap_err(), "unknown flag: --model");
    }

    #[test]
    fn usage_errors_exit_2_and_help_exits_0() {
        let t = Dirs::new("usage");
        let (code, out, err) = t.run(&["--help"], b"");
        assert_eq!((code, out.as_str(), err.as_str()), (0, USAGE, ""));
        let (code, out, err) = t.run(&["channel"], b"");
        assert_eq!((code, out.as_str()), (2, ""));
        assert_eq!(err, format!("rang agent: unknown subcommand: channel\n{USAGE}"));
        let (code, _, err) = t.run(&["start", "--bogus"], b"");
        assert_eq!((code, err.as_str()), (2, "rang agent start: unknown flag: --bogus\n"));
        // a name that is no agent's, for every verb that takes one; a path is not looked up
        t.user("echo-agent", ECHO);
        for verb in ["check", "start", "login", "use", "ask"] {
            for name in ["smith", "../share/claude", "Claude"] {
                if verb == "check" && name.contains('/') {
                    continue;
                }
                let (code, out, err) = t.run(&[verb, name], b"x");
                assert_eq!((code, out.as_str()), (2, ""), "{verb} {name}");
                assert_eq!(err, format!("rang agent {verb}: unknown agent: {name} (there is: claude, echo-agent)\n"));
            }
        }
        // a flag in first place belongs to `check`
        let (code, _, err) = t.run(&["--yes"], b"");
        assert_eq!((code, err.as_str()), (2, "rang agent check: unknown flag: --yes\n"));
    }

    fn claude() -> Definition {
        built_in("claude").unwrap().unwrap().def
    }

    #[test]
    fn the_report_is_one_line_in_every_state() {
        let d = claude();
        let yes = Installed::Yes("2.1.352 (Claude Code)".to_string());
        let line = |state: &Installed, logged_in: bool, json: bool| report(&d, state, Some(logged_in), true, json);
        assert_eq!(line(&yes, true, false), "claude: 2.1.352 (Claude Code); logged in");
        assert_eq!(line(&yes, false, false), "claude: 2.1.352 (Claude Code); not logged in (log in with: rang agent login)");
        assert_eq!(line(&Installed::No, false, false), "claude: not installed (install and start it with: rang agent start)");
        assert_eq!(line(&Installed::Broken, false, false), "claude: installed, but `/usr/bin/claude --version` does not run");
        assert_eq!(line(&yes, false, true), "{\"agent\":\"claude\",\"installed\":true,\"version\":\"2.1.352 (Claude Code)\",\"logged_in\":false}");
        assert_eq!(line(&yes, true, true), "{\"agent\":\"claude\",\"installed\":true,\"version\":\"2.1.352 (Claude Code)\",\"logged_in\":true}");
        assert_eq!(line(&Installed::No, false, true), "{\"agent\":\"claude\",\"installed\":false,\"version\":null,\"logged_in\":false}");
        assert_eq!(line(&Installed::Broken, false, true), "{\"agent\":\"claude\",\"installed\":false,\"version\":null,\"logged_in\":false}");
        // an agent that is not the active one is named in what the line suggests
        assert_eq!(report(&d, &Installed::No, Some(false), false, false), "claude: not installed (install and start it with: rang agent start claude)");
        assert_eq!(report(&d, &yes, Some(false), false, false), "claude: 2.1.352 (Claude Code); not logged in (log in with: rang agent login claude)");
    }

    #[test]
    fn the_report_of_an_agent_that_cannot_be_asked_who_is_signed_in_says_nothing_of_it() {
        let def = |text: &str, id: &str| agentfile::parse(text.as_bytes(), id).unwrap();
        let echo = def(ECHO, "echo-agent");
        let yes = Installed::Yes("echo-agent 1".to_string());
        assert_eq!(report(&echo, &yes, None, false, false), "echo-agent: echo-agent 1");
        assert_eq!(report(&echo, &yes, None, false, true), "{\"agent\":\"echo-agent\",\"installed\":true,\"version\":\"echo-agent 1\",\"logged_in\":null}");
        assert_eq!(report(&echo, &Installed::No, None, false, false), "echo-agent: not installed (its definition names no way to install it)");
        assert_eq!(report(&echo, &Installed::Broken, None, false, false), "echo-agent: installed, but `echo echo-agent 1` does not run");
        let routed = |route: &str| def(&format!("agent a\nroute {route}\ncheck a\nask a {{prompt}}\nneeds none\ncaps oneshot\nperm os\n"), "a");
        assert_eq!(report(&routed("mise codex"), &Installed::No, None, false, false), "a: not installed (install it with: ao mise codex)");
        assert_eq!(report(&routed("deb codex"), &Installed::No, None, false, false), "a: not installed (install it with: ao --deb codex)");
        // a package, and no `start` line to install it through
        assert_eq!(report(&routed("apk codex"), &Installed::No, None, false, false), "a: not installed (install it with: ao codex)");
    }

    #[test]
    fn a_version_line_is_one_printable_line() {
        assert_eq!(one_line(b"2.1.352 (Claude Code)\n"), "2.1.352 (Claude Code)");
        assert_eq!(one_line(b"  1.0\x1b[31m\r\nsecond line\n"), "1.0[31m");
        assert_eq!(one_line(b""), "");
        assert_eq!(one_line(&[b'a'; 200]).len(), 80);
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json_string("2.1.352 (Claude Code)"), "\"2.1.352 (Claude Code)\"");
        assert_eq!(json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }

    #[test]
    fn list_names_the_shipped_and_the_persons_agents_and_marks_the_active_one() {
        let t = Dirs::new("list");
        // nothing but what is built in
        let (code, out, err) = t.run(&["list"], b"");
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(out, "* claude: Claude Code; caps interactive oneshot tools mcp skills cost model; needs net; perm own; built into rang\n");
        // the shipped file, when it is there, is the one read
        let shipped = t.places().shipped.join("claude.agent");
        std::fs::write(&shipped, BUILT_IN[0].1.replace("\"Claude Code\"", "\"Claude Code, from the file\"")).unwrap();
        let echo = t.user("echo-agent", ECHO);
        let chat = t.user("chat-agent", CHAT);
        std::fs::write(t.places().user_dir().unwrap().join("notes.txt"), "not a definition, not read\n").unwrap();
        let (code, out, err) = t.run(&["list"], b"");
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(
            out,
            format!(
                "* claude: Claude Code, from the file; caps interactive oneshot tools mcp skills cost model; needs net; perm own; {}\n  chat-agent: chat-agent; caps interactive; needs none; perm os; {}\n  echo-agent: Echo; caps oneshot offline; needs none; perm os; {}\n",
                shipped.display(),
                chat.display(),
                echo.display()
            )
        );
    }

    #[test]
    fn a_file_that_is_no_definition_is_named_with_its_line_and_the_others_are_still_used() {
        let t = Dirs::new("badfile");
        t.user("echo-agent", ECHO);
        let bad = t.user("broken", "agent broken\ncheck echo 1\ncolour blue\n");
        let misnamed = t.user("Not_An_Id", ECHO);
        let (code, out, err) = t.run(&["list"], b"");
        assert_eq!(code, 1);
        assert_eq!(out.lines().count(), 2, "{out}");
        assert_eq!(
            err,
            format!(
                "{}:1: the file is not named <id>.agent ([a-z][a-z0-9-]*)\n{}:3: unknown key `colour` (the keys are: {})\n",
                misnamed.display(),
                bad.display(),
                agentfile::KEYS.join(" ")
            )
        );
        // check, with nothing named: the same two lines, and exit 1
        let (code, _, err2) = t.run(&["check"], b"");
        assert_eq!((code, err2.as_str()), (1, err.as_str()));
        // the agent the file was meant to define is not there; the others are
        let (code, _, err) = t.run(&["ask", "broken"], b"x");
        assert_eq!((code, err), (1, format!("{}:3: unknown key `colour` (the keys are: {})\n", bad.display(), agentfile::KEYS.join(" "))));
        assert_eq!(t.run(&["ask", "echo-agent"], b"x"), (0, "x\n".to_string(), String::new()));
    }

    #[test]
    fn a_file_of_the_persons_cannot_take_the_id_of_a_shipped_agent() {
        let t = Dirs::new("shadow");
        let mine = t.user("claude", &ECHO.replace("echo-agent", "claude"));
        let note = format!("{}:1: claude is a shipped agent: a file of yours cannot replace its definition; this file is not used\n", mine.display());
        let (code, out, err) = t.run(&["list"], b"");
        assert_eq!((code, err.as_str()), (1, note.as_str()));
        assert_eq!(out, "* claude: Claude Code; caps interactive oneshot tools mcp skills cost model; needs net; perm own; built into rang\n");
        // a verb that names the agent says so and uses the shipped definition: this one
        // needs a model, the file of the person's would not
        let (code, out, err) = t.run(&["ask", "claude"], b"x");
        assert_eq!((code, out.as_str()), (2, ""));
        assert_eq!(err, format!("{note}rang agent ask: claude is asked with a model: name it with --model; nothing was run\n"));
        // the same with the definition in the shipped directory
        std::fs::write(t.places().shipped.join("claude.agent"), BUILT_IN[0].1).unwrap();
        let (code, _, err) = t.run(&["list"], b"");
        assert_eq!((code, err.as_str()), (1, note.as_str()));
    }

    #[test]
    fn check_reads_a_file_without_running_anything_and_runs_the_check_of_an_agent() {
        let t = Dirs::new("check");
        let good = t.0.join("codex.agent");
        std::fs::write(&good, include_str!("../../docs/agents/codex.agent")).unwrap();
        let good = good.to_str().unwrap();
        let (code, out, err) = t.run(&["check", good], b"");
        assert_eq!((code, out, err.as_str()), (0, format!("{good}: a definition: codex (Codex CLI)\n"), ""));
        let (code, out, _) = t.run(&["check", "--json", good], b"");
        assert_eq!((code, out), (0, format!("{{\"file\":\"{good}\",\"agent\":\"codex\",\"title\":\"Codex CLI\"}}\n")));
        // the same text with an unknown key planted in it, and under a name that is not its id
        let planted = t.0.join("planted").join("codex.agent");
        std::fs::create_dir_all(planted.parent().unwrap()).unwrap();
        std::fs::write(&planted, include_str!("../../docs/agents/codex.agent").replacen("title ", "colour blue\ntitle ", 1)).unwrap();
        let line = include_str!("../../docs/agents/codex.agent").lines().position(|l| l.starts_with("title ")).unwrap() + 1;
        let (code, out, err) = t.run(&["check", planted.to_str().unwrap(), good], b"");
        assert_eq!((code, out), (1, format!("{good}: a definition: codex (Codex CLI)\n")));
        assert_eq!(err, format!("{}:{line}: unknown key `colour` (the keys are: {})\n", planted.display(), agentfile::KEYS.join(" ")));
        let renamed = t.0.join("other.agent");
        std::fs::write(&renamed, ECHO).unwrap();
        let (code, _, err) = t.run(&["check", renamed.to_str().unwrap()], b"");
        assert_eq!((code, err), (1, format!("{}:1: the id `echo-agent` is not the name of the file: `agent other` belongs in other.agent\n", renamed.display())));
        let (code, _, err) = t.run(&["check", "/nonexistent/x.agent"], b"");
        assert_eq!(code, 1);
        assert!(err.starts_with("/nonexistent/x.agent:1: cannot be read: "), "{err}");
        // agents: the check command is run, and its first line is the report
        t.user("echo-agent", ECHO);
        t.user("gone", "agent gone\ncheck /nonexistent/gone --version\nask /nonexistent/gone {prompt}\nneeds none\ncaps oneshot\nperm os\n");
        t.user("fails", "agent fails\ncheck false\nask false {prompt}\nneeds none\ncaps oneshot\nperm os\n");
        assert_eq!(t.run(&["check", "echo-agent"], b""), (0, "echo-agent: echo-agent 1\n".to_string(), String::new()));
        assert_eq!(t.run(&["check", "gone"], b""), (1, "gone: not installed (its definition names no way to install it)\n".to_string(), String::new()));
        assert_eq!(t.run(&["check", "fails"], b""), (1, "fails: installed, but `false` does not run\n".to_string(), String::new()));
        assert_eq!(t.run(&["check", "--json", "echo-agent"], b"").1, "{\"agent\":\"echo-agent\",\"installed\":true,\"version\":\"echo-agent 1\",\"logged_in\":null}\n");
    }

    // F112. What is started becomes this process, so a test here sees the refusals only;
    // test/agent-plugin.sh has the rest.
    #[test]
    fn a_first_message_is_refused_where_the_definition_does_not_say_how() {
        let t = Dirs::new("message");
        let ran = t.0.join("ran");
        let def = |id: &str, more: &str| format!("agent {id}\ncheck echo 1\nstart touch {}\n{more}needs none\ncaps interactive\nperm os\n", ran.display());
        t.user("old", &def("old", ""));
        assert_eq!(t.run(&["start", "old", "--message", "update"], b""), (2, String::new(), "rang agent start: the definition of old has no `message` line, which says how it takes a first message; nothing was run (rang agent start old starts it, to type there)\n".to_string()));
        t.user("bare", &def("bare", "message touch {prompt}\n"));
        assert_eq!(t.run(&["start", "bare", "--message", "-x"], b""), (2, String::new(), "rang agent start: the message starts with `-` and the `message` line of bare has no `--` before {prompt}: it would be read as an option; nothing was run\n".to_string()));
        assert!(!ran.exists());
    }

    // F111. The stub is named claude, the one that is asked whether somebody is signed in:
    // `echo auth status` ends with 0, `ls auth status` does not.
    #[test]
    fn a_login_that_ended_well_is_the_first_choice_and_never_changes_one() {
        let t = Dirs::new("login");
        let choice = t.places().config.unwrap().join("agent");
        let log_in = |check: &str, login: &str| {
            let text = format!("agent claude\ncheck {check}\n{login}\nstart sh\nneeds none\ncaps interactive\nperm os\n");
            std::fs::write(t.0.join("share/claude.agent"), text).unwrap();
            let (mut out, mut err) = (vec![], vec![]);
            let (agent, _) = find(&t.places(), "claude").unwrap().unwrap();
            let code = sign_in(&t.places(), &agent, &mut out, &mut err);
            (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        };
        // It failed, or it ended and nobody is signed in, or there is no way to: nothing is chosen.
        for (check, login) in [("echo 1", "login false"), ("ls -d /", "login true"), ("echo 1", "")] {
            assert_eq!(log_in(check, login).0, 1, "{check}, {login}");
            assert!(!choice.exists());
        }
        // It ended well: chosen, and the state file is not written.
        let chosen = "rang agent: claude is the active agent now: none was chosen before (another one: rang agent use <id>)\n";
        assert_eq!(log_in("echo 1", "login true"), (0, format!("claude: 1; logged in\n{chosen}"), String::new()));
        assert_eq!((std::fs::read_to_string(&choice).unwrap().as_str(), t.state().as_str()), ("claude\n", "off\n"));
        // A choice that is there stays, whatever it is.
        for there in ["other\n", "no id\n", ""] {
            std::fs::write(&choice, there).unwrap();
            assert_eq!(log_in("echo 1", "login true"), (0, "claude: 1; logged in\n".to_string(), String::new()));
            assert_eq!(std::fs::read_to_string(&choice).unwrap(), there);
        }
        assert_eq!(std::fs::read_dir(choice.parent().unwrap()).unwrap().count(), 1, "nothing else is left there");
    }

    #[test]
    fn use_records_the_agent_and_writes_the_state() {
        let t = Dirs::new("use");
        t.user("echo-agent", ECHO);
        t.user("gone", "agent gone\ncheck /nonexistent/gone --version\nask /nonexistent/gone {prompt}\nneeds none\ncaps oneshot\nperm os\n");
        let state = t.0.join("agent.state");
        let choice = t.places().config.unwrap().join("agent");
        assert_eq!(active(&t.places()).unwrap(), "claude");
        assert_eq!(t.state(), "off\n");

        let (code, out, err) = t.run(&["use", "echo-agent"], b"");
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(out, format!("rang agent: echo-agent is the active agent now; {} says echo-agent\n", state.display()));
        assert_eq!(t.state(), "echo-agent\n");
        assert_eq!(std::fs::read_to_string(&choice).unwrap(), "echo-agent\n");
        assert_eq!(active(&t.places()).unwrap(), "echo-agent");
        // the verbs that name no agent mean it now
        assert_eq!(t.run(&["ask"], b"who is asked\n"), (0, "who is asked\n".to_string(), String::new()));
        assert!(t.run(&["list"], b"").1.contains("\n* echo-agent: Echo;"));
        let (code, out, _) = t.run(&["check"], b"");
        assert_eq!(code, 0, "the active agent is installed: {out}");

        // an agent that is not installed is recorded, and the state says off
        let (code, out, err) = t.run(&["use", "gone"], b"");
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(out, format!("rang agent: gone is the active agent now; {} says off (gone is not installed)\n", state.display()));
        assert_eq!((t.state().as_str(), active(&t.places()).unwrap().as_str()), ("off\n", "gone"));

        // an agent that is not there changes nothing
        let (code, _, _) = t.run(&["use", "smith"], b"");
        assert_eq!((code, active(&t.places()).unwrap().as_str()), (2, "gone"));

        // no state file: the choice is recorded, and the line says there is nothing to update
        std::fs::remove_file(&state).unwrap();
        let (code, out, err) = t.run(&["use", "echo-agent"], b"");
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(out, format!("rang agent: echo-agent is the active agent now; there is no {} to say so\n", state.display()));
        assert!(!state.exists(), "the state file is the system's: never created here");
        assert_eq!(active(&t.places()).unwrap(), "echo-agent");

        // a recorded choice that is no id, or an agent that is gone, is said, not replaced
        std::fs::write(&choice, "../x\n").unwrap();
        let (code, _, err) = t.run(&["ask"], b"x");
        assert_eq!((code, err), (1, format!("rang agent ask: {}: not the id of an agent (choose one with: rang agent use <id>)\n", choice.display())));
        std::fs::write(&choice, "smith\n").unwrap();
        let (code, _, err) = t.run(&["ask"], b"x");
        assert_eq!((code, err.as_str()), (1, "rang agent ask: the active agent, smith, has no definition (there is: claude, echo-agent, gone; choose one with: rang agent use <id>)\n"));
    }

    #[test]
    fn a_prompt_is_one_argument_whatever_it_holds() {
        let t = Dirs::new("ask");
        t.user("echo-agent", ECHO);
        t.user("argv-agent", ARGV);
        t.user("cat-agent", CAT);
        let marker = t.0.join("pwned");
        let nasty = format!("it's \"two  blanks\" $(touch {m}) `touch {m}` ; touch {m} | x > {m} * ~ $HOME \\n {{prompt}} {{home}}\nsecond line", m = marker.display());
        // one argument: the command sees two, `--` and the prompt, the newline in it
        let (code, out, err) = t.run(&["ask", "argv-agent"], nasty.as_bytes());
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(out, format!("[2][--][{nasty}]"));
        // echo prints it back, and adds its newline
        assert_eq!(t.run(&["ask", "echo-agent"], nasty.as_bytes()), (0, format!("{nasty}\n"), String::new()));
        assert_eq!(t.run(&["ask", "cat-agent"], nasty.as_bytes()), (0, nasty.clone(), String::new()));
        assert!(!marker.exists(), "something in the prompt was run");
        // the last newline of standard input is not part of the prompt; any other is
        assert_eq!(t.run(&["ask", "argv-agent"], b"a b\n").1, "[2][--][a b]");
        assert_eq!(t.run(&["ask", "argv-agent"], b"a b\n\n").1, "[2][--][a b\n]");
        assert_eq!(t.run(&["ask", "argv-agent"], b" \n").1, "[2][--][ ]");
        // on standard input the agent reads what was read here, byte for byte
        assert_eq!(t.run(&["ask", "cat-agent"], b"a b\n\n").1, "a b\n\n");
        // bytes that are not text pass
        assert_eq!(t.run(&["ask", "cat-agent"], &[0xff, 0xfe, b'\n']).0, 0);
    }

    #[test]
    fn a_prompt_that_starts_with_a_dash_needs_a_double_dash_before_it() {
        let t = Dirs::new("dash");
        t.user("echo-agent", ECHO);
        t.user("argv-agent", ARGV);
        t.user("cat-agent", CAT);
        for prompt in ["-n", "--help", "-", "-rf /\n", "--\n"] {
            let (code, out, err) = t.run(&["ask", "echo-agent"], prompt.as_bytes());
            assert_eq!((code, out.as_str()), (2, ""), "{prompt:?}");
            assert_eq!(err, "rang agent ask: the prompt starts with `-` and the `ask` line of echo-agent has no `--` before {prompt}: it would be read as an option; nothing was run\n");
        }
        // after `--` it is an argument like any other; on standard input it is text
        assert_eq!(t.run(&["ask", "argv-agent"], b"-n x\n"), (0, "[2][--][-n x]".to_string(), String::new()));
        assert_eq!(t.run(&["ask", "cat-agent"], b"--help\n"), (0, "--help\n".to_string(), String::new()));
        // a dash that is not first is nothing special
        assert_eq!(t.run(&["ask", "echo-agent"], b"a -n\n"), (0, "a -n\n".to_string(), String::new()));
    }

    #[test]
    fn ask_refuses_what_it_cannot_hand_over_and_an_agent_that_does_not_answer_one_prompt() {
        let t = Dirs::new("refuse");
        t.user("echo-agent", ECHO);
        t.user("chat-agent", CHAT);
        let marker = t.0.join("ran");
        t.user("model-agent", &format!("agent model-agent\ncheck echo m 1\nask sh -c 'touch {}; echo \"$1: $2\"' sh {{model}} {{prompt}}\nneeds none\ncaps oneshot model\nperm os\n", marker.display()));
        let refused = |v: &[&str], input: &[u8], why: &str| {
            let (code, out, err) = t.run(v, input);
            assert_eq!((code, out.as_str()), (2, ""), "{v:?}");
            assert_eq!(err, format!("rang agent ask: {why}; nothing was run\n"));
        };
        refused(&["ask", "chat-agent"], b"x", "chat-agent does not answer one prompt (no `oneshot` in its caps: interactive)");
        refused(&["ask", "echo-agent"], b"", "no prompt on standard input");
        refused(&["ask", "echo-agent"], b"\n", "no prompt on standard input");
        refused(&["ask", "echo-agent"], b"a\0b", "the prompt has a NUL byte");
        refused(&["ask", "echo-agent"], &vec![b'x'; MAX_PROMPT + 1], "the prompt is longer than 64 KiB");
        refused(&["ask", "model-agent"], b"x", "model-agent is asked with a model: name it with --model");
        refused(&["ask", "--model", "small", "echo-agent"], b"x", "echo-agent takes no model (its `ask` line has no {model})");
        assert!(!marker.exists());
        assert_eq!(t.run(&["ask", "--model", "small", "model-agent"], b"x y"), (0, "small: x y\n".to_string(), String::new()));
        assert!(marker.exists());
        // the longest prompt there is passes as one argument
        let (code, out, _) = t.run(&["ask", "echo-agent"], &vec![b'x'; MAX_PROMPT]);
        assert_eq!((code, out.len()), (0, MAX_PROMPT + 1));
        // the active agent, when it is one that is not asked
        assert_eq!(t.run(&["use", "chat-agent"], b"").0, 0);
        refused(&["ask"], b"x", "chat-agent does not answer one prompt (no `oneshot` in its caps: interactive)");
    }

    #[test]
    fn ask_says_when_the_agent_is_not_there_or_fails() {
        let t = Dirs::new("fail");
        t.user("gone", "agent gone\nroute mise gone\ncheck /nonexistent/gone --version\nask /nonexistent/gone {prompt}\nneeds none\ncaps oneshot\nperm os\n");
        t.user("fails", "agent fails\ncheck echo 1\nask sh -c 'echo half an answer; exit 3' sh {prompt}\nneeds none\ncaps oneshot\nperm os\n");
        t.user("loud", &format!("agent loud\ncheck echo 1\nask head -c {} /dev/zero\naskin stdin\nneeds none\ncaps oneshot\nperm os\n", MAX_ANSWER + 1));
        assert_eq!(t.run(&["ask", "gone"], b"x"), (1, String::new(), "rang agent ask: gone: not installed (install it with: ao mise gone)\n".to_string()));
        assert_eq!(
            t.run(&["ask", "fails"], b"x"),
            (1, String::new(), "rang agent ask: fails failed (`sh -c echo half an answer; exit 3 sh {prompt}` did not exit 0); what it printed was not used\n".to_string())
        );
        assert_eq!(t.run(&["ask", "loud"], b"x"), (1, String::new(), "rang agent ask: the answer of loud is longer than 1024 KiB; it was not used\n".to_string()));
    }

    #[test]
    fn an_agent_gets_the_variables_of_its_definition_and_not_those_of_the_session() {
        let t = Dirs::new("env");
        let d = agentfile::parse(b"agent a\ncheck a\nask a {prompt}\nenv A_HOME={home}/.a\nenv A_PROMPT=<{prompt}>\nneeds none\ncaps oneshot\nperm os\n", "a").unwrap();
        let places = t.places();
        let env = |c: &Command| -> Vec<(String, Option<String>)> {
            let mut v: Vec<_> = c.get_envs().map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned()))).collect();
            v.sort();
            v
        };
        let scrubbed = || agentfile::SCRUBBED.iter().map(|n| (n.to_string(), None));
        // without a prompt (check, login, start): the variable made of it is not set
        let c = command(&d, &d.check, &places.values()).unwrap();
        let mut want: Vec<(String, Option<String>)> = scrubbed().chain([("A_HOME".to_string(), Some(format!("{}/.a", places.home.as_ref().unwrap().to_string_lossy())))]).collect();
        want.sort();
        assert_eq!(env(&c), want);
        // with one (ask)
        let v = Values { prompt: Some(b"p q".to_vec()), ..places.values() };
        let c = command(&d, d.ask.as_ref().unwrap(), &v).unwrap();
        want.push(("A_PROMPT".to_string(), Some("<p q>".to_string())));
        want.sort();
        assert_eq!(env(&c), want);
        assert_eq!(c.get_args().collect::<Vec<_>>(), ["p q"]);
        assert!(agentfile::SCRUBBED.contains(&"ANTHROPIC_API_KEY"));
        // and it is what the program sees
        t.user("env-agent", "agent env-agent\ncheck echo 1\nask sh -c 'echo \"$A_PROMPT|${A_HOME##*/}|${1}\"' sh {project}\nenv A_HOME={home}/.a\nenv A_PROMPT=<{prompt}>\nneeds none\ncaps oneshot\nperm os\n");
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(t.run(&["ask", "env-agent"], b"p  q"), (0, format!("<p  q>|.a|{}\n", cwd.display()), String::new()));
    }

    #[test]
    fn a_program_is_found_as_it_would_be_run() {
        assert_eq!(find_program(OsStr::new("/bin/sh")), Some(PathBuf::from("/bin/sh")));
        assert_eq!(find_program(OsStr::new("/nonexistent/sh")), None);
        assert!(find_program(OsStr::new("sh")).is_some_and(|p| p.is_absolute() && p.ends_with("sh")));
        assert_eq!(find_program(OsStr::new("no-such-program-of-this-test")), None);
    }

    #[test]
    fn the_manual_names_every_verb_and_every_variable_taken_out() {
        let man = man();
        for verb in ["list", "use", "start", "check", "login", "ask"] {
            assert!(man.contains(&format!(".B rang agent {verb}")), "{verb}");
            assert!(USAGE.contains(&format!("rang agent {verb}")) || verb == "check", "{verb}");
        }
        for name in agentfile::SCRUBBED {
            assert!(man.contains(name), "{name}");
        }
        assert!(man.contains(&format!("{} seconds", ASK_TIME.as_secs())));
        assert!(!man.contains(PRODUCT_ID), "the manual page is the same for every product id");
    }
}
