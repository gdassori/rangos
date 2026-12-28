//! The text skin and the plain mode (T08.14) on a buffer and on bytes, never on a real
//! terminal: the box as cells (ratatui's `TestBackend`), the keys as steps, the plain
//! prompt as the text it writes. The made-up system is the fixture of `tests` (`Fx`).
use crate::ao::Answer;
use crate::cli::{Loaded, Setup};
use crate::draw::{self, Theme, MARK, WIDTH};
use crate::index::{Index, Kind, Row, Sources, Target};
use crate::job::Ended;
use crate::matcher::Class;
use crate::plain::{self, Runner};
use crate::rank::Hit;
use crate::resolve::Action;
use crate::session::Opts;
use crate::state::{self, Choice, Key, Request, State, Step, Then};
use crate::tests::{desktop, Fx, FX_UID, NOW};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use view_core::commands::Target as Cmd;

const STATUS: &str = "agent:one  net:wifi home 72%  bat:87%+  10:42";

/// One frame of the launcher on a terminal of this size: the buffer, and the cursor.
fn frame(st: &State, w: u16, h: u16, status: &str) -> (Buffer, (u16, u16)) {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut cursor = (0, 0);
    terminal
        .draw(|f| {
            let area = f.area();
            cursor = draw::draw(f.buffer_mut(), area, st, status, &Theme::default());
        })
        .unwrap();
    (terminal.backend().buffer().clone(), cursor)
}

fn lines(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()).collect()
}

fn screen(st: &State, w: u16, h: u16) -> Vec<String> {
    lines(&frame(st, w, h, STATUS).0)
}

fn typed(st: &mut State, loaded: &Loaded, text: &str) {
    for c in text.chars() {
        assert_eq!(st.key(Key::Char(c), Some(loaded)), Step::Stay);
    }
}

/// The rows, by name, without the agent's, which every line has.
fn names(st: &State) -> Vec<&str> {
    st.rows.iter().filter(|(h, _)| h.row.kind != Kind::Agent).map(|(h, _)| h.row.name.as_str()).collect()
}

/// No cell holds a control character or a bidi override: nothing drawn can move the
/// cursor, change the title or reorder the text.
fn assert_clean(buf: &Buffer) {
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            let s = buf[(x, y)].symbol();
            let bad = |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
            assert!(!s.chars().any(bad), "cell ({x}, {y}) holds {s:?}");
        }
    }
}

/// The rows of the owner's picture of the launcher, for the line `di`.
fn picture() -> State {
    let run = |argv: &[&str]| Ok(Action::Run { argv: argv.iter().map(|s| s.to_string()).collect(), terminal: true, confirm: false });
    let hit = |row: Row| Hit { row, class: Some(Class::Prefix) };
    let install = |name: &str, package: &str, description: &str| {
        let target = Cmd::Apk { package: package.to_string(), sandbox: false };
        let mut row = Row::new(Kind::Install, name, "", false, Target::Install(target.clone()));
        row.description = description.to_string();
        (hit(row), Ok(Action::Offer { name: name.to_string(), target, then: vec![name.to_string()] }))
    };
    let mut st = State::new(false, false);
    st.text = "di".to_string();
    st.rows = vec![
        (hit(Row::new(Kind::Program, "diff", "Compare files line by line", false, Target::Program { path: "/usr/bin/diff".into() })), run(&["/usr/bin/diff"])),
        (hit(Row::new(Kind::View, "disk", "Usage per filesystem", false, Target::View)), run(&["/usr/bin/vw", "run", "disk"])),
        (hit(Row::new(Kind::System, "display", "Scale and brightness", false, Target::System { argv: None, built: false, confirm: false })), Err("no command is defined for this row yet".to_string())),
        install("dig", "bind-tools", "DNS lookup utility"),
        install("difftastic", "difftastic", "Structural diff that understands syntax"),
    ];
    st
}

// ---- the buffer -------------------------------------------------------------------------

/// The box: 76 columns, centred, in the upper third; the status fields on the last row.
#[test]
fn buffer_the_box_is_76_columns_wide() {
    let st = picture();
    let (buf, cursor) = frame(&st, 100, 30, STATUS);
    let got = lines(&buf);
    let pad = " ".repeat(12);
    let rule = |l: &str, r: &str| format!("{pad}{l}{}{r}{pad}", "\u{2500}".repeat(74));
    let inner = |s: &str| format!("{pad}\u{2502}{s:<74}\u{2502}{pad}");
    let row = |mark: &str, name: &str, description: &str, kind: &str| inner(&format!(" {mark} {name:<13} {description:<39} {kind:>15} "));
    let blank = " ".repeat(100);
    let mut want = vec![blank.clone(); 30];
    want[4] = rule("\u{250c}", "\u{2510}");
    // The typed line and, after it, the rest of the name it completes to.
    want[5] = inner(" > diff");
    want[6] = rule("\u{251c}", "\u{2524}");
    want[7] = inner("");
    want[8] = row(MARK, "diff", "Compare files line by line", "program");
    want[9] = row(" ", "disk", "Usage per filesystem", "view");
    want[10] = row(" ", "display", "Scale and brightness", "system");
    want[11] = row(" ", "dig", "DNS lookup utility", "install \u{b7} apk");
    want[12] = row(" ", "difftastic", "Structural diff that understands syntax", "install \u{b7} apk");
    want[13] = inner("");
    want[14] = rule("\u{251c}", "\u{2524}");
    want[15] = inner(&format!(" {:<54}{} ", "Enter  run /usr/bin/diff", "Tab  M-Enter shell"));
    want[16] = rule("\u{2514}", "\u{2518}");
    want[29] = format!("{:^100}", STATUS);
    for (y, (g, w)) in got.iter().zip(&want).enumerate() {
        assert_eq!(g, w, "line {y}");
    }
    // 76 columns, whatever the lines hold: the corners and both sides.
    assert_eq!(WIDTH, 76);
    assert_eq!((buf[(12, 4)].symbol(), buf[(87, 4)].symbol(), buf[(12, 16)].symbol(), buf[(87, 16)].symbol()), ("\u{250c}", "\u{2510}", "\u{2514}", "\u{2518}"));
    for y in 4..=16 {
        assert_ne!(buf[(12, y)].symbol(), " ", "left side, line {y}");
        assert_ne!(buf[(87, y)].symbol(), " ", "right side, line {y}");
        assert_eq!((buf[(11, y)].symbol(), buf[(88, y)].symbol()), (" ", " "), "outside the box, line {y}");
    }
    // The cursor is at the end of the typed line; what follows it is dimmed, not typed.
    assert_eq!(cursor, (18, 5));
    assert!(!buf[(17, 5)].modifier.contains(Modifier::DIM) && buf[(18, 5)].modifier.contains(Modifier::DIM) && buf[(19, 5)].modifier.contains(Modifier::DIM));
    // The one colour is on the two glyphs that are not text.
    assert_eq!((buf[(14, 5)].fg, buf[(14, 8)].fg), (Color::LightBlue, Color::LightBlue));
    let coloured = (0..30).flat_map(|y| (0..100).map(move |x| (x, y))).filter(|&p| buf[p].fg != Color::Reset || buf[p].bg != Color::Reset).count();
    assert_eq!(coloured, 2);
    // The glyphs: ASCII and the ten the console's fonts were measured to hold.
    let allowed = "\u{250c}\u{2500}\u{2510}\u{2502}\u{251c}\u{2524}\u{2514}\u{2518}\u{2588}\u{b7}";
    for line in &got {
        assert!(line.chars().all(|c| (' '..='~').contains(&c) || allowed.contains(c)), "{line}");
    }
}

/// On other sizes: the console as it boots (80x25), a frame buffer console, a narrow and
/// a tiny terminal. The box keeps its 76 columns wherever the screen has them.
#[test]
fn buffer_the_box_on_other_sizes() {
    let st = picture();
    let got = screen(&st, 80, 25);
    assert_eq!(got[2], format!("  \u{250c}{}\u{2510}  ", "\u{2500}".repeat(74)));
    assert!(got[3].starts_with("  \u{2502} > diff"));
    assert_eq!(got[24].trim(), STATUS);
    let got = screen(&st, 160, 50);
    assert_eq!(got[11], format!("{0}\u{250c}{1}\u{2510}{0}", " ".repeat(42), "\u{2500}".repeat(74)));
    assert_eq!(got[49].trim(), STATUS);
    // Narrower than the box: the box is as wide as the screen, the description gives way.
    let got = screen(&st, 60, 20);
    assert_eq!(got[1], format!("\u{250c}{}\u{2510}", "\u{2500}".repeat(58)));
    assert!(got[5].starts_with(&format!("\u{2502} {MARK} diff")) && got[5].ends_with("program  \u{2502}"), "{}", got[5]);
    assert!(got.iter().any(|l| l.contains("Enter  run /usr/bin/diff")));
    // No room for a box: the typed line, the selected row, what Enter does.
    let got = screen(&st, 40, 6);
    assert_eq!(got[0].trim_end(), "> diff");
    assert_eq!(got[1].trim_end(), "diff  program");
    assert_eq!(got[2].trim_end(), "Enter  run /usr/bin/diff");
    // Any size at all draws, and stays inside its buffer.
    for w in (0..=120).step_by(3).chain([1, 2, 43, 44, 75, 76, 77]) {
        for h in (0..=40).step_by(2).chain([1, 9, 10, 17]) {
            assert_clean(&frame(&st, w, h, STATUS).0);
        }
    }
}

