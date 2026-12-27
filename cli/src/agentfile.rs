//! The `.agent` file: one agent described by lines (T06.8; D06.4 of plan/design/06-agent.md).
//!
//! ```text
//! agent   codex                       # the id, [a-z][a-z0-9-]*: the file is <id>.agent
//! title   "Codex CLI"
//! route   mise codex                  # how `ao` installs it: apk | deb | mise, and the target
//! check   codex --version             # exit 0 = installed and usable; one line on stdout
//! login   codex login                 # run on the terminal
//! start   codex                       # the interactive session
//! message codex -- {prompt}           # that session, begun with a first message
//! ask     codex exec -- {prompt}      # one-shot: the answer on stdout, exit 0
//! askin   arg                         # how the prompt gets there: arg (the default) | stdin
//! context AGENTS.md                   # the file the agent reads its instructions from
//! env     CODEX_HOME={home}/.codex    # one variable more in the agent's environment
//! needs   net                         # net | none
//! caps    interactive oneshot tools   # of: interactive oneshot tools mcp skills offline cost model
//! perm    own                         # own = its own approvals | os = the OS broker only
//! ```
//!
//! The lexical rules are those of the views and commands files (plan/views-spec.md,
//! "Lexical rules"; `lex_line` and `scan` of views/view-core/src/parse.rs): a line is split
//! into words at whitespace; `'...'` is literal; in `"..."` only `\"` and `\\` are escapes;
//! quotes only group; a `#` at the start of a word begins a comment; nothing else is ever
//! interpreted, and no shell is involved anywhere. `{name}` is a placeholder, `{{` and `}}`
//! are literal braces. The two functions are mirrored here, not shared: this crate has no
//! dependency, and view-core's lexer is part of its parser (`Word`, `Part`, `Diag`). The
//! tests below run the cases of view-core's own lexer tests.
//!
//! What is stricter here than in a view:
//! - a placeholder in a command line (`check`, `login`, `start`, `message`, `ask`) is a whole
//!   word, so a value is one argv element and never part of one; in an `env` value it may
//!   stand anywhere. One exception: `message` may have `" {prompt}"`, the text after one
//!   blank, for an agent that takes a message of one word for a subcommand even after `--`;
//! - only four placeholders exist, each only where it has a value: `{home}` in the five
//!   command lines and in `env`, `{project}` in `start`, `message`, `ask` and `env`,
//!   `{prompt}` in `message`, `ask` and `env`, `{model}` in `ask`. Anything else of the form `{name}` is an error,
//!   not literal text, and no other line takes a placeholder;
//! - every key but `env` is given once; `agent`, `check`, `needs`, `caps` and `perm` are
//!   required; `caps interactive` and a `start` line go together, as do `caps oneshot` and
//!   an `ask` line; a `message` line needs a `start` line and has `{prompt}`.
//!
//! The first thing wrong is the error: a line number and one line of text.
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

/// The keys, in the order the design lists them.
pub const KEYS: [&str; 14] = ["agent", "title", "route", "check", "login", "start", "message", "ask", "askin", "context", "env", "needs", "caps", "perm"];
/// The closed set of `caps`.
pub const CAPS: [&str; 8] = ["interactive", "oneshot", "tools", "mcp", "skills", "offline", "cost", "model"];
/// The routes of `ao` that install something (D05.6).
pub const ROUTES: [&str; 3] = ["apk", "deb", "mise"];
/// Taken out of the environment of everything an agent is started with (D06.7 point 7,
/// D08.5, D06.2). An `env` line may not put one of them back.
pub const SCRUBBED: [&str; 5] = ["WAYLAND_DISPLAY", "SWAYSOCK", "DBUS_SESSION_BUS_ADDRESS", "SSH_AUTH_SOCK", "ANTHROPIC_API_KEY"];
/// A definition is a few hundred bytes; more than this is not one.
pub const MAX_FILE: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ph {
    Home,
    Project,
    Prompt,
    Model,
}

impl Ph {
    fn of(name: &str) -> Option<Ph> {
        match name {
            "home" => Some(Ph::Home),
            "project" => Some(Ph::Project),
            "prompt" => Some(Ph::Prompt),
            "model" => Some(Ph::Model),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Ph::Home => "home",
            Ph::Project => "project",
            Ph::Prompt => "prompt",
            Ph::Model => "model",
        }
    }
}

/// One word of a command line: literal text, or one placeholder and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    Lit(String),
    Ph(Ph),
    /// `" {prompt}"`: the prompt after a blank. No program has a subcommand or an option
    /// that begins with one.
    BlankPrompt,
}

/// A piece of an `env` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Lit(String),
    Ph(Ph),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskIn {
    Arg,
    Stdin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    Net,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Perm {
    Own,
    Os,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub id: String,
    /// The line of the `agent` statement.
    pub id_line: usize,
    /// The `title` line, or the id.
    pub title: String,
    /// The route of `ao` and its target.
    pub route: Option<(&'static str, String)>,
    pub check: Vec<Arg>,
    pub login: Option<Vec<Arg>>,
    pub start: Option<Vec<Arg>>,
    /// `start` with a first message, `{prompt}`.
    pub message: Option<Vec<Arg>>,
    pub ask: Option<Vec<Arg>>,
    pub askin: AskIn,
    pub context: Option<String>,
    pub env: Vec<(String, Vec<Piece>)>,
    pub needs: Needs,
    pub caps: Vec<&'static str>,
    pub perm: Perm,
}

impl Definition {
    pub fn has(&self, cap: &str) -> bool {
        self.caps.contains(&cap)
    }
}

/// What is wrong with a file: the line, and one line of text. Printed as `file:line: text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub msg: String,
}

fn err<T>(line: usize, msg: impl Into<String>) -> Result<T, Error> {
    Err(Error { line, msg: msg.into() })
}

/// One word of a line, quotes taken off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub quoted: bool,
}

