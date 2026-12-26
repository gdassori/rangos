// SPDX-License-Identifier: Apache-2.0
//! The commands DSL (`*.cmd`, D05.6): what to offer when a command is missing. It shares
//! the line lexer of the views (`parse::lex_line`): words, quotes, `#` comments, no shell.
//!
//! ```text
//! NAME ROUTE TARGET... ["description"]              # a command
//! @REPO deb URL SUITE COMPONENT... key=sha256:HEX   # an external .deb repository
//! @REPO apk URL key=sha256:HEX                      # an external apk repository
//! ```
//!
//! | route | target | example |
//! |---|---|---|
//! | `apk` | package, optional `@box` | `htop apk htop "process monitor"` |
//! | `deb` | package, optional `@REPO` | `code deb code @microsoft` |
//! | `mise` | `tool[@version]` | `node mise node@lts` |
//! | `mise` | none, for the command `mise` alone: the route itself installs it | `mise mise "manage toolchains"` |
//! | `alias` | an existing command | `fdfind alias fd` |
//! | `note` | one text | `docker note "use podman"` |
//!
//! Parsing never executes anything; a renderer or `ao which` decides what to do with an entry.
use crate::ast::Word;
use crate::parse::{lex_line, Diag};
use std::collections::{HashMap, HashSet};

/// Longest description, in characters (D05.6).
pub const DESCRIPTION_MAX: usize = 80;
const ROUTES: &str = "apk, deb, mise, alias, note";

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// `sandbox` is the `@box` mark (D05.2).
    Apk { package: String, sandbox: bool },
    Deb { package: String, repo: Option<String> },
    Mise { tool: String, version: Option<String> },
    /// The line `mise mise`: the program mise, which the route itself installs.
    MiseItself,
    Alias { command: String },
    Note { text: String },
}

