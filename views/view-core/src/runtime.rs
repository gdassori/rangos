//! Shared runtime rule for building the argv of an action or a source (D07.3, finding F6).
//! Renderers call `argv` instead of `expand_argv`: a refusal means the command is not run.
use crate::ast::*;
use std::fmt;

/// Why a command is not run. `Display` is the text after `not run: ` in the status bar.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// A placeholder has no value (nothing selected, unknown id); holds `x` or `x.f`.
    Unresolved(String),
    /// The value of a non-raw leading placeholder starts with `-`: it could be read as an
    /// option by the target.
    LeadingDash(String),
    /// The value contains NUL and cannot be an argv element.
    Nul(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Unresolved(n) => write!(f, "no value for {{{n}}}"),
            Refused::LeadingDash(n) => write!(f, "value of {{{n}}} starts with '-'"),
            Refused::Nul(n) => write!(f, "value of {{{n}}} contains NUL"),
        }
    }
}

fn is_number(v: &str) -> bool {
    let d = v.strip_prefix('-').unwrap_or(v);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match d.split_once('.') {
        Some((int, frac)) => digits(int) && digits(frac),
        None => digits(d),
    }
}

/// A slider yields numbers (negative allowed) and a toggle `on|off`: such values cannot be
/// options. Anything else coming from those widgets gets the ordinary rule.
fn exempt(kind: Option<Kind>, v: &str) -> bool {
    match kind {
        Some(Kind::Slider) => is_number(v),
        Some(Kind::Toggle) => v == "on" || v == "off",
        _ => false,
    }
}

/// Expand one word to exactly one argv element, applying the F6 rule.
fn element(
    w: &Word,
    kind_of: &dyn Fn(&str) -> Option<Kind>,
    get: &dyn Fn(&str, Option<&str>) -> Option<String>,
) -> Result<String, Refused> {
    let mut out = String::new();
    // The placeholder that supplied the first byte of the element, and whether that byte
    // is allowed to be a dash.
    let mut first: Option<(&Placeholder, bool)> = None;
    for p in &w.parts {
        match p {
            Part::Lit(l) => out.push_str(l),
            Part::Ph(ph) => {
                let v = get(&ph.id, ph.field.as_deref()).ok_or_else(|| Refused::Unresolved(ph.name()))?;
                if v.contains('\0') {
                    return Err(Refused::Nul(ph.name()));
                }
                if out.is_empty() && !v.is_empty() {
                    first = Some((ph, ph.raw || exempt(kind_of(&ph.id), &v)));
                }
                out.push_str(&v);
            }
        }
    }
    // Only elements whose first template part is a placeholder: with a literal prefix
    // (`--name={x}`, `/dev/{x}`, `-o{x}`) the first byte is the author's.
    if let (Some(Part::Ph(lead)), true) = (w.parts.first(), out.starts_with('-')) {
        match first {
            Some((_, true)) => {}
            Some((ph, false)) => return Err(Refused::LeadingDash(ph.name())),
            // Leading placeholders were all empty and a literal dash follows (`{x}-v`).
            None => return Err(Refused::LeadingDash(lead.name())),
        }
    }
    Ok(out)
}

/// Build the argv of a command: one element per word, same order and count, values
/// inserted verbatim. `kind_of(id)` is the kind of the widget `id` (`View::kind_of`),
/// `get(id, field)` its current value. A literal `--` earlier in the command does not
/// exempt a placeholder: only the raw form `{x!}` does (the checker requires the `--`).
pub fn argv(
    c: &Command,
    kind_of: &dyn Fn(&str) -> Option<Kind>,
    get: &dyn Fn(&str, Option<&str>) -> Option<String>,
) -> Result<Vec<String>, Refused> {
    c.argv.iter().map(|w| element(w, kind_of, get)).collect()
}

/// One argv element as the confirm modal shows it (D07.2): bare when it is plain, in
/// single quotes otherwise, so `'x; touch /tmp/pwn'` is visibly one argument. A newline
/// or a tab inside a value is shown escaped. For reading only: nothing ever parses it.
pub fn quote(arg: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if !arg.is_empty() && arg.chars().all(plain) {
        return arg.to_string();
    }
    let mut out = String::from("'");
    for c in arg.chars() {
        match c {
            '\'' => out.push_str("'\\''"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// The whole argv for display: every element quoted by `quote`, separated by one space.
pub fn display(argv: &[String]) -> String {
    argv.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_shows_each_element_as_one_argument() {
        let argv: Vec<String> =
            ["rm", "--", "x; touch /tmp/pwn", "", "it's", "a\nb\tc", "--name=v", "/dev/sda1"]
                .map(String::from)
                .to_vec();
        assert_eq!(display(&argv), r"rm -- 'x; touch /tmp/pwn' '' 'it'\''s' 'a\nb\tc' --name=v /dev/sda1");
    }
}