/// The selected row: the mark at its left edge, the whole row reversed, and the matched
/// letters underlined there (bold on the other rows).
#[test]
fn buffer_the_selected_row() {
    let mut st = picture();
    let marks = |buf: &Buffer| (0..30).filter(|&y| (0..100).any(|x| buf[(x, y)].symbol() == MARK)).collect::<Vec<u16>>();
    let reversed = |buf: &Buffer, y: u16| (0..100).filter(|&x| buf[(x, y)].modifier.contains(Modifier::REVERSED)).collect::<Vec<u16>>();
    let (buf, _) = frame(&st, 100, 30, STATUS);
    assert_eq!(marks(&buf), [8]);
    assert_eq!(buf[(14, 8)].symbol(), MARK);
    // Reversed from the cell after the mark to the last cell before the box's margin.
    assert_eq!(reversed(&buf, 8), (15..=85).collect::<Vec<u16>>());
    assert!(!buf[(14, 8)].modifier.contains(Modifier::REVERSED));
    for y in (0..30).filter(|y| *y != 8) {
        assert!(reversed(&buf, y).is_empty(), "line {y}");
    }
    // `di` of every name: underlined on the selected row, bold on the others.
    let (matched, plain) = (Modifier::BOLD, Modifier::empty());
    assert!(buf[(16, 8)].modifier.contains(Modifier::UNDERLINED) && buf[(17, 8)].modifier.contains(Modifier::UNDERLINED));
    assert!(!buf[(18, 8)].modifier.contains(Modifier::UNDERLINED));
    for y in 9..=12 {
        assert_eq!((buf[(16, y)].modifier, buf[(17, y)].modifier, buf[(18, y)].modifier), (matched, matched, plain), "line {y}");
    }
    // Down moves it; the footer follows the selection.
    assert_eq!(st.key(Key::Down, None), Step::Stay);
    let (buf, _) = frame(&st, 100, 30, STATUS);
    assert_eq!(marks(&buf), [9]);
    assert_eq!(reversed(&buf, 9), (15..=85).collect::<Vec<u16>>());
    assert!(reversed(&buf, 8).is_empty());
    assert!(lines(&buf)[15].contains("Enter  run /usr/bin/vw run disk"));
    for _ in 0..9 {
        st.key(Key::Down, None);
    }
    assert_eq!(marks(&frame(&st, 100, 30, STATUS).0), [12]);
    for _ in 0..9 {
        st.key(Key::Up, None);
    }
    assert_eq!(marks(&frame(&st, 100, 30, STATUS).0), [8]);
    // No row, no mark.
    st.rows.clear();
    let (buf, _) = frame(&st, 100, 30, STATUS);
    assert!(marks(&buf).is_empty());
    assert!(lines(&buf)[8].contains("no match") && lines(&buf)[11].contains("Enter  nothing: no row matches"));
    st.text.clear();
    assert!(screen(&st, 100, 30)[8].contains("Type the name of a program."));
}

/// The footer is the argv Enter would run, each element quoted for display. An argv too
/// long for the line beside the keys takes lines of its own: it is not cut short.
#[test]
fn buffer_the_footer_is_the_argv() {
    let fx = Fx::new("skin-footer");
    fx.programs(&["tmux", "tmate"]);
    let loaded = fx.setup().load();
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "tm");
    assert_eq!(names(&st), ["tmux", "tmate"]);
    assert_eq!(st.footer(), format!("Enter  run {}", fx.path("usr/bin/tmux")));
    // The footer of the box, read back from the cells: the lines between the last rule
    // and the bottom, without the sides.
    let footer = |st: &State| {
        let got = screen(st, 100, 30);
        let from = got.iter().rposition(|l| l.contains('\u{251c}')).unwrap() + 1;
        let to = got.iter().position(|l| l.contains('\u{2514}')).unwrap();
        let text: String = got[from..to].iter().map(|l| l.chars().skip(14).take(72).collect::<String>()).collect();
        (text.trim_end().to_string(), to - from)
    };
    let (text, _) = footer(&st);
    assert!(text.starts_with(&format!("Enter  run {}", fx.path("usr/bin/tmux"))), "{text}");
    // Arguments as typed: each one element, shown in quotes when it is not a plain word.
    typed(&mut st, &loaded, "ux new -s 'my session; touch pwn' $(id)");
    let want = format!("Enter  run {} new -s 'my session; touch pwn' '$(id)'", fx.path("usr/bin/tmux"));
    // (`$(` makes the shell row the first one; the program's row is the second.)
    assert_eq!(st.rows[1].0.row.kind, Kind::Program);
    st.key(Key::Down, Some(&loaded));
    assert_eq!(st.footer(), want);
    let (text, lines) = footer(&st);
    assert_eq!(text, want);
    assert!(lines >= 2, "the argv is longer than the line beside the keys");
    // The whole argv of the picture's row fits beside the keys.
    let (text, lines) = footer(&picture());
    assert_eq!((text.as_str(), lines), ("Enter  run /usr/bin/diff                              Tab  M-Enter shell", 1));
    // More than three lines of argv: cut with `...` on the third.
    let mut long = picture();
    long.rows[0].1 = Ok(Action::Run { argv: vec!["/usr/bin/diff".to_string(), "x".repeat(400)], terminal: true, confirm: false });
    let (text, lines) = footer(&long);
    assert_eq!(lines, 3);
    assert!(text.starts_with("Enter  run /usr/bin/diff xxx") && text.ends_with("xxx...") && text.chars().count() == 216, "{text}");
    fx.assert_no_pwn();
}

/// A system with programs and nothing else (no applications, no views, no commands
/// database, no history, no settings, no account database): an empty list is a box with
/// its footer, never a failure, and the rows are the programs.
#[test]
fn buffer_sources_that_are_not_there_draw_an_empty_box() {
    let fx = Fx::new("skin-bare");
    fx.programs(&["git"]);
    let gone = fx.dir.join("no-such-directory");
    let sources = Sources {
        path: vec![fx.dir.join("usr/bin"), gone.join("bin")],
        home: Some(gone.join("home")),
        applications: vec![gone.join("applications")],
        views: vec![gone.join("views")],
        commands: vec![gone.join("commands")],
        alpine_idx: Some(gone.join("commands/alpine.idx")),
        graphical: false,
        desktops: vec![],
        cache: None,
        passwd: Some(gone.join("passwd")),
        uid: Some(FX_UID),
        agent: vec![],
        vault: None,
    };
    let setup = Setup { sources, settings: Some(gone.join("settings")), history: Some(gone.join("history.tsv")), now: NOW };
    let loaded = setup.load();
    assert!(loaded.lines.is_empty() && loaded.record);
    let pad = " ".repeat(12);
    let inner = |s: &str| format!("{pad}\u{2502}{s:<74}\u{2502}{pad}");
    let rule = |l: &str, r: &str| format!("{pad}{l}{}{r}{pad}", "\u{2500}".repeat(74));
    // Nothing typed and nothing launched before: the whole box, one hint, an empty footer.
    let mut st = State::new(false, false);
    st.refresh(Some(&loaded));
    let got = screen(&st, 100, 30);
    let want = [rule("\u{250c}", "\u{2510}"), inner(" >"), rule("\u{251c}", "\u{2524}"), inner(""), inner("   Type the name of a program."), inner(""), rule("\u{251c}", "\u{2524}"), inner(&format!(" {:>72} ", "Tab  M-Enter shell")), rule("\u{2514}", "\u{2518}")];
    assert_eq!(got[4..13], want);
    assert_eq!(got[29].trim(), STATUS);
    // Before the sources have been read at all, the same box.
    assert_eq!(screen(&State::new(false, false), 100, 30)[4..13], want);
    // A line no row matches.
    typed(&mut st, &loaded, "zz");
    let got = screen(&st, 100, 30);
    assert!(got[8].contains(&format!("\u{2502} {MARK} Set up an agent ")) && got[8].ends_with(&format!(" agent  \u{2502}{pad}")), "{}", got[8]);
    assert_eq!(got[11], inner(&format!(" {:<54}{} ", "Enter  nothing: rang is not installed", "Tab  M-Enter shell")));
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Stay);
    // The programs are rows, and run.
    st.key(Key::Clear, Some(&loaded));
    typed(&mut st, &loaded, "gi");
    assert_eq!(names(&st), ["git"]);
    assert!(matches!(st.key(Key::Enter, Some(&loaded)), Step::Run(_)));
    // No account database: the shell rows say so, and nothing runs.
    st.key(Key::Clear, Some(&loaded));
    assert_eq!(st.key(Key::AltEnter, Some(&loaded)), Step::Stay);
    assert_eq!(st.footer(), "no shell: the account database names no login shell for this user");
    // The plain mode on the same system.
    let (mut out, mut stub) = (vec![], Stub { ran: vec![], ends: Ok(Ended::Exited(0)) });
    let code = plain::run(&Opts::default(), &mut |s| s.load(), &setup, &mut &b"\t\nzz\t\ngi\n"[..], &mut out, false, &mut stub);
    assert_eq!((code, String::from_utf8(out).unwrap().as_str()), (0, "> \nno match\n> \n> \n 1  Set up an agent  agent            nothing: rang is not installed\n> zz\nno match; a line for the agent starts with ?\n> \n> \n"));
    assert_eq!(stub.ran.len(), 1);
    // Nothing was made where nothing was.
    assert!(!gone.exists());
}

/// The injection table of the core, on the drawn buffer: a hostile file name in `PATH`, a
/// `.desktop` name, a view title, a description and a note of the commands database, a
/// typed line with shell syntax, a state file. None of them puts a control character or
/// a bidi override into a cell, in the list, in the footer or under the box.
#[test]
fn buffer_names_are_sanitised() {
    let fx = Fx::new("skin-inj");
    fx.programs(&["esc\x1b]0;pwn\x07\u{202e}name", "x; touch pwn", "recorder", "vw", "rang", "any-shell", "ls"]);
    fx.login_shell("usr/bin/any-shell");
    fx.file("usr/share/applications/quoted.desktop", &desktop("Quoted\x1b[2J", "recorder \"a b; touch pwn\"", "Terminal=true\nComment=says \x1b]0;pwn\x07 hello\n"));
    fx.file("usr/share/prod/views/net.view", "view \"\x1b]0;pwn\x07\x1b[2J\u{202e}Network; $(touch pwn)\"\n");
    fx.file("usr/share/prod/commands/a.cmd", "fine apk fine \"a \x1b[2J description; $(touch pwn)\"\nnotice note \"\x1b]0;pwn\x07 text\"\n");
    fx.file("home/.local/state/prod/launcher/history.tsv", &format!("{NOW}\tprogram\trecorder\trecorder \x1b[2J\n{NOW}\tprogram\trecorder\trecorder fine\n"));
    let loaded = fx.setup().load();
    let hostile_status = "agent:\x1b]0;pwn\x07\u{202e}x  net:off";
    let mut seen = String::new();
    for line in ["esc", "x", "quoted", "net", "network", "fine", "notice", "ls; touch pwn", "recorder \x1b[2J", "", "esc\u{202e}"] {
        let mut st = State::new(false, false);
        // What cannot be typed does not enter the box at all.
        for c in line.chars() {
            st.key(Key::Char(c), Some(&loaded));
        }
        assert!(!st.text.contains(['\x1b', '\u{202e}']));
        for (w, h) in [(100, 30), (80, 25), (60, 20), (40, 6)] {
            for moves in 0..3 {
                let (buf, _) = frame(&st, w, h, hostile_status);
                assert_clean(&buf);
                if (w, h, moves) == (100, 30, 0) {
                    seen.push_str(&lines(&buf).join("\n"));
                }
                st.key(Key::Down, Some(&loaded));
            }
        }
    }
    // What is shown instead: the sanitised forms, the same the core's `query` prints.
    for want in ["esc^[]0;pwn^G\u{fffd}name", "Quoted^[[2J", "says ^[]0;pwn^G hello", "^[]0;pwn^G^[[2J\u{fffd}Network; $(touch pwn)", "a ^[[2J description; $(touch pwn)", "^[]0;pwn^G text", "agent:^[]0;pwn^G\u{fffd}x  net:off"] {
        assert!(seen.contains(want), "not on any screen: {want}\n{seen}");
    }
    // The footer names the file as it is, defused, and Enter runs it as one element.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "esc");
    assert_eq!(st.footer(), format!("Enter  run '{}'", fx.path("usr/bin/esc^[]0;pwn^G\u{fffd}name")));
    let Step::Run(request) = st.key(Key::Enter, Some(&loaded)) else { panic!("the row runs") };
    assert_eq!(request.argv, [fx.path("usr/bin/esc\x1b]0;pwn\x07\u{202e}name")]);
    assert_eq!(fx.run(&request.argv), Vec::<String>::new());
    // Tab does not bring into the box a name that could not be typed.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "esc");
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.text, "esc");
    // Going through the rows, the line on such a row is what was typed.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "ec");
    assert_eq!(names(&st), ["recorder", "esc\x1b]0;pwn\x07\u{202e}name"]);
    st.key(Key::Tab, Some(&loaded));
    assert_eq!((st.selected, st.text.as_str()), (0, "recorder "));
    st.key(Key::Tab, Some(&loaded));
    assert_eq!((st.selected, st.text.as_str()), (1, "ec"));
    st.key(Key::Tab, Some(&loaded));
    assert_eq!((st.selected, st.text.as_str()), (0, "recorder "));
    // A name with shell syntax is completed in quotes, and runs as itself.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "x");
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.text, "'x; touch pwn' ");
    assert_eq!(names(&st), ["x; touch pwn"]);
    typed(&mut st, &loaded, "'a b'");
    let Step::Run(request) = st.key(Key::Enter, Some(&loaded)) else { panic!("the row runs") };
    assert_eq!(request.argv, [fx.path("usr/bin/x; touch pwn"), "a b".to_string()]);
    assert_eq!(fx.run(&request.argv), ["a b"]);
    // A line of the history that could not have been typed is not recalled.
    assert_eq!(loaded.lines, ["recorder fine"]);
    fx.assert_no_pwn();
}

