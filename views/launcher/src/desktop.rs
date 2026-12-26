//! `.desktop` files (D08.10, source 2): the keys the launcher reads and the `Exec` line as
//! an argv. No shell is involved: a quoted argument is one element, whatever it holds.
//!
//! The rule set is that of the Desktop Entry Specification, section "The Exec key", read
//! strictly. It was written from the rules as the author knows them and was NOT VERIFIED
//! against the text of the specification (the host that serves it could not be reached):
//!
//! - A value of type string is unescaped first: `\s` `\n` `\t` `\r` `\\`.
//! - Arguments are separated by spaces. An argument is either unquoted or quoted in whole
//!   between double quotes.
//! - An unquoted argument must not hold a reserved character: space, tab, newline, `"`,
//!   `'`, `\`, `>`, `<`, `~`, `|`, `&`, `;`, `$`, `*`, `?`, `#`, `(`, `)` or a backtick.
//! - Inside quotes a backslash goes before `"`, a backtick, `$` and `\`, and before nothing
//!   else; a backtick or a `$` without it is an error.
//! - `%%` is a percent sign. The field codes `%f %F %u %U` are removed, since the launcher
//!   passes no files (at most one of them may be there); so are the deprecated
//!   `%d %D %n %N %v %m`. `%i %c %k` are removed too: that is D08.10's rule, where the
//!   specification would put the icon, the name and the file's location. An argument that
//!   was nothing but field codes is dropped. Any other code is an error, and so is a field
//!   code inside a quoted argument (the specification leaves its result undefined).
//! - The program (the first argument) must not hold `=`.
//!
//! An `Exec` that breaks a rule is an error, and the launcher does not list the entry
//! (the program it names is still a row of its own if it is in `PATH`).

/// What the launcher reads of one `[Desktop Entry]` group.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub name: String,
    /// `Comment`, else `GenericName`, else empty.
    pub comment: String,
    /// The `Exec` line as an argv, field codes removed. Never empty.
    pub exec: Vec<String>,
    pub terminal: bool,
    pub try_exec: Option<String>,
    /// `Hidden=true`: the entry is deleted, and deletes the entry of the same file name in
    /// a directory of lower precedence. The other fields are not read then.
    pub hidden: bool,
    pub no_display: bool,
    pub only_show_in: Option<Vec<String>>,
    pub not_show_in: Vec<String>,
}

impl Entry {
    /// `OnlyShowIn` and `NotShowIn` against the names of the running desktop
    /// (`XDG_CURRENT_DESKTOP`; none on a console).
    pub fn shown_in(&self, desktops: &[String]) -> bool {
        let among = |list: &[String]| list.iter().any(|d| desktops.contains(d));
        self.only_show_in.as_deref().is_none_or(among) && !among(&self.not_show_in)
    }
}

/// The escapes of a value of type string.
fn unescape(value: &str) -> Result<String, String> {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next() {
            Some('s') => ' ',
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some('\\') => '\\',
            Some(c) => return Err(format!("unknown escape `\\{c}`")),
            None => return Err("a backslash ends the value".into()),
        });
    }
    Ok(out)
}

