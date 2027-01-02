// SPDX-License-Identifier: Apache-2.0
//! The CLI catalogue (`*.cat`, D07.5): one short entry per command, so that an agent finds
//! the right command and its machine-readable mode in a few tokens. It shares the line
//! lexer of the views (`parse::lex_line`): words, quotes, `#` comments, no shell.
//!
//! ```text
//! #! catalog 1
//! NAME "summary" [vVERSION] [root=yes|no]     # one command
//!   json|tsv|lines FLAG...                   # how to get machine-readable output
//!   sub WORD...                              # its main subcommands
//!   try ARGV...                              # a safe sample call
//!   destructive WORD...                      # the subcommands that change or delete
//!   see NAME...                              # related commands
//! ```
//!
//! An entry is its first line and the indented lines after it, [`MAX_LINES`] at most; the
//! summary is at most [`SUMMARY_WORDS`] words and [`SUMMARY_CHARS`] characters. In the
//! sources the builder reads (never in what it writes) a name may be `NAME@PACKAGE`: the
//! entry is then for the command as that apk package ships it.
//!
//! Everything here is text in, text out: no file is read and nothing is executed. `vw
//! catalog` does both (views/vw/src/catalog.rs).
use crate::ast::Word;
use crate::parse::{lex_line, Diag};
use std::collections::{HashMap, HashSet};

/// The format version this code reads and writes (`#! catalog 1`).
pub const FORMAT: u32 = 1;
pub const SUMMARY_WORDS: usize = 12;
pub const SUMMARY_CHARS: usize = 80;
/// Lines of one entry, the first one included.
pub const MAX_LINES: usize = 8;
/// Words of a `sub` line the builder writes.
pub const SUB_WORDS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Json,
    Tsv,
    Lines,
    Sub,
    Try,
    Destructive,
    See,
}

impl Kind {
    pub fn from_kw(s: &str) -> Option<Kind> {
        Some(match s {
            "json" => Kind::Json,
            "tsv" => Kind::Tsv,
            "lines" => Kind::Lines,
            "sub" => Kind::Sub,
            "try" => Kind::Try,
            "destructive" => Kind::Destructive,
            "see" => Kind::See,
            _ => return None,
        })
    }

    pub fn kw(self) -> &'static str {
        match self {
            Kind::Json => "json",
            Kind::Tsv => "tsv",
            Kind::Lines => "lines",
            Kind::Sub => "sub",
            Kind::Try => "try",
            Kind::Destructive => "destructive",
            Kind::See => "see",
        }
    }

    /// A line that says how to get machine-readable output.
    pub fn machine(self) -> bool {
        matches!(self, Kind::Json | Kind::Tsv | Kind::Lines)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub kind: Kind,
    pub words: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    pub name: String,
    /// `NAME@PACKAGE`, in builder sources only.
    pub package: Option<String>,
    pub summary: String,
    /// Without the leading `v`.
    pub version: Option<String>,
    pub root: Option<bool>,
    pub lines: Vec<Line>,
    /// Where the entry starts in its source.
    pub line: usize,
}

/// A command name an entry can carry: what is found on a PATH, without the characters the
/// lexer or the `NAME@PACKAGE` form give a meaning to.
pub fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('-')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-' | '[' | ']' | ':' | ','))
}

/// A version as an entry can carry it after the `v`.
pub fn is_version(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-' | '~' | ':'))
}

/// Why `s` cannot be a summary, if it cannot.
fn summary_problem(s: &str) -> Option<String> {
    let (words, chars) = (s.split_whitespace().count(), s.chars().count());
    if words == 0 {
        Some("a summary cannot be empty".into())
    } else if words > SUMMARY_WORDS {
        Some(format!("a summary is at most {SUMMARY_WORDS} words, this one is {words}"))
    } else if chars > SUMMARY_CHARS {
        Some(format!("a summary is at most {SUMMARY_CHARS} characters, this one is {chars}"))
    } else if s.chars().any(char::is_control) {
        Some("a summary is one line of plain text".into())
    } else {
        None
    }
}

