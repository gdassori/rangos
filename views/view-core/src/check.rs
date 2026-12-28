//! Semantic checks over a parsed view: ids, placeholder fields, safety hints.
use crate::ast::*;
use crate::parse::Diag;
use std::collections::HashMap;

const SHELLS: [&str; 5] = ["sh", "bash", "ash", "dash", "zsh"];
const ALWAYS_DESTRUCTIVE: [&str; 18] = [
    "rm", "dd", "wipefs", "fdisk", "sfdisk", "parted", "shred", "truncate", "poweroff", "reboot",
    "halt", "shutdown", "umount", "kill", "killall", "pkill", "swapoff", "mkswap",
];
const SHELL_WORDS: [&str; 8] = [";", "&&", "||", "&", ">", ">>", "<", "2>&1"];

fn base(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

/// Why a command looks destructive, if it does.
pub fn destructive(c: &Command) -> Option<String> {
    let lits: Vec<String> = c.argv.iter().map(|w| w.literal().unwrap_or_default()).collect();
    let cmd = base(lits.first()?);
    let args = &lits[1..];
    let has = |w: &str| args.iter().any(|a| a == w);
    let hit = ALWAYS_DESTRUCTIVE.contains(&cmd)
        || cmd.starts_with("mkfs")
        || (cmd == "nmcli" && has("radio") && has("off"))
        || (cmd == "rc-service" && (has("stop") || has("restart")))
        || (cmd == "apk" && has("del"))
        || (cmd == "ip" && has("link") && has("down"));
    hit.then(|| cmd.to_string())
}

fn lint_cmd(c: &Command, out: &mut Vec<Diag>) {
    let w0 = &c.argv[0];
    let first = w0.literal().unwrap_or_default();
    if ["sudo", "doas"].contains(&base(&first)) {
        out.push(Diag::err(w0.line, w0.col, format!("`{}` in a view: what needs root is an action with the modifier `root` at its end", base(&first))));
        return;
    }
    if SHELLS.contains(&base(&first)) && c.argv.get(1).is_some_and(|w| w.text == "-c") {
        out.push(Diag::warn(w0.line, w0.col, format!("`{} -c` runs a shell: avoid it if a plain argv works", base(&first))));
        if let Some(w) = c.argv[2..].iter().find(|w| w.placeholders().next().is_some()) {
            out.push(Diag::warn(w.line, w.col, "placeholder inside a shell script: injection risk"));
        }
        return;
    }
    for w in &c.argv[1..] {
        let t = w.text.as_str();
        if !w.quoted && (SHELL_WORDS.contains(&t) || t.contains("$(")) {
            out.push(Diag::warn(w.line, w.col, format!("`{t}` is shell syntax: it is passed literally, not interpreted")));
        }
    }
}

/// F6 (D07.3): a value that starts with `-` can be read as an option by the target.
fn lint_f6(c: &Command, ids: &HashMap<&str, &Widget>, out: &mut Vec<Diag>) {
    let is_destructive = destructive(c).is_some();
    let mut dashdash = false;
    for w in &c.argv {
        if w.literal().as_deref() == Some("--") {
            dashdash = true;
            continue;
        }
        for ph in w.placeholders().filter(|p| p.raw && !dashdash) {
            let n = ph.name();
            out.push(Diag::err(w.line, w.col, format!("F6: raw placeholder {{{n}!}} needs a literal `--` word before it in the command")));
        }
        let Some(Part::Ph(ph)) = w.parts.first() else { continue };
        // Unknown ids are reported by `resolve`; slider and toggle values cannot be options.
        let Some(t) = ids.get(ph.id.as_str()) else { continue };
        if ph.raw || matches!(t.kind, Kind::Slider | Kind::Toggle) {
            continue;
        }
        let n = ph.name();
        if is_destructive {
            out.push(Diag::err(w.line, w.col, format!("F6: {{{n}}} may start with '-' and be read as an option by a destructive command; use a literal prefix (/path/{{{n}}}) or '-- {{{n}!}}'")));
        } else {
            out.push(Diag::warn(w.line, w.col, format!("F6: {{{n}}} may start with '-' and be read as an option; the renderer will refuse such values; use a literal prefix (--name={{{n}}}) or '-- {{{n}!}}'")));
        }
    }
}

pub fn check(v: &View) -> Vec<Diag> {
    let mut out = vec![];
    let mut ids: HashMap<&str, &Widget> = HashMap::new();
    for w in &v.widgets {
        if let Some(id) = &w.id {
            if ids.insert(id, w).is_some() {
                out.push(Diag::err(w.id_pos.0, w.id_pos.1, format!("duplicate id `{id}`")));
            }
        }
    }
    for w in &v.widgets {
        let cmds = w.source.iter().map(|s| (&s.cmd, false)).chain(w.action.iter().map(|a| (&a.cmd, true)));
        for (cmd, is_action) in cmds {
            for word in &cmd.argv {
                for ph in word.placeholders() {
                    if let Err(m) = resolve(&ids, ph, w, is_action) {
                        out.push(Diag::err(word.line, word.col, m));
                    }
                }
            }
            lint_f6(cmd, &ids, &mut out);
            lint_cmd(cmd, &mut out);
            if is_action && !w.action.as_ref().unwrap().confirm {
                if let Some(d) = destructive(cmd) {
                    let w0 = &cmd.argv[0];
                    out.push(Diag::warn(w0.line, w0.col, format!("`{d}` looks destructive: add `confirm`")));
                }
            }
        }
    }
    out
}

fn resolve(ids: &HashMap<&str, &Widget>, ph: &Placeholder, user: &Widget, is_action: bool) -> Result<(), String> {
    let Some(t) = ids.get(ph.id.as_str()) else {
        return Err(format!("unknown id `{}` in placeholder", ph.id));
    };
    // Only a source cannot use its own widget: the action of a toggle or a slider is
    // given its own value (`toggle id <- STATE -> ACTION`, {id} = on|off).
    if user.id.as_deref() == Some(&ph.id) && user.source.is_some() && !is_action {
        return Err(format!("`{}` refers to itself", ph.id));
    }
    let data = matches!(t.kind, Kind::Table | Kind::List);
    let value = matches!(t.kind, Kind::Field | Kind::Slider | Kind::Toggle);
    match &ph.field {
        Some(f) if data => match t.source.as_ref().and_then(|s| s.fields()) {
            Some(cols) if !cols.contains(f) => {
                Err(format!("field `{f}` is not in cols of `{}` ({})", ph.id, cols.join(",")))
            }
            _ => Ok(()),
        },
        Some(_) => Err(format!("`{}` ({}) has no fields; use {{{}}}", ph.id, t.kind.kw(), ph.id)),
        None if value || t.kind == Kind::List => Ok(()),
        None if data => Err(format!("`{}` needs a field: {{{}.field}}", ph.id, ph.id)),
        None => Err(format!("`{}` ({}) has no value to use", ph.id, t.kind.kw())),
    }
}