// ---- the keys ---------------------------------------------------------------------------

fn basic(name: &str) -> Fx {
    let fx = Fx::new(name);
    fx.programs(&["tmux", "tmate", "diff", "vw", "rang", "any-shell", "fd"]);
    fx.login_shell("usr/bin/any-shell");
    fx.file("usr/share/prod/views/disk.view", "view \"Usage per filesystem\"\n");
    fx.file("usr/share/prod/commands/a.cmd", "dig apk bind-tools \"DNS lookup utility\"\ndiff apk diffutils \"Compare files line by line\"\nfdfind alias fd\napt note \"use: ao <package>\"\n");
    fx
}

#[test]
fn keys_typing_filters_and_enter_runs_the_row() {
    let fx = basic("skin-keys");
    let loaded = fx.setup().load();
    let mut st = State::new(false, false);
    // Nothing typed, nothing launched before: no rows, and Enter does nothing.
    st.refresh(Some(&loaded));
    assert!(st.rows.is_empty() && st.footer().is_empty());
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Stay);
    typed(&mut st, &loaded, "tm");
    assert_eq!(names(&st), ["tmux", "tmate"]);
    assert_eq!((st.selected, st.ghost().as_str()), (0, "ux"));
    assert_eq!(state::kind_text(&st.rows[0].0.row), "program");
    let tmux = fx.path("usr/bin/tmux");
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Run(Request { argv: vec![tmux.clone()], kind: "program", key: "tmux".into(), line: "tm".into(), then: None }));
    // The words after the name are the arguments, as typed.
    typed(&mut st, &loaded, "ux new -s 'a b'");
    assert_eq!(st.ghost(), "");
    let Step::Run(request) = st.key(Key::Enter, Some(&loaded)) else { panic!() };
    assert_eq!((request.argv, request.line.as_str()), (vec![tmux.clone(), "new".into(), "-s".into(), "a b".into()], "tmux new -s 'a b'"));
    // Backspace, Ctrl-w and Ctrl-u edit the line; the rows follow.
    // (A word is what blanks delimit, as at any prompt.)
    st.key(Key::Word, Some(&loaded));
    assert_eq!(st.text, "tmux new -s 'a ");
    for _ in 0..3 {
        st.key(Key::Word, Some(&loaded));
    }
    assert_eq!(st.text, "tmux ");
    st.key(Key::Backspace, Some(&loaded));
    st.key(Key::Backspace, Some(&loaded));
    assert_eq!((st.text.as_str(), names(&st)[0]), ("tmu", "tmux"));
    st.key(Key::Clear, Some(&loaded));
    assert!(st.text.is_empty() && st.rows.is_empty());
    // Down and Up (and what Ctrl-n, Ctrl-p map to) move the selection and stop at the ends.
    typed(&mut st, &loaded, "tm");
    for _ in 0..3 {
        st.key(Key::Down, Some(&loaded));
    }
    assert_eq!((st.selected, st.footer()), (2, format!("Enter  run {} agent login", fx.path("usr/bin/rang"))));
    st.key(Key::Up, Some(&loaded));
    assert_eq!(st.footer(), format!("Enter  run {}", fx.path("usr/bin/tmate")));
    st.key(Key::Up, Some(&loaded));
    assert_eq!(st.selected, 0);
    // Alt+2 runs the second row; a number with no row does nothing.
    let Step::Run(request) = st.key(Key::Pick(1), Some(&loaded)) else { panic!() };
    assert_eq!((request.argv, request.key.as_str()), (vec![fx.path("usr/bin/tmate")], "tmate"));
    assert_eq!(st.key(Key::Pick(5), Some(&loaded)), Step::Stay);
    // Alt+Enter on a typed line is Enter: on a console the terminal is this one.
    assert!(matches!(st.key(Key::AltEnter, Some(&loaded)), Step::Run(_)));
    // A line that starts with a blank is not written to the history; neither is any
    // line when the settings say `history = off`.
    let mut private = State::new(false, false);
    typed(&mut private, &loaded, " tmux");
    let Step::Run(request) = private.key(Key::Enter, Some(&loaded)) else { panic!() };
    assert_eq!((request.argv, request.line.as_str()), (vec![tmux.clone()], ""));
    fx.file("home/.config/prod/launcher", "history = off\n");
    let off = fx.setup().load();
    let mut st = State::new(false, false);
    typed(&mut st, &off, "tmux");
    let Step::Run(request) = st.key(Key::Enter, Some(&off)) else { panic!() };
    assert_eq!(request.line, "");
    // With --dry-run the footer says what would run, and nothing does.
    let mut dry = State::new(false, true);
    typed(&mut dry, &loaded, "tmux -V");
    assert_eq!(dry.key(Key::Enter, Some(&loaded)), Step::Stay);
    assert_eq!(dry.footer(), format!("would run {tmux} -V"));
    fx.assert_no_pwn();
}

/// Typing is taken before the sources have been read; the rows come when they have.
#[test]
fn keys_before_the_rows_are_there() {
    let fx = basic("skin-early");
    let mut st = State::new(false, false);
    for c in "tm".chars() {
        assert_eq!(st.key(Key::Char(c), None), Step::Stay);
    }
    assert_eq!(st.key(Key::Tab, None), Step::Stay);
    assert_eq!(st.key(Key::Enter, None), Step::Stay);
    assert_eq!(st.key(Key::AltEnter, None), Step::Stay);
    assert_eq!((st.text.as_str(), st.rows.len()), ("tm", 0));
    assert!(screen(&st, 100, 30)[5].contains("> tm"));
    let loaded = fx.setup().load();
    st.refresh(Some(&loaded));
    assert_eq!(names(&st), ["tmux", "tmate"]);
    assert!(matches!(st.key(Key::Enter, Some(&loaded)), Step::Run(_)));
}

#[test]
fn keys_tab_completes_and_goes_through_the_rows() {
    let fx = basic("skin-tab");
    let loaded = fx.setup().load();
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "tm");
    // Tab: the first word becomes the selected row's name. Again: the next row, and the
    // rows stay those of what was typed.
    st.key(Key::Tab, Some(&loaded));
    assert_eq!((st.text.as_str(), st.selected, names(&st)), ("tmux ", 0, vec!["tmux", "tmate"]));
    st.key(Key::Tab, Some(&loaded));
    assert_eq!((st.text.as_str(), st.selected, names(&st)), ("tmate ", 1, vec!["tmux", "tmate"]));
    st.key(Key::Tab, Some(&loaded));
    assert_eq!((st.text.as_str(), st.selected), ("tmux ", 0));
    // Typing goes on from the completed name, and the rows are those of the line again.
    typed(&mut st, &loaded, "-V");
    assert_eq!((st.text.as_str(), names(&st)), ("tmux -V", vec!["tmux"]));
    // The arguments already typed are kept, with their quotes.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "tm 'a  b' c");
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.text, "tmux 'a  b' c");
    // A name that is typed in full already: Tab goes to the next row at once.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "t");
    st.key(Key::Down, Some(&loaded));
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.text, "tmate ");
    // A view and a system action take no arguments: the line becomes the name.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "dis");
    assert_eq!(names(&st), ["disk", "display"]);
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.text, "disk");
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.text, "display");
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "pow");
    st.key(Key::Tab, Some(&loaded));
    assert_eq!((st.text.as_str(), names(&st)), ("power off", vec!["power off"]));
    // The marks at the start of a line stay where they are.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, " tm");
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.text, " tmux ");
    // A path: Tab looks into the directory, and its entries are the next rows.
    fx.exe("opt/tools/run-me");
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, &fx.path("opt/to"));
    assert_eq!(names(&st), [fx.path("opt/tools/")]);
    assert_eq!(st.footer(), "Enter  look into this directory");
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.text, fx.path("opt/tools/"));
    assert_eq!(names(&st), [fx.path("opt/tools/run-me")]);
    // Enter on a directory does the same; on the program in it, runs it.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, &fx.path("opt/to"));
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Stay);
    assert_eq!(st.text, fx.path("opt/tools/"));
    let Step::Run(request) = st.key(Key::Enter, Some(&loaded)) else { panic!() };
    assert_eq!(request.argv, [fx.path("opt/tools/run-me")]);
}