/// Make any text a valid summary: one line, no control characters, cut at a word boundary
/// to [`SUMMARY_WORDS`] words and [`SUMMARY_CHARS`] characters, without a final full stop.
/// Empty when nothing is left.
pub fn clip_summary(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let mut out = String::new();
    for w in clean.split_whitespace().take(SUMMARY_WORDS) {
        if out.chars().count() + w.chars().count() + usize::from(!out.is_empty()) > SUMMARY_CHARS {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out.trim_end_matches(['.', ',', ';', ':', ' ']).to_string()
}

fn err<T>(w: &Word, msg: impl Into<String>) -> Result<T, Diag> {
    Err(Diag::err(w.line, w.col, msg))
}

fn head_line(ws: &[Word]) -> Result<Entry, Diag> {
    let head = &ws[0];
    if head.quoted {
        return err(head, "a command name must be a bare word, not quoted");
    }
    let (name, package) = match head.text.split_once('@') {
        Some((n, p)) => (n, Some(p)),
        None => (head.text.as_str(), None),
    };
    if !is_name(name) {
        return err(head, format!("bad command name `{name}`"));
    }
    if package.is_some_and(|p| !is_name(p)) {
        return err(head, format!("bad package name in `{}`", head.text));
    }
    let Some(summary) = ws.get(1).filter(|w| w.quoted) else {
        return err(head, format!("`{name}` needs a summary in quotes"));
    };
    if let Some(problem) = summary_problem(&summary.text) {
        return err(summary, problem);
    }
    let mut e = Entry {
        name: name.into(),
        package: package.map(str::to_string),
        summary: summary.text.split_whitespace().collect::<Vec<_>>().join(" "),
        line: head.line,
        ..Entry::default()
    };
    for w in &ws[2..] {
        let t = w.text.as_str();
        match (w.quoted, t.strip_prefix("root="), t.strip_prefix('v')) {
            (false, Some(yn @ ("yes" | "no")), _) if e.root.is_none() => e.root = Some(yn == "yes"),
            (false, None, Some(v)) if e.version.is_none() && is_version(v) => e.version = Some(v.into()),
            _ => return err(w, format!("unexpected `{t}` (after the summary: vVERSION, root=yes or root=no, once each)")),
        }
    }
    Ok(e)
}

fn more_line(ws: &[Word]) -> Result<Line, Diag> {
    let head = &ws[0];
    let Some(kind) = Kind::from_kw(&head.text).filter(|_| !head.quoted) else {
        return err(head, format!("unknown line `{}` (json, tsv, lines, sub, try, destructive, see)", head.text));
    };
    if ws.len() < 2 {
        return err(head, format!("`{}` needs at least one word", kind.kw()));
    }
    if let Some(w) = ws[1..].iter().find(|w| w.text.is_empty() || w.text.chars().any(char::is_control)) {
        return err(w, "an empty word, or one with a control character");
    }
    Ok(Line { kind, words: ws[1..].iter().map(|w| w.text.clone()).collect() })
}

/// Parse one `.cat` source. A line that starts with a blank belongs to the entry above it.
/// A command is defined once per file (once per package for `NAME@PACKAGE`). At most one
/// diagnostic per line; an entry with a bad line is still returned, without that line.
pub fn parse(src: &str) -> (Vec<Entry>, Vec<Diag>) {
    let (mut out, mut diags): (Vec<Entry>, Vec<Diag>) = (vec![], vec![]);
    let mut seen: HashMap<(String, Option<String>), usize> = HashMap::new();
    // Whether the lines that follow have an entry to belong to.
    let mut open = false;
    for (i, line) in src.lines().enumerate() {
        let ln = i + 1;
        if let Some(v) = line.trim().strip_prefix("#! catalog ") {
            match v.trim().parse::<u32>() {
                Ok(n) if n <= FORMAT => {}
                Ok(n) => diags.push(Diag::err(ln, 1, format!("catalog format {n} is newer than this vw (format {FORMAT})"))),
                Err(_) => diags.push(Diag::err(ln, 1, "expected `#! catalog <number>`")),
            }
            continue;
        }
        let ws = match lex_line(line, ln) {
            Ok(ws) if ws.is_empty() => continue,
            Ok(ws) => ws,
            Err(d) => {
                diags.push(d);
                continue;
            }
        };
        if line.starts_with([' ', '\t']) {
            if !open {
                diags.push(Diag::err(ln, 1, "an indented line needs an entry above it"));
                continue;
            }
            let e = out.last_mut().expect("open entry");
            match more_line(&ws) {
                Ok(_) if e.lines.len() + 1 >= MAX_LINES => {
                    diags.push(Diag::err(ln, 1, format!("`{}` has more than {MAX_LINES} lines", e.name)));
                }
                Ok(l) => e.lines.push(l),
                Err(d) => diags.push(d),
            }
            continue;
        }
        open = false;
        match head_line(&ws) {
            Ok(e) => {
                let key = (e.name.clone(), e.package.clone());
                if let Some(first) = seen.get(&key) {
                    diags.push(Diag::err(ln, 1, format!("command `{}` is already defined on line {first}", ws[0].text)));
                } else {
                    seen.insert(key, ln);
                    out.push(e);
                    open = true;
                }
            }
            Err(d) => diags.push(d),
        }
    }
    (out, diags)
}

/// A word as the lexer reads it back: quoted only when it has to be.
fn quote(w: &str) -> String {
    let plain = !w.is_empty() && !w.starts_with('#') && !w.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'');
    if plain {
        w.to_string()
    } else {
        format!("\"{}\"", w.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

impl Entry {
    /// The entry as text, each line ended by a newline. `parse` reads it back unchanged.
    pub fn render(&self) -> String {
        let mut s = self.name.clone();
        if let Some(p) = &self.package {
            s.push('@');
            s.push_str(p);
        }
        s.push_str(&format!(" \"{}\"", self.summary.replace('\\', "\\\\").replace('"', "\\\"")));
        if let Some(v) = &self.version {
            s.push_str(&format!(" v{v}"));
        }
        if let Some(r) = self.root {
            s.push_str(if r { " root=yes" } else { " root=no" });
        }
        s.push('\n');
        for l in &self.lines {
            s.push_str("  ");
            s.push_str(l.kind.kw());
            for w in &l.words {
                s.push(' ');
                s.push_str(&quote(w));
            }
            s.push('\n');
        }
        s
    }

    pub fn has(&self, kind: Kind) -> bool {
        self.lines.iter().any(|l| l.kind == kind)
    }

    /// Add a line unless the entry is full.
    pub fn push(&mut self, kind: Kind, words: Vec<String>) {
        if self.lines.len() + 1 < MAX_LINES && !words.is_empty() {
            self.lines.push(Line { kind, words });
        }
    }
}

// --- find --------------------------------------------------------------------------------

/// Lower-case words of a text: runs of letters and digits.
fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).map(str::to_lowercase).collect()
}

/// `a` and `b` are forms of one word: one is the other with a common ending (`list` and
/// `lists` or `listing`, `address` and `addresses`). The shorter is four letters or more.
fn related(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short.len() >= 4 && long.strip_prefix(short).is_some_and(|end| matches!(end, "s" | "es" | "ed" | "ing"))
}

/// How well one query word matches an entry, 0 for not at all. The order is the one of
/// D07.5: the name, then the summary, then the subcommands, then the other lines.
fn word_score(e: &Entry, q: &str) -> u32 {
    let name = e.name.to_lowercase();
    if name == q {
        return 32;
    }
    let hit = |text: &str| tokens(text).iter().any(|t| t == q || related(t, q));
    if hit(&name) {
        16
    } else if hit(&e.summary) {
        8
    } else if e.lines.iter().any(|l| l.kind == Kind::Sub && hit(&l.words.join(" "))) {
        4
    } else if e.lines.iter().any(|l| hit(&l.words.join(" "))) {
        2
    } else {
        0
    }
}

/// The entries that match at least one query argument or token, best first. A literal
/// command name comes first, then an exact name match on a token. The remaining
/// tie-breakers are the number of matching tokens, their scores (name, summary,
/// subcommands, other lines), shorter names, and name order.
pub fn find<'a>(entries: &'a [Entry], words: &[String]) -> Vec<&'a Entry> {
    let mut query: Vec<String> = vec![];
    for t in words.iter().flat_map(|w| tokens(w)) {
        if !query.contains(&t) {
            query.push(t);
        }
    }
    let mut ranked: Vec<_> = entries
        .iter()
        .filter_map(|e| {
            let literal_name = words.iter().any(|w| e.name.eq_ignore_ascii_case(w));
            let scores: Vec<u32> = query.iter().map(|q| word_score(e, q)).collect();
            let matched = scores.iter().filter(|s| **s > 0).count();
            (literal_name || matched > 0).then(|| {
                let score: u32 = scores.iter().sum();
                ((literal_name, scores.contains(&32), matched, score), e)
            })
        })
        .collect();
    ranked.sort_by(|(rank_a, a), (rank_b, b)| {
        rank_b
            .cmp(rank_a)
            .then_with(|| (a.name.len(), &a.name).cmp(&(b.name.len(), &b.name)))
    });
    ranked.into_iter().map(|(_, entry)| entry).collect()
}