/// A line as words. The rules of view-core's `lex_line`: quotes only group (`'...'`
/// literal; `"..."` with `\"` and `\\`), and a `#` at the start of a word begins a comment.
pub fn lex_line(line: &str) -> Result<Vec<Word>, String> {
    let c: Vec<char> = line.chars().collect();
    let (mut out, mut i) = (vec![], 0);
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        if c[i] == '#' {
            break;
        }
        let (mut text, mut quoted) = (String::new(), false);
        while i < c.len() && !c[i].is_whitespace() {
            match c[i] {
                q @ ('\'' | '"') => {
                    quoted = true;
                    i += 1;
                    loop {
                        if i >= c.len() {
                            return Err(format!("unterminated {q}"));
                        }
                        if c[i] == q {
                            i += 1;
                            break;
                        }
                        if q == '"' && c[i] == '\\' && matches!(c.get(i + 1), Some('"' | '\\')) {
                            i += 1;
                        }
                        text.push(c[i]);
                        i += 1;
                    }
                }
                ch => {
                    text.push(ch);
                    i += 1;
                }
            }
        }
        out.push(Word { text, quoted });
    }
    Ok(out)
}

/// A part of a word: literal text, or what is written between `{` and `}` when that has
/// the form of a placeholder in a view (`{id}`, `{id.field}`, either with a `!` before
/// the `}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Lit(String),
    Braced(String),
}

fn ident_at(c: &[char], mut i: usize) -> Option<usize> {
    if !matches!(c.get(i), Some('a'..='z')) {
        return None;
    }
    while matches!(c.get(i), Some('a'..='z' | '0'..='9' | '_')) {
        i += 1;
    }
    Some(i)
}

/// A word's text as literal parts and placeholders. The rules of view-core's `scan`: `{{`
/// and `}}` are literal braces; any `{` that does not begin a placeholder stays literal.
pub fn scan(text: &str) -> Vec<Part> {
    let c: Vec<char> = text.chars().collect();
    let (mut parts, mut lit, mut i) = (vec![], String::new(), 0);
    while i < c.len() {
        let two = c.get(i + 1);
        if c[i] == '{' && two == Some(&'{') || c[i] == '}' && two == Some(&'}') {
            lit.push(c[i]);
            i += 2;
            continue;
        }
        if c[i] == '{' {
            if let Some(mut j) = ident_at(&c, i + 1) {
                if c.get(j) == Some(&'.') {
                    if let Some(k) = ident_at(&c, j + 1) {
                        j = k;
                    }
                }
                if c.get(j) == Some(&'!') {
                    j += 1;
                }
                if c.get(j) == Some(&'}') {
                    if !lit.is_empty() {
                        parts.push(Part::Lit(std::mem::take(&mut lit)));
                    }
                    parts.push(Part::Braced(c[i + 1..j].iter().collect()));
                    i = j + 1;
                    continue;
                }
            }
        }
        lit.push(c[i]);
        i += 1;
    }
    if !lit.is_empty() {
        parts.push(Part::Lit(lit));
    }
    parts
}

pub fn is_id(s: &str) -> bool {
    let mut c = s.chars();
    s.len() <= 32 && matches!(c.next(), Some('a'..='z')) && c.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
}

/// The placeholder `name` stands for, if `key` may have it.
fn placeholder(ln: usize, key: &str, name: &str) -> Result<Ph, Error> {
    let allowed: &[Ph] = match key {
        "check" | "login" => &[Ph::Home],
        "start" => &[Ph::Home, Ph::Project],
        "message" => &[Ph::Home, Ph::Project, Ph::Prompt],
        "ask" => &[Ph::Home, Ph::Project, Ph::Prompt, Ph::Model],
        "env" => &[Ph::Home, Ph::Project, Ph::Prompt],
        _ => &[],
    };
    let list = || allowed.iter().map(|p| format!("{{{}}}", p.name())).collect::<Vec<_>>().join(" ");
    match Ph::of(name) {
        _ if allowed.is_empty() => err(ln, format!("`{key}` takes no placeholder: {{{name}}}")),
        Some(p) if allowed.contains(&p) => Ok(p),
        Some(_) => err(ln, format!("{{{name}}} has no value in `{key}` (it takes {})", list())),
        None => err(ln, format!("unknown placeholder {{{name}}} (`{key}` takes {})", list())),
    }
}

/// A word that is not a command's: its text, which may hold nothing shaped like a placeholder.
fn plain(ln: usize, key: &str, w: &Word) -> Result<String, Error> {
    for p in scan(&w.text) {
        if let Part::Braced(name) = p {
            placeholder(ln, key, &name)?;
        }
    }
    Ok(w.text.clone())
}

/// The words of a `check`, `login`, `start`, `message` or `ask` line as a command.
fn command(ln: usize, key: &str, words: &[Word]) -> Result<Vec<Arg>, Error> {
    if words.is_empty() {
        return err(ln, format!("`{key}` needs a command"));
    }
    let mut argv = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let parts = scan(&w.text);
        let arg = match parts.as_slice() {
            [] => Arg::Lit(String::new()),
            [Part::Lit(l)] => Arg::Lit(l.clone()),
            [Part::Braced(name)] => Arg::Ph(placeholder(ln, key, name)?),
            [Part::Lit(blank), Part::Braced(name)] if key == "message" && blank == " " && name == Ph::Prompt.name() => Arg::BlankPrompt,
            // Literal text never comes in two parts: one of several parts is a placeholder.
            several => {
                let name = several.iter().find_map(|p| if let Part::Braced(n) = p { Some(n.as_str()) } else { None }).unwrap_or("");
                placeholder(ln, key, name)?;
                return err(ln, format!("{{{name}}} must be a word of its own in `{key}`: a value is one argument, never a part of one"));
            }
        };
        if i == 0 {
            match &arg {
                Arg::Ph(_) | Arg::BlankPrompt => return err(ln, "the command's name cannot be a placeholder"),
                Arg::Lit(l) if l.is_empty() || l.starts_with('-') => return err(ln, format!("`{key}` needs a command's name first")),
                Arg::Lit(_) => {}
            }
        }
        argv.push(arg);
    }
    for p in [Ph::Prompt, Ph::Model] {
        if argv.iter().filter(|a| **a == Arg::Ph(p) || p == Ph::Prompt && **a == Arg::BlankPrompt).count() > 1 {
            return err(ln, format!("{{{}}} is given twice", p.name()));
        }
    }
    Ok(argv)
}

fn one<'a>(ln: usize, key: &str, what: &str, words: &'a [Word]) -> Result<&'a Word, Error> {
    match words {
        [w] => Ok(w),
        [] => err(ln, format!("`{key}` needs {what}")),
        _ => err(ln, format!("`{key}` takes {what} and nothing else (quote a value that has blanks)")),
    }
}

