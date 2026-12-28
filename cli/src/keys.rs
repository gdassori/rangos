//! `rang keys` (D08.9): the key bindings, read where they are made. Those of the desktop come
//! from the configuration of sway, where a line `#: <what it does>` names what the bindings
//! below it do; those inside the launcher from the launcher's own table (D08.10).
use crate::agent::json_string;
use std::io::Write;

/// The configuration of the desktop.
const DESKTOP: &str = concat!("/usr/share/", env!("RANG_PRODUCT_ID"), "/sway/config");

/// The table the launcher shows on F1.
#[path = "../../views/launcher/src/keys.rs"]
mod launcher;

pub const HELP: &str = "usage: rang keys [--json]\n";

/// The section of rang(1).
pub const MAN: &str = "\
.SH KEYS
\\fBrang keys\\fR prints the key bindings: those of the desktop, where it is installed (from the configuration of sway in /usr/share, not from one of your own), and those inside the launcher. Mod is the Super key. With \\fB\\-\\-json\\fR it prints an object with \\fBdesktop\\fR and \\fBlauncher\\fR, each an array of objects with \\fBaction\\fR and \\fBkeys\\fR. Exit status: 0 done, 2 usage.
";

type Table = Vec<(String, String)>;

/// `Mod+h`, `Mod+j` as `Mod+h/j`; `Mod+1` to `Mod+9` as `Mod+1..9`; another modifier starts anew.
fn together(keys: &[String]) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = vec![];
    for key in keys {
        let (with, last) = key.rfind('+').map_or(("", key.as_str()), |i| key.split_at(i + 1));
        match groups.last_mut() {
            Some((same, lasts)) if *same == with && !with.is_empty() => lasts.push(last),
            _ => groups.push((with, vec![last])),
        }
    }
    let shown = |(with, lasts): &(&str, Vec<&str>)| {
        let digits = lasts.iter().enumerate().all(|(i, l)| *l == (i + 1).to_string());
        match lasts.len() {
            1 | 2 => lasts.iter().map(|l| format!("{with}{l}")).collect::<Vec<_>>().join(", "),
            n if digits => format!("{with}1..{n}"),
            _ => format!("{with}{}", lasts.join("/")),
        }
    };
    groups.iter().map(shown).collect::<Vec<_>>().join(", ")
}

/// The bindings of a configuration of sway: what they do, and their keys.
fn desktop(config: &str) -> Table {
    let mut rows: Vec<(String, Vec<String>)> = vec![];
    let mut in_mode = false;
    for line in config.lines().map(str::trim) {
        let mut words = line.split_whitespace();
        if let Some(what) = line.strip_prefix("#: ") {
            rows.push((what.to_string(), vec![]));
        } else if line == "}" {
            in_mode = false;
        } else if line.starts_with("mode ") && line.ends_with('{') {
            // Its keys are named where the mode is entered.
            in_mode = true;
        } else if words.next() == Some("bindsym") && !in_mode {
            let key = words.find(|w| !w.starts_with("--")).unwrap_or("");
            if let Some((_, keys)) = rows.last_mut() {
                keys.push(key.replace("$mod", "Mod").replace("space", "Space"));
            }
        }
    }
    rows.into_iter().filter(|(_, keys)| !keys.is_empty()).map(|(what, keys)| (what, together(&keys))).collect()
}