fn list(value: &str) -> Vec<String> {
    value.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

const RESERVED: &str = " \t\n\"'\\><~|&;$*?#()`";

/// What a `%` and the character after it stand for. `Ok(true)`: a literal percent sign;
/// `Ok(false)`: a field code that is removed; `files` counts the codes that stand for files.
fn field_code(code: Option<char>, files: &mut usize) -> Result<bool, String> {
    match code {
        Some('%') => Ok(true),
        Some('f' | 'F' | 'u' | 'U') => {
            *files += 1;
            if *files > 1 {
                return Err("more than one of %f %F %u %U".into());
            }
            Ok(false)
        }
        Some('i' | 'c' | 'k' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm') => Ok(false),
        Some(c) => Err(format!("unknown field code `%{c}`")),
        None => Err("a `%` ends the line".into()),
    }
}

/// An `Exec` value, already unescaped as a string, as an argv.
pub fn exec_argv(exec: &str) -> Result<Vec<String>, String> {
    let c: Vec<char> = exec.chars().collect();
    let (mut argv, mut files, mut i) = (vec![], 0usize, 0);
    while i < c.len() {
        if c[i] == ' ' {
            i += 1;
            continue;
        }
        let mut arg = String::new();
        // An argument made only of removed field codes is not an argument.
        let mut only_codes = true;
        if c[i] == '"' {
            only_codes = false;
            i += 1;
            loop {
                match c.get(i) {
                    None => return Err("a quote is not closed".into()),
                    Some('"') => break,
                    Some('\\') => match c.get(i + 1) {
                        Some(&e) if matches!(e, '"' | '`' | '$' | '\\') => {
                            arg.push(e);
                            i += 1;
                        }
                        _ => return Err("inside quotes a backslash goes before `\"`, a backtick, `$` or `\\` only".into()),
                    },
                    Some(&e) if matches!(e, '`' | '$') => return Err(format!("`{e}` inside quotes needs a backslash")),
                    Some('%') => {
                        if c.get(i + 1) != Some(&'%') {
                            return Err("a field code inside a quoted argument".into());
                        }
                        arg.push('%');
                        i += 1;
                    }
                    Some(&e) => arg.push(e),
                }
                i += 1;
            }
            i += 1;
            if c.get(i).is_some_and(|&e| e != ' ') {
                return Err("an argument is quoted in whole or not at all".into());
            }
        } else {
            while i < c.len() && c[i] != ' ' {
                if c[i] == '%' {
                    if field_code(c.get(i + 1).copied(), &mut files)? {
                        arg.push('%');
                        only_codes = false;
                    }
                    i += 2;
                    continue;
                }
                if RESERVED.contains(c[i]) {
                    return Err(format!("`{}` outside quotes", c[i].escape_default()));
                }
                only_codes = false;
                arg.push(c[i]);
                i += 1;
            }
        }
        if !(only_codes && arg.is_empty()) {
            argv.push(arg);
        }
    }
    match argv.first() {
        None => Err("no program".into()),
        Some(p) if p.is_empty() => Err("the program is an empty string".into()),
        Some(p) if p.contains('=') => Err("the program holds `=`".into()),
        _ => Ok(argv),
    }
}

/// Parse one `.desktop` file. `Err` is why the launcher does not list it.
pub fn parse(src: &str) -> Result<Entry, String> {
    let mut in_group = false;
    let (mut seen_group, mut kind) = (false, None);
    let (mut name, mut comment, mut generic, mut exec) = (None, None, None, None);
    let mut e = Entry::default();
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            // Only the entry's own group is read; the groups of its actions are not rows.
            in_group = line == "[Desktop Entry]" && !seen_group;
            seen_group |= in_group;
            continue;
        }
        if !in_group {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("not a `key=value` line: {line}"));
        };
        let (key, value) = (key.trim_end(), value.trim_start());
        // The first value of a key counts; a localized key (`Name[it]`) is not read.
        let set = |slot: &mut Option<String>| {
            if slot.is_none() {
                *slot = Some(value.to_string());
            }
        };
        match key {
            "Type" => set(&mut kind),
            "Name" => set(&mut name),
            "Comment" => set(&mut comment),
            "GenericName" => set(&mut generic),
            "Exec" => set(&mut exec),
            "TryExec" => e.try_exec = Some(unescape(value)?).filter(|v| !v.is_empty()),
            "Terminal" => e.terminal = value == "true",
            "Hidden" => e.hidden = value == "true",
            "NoDisplay" => e.no_display = value == "true",
            "OnlyShowIn" => e.only_show_in = Some(list(value)),
            "NotShowIn" => e.not_show_in = list(value),
            _ => {}
        }
    }
    if !seen_group {
        return Err("no [Desktop Entry] group".into());
    }
    if e.hidden {
        return Ok(Entry { hidden: true, ..Entry::default() });
    }
    if kind.as_deref() != Some("Application") {
        return Err("not `Type=Application`".into());
    }
    e.name = unescape(&name.ok_or("no Name")?)?.trim().to_string();
    if e.name.is_empty() {
        return Err("an empty Name".into());
    }
    e.comment = unescape(&comment.or(generic).unwrap_or_default())?.trim().to_string();
    e.exec = exec_argv(&unescape(&exec.ok_or("no Exec")?)?).map_err(|m| format!("Exec: {m}"))?;
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(exec: &str) -> Vec<String> {
        exec_argv(exec).unwrap_or_else(|e| panic!("{exec}: {e}"))
    }

    #[test]
    fn quoting_makes_one_element() {
        assert_eq!(argv("foot"), ["foot"]);
        assert_eq!(argv("  /usr/bin/app   --flag  -x=1 "), ["/usr/bin/app", "--flag", "-x=1"]);
        assert_eq!(argv(r#"app "a b; touch pwn" c"#), ["app", "a b; touch pwn", "c"]);
        assert_eq!(argv(r#"app "say \"hi\" \$HOME \`id\` \\ it's | > & * ? # ( ) ~""#), ["app", "say \"hi\" $HOME `id` \\ it's | > & * ? # ( ) ~"]);
        assert_eq!(argv(r#""/opt/my app/run" """#), ["/opt/my app/run", ""]);
    }

    #[test]
    fn field_codes() {
        assert_eq!(argv("app %f"), ["app"]);
        assert_eq!(argv("app %U --new-window"), ["app", "--new-window"]);
        assert_eq!(argv("app --icon %i --name %c %k"), ["app", "--icon", "--name"]);
        assert_eq!(argv("app %d %D %n %N %v %m x"), ["app", "x"]);
        // Removed from inside an argument, which stays; `%%` is a percent sign, also in quotes.
        assert_eq!(argv("app --file=%f"), ["app", "--file="]);
        assert_eq!(argv(r#"app 100%% %%f "50%% off""#), ["app", "100%", "%f", "50% off"]);
        for (bad, why) in [
            ("app %x", "unknown field code `%x`"),
            ("app %", "a `%` ends the line"),
            ("app %f %u", "more than one of %f %F %u %U"),
            ("app \"%f\"", "a field code inside a quoted argument"),
            ("app \"100%\"", "a field code inside a quoted argument"),
        ] {
            assert_eq!(exec_argv(bad).unwrap_err(), why, "{bad}");
        }
    }

    #[test]
    fn what_does_not_parse() {
        for bad in [
            "",
            "   ",
            "%f",
            "app 'single quotes'",
            "app a;b",
            "app a|b",
            "app >out",
            "app $HOME",
            "app `id`",
            "app ~/x",
            "app a\\ b",
            "app a\tb",
            "app \"open",
            "app \"a\"b",
            "app a\"b\"",
            "app \"a $HOME\"",
            "app \"a `id`\"",
            "app \"a\\n\"",
            "FOO=bar app",
            "\"\" x",
        ] {
            assert!(exec_argv(bad).is_err(), "{bad:?} parsed: {:?}", exec_argv(bad));
        }
    }

    #[test]
    fn an_entry() {
        let e = parse(
            "# a comment\n[Desktop Entry]\nType=Application\nName = Web Browser\nName[it]=Navigatore\nGenericName=Browser\n\
             Comment=Browse the\\sweb\nExec=browser --profile \"my\\\\\\\\profile\" %U\nTerminal=false\nTryExec=browser\n\
             OnlyShowIn=sway;GNOME;\nNotShowIn=KDE\n\n[Desktop Action new]\nName=New window\nExec=browser --new\n",
        )
        .unwrap();
        assert_eq!(e.name, "Web Browser");
        assert_eq!(e.comment, "Browse the web");
        // `\\\\` in the file is `\\` after the string rule and one backslash after the quoting rule.
        assert_eq!(e.exec, ["browser", "--profile", "my\\profile"]);
        assert_eq!((e.terminal, e.hidden, e.no_display), (false, false, false));
        assert_eq!(e.try_exec.as_deref(), Some("browser"));
        assert!(e.shown_in(&["sway".into()]) && !e.shown_in(&[]) && !e.shown_in(&["KDE".into(), "GNOME".into()]));
        let e = parse("[Desktop Entry]\nType=Application\nName=T\nGenericName=A terminal\nExec=t\nTerminal=true\nNoDisplay=true\n").unwrap();
        assert_eq!((e.comment.as_str(), e.terminal, e.no_display), ("A terminal", true, true));
        assert!(e.shown_in(&[]));
    }

    #[test]
    fn entries_that_are_not_listed() {
        // Hidden needs nothing else: this is how a user deletes an entry of the system.
        assert!(parse("[Desktop Entry]\nHidden=true\n").unwrap().hidden);
        for (bad, why) in [
            ("Name=x\nExec=x\n", "no [Desktop Entry] group"),
            ("[Desktop Entry]\nType=Link\nName=x\nURL=https://example.org\n", "not `Type=Application`"),
            ("[Desktop Entry]\nName=x\nExec=x\n", "not `Type=Application`"),
            ("[Desktop Entry]\nType=Application\nExec=x\n", "no Name"),
            ("[Desktop Entry]\nType=Application\nName=\nExec=x\n", "an empty Name"),
            ("[Desktop Entry]\nType=Application\nName=x\n", "no Exec"),
            ("[Desktop Entry]\nType=Application\nName=x\nExec=sh -c 'x'\n", "Exec: `\\'` outside quotes"),
            ("[Desktop Entry]\nType=Application\nName=x\nExec=x \\q\n", "unknown escape `\\q`"),
            ("[Desktop Entry]\nType=Application\nName=x\nnonsense\n", "not a `key=value` line: nonsense"),
        ] {
            assert_eq!(parse(bad).unwrap_err(), why, "{bad:?}");
        }
        // A second [Desktop Entry] group, or a key of another group, is not read.
        let e = parse("[Other]\nExec=evil\n[Desktop Entry]\nType=Application\nName=a\nExec=good\n[Desktop Entry]\nExec=evil\n").unwrap();
        assert_eq!(e.exec, ["good"]);
    }
}
