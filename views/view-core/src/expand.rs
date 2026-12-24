//! Placeholder expansion: each argv word becomes exactly one string.
//! Values are inserted verbatim: never re-split, never interpreted by a shell.
use crate::ast::*;

#[derive(Debug, PartialEq)]
pub struct Unresolved(pub String);

/// Expand one word to a single argv element. `get(id, field)` returns the value.
pub fn expand_word(
    w: &Word,
    get: &dyn Fn(&str, Option<&str>) -> Option<String>,
) -> Result<String, Unresolved> {
    let mut out = String::new();
    for p in &w.parts {
        match p {
            Part::Lit(l) => out.push_str(l),
            Part::Ph(ph) => {
                let v = get(&ph.id, ph.field.as_deref()).ok_or_else(|| {
                    Unresolved(match &ph.field {
                        Some(f) => format!("{}.{}", ph.id, f),
                        None => ph.id.clone(),
                    })
                })?;
                out.push_str(&v);
            }
        }
    }
    Ok(out)
}

/// Expand a command: one output element per input word, same order and count.
pub fn expand_argv(
    c: &Command,
    get: &dyn Fn(&str, Option<&str>) -> Option<String>,
) -> Result<Vec<String>, Unresolved> {
    c.argv.iter().map(|w| expand_word(w, get)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn action_cmd(line: &str) -> Command {
        let src = format!("view \"t\"\nbutton \"b\" -> {line}\n");
        let (v, d) = parse(&src);
        assert!(d.is_empty(), "{:?}", d);
        v.widgets[0].action.clone().unwrap().cmd
    }

    #[test]
    fn injection_stays_one_element() {
        let c = action_cmd("nmcli dev wifi connect {reti.ssid}");
        let get = |id: &str, f: Option<&str>| {
            (id == "reti" && f == Some("ssid")).then(|| "x; touch /tmp/pwn".to_string())
        };
        let argv = expand_argv(&c, &get).unwrap();
        assert_eq!(argv, ["nmcli", "dev", "wifi", "connect", "x; touch /tmp/pwn"]);
    }

    #[test]
    fn value_is_not_resplit_or_requoted() {
        let c = action_cmd("echo --name={n} '{n}' \"a {n} b\"");
        let get = |_: &str, _: Option<&str>| Some("a b 'c' \"d\" $(x) `y` *".to_string());
        let argv = expand_argv(&c, &get).unwrap();
        assert_eq!(argv.len(), 4);
        assert_eq!(argv[1], "--name=a b 'c' \"d\" $(x) `y` *");
        assert_eq!(argv[2], "a b 'c' \"d\" $(x) `y` *");
        assert_eq!(argv[3], "a a b 'c' \"d\" $(x) `y` * b");
    }

    #[test]
    fn empty_value_keeps_the_element() {
        let c = action_cmd("tool {n} end");
        let argv = expand_argv(&c, &|_, _| Some(String::new())).unwrap();
        assert_eq!(argv, ["tool", "", "end"]);
    }

    #[test]
    fn braces_escape() {
        let c = action_cmd("echo {{reti.ssid}} '{{ x }}'");
        let argv = expand_argv(&c, &|_, _| None).unwrap();
        assert_eq!(argv, ["echo", "{reti.ssid}", "{ x }"]);
    }

    #[test]
    fn unresolved_is_an_error() {
        let c = action_cmd("echo {a.b}");
        assert_eq!(expand_argv(&c, &|_, _| None), Err(Unresolved("a.b".into())));
    }
}