#[test]
fn keys_esc_clears_the_box_and_up_recalls_lines() {
    let fx = basic("skin-esc");
    fx.file("home/.local/state/prod/launcher/history.tsv", &format!("{}\tprogram\tdiff\tdiff a b\n{}\tprogram\ttmux\ttmux new\n{NOW}\tprogram\ttmux\ttmux\n", NOW - 20, NOW - 10));
    let loaded = fx.setup().load();
    let mut st = State::new(false, false);
    st.refresh(Some(&loaded));
    // The home state: the rows used most and most recently.
    assert_eq!(names(&st), ["tmux", "diff"]);
    // Nothing typed: Enter runs the selected home row.
    let Step::Run(request) = st.key(Key::Enter, Some(&loaded)) else { panic!() };
    assert_eq!((request.argv, request.line.as_str()), (vec![fx.path("usr/bin/tmux")], ""));
    // Esc (and Ctrl-c) clears the box; in an empty box it leaves the launcher, unless the
    // launcher is the first screen of its console.
    typed(&mut st, &loaded, "tm");
    assert_eq!(st.key(Key::Esc, Some(&loaded)), Step::Stay);
    assert_eq!((st.text.as_str(), names(&st)), ("", vec!["tmux", "diff"]));
    assert!(screen(&st, 100, 30)[5].contains("\u{2502} >      "));
    assert_eq!(st.key(Key::Esc, Some(&loaded)), Step::Quit);
    let mut home = State::new(true, false);
    typed(&mut home, &loaded, "tm");
    assert_eq!(home.key(Key::Esc, Some(&loaded)), Step::Stay);
    assert_eq!(home.key(Key::Esc, Some(&loaded)), Step::Stay);
    assert!(home.text.is_empty());
    // Up in an empty box: the lines typed before, the latest first; Down comes back.
    for want in ["tmux", "tmux new", "diff a b", "diff a b"] {
        st.key(Key::Up, Some(&loaded));
        assert_eq!(st.text, want);
    }
    assert_eq!(st.footer(), format!("Enter  run {} a b", fx.path("usr/bin/diff")));
    st.key(Key::Down, Some(&loaded));
    assert_eq!(st.text, "tmux new");
    st.key(Key::Down, Some(&loaded));
    st.key(Key::Down, Some(&loaded));
    assert_eq!(st.text, "");
    // In a line that was typed, Up and Down are the selection's.
    typed(&mut st, &loaded, "t");
    st.key(Key::Down, Some(&loaded));
    st.key(Key::Up, Some(&loaded));
    assert_eq!((st.text.as_str(), st.selected), ("t", 0));
    // A recalled line is edited like any other.
    st.key(Key::Clear, Some(&loaded));
    st.key(Key::Up, Some(&loaded));
    typed(&mut st, &loaded, " -V");
    assert_eq!(st.text, "tmux -V");
    st.key(Key::Up, Some(&loaded));
    assert_eq!(st.text, "tmux -V");
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| s.to_string()).collect()
}

/// What `ao which --json` answers for a package of the system.
fn package(name: &str) -> Answer {
    Answer::Install { install: words(&["/usr/bin/ao", "add", "--", name]), try_it: Some(words(&["/usr/bin/ao", "try", "--", name])) }
}

/// Enter on a view opens it: `vw run <name>`, in the foreground.
#[test]
fn keys_enter_on_a_view_opens_it() {
    let fx = basic("skin-view");
    let loaded = fx.setup().load();
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "disk");
    assert_eq!(st.footer(), format!("Enter  run {} run disk", fx.path("usr/bin/vw")));
    let argv = vec![fx.path("usr/bin/vw"), "run".into(), "disk".into()];
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Run(Request { argv, kind: "view", key: "disk".into(), line: "disk".into(), then: None }));
}

/// Enter on a command that is not installed runs nothing: `ao` is asked, and the footer
/// becomes the choice. `a` and `t` run the argv `ao` answered, and the typed command after
/// it; `Esc` installs nothing, and the typed line stays.
#[test]
fn keys_the_choice_of_an_install() {
    let fx = basic("skin-install");
    let loaded = fx.setup().load();
    let line = "dig +short 'a; b'";
    let then = Then { words: words(&["dig", "+short", "a; b"]), line: line.into() };
    let offered = || {
        let mut st = State::new(false, false);
        typed(&mut st, &loaded, line);
        assert_eq!(st.footer(), "Enter  install bind-tools with ao, then run dig +short 'a; b'");
        assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Ask(then.clone()));
        assert!(st.choice.is_none());
        assert_eq!(st.answered(then.clone(), package("bind-tools")), Step::Stay);
        st
    };
    let mut st = offered();
    let got = screen(&st, 100, 30);
    let foot = got.iter().find(|l| l.contains("[a] install")).unwrap();
    assert_eq!(foot.trim(), format!("\u{2502} {:<72} \u{2502}", "[a] install  [t] try  Esc"));
    // Any other key leaves the question where it is: also Enter, pressed twice.
    for key in [Key::Enter, Key::Char('x'), Key::Down, Key::Tab, Key::Pick(0), Key::Backspace, Key::AltEnter, Key::Help] {
        assert_eq!(st.key(key, Some(&loaded)), Step::Stay, "{key:?}");
        assert_eq!((st.footer().as_str(), st.text.as_str()), ("[a] install  [t] try  Esc", line), "{key:?}");
    }
    assert_eq!(st.key(Key::Esc, Some(&loaded)), Step::Stay);
    assert!(st.choice.is_none() && st.text == line && st.footer().starts_with("Enter  install bind-tools"));
    // `ao` is not a launch of the history; the command it is run for is.
    let ao = |verb: &str| Request { argv: words(&["/usr/bin/ao", verb, "--", "bind-tools"]), kind: "install", key: "dig".into(), line: String::new(), then: Some(then.clone()) };
    assert_eq!(offered().key(Key::Char('a'), Some(&loaded)), Step::Run(ao("add")));
    assert_eq!(offered().key(Key::Char('t'), Some(&loaded)), Step::Run(ao("try")));
    assert_eq!(
        then.request(words(&["/usr/bin/dig", "+short", "a; b"])),
        Request { argv: words(&["/usr/bin/dig", "+short", "a; b"]), kind: "program", key: "dig".into(), line: line.into(), then: None }
    );
    // A route that cannot be tried has no `t`.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "dig");
    let then = Then { words: words(&["dig"]), line: "dig".into() };
    st.answered(then.clone(), Answer::Install { install: words(&["/usr/bin/ao", "mise", "dig"]), try_it: None });
    assert_eq!(st.footer(), "[a] install  Esc");
    assert_eq!(st.key(Key::Char('t'), Some(&loaded)), Step::Stay);
    assert!(st.choice.is_some());
    // What cannot be installed: the footer says why, sanitised, and there is no question.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "dig");
    assert_eq!(st.answered(then.clone(), Answer::No("not installed from here: no \x1b[2Jroute".into())), Step::Stay);
    assert!(st.choice.is_none() && st.footer().starts_with("not installed from here: no ") && !st.footer().contains('\x1b'));
    // What is there after all runs from where it is.
    assert!(matches!(st.answered(then.clone(), Answer::There("/opt/x/dig".into())), Step::Run(r) if r.argv == ["/opt/x/dig"] && r.kind == "program"));
    // With --dry-run the choice says what would run; with a suspended program there is none.
    let mut dry = State::new(false, true);
    typed(&mut dry, &loaded, "dig");
    dry.answered(then, package("bind-tools"));
    assert_eq!(dry.key(Key::Char('a'), Some(&loaded)), Step::Stay);
    assert_eq!(dry.footer(), "would run /usr/bin/ao add -- bind-tools");
    let mut busy = State::new(false, false);
    busy.job = Some("/usr/bin/vi".into());
    typed(&mut busy, &loaded, "dig");
    assert_eq!(busy.key(Key::Enter, Some(&loaded)), Step::Stay);
    assert!(busy.footer().starts_with("one program at a time"));
}

/// A power action runs on `y` alone; any other key, Enter included, is no.
#[test]
fn keys_a_power_action_needs_a_y() {
    let fx = basic("skin-power");
    let loaded = fx.setup().load();
    let rang = fx.path("usr/bin/rang");
    let argv = words(&[&rang, "power", "suspend"]);
    let asked = || {
        let mut st = State::new(false, false);
        typed(&mut st, &loaded, "suspend");
        assert_eq!(st.footer(), format!("Enter  run {rang} power suspend  (asks first)"));
        assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Stay);
        assert_eq!(st.footer(), format!("run {rang} power suspend? [y/N]"));
        st
    };
    for key in [Key::Enter, Key::Char('n'), Key::Char('a'), Key::Esc, Key::Pick(0), Key::AltEnter] {
        let mut st = asked();
        assert_eq!(st.key(key, Some(&loaded)), Step::Stay, "{key:?}");
        assert!(st.choice.is_none() && st.text == "suspend", "{key:?}");
    }
    let request = Request { argv: argv.clone(), kind: "system", key: "suspend".into(), line: "suspend".into(), then: None };
    assert_eq!(asked().key(Key::Char('y'), Some(&loaded)), Step::Run(request.clone()));
    assert_eq!(Choice::Confirm(request).text(), format!("run {rang} power suspend? [y/N]"));
}

/// The name of an action, typed whole, is the action and not the program of that name: it asks.
/// The program is the next row.
#[test]
fn keys_and_plain_the_name_of_a_power_action_asks_first() {
    let fx = basic("skin-twins");
    let twins = ["suspend", "reboot", "poweroff", "halt", "shutdown"];
    fx.programs(&twins);
    let loaded = fx.setup().load();
    let rang = fx.path("usr/bin/rang");
    for (line, verb) in twins.iter().zip(["suspend", "reboot", "off", "off", "off"]) {
        let question = format!("run {rang} power {verb}? [y/N]");
        let program = [fx.path(&format!("usr/bin/{line}"))];
        let mut st = State::new(false, false);
        typed(&mut st, &loaded, line);
        assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Stay);
        assert_eq!(st.footer(), question);
        st.key(Key::Enter, Some(&loaded));
        st.key(Key::Down, Some(&loaded));
        assert!(matches!(st.key(Key::Enter, Some(&loaded)), Step::Run(r) if r.argv == program), "{line}");

        let (_, out, ran) = plain(&fx, format!("{line}\n\n").as_bytes());
        assert!(out.contains(&question) && ran.is_empty(), "{line}: {out}");
        let (_, _, ran) = plain(&fx, format!("{line}\ny").as_bytes());
        assert_eq!(ran.iter().map(|r| &r.argv[..]).collect::<Vec<_>>(), [&[rang.clone(), "power".into(), verb.into()][..]], "{line}");
        let (_, _, ran) = plain(&fx, format!("{line}\x1b2").as_bytes());
        assert_eq!(ran.iter().map(|r| &r.argv[..]).collect::<Vec<_>>(), [&program[..]], "{line}");
    }
}