// --- what the builder reads ----------------------------------------------------------------

/// The installed-packages database of apk (`lib/apk/db/installed`): which package ships
/// which file, with the package's version and one-line description.
#[derive(Debug, Default)]
pub struct ApkDb {
    packages: Vec<Package>,
    /// Path without the leading `/` -> index into `packages`.
    files: HashMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Package {
    pub name: String,
    /// As apk writes it, with the `-r<N>` release.
    pub version: String,
    pub description: String,
}

impl Package {
    /// The version of the software, without the package release.
    pub fn upstream_version(&self) -> &str {
        match self.version.rsplit_once("-r") {
            Some((v, rel)) if !rel.is_empty() && rel.chars().all(|c| c.is_ascii_digit()) => v,
            _ => &self.version,
        }
    }
}

impl ApkDb {
    pub fn parse(text: &str) -> ApkDb {
        let mut db = ApkDb::default();
        let (mut cur, mut dir): (Option<usize>, &str) = (None, "");
        for line in text.lines() {
            if line.is_empty() {
                cur = None;
                continue;
            }
            let Some((key, value)) = line.split_once(':') else { continue };
            match key {
                "P" => {
                    db.packages.push(Package { name: value.into(), ..Package::default() });
                    cur = Some(db.packages.len() - 1);
                    dir = "";
                }
                "V" => cur.into_iter().for_each(|i| db.packages[i].version = value.into()),
                "T" => cur.into_iter().for_each(|i| db.packages[i].description = value.into()),
                "F" => dir = value,
                "R" => {
                    if let Some(i) = cur {
                        let path = if dir.is_empty() { value.to_string() } else { format!("{dir}/{value}") };
                        db.files.insert(path, i);
                    }
                }
                _ => {}
            }
        }
        db
    }