impl Target {
    pub fn route(&self) -> &'static str {
        match self {
            Target::Apk { .. } => "apk",
            Target::Deb { .. } => "deb",
            Target::Mise { .. } | Target::MiseItself => "mise",
            Target::Alias { .. } => "alias",
            Target::Note { .. } => "note",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub target: Target,
    pub description: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RepoKind {
    Deb { suite: String, components: Vec<String> },
    Apk,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Repo {
    /// Without the leading `@`.
    pub name: String,
    pub kind: RepoKind,
    pub url: String,
    /// The sha256 of the repository's signing key file, lowercase hex.
    pub key: String,
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Commands {
    pub entries: Vec<Entry>,
    pub repos: Vec<Repo>,
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// A package, repository or version: a name that starts with a letter or a digit.
fn is_package(s: &str) -> bool {
    is_name(s) && s.starts_with(|c: char| c.is_ascii_alphanumeric())
}

/// A mise tool: a registry name or a `backend:owner/name` form.
fn is_tool(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-' | ':' | '/'))
}

fn err<T>(w: &Word, msg: impl Into<String>) -> Result<T, Diag> {
    Err(Diag::err(w.line, w.col, msg))
}

fn bare<'a>(w: &'a Word, what: &str) -> Result<&'a str, Diag> {
    if w.quoted {
        return err(w, format!("{what} must be a bare word, not quoted"));
    }
    Ok(&w.text)
}

fn repo_line(ws: &[Word]) -> Result<Repo, Diag> {
    let head = &ws[0];
    let name = &bare(head, "repository name")?[1..];
    if !is_package(name) {
        return err(head, format!("bad repository name `@{name}`"));
    }
    let Some(kind) = ws.get(1) else {
        return err(head, format!("`@{name}` needs a kind: deb or apk"));
    };
    let (Some(last), true) = (ws.last(), ws.len() > 3) else {
        return err(kind, "a repository needs a URL and `key=sha256:HEX`");
    };
    let key = bare(last, "the key")?.strip_prefix("key=sha256:").unwrap_or("");
    if key.len() != 64 || !key.chars().all(|c| c.is_ascii_hexdigit()) {
        return err(last, "a repository line ends with `key=sha256:` and 64 hex digits");
    }
    let url = bare(&ws[2], "the URL")?;
    let host = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or("");
    if host.is_empty() || host.starts_with('/') {
        return err(&ws[2], format!("`{url}` is not an http(s) URL"));
    }
    let mid = &ws[3..ws.len() - 1];
    for w in mid {
        let t = bare(w, "a suite or component")?;
        if t.starts_with('@') || t.contains('=') {
            return err(w, format!("unexpected `{t}` before the key"));
        }
    }
    let kind = match bare(kind, "the repository kind")? {
        "deb" if mid.len() >= 2 => RepoKind::Deb {
            suite: mid[0].text.clone(),
            components: mid[1..].iter().map(|w| w.text.clone()).collect(),
        },
        "deb" => return err(kind, "a deb repository is `URL SUITE COMPONENT... key=sha256:HEX`"),
        "apk" if mid.is_empty() => RepoKind::Apk,
        "apk" => return err(&mid[0], "an apk repository is `URL key=sha256:HEX`"),
        k => return err(kind, format!("unknown repository kind `{k}` (deb or apk)")),
    };
    Ok(Repo { name: name.into(), kind, url: url.into(), key: key.to_ascii_lowercase(), line: head.line })
}

fn entry_line(ws: &[Word]) -> Result<Entry, Diag> {
    let head = &ws[0];
    let name = bare(head, "a command name")?;
    if !is_name(name) {
        return err(head, format!("bad command name `{name}` (allowed: letters, digits, `.` `_` `+` `-`)"));
    }
    let Some(route) = ws.get(1) else {
        return err(head, format!("`{name}` needs a route ({ROUTES})"));
    };
    let route = match route.text.as_str() {
        r @ ("apk" | "deb" | "mise" | "alias" | "note") if !route.quoted => r,
        r => return err(route, format!("unknown route `{r}` ({ROUTES})")),
    };
    let mut args = &ws[2..];
    if route == "note" {
        return match args {
            [t] if !t.text.trim().is_empty() => {
                Ok(Entry { name: name.into(), target: Target::Note { text: t.text.clone() }, description: None, line: head.line })
            }
            _ => err(&ws[1], "`note` takes one text, in quotes"),
        };
    }
    let mut description = None;
    if let Some((last, rest)) = args.split_last().filter(|(w, _)| w.quoted) {
        let n = last.text.chars().count();
        if n == 0 || n > DESCRIPTION_MAX {
            return err(last, format!("a description is 1 to {DESCRIPTION_MAX} characters, this one is {n}"));
        }
        description = Some(last.text.clone());
        args = rest;
    }
    if let Some(w) = args.iter().find(|w| w.quoted) {
        return err(w, "only the description is quoted, and it comes last");
    }
    if route == "mise" && name == "mise" && args.is_empty() {
        return Ok(Entry { name: name.into(), target: Target::MiseItself, description, line: head.line });
    }
    let Some((first, marks)) = args.split_first() else {
        return err(&ws[1], format!("`{route}` needs a target"));
    };
    if let Some(extra) = marks.get(if route == "apk" || route == "deb" { 1 } else { 0 }) {
        return err(extra, format!("unexpected `{}` (a description must be in quotes)", extra.text));
    }
    let mark = match marks.first() {
        Some(m) => match m.text.strip_prefix('@').filter(|r| is_package(r)) {
            Some(r) => Some(r),
            None => return err(m, format!("expected `@name` or a quoted description, found `{}`", m.text)),
        },
        None => None,
    };
    let t = first.text.as_str();
    let bad = |what: &str| err(first, format!("bad {what} `{t}`"));
    let target = match route {
        "apk" => {
            if !is_package(t) {
                return bad("package name");
            }
            if mark.is_some_and(|m| m != "box") {
                return err(&marks[0], "an apk target takes only the mark `@box`");
            }
            Target::Apk { package: t.into(), sandbox: mark.is_some() }
        }
        "deb" => {
            if !is_package(t) {
                return bad("package name");
            }
            Target::Deb { package: t.into(), repo: mark.map(str::to_string) }
        }
        "mise" => {
            let (tool, version) = match t.split_once('@') {
                Some((tool, v)) => (tool, Some(v)),
                None => (t, None),
            };
            if !is_tool(tool) || version.is_some_and(|v| !is_package(v)) {
                return bad("mise target");
            }
            Target::Mise { tool: tool.into(), version: version.map(str::to_string) }
        }
        _ => {
            if !is_name(t) {
                return bad("command name");
            }
            if t == name {
                return err(first, format!("`{name}` is an alias of itself"));
            }
            Target::Alias { command: t.into() }
        }
    };
    Ok(Entry { name: name.into(), target, description, line: head.line })
}

/// Parse one `.cmd` source: the grammar, and the rule that a command or a repository is
/// defined once per file. Whether an `@REPO` used by a `deb` line is declared is a property
/// of the whole set of files, see [`check_set`]. At most one diagnostic per line.
pub fn parse(src: &str) -> (Commands, Vec<Diag>) {
    let (mut out, mut diags) = (Commands::default(), vec![]);
    // name -> line of its first definition
    let (mut commands, mut repos) = (HashMap::new(), HashMap::new());
    let once = |seen: &mut HashMap<String, usize>, what: &str, name: &str, at: &Word| match seen.get(name) {
        Some(first) => Err(Diag::err(at.line, at.col, format!("{what} is already defined on line {first}"))),
        None => {
            seen.insert(name.to_string(), at.line);
            Ok(())
        }
    };
    for (i, line) in src.lines().enumerate() {
        let done = lex_line(line, i + 1).and_then(|ws| {
            let Some(head) = ws.first() else {
                return Ok(());
            };
            if !head.quoted && head.text.starts_with('@') {
                let r = repo_line(&ws)?;
                once(&mut repos, &format!("repository `@{}`", r.name), &r.name, head)?;
                out.repos.push(r);
            } else {
                let e = entry_line(&ws)?;
                once(&mut commands, &format!("command `{}`", e.name), &e.name, head)?;
                out.entries.push(e);
            }
            Ok(())
        });
        diags.extend(done.err());
    }
    (out, diags)
}

/// Parse and check a set of `.cmd` sources that are read together (the files of one layer,
/// or several layers): every file is parsed, then a `deb` line naming an `@REPO` that no
/// file of the set declares is an error. Returns the diagnostics of each source, in order.
pub fn check_set(sources: &[&str]) -> Vec<Vec<Diag>> {
    let parsed: Vec<(Commands, Vec<Diag>)> = sources.iter().map(|s| parse(s)).collect();
    let declared: HashSet<&str> =
        parsed.iter().flat_map(|(c, _)| c.repos.iter()).filter(|r| matches!(r.kind, RepoKind::Deb { .. })).map(|r| r.name.as_str()).collect();
    parsed
        .iter()
        .map(|(c, diags)| {
            let mut d = diags.clone();
            for e in &c.entries {
                if let Target::Deb { repo: Some(r), .. } = &e.target {
                    if !declared.contains(r.as_str()) {
                        d.push(Diag::err(e.line, 1, format!("`{}` uses the repository `@{r}`, which is not declared as `@{r} deb ...`", e.name)));
                    }
                }
            }
            d.sort_by_key(|x| (x.line, x.col));
            d
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "key=sha256:2fa9c05d591a1582a9aba276272478c262e95ad00acf60eaee1644d93941e3c6";

    fn one(line: &str) -> Entry {
        let (c, d) = parse(line);
        assert!(d.is_empty(), "{line}: {d:?}");
        c.entries.into_iter().next().unwrap()
    }

    fn error(src: &str) -> String {
        let d = check_set(&[src]).remove(0);
        assert_eq!(d.len(), 1, "{src}: {d:?}");
        format!("{}: {}", d[0].line, d[0].msg)
    }

    #[test]
    fn the_five_routes() {
        let e = one("htop      apk   htop               \"process monitor\"");
        assert_eq!(e.target, Target::Apk { package: "htop".into(), sandbox: false });
        assert_eq!(e.description.as_deref(), Some("process monitor"));
        assert_eq!(one("chromium apk chromium @box").target, Target::Apk { package: "chromium".into(), sandbox: true });
        assert_eq!(one("rg deb ripgrep").target, Target::Deb { package: "ripgrep".into(), repo: None });
        assert_eq!(one("node mise node@lts 'JavaScript runtime'").target, Target::Mise { tool: "node".into(), version: Some("lts".into()) });
        assert_eq!(one("x mise aqua:owner/tool").target, Target::Mise { tool: "aqua:owner/tool".into(), version: None });
        // The route itself, for the one command it installs; a tool of that name is a tool.
        let e = one("mise mise 'manage toolchains' # the route");
        assert_eq!((e.target.route(), e.target, e.description.as_deref()), ("mise", Target::MiseItself, Some("manage toolchains")));
        assert_eq!(one("mise mise").target, Target::MiseItself);
        assert_eq!(one("mise mise mise").target, Target::Mise { tool: "mise".into(), version: None });
        assert_eq!(one("mise apk mise").target, Target::Apk { package: "mise".into(), sandbox: false });
        assert_eq!(one("fdfind alias fd").target, Target::Alias { command: "fd".into() });
        let e = one("apt note \"use: ao <name> # not a comment\" # a comment");
        assert_eq!(e.target, Target::Note { text: "use: ao <name> # not a comment".into() });
        assert_eq!(e.target.route(), "note");
        assert_eq!(one("g++ apk g++").name, "g++");
    }

    #[test]
    fn repositories() {
        let src = format!("@microsoft deb https://packages.example.com/repos/code stable main extra {KEY}\n@r2 apk https://example.com/apk {KEY}\ncode deb code @microsoft \"editor\"\n");
        let (c, d) = parse(&src);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(c.repos[0].kind, RepoKind::Deb { suite: "stable".into(), components: vec!["main".into(), "extra".into()] });
        assert_eq!((c.repos[1].kind.clone(), c.repos[1].key.len()), (RepoKind::Apk, 64));
        assert_eq!(c.entries[0].target, Target::Deb { package: "code".into(), repo: Some("microsoft".into()) });
        assert!(check_set(&[&src]).remove(0).is_empty());
        // Declared in another file of the same set: fine. Not declared anywhere: an error.
        let (decl, user) = (format!("@m deb https://e.org/d stable main {KEY}\n"), "code deb code @m\n");
        assert_eq!(check_set(&[user, &decl]), [vec![], vec![]]);
        assert!(error(user).starts_with("1: `code` uses the repository `@m`, which is not declared"));
        // An apk repository does not make a deb line valid.
        assert!(error(&format!("@m apk https://e.org/a {KEY}\ncode deb code @m\n")).starts_with("2: `code` uses"));
        for (bad, msg) in [
            ("@m deb https://e.org/d stable main", "ends with `key=sha256:`"),
            ("@m deb https://e.org/d stable main key=sha256:abc", "ends with `key=sha256:`"),
            (&format!("@m deb https://e.org/d stable {KEY}") as &str, "a deb repository is"),
            (&format!("@m apk https://e.org/a stable {KEY}"), "an apk repository is"),
            (&format!("@m rpm https://e.org/a {KEY}"), "unknown repository kind `rpm`"),
            (&format!("@m deb ftp://e.org/d stable main {KEY}"), "is not an http(s) URL"),
            (&format!("@ deb https://e.org/d stable main {KEY}"), "bad repository name"),
            ("@m", "needs a kind"),
        ] {
            assert!(error(bad).contains(msg), "{bad}: {}", error(bad));
        }
    }

    #[test]
    fn errors_name_the_line() {
        for (bad, msg) in [
            ("a apk a\n\nb rpm b\n", "3: unknown route `rpm` (apk, deb, mise, alias, note)"),
            ("a apk a\na deb a\n", "2: command `a` is already defined on line 1"),
            ("a/b apk a", "1: bad command name `a/b`"),
            ("'a' apk a", "1: a command name must be a bare word"),
            ("a", "1: `a` needs a route"),
            ("a apk", "1: `apk` needs a target"),
            ("a apk \"only a description\"", "1: `apk` needs a target"),
            ("a apk a process", "1: expected `@name` or a quoted description, found `process`"),
            ("a apk a process monitor", "1: unexpected `monitor` (a description must be in quotes)"),
            ("a apk a @box extra", "1: unexpected `extra`"),
            ("a apk a @repo", "1: an apk target takes only the mark `@box`"),
            ("a apk -a", "1: bad package name `-a`"),
            ("a mise node@", "1: bad mise target `node@`"),
            ("a mise", "1: `mise` needs a target"),
            ("a mise \"only a description\"", "1: `mise` needs a target"),
            ("mise apk", "1: `apk` needs a target"),
            ("mise mise 'two' \"texts\"", "1: only the description is quoted"),
            ("a mise node lts", "1: unexpected `lts`"),
            ("a alias a", "1: `a` is an alias of itself"),
            ("a alias b c", "1: unexpected `c`"),
            ("a note", "1: `note` takes one text"),
            ("a note two words", "1: `note` takes one text"),
            ("a note \"\"", "1: `note` takes one text"),
            ("a apk a \"\"", "1: a description is 1 to 80 characters, this one is 0"),
            ("a apk a \"unterminated", "1: unterminated \""),
            ("a apk 'a' \"d\"", "1: only the description is quoted"),
        ] {
            assert!(error(bad).starts_with(msg), "{bad:?}: {}", error(bad));
        }
        let long = "x".repeat(81);
        assert!(error(&format!("a apk a \"{long}\"")).contains("this one is 81"));
        // 80 characters, not bytes.
        assert!(parse(&format!("a apk a \"{}\"", "é".repeat(80))).1.is_empty());
        // One diagnostic per bad line; good lines around it still parse.
        let (c, d) = parse("a apk a\nb\nc mise c\nd nope\n");
        assert_eq!((c.entries.len(), d.len()), (2, 2));
    }
}