/// The rows whose action this version does not take say so, before Enter and after it.
#[test]
fn keys_rows_that_are_not_available_yet() {
    let fx = basic("skin-notyet");
    let loaded = fx.setup().load();
    let on = |line: &str| {
        let mut st = State::new(false, false);
        typed(&mut st, &loaded, line);
        let before = st.footer();
        let step = st.key(Key::Enter, Some(&loaded));
        (before, step, st.footer(), st.text.clone())
    };
    let (before, step, after, _) = on("update");
    assert_eq!(before, format!("Enter  not available yet: run {} update", fx.path("usr/bin/rang")));
    assert_eq!((step, after.as_str()), (Step::Stay, "rang update does nothing in this version: nothing was run"));
    let (before, step, after, _) = on("lock");
    assert_eq!(before, "Enter  nothing: no command is defined for this row yet");
    assert_eq!((step, after.as_str()), (Step::Stay, "no command is defined for this row yet"));
    // A note shows its text; an alias offers the real name, in the box.
    let (before, step, after, _) = on("apt");
    assert_eq!((before.as_str(), step, after.as_str()), ("Enter  use: ao <package>", Step::Stay, "use: ao <package>"));
    let (before, step, _, text) = on("fdfind -e rs");
    assert_eq!((before.as_str(), step, text.as_str()), ("Enter  use its real name, fd", Step::Stay, "fd -e rs"));
    // The kinds are words.
    let kind = |line: &str| {
        let mut st = State::new(false, false);
        typed(&mut st, &loaded, line);
        state::kind_text(&st.rows[0].0.row)
    };
    assert_eq!((kind("disk"), kind("session"), kind("dig"), kind("fdfind"), kind("apt")), ("view".into(), "system".into(), "install \u{b7} apk".into(), "alias".into(), "note".into()));
    fx.exe("home/.local/bin/mine");
    let loaded = fx.setup().load();
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "mine");
    assert_eq!(state::kind_text(&st.rows[0].0.row), "program \u{b7} user");
    // The note is gone with the next key.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "update");
    st.key(Key::Enter, Some(&loaded));
    assert!(st.note.is_some());
    st.key(Key::Char('s'), Some(&loaded));
    assert!(st.note.is_none());
}

/// The row `log out` (T08.15): the launcher a login started is left; any other says why not.
#[test]
fn keys_log_out_leaves_the_launcher_of_a_login() {
    let fx = basic("skin-logout");
    let loaded = fx.setup().load();
    let mut st = State::new(true, false);
    typed(&mut st, &loaded, "log out");
    assert_eq!(st.footer(), "Enter  end this session: the login screen comes back");
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Quit);
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "log out");
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Stay);
    assert_eq!(st.footer(), "only the launcher that a login started can end the session");
    // The line prompt, which goes on with the next line when it is not left.
    let home = Opts { home: true, ..Opts::default() };
    let (code, _, ran) = plain_with(&fx, home, b"log out\ntmux\n", false, Ok(Ended::Exited(0)));
    assert_eq!((code, ran.len()), (0, 0));
    let (_, out, ran) = plain(&fx, b"log out\ntmux\n");
    assert!(out.contains("only the launcher that a login started") && ran.len() == 1, "{out}");
    // What a login has to be told comes before its first prompt.
    fx.file("notice", "The disk is full.\n");
    let told = Opts { home: true, notices: vec![fx.path("notice").into(), fx.path("gone").into()], ..Opts::default() };
    assert_eq!(plain_with(&fx, told, b"", false, Ok(Ended::Exited(0))).1.lines().collect::<Vec<_>>(), ["The disk is full.", "> "]);
}

/// What the system has to say stands above the box, which keeps the room it needs.
#[test]
fn buffer_the_notices_are_above_the_box() {
    let mut st = picture();
    let top = |s: &[String]| s.iter().position(|l| l.contains('\u{250c}')).unwrap();
    let before = screen(&st, 100, 30);
    st.notices = vec!["The disk is 96 % full: 1.0 GiB left.".to_string(), "Did not start: one \x1b[2J".to_string()];
    let after = screen(&st, 100, 30);
    // There is room above it: the box stays where it is.
    assert_eq!(top(&after), top(&before));
    assert_eq!(after[top(&after)..], before[top(&before)..]);
    assert_eq!(after[top(&after) - 3].trim(), "The disk is 96 % full: 1.0 GiB left.");
    assert_eq!(after[top(&after) - 2].trim(), "Did not start: one ^[[2J");
    assert_eq!(after[top(&after) - 1].trim(), "");
    // The smallest console: the box is moved down, whole, and the notice is above it.
    st.notices = (1..=5).map(|n| format!("line {n}")).collect();
    let small = screen(&st, 80, 25);
    assert_eq!(small[..5].iter().map(|l| l.trim()).collect::<Vec<_>>(), ["line 1", "line 2", "line 3", "line 4", "line 5"]);
    assert_eq!(top(&small), 6);
    assert!(small.iter().any(|l| l.contains('\u{2514}')));
    // Everything a login can have to say, at its longest: a full disk (7 rows), the partition the
    // machine starts from (5), a service that did not start. All of it is there, and the box.
    st.notices = (1..=13).map(|n| format!("line {n}")).collect();
    let small = screen(&st, 80, 25);
    assert_eq!(small[..13].iter().map(|l| l.trim()).collect::<Vec<_>>(), st.notices);
    assert!(top(&small) >= 13 && small.iter().any(|l| l.contains('\u{2514}')) && small.iter().any(|l| l.contains("> ")));
    // More than any screen holds: the box is still there, at every size.
    st.notices = (1..=60).map(|n| format!("line {n}")).collect();
    for (w, h) in [(44, 10), (76, 11), (80, 12), (80, 25), (240, 67)] {
        let s = screen(&st, w, h);
        assert!(s.iter().any(|l| l.contains('\u{2514}')) && s.iter().any(|l| l.contains("> ")), "{w}x{h}: {s:#?}");
    }
}

/// The row `session` (T08.10): Enter runs its verb in the foreground, and the box is empty
/// for when the person detaches.
#[test]
fn keys_session_runs_its_verb() {
    let fx = basic("skin-session");
    let loaded = fx.setup().load();
    let rang = fx.path("usr/bin/rang");
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "session");
    assert_eq!(st.footer(), format!("Enter  run {rang} session"));
    let want = Request { argv: vec![rang, "session".into()], kind: "system", key: "session".into(), line: "session".into(), then: None };
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Run(want));
}

/// The shell: `Alt+Enter` in an empty box and the row `shell` start the login shell of
/// the account, whatever its name; the row `Run in a shell` hands it the typed line.
#[test]
fn keys_the_shell_is_the_login_shell_of_the_account() {
    let fx = basic("skin-shell");
    let loaded = fx.setup().load();
    let shell = fx.path("usr/bin/any-shell");
    let mut st = State::new(false, false);
    st.refresh(Some(&loaded));
    assert_eq!(st.key(Key::AltEnter, Some(&loaded)), Step::Run(Request { argv: vec![shell.clone(), "-l".into()], kind: "system", key: "shell".into(), line: String::new(), then: None }));
    typed(&mut st, &loaded, "shell");
    assert_eq!(st.footer(), format!("Enter  run {shell} -l"));
    let Step::Run(request) = st.key(Key::Enter, Some(&loaded)) else { panic!() };
    assert_eq!(request.argv, [shell.clone(), "-l".to_string()]);
    // A line with shell syntax: the row is first, and the line is one element.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "ls; touch pwn");
    assert_eq!(state::kind_text(&st.rows[0].0.row), "shell");
    assert_eq!(st.footer(), format!("Enter  run {shell} -lc 'ls; touch pwn'"));
    let Step::Run(request) = st.key(Key::Enter, Some(&loaded)) else { panic!() };
    assert_eq!(request.argv[2], "ls; touch pwn");
    assert_eq!((request.argv.len(), request.kind, request.line.as_str()), (3, "shell", "ls; touch pwn"));
    // (The fixture's shell records its arguments; it reads nothing.)
    assert_eq!(fx.run(&request.argv)[1], "ls; touch pwn");
    // Tab leaves such a line alone.
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.text, "ls; touch pwn");
    // Without a login shell the footer says so and nothing runs.
    fx.login_shell("usr/bin/gone");
    let none = fx.setup().load();
    let why = format!("{}: the login shell of the account is not there or cannot be run", fx.path("usr/bin/gone"));
    let mut st = State::new(false, false);
    st.refresh(Some(&none));
    assert_eq!(st.key(Key::AltEnter, Some(&none)), Step::Stay);
    assert_eq!(st.footer(), format!("no shell: {why}"));
    typed(&mut st, &none, "ls; touch pwn");
    assert_eq!(st.footer(), format!("Enter  nothing: {why}"));
    assert_eq!(st.key(Key::Enter, Some(&none)), Step::Stay);
    assert_eq!(st.footer(), why);
    fx.assert_no_pwn();
}

/// One program at a time: a suspended program is a row of its own, first, and no other
/// program starts while it is there.
#[test]
fn keys_a_suspended_program_is_resumed_or_ended() {
    let fx = basic("skin-job");
    let loaded = fx.setup().load();
    let mut st = State::new(false, false);
    st.job = Some("/usr/bin/vi notes".to_string());
    st.reset(Some(&loaded));
    assert!(st.on_job);
    assert_eq!(st.footer(), "Enter  resume /usr/bin/vi notes");
    let got = screen(&st, 100, 30);
    assert!(got[8].contains(&format!("{MARK} /usr/bin/vi notes")) && got[8].contains("suspended"), "{}", got[8]);
    assert!(got[11].contains("Enter  resume /usr/bin/vi notes") && got[11].contains("Ctrl-k end it"), "{}", got[11]);
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Resume);
    // Another program: not while this one is there.
    typed(&mut st, &loaded, "tm");
    assert!(!st.on_job);
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Stay);
    assert_eq!(st.footer(), "one program at a time: resume the suspended one, or end it with Ctrl-k");
    st.key(Key::Clear, Some(&loaded));
    assert_eq!(st.key(Key::AltEnter, Some(&loaded)), Step::Stay);
    assert!(st.footer().starts_with("one program at a time"));
    // Up from the first row is the suspended program; Down leaves it.
    typed(&mut st, &loaded, "tm");
    st.key(Key::Up, Some(&loaded));
    assert!(st.on_job);
    st.key(Key::Down, Some(&loaded));
    assert!(!st.on_job && st.selected == 0);
    assert_eq!(st.key(Key::EndJob, Some(&loaded)), Step::EndJob);
    // Ctrl-k with nothing suspended is nothing.
    st.job = None;
    st.refresh(Some(&loaded));
    assert_eq!(st.key(Key::EndJob, Some(&loaded)), Step::Stay);
    assert!(matches!(st.key(Key::Enter, Some(&loaded)), Step::Run(_)));
}

