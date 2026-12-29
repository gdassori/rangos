// SPDX-License-Identifier: Apache-2.0
//! `vw lint --policy` (D07.10): the extra rules of the shipped views and the gallery.
//! Parse and check run as for every view; on top of them a policy view:
//! - has no `sh -c` or `bash -c` anywhere;
//! - has no `curl` or `wget` in an action;
//! - has no literal `sudo` or `doas` anywhere;
//! - refreshes no source faster than every 2s;
//! - is at most 80 lines long;
//! - carries `#! vw` in its leading comments when it uses views 1.1 syntax
//!   (a raw placeholder `{x!}` or an action with the `root` modifier).
use crate::ast::*;
use crate::check;
use crate::parse::{parse, Diag};

pub const MAX_LINES: usize = 80;

fn base(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

fn shell_dash_c(c: &Command) -> bool {
    let Some(first) = c.argv.first().and_then(Word::literal) else { return false };
    if !matches!(base(&first), "sh" | "bash") {
        return false;
    }
    // `-c`, and the short-option forms that carry it (`-ec`, `-lc`, ...).
    c.argv[1..].iter().any(|w| {
        w.literal().is_some_and(|a| {
            let letters = a.strip_prefix('-').unwrap_or("");
            !letters.is_empty() && letters.chars().all(|ch| ch.is_ascii_alphabetic()) && letters.contains('c')
        })
    })
}

fn has_vw_header(src: &str) -> bool {
    for line in src.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            if t == "#! vw" || t.starts_with("#! vw ") {
                return true;
            }
        } else {
            break;
        }
    }
    false
}

fn uses_1_1(v: &View) -> bool {
    for w in &v.widgets {
        let cmds = w.source.iter().map(|s| &s.cmd).chain(w.action.iter().map(|a| &a.cmd));
        for c in cmds {
            for word in &c.argv {
                if word.placeholders().any(|p| p.raw) {
                    return true;
                }
            }
        }
        if w.action.as_ref().is_some_and(|a| a.root) {
            return true;
        }
    }
    false
}

fn command_diags(c: &Command, action: bool, out: &mut Vec<Diag>) {
    if let Some(w0) = c.argv.first() {
        let first = w0.literal().unwrap_or_default();
        if shell_dash_c(c) {
            out.push(Diag::err(w0.line, w0.col, format!("policy: `{} -c` runs a shell; gallery views forbid it", base(&first))));
        }
        if action && matches!(base(&first), "curl" | "wget") {
            out.push(Diag::err(w0.line, w0.col, format!("policy: `{}` is not allowed in an action of a gallery view", base(&first))));
        }
    }
    for w in &c.argv {
        if let Some(lit) = w.literal() {
            if matches!(base(&lit), "sudo" | "doas") {
                out.push(Diag::err(w.line, w.col, format!("policy: literal `{}` in a command; gallery views forbid it", base(&lit))));
            }
        }
    }
}