fn print(config: Option<&str>, json: bool, out: &mut dyn Write) {
    let desktop = config.map(desktop).unwrap_or_default();
    let on_desktop = !desktop.is_empty();
    let name = |key: &str| if on_desktop || json { launcher::on_desktop(key) } else { key.to_string() };
    let launcher: Table = launcher::KEYS.iter().map(|(key, what)| (what.to_string(), name(key))).collect();
    if json {
        let table = |rows: &Table| {
            let rows: Vec<String> = rows.iter().map(|(what, keys)| format!("{{\"action\":{},\"keys\":{}}}", json_string(what), json_string(keys))).collect();
            rows.join(",")
        };
        let _ = writeln!(out, "{{\"desktop\":[{}],\"launcher\":[{}]}}", table(&desktop), table(&launcher));
        return;
    }
    let mut section = |title: &str, rows: &Table| {
        let _ = writeln!(out, "{title}");
        let wide = rows.iter().map(|(_, keys)| keys.len()).max().unwrap_or(0);
        for (what, keys) in rows {
            let _ = writeln!(out, "  {keys:<wide$}  {what}");
        }
    };
    if on_desktop {
        section("On the desktop (Mod is the Super key)", &desktop);
    }
    section("In the launcher", &launcher);
}

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let json = match args {
        [] => false,
        [a] if a == "--json" => true,
        [a] if a == "--help" => {
            let _ = write!(out, "{HELP}");
            return 0;
        }
        _ => {
            let _ = write!(err, "{HELP}");
            return 2;
        }
    };
    // The configuration is on every system, the desktop only where sway is (T08.22).
    let config = std::path::Path::new("/usr/bin/sway").exists().then(|| std::fs::read_to_string(DESKTOP).ok()).flatten();
    print(config.as_deref(), json, out);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIPPED: &str = include_str!("../data/session/sway.config");

    fn printed(config: Option<&str>, json: bool) -> String {
        let mut out = vec![];
        print(config, json, &mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn printed_keys_match_the_documented_tables() {
        assert_eq!(printed(Some(SHIPPED), false), include_str!("../../docs/keys-desktop.txt"));
        assert_eq!(printed(None, false), include_str!("../../docs/keys-tty.txt"));
    }

    #[test]
    fn the_keys_of_the_desktop_come_from_the_configuration_as_shipped() {
        let rows = desktop(SHIPPED);
        let of = |what: &str| rows.iter().filter(|(w, _)| w == what).map(|(_, keys)| keys.as_str()).collect::<Vec<_>>();
        assert_eq!(of("Launcher"), ["Mod+Space, Mod+d"]);
        assert_eq!(of("Focus"), ["Mod+h/j/k/l/Left/Down/Up/Right"]);
        assert_eq!(of("Workspace"), ["Mod+1..9"]);
        assert_eq!(of("Resize mode (then h j k l, Esc)"), ["Mod+r"]);
        assert_eq!(of("Fullscreen"), ["Mod+f"]);
    }

    /// Two bindings of one key: sway takes the last one, and says so only in its log.
    #[test]
    fn no_key_is_bound_twice_and_each_has_a_name() {
        let mut seen = std::collections::BTreeSet::new();
        let (mut mode, mut named) = (String::new(), false);
        for line in SHIPPED.lines().map(str::trim) {
            if line.starts_with("mode ") {
                mode = line.to_string();
            } else if line == "}" {
                mode.clear();
            }
            named |= line.starts_with("#: ");
            if let Some(rest) = line.strip_prefix("bindsym ") {
                let key = rest.split_whitespace().next().unwrap().to_lowercase();
                assert!(named, "{line}: no line `#: ` above it");
                assert!(seen.insert((mode.clone(), key)), "bound twice: {line}");
            }
        }
        assert!(seen.len() > 40);
    }

    #[test]
    fn without_a_desktop_there_are_the_keys_of_the_launcher() {
        let text = printed(None, false);
        assert!(text.starts_with("In the launcher\n") && text.contains("  M-Enter "), "{text}");
        let text = printed(Some(SHIPPED), false);
        assert_eq!(text.matches("Mod+Space").count(), 1);
        assert!(text.contains("  Alt+Enter "), "{text}");
        let json = printed(Some(SHIPPED), true);
        assert!(json.starts_with("{\"desktop\":[{\"action\":\"Launcher\",\"keys\":\"Mod+Space, Mod+d\"}"), "{json}");
        assert!(json.contains("\"launcher\":[{\"action\":\"complete the name; again: the next row\",\"keys\":\"Tab\"}"));
    }
}