fn choice<T: Copy>(ln: usize, key: &str, words: &[Word], set: &[(&str, T)]) -> Result<T, Error> {
    let names = set.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(" | ");
    let w = one(ln, key, &format!("one of: {names}"), words)?;
    match set.iter().find(|(n, _)| *n == w.text && !w.quoted) {
        Some((_, v)) => Ok(*v),
        None => err(ln, format!("`{key}` is one of: {names}; not `{}`", w.text)),
    }
}

/// The text of a file as a definition. `name` is the file's name without `.agent`: the id
/// the file must give.
pub fn parse(text: &[u8], name: &str) -> Result<Definition, Error> {
    if text.len() > MAX_FILE {
        return err(1, format!("longer than {} KiB: not an agent definition", MAX_FILE / 1024));
    }
    let text = match std::str::from_utf8(text) {
        Ok(t) => t,
        Err(e) => {
            let ln = text[..e.valid_up_to()].iter().filter(|b| **b == b'\n').count() + 1;
            return err(ln, "not UTF-8");
        }
    };
    let mut seen: Vec<(&str, usize)> = Vec::new();
    let line_of = |seen: &[(&str, usize)], key: &str| seen.iter().find(|(k, _)| *k == key).map(|(_, l)| *l);
    let (mut id, mut title, mut route) = (None, None, None);
    let (mut check, mut login, mut start, mut message, mut ask) = (None, None, None, None, None);
    let (mut askin, mut context, mut env) = (None, None, Vec::<(String, Vec<Piece>)>::new());
    let (mut needs, mut caps, mut perm) = (None, None, None);
    for (n, line) in text.lines().enumerate() {
        let ln = n + 1;
        if line.chars().any(|c| c.is_control() && c != '\t') {
            return err(ln, "a control character");
        }
        let words = lex_line(line).or_else(|m| err(ln, m))?;
        let Some((kw, rest)) = words.split_first() else { continue };
        let Some(key) = KEYS.iter().copied().find(|k| *k == kw.text && !kw.quoted) else {
            let shown: String = kw.text.chars().take(40).collect();
            return err(ln, format!("unknown key `{shown}` (the keys are: {})", KEYS.join(" ")));
        };
        if key != "env" {
            if let Some(first) = line_of(&seen, key) {
                return err(ln, format!("`{key}` is given twice (first on line {first})"));
            }
        }
        if key != "agent" && id.is_none() {
            return err(ln, "the first line must be `agent <id>`");
        }
        seen.push((key, ln));
        match key {
            "agent" => {
                let w = one(ln, key, "the id", rest)?;
                if w.quoted || !is_id(&w.text) {
                    return err(ln, "the id is [a-z][a-z0-9-]*, 32 characters at most");
                }
                if w.text != name {
                    return err(ln, format!("the id `{}` is not the name of the file: `agent {name}` belongs in {name}.agent", w.text));
                }
                id = Some(w.text.clone());
            }
            "title" => {
                let t = plain(ln, key, one(ln, key, "one quoted title", rest)?)?;
                if t.trim().is_empty() || t.chars().count() > 60 {
                    return err(ln, "the title is 1 to 60 characters");
                }
                title = Some(t);
            }
            "route" => {
                let [r, target] = rest else {
                    return err(ln, format!("`route` takes a route ({}) and its target", ROUTES.join(" | ")));
                };
                let Some(r) = ROUTES.iter().copied().find(|x| *x == r.text && !r.quoted) else {
                    return err(ln, format!("the route is one of: {}; not `{}`", ROUTES.join(" | "), r.text));
                };
                let t = plain(ln, key, target)?;
                let mut c = t.chars();
                let named = matches!(c.next(), Some(f) if f.is_ascii_alphanumeric()) && c.all(|c| c.is_ascii_alphanumeric() || "._+@:-".contains(c));
                if !named || t.len() > 80 {
                    return err(ln, format!("`{t}` is not a target of `ao` (letters, digits and ._+@:- after a letter or digit)"));
                }
                route = Some((r, t));
            }
            "check" => check = Some(command(ln, key, rest)?),
            "login" => login = Some(command(ln, key, rest)?),
            "start" => start = Some(command(ln, key, rest)?),
            "message" => message = Some(command(ln, key, rest)?),
            "ask" => ask = Some(command(ln, key, rest)?),
            "askin" => askin = Some(choice(ln, key, rest, &[("arg", AskIn::Arg), ("stdin", AskIn::Stdin)])?),
            "context" => {
                let c = plain(ln, key, one(ln, key, "one file name", rest)?)?;
                let named = !c.is_empty() && c.len() <= 64 && !c.starts_with(['.', '-']) && c.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
                if !named {
                    return err(ln, format!("`{c}` is not a file name (letters, digits and ._- , no directory)"));
                }
                context = Some(c);
            }
            "env" => {
                let w = one(ln, key, "NAME=value", rest)?;
                let Some((var, value)) = w.text.split_once('=') else {
                    return err(ln, "`env` takes NAME=value");
                };
                let mut c = var.chars();
                if !(matches!(c.next(), Some(f) if f.is_ascii_alphabetic() || f == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_')) {
                    return err(ln, format!("`{var}` is not a variable's name ([A-Za-z_][A-Za-z0-9_]*)"));
                }
                if SCRUBBED.contains(&var) {
                    return err(ln, format!("{var} is taken out of every agent's environment; a definition cannot set it"));
                }
                if env.iter().any(|(v, _)| v == var) {
                    return err(ln, format!("{var} is set twice"));
                }
                let mut pieces = Vec::new();
                for p in scan(value) {
                    pieces.push(match p {
                        Part::Lit(l) => Piece::Lit(l),
                        Part::Braced(name) => Piece::Ph(placeholder(ln, key, &name)?),
                    });
                }
                env.push((var.to_string(), pieces));
            }
            "needs" => needs = Some(choice(ln, key, rest, &[("net", Needs::Net), ("none", Needs::None)])?),
            "caps" => {
                let mut list: Vec<&'static str> = Vec::new();
                for w in rest {
                    let Some(cap) = CAPS.iter().copied().find(|c| *c == w.text && !w.quoted) else {
                        return err(ln, format!("unknown capability `{}` (the set is: {})", w.text, CAPS.join(" ")));
                    };
                    if list.contains(&cap) {
                        return err(ln, format!("`{cap}` is given twice"));
                    }
                    list.push(cap);
                }
                if list.is_empty() {
                    return err(ln, format!("`caps` needs at least one of: {}", CAPS.join(" ")));
                }
                caps = Some(list);
            }
            _ => perm = Some(choice(ln, key, rest, &[("own", Perm::Own), ("os", Perm::Os)])?),
        }
    }
    let Some(id) = id else {
        return err(1, format!("no `agent {name}` line"));
    };
    let id_line = line_of(&seen, "agent").unwrap_or(1);
    let missing = |key: &str| Error { line: id_line, msg: format!("no `{key}` line: {id} needs one") };
    let check = check.ok_or_else(|| missing("check"))?;
    let needs = needs.ok_or_else(|| missing("needs"))?;
    let caps = caps.ok_or_else(|| missing("caps"))?;
    let perm = perm.ok_or_else(|| missing("perm"))?;
    let at = |key: &str| line_of(&seen, key).unwrap_or(id_line);
    for (cap, key, line) in [("interactive", "start", &start), ("oneshot", "ask", &ask)] {
        match (caps.contains(&cap), line.is_some()) {
            (true, false) => return err(at("caps"), format!("`caps {cap}` and no `{key}` line")),
            (false, true) => return err(at(key), format!("`{key}` and no `{cap}` in `caps`")),
            _ => {}
        }
    }
    if let Some(m) = &message {
        if start.is_none() {
            return err(at("message"), "`message` without a `start` line");
        }
        if !m.iter().any(|a| matches!(a, Arg::Ph(Ph::Prompt) | Arg::BlankPrompt)) {
            return err(at("message"), "`message` has no {prompt}");
        }
    }
    if caps.contains(&"offline") && needs == Needs::Net {
        return err(at("caps"), "`caps offline` and `needs net` contradict each other");
    }
    let in_ask = |p: Ph| ask.as_ref().is_some_and(|a| a.contains(&Arg::Ph(p)));
    let in_env = |p: Ph| env.iter().any(|(_, v)| v.contains(&Piece::Ph(p)));
    if in_ask(Ph::Model) && !caps.contains(&"model") {
        return err(at("ask"), "{model} in `ask` and no `model` in `caps`");
    }
    match (&ask, askin) {
        (None, Some(_)) => return err(at("askin"), "`askin` without an `ask` line"),
        (None, None) if in_env(Ph::Prompt) && message.is_none() => return err(at("env"), "{prompt} in `env` without an `ask` or a `message` line"),
        (Some(_), Some(AskIn::Stdin)) if in_ask(Ph::Prompt) => {
            return err(at("ask"), "`askin stdin` and {prompt} in `ask`: the prompt goes one way");
        }
        (Some(_), None | Some(AskIn::Arg)) if !in_ask(Ph::Prompt) && !in_env(Ph::Prompt) => {
            return err(at("ask"), "`ask` has no {prompt} (or say `askin stdin`)");
        }
        _ => {}
    }
    Ok(Definition {
        title: title.unwrap_or_else(|| id.clone()),
        id,
        id_line,
        route,
        check,
        login,
        start,
        message,
        ask,
        askin: askin.unwrap_or(AskIn::Arg),
        context,
        env,
        needs,
        caps,
        perm,
    })
}

/// The values of the placeholders, where there are any.
#[derive(Debug, Default, Clone)]
pub struct Values {
    pub home: Option<OsString>,
    pub project: Option<OsString>,
    pub prompt: Option<Vec<u8>>,
    pub model: Option<String>,
}

impl Values {
    fn of(&self, p: Ph) -> Result<OsString, String> {
        let v = match p {
            Ph::Home => self.home.clone(),
            Ph::Project => self.project.clone(),
            Ph::Prompt => self.prompt.clone().map(OsString::from_vec),
            Ph::Model => self.model.clone().map(OsString::from),
        };
        v.ok_or_else(|| format!("{{{}}} has no value", p.name()))
    }
}

/// A command line with its values: one element for each word, in the same order. A value
/// is put in as it is - never split, never read as anything but one argument.
pub fn argv(template: &[Arg], v: &Values) -> Result<Vec<OsString>, String> {
    template
        .iter()
        .map(|a| match a {
            Arg::Lit(l) => Ok(OsString::from(l)),
            Arg::Ph(p) => v.of(*p),
            Arg::BlankPrompt => v.of(Ph::Prompt).map(|p| {
                let mut word = OsString::from(" ");
                word.push(p);
                word
            }),
        })
        .collect()
}

/// The value of an `env` line.
pub fn env_value(pieces: &[Piece], v: &Values) -> Result<OsString, String> {
    let mut out = Vec::new();
    for p in pieces {
        match p {
            Piece::Lit(l) => out.extend_from_slice(l.as_bytes()),
            Piece::Ph(p) => out.extend_from_slice(v.of(*p)?.as_bytes()),
        }
    }
    Ok(OsString::from_vec(out))
}

/// True if a prompt that starts with `-` could be read as an option of the `ask` or `message` command:
/// `{prompt}` is a word of it and no `--` word stands before it (D06.4).
pub fn prompt_unguarded(line: &[Arg]) -> bool {
    match line.iter().position(|a| *a == Arg::Ph(Ph::Prompt)) {
        Some(at) => !line[..at].contains(&Arg::Lit("--".to_string())),
        None => false,
    }
}

/// A command line as text, for a message: the words with blanks between them.
pub fn shown(template: &[Arg]) -> String {
    let words: Vec<String> = template
        .iter()
        .map(|a| match a {
            Arg::Lit(l) => l.clone(),
            Arg::Ph(p) => format!("{{{}}}", p.name()),
            Arg::BlankPrompt => "\" {prompt}\"".to_string(),
        })
        .collect();
    words.join(" ")
}

/// The first word of a command line: its program. A parsed line always has one.
pub fn program(template: &[Arg]) -> &OsStr {
    match template.first() {
        Some(Arg::Lit(l)) => OsStr::new(l),
        _ => OsStr::new(""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODEX: &str = "agent codex\ntitle \"Codex CLI\"\nroute mise codex\ncheck codex --version\nlogin codex login\nstart codex\nask codex exec -- {prompt}\naskin arg\ncontext AGENTS.md\nenv CODEX_HOME={home}/.codex\nneeds net\ncaps interactive oneshot tools\nperm own\n";

    fn ok(text: &str, name: &str) -> Definition {
        parse(text.as_bytes(), name).unwrap_or_else(|e| panic!("line {}: {}", e.line, e.msg))
    }

    /// The error of `text`, as `line: message`.
    fn bad(text: &str, name: &str) -> String {
        let e = parse(text.as_bytes(), name).expect_err("the file was accepted");
        assert!(!e.msg.contains('\n'), "one line: {:?}", e.msg);
        format!("{}: {}", e.line, e.msg)
    }

    /// CODEX with the line that starts with `key` replaced (or taken out, with "").
    fn with(key: &str, line: &str) -> String {
        let mut out = String::new();
        for l in CODEX.lines() {
            if l.split(' ').next() == Some(key) {
                if !line.is_empty() {
                    out += line;
                    out += "\n";
                }
            } else {
                out += l;
                out += "\n";
            }
        }
        assert_ne!(out, CODEX, "nothing replaced for {key}");
        out
    }

    fn words(l: &str) -> Vec<String> {
        lex_line(l).unwrap().into_iter().map(|w| w.text).collect()
    }

    fn lit(s: &str) -> Arg {
        Arg::Lit(s.to_string())
    }

    // The cases of `quoting_rules` in views/view-core/src/parse.rs, one for one.
    #[test]
    fn the_quoting_rules_are_those_of_a_view() {
        assert_eq!(words(r#"a 'b c' "d \"e\" \\ \n" f'g h'i"#), ["a", "b c", "d \"e\" \\ \\n", "fg hi"]);
        assert_eq!(words("a # comment 'x"), ["a"]);
        assert_eq!(words("a#b '#c'"), ["a#b", "#c"]);
        assert_eq!(words("x; y && z $(w) `v` > f"), ["x;", "y", "&&", "z", "$(w)", "`v`", ">", "f"]);
        assert!(lex_line("a 'b").is_err());
        // and what the views specification says beyond those cases
        assert_eq!(words("~ $HOME * a\\ b"), ["~", "$HOME", "*", "a\\", "b"]);
        assert_eq!(words("  \t "), Vec::<String>::new());
        assert_eq!(lex_line("a \"b").unwrap_err(), "unterminated \"");
        assert!(lex_line("'' x").unwrap()[0].quoted);
    }

    // The cases of `raw_placeholder_grammar` in views/view-core/src/parse.rs: what is a
    // placeholder to a view is found here too (and then refused, unless it is one of ours).
    #[test]
    fn what_has_the_form_of_a_placeholder_is_what_a_view_takes_for_one() {
        let ph = |t: &str| -> Vec<String> {
            scan(t).into_iter().filter_map(|p| if let Part::Braced(n) = p { Some(n) } else { None }).collect()
        };
        assert_eq!(ph("{x}"), ["x"]);
        assert_eq!(ph("{x!}"), ["x!"]);
        assert_eq!(ph("{t.a!}"), ["t.a!"]);
        assert_eq!(ph("a{t.a!}b{y}"), ["t.a!", "y"]);
        for t in ["{!x}", "{x!!}", "{x !}", "{x.!}", "{x!.f}", "{{x!}}", "{}", "{X}", "{1}", "{ x }", "{", "}"] {
            assert!(ph(t).is_empty(), "{t}");
        }
        // `braces_escape` of views/view-core/src/expand.rs
        assert_eq!(scan("{{reti.ssid}}"), [Part::Lit("{reti.ssid}".to_string())]);
        assert_eq!(scan("{{ x }}"), [Part::Lit("{ x }".to_string())]);
    }

    #[test]
    fn every_line_of_the_design_is_read() {
        let d = ok(CODEX, "codex");
        assert_eq!((d.id.as_str(), d.id_line, d.title.as_str()), ("codex", 1, "Codex CLI"));
        assert_eq!(d.route, Some(("mise", "codex".to_string())));
        assert_eq!(d.check, [lit("codex"), lit("--version")]);
        assert_eq!(d.login, Some(vec![lit("codex"), lit("login")]));
        assert_eq!(d.start, Some(vec![lit("codex")]));
        assert_eq!(d.ask, Some(vec![lit("codex"), lit("exec"), lit("--"), Arg::Ph(Ph::Prompt)]));
        assert_eq!(d.askin, AskIn::Arg);
        assert_eq!(d.context.as_deref(), Some("AGENTS.md"));
        assert_eq!(d.env, [("CODEX_HOME".to_string(), vec![Piece::Ph(Ph::Home), Piece::Lit("/.codex".to_string())])]);
        assert_eq!((d.needs, d.perm), (Needs::Net, Perm::Own));
        assert_eq!(d.caps, ["interactive", "oneshot", "tools"]);
        assert!(d.has("oneshot") && !d.has("offline"));
    }

    #[test]
    fn the_smallest_definition_and_the_defaults() {
        let d = ok("agent echo-agent\ncheck echo ok\nask echo {prompt}\nneeds none\ncaps oneshot\nperm os\n", "echo-agent");
        assert_eq!(d.title, "echo-agent");
        assert_eq!((d.route.clone(), d.login.clone(), d.start.clone(), d.context.clone()), (None, None, None, None));
        assert_eq!((d.askin, d.needs, d.perm), (AskIn::Arg, Needs::None, Perm::Os));
        assert!(d.env.is_empty());
        // comments, blank lines, indentation, a last line without a newline, CR LF
        let d2 = ok("# a stub\r\n\r\n  agent echo-agent # the id\r\n\tcheck echo ok\r\nask echo {prompt}\r\nneeds none\r\ncaps oneshot\r\nperm os", "echo-agent");
        assert_eq!(Definition { id_line: 1, ..d2 }, d);
    }

    #[test]
    fn an_unknown_key_or_a_malformed_line_is_rejected_with_its_line() {
        assert_eq!(
            bad(&(CODEX.to_string() + "colour blue\n"), "codex"),
            "14: unknown key `colour` (the keys are: agent title route check login start message ask askin context env needs caps perm)"
        );
        assert!(bad("agent codex\nAsk codex\n", "codex").starts_with("2: unknown key `Ask`"));
        assert!(bad("agent codex\n'check' codex\n", "codex").starts_with("2: unknown key `check`"));
        assert!(bad("agent codex\ncheck=codex\n", "codex").starts_with("2: unknown key `check=codex`"));
        assert_eq!(bad(&with("title", "title \"Codex"), "codex"), "2: unterminated \"");
        assert_eq!(bad(&with("check", "check 'codex"), "codex"), "4: unterminated '");
        assert_eq!(bad(&with("title", "title \"a\x1b[31m\""), "codex"), "2: a control character");
        assert_eq!(bad("agent codex\ncheck codex\nneeds net\ncaps tools\nperm own\n\0", "codex"), "6: a control character");
        assert_eq!(parse(b"agent codex\ncheck \xff\n", "codex").unwrap_err(), Error { line: 2, msg: "not UTF-8".to_string() });
        let long = format!("agent codex\n{}", "#".repeat(MAX_FILE));
        assert_eq!(bad(&long, "codex"), "1: longer than 64 KiB: not an agent definition");
    }

    #[test]
    fn a_key_given_twice_is_rejected() {
        for key in KEYS {
            if key == "env" {
                continue;
            }
            let text = if key == "message" { with("askin", "message codex {prompt}") } else { CODEX.to_string() };
            let (n, line) = text.lines().enumerate().find(|(_, l)| l.split(' ').next() == Some(key)).unwrap();
            let got = bad(&format!("{text}{line}\n"), "codex");
            assert_eq!(got, format!("14: `{key}` is given twice (first on line {})", n + 1), "{key}");
        }
        assert_eq!(bad(&(CODEX.to_string() + "env CODEX_HOME=/x\n"), "codex"), "14: CODEX_HOME is set twice");
        // `env` is the one key that may be repeated, for another variable
        let d = ok(&(CODEX.to_string() + "env OTHER=1\n"), "codex");
        assert_eq!(d.env.len(), 2);
    }

    #[test]
    fn a_required_line_that_is_missing_is_rejected() {
        assert_eq!(bad("", "codex"), "1: no `agent codex` line");
        assert_eq!(bad("# nothing\n\n", "codex"), "1: no `agent codex` line");
        assert_eq!(bad("title \"Codex CLI\"\nagent codex\n", "codex"), "1: the first line must be `agent <id>`");
        for key in ["check", "needs", "caps", "perm"] {
            assert_eq!(bad(&with(key, ""), "codex"), format!("1: no `{key}` line: codex needs one"), "{key}");
        }
        // the lines that are not required: title, route, login, context, env, askin
        for key in ["title", "route", "login", "context", "env", "askin"] {
            ok(&with(key, ""), "codex");
        }
    }

    #[test]
    fn the_id_is_a_small_word_and_the_name_of_the_file() {
        for id in ["Codex", "1codex", "co_dex", "co dex", "-codex", "'codex'", ""] {
            let got = bad(&format!("agent {id}\n"), "codex");
            assert!(got == "1: the id is [a-z][a-z0-9-]*, 32 characters at most" || got.starts_with("1: `agent` "), "{id}: {got}");
        }
        assert_eq!(bad(&format!("agent {}\n", "a".repeat(33)), "codex"), "1: the id is [a-z][a-z0-9-]*, 32 characters at most");
        assert_eq!(bad(CODEX, "codex2"), "1: the id `codex` is not the name of the file: `agent codex2` belongs in codex2.agent");
        assert_eq!(bad("agent\n", "codex"), "1: `agent` needs the id");
        assert_eq!(bad("agent codex other\n", "codex"), "1: `agent` takes the id and nothing else (quote a value that has blanks)");
    }

    #[test]
    fn the_closed_sets_are_enforced() {
        assert_eq!(
            bad(&with("caps", "caps interactive oneshot tools offline-no"), "codex"),
            "12: unknown capability `offline-no` (the set is: interactive oneshot tools mcp skills offline cost model)"
        );
        assert_eq!(bad(&with("caps", "caps interactive oneshot oneshot"), "codex"), "12: `oneshot` is given twice");
        assert_eq!(bad(&with("caps", "caps"), "codex"), "12: `caps` needs at least one of: interactive oneshot tools mcp skills offline cost model");
        assert_eq!(bad(&with("caps", "caps interactive 'oneshot'"), "codex"), "12: unknown capability `oneshot` (the set is: interactive oneshot tools mcp skills offline cost model)");
        assert_eq!(bad(&with("needs", "needs wifi"), "codex"), "11: `needs` is one of: net | none; not `wifi`");
        assert_eq!(bad(&with("needs", "needs"), "codex"), "11: `needs` needs one of: net | none");
        assert_eq!(bad(&with("needs", "needs net none"), "codex"), "11: `needs` takes one of: net | none and nothing else (quote a value that has blanks)");
        assert_eq!(bad(&with("perm", "perm root"), "codex"), "13: `perm` is one of: own | os; not `root`");
        assert_eq!(bad(&with("askin", "askin file"), "codex"), "8: `askin` is one of: arg | stdin; not `file`");
        assert_eq!(bad(&with("route", "route pip codex"), "codex"), "3: the route is one of: apk | deb | mise; not `pip`");
        assert_eq!(bad(&with("route", "route mise"), "codex"), "3: `route` takes a route (apk | deb | mise) and its target");
        assert_eq!(bad(&with("route", "route apk --force"), "codex"), "3: `--force` is not a target of `ao` (letters, digits and ._+@:- after a letter or digit)");
        for cap in CAPS {
            // every word of the set is accepted where it does not need a line the text lacks
            let text = format!("agent a\ncheck a\nstart a\nask a {{prompt}}\nneeds none\ncaps interactive oneshot {}\nperm os\n", if matches!(cap, "interactive" | "oneshot") { "" } else { cap });
            assert!(ok(&text, "a").has(cap), "{cap}");
        }
    }

    #[test]
    fn the_lines_agree_with_each_other() {
        assert_eq!(bad(&with("start", ""), "codex"), "11: `caps interactive` and no `start` line");
        assert_eq!(bad(&with("ask", ""), "codex"), "11: `caps oneshot` and no `ask` line");
        assert_eq!(bad(&with("caps", "caps oneshot tools"), "codex"), "6: `start` and no `interactive` in `caps`");
        assert_eq!(bad(&with("caps", "caps interactive tools"), "codex"), "7: `ask` and no `oneshot` in `caps`");
        assert_eq!(bad(&with("caps", "caps interactive oneshot offline"), "codex"), "12: `caps offline` and `needs net` contradict each other");
        assert_eq!(bad("agent a\ncheck a\nstart a\naskin stdin\nneeds none\ncaps interactive\nperm os\n", "a"), "4: `askin` without an `ask` line");
        assert_eq!(bad("agent a\ncheck a\nstart a\nenv P={prompt}\nneeds none\ncaps interactive\nperm os\n", "a"), "4: {prompt} in `env` without an `ask` or a `message` line");
        assert_eq!(bad(&with("askin", "askin stdin"), "codex"), "7: `askin stdin` and {prompt} in `ask`: the prompt goes one way");
        assert_eq!(bad(&with("ask", "ask codex exec"), "codex"), "7: `ask` has no {prompt} (or say `askin stdin`)");
        assert_eq!(bad(&with("ask", "ask codex exec --model {model} {prompt}"), "codex"), "7: {model} in `ask` and no `model` in `caps`");
        // the prompt on stdin, or in a variable
        let d = ok(&with("askin", "askin stdin").replace("ask codex exec -- {prompt}", "ask codex exec -"), "codex");
        assert_eq!(d.askin, AskIn::Stdin);
        ok(&with("ask", "ask codex exec").replace("env CODEX_HOME={home}/.codex", "env CODEX_PROMPT={prompt}"), "codex");
    }

    // F112
    #[test]
    fn a_message_line_has_the_prompt_as_one_word_and_goes_with_start() {
        let d = ok(&with("start", "start codex\nmessage codex -- {prompt}"), "codex");
        assert_eq!(d.message, Some(vec![lit("codex"), lit("--"), Arg::Ph(Ph::Prompt)]));
        let blank = ok(&with("start", "start codex\nmessage codex --at {project} \" {prompt}\""), "codex").message.unwrap();
        assert_eq!(blank[3], Arg::BlankPrompt);
        assert_eq!(shown(&blank), "codex --at {project} \" {prompt}\"");
        // One element, whatever the text is; after a blank it is no option and no subcommand.
        let v = Values { project: Some("/p".into()), prompt: Some(b"-x; $(id)  y".to_vec()), ..Values::default() };
        assert_eq!(argv(&blank, &v).unwrap(), ["codex", "--at", "/p", " -x; $(id)  y"]);
        assert!(!prompt_unguarded(&blank) && !prompt_unguarded(&d.message.unwrap()));
        assert!(prompt_unguarded(&ok(&with("start", "start codex\nmessage codex -i {prompt}"), "codex").message.unwrap()));
        // An older definition has none, and is a definition.
        assert_eq!(ok(CODEX, "codex").message, None);
        for (line, wrong) in [
            ("message codex", "7: `message` has no {prompt}"),
            ("message", "7: `message` needs a command"),
            ("message codex {prompt} \" {prompt}\"", "7: {prompt} is given twice"),
            ("message codex --m={prompt}", "7: {prompt} must be a word of its own in `message`: a value is one argument, never a part of one"),
            ("message codex \"  {prompt}\"", "7: {prompt} must be a word of its own in `message`: a value is one argument, never a part of one"),
            ("message codex \" {project}\" {prompt}", "7: {project} must be a word of its own in `message`: a value is one argument, never a part of one"),
            ("message \" {prompt}\"", "7: the command's name cannot be a placeholder"),
            ("message codex {model}", "7: {model} has no value in `message` (it takes {home} {project} {prompt})"),
        ] {
            assert_eq!(bad(&with("start", &format!("start codex\n{line}")), "codex"), wrong);
        }
        // The blank is for `message` only.
        assert!(bad(&with("ask", "ask codex \" {prompt}\""), "codex").contains("a word of its own"));
        assert_eq!(bad(&with("start", "message codex {prompt}").replace("interactive ", ""), "codex"), "6: `message` without a `start` line");
    }

    #[test]
    fn a_placeholder_is_a_whole_word_of_a_command_and_only_where_it_has_a_value() {
        assert_eq!(
            bad(&with("ask", "ask codex exec --prompt={prompt}"), "codex"),
            "7: {prompt} must be a word of its own in `ask`: a value is one argument, never a part of one"
        );
        assert!(bad(&with("ask", "ask codex exec {prompt}{prompt}"), "codex").starts_with("7: {prompt} must be a word of its own"));
        assert!(bad(&with("start", "start {home}/bin/codex"), "codex").starts_with("6: {home} must be a word of its own"));
        assert_eq!(bad(&with("ask", "ask {prompt}"), "codex"), "7: the command's name cannot be a placeholder");
        assert_eq!(bad(&with("ask", "ask codex {prompt} -- {prompt}"), "codex"), "7: {prompt} is given twice");
        assert_eq!(bad(&with("check", "check codex {prompt}"), "codex"), "4: {prompt} has no value in `check` (it takes {home})");
        assert_eq!(bad(&with("login", "login codex {project}"), "codex"), "5: {project} has no value in `login` (it takes {home})");
        assert_eq!(bad(&with("start", "start codex {model}"), "codex"), "6: {model} has no value in `start` (it takes {home} {project})");
        assert_eq!(bad(&with("env", "env M={model}"), "codex"), "10: {model} has no value in `env` (it takes {home} {project} {prompt})");
        assert_eq!(bad(&with("ask", "ask codex {promt}"), "codex"), "7: unknown placeholder {promt} (`ask` takes {home} {project} {prompt} {model})");
        assert_eq!(bad(&with("ask", "ask codex {prompt!}"), "codex"), "7: unknown placeholder {prompt!} (`ask` takes {home} {project} {prompt} {model})");
        assert_eq!(bad(&with("ask", "ask codex {home.dir} {prompt}"), "codex"), "7: unknown placeholder {home.dir} (`ask` takes {home} {project} {prompt} {model})");
        assert_eq!(bad(&with("title", "title \"{home}\""), "codex"), "2: `title` takes no placeholder: {home}");
        assert_eq!(bad(&with("context", "context {home}"), "codex"), "9: `context` takes no placeholder: {home}");
        assert_eq!(bad(&with("route", "route mise {model}"), "codex"), "3: `route` takes no placeholder: {model}");
        // quotes only group: a quoted placeholder is still one; doubled braces are literal
        let d = ok(&with("ask", "ask codex '{prompt}' \"{{prompt}}\" '{' '' {}"), "codex");
        assert_eq!(d.ask, Some(vec![lit("codex"), Arg::Ph(Ph::Prompt), lit("{prompt}"), lit("{"), lit(""), lit("{}")]));
        let d = ok(&with("start", "start codex {home} {project}"), "codex");
        assert_eq!(d.start, Some(vec![lit("codex"), Arg::Ph(Ph::Home), Arg::Ph(Ph::Project)]));
    }

    #[test]
    fn the_other_values_are_checked() {
        assert_eq!(bad(&with("check", "check"), "codex"), "4: `check` needs a command");
        assert_eq!(bad(&with("check", "check --version"), "codex"), "4: `check` needs a command's name first");
        assert_eq!(bad(&with("check", "check ''"), "codex"), "4: `check` needs a command's name first");
        assert_eq!(bad(&with("title", "title Codex CLI"), "codex"), "2: `title` takes one quoted title and nothing else (quote a value that has blanks)");
        assert_eq!(bad(&with("title", "title ' '"), "codex"), "2: the title is 1 to 60 characters");
        assert_eq!(bad(&with("title", &format!("title {}", "x".repeat(61))), "codex"), "2: the title is 1 to 60 characters");
        assert_eq!(bad(&with("context", "context docs/AGENTS.md"), "codex"), "9: `docs/AGENTS.md` is not a file name (letters, digits and ._- , no directory)");
        assert_eq!(bad(&with("context", "context .."), "codex"), "9: `..` is not a file name (letters, digits and ._- , no directory)");
        assert_eq!(bad(&with("env", "env CODEX_HOME"), "codex"), "10: `env` takes NAME=value");
        assert_eq!(bad(&with("env", "env 1X=2"), "codex"), "10: `1X` is not a variable's name ([A-Za-z_][A-Za-z0-9_]*)");
        assert_eq!(bad(&with("env", "env A=1 B=2"), "codex"), "10: `env` takes NAME=value and nothing else (quote a value that has blanks)");
        for var in SCRUBBED {
            assert_eq!(bad(&with("env", &format!("env {var}=x")), "codex"), format!("10: {var} is taken out of every agent's environment; a definition cannot set it"));
        }
        let d = ok(&with("env", "env 'GREETING=hello  world' # two blanks"), "codex");
        assert_eq!(d.env, [("GREETING".to_string(), vec![Piece::Lit("hello  world".to_string())])]);
        let d = ok(&with("env", "env EMPTY="), "codex");
        assert_eq!(d.env, [("EMPTY".to_string(), vec![])]);
    }

    fn values(prompt: &str) -> Values {
        Values { home: Some("/home/user".into()), project: Some("/home/user/my project".into()), prompt: Some(prompt.as_bytes().to_vec()), model: Some("small".to_string()) }
    }

    // The cases of views/view-core/src/expand.rs: `injection_stays_one_element`,
    // `value_is_not_resplit_or_requoted`, `empty_value_keeps_the_element`, `unresolved_is_an_error`.
    #[test]
    fn a_value_is_one_argument_whatever_it_holds() {
        let d = ok("agent a\ncheck a\nask a -x {prompt} {project} --model {model} end\nneeds none\ncaps oneshot model\nperm os\n", "a");
        let ask = d.ask.unwrap();
        for prompt in ["x; touch /tmp/pwn", "a b 'c' \"d\" $(x) `y` *", "", "two\nlines", "-rf", "{home} {{x}}", "caf\u{e9}"] {
            let got = argv(&ask, &values(prompt)).unwrap();
            let want: Vec<OsString> = ["a", "-x", prompt, "/home/user/my project", "--model", "small", "end"].iter().map(OsString::from).collect();
            assert_eq!(got, want, "{prompt:?}");
        }
        // bytes that are not UTF-8 pass as they are
        let v = Values { prompt: Some(vec![0xff, b' ', 0xfe]), ..values("") };
        assert_eq!(argv(&ask, &v).unwrap()[2].as_bytes(), [0xff, b' ', 0xfe]);
        // a placeholder without a value is an error, never an empty or a literal word
        assert_eq!(argv(&ask, &Values { model: None, ..values("x") }).unwrap_err(), "{model} has no value");
        assert_eq!(argv(&ask, &Values::default()).unwrap_err(), "{prompt} has no value");
    }

    #[test]
    fn an_env_value_is_its_pieces_joined() {
        let d = ok("agent a\ncheck a\nask a\nenv A={home}/.a\nenv B=in:{project}:{prompt}:{{x}}\nenv C=\nneeds none\ncaps oneshot\nperm os\n", "a");
        let v = values("p q");
        let got: Vec<(String, OsString)> = d.env.iter().map(|(n, p)| (n.clone(), env_value(p, &v).unwrap())).collect();
        assert_eq!(got, [("A".to_string(), "/home/user/.a".into()), ("B".to_string(), "in:/home/user/my project:p q:{x}".into()), ("C".to_string(), "".into())]);
        assert_eq!(env_value(&d.env[0].1, &Values::default()).unwrap_err(), "{home} has no value");
    }

    #[test]
    fn a_prompt_is_guarded_by_a_double_dash_before_it() {
        let ask = |line: &str| ok(&format!("agent a\ncheck a\n{line}\nneeds none\ncaps oneshot\nperm os\n"), "a").ask.unwrap();
        assert!(prompt_unguarded(&ask("ask echo {prompt}")));
        assert!(prompt_unguarded(&ask("ask a -p {prompt} --max-turns 1")));
        assert!(prompt_unguarded(&ask("ask a {prompt} --")));
        assert!(prompt_unguarded(&ask("ask a --- '-- ' {prompt}")));
        assert!(!prompt_unguarded(&ask("ask a -- {prompt}")));
        assert!(!prompt_unguarded(&ask("ask a exec '--' -x {prompt}")));
        // on stdin, or in a variable only, there is nothing to guard
        assert!(!prompt_unguarded(&ask("ask a\naskin stdin")));
        assert!(!prompt_unguarded(&ask("ask a\nenv P={prompt}")));
    }

    #[test]
    fn a_command_is_shown_as_it_was_written() {
        let d = ok(CODEX, "codex");
        assert_eq!(shown(&d.check), "codex --version");
        assert_eq!(shown(d.ask.as_ref().unwrap()), "codex exec -- {prompt}");
        assert_eq!(program(&d.check), "codex");
    }

    // The examples of docs/agents and the shipped definition are files of this format.
    #[test]
    fn the_examples_and_the_shipped_definition_are_read() {
        for (name, text) in [
            ("codex", include_str!("../../docs/agents/codex.agent")),
            ("aider", include_str!("../../docs/agents/aider.agent")),
            ("gemini", include_str!("../../docs/agents/gemini.agent")),
            ("claude", include_str!("../data/agents.d/claude.agent")),
        ] {
            let d = ok(text, name);
            assert_eq!(d.id, name);
            // the example with one unknown key planted in it is refused, with the line
            let planted = format!("{text}colour blue\n");
            let e = parse(planted.as_bytes(), name).unwrap_err();
            assert_eq!(e.line, text.lines().count() + 1, "{name}");
            assert!(e.msg.starts_with("unknown key `colour`"), "{name}: {}", e.msg);
        }
    }
}