/// Every diagnostic of `src` under the policy, in source order: parse and check first, then
/// the gallery rules. Errors make `vw lint --policy` exit 1; warnings do not.
pub fn lint(src: &str) -> Vec<Diag> {
    let (v, mut d) = parse(src);
    if d.iter().any(|x| !x.warn) {
        d.sort_by_key(|x| (x.line, x.col));
        return d;
    }
    d.extend(check::check(&v));
    let lines = src.lines().count();
    if lines > MAX_LINES {
        d.push(Diag::err(MAX_LINES + 1, 1, format!("policy: view has {lines} lines; at most {MAX_LINES} are allowed")));
    }
    if uses_1_1(&v) && !has_vw_header(src) {
        d.push(Diag::err(1, 1, "policy: views 1.1 syntax (raw placeholder or `root`) needs a `#! vw 1` header"));
    }
    for w in &v.widgets {
        if let Some(source) = &w.source {
            if let Some(every) = source.every {
                if every < 2 {
                    d.push(Diag::err(w.line, w.col, format!("policy: source refresh every {every}s is faster than the 2s minimum")));
                }
            }
            command_diags(&source.cmd, false, &mut d);
        }
        if let Some(action) = &w.action {
            command_diags(&action.cmd, true, &mut d);
        }
    }
    d.sort_by_key(|x| (x.line, x.col));
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors(src: &str) -> Vec<String> {
        lint(src).into_iter().filter(|d| !d.warn).map(|d| d.msg).collect()
    }

    fn good() -> &'static str {
        "#! vw 1\nview \"Good\"\ntable t <- printf 'a\\n' | cols line every 2s\nbutton \"Show\" -> printf ok\n"
    }

    #[test]
    fn a_good_view_passes_the_policy() {
        assert_eq!(errors(good()), Vec::<String>::new());
        // Views 1.0 need no `#! vw` header.
        assert_eq!(errors("view \"Old\"\ntable t <- printf 'a\\n' | cols line every 5s\n"), Vec::<String>::new());
    }

    #[test]
    fn shell_dash_c_and_shells_in_actions_fail() {
        for src in [
            "view \"Bad\"\ntable t <- sh -c 'echo x' | cols line\n",
            "#! vw 1\nview \"Bad\"\ntable t <- printf x | cols line\nbutton \"Go\" -> bash -c 'true'\n",
            "view \"Bad\"\ntable t <- printf x | cols line\nbutton \"Go\" -> /bin/sh -c 'true'\n",
            "view \"Bad\"\ntable t <- sh -ec 'echo x' | cols line\n",
        ] {
            let got = errors(src);
            assert!(got.iter().any(|m| m.contains("policy:") && m.contains("-c")), "{src}\n{got:?}");
        }
    }

    #[test]
    fn curl_or_wget_in_an_action_fails_but_a_source_may_use_it() {
        let action = "view \"Bad\"\ntable t <- printf x | cols line\nbutton \"Go\" -> wget https://example.org/x\nbutton \"Curl\" -> curl https://example.org/x\n";
        let got = errors(action);
        assert_eq!(got.iter().filter(|m| m.contains("not allowed in an action")).count(), 2, "{got:?}");
        let source = "view \"Ok\"\ntable t <- wget -q -O - https://example.org/x | cols line\n";
        assert!(errors(source).iter().all(|m| !m.contains("not allowed in an action")));
    }

    #[test]
    fn any_literal_sudo_or_doas_fails() {
        for src in [
            "view \"Bad\"\ntable t <- printf x | cols line\nbutton \"Go\" -> echo sudo\n",
            "view \"Bad\"\ntable t <- printf x | cols line\nbutton \"Go\" -> /usr/bin/doas id\n",
            "view \"Bad\"\ntable t <- sudo id | cols line\n",
        ] {
            let got = errors(src);
            assert!(got.iter().any(|m| m.contains("policy:") && (m.contains("sudo") || m.contains("doas"))), "{src}: {got:?}");
        }
    }

    #[test]
    fn every_under_two_seconds_and_long_files_fail() {
        let got = errors("view \"Fast\"\ntable t <- date | cols line every 1s\n");
        assert!(got.iter().any(|m| m.contains("2s minimum")), "{got:?}");
        assert_eq!(errors("view \"Two\"\ntable t <- date | cols line every 2s\n"), Vec::<String>::new());

        let mut at80 = String::from("view \"Long\"\n");
        while at80.lines().count() < 80 {
            at80.push_str("# a comment\n");
        }
        assert_eq!(at80.lines().count(), 80);
        assert_eq!(errors(&at80), Vec::<String>::new());
        at80.push_str("# one more\n");
        let got = errors(&at80);
        assert!(got.iter().any(|m| m.contains("81 lines") && m.contains("at most 80")), "{got:?}");
    }

    #[test]
    fn views_1_1_need_the_vw_header() {
        let raw = "view \"Raw\"\ntable t <- printf 'a\\n' | cols x\nbutton \"Go\" -> printf -- {t.x!}\n";
        let got = errors(raw);
        assert!(got.iter().any(|m| m.contains("#! vw 1")), "{got:?}");
        assert_eq!(errors(&format!("#! vw 1\n{raw}")), Vec::<String>::new());
        let root = "view \"Root\"\nbutton \"Go\" -> printf ok root\n";
        let got = errors(root);
        assert!(got.iter().any(|m| m.contains("#! vw 1")), "{got:?}");
        assert_eq!(errors(&format!("#! vw 1\n{root}")), Vec::<String>::new());
    }
}