/// The agent's row (X4): what is typed goes to it on Enter there and by nothing else.
#[test]
fn keys_the_agent_gets_the_line_on_enter_alone() {
    let fx = basic("skin-agent");
    fx.file("home/.config/prod/agent", "stub\n");
    let loaded = fx.setup().load();
    let text = "tm do I; rm -rf ~ $(id)";
    let asks = |text: &str| vec![fx.path("usr/bin/rang"), "agent".into(), "start".into(), "stub".into(), "--message".into(), text.to_string()];
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, text);
    assert_eq!(names(&st), ["Run in a shell", "tmux", "tmate"]);
    assert_eq!((st.selected, st.rows.len()), (0, 4));
    // The number of the row, and Alt with it, only goes there; Enter sends.
    assert_eq!(st.key(Key::Pick(3), Some(&loaded)), Step::Stay);
    assert_eq!(st.footer(), format!("Enter  run {} agent start stub --message '{text}'", fx.path("usr/bin/rang")));
    let Step::Run(request) = st.key(Key::Enter, Some(&loaded)) else { panic!("Enter asks") };
    assert_eq!((request.argv, request.kind), (asks(text), "agent"));
    // Alt+Enter there sends nothing and leaves the line, on the row that is chosen and on the
    // one that is there by itself; on any other row it is Enter.
    for (line, downs) in [(text, 3), ("?how do I", 0), ("nothing like this", 0), ("?", 0)] {
        let mut st = State::new(false, false);
        typed(&mut st, &loaded, line);
        for _ in 0..downs {
            st.key(Key::Down, Some(&loaded));
        }
        assert!(matches!(st.current(), Some((h, _)) if h.row.kind == Kind::Agent), "{line}");
        for key in [Key::AltEnter, Key::Pick(st.selected)] {
            assert_eq!(st.key(key, Some(&loaded)), Step::Stay, "{line}: {key:?}");
            assert_eq!(st.text, line);
        }
        assert!(matches!(st.key(Key::Enter, Some(&loaded)), Step::Run(r) if r.kind == "agent"), "{line}");
    }
    for key in [Key::AltEnter, Key::Pick(1)] {
        let mut st = State::new(false, false);
        typed(&mut st, &loaded, "tm how");
        st.key(Key::Down, Some(&loaded));
        assert!(matches!(st.key(key, Some(&loaded)), Step::Run(r) if r.argv == [fx.path("usr/bin/tmate"), "how".into()]));
    }
    // It is not in the history.
    let mut setup = fx.setup();
    setup.history = Some(fx.dir.join("agent-history.tsv"));
    let line = Request { argv: vec![], kind: "agent", key: "Ask stub".into(), line: text.into(), then: None };
    crate::session::record(&setup, &line);
    assert!(!fx.dir.join("agent-history.tsv").exists());
    // `Tab` goes through the names and passes over the row. The box shows what is sent: on
    // the row it is the line as it was typed, not what `Tab` made of it.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "tm how");
    st.key(Key::Tab, Some(&loaded));
    st.key(Key::Tab, Some(&loaded));
    assert_eq!((st.selected, st.text.as_str()), (1, "tmate how"));
    st.key(Key::Down, Some(&loaded));
    assert_eq!((st.selected, st.text.as_str()), (2, "tm how"));
    assert!(matches!(st.key(Key::Enter, Some(&loaded)), Step::Run(r) if r.argv == asks("tm how")));
    st.key(Key::Tab, Some(&loaded));
    assert_eq!(st.selected, 0);
    // An edit takes the selection off the row while another one matches.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "tmx!");
    assert_eq!((names(&st).len(), st.rows.len()), (0, 1));
    st.key(Key::Backspace, Some(&loaded));
    assert_eq!((names(&st)[0], st.selected), ("tmux", 0));
    // So do rows that have changed since; and on the row the selection stays there.
    st.key(Key::Down, Some(&loaded));
    assert!(matches!(st.current(), Some((h, _)) if h.row.kind == Kind::Agent));
    fx.programs(&["tmx1", "tmx2"]);
    let more = fx.setup().load();
    st.refresh(Some(&more));
    assert_eq!((st.selected, st.rows.len()), (3, 4));
    st.key(Key::Up, Some(&more));
    st.refresh(Some(&loaded));
    assert_eq!((st.selected, names(&st)[0]), (0, "tmux"));
    // With a `?` it is the first row. Before the rows are there Enter does nothing.
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "?tm");
    assert_eq!(st.rows[0].0.row.name, "Ask stub");
    assert!(matches!(st.key(Key::Enter, Some(&loaded)), Step::Run(r) if r.argv == asks("tm")));
    let mut st = State::new(false, false);
    st.key(Key::Char('?'), None);
    st.key(Key::Char('x'), None);
    assert_eq!(st.key(Key::Enter, None), Step::Stay);
}

/// A screen with fewer lines than rows shows the selected one.
#[test]
fn buffer_the_selected_row_is_on_the_screen() {
    let mut st = picture();
    st.notices = (1..=13).map(|n| format!("line {n}")).collect();
    for selected in 0..st.rows.len() {
        st.selected = selected;
        let got = screen(&st, 80, 25);
        let row = got.iter().find(|l| l.contains(MARK)).unwrap_or_else(|| panic!("row {selected}: {got:?}"));
        assert!(row.contains(&st.rows[selected].0.row.name), "{row}");
    }
}

#[test]
fn keys_f1_shows_the_keys() {
    let fx = basic("skin-help");
    let loaded = fx.setup().load();
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "tm");
    st.key(Key::Help, Some(&loaded));
    let got = screen(&st, 100, 30);
    for (i, want) in ["Tab", "Up, Down", "Up", "Enter", "M-Enter", "M-1 .. M-9", "Ctrl-u, Ctrl-w", "Esc, Ctrl-c", "F1"].iter().enumerate() {
        assert!(got[8 + i].starts_with(&format!("{}\u{2502}   {want} ", " ".repeat(12))), "{}", got[8 + i]);
        assert!(!got[8 + i].contains("..."), "{}", got[8 + i]);
    }
    assert!(got[8 + 7].contains("in an empty box: leave"));
    assert!(got[19].contains("the keys of the launcher; any key goes back"));
    // Any key closes it; F1, Esc and Enter do nothing else.
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Stay);
    assert!(!st.help && st.text == "tm");
    st.key(Key::Help, Some(&loaded));
    st.key(Key::Char('u'), Some(&loaded));
    assert!(!st.help && st.text == "tmu");
    // The first screen of a console is never left: its help does not say it is.
    let mut home = State::new(true, false);
    home.key(Key::Help, Some(&loaded));
    assert!(!screen(&home, 100, 30).iter().any(|l| l.contains("leave")));
}

// ---- the plain mode ---------------------------------------------------------------------

/// A program is not started by these tests: what would be is kept.
struct Stub {
    ran: Vec<Request>,
    ends: Result<Ended, String>,
}

impl Runner for Stub {
    fn run(&mut self, request: &Request) -> Result<Ended, String> {
        self.ran.push(request.clone());
        self.ends.clone()
    }

    fn ask(&mut self, _: &Index, name: &str) -> Answer {
        // The first question is the offer; after an install the command is somewhere.
        if self.ran.is_empty() {
            package(name)
        } else {
            Answer::There("/bin/true".to_string())
        }
    }
}

fn plain_with(fx: &Fx, opts: Opts, input: &[u8], echo: bool, ends: Result<Ended, String>) -> (u8, String, Vec<Request>) {
    let (mut out, mut stub) = (vec![], Stub { ran: vec![], ends });
    let code = plain::run(&opts, &mut |s| s.load(), &fx.setup(), &mut &input[..], &mut out, echo, &mut stub);
    (code, String::from_utf8(out).unwrap(), stub.ran)
}

fn plain(fx: &Fx, input: &[u8]) -> (u8, String, Vec<Request>) {
    plain_with(fx, Opts::default(), input, false, Ok(Ended::Exited(0)))
}

/// `printf "tm\t\n" | rang launcher --plain --dry-run`: the numbered matches, then the
/// argv it would run; nothing is run, and no escape sequence is written.
#[test]
fn plain_tab_lists_the_matches_and_enter_says_what_would_run() {
    let fx = basic("plain-dry");
    let (code, out, ran) = plain_with(&fx, Opts { plain: true, dry_run: true, ..Opts::default() }, b"tm\t\n", false, Ok(Ended::Exited(0)));
    let (tmux, tmate, rang) = (fx.path("usr/bin/tmux"), fx.path("usr/bin/tmate"), fx.path("usr/bin/rang"));
    let want = format!("> \n 1  tmux             program          run {tmux}\n 2  tmate            program          run {tmate}\n 3  Set up an agent  agent            run {rang} agent login\n> tm\nwould run: {tmux}\n> \n");
    assert_eq!((code, out.as_str()), (0, want.as_str()));
    assert!(ran.is_empty());
    assert!(!out.contains('\x1b'));
    // The kinds are ASCII here: a terminal that cannot draw a box may not have more.
    fx.exe("home/.local/bin/tmine");
    let (_, out, _) = plain(&fx, b"dig\t\x15tmi\t");
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains(" 1 dig install, apk install bind-tools with ao, then run dig "), "{out}");
    assert!(words.contains(" 1 tmine program, user run "), "{out}");
    assert!(out.is_ascii());
}

