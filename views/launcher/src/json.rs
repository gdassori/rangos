//! JSON output of `query --json`, written by hand: the crate has no dependency for it.
use crate::ao::Answer;
use crate::rank::Hit;
use crate::resolve::Action;
use view_core::commands::Target;
use view_core::sanitize;

/// A JSON string. Besides what JSON requires, every control character and every bidi
/// override is written as `\uXXXX`: the output is safe to print on a terminal as it is,
/// and still decodes to the exact string (an argv element is data, never sanitised).
pub fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}') => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn strings(out: &mut String, v: &[String]) {
    out.push('[');
    for (i, s) in v.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        string(out, s);
    }
    out.push(']');
}

fn field(out: &mut String, key: &str, value: &str) {
    out.push_str(&format!(",\"{key}\":"));
    string(out, value);
}

/// One row: `kind`, `name` (sanitised for display) and, for a row that runs something,
/// `argv` come first. Then `action` (`run`, `offer`, `alias`, `note`, `none`) and its own
/// fields, `match`, `user`, `pinned` and `description`. `answer`: what `ao` said of the
/// command of an offer, when it was asked. The first row, which Enter acts on when no other is
/// chosen, has a last field `default` with its place, 0.
pub fn row(out: &mut String, at: usize, hit: &Hit, action: &Result<Action, String>, answer: Option<&Answer>) {
    let r = &hit.row;
    out.push_str(&format!("{{\"kind\":\"{}\"", r.kind.as_str()));
    field(out, "name", &sanitize::line(&r.name));
    match action {
        Ok(Action::Run { argv, terminal, confirm }) => {
            out.push_str(",\"argv\":");
            strings(out, argv);
            out.push_str(&format!(",\"action\":\"run\",\"terminal\":{terminal},\"confirm\":{confirm}"));
        }
        Ok(not_built @ Action::NotBuilt { argv, confirm }) => {
            out.push_str(",\"argv\":");
            strings(out, argv);
            out.push_str(&format!(",\"action\":\"none\",\"confirm\":{confirm}"));
            field(out, "error", &not_built.why_not().unwrap_or_default());
        }
        Ok(Action::Offer { target, then, .. }) => {
            out.push_str(&format!(",\"action\":\"offer\",\"route\":\"{}\"", target.route()));
            match target {
                Target::Apk { package, sandbox } => {
                    field(out, "package", package);
                    out.push_str(&format!(",\"sandbox\":{sandbox}"));
                }
                Target::Deb { package, repo } => {
                    field(out, "package", package);
                    if let Some(repo) = repo {
                        field(out, "repo", repo);
                    }
                }
                Target::Mise { tool, version } => {
                    field(out, "tool", tool);
                    if let Some(version) = version {
                        field(out, "version", version);
                    }
                }
                // The route itself: there is no tool to name.
                Target::MiseItself | Target::Alias { .. } | Target::Note { .. } => {}
            }
            out.push_str(",\"then\":");
            strings(out, then);
            match answer {
                Some(Answer::Install { install, try_it }) => {
                    out.push_str(",\"install_argv\":");
                    strings(out, install);
                    if let Some(try_it) = try_it {
                        out.push_str(",\"try_argv\":");
                        strings(out, try_it);
                    }
                }
                Some(Answer::There(path)) => field(out, "path", path),
                Some(Answer::No(why)) => field(out, "no_install", why),
                None => {}
            }
        }
        Ok(Action::Alias { command }) => {
            out.push_str(",\"action\":\"alias\",\"route\":\"alias\"");
            field(out, "command", command);
        }
        Ok(Action::Note { text }) => {
            out.push_str(",\"action\":\"note\",\"route\":\"note\"");
            field(out, "text", text);
        }
        Err(why) => {
            out.push_str(",\"action\":\"none\"");
            field(out, "error", why);
        }
    }
    match hit.class {
        Some(c) => out.push_str(&format!(",\"match\":\"{}\"", c.as_str())),
        None => out.push_str(",\"match\":null"),
    }
    out.push_str(&format!(",\"user\":{},\"pinned\":{}", r.user, r.pin.is_some()));
    field(out, "description", &r.description);
    if at == 0 {
        out.push_str(",\"default\":0");
    }
    out.push('}');
}

/// The rows as a JSON array, one row per line. `ask` is asked for the command of each offer.
pub fn rows(list: &[(Hit, Result<Action, String>)], ask: &mut dyn FnMut(&str) -> Option<Answer>) -> String {
    let mut out = String::from("[");
    for (i, (hit, action)) in list.iter().enumerate() {
        if i > 0 {
            out.push_str(",\n ");
        }
        let answer = if let Ok(Action::Offer { name, .. }) = action { ask(name) } else { None };
        row(&mut out, i, hit, action, answer.as_ref());
    }
    out.push_str("]\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_escaped_and_printable() {
        let mut out = String::new();
        string(&mut out, "a\"b\\c\nd\te\x1b[2J\x07\u{9b}\u{202e}é\u{1f600}");
        assert_eq!(out, "\"a\\\"b\\\\c\\nd\\te\\u001b[2J\\u0007\\u009b\\u202eé\u{1f600}\"");
        assert!(!out.chars().any(|c| c.is_control()));
    }
}