    /// The package that ships `path` (absolute, or relative to the root).
    pub fn owner(&self, path: &str) -> Option<&Package> {
        self.files.get(path.trim_start_matches('/')).map(|i| &self.packages[*i])
    }

    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }
}

/// `{command: description}` of one `.cmd` source of the commands database (D05.6), for the
/// lines that carry a description. The descriptions of the generated files are tldr-pages
/// text (commands/ATTRIBUTION). Lines that do not parse are skipped: `vw cmd check` is the
/// place that reports them.
pub fn descriptions(cmd_source: &str) -> Vec<(String, String)> {
    let (commands, _) = crate::commands::parse(cmd_source);
    commands.entries.into_iter().filter_map(|e| Some((e.name, e.description?))).collect()
}

/// What a `--help` text says, as far as a scan can tell (R07.4: a hint, not a fact).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Help {
    /// The line that says what the command is for, already a valid summary; empty if none.
    pub summary: String,
    /// At most one line per machine-readable kind.
    pub machine: Vec<Line>,
    /// The subcommands, at most [`SUB_WORDS`].
    pub subs: Vec<String>,
}

/// Is `flag` in `line` as an option of its own (not part of a longer word)?
fn has_flag(line: &str, flag: &str) -> bool {
    let mut from = 0;
    while let Some(at) = line[from..].find(flag) {
        let (start, end) = (from + at, from + at + flag.len());
        let before = line[..start].chars().next_back();
        let after = line[end..].chars().next();
        let open = before.is_none_or(|c| c.is_whitespace() || "[,|(".contains(c));
        let close = after.is_none_or(|c| c.is_whitespace() || ",=]|[)".contains(c));
        if open && close {
            return true;
        }
        from = end;
    }
    false
}