#[test]
fn plain_enter_runs_the_first_row_and_a_number_another() {
    let fx = basic("plain-run");
    let tmux = fx.path("usr/bin/tmux");
    // Enter: the first row, with the arguments as typed. The launch is for the history.
    let (code, out, ran) = plain(&fx, b"tm new -s 'a b'\n");
    assert_eq!((code, out.as_str()), (0, "> \n> \n"));
    assert_eq!(ran, [Request { argv: vec![tmux.clone(), "new".into(), "-s".into(), "a b".into()], kind: "program", key: "tmux".into(), line: "tm new -s 'a b'".into(), then: None }]);
    // Alt+2 (ESC 2): the second row of the line. A number with no row says so.
    let (_, out, ran) = plain(&fx, b"tm\x1b2tm\x1b7");
    assert_eq!(ran.iter().map(|r| r.argv[0].clone()).collect::<Vec<_>>(), [fx.path("usr/bin/tmate")]);
    assert_eq!(out, "> \n> \nno row 7\n> \n");
    // A status other than 0 is said; so is a program that could not be started.
    let (_, out, _) = plain_with(&fx, Opts::default(), b"tmux\n", false, Ok(Ended::Exited(3)));
    assert_eq!(out, "> \n[exit 3]\n> \n");
    let (_, out, _) = plain_with(&fx, Opts::default(), b"tmux\n", false, Err("No such file or directory (os error 2)".into()));
    assert_eq!(out, format!("> \ncannot run {tmux}: No such file or directory (os error 2)\n> \n"));
    // Nothing typed, nothing matched, a row that is not available yet, a note.
    let (_, out, ran) = plain(&fx, b"\nnothing-like-this\nupdate\napt\n\t");
    assert_eq!(out, "> \n> \nno match; a line for the agent starts with ?\n> \nrang update does nothing in this version: nothing was run\n> \nuse: ao <package>\n> \nno match\n> \n");
    assert!(ran.is_empty());
    // An alias: the line becomes the real name, and the next Enter runs it.
    let (_, out, ran) = plain(&fx, b"fdfind -e rs\n\n");
    assert_eq!(out, "> \n> fd -e rs\n> \n");
    assert_eq!(ran[0].argv, [fx.path("usr/bin/fd"), "-e".to_string(), "rs".to_string()]);
    // Alt+Enter in an empty line: the login shell; with a line: as Enter.
    let (_, _, ran) = plain(&fx, b"\x1b\rtmux\x1b\r");
    assert_eq!(ran.iter().map(|r| r.argv.clone()).collect::<Vec<_>>(), [vec![fx.path("usr/bin/any-shell"), "-l".to_string()], vec![tmux.clone()]]);
    assert_eq!(ran[0].line, "");
    // A line that starts with a blank is not for the history.
    let (_, _, ran) = plain(&fx, b" tmux\n");
    assert_eq!((ran[0].argv.clone(), ran[0].line.as_str()), (vec![tmux.clone()], ""));
    fx.assert_no_pwn();
}

/// The line prompt shows nothing before Enter: only a line that starts with `?` is sent.
#[test]
fn plain_the_agent_gets_a_line_that_starts_with_a_question_mark() {
    let fx = basic("plain-agent");
    fx.file("home/.config/prod/agent", "stub\n");
    let (_, out, ran) = plain(&fx, b"nothing like this\ntm\x1b3");
    assert_eq!(out, "> \nno match; a line for the agent starts with ?\n> \na line for the agent starts with ?\n> \n");
    assert!(ran.is_empty());
    let (_, _, ran) = plain(&fx, b"?how do I; rm -rf ~ $(id)\n");
    assert_eq!(ran[0].argv[1..], ["agent", "start", "stub", "--message", "how do I; rm -rf ~ $(id)"]);
    // By Enter alone: not by the number of the row, nor by Alt+Enter; and the line is gone, so
    // that the line feed after a carriage return is no Enter on it.
    for key in ["\x1b1", "\x1b\r", "\x1b\r\n"] {
        let (_, out, ran) = plain(&fx, format!("?how do I{key}").as_bytes());
        assert!(out.starts_with("> \nonly Enter runs the row of the agent\n> "), "{key:?}: {out}");
        assert!(ran.is_empty(), "{key:?}: {ran:?}");
    }
    // On another row they are what they were.
    let (_, _, ran) = plain(&fx, b"tm how\x1b2tm how\x1b\r");
    assert_eq!(ran.iter().map(|r| r.argv.clone()).collect::<Vec<_>>(), [[fx.path("usr/bin/tmate"), "how".into()], [fx.path("usr/bin/tmux"), "how".into()]]);
}

/// A pasted text is text: it runs nothing and answers nothing, wherever its line ends are.
#[test]
fn keys_a_pasted_text_goes_into_the_line_and_runs_nothing() {
    let fx = basic("skin-paste");
    fx.file("home/.config/prod/agent", "stub\n");
    let loaded = fx.setup().load();
    let pasted = |before: &str, text: &str| {
        let mut st = State::new(false, false);
        typed(&mut st, &loaded, before);
        st.paste(text, Some(&loaded));
        st
    };
    for (before, text, line) in [
        ("", "tmux\n", "tmux"),
        ("tm", "ux new\r", "tmux new"),
        ("tmux ", "a\r\nb\nc\rd\te\r\n", "tmux a b c d e"),
        ("tmux ", "a\n\nb\n\n", "tmux a  b"),
        ("", "a\x1b[2Jb\x07\0\x7f\u{9b}\u{202e}c \u{e9}\u{65e5}", "a[2Jbc \u{e9}\u{65e5}"),
        ("tm", "\r\n", "tm"),
        ("tm", "", "tm"),
    ] {
        let st = pasted(before, text);
        assert_eq!((st.text.as_str(), &st.note), (line, &None), "{text:?}");
        assert_eq!((st.selected, st.rows.len()), (0, crate::cli::answer(&loaded.index, line).len()), "{text:?}");
    }
    // On the agent's row, which stays the one of the line: Enter sends it, on one line.
    for (before, text, line) in [("?", "how\ndo I\n", "how do I"), ("nothing like ", "this\r", "nothing like this")] {
        let mut st = pasted(before, text);
        assert!(matches!(st.current(), Some((h, _)) if h.row.kind == Kind::Agent));
        assert!(matches!(st.key(Key::Enter, Some(&loaded)), Step::Run(r) if r.argv.last().unwrap() == line));
    }
    // As long as a typed line can be, and it says that there was more.
    let mut st = pasted("tm", &"\u{e9}".repeat(5000));
    assert_eq!(st.text.chars().count(), 1024);
    assert_eq!(st.footer(), "the pasted text was cut: a line has 1024 characters at most");
    st.paste("x", Some(&loaded));
    assert_eq!((st.text.chars().count(), st.note.is_some()), (1024, true));
    assert!(pasted("", &format!("{}\n", "x".repeat(1024))).note.is_none());
    // It answers no question.
    let mut st = pasted("", "dig @1.1.1.1");
    let Step::Ask(then) = st.key(Key::Enter, Some(&loaded)) else { panic!("an install asks") };
    assert_eq!(st.answered(then, Answer::Install { install: words(&["/usr/bin/ao"]), try_it: None }), Step::Stay);
    st.paste("a\n", Some(&loaded));
    assert!(st.choice.is_some() && st.text == "dig @1.1.1.1");
    // Before the rows are there it is taken, as typing is.
    let mut st = State::new(false, false);
    st.paste("tmux\n", None);
    st.refresh(Some(&loaded));
    assert_eq!((st.text.as_str(), names(&st)[0]), ("tmux", "tmux"));
}

/// The choice in the plain mode: a letter runs the argv of `ao` and then the command, any
/// other key nothing. In an input of lines the end of the letter's line is not an Enter.
#[test]
fn plain_the_choice_of_an_install() {
    let fx = basic("plain-install");
    let ask = "[a] install  [t] try  Enter: nothing ";
    let (code, out, ran) = plain(&fx, b"dig -v\na\n");
    assert_eq!((code, out.as_str()), (0, format!("> \n{ask}\n> \n").as_str()));
    let argvs = |ran: &[Request]| ran.iter().map(|r| r.argv.join(" ")).collect::<Vec<_>>();
    assert_eq!(argvs(&ran), ["/usr/bin/ao add -- dig", "/bin/true -v"]);
    assert_eq!((ran[0].line.as_str(), ran[1].line.as_str()), ("", "dig -v"));
    let (_, _, ran) = plain(&fx, b"dig\nt\n");
    assert_eq!(argvs(&ran), ["/usr/bin/ao try -- dig", "/bin/true"]);
    // An install that failed or was refused: the command is not run.
    let (_, out, ran) = plain_with(&fx, Opts::default(), b"dig\na\n", false, Ok(Ended::Exited(1)));
    assert_eq!((argvs(&ran).len(), out.as_str()), (1, format!("> \n{ask}\n[exit 1]\n> \n").as_str()));
    // Nothing: Enter, another letter, Ctrl-c, the end of the input.
    for keys in [&b"dig\n\n"[..], b"dig\nx\n", b"dig\n\x03"] {
        let (_, out, ran) = plain(&fx, keys);
        assert_eq!((ran.len(), out.as_str()), (0, format!("> \n{ask}\nnothing was run\n> \n").as_str()), "{keys:?}");
    }
    let (_, out, ran) = plain(&fx, b"dig\n");
    assert_eq!((ran.len(), out.as_str()), (0, format!("> \n{ask}\n").as_str()));
    // On a terminal the letter is shown, and the next Enter is one.
    let (_, out, ran) = plain_with(&fx, Opts::default(), b"dig\na\ntmux\n", true, Ok(Ended::Exited(0)));
    assert!(out.starts_with(&format!("> dig\n{ask}a\n> ")), "{out}");
    assert_eq!(ran.last().unwrap().argv, [fx.path("usr/bin/tmux")]);
    let dry = Opts { dry_run: true, ..Opts::default() };
    let (_, out, ran) = plain_with(&fx, dry, b"dig\na\n", false, Ok(Ended::Exited(0)));
    assert!(ran.is_empty() && out.contains("\nwould run: /usr/bin/ao add -- dig\n"), "{out}");
}

