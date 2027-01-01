//! Line lexer and parser. One statement per line, no shell involved.
use crate::ast::*;

#[derive(Debug, Clone, PartialEq)]
pub struct Diag {
    pub line: usize,
    pub col: usize,
    pub warn: bool,
    pub msg: String,
}

impl Diag {
    pub fn err(line: usize, col: usize, msg: impl Into<String>) -> Diag {
        Diag { line, col, warn: false, msg: msg.into() }
    }
    pub fn warn(line: usize, col: usize, msg: impl Into<String>) -> Diag {
        Diag { line, col, warn: true, msg: msg.into() }
    }
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some('a'..='z')) && c.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_'))
}

fn ident_at(c: &[char], mut i: usize) -> Option<(String, usize)> {
    let s = i;
    if !matches!(c.get(i), Some('a'..='z')) {
        return None;
    }
    while matches!(c.get(i), Some('a'..='z' | '0'..='9' | '_')) {
        i += 1;
    }
    Some((c[s..i].iter().collect(), i))
}

/// Split text into literal parts and `{id}` / `{id.field}` placeholders; a `!` right
/// before the `}` marks a raw placeholder (`{id!}`, `{id.field!}`).
/// `{{` and `}}` are literal braces; any other `{` stays literal.
fn scan(text: &str) -> Vec<Part> {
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
            if let Some((id, mut j)) = ident_at(&c, i + 1) {
                let mut field = None;
                if c.get(j) == Some(&'.') {
                    if let Some((f, k)) = ident_at(&c, j + 1) {
                        field = Some(f);
                        j = k;
                    }
                }
                let raw = c.get(j) == Some(&'!');
                if raw {
                    j += 1;
                }
                if c.get(j) == Some(&'}') {
                    if !lit.is_empty() {
                        parts.push(Part::Lit(std::mem::take(&mut lit)));
                    }
                    parts.push(Part::Ph(Placeholder { id, field, raw }));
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

/// Tokenize one line into words. Quotes only group (no expansion of any kind):
/// '...' literal; "..." with \" and \\ escapes; `#` at a word start begins a comment.
pub fn lex_line(line: &str, ln: usize) -> Result<Vec<Word>, Diag> {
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
        let start = i;
        let (mut text, mut quoted) = (String::new(), false);
        while i < c.len() && !c[i].is_whitespace() {
            match c[i] {
                q @ ('\'' | '"') => {
                    quoted = true;
                    let at = i;
                    i += 1;
                    loop {
                        if i >= c.len() {
                            return Err(Diag::err(ln, at + 1, format!("unterminated {q}")));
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
        out.push(Word { parts: scan(&text), text, quoted, line: ln, col: start + 1 });
    }
    Ok(out)
}

impl Word {
    fn bare(&self, s: &str) -> bool {
        !self.quoted && self.text == s
    }
    fn is_op(&self) -> bool {
        self.bare("<-") || self.bare("->") || self.bare("|")
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Req {
    No,
    Opt,
    Yes,
}

/// (id, label, source, action, range)
fn spec(k: Kind) -> (Req, Req, Req, Req, bool) {
    use Req::*;
    match k {
        Kind::Text => (Opt, Opt, Opt, No, false),
        Kind::Table | Kind::List | Kind::Chart | Kind::Log => (Yes, Opt, Yes, No, false),
        Kind::Image => (Opt, No, Yes, No, false),
        Kind::Form => (Yes, Opt, No, Yes, false),
        Kind::Field => (Yes, Opt, No, No, false),
        Kind::Button => (Opt, Yes, No, Yes, false),
        Kind::Toggle => (Yes, Opt, Yes, Yes, false),
        Kind::Slider => (Yes, Opt, Opt, Yes, true),
    }
}

fn parse_every(s: &str) -> Option<u64> {
    let (n, unit) = s.split_at(s.len().checked_sub(1)?);
    let n: u64 = n.parse().ok().filter(|n| *n > 0)?;
    match unit {
        "s" => Some(n),
        "m" => Some(n * 60),
        _ => None,
    }
}

fn command(ws: &[Word], at: (usize, usize), what: &str) -> Result<Command, Diag> {
    let Some(first) = ws.first() else {
        return Err(Diag::err(at.0, at.1, format!("empty {what} command")));
    };
    if first.literal().is_none() {
        return Err(Diag::err(first.line, first.col, "command name cannot contain a placeholder"));
    }
    Ok(Command { argv: ws.to_vec() })
}

fn stage(ws: &[Word], at: (usize, usize)) -> Result<Stage, Diag> {
    let Some(h) = ws.first() else {
        return Err(Diag::err(at.0, at.1, "empty stage after `|`"));
    };
    let arity = |n: usize| -> Result<(), Diag> {
        if ws.len() == n + 1 {
            Ok(())
        } else {
            Err(Diag::err(h.line, h.col, format!("`{}` takes {n} argument(s)", h.text)))
        }
    };
    let lit = |i: usize| ws[i].literal().unwrap_or_default();
    if h.quoted {
        return Err(Diag::err(h.line, h.col, "unknown stage"));
    }
    match h.text.as_str() {
        "lines" => arity(0).map(|_| Stage::Lines),
        "json" => arity(0).map(|_| Stage::Json),
        "sep" => arity(1).map(|_| Stage::Sep((lit(1) != "ws").then(|| lit(1)))),
        "skip" => {
            arity(1)?;
            lit(1)
                .parse()
                .map(Stage::Skip)
                .map_err(|_| Diag::err(ws[1].line, ws[1].col, "`skip` needs a number"))
        }
        "cols" => {
            arity(1)?;
            let names: Vec<String> = lit(1).split(',').map(String::from).collect();
            match names.iter().find(|n| !is_ident(n)) {
                Some(n) => Err(Diag::err(ws[1].line, ws[1].col, format!("bad column name `{n}`"))),
                None => Ok(Stage::Cols(names)),
            }
        }
        o => Err(Diag::err(h.line, h.col, format!("unknown stage `{o}` (lines|json|sep|cols|skip)"))),
    }
}

fn widget(kind: Kind, kw: &Word, toks: &[Word], form: &Option<String>) -> Result<Widget, Diag> {
    let at = (kw.line, kw.col);
    let k = kind.kw();
    let mut toks = toks.to_vec();
    let (mut confirm, mut root, mut every) = (None, false, None);
    // Trailing modifiers, in any order.
    loop {
        let n = toks.len();
        if confirm.is_none() && n >= 1 && toks[n - 1].bare("confirm") {
            confirm = toks.pop();
        } else if !root && n >= 1 && toks[n - 1].bare("root") && toks.iter().any(|t| t.bare("->")) {
            // Only of an action: `<- ps -u root` has it as an argument.
            toks.pop();
            root = true;
        } else if every.is_none() && n >= 2 && toks[n - 2].bare("every") {
            let t = toks.pop().unwrap();
            let s = parse_every(&t.text).filter(|_| !t.quoted).ok_or_else(|| {
                Diag::err(t.line, t.col, "interval must look like 5s or 2m")
            })?;
            toks.pop();
            every = Some(s);
        } else {
            break;
        }
    }
    // Operators: <- [| ...] [-> ...]
    let ops: Vec<usize> = (0..toks.len()).filter(|&i| toks[i].is_op()).collect();
    let find = |s: &str| ops.iter().copied().filter(|&i| toks[i].bare(s)).collect::<Vec<_>>();
    let (src_i, act_i) = (find("<-"), find("->"));
    for v in [&src_i, &act_i] {
        if v.len() > 1 {
            let t = &toks[v[1]];
            return Err(Diag::err(t.line, t.col, format!("duplicate `{}`", t.text)));
        }
    }
    if let (Some(&s), Some(&a)) = (src_i.first(), act_i.first()) {
        if a < s {
            return Err(Diag::err(toks[a].line, toks[a].col, "`<-` must come before `->`"));
        }
    }
    let head_end = ops.first().copied().unwrap_or(toks.len());
    let act_at = act_i.first().copied();
    let src_end = act_at.unwrap_or(toks.len());
    for &i in &ops {
        if toks[i].bare("|") && (src_i.is_empty() || i > src_end) {
            return Err(Diag::err(toks[i].line, toks[i].col, "`|` is only allowed in a `<-` source"));
        }
    }

    let source = match src_i.first() {
        None => None,
        Some(&s) => {
            let body = &toks[s + 1..src_end];
            let segs: Vec<&[Word]> = body.split(|t| t.bare("|")).collect();
            let cmd = command(segs[0], (toks[s].line, toks[s].col), "source")?;
            let stages = segs[1..]
                .iter()
                .map(|g| stage(g, (toks[s].line, toks[s].col)))
                .collect::<Result<Vec<_>, _>>()?;
            if stages.iter().any(|s| matches!(s, Stage::Sep(_)))
                && !stages.iter().any(|s| matches!(s, Stage::Cols(_)))
            {
                return Err(Diag::err(toks[s].line, toks[s].col, "`sep` needs a `cols` stage"));
            }
            Some(Source { cmd, stages, every })
        }
    };
    let action = match act_at {
        None => None,
        Some(a) => Some(Action {
            cmd: command(&toks[a + 1..], (toks[a].line, toks[a].col), "action")?,
            root,
            confirm: confirm.is_some() || root,
        }),
    };

    let (rid, rlabel, rsrc, ract, rrange) = spec(kind);
    let chk = |r: Req, have: bool, what: &str| -> Result<(), Diag> {
        match (r, have) {
            (Req::Yes, false) => Err(Diag::err(at.0, at.1, format!("`{k}` needs {what}"))),
            (Req::No, true) => Err(Diag::err(at.0, at.1, format!("`{k}` takes no {what}"))),
            _ => Ok(()),
        }
    };
    chk(rsrc, source.is_some(), "`<- command`")?;
    chk(ract, action.is_some(), "`-> command`")?;
    if let Some(c) = &confirm {
        if action.is_none() {
            return Err(Diag::err(c.line, c.col, "`confirm` only applies to an action (`->`)"));
        }
    }
    if every.is_some() && source.is_none() {
        return Err(Diag::err(at.0, at.1, "`every` only applies to a source (`<-`)"));
    }

    // Head: [id] ["label"] [min max]
    let head = &toks[..head_end];
    let mut i = 0;
    let (mut id, mut id_pos) = (None, at);
    if let Some(t) = head.first() {
        if !t.quoted && is_ident(&t.text) {
            id = Some(t.text.clone());
            id_pos = (t.line, t.col);
            i = 1;
        }
    }
    chk(rid, id.is_some(), "an id")?;
    let mut label = None;
    if let Some(t) = head.get(i).filter(|t| t.quoted) {
        if t.placeholders().next().is_some() {
            return Err(Diag::err(t.line, t.col, "placeholders are not allowed in labels"));
        }
        label = Some(t.text.clone());
        i += 1;
    }
    chk(rlabel, label.is_some(), "a \"label\"")?;
    let mut range = None;
    if rrange {
        let num = |j: usize| head.get(j).filter(|t| !t.quoted).and_then(|t| t.text.parse::<i64>().ok());
        match (num(i), num(i + 1)) {
            (Some(a), Some(b)) if a < b => {
                range = Some((a, b));
                i += 2;
            }
            _ => return Err(Diag::err(at.0, at.1, "`slider` needs `min max` (integers, min < max)")),
        }
    }
    if let Some(t) = head.get(i) {
        return Err(Diag::err(t.line, t.col, format!("unexpected `{}`", t.text)));
    }
    if kind == Kind::Text && label.is_none() && source.is_none() {
        return Err(Diag::err(at.0, at.1, "`text` needs a \"string\" or `<- command`"));
    }
    let form = if kind == Kind::Field {
        Some(form.clone().ok_or_else(|| Diag::err(at.0, at.1, "`field` outside a `form`"))?)
    } else {
        None
    };
    Ok(Widget { kind, id, id_pos, label, range, source, action, form, line: at.0, col: at.1 })
}

/// Parse a whole file. Collects every line-level error and keeps going.
pub fn parse(src: &str) -> (View, Vec<Diag>) {
    let (mut v, mut diags) = (View::default(), vec![]);
    let (mut seen_header, mut cur_form) = (false, None);
    for (n, line) in src.lines().enumerate() {
        let ln = n + 1;
        let toks = match lex_line(line, ln) {
            Ok(t) => t,
            Err(d) => {
                diags.push(d);
                continue;
            }
        };
        let Some(kw) = toks.first() else { continue };
        if kw.quoted || !kw.parts.iter().all(|p| matches!(p, Part::Lit(_))) {
            diags.push(Diag::err(ln, kw.col, "a line must start with a keyword"));
            continue;
        }
        if kw.text == "view" {
            let ok = toks.len() == 2 && toks[1].quoted && toks[1].placeholders().next().is_none();
            if seen_header {
                diags.push(Diag::err(ln, kw.col, "duplicate `view` header"));
            } else if !ok {
                diags.push(Diag::err(ln, kw.col, "header must be `view \"Title\"`"));
            } else {
                v.title = toks[1].text.clone();
            }
            seen_header = true;
            continue;
        }
        if !seen_header {
            diags.push(Diag::err(ln, kw.col, "missing `view \"Title\"` header"));
            seen_header = true;
        }
        let Some(kind) = Kind::from_kw(&kw.text) else {
            diags.push(Diag::err(ln, kw.col, format!("unknown keyword `{}`", kw.text)));
            continue;
        };
        match widget(kind, kw, &toks[1..], &cur_form) {
            Ok(w) => {
                if kind == Kind::Form {
                    cur_form = w.id.clone();
                } else if kind != Kind::Field {
                    cur_form = None;
                }
                v.widgets.push(w);
            }
            Err(d) => diags.push(d),
        }
    }
    if !seen_header {
        diags.push(Diag::err(1, 1, "missing `view \"Title\"` header"));
    }
    (v, diags)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(l: &str) -> Vec<String> {
        lex_line(l, 1).unwrap().into_iter().map(|w| w.text).collect()
    }

    #[test]
    fn quoting_rules() {
        assert_eq!(words(r#"a 'b c' "d \"e\" \\ \n" f'g h'i"#), ["a", "b c", "d \"e\" \\ \\n", "fg hi"]);
        assert_eq!(words("a # comment 'x"), ["a"]);
        assert_eq!(words("a#b '#c'"), ["a#b", "#c"]);
        assert_eq!(words("x; y && z $(w) `v` > f"), ["x;", "y", "&&", "z", "$(w)", "`v`", ">", "f"]);
        assert!(lex_line("a 'b", 3).is_err());
    }

    #[test]
    fn raw_placeholder_grammar() {
        let ph = |t: &str| -> Vec<(String, bool)> {
            lex_line(t, 1).unwrap()[0].placeholders().map(|p| (p.name(), p.raw)).collect()
        };
        assert_eq!(ph("{x}"), [("x".to_string(), false)]);
        assert_eq!(ph("{x!}"), [("x".to_string(), true)]);
        assert_eq!(ph("{t.a!}"), [("t.a".to_string(), true)]);
        assert_eq!(ph("a{t.a!}b{y}"), [("t.a".to_string(), true), ("y".to_string(), false)]);
        // `!` anywhere else is not a placeholder: the text stays literal.
        for t in ["{!x}", "{x!!}", "{x !}", "{x.!}", "{x!.f}", "{{x!}}"] {
            assert!(ph(t).is_empty(), "{t}");
        }
    }

    #[test]
    fn pipe_is_a_stage_not_a_shell_pipe() {
        let (v, d) = parse("view \"t\"\ntable t <- ls -l | cols a,b | sep :\n");
        assert!(d.is_empty(), "{d:?}");
        let s = v.widgets[0].source.as_ref().unwrap();
        assert_eq!(s.cmd.argv.len(), 2); // ls -l
        assert_eq!(s.stages, [Stage::Cols(vec!["a".into(), "b".into()]), Stage::Sep(Some(":".into()))]);
        // A quoted pipe is a plain argument.
        let (v, d) = parse("view \"t\"\nlog l <- echo '|' x\n");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(v.widgets[0].source.as_ref().unwrap().cmd.argv.len(), 3);
    }

    #[test]
    fn modifiers_and_errors() {
        let (v, d) = parse("view \"t\"\ntable t <- ls every 2m\nbutton \"x\" -> rm -rf /tmp/x confirm\n");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(v.widgets[0].source.as_ref().unwrap().every, Some(120));
        assert!(v.widgets[1].action.as_ref().unwrap().confirm);
        // `root` is a modifier of an action, in any place among them, and asks first.
        for (line, argv, root) in [
            ("button \"x\" -> id root", 1, true),
            ("button \"x\" -> id root confirm", 1, true),
            ("button \"x\" -> id -u root root", 3, true),
            ("button \"x\" -> id 'root'", 2, false),
            ("toggle x <- ps -u root -> id confirm every 5s root", 1, true),
        ] {
            let (v, d) = parse(&format!("view \"t\"\n{line}\n"));
            assert!(d.is_empty(), "{line}: {d:?}");
            let a = v.widgets[0].action.as_ref().unwrap();
            assert_eq!((a.cmd.argv.len(), a.root, a.confirm), (argv, root, root), "{line}");
        }
        let (v, d) = parse("view \"t\"\ntable t <- ps -u root every 5s\n");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(v.widgets[0].source.as_ref().unwrap().cmd.argv.len(), 3);
        let (_, d) = parse("view \"t\"\ntabela t <- ls\n");
        assert_eq!((d[0].line, d[0].col), (2, 1));
        let (_, d) = parse("view \"t\"\nfield x\n");
        assert!(d[0].msg.contains("outside a `form`"));
    }
}
