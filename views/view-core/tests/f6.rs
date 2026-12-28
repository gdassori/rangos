//! D07.3 (finding F6): the table of {how the placeholder is written or what it holds} x
//! {value}, for the runtime rule, plus the checker rule and its interplay with `--`.
use view_core::runtime::{argv, Refused};
use view_core::{Command, View};

const VALUES: [&str; 5] = ["-rf", "--", "-", "a b", "x; touch /tmp/pwn"];

/// A view with a table `t` (column `a`), a form field `e`, a slider `s`, a toggle `g` and
/// one button whose action is `action`.
fn view(action: &str) -> View {
    let src = format!(
        "view \"t\"\ntable t <- ls | cols a\nform f -> true\n  field e\n\
         slider s 0 9 -> true\ntoggle g <- true -> true\nbutton \"b\" -> {action}\n"
    );
    let (v, d) = view_core::parse::parse(&src);
    assert!(d.is_empty(), "{action}: {d:?}");
    v
}

fn cmd(v: &View) -> &Command {
    &v.widgets.last().unwrap().action.as_ref().unwrap().cmd
}

/// Build the argv with every widget holding `value`, except the field `e`, always empty.
fn run(action: &str, value: &str) -> Result<Vec<String>, Refused> {
    let v = view(action);
    let get = |id: &str, _: Option<&str>| Some(if id == "e" { String::new() } else { value.to_string() });
    argv(cmd(&v), &|id| v.kind_of(id), &get)
}