#[test]
fn plain_keys_of_a_line_prompt() {
    let fx = basic("plain-keys");
    let tmux = fx.path("usr/bin/tmux");
    // On a terminal the typed characters are shown by the prompt itself; a backspace
    // takes one back. Characters of more than one byte are one character.
    let (code, out, ran) = plain_with(&fx, Opts::default(), "tmx\x7fux -t caff\u{e8}\r".as_bytes(), true, Ok(Ended::Exited(0)));
    assert_eq!((code, out.as_str()), (0, "> tmx\x08 \x08ux -t caff\u{e8}\n> \n"));
    assert_eq!(ran[0].argv, [tmux.clone(), "-t".to_string(), "caff\u{e8}".to_string()]);
    // Ctrl-u clears the line, Ctrl-w takes a word back, Esc clears (seen at the next key).
    let (_, out, ran) = plain(&fx, b"junk\x15tmux a b\x17\n");
    assert_eq!(out, "> \n> \n> tmux a \n> \n");
    assert_eq!(ran[0].argv, [tmux.clone(), "a".to_string()]);
    let (_, _, ran) = plain(&fx, b"junk\x1btmux\n");
    assert_eq!(ran[0].argv, std::slice::from_ref(&tmux));
    // The sequence of a key the prompt has no use for (an arrow, F1) is read and dropped.
    let (_, _, ran) = plain(&fx, b"tm\x1b[A\x1bOPux\x1b[15~\n");
    assert_eq!(ran[0].argv, std::slice::from_ref(&tmux));
    // Ctrl-c: clears the line; in an empty line it leaves, unless this is the first
    // screen of its console. Ctrl-d in an empty line and the end of the input leave.
    let (code, out, ran) = plain(&fx, b"tmux\x03\x03tmux\n");
    assert_eq!((code, out.as_str(), ran.len()), (0, "> \n> \n", 0));
    let (code, _, ran) = plain_with(&fx, Opts { home: true, ..Opts::default() }, b"\x03\x03tmux\n", false, Ok(Ended::Exited(0)));
    assert_eq!((code, ran.len()), (0, 1));
    let (code, _, ran) = plain(&fx, b"\x04tmux\n");
    assert_eq!((code, ran.len()), (0, 0));
    // Bytes that are not a character, and control characters, are not typed.
    let (_, _, ran) = plain(&fx, b"tm\xff\xfe\x01\x02ux\n");
    assert_eq!(ran[0].argv, [tmux]);
}

/// The injection table on the plain mode: whatever a file is called or holds, the output
/// has no escape sequence and no control character but the line break.
#[test]
fn plain_output_is_sanitised() {
    let fx = Fx::new("plain-inj");
    fx.programs(&["esc\x1b]0;pwn\x07\u{202e}name", "x; touch pwn", "recorder", "vw", "any-shell"]);
    fx.login_shell("usr/bin/any-shell");
    fx.file("usr/share/applications/quoted.desktop", &desktop("Quoted\x1b[2J", "recorder \"a b; touch pwn\"", "Terminal=true\n"));
    fx.file("usr/share/prod/views/net.view", "view \"\x1b]0;pwn\x07\x1b[2J\u{202e}Network; $(touch pwn)\"\n");
    fx.file("usr/share/prod/commands/a.cmd", "fine apk fine \"a \x1b[2J description\"\nnotice note \"\x1b]0;pwn\x07 text\"\n");
    let input = b"esc\t\nx\t\nquoted\t\nnet\t\nfine\t\nnotice\t\nls; touch pwn\t\n\x1b[2Jesc\n";
    for dry_run in [true, false] {
        let (code, out, ran) = plain_with(&fx, Opts { dry_run, ..Opts::default() }, input, false, Ok(Ended::Exited(0)));
        assert_eq!(code, 0);
        assert!(!out.chars().any(|c| (c.is_control() && c != '\n') || c == '\u{202e}'), "{out:?}");
        assert!(out.contains(" 1  esc^[]0;pwn^G\u{fffd}name  program") && out.contains(" 1  Quoted^[[2J      app"), "{out}");
        assert!(out.contains("^[]0;pwn^G text"), "{out}");
        assert_eq!(out.contains("would run: "), dry_run);
        // What runs is the file itself, and the typed line as one element for the shell.
        if !dry_run {
            assert_eq!(ran[0].argv, [fx.path("usr/bin/esc\x1b]0;pwn\x07\u{202e}name")]);
            assert_eq!(ran[1].argv, [fx.path("usr/bin/x; touch pwn")]);
            assert_eq!(ran.iter().find(|r| r.kind == "shell").unwrap().argv[2], "ls; touch pwn");
        } else {
            assert!(ran.is_empty());
        }
    }
    fx.assert_no_pwn();
}

// ---- the desktop (T08.18) ---------------------------------------------------------------

/// The launcher's own window: the typed line over the fin, the rows, what Enter does, the
/// status fields; the colours are entries of the palette `rang theme` writes for it.
#[test]
fn desktop_the_card_fills_its_window() {
    let mut st = picture();
    let agent = Row::new(Kind::Agent, "Ask one", "di", false, Target::Agent);
    st.rows.push((Hit { row: agent, class: None }, Ok(Action::Run { argv: vec!["/usr/bin/rang".into()], terminal: true, confirm: false })));
    let (w, h) = draw::CARD;
    let drawn = |st: &State| {
        let area = ratatui::layout::Rect::new(0, 0, w, h);
        let mut buf = Buffer::empty(area);
        let cursor = draw::card(&mut buf, area, st, STATUS);
        assert_clean(&buf);
        (buf, cursor)
    };
    let (buf, cursor) = drawn(&st);
    let got = lines(&buf);
    let hairline = "\u{2500}".repeat(70);
    let row = |mark: &str, name: &str, description: &str, kind: &str, n: u8| format!(" {mark} {name:<13}  {description:<33}  {kind:>13}  Alt+{n}   ");
    let want = [
        " ".repeat(76),
        format!("{:<76}", "   \u{276f} diff"),
        "\u{2501}".repeat(76),
        row("\u{258e}", "diff", "Compare files line by line", "program", 1),
        row(" ", "disk", "Usage per filesystem", "view", 2),
        row(" ", "display", "Scale and brightness", "system", 3),
        row(" ", "dig", "DNS lookup utility", "install \u{b7} apk", 4),
        row(" ", "difftastic", "Structural diff that understan...", "install \u{b7} apk", 5),
        format!("   {hairline}   "),
        row(" ", "Ask one", "di", "agent", 6),
    ];
    assert_eq!(got[..10], want);
    assert_eq!(got[14], "\u{2500}".repeat(76));
    assert_eq!(got[15], format!("   {:<35}{}   ", "Enter  run /usr/bin/diff", "Alt+Enter in a terminal   Esc clear"));
    assert_eq!(got[16].trim(), STATUS);
    assert_eq!(cursor, (7, 1));
    // The fin goes through its whole gradient, and no text is on it or in its colours.
    assert_eq!((buf[(0, 2)].fg, buf[(75, 2)].fg), (Color::Indexed(232), Color::Indexed(255)));
    let of_fin = |c: Color| matches!(c, Color::Indexed(232..));
    for y in 0..h {
        for x in 0..w {
            let cell = &buf[(x, y)];
            assert!(!of_fin(cell.bg) && (!of_fin(cell.fg) || "\u{276f}\u{2501}\u{258e}".contains(cell.symbol())), "({x}, {y})");
        }
    }
    // On the selected row there is one colour of text; the typed letters are underlined.
    assert!((4..75).all(|x| buf[(x, 3)].fg == Color::Reset && buf[(x, 3)].bg == Color::Indexed(16)));
    assert!(buf[(3, 3)].modifier.contains(Modifier::UNDERLINED) && !buf[(5, 3)].modifier.contains(Modifier::UNDERLINED));
    assert_eq!((buf[(3, 4)].fg, buf[(5, 4)].fg, buf[(19, 4)].fg), (Color::Indexed(19), Color::Reset, Color::Indexed(18)));

    // A long argv takes lines from the list, the selected row stays; so does what there is to say.
    st.rows[0].1 = Ok(Action::Run { argv: vec!["/usr/bin/diff".into(), "x".repeat(150)], terminal: true, confirm: false });
    st.notices = vec!["The disk is full.".into()];
    let got = lines(&drawn(&st).0);
    assert!(got[13].starts_with("   Enter  run /usr/bin/diff xxx") && got[3].contains("The disk is full.") && got[4].starts_with(" \u{258e} diff"), "{got:#?}");
    // Every key of the table is there, with the name it has on the desktop.
    st.help = true;
    st.notices.clear();
    let got = lines(&drawn(&st).0);
    assert!(got[7].starts_with("   Alt+Enter ") && got[11].starts_with("   F1 "), "{got:#?}");
    assert!(got[10].ends_with(&format!("{:<53}   ", "clear the box; in an empty box: hide")) && !got[15].contains("Esc"), "{got:#?}");
    // So they are when there is nothing else to show.
    let mut st = State::new(false, false);
    let got = lines(&drawn(&st).0);
    assert!(got[3].contains("Type the name of a program") && got[5].starts_with("   Tab ") && got[13].starts_with("   F1 "), "{got:#?}");
    // The line at the bottom says what the two keys do now: another thing than with a line typed.
    assert!(got[15].ends_with("  Alt+Enter a shell   Esc hide   "), "{got:#?}");
    // A question has the footer for itself.
    st.choice = Some(Choice::Confirm(Request { argv: vec!["/usr/bin/swaymsg".into(), "exit".into()], kind: "system", key: "log out".into(), line: String::new(), then: None }));
    assert_eq!(lines(&drawn(&st).0)[15].trim(), "run /usr/bin/swaymsg exit? [y/N]");
    // A window that somebody made too small still has the line.
    let area = ratatui::layout::Rect::new(0, 0, 30, 5);
    let mut buf = Buffer::empty(area);
    draw::card(&mut buf, area, &picture(), STATUS);
    assert!(lines(&buf)[0].starts_with("> di"));
}

/// An application with a window of its own is started, not run in a terminal, unless `Alt+Enter`
/// says so; and the end of the session asks.
#[test]
fn desktop_an_application_is_opened_and_log_out_asks() {
    let fx = basic("skin-desktop");
    fx.programs(&["viewer", "swaymsg"]);
    fx.file("usr/share/applications/viewer.desktop", &desktop("Viewer", "viewer %u", "Terminal=false\n"));
    let setup = Setup { sources: fx.sources(true), ..fx.setup() };
    let loaded = setup.load();
    let request = Request { argv: vec![fx.path("usr/bin/viewer"), "a b".into()], kind: "app", key: "viewer".into(), line: "viewer 'a b'".into(), then: None };
    for (key, want) in [(Key::Enter, Step::Open(request.clone())), (Key::AltEnter, Step::Run(request.clone()))] {
        let mut st = State::new(false, false);
        typed(&mut st, &loaded, "viewer 'a b'");
        assert_eq!(st.footer(), format!("Enter  run {} 'a b'", fx.path("usr/bin/viewer")));
        assert_eq!(st.key(key, Some(&loaded)), want);
    }
    // It needs no terminal, so a suspended program is not in its way; one in a terminal is.
    let mut st = State::new(false, false);
    st.job = Some("top".into());
    typed(&mut st, &loaded, "viewer 'a b'");
    assert_eq!(st.key(Key::AltEnter, Some(&loaded)), Step::Stay);
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Open(request));
    let mut st = State::new(false, false);
    typed(&mut st, &loaded, "log out");
    assert_eq!(st.key(Key::Enter, Some(&loaded)), Step::Stay);
    assert!(matches!(st.key(Key::Char('y'), Some(&loaded)), Step::Run(r) if r.argv == [fx.path("usr/bin/swaymsg"), "exit".into()]));
}