fn is_subcommand(w: &str) -> bool {
    w.len() >= 2
        && w.len() <= 20
        && w.starts_with(|c: char| c.is_ascii_lowercase())
        && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Scan the text a command prints for `--help` (D07.5): the summary line, the flags for
/// machine-readable output among `--json`, `-j`, `--output`, `-o`, `-t`, `--terse`,
/// `--parseable`, `-0`, and the subcommands under a "Commands:" heading or in a
/// `X := { a | b }` list. `name` is the command: a summary that only repeats it is dropped.
pub fn scan_help(name: &str, text: &str) -> Help {
    let text = crate::sanitize::text(text);
    let mut help = Help::default();
    let add = |help: &mut Help, kind: Kind, words: &[&str]| {
        if !help.machine.iter().any(|l| l.kind == kind) {
            help.machine.push(Line { kind, words: words.iter().map(|w| w.to_string()).collect() });
        }
    };
    let mut in_commands = false;
    for line in text.lines() {
        let lower = line.to_lowercase();
        let trimmed = line.trim();
        // The summary: the first line that starts at the margin and reads as a sentence.
        if help.summary.is_empty() && !line.starts_with([' ', '\t', '-', '[', '<']) {
            // Not a usage line, a heading or a piece of syntax.
            let skip = lower.starts_with("usage")
                || lower.starts_with("busybox v")
                || trimmed.ends_with(':')
                || trimmed.contains(['{', '|', '[', '<', '=']);
            let own = trimmed.strip_prefix(name).map(|r| r.trim_start_matches([' ', ':', '-', ',']));
            let candidate = own.filter(|r| r.len() < trimmed.len()).unwrap_or(trimmed);
            if !skip && candidate.split_whitespace().count() >= 2 && candidate.chars().any(char::is_alphabetic) {
                help.summary = clip_summary(candidate);
            }
        }
        // Machine-readable output.
        if has_flag(line, "--json") {
            add(&mut help, Kind::Json, &["--json"]);
        } else if line.contains("-j[son]") {
            add(&mut help, Kind::Json, &["-j"]);
        } else if lower.contains("json") {
            if has_flag(line, "-j") {
                add(&mut help, Kind::Json, &["-j"]);
            } else if has_flag(line, "--output") {
                add(&mut help, Kind::Json, &["--output", "json"]);
            } else if has_flag(line, "-o") {
                add(&mut help, Kind::Json, &["-o", "json"]);
            }
        }
        if has_flag(line, "--terse") || (lower.contains("terse") && has_flag(line, "-t")) {
            add(&mut help, Kind::Tsv, &[if has_flag(line, "-t") { "-t" } else { "--terse" }]);
        }
        for flag in ["--parseable", "--parsable"] {
            if has_flag(line, flag) {
                add(&mut help, Kind::Lines, &[flag]);
            }
        }
        // `-0` ends each line of output with a NUL; where it says how the input is read
        // (`cpio -0`, `xargs -0`) it is not a way to print.
        if has_flag(line, "-0") && (lower.contains("nul") || lower.contains("zero") || lower.contains("\\0")) && !lower.contains("input") {
            add(&mut help, Kind::Lines, &["-0"]);
        }
        // Subcommands: `OBJECT := { link | address | route }` on one line ...
        if let Some((_, list)) = line.split_once(":=") {
            if let Some(inner) = list.trim().strip_prefix('{') {
                for w in inner.trim_end_matches('}').split('|').map(str::trim) {
                    if is_subcommand(w) && help.subs.len() < SUB_WORDS && !help.subs.iter().any(|s| s == w) {
                        help.subs.push(w.to_string());
                    }
                }
            }
        }
        // ... or the first word of each indented line under a heading that says "commands".
        let heading = !line.starts_with([' ', '\t']) && lower.trim_end().trim_end_matches(':').ends_with("commands");
        if heading {
            in_commands = true;
        } else if in_commands && line.starts_with([' ', '\t']) {
            let first = trimmed.split([' ', '\t', ',']).next().unwrap_or("");
            if is_subcommand(first) && help.subs.len() < SUB_WORDS && !help.subs.iter().any(|s| s == first) {
                help.subs.push(first.to_string());
            }
        } else if !trimmed.is_empty() {
            in_commands = false;
        }
    }
    if help.summary.eq_ignore_ascii_case(name) {
        help.summary.clear();
    }
    help
}

/// The names defined in a set of entries, for a caller that only needs to know which
/// commands are covered.
pub fn names(entries: &[Entry]) -> HashSet<&str> {
    entries.iter().map(|e| e.name.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "#! catalog 1\n\
        ip \"show and change interfaces, addresses, routes\" v6.12\n  json -j   # machine output flag\n  sub link addr route neigh\n  try ip -br addr\n\
        nmcli \"NetworkManager client\" root=no\n  tsv -t -f <fields>\n  sub dev wifi con radio\n  destructive radio con delete\n";

    fn error(src: &str) -> String {
        let d = parse(src).1;
        assert_eq!(d.len(), 1, "{src}: {d:?}");
        format!("{}: {}", d[0].line, d[0].msg)
    }

    #[test]
    fn the_sample_of_the_design_parses_and_renders_back() {
        let (e, d) = parse(SAMPLE);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].name.as_str(), e[0].version.as_deref(), e[0].root), ("ip", Some("6.12"), None));
        assert_eq!(e[0].lines[0], Line { kind: Kind::Json, words: vec!["-j".into()] });
        assert_eq!(e[0].lines[2].words, ["ip", "-br", "addr"]);
        assert_eq!((e[1].root, e[1].lines.len()), (Some(false), 3));
        assert_eq!(e[1].lines[0].words, ["-t", "-f", "<fields>"]);
        // Rendered, then parsed again: the same entries.
        let text: String = e.iter().map(Entry::render).collect();
        assert_eq!(e[0].render(), "ip \"show and change interfaces, addresses, routes\" v6.12\n  json -j\n  sub link addr route neigh\n  try ip -br addr\n");
        let (again, d) = parse(&text);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(again.iter().map(|x| (&x.name, &x.summary, &x.lines)).collect::<Vec<_>>(), e.iter().map(|x| (&x.name, &x.summary, &x.lines)).collect::<Vec<_>>());
    }

    #[test]
    fn words_that_need_quotes_survive_a_round_trip() {
        let mut e = Entry { name: "[".into(), summary: "say \"hi\" \\ back".into(), ..Entry::default() };
        e.push(Kind::Try, vec!["[".into(), "-f".into(), "a b".into(), "#x".into(), "it's".into(), "]".into()]);
        let (back, d) = parse(&e.render());
        assert!(d.is_empty(), "{}: {d:?}", e.render());
        assert_eq!((back[0].summary.as_str(), &back[0].lines), (e.summary.as_str(), &e.lines));
        // A package-qualified name, as the builder's sources may write it.
        let (q, d) = parse("ip@iproute2 \"Show and change the network\"\n  json -j\nip \"Show the network\"\n");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!((q[0].package.as_deref(), q[1].package.as_deref()), (Some("iproute2"), None));
        assert_eq!(q[0].render(), "ip@iproute2 \"Show and change the network\"\n  json -j\n");
    }

    #[test]
    fn errors_name_the_line() {
        let long = "w ".repeat(13);
        for (bad, msg) in [
            ("a", "1: `a` needs a summary in quotes"),
            ("a summary", "1: `a` needs a summary in quotes"),
            ("'a' \"s\"", "1: a command name must be a bare word"),
            ("a/b \"s\"", "1: bad command name `a/b`"),
            ("-a \"s\"", "1: bad command name `-a`"),
            ("a@ \"s\"", "1: bad package name in `a@`"),
            ("a \"\"", "1: a summary cannot be empty"),
            ("a \"s\" v", "1: unexpected `v`"),
            ("a \"s\" root=maybe", "1: unexpected `root=maybe`"),
            ("a \"s\" v1 v2", "1: unexpected `v2`"),
            ("a \"s\" extra", "1: unexpected `extra`"),
            ("a \"s\"\n  flags -j", "2: unknown line `flags`"),
            ("a \"s\"\n  json", "2: `json` needs at least one word"),
            ("  json -j", "1: an indented line needs an entry above it"),
            ("a \"s\"\n\na \"t\"", "3: command `a` is already defined on line 1"),
            ("a \"unterminated", "1: unterminated \""),
            ("#! catalog 2\na \"s\"", "1: catalog format 2 is newer than this vw (format 1)"),
            ("#! catalog x", "1: expected `#! catalog <number>`"),
        ] {
            assert!(error(bad).starts_with(msg), "{bad:?}: {}", error(bad));
        }
        assert!(error(&format!("a \"{long}\"")).contains("at most 12 words, this one is 13"));
        assert!(error(&format!("a \"{}\"", "x".repeat(81))).contains("at most 80 characters, this one is 81"));
        // The eighth line of an entry is one too many; the entry keeps the first seven.
        let many = format!("a \"s\"\n{}", "  see b\n".repeat(8));
        let (e, d) = parse(&many);
        assert_eq!((e[0].lines.len(), d.len()), (7, 1));
        assert!(d[0].msg.contains("more than 8 lines"));
        // A line after a bad first line is not attached to the entry before it.
        let (e, d) = parse("a \"s\"\nb\n  json -j\n");
        assert_eq!((e.len(), e[0].lines.len(), d.len()), (1, 0, 2));
    }

    #[test]
    fn a_summary_is_cut_at_a_word() {
        assert_eq!(clip_summary("Size optimized toolbox of many common UNIX utilities."), "Size optimized toolbox of many common UNIX utilities");
        assert_eq!(clip_summary("one two three four five six seven eight nine ten eleven twelve thirteen"), "one two three four five six seven eight nine ten eleven twelve");
        let long = clip_summary(&"abcdefghi ".repeat(12));
        assert_eq!((long.chars().count(), long.split(' ').count()), (79, 8));
        assert_eq!(clip_summary("a\tb\x1b[0m\nc"), "a b [0m c");
        assert_eq!(clip_summary(" \n "), "");
        assert!(summary_problem(&clip_summary(&"é".repeat(200))).is_some(), "one word longer than a summary leaves nothing");
        assert_eq!(clip_summary(&"é".repeat(200)), "");
    }

    fn cat(src: &str) -> Vec<Entry> {
        let (e, d) = parse(src);
        assert!(d.is_empty(), "{d:?}");
        e
    }

    fn found(entries: &[Entry], query: &str) -> Vec<String> {
        let words: Vec<String> = query.split(' ').map(str::to_string).collect();
        find(entries, &words).iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn find_ranks_name_then_summary_then_subcommands() {
        let e = cat("ls \"List directory contents\"\n\
            lsblk \"List information about block devices\"\n  json --json\n\
            list \"A command that is called list\"\n\
            iw \"Show and manipulate wireless devices\"\n  sub dev phy reg list\n\
            nmcli \"Manage the network configuration using NetworkManager\"\n  sub dev wifi con radio\n  try nmcli -t -f ssid,signal dev wifi list\n\
            wifi-menu \"Pick a wireless network\"\n\
            df \"Display an overview of the filesystem disk space usage\"\n");
        // The name first; then both words (nmcli: a subcommand and its sample call); then
        // one word, by its place (name, summary, subcommand) and the shorter name.
        assert_eq!(found(&e, "wifi list"), ["list", "nmcli", "wifi-menu", "ls", "lsblk", "iw"]);
        assert_eq!(found(&e, "list"), ["list", "ls", "lsblk", "iw", "nmcli"]);
        // Case and punctuation do not matter; a word and its plural are the same word.
        assert_eq!(found(&e, "Disk, usage"), ["df"]);
        assert_eq!(found(&e, "networks"), ["nmcli", "wifi-menu"]);
        assert_eq!(found(&e, "device"), ["iw", "lsblk"]);
        // Not every word that begins with another is a form of it.
        assert!(related("listing", "list") && related("mount", "mounted") && !related("listen", "list") && !related("ip", "ips"));
        // A short word matches only itself.
        assert_eq!(found(&e, "li"), [] as [&str; 0]);
        assert_eq!(found(&e, "nothing-like-this"), [] as [&str; 0]);
        assert_eq!(found(&e, ""), [] as [&str; 0]);
    }

    #[test]
    fn find_ranks_literal_names_with_punctuation_first() {
        let e = cat("service \"Manage services\"\n\
            rc-service \"Manage an OpenRC service\"\n\
            mkfs \"Build a filesystem\"\n\
            mkfs.ext4 \"Build an ext4 filesystem\"\n\
            clang \"Compile C\"\n\
            clang++ \"Compile C++\"\n");
        let queries = [
            "rc-service",
            "RC-SERVICE",
            "mkfs.ext4",
            "clang++",
            "rc service",
        ];
        assert_eq!(
            queries.map(|q| found(&e, q)),
            [
                ["rc-service", "service"],
                ["rc-service", "service"],
                ["mkfs.ext4", "mkfs"],
                ["clang++", "clang"],
                ["service", "rc-service"],
            ]
        );
    }

    #[test]
    fn find_matches_literal_names_without_alphanumeric_tokens() {
        let e = cat("[ \"Test a condition\"\n\
            test \"Test a condition\"\n");
        assert_eq!(found(&e, "["), ["["]);
        assert!(found(&e, "]").is_empty());
    }

    #[test]
    fn the_apk_database_names_the_owner() {
        let db = ApkDb::parse(
            "C:Q1abc=\nP:busybox\nV:1.37.0-r20\nA:x86_64\nT:Size optimized toolbox of many common UNIX utilities\nF:bin\nR:busybox\na:0:0:755\nZ:Q1x=\nF:etc\nR:securetty\n\n\
             P:iproute2-minimal\nV:6.17.0-r0\nT:IP Routing Utilities (/sbin/ip only)\nF:sbin\nR:ip\nR:bridge\n\n\
             P:empty\nV:1\nT:nothing\n\n",
        );
        let o = db.owner("/bin/busybox").unwrap();
        assert_eq!((o.name.as_str(), o.upstream_version()), ("busybox", "1.37.0"));
        assert_eq!(db.owner("sbin/ip").map(|p| p.description.as_str()), Some("IP Routing Utilities (/sbin/ip only)"));
        assert_eq!(db.owner("/sbin/bridge").map(|p| p.name.as_str()), Some("iproute2-minimal"));
        assert!(db.owner("/bin/ls").is_none() && db.owner("/etc").is_none());
        assert_eq!(Package { version: "2.0-rc1".into(), ..Package::default() }.upstream_version(), "2.0-rc1");
        assert!(ApkDb::parse("").is_empty() && !db.is_empty());
    }

    #[test]
    fn descriptions_come_from_the_commands_database() {
        let d = descriptions("# c\nhtop apk htop \"Display dynamic real-time information about running processes\"\nfdfind alias fd\nrg deb ripgrep\nbroken line here\napt note \"use: ao\"\n");
        assert_eq!(d, [("htop".to_string(), "Display dynamic real-time information about running processes".to_string())]);
    }

    #[test]
    fn help_of_a_busybox_applet() {
        let h = scan_help("add-shell", "BusyBox v1.37.0 (2026-01-01 00:00:00 UTC) multi-call binary.\n\nUsage: add-shell SHELL...\n\nAdd SHELLs to /etc/shells\n");
        assert_eq!(h, Help { summary: "Add SHELLs to /etc/shells".into(), ..Help::default() });
        let h = scan_help("xargs", "Usage: xargs [OPTIONS] [PROG ARGS]\n\nRun PROG on every item given by stdin\n\n\t-0\tNUL terminated input\n\t-t\tPrint the command on stderr before execution\n");
        assert_eq!(h.summary, "Run PROG on every item given by stdin");
        // -0 there is how the input is read, not a way to print.
        assert_eq!(h.machine, []);
        let h = scan_help("env", "Usage: env [-i0] [-u NAME]... [-] [NAME=VALUE]... [PROG ARGS]\n\nPrint current environment or run PROG after setting up environment\n\n\t-0\tNUL terminated output\n");
        assert_eq!(h.machine, [Line { kind: Kind::Lines, words: vec!["-0".into()] }]);
    }

    #[test]
    fn help_with_machine_flags_and_subcommands() {
        let h = scan_help(
            "lsblk",
            "\nUsage:\n lsblk [options] [<device> ...]\n\nList information about block devices.\n\nOptions:\n -J, --json           use JSON output format\n -o, --output <list>  output columns\n -P, --pairs          use key=\"value\" output format\n",
        );
        assert_eq!(h.summary, "List information about block devices");
        assert_eq!(h.machine, [Line { kind: Kind::Json, words: vec!["--json".into()] }]);
        let h = scan_help(
            "ip",
            "Usage: ip [ OPTIONS ] OBJECT { COMMAND | help }\nwhere  OBJECT := { address | link | route | neighbor | rule | netns }\n       OPTIONS := { -V[ersion] | -s[tatistics] | -j[son] | -p[retty] |\n                    -o[neline] | -br[ief] }\n",
        );
        assert_eq!(h.subs, ["address", "link", "route", "neighbor", "rule", "netns"]);
        assert_eq!(h.machine, [Line { kind: Kind::Json, words: vec!["-j".into()] }]);
        assert!(h.summary.is_empty(), "a line of syntax is not a summary: {h:?}");
        let h = scan_help(
            "nmcli",
            "Usage: nmcli [OPTIONS] OBJECT { COMMAND | help }\n\nOPTIONS\n  -o, --overview     overview mode\n  -t, --terse        terse output\n\nOBJECT\n  g[eneral]       NetworkManager's general status and operations\n",
        );
        assert_eq!(h.machine, [Line { kind: Kind::Tsv, words: vec!["-t".into()] }]);
        let h = scan_help(
            "tool",
            "tool - does a thing with files\n\nCommands:\n  list, ls   list things\n  add        add a thing\n  --flag     not a command\n  Remove     not lower case\n\nOther:\n  zzz        not under commands\n\n  -o, --output FORMAT  one of text, json\n  -j N       parallel jobs\n",
        );
        assert_eq!(h.summary, "does a thing with files");
        assert_eq!(h.subs, ["list", "add"]);
        assert_eq!(h.machine, [Line { kind: Kind::Json, words: vec!["--output".into(), "json".into()] }]);
        // Escape sequences in the text do not reach an entry.
        let h = scan_help("x", "\x1b[1mBold program title\x1b[0m\n");
        assert!(!h.summary.contains('\x1b'), "{h:?}");
        // Nothing useful: nothing found.
        assert_eq!(scan_help("true", ""), Help::default());
        assert_eq!(scan_help("tmux", "usage: tmux [-2CDlNuVv] [-c shell-command] [-f file]\n            [command [flags]]\n"), Help::default());
    }
}
