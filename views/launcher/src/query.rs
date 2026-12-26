//! The typed line (D08.10, "Query syntax"): the first word is matched against the sources,
//! the rest are arguments. The line is split with the lexer of the views and nothing else:
//! words, `'..'`, `".."` with `\"` and `\\`; no variable, glob, tilde or command
//! substitution, no pipe. As in a view, a `#` at the start of a word begins a comment.
use view_core::parse::lex_line;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// The line without the leading space and the leading `?`, and without blanks around it.
    pub line: String,
    /// The first word, after quote removal. Empty when nothing was typed.
    pub first: String,
    /// The other words, each one argument, as typed (after quote removal).
    pub args: Vec<String>,
    /// A leading `?`: the agent row comes first (the row itself is not built by this crate yet).
    pub ask_agent: bool,
    /// A leading space: the line is kept out of the history.
    pub private: bool,
    /// The line holds shell syntax outside quotes: `|`, `>`, `&&`, `;` or `$(`.
    pub shell_syntax: bool,
    /// The line does not split (a quote is not closed): rows are still matched by the first
    /// word, but none of them resolves to an action.
    pub error: Option<String>,
}

impl Query {
    pub fn is_empty(&self) -> bool {
        self.line.is_empty()
    }

    /// All the words, one space between them: what a row that takes no arguments (a view, a
    /// system action such as `power off`) is matched against.
    pub fn whole(&self) -> String {
        let mut s = self.first.clone();
        for a in &self.args {
            s.push(' ');
            s.push_str(a);
        }
        s
    }
}

/// Shell syntax outside quotes. Quotes are read as the lexer reads them.
fn shell_syntax(line: &str) -> bool {
    let c: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            q @ ('\'' | '"') => {
                i += 1;
                while i < c.len() && c[i] != q {
                    if q == '"' && c[i] == '\\' && matches!(c.get(i + 1), Some('"' | '\\')) {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '|' | '>' | ';' => return true,
            '&' if c.get(i + 1) == Some(&'&') => return true,
            '$' if c.get(i + 1) == Some(&'(') => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// What follows the first word of a line (no marks at its start), as it was typed: the
/// arguments, with their quotes. Empty when there is one word or none. A line that does
/// not split (a quote is not closed) is cut at its first blank.
pub fn after_first_word(line: &str) -> &str {
    let line = line.trim();
    let from_char = |n: usize| line.char_indices().nth(n).map_or("", |(i, _)| &line[i..]);
    match lex_line(line, 1) {
        Ok(words) => words.get(1).map_or("", |w| from_char(w.col - 1)),
        Err(_) => line.split_once(char::is_whitespace).map_or("", |(_, rest)| rest.trim_start()),
    }
}

pub fn parse(typed: &str) -> Query {
    let private = typed.starts_with(' ');
    let mut line = typed.trim();
    let ask_agent = line.starts_with('?');
    if ask_agent {
        line = line[1..].trim_start();
    }
    let mut q = Query { line: line.to_string(), ask_agent, private, shell_syntax: shell_syntax(line), ..Query::default() };
    match lex_line(line, 1) {
        Ok(words) => {
            let mut words = words.into_iter().map(|w| w.text);
            q.first = words.next().unwrap_or_default();
            q.args = words.collect();
        }
        Err(d) => {
            q.first = line.split_whitespace().next().unwrap_or("").replace(['\'', '"'], "");
            q.error = Some(d.msg);
        }
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_quotes() {
        let q = parse("grep -r 'a b' \"c \\\"d\\\"\" e");
        assert_eq!(q.first, "grep");
        assert_eq!(q.args, ["-r", "a b", "c \"d\"", "e"]);
        assert!(!q.shell_syntax && !q.ask_agent && !q.private && q.error.is_none());
        assert_eq!(parse("power   off").whole(), "power off");
        // Nothing is expanded: these are the arguments, as typed.
        assert_eq!(parse("ls ~ $HOME *.txt {x}").args, ["~", "$HOME", "*.txt", "{x}"]);
        // A comment, as in a view.
        assert_eq!(parse("ls a #b c").args, ["a"]);
        assert!(parse("").is_empty() && parse("   ").is_empty());
        assert_eq!(parse("''").first, "");
        assert!(!parse("''").is_empty());
    }

    #[test]
    fn what_follows_the_first_word() {
        assert_eq!(after_first_word("grep -r 'a b'  c"), "-r 'a b'  c");
        assert_eq!(after_first_word("'my prog' x"), "x");
        assert_eq!(after_first_word("più  è"), "è");
        assert_eq!(after_first_word("tmux"), "");
        assert_eq!(after_first_word("  "), "");
        assert_eq!(after_first_word("vim \"my file"), "\"my file");
        // A comment is not an argument.
        assert_eq!(after_first_word("ls #x"), "");
    }

    #[test]
    fn the_marks_at_the_start() {
        let q = parse(" secret --token x");
        assert!(q.private);
        assert_eq!((q.line.as_str(), q.first.as_str()), ("secret --token x", "secret"));
        let q = parse("?how do I");
        assert!(q.ask_agent && !q.private);
        assert_eq!((q.line.as_str(), q.first.as_str()), ("how do I", "how"));
        let q = parse(" ? tm");
        assert!(q.ask_agent && q.private);
        assert_eq!(q.first, "tm");
    }

    #[test]
    fn shell_syntax_is_seen_outside_quotes_only() {
        for line in ["ls; touch pwn", "ls | wc", "ls > f", "a && b", "echo $(id)", "ls;"] {
            assert!(parse(line).shell_syntax, "{line}");
        }
        for line in ["grep 'a|b' f", "echo \"a; b\"", "echo \"a \\\" ; b\"", "a & b", "echo $HOME", "ls <f", "echo `id`"] {
            assert!(!parse(line).shell_syntax, "{line}");
        }
        // The words of such a line are still plain words.
        let q = parse("ls; touch pwn");
        assert_eq!((q.first.as_str(), q.args.as_slice()), ("ls;", &["touch".to_string(), "pwn".to_string()][..]));
    }

    #[test]
    fn a_line_that_does_not_split() {
        let q = parse("vim \"my file");
        assert_eq!(q.first, "vim");
        assert!(q.args.is_empty());
        assert!(q.error.as_deref().unwrap().starts_with("unterminated"));
        assert_eq!(parse("\"tm").first, "tm");
    }
}