enum Want {
    /// Runs; the placeholder element is this prefix followed by the value, as one element.
    Runs(&'static str),
    /// Not run, whatever the value.
    Nul,
    /// Not run when the value starts with `-`, runs otherwise.
    DashRule,
}

#[test]
fn d07_3_table() {
    use Want::*;
    // (row, action, value prefix, value suffix, name in the refusal, expectation)
    let rows: [(&str, &str, &str, &str, &str, Want); 8] = [
        ("literal prefix", "tool --name={t.a}", "", "", "t.a", Runs("--name=")),
        ("leading placeholder", "tool {t.a}", "", "", "t.a", DashRule),
        ("raw placeholder", "tool -- {t.a!}", "", "", "t.a", Runs("")),
        ("slider", "tool {s}", "", "", "s", DashRule),
        ("toggle", "tool {g}", "", "", "g", DashRule),
        ("empty", "tool {e} --name={t.a}", "", "", "t.a", Runs("--name=")),
        ("NUL", "tool -- {t.a!}", "", "\0", "t.a", Nul),
        ("newline", "tool {t.a}", "", "\n", "t.a", DashRule),
    ];
    let mut cells = 0;
    for (row, action, pre, suf, name, want) in &rows {
        for base in VALUES {
            let value = format!("{pre}{base}{suf}");
            let got = run(action, &value);
            let cell = format!("{row} x {base:?}");
            let words = action.split(' ').count();
            match want {
                Runs(prefix) => {
                    let a = got.unwrap_or_else(|e| panic!("{cell}: {e}"));
                    assert_eq!(a.len(), words, "{cell}");
                    assert_eq!(a.last().unwrap(), &format!("{prefix}{value}"), "{cell}");
                    if *row == "empty" {
                        assert_eq!(a[1], "", "{cell}: the empty element is kept");
                    }
                }
                Nul => assert_eq!(got, Err(Refused::Nul(name.to_string())), "{cell}"),
                DashRule if value.starts_with('-') => {
                    let e = got.expect_err(&cell);
                    assert_eq!(e, Refused::LeadingDash(name.to_string()), "{cell}");
                    assert_eq!(e.to_string(), format!("value of {{{name}}} starts with '-'"), "{cell}");
                }
                DashRule => {
                    let a = got.unwrap_or_else(|e| panic!("{cell}: {e}"));
                    assert_eq!(a, ["tool", value.as_str()], "{cell}");
                }
            }
            cells += 1;
        }
    }
    assert_eq!(cells, 40);
}

#[test]
fn slider_and_toggle_values_are_exempt() {
    for v in ["-5", "-0.25", "7", "0"] {
        assert_eq!(run("tool {s}", v).unwrap(), ["tool", v], "slider {v}");
    }
    for v in ["on", "off"] {
        assert_eq!(run("tool {g}", v).unwrap(), ["tool", v], "toggle {v}");
    }
    // The exemption is for what those widgets produce, not for their ids.
    for v in ["-", "-5x", "-.5", "--5", "-1e3"] {
        assert_eq!(run("tool {s}", v), Err(Refused::LeadingDash("s".into())), "slider {v}");
    }
}

#[test]
fn empty_value_passes() {
    assert_eq!(run("tool {e} end", "x").unwrap(), ["tool", "", "end"]);
    assert_eq!(run("tool {e}", "x").unwrap(), ["tool", ""]);
}

#[test]
fn nul_is_refused_for_every_placeholder() {
    for a in ["tool --name={t.a}", "tool {t.a}", "tool -- {t.a!}", "tool a{t.a}b", "tool {s}"] {
        let name = if a.contains("{s}") { "s" } else { "t.a" };
        assert_eq!(run(a, "a\0b"), Err(Refused::Nul(name.into())), "{a}");
    }
}

#[test]
fn newline_is_data() {
    assert_eq!(run("tool {t.a}", "a\nb").unwrap(), ["tool", "a\nb"]);
    assert_eq!(run("tool {t.a}", "\n-rf").unwrap(), ["tool", "\n-rf"]);
    assert_eq!(run("tool --name={t.a}", "-rf\n").unwrap(), ["tool", "--name=-rf\n"]);
}

#[test]
fn literal_dashdash_does_not_exempt_a_plain_placeholder() {
    assert_eq!(run("rm -- {t.a}", "-rf"), Err(Refused::LeadingDash("t.a".into())));
    assert_eq!(run("rm -- {t.a!}", "-rf").unwrap(), ["rm", "--", "-rf"]);
}

#[test]
fn the_first_byte_decides() {
    // Literal prefixes of every shape: the first byte is the author's.
    for (a, want) in [("tool /dev/{t.a}", "/dev/-rf"), ("tool -o{t.a}", "-o-rf"), ("tool x{t.a}", "x-rf")] {
        assert_eq!(run(a, "-rf").unwrap()[1], want);
    }
    // A leading placeholder followed by text is still a leading placeholder.
    assert_eq!(run("tool {t.a}.txt", "-rf"), Err(Refused::LeadingDash("t.a".into())));
    assert_eq!(run("tool {t.a}.txt", "a").unwrap()[1], "a.txt");
    // An empty leading value does not hide what follows it.
    assert_eq!(run("tool {e}{t.a}", "-rf"), Err(Refused::LeadingDash("t.a".into())));
    assert_eq!(run("tool -- {e}{t.a!}", "-rf").unwrap()[2], "-rf");
    assert_eq!(run("tool {e}-v", "x"), Err(Refused::LeadingDash("e".into())));
    // Form fields are user-typed and get the same rule.
    let v = view("tool {e}");
    let typed = |_: &str, _: Option<&str>| Some("-v".to_string());
    let e = argv(cmd(&v), &|id| v.kind_of(id), &typed).unwrap_err();
    assert_eq!(e.to_string(), "value of {e} starts with '-'");
}

#[test]
fn unresolved_is_refused() {
    let v = view("tool {t.a}");
    assert_eq!(argv(cmd(&v), &|id| v.kind_of(id), &|_, _| None), Err(Refused::Unresolved("t.a".into())));
}

/// The injection case of the first views task, through the runtime: one element, verbatim.
#[test]
fn injection_stays_one_element() {
    let a = run("nmcli dev wifi connect {t.a}", "x; touch /tmp/pwn").unwrap();
    assert_eq!(a, ["nmcli", "dev", "wifi", "connect", "x; touch /tmp/pwn"]);
}

// --- checker ---

/// (is warning, message) of every F6 diagnostic for a view whose button runs `action`.
fn f6(action: &str, confirm: bool) -> Vec<(bool, String)> {
    let src = format!(
        "view \"t\"\ntable t <- ls | cols a\nform f -> true\n  field e\n\
         slider s 0 9 -> true\ntoggle g <- true -> true\nbutton \"b\" -> {action}{}\n",
        if confirm { " confirm" } else { "" }
    );
    let (_, d) = view_core::load(&src);
    d.into_iter().filter(|x| x.msg.starts_with("F6:")).map(|x| (x.warn, x.msg)).collect()
}

#[test]
fn checker_rule() {
    // (action, expected F6 diagnostics: true = warning, false = error)
    let table: [(&str, &[bool]); 16] = [
        ("tool {t.a}", &[true]),
        ("tool {t.a}.txt", &[true]),
        ("tool {e}", &[true]),
        ("tool --name={t.a}", &[]),
        ("tool /dev/{t.a}", &[]),
        ("tool -o{t.a}", &[]),
        ("tool {s} {g}", &[]),
        ("tool -- {t.a!}", &[]),
        ("tool -- x {t.a!} {e!}", &[]),
        ("tool -- {t.a}", &[true]),
        ("tool {t.a!}", &[false]),
        ("tool {t.a!} --", &[false]),
        ("tool '--x' {t.a!}", &[false]),
        ("tool --name={t.a!}", &[false]),
        ("rm {t.a}", &[false]),
        ("rm -- {t.a}", &[false]),
    ];
    for (action, want) in table {
        let got = f6(action, true);
        let kinds: Vec<bool> = got.iter().map(|x| x.0).collect();
        assert_eq!(kinds, want, "{action}: {got:?}");
    }
    assert!(f6("rm -- {t.a!}", true).is_empty());
    assert!(f6("rm /data/x/{t.a}", true).is_empty());
    assert!(f6("rm {s}", true).is_empty());
    let w = f6("tool {t.a}", false);
    assert_eq!(
        w[0].1,
        "F6: {t.a} may start with '-' and be read as an option; the renderer will refuse such values; \
         use a literal prefix (--name={t.a}) or '-- {t.a!}'"
    );
}

#[test]
fn sudo_and_doas_are_errors_wherever_a_command_stands() {
    let src = "view \"t\"\ntable t <- doas cat /etc/shadow\nbutton \"b\" -> /usr/bin/sudo rm -- x root\nbutton \"c\" -> echo sudo\n";
    let (_, d) = view_core::load(src);
    let m: Vec<_> = d.iter().map(|x| (x.line, x.col, x.warn)).collect();
    assert_eq!(m, [(2, 12, false), (3, 15, false)], "{d:?}");
}

#[test]
fn checker_rule_covers_sources() {
    let src = "view \"t\"\ntable t <- ls | cols a\nlist l <- cat {t.a}\ntext x <- cat -- {t.a!}\n";
    let (_, d) = view_core::load(src);
    let m: Vec<_> = d.iter().map(|x| (x.line, x.warn, x.msg.starts_with("F6:"))).collect();
    assert_eq!(m, [(3, true, true)], "{d:?}");
}
