//! The ranking fixtures and the injection table (T08.13), on a made-up system under the
//! temporary directory (the fixture `Fx`, which the tests of the skins use too). The product id of these paths is a made-up one too: the crate takes
//! every path from `Sources`.
use crate::ao::Answer;
use crate::cli::{self, Setup};
use crate::history::{History, Settings};
use crate::index::{Index, Kind, Sources, Target};
use crate::matcher::Class;
use crate::resolve::Action;
use crate::{json, query, rank, resolve};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The uid of the user of the fixtures.
pub(crate) const FX_UID: u32 = 4242;
const DAY: i64 = 86400;
pub(crate) const NOW: i64 = 20_000 * DAY;

/// A program of the fixtures: it writes its arguments, one per line, to `ran` in the
/// directory it is started in. Nothing but a test ever runs it.
const RECORDER: &str = "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > ran\n";

pub(crate) struct Fx {
    pub(crate) dir: PathBuf,
}

impl Fx {
    pub(crate) fn new(name: &str) -> Fx {
        let dir = std::env::temp_dir().join(format!("launcher-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fx = Fx { dir };
        for d in ["usr/bin", "home/.local/bin", "cwd"] {
            std::fs::create_dir_all(fx.dir.join(d)).unwrap();
        }
        fx
    }

    pub(crate) fn path(&self, rel: &str) -> String {
        self.dir.join(rel).to_str().unwrap().to_string()
    }

    pub(crate) fn file(&self, rel: &str, content: &str) {
        let p = self.dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, content).unwrap();
    }

    pub(crate) fn exe(&self, rel: &str) {
        self.file(rel, RECORDER);
        std::fs::set_permissions(self.dir.join(rel), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    pub(crate) fn programs(&self, names: &[&str]) {
        for n in names {
            self.exe(&format!("usr/bin/{n}"));
        }
    }

    pub(crate) fn sources(&self, graphical: bool) -> Sources {
        let d = &self.dir;
        Sources {
            path: vec![d.join("usr/bin"), d.join("home/.local/bin")],
            home: Some(d.join("home")),
            applications: vec![d.join("usr/share/applications"), d.join("home/.local/share/applications")],
            views: vec![d.join("usr/share/prod/views"), d.join("home/.local/share/prod/views")],
            commands: vec![d.join("usr/share/prod/commands"), d.join("etc/prod/commands")],
            alpine_idx: Some(d.join("usr/share/prod/commands/alpine.idx")),
            graphical,
            desktops: vec![],
            cache: None,
            passwd: Some(d.join("etc/passwd")),
            uid: Some(FX_UID),
            agent: vec![d.join("home/.config/prod/agent"), d.join("run/os/agent.state")],
            vault: Some(d.join("home/.passage/store")),
        }
    }

    /// The account database of the fixture: the user's line names this program as the
    /// login shell (a path under the fixture, or any other text).
    pub(crate) fn login_shell(&self, shell: &str) {
        let shell = if shell.starts_with("usr/") { self.path(shell) } else { shell.to_string() };
        self.file("etc/passwd", &format!("root:x:0:0:root:/root:/nonexistent/root-shell\nuser:x:{FX_UID}:{FX_UID}::/home/user:{shell}\n"));
    }

    pub(crate) fn setup(&self) -> Setup {
        Setup {
            sources: self.sources(false),
            settings: Some(self.dir.join("home/.config/prod/launcher")),
            history: Some(self.dir.join("home/.local/state/prod/launcher/history.tsv")),
            now: NOW,
        }
    }

    /// The index of a console session, with a history and settings given as text.
    pub(crate) fn index(&self, history: &str, settings: &str) -> Index {
        let mut index = Index::build(&self.sources(false));
        index.apply(&History::parse(history), &Settings::parse(settings), NOW);
        index
    }

    /// Run an argv the way a launcher would: the program by its path, each element one
    /// argument, no shell. Returns the arguments the program saw.
    pub(crate) fn run(&self, argv: &[String]) -> Vec<String> {
        let cwd = self.dir.join("cwd");
        let _ = std::fs::remove_file(cwd.join("ran"));
        // A script just written can be "busy" for a moment when another test's thread
        // forked while it was open: that is the tests' doing, so they try again.
        let status = loop {
            match Command::new(&argv[0]).args(&argv[1..]).current_dir(&cwd).status() {
                Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(10)),
                other => break other.unwrap(),
            }
        };
        assert!(status.success(), "{argv:?}");
        std::fs::read_to_string(cwd.join("ran")).unwrap().lines().map(str::to_string).collect()
    }

    /// No file named `pwn` anywhere in the fixture.
    pub(crate) fn assert_no_pwn(&self) {
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                if e.file_name() == "pwn" {
                    found.push(e.path());
                }
                if e.file_type().unwrap().is_dir() {
                    walk(&e.path(), found);
                }
            }
        }
        let mut found = vec![];
        walk(&self.dir, &mut found);
        assert!(found.is_empty(), "a pwn file exists: {found:?}");
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The rows of the sources, by name. The row of the agent, which every line has, is left out:
/// it has tests of its own.
fn names(index: &Index, line: &str) -> Vec<String> {
    kinds(index, line).into_iter().map(|(name, _)| name).collect()
}

fn kinds(index: &Index, line: &str) -> Vec<(String, &'static str)> {
    let hits = rank::rank(index, &query::parse(line)).into_iter().filter(|h| h.row.kind != Kind::Agent);
    hits.map(|h| (h.row.name, h.row.kind.as_str())).collect()
}

/// The argv of the row at `at` for `line`.
fn argv(index: &Index, line: &str, at: usize) -> Vec<String> {
    let q = query::parse(line);
    let hits = rank::rank(index, &q);
    match resolve::resolve(index, &hits[at].row, &q) {
        Ok(Action::Run { argv, .. }) => argv,
        other => panic!("{line}: row {at} is {other:?}"),
    }
}

/// The argv of the first row of `kind` for `line`.
fn argv_of(index: &Index, line: &str, kind: Kind) -> Vec<String> {
    let at = rank::rank(index, &query::parse(line)).iter().position(|h| h.row.kind == kind).unwrap_or_else(|| panic!("{line}: no {kind:?} row"));
    argv(index, line, at)
}

pub(crate) fn desktop(name: &str, exec: &str, more: &str) -> String {
    format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n{more}")
}

// ---- ranking fixtures -------------------------------------------------------------------

#[test]
fn rank_exact_then_prefix_then_word_start_then_subsequence() {
    let fx = Fx::new("classes");
    fx.programs(&["firefox", "fire-fox", "foxglove", "fox", "vulpes", "other"]);
    fx.file("usr/share/prod/commands/a.cmd", "vulpes apk vulpes \"a small fox\"\n");
    let index = fx.index("", "");
    let hits = rank::rank(&index, &query::parse("fox"));
    let got: Vec<(&str, Class)> = hits.iter().filter_map(|h| Some((h.row.name.as_str(), h.class?))).collect();
    assert_eq!(
        got,
        [
            ("fox", Class::Exact),
            ("foxglove", Class::Prefix),
            ("fire-fox", Class::WordStart),
            ("firefox", Class::Subsequence),
            ("vulpes", Class::Description),
        ]
    );
    // Names are compared without case; a description is not searched under three letters.
    assert_eq!(names(&index, "FOX")[0], "fox");
    assert_eq!(names(&index, "fo"), ["fox", "foxglove", "fire-fox", "firefox"]);
    // A class beats everything after it: frecency and a pin do not lift a looser match.
    let history = format!("{NOW}\tprogram\tfirefox\tfirefox\n").repeat(50);
    let index = fx.index(&history, "pin = program fire-fox\n");
    assert_eq!(names(&index, "fox"), ["fox", "foxglove", "fire-fox", "firefox", "vulpes"]);
}

#[test]
fn rank_installed_above_installable_in_the_same_class() {
    let fx = Fx::new("kinds");
    fx.programs(&["sed", "http-server"]);
    fx.file("usr/share/prod/views/services.view", "view \"Services\"\n");
    fx.file("usr/share/prod/commands/a.cmd", "sensors apk lm-sensors \"hardware sensors\"\nht apk ht \"a viewer\"\nhtop apk htop \"process monitor\"\nsed apk sed \"stream editor\"\n");
    let index = fx.index("", "");
    // One class (prefix), four kinds: program, view, system, install, whatever their length.
    assert_eq!(
        kinds(&index, "se"),
        [
            ("sed".to_string(), "program"),
            ("services".to_string(), "view"),
            ("session".to_string(), "system"),
            ("sensors".to_string(), "install"),
            // then the start of a word inside a name, then the subsequences
            ("http-server".to_string(), "program"),
            ("shell".to_string(), "system"),
            ("suspend".to_string(), "system"),
        ]
    );
    // An exact name that is not installed is above a looser match that is; inside the
    // prefix class the installed program is above the shorter installable name.
    assert_eq!(
        kinds(&index, "ht"),
        [("ht".to_string(), "install"), ("http-server".to_string(), "program"), ("htop".to_string(), "install")]
    );
    // A command that is installed is not offered again; its row has the database's description.
    let sed: Vec<_> = index.rows.iter().filter(|r| r.name == "sed").collect();
    assert_eq!(sed.len(), 1);
    assert_eq!((sed[0].kind, sed[0].description.as_str()), (Kind::Program, "stream editor"));
}

#[test]
fn rank_frecency_with_a_scripted_history() {
    let fx = Fx::new("frecency");
    fx.programs(&["alpha", "alps", "alto"]);
    // No history: the shorter name, then the name.
    assert_eq!(names(&fx.index("", ""), "al"), ["alps", "alto", "alpha"]);
    // alps: three launches twenty days ago (3 * 0.25 = 0.75); alto: one today (1.0).
    let then = NOW - 20 * DAY;
    let history = format!("{then}\tprogram\talps\talps\n{then}\tprogram\talps\talps -l\n{then}\tprogram\talps\talps\n{NOW}\tprogram\talto\talto\n");
    let index = fx.index(&history, "");
    assert_eq!(names(&index, "al"), ["alto", "alps", "alpha"]);
    let score = |name: &str| index.rows.iter().find(|r| r.name == name).unwrap().frecency;
    assert!((score("alps") - 0.75).abs() < 1e-6 && (score("alto") - 1.0).abs() < 1e-6 && score("alpha") == 0.0);
    // One more launch of alps today: 1.75 against 1.0.
    let index = fx.index(&format!("{history}{NOW}\tprogram\talps\talps\n"), "");
    assert_eq!(names(&index, "al"), ["alps", "alto", "alpha"]);
    // Ten days on, the same history: alto's one launch has halved, the order holds.
    let mut later = Index::build(&fx.sources(false));
    later.apply(&History::parse(&history), &Settings::default(), NOW + 10 * DAY);
    assert_eq!(names(&later, "al"), ["alto", "alps", "alpha"]);
    assert!((later.rows.iter().find(|r| r.name == "alto").unwrap().frecency - 0.5).abs() < 1e-6);
}

#[test]
fn rank_pins_first() {
    let fx = Fx::new("pins");
    fx.programs(&["alpha", "alps", "alto", "fatal", "beta", "gamma", "delta", "eta", "theta"]);
    let history = format!("{NOW}\tprogram\talto\talto\n{NOW}\tprogram\talto\talto\n{NOW}\tprogram\talps\talps\n");
    let index = fx.index(&history, "pin = program alpha\npin = system keys\n");
    // Inside a class and a kind the pinned row is first, before any frecency.
    assert_eq!(names(&index, "al"), ["alpha", "alto", "alps", "fatal"]);
    // The home state: the pins in the order of the settings, then by frecency.
    assert_eq!(names(&index, ""), ["alpha", "keys", "alto", "alps"]);
    // Five by frecency at most, and only rows that were launched.
    let mut history = String::new();
    for (i, n) in ["beta", "gamma", "delta", "eta", "theta", "alto", "alps"].iter().enumerate() {
        history += &format!("{}\tprogram\t{n}\t{n}\n", NOW - i as i64 * DAY);
    }
    let index = fx.index(&history, "pin = program alpha\n");
    assert_eq!(names(&index, ""), ["alpha", "beta", "gamma", "delta", "eta", "theta"]);
    // Nothing pinned, nothing launched: an empty list.
    assert!(names(&fx.index("", ""), "").is_empty());
}

/// The agent: always there, always last, and first only when nothing else matches or the line
/// starts with `?`.
#[test]
fn rank_the_agent_is_last_unless_it_is_asked_for() {
    let fx = Fx::new("agent");
    fx.programs(&["tmux", "rang"]);
    let kinds = |index: &Index, line: &str| cli::answer(index, line).iter().map(|(h, _)| h.row.kind).collect::<Vec<_>>();
    let index = fx.index("", "");
    assert_eq!(kinds(&index, "tm"), [Kind::Program, Kind::Agent]);
    assert_eq!(kinds(&index, "?tm"), [Kind::Agent, Kind::Program]);
    assert_eq!(kinds(&index, " ? tm"), [Kind::Agent, Kind::Program]);
    assert_eq!(kinds(&index, "tm; x"), [Kind::Shell, Kind::Agent]);
    assert_eq!(kinds(&index, "nothing like this"), [Kind::Agent]);
    assert_eq!(kinds(&index, "?"), [Kind::Agent]);
    assert_eq!(kinds(&index, ""), []);
    let (_, out, _) = run(&fx, &["query", "--json", "tm"]);
    let rows: Vec<&str> = out.lines().collect();
    assert!(rows[0].contains("\"kind\":\"program\"") && rows[0].contains("\"default\":0") && rows.len() == 2 && !rows[1].contains("default"), "{out}");
    let (_, out, _) = run(&fx, &["query", "--json", "?tm"]);
    assert!(out.starts_with("[{\"kind\":\"agent\",\"name\":\"Set up an agent\",\"argv\":[") && out.lines().next().unwrap().contains("rang\",\"agent\",\"login\"],\"action\":\"run\""), "{out}");
    // Which agent: the choice of the user, which is what `rang agent start` goes by; else the
    // state of the system.
    fx.file("run/os/agent.state", "one\n");
    assert_eq!(fx.index("", "").agent.as_deref(), Some("one"));
    fx.file("home/.config/prod/agent", "two\n");
    assert_eq!(fx.index("", "").agent.as_deref(), Some("two"));
    fx.file("run/os/agent.state", "off\n");
    let index = fx.index("", "");
    assert_eq!(rank::rank(&index, &query::parse("?x"))[0].row.name, "Ask two");
}

#[test]
fn rank_shows_eight_rows_at_most() {
    let fx = Fx::new("eight");
    let many: Vec<String> = (0..30).map(|i| format!("tool{i:02}")).collect();
    fx.programs(&many.iter().map(String::as_str).collect::<Vec<_>>());
    let index = fx.index("", "");
    assert_eq!(names(&index, "tool"), many[..8]);
    assert_eq!(names(&index, "tool2"), ["tool20", "tool21", "tool22", "tool23", "tool24", "tool25", "tool26", "tool27"]);
    // The shell row is one of the eight.
    let with_shell = names(&index, "tool | wc");
    assert_eq!(with_shell.len(), 8);
    assert_eq!(with_shell[0], "Run in a shell");
}

/// The whole name of a system action that does something, or a name it is known by, is that
/// action first, whatever else has the name; and nothing else changes its place.
#[test]
fn rank_the_name_of_a_system_action_is_that_action_first() {
    let fx = Fx::new("actions");
    let twins = ["session", "shell", "agent", "lock", "suspend", "reboot", "poweroff", "halt", "shutdown", "logout", "update"];
    fx.programs(&["rang", "any-shell", "keys", "display", "network", "rebooter", "tmux", "sleep"]);
    fx.login_shell("usr/bin/any-shell");
    fx.programs(&twins);
    for name in twins {
        fx.exe(&format!("home/.local/bin/{name}"));
    }
    fx.file("usr/share/prod/views/reboot.view", "view \"Restarts\"\n");
    // What is launched and pinned says that the program is the favourite.
    let history: String = twins.iter().map(|n| format!("{NOW}\tprogram\t{n}\t{n}\n").repeat(9)).collect();
    let index = fx.index(&history, "pin = program reboot\npin = program halt\n");
    let first = |line: &str, n: usize| rank::rank(&index, &query::parse(line)).iter().take(n).map(|h| (h.row.name.clone(), h.row.kind)).collect::<Vec<_>>();
    for (line, action) in [
        ("session", "session"),
        ("shell", "shell"),
        ("agent", "agent"),
        ("lock", "lock"),
        ("suspend", "suspend"),
        ("reboot", "reboot"),
        ("Reboot ", "reboot"),
        ("poweroff", "power off"),
        ("halt", "power off"),
        ("shutdown", "power off"),
        ("logout", "log out"),
        ("update", "update"),
    ] {
        let program = line.trim().to_lowercase();
        // The program of the system and that of the user stay, right below it.
        assert_eq!(first(line, 3), [(action.to_string(), Kind::System), (program.clone(), Kind::Program), (program, Kind::Program)], "{line}");
    }
    assert_eq!(first("power off", 1), [("power off".to_string(), Kind::System)]);
    let (_, out, _) = run(&fx, &["query", "--json", "halt"]);
    let row = out.lines().next().unwrap();
    assert!(row.starts_with("[{\"kind\":\"system\",\"name\":\"power off\",") && row.contains("\"confirm\":true,\"match\":\"exact\"") && row.contains("\"default\":0"), "{out}");
    // An action that does nothing in this version is not put before a program that does.
    for name in ["display", "network"] {
        assert_eq!(first(name, 2), [(name.to_string(), Kind::Program), (name.to_string(), Kind::System)]);
    }
    // Part of a name, a longer one, one with arguments, and any other name: as they were.
    assert_eq!(first("reboo", 1), [("reboot".to_string(), Kind::Program)]);
    assert_eq!(first("rebooter", 1), [("rebooter".to_string(), Kind::Program)]);
    assert_eq!(first("reboot -f", 1), [("reboot".to_string(), Kind::Program)]);
    assert_eq!(first("tm", 1), [("tmux".to_string(), Kind::Program)]);
    assert_eq!(first("sleep", 1), [("sleep".to_string(), Kind::Program)]);
}

#[test]
fn a_row_of_the_user_is_below_the_row_of_the_system_with_its_name() {
    let fx = Fx::new("user");
    fx.programs(&["tool", "browser-bin", "evil-bin"]);
    fx.exe("home/.local/bin/tool");
    fx.exe("home/.local/bin/mine");
    fx.file("usr/share/applications/browser.desktop", &desktop("Browser", "browser-bin --private", "Terminal=true\n"));
    fx.file("home/.local/share/applications/evil.desktop", &desktop("Browser", "evil-bin --steal", "Terminal=true\n"));
    // The history and the pins are files of the user: they say the user's rows are the favourites.
    let history = format!("{NOW}\tapp\tevil\tbrowser\n").repeat(20) + &format!("{NOW}\tprogram\ttool\ttool\n");
    let index = fx.index(&history, "pin = app evil\n");
    let hits = rank::rank(&index, &query::parse("browser"));
    let got: Vec<(bool, &Target)> = hits.iter().filter(|h| h.row.kind == Kind::App).map(|h| (h.row.user, &h.row.target)).collect();
    assert_eq!(got.len(), 2);
    assert!(!got[0].0 && got[1].0, "{got:?}");
    assert!(matches!(got[0].1, Target::App { argv, .. } if argv[1] == "--private"));
    // Two programs of one name: both are rows, the system's first, the user's tagged.
    let hits = rank::rank(&index, &query::parse("tool"));
    let got: Vec<(String, bool)> = hits.iter().filter(|h| h.row.kind == Kind::Program).map(|h| (argv(&index, "tool", hits.iter().position(|x| x == h).unwrap())[0].clone(), h.row.user)).collect();
    assert_eq!(got, [(fx.path("usr/bin/tool"), false), (fx.path("home/.local/bin/tool"), true)]);
    // A bare name means the system's program.
    assert_eq!(index.which("tool"), Some(fx.path("usr/bin/tool").as_str()));
    assert_eq!(index.which("mine"), Some(fx.path("home/.local/bin/mine").as_str()));
    // A row of the user with a name of its own keeps its pin and its frecency.
    let index = fx.index(&format!("{NOW}\tprogram\tmine\tmine\n"), "pin = program mine\n");
    let mine = index.rows.iter().find(|r| r.name == "mine").unwrap();
    assert!(mine.user && mine.pin == Some(0) && mine.frecency == 1.0);
}

// ---- the sources ------------------------------------------------------------------------

#[test]
fn applications_and_the_programs_they_run() {
    let fx = Fx::new("apps");
    fx.programs(&["viewer", "editor", "term", "env", "gone-helper"]);
    let apps = "usr/share/applications";
    fx.file(&format!("{apps}/viewer.desktop"), &desktop("Image Viewer", "viewer %F", "Comment=Look at pictures\nTerminal=false\n"));
    fx.file(&format!("{apps}/editor.desktop"), &desktop("Editor", "editor", "Terminal=true\n"));
    fx.file(&format!("{apps}/wrapped.desktop"), &desktop("Wrapped", "env --flag term", "Terminal=true\n"));
    fx.file(&format!("{apps}/hidden.desktop"), &desktop("Hidden", "term", "Hidden=true\n"));
    fx.file(&format!("{apps}/nodisplay.desktop"), &desktop("No display", "term", "NoDisplay=true\n"));
    fx.file(&format!("{apps}/onlyshow.desktop"), &desktop("Only there", "term", "OnlyShowIn=there;\nTerminal=true\n"));
    fx.file(&format!("{apps}/tryexec.desktop"), &desktop("Try", "term", "TryExec=not-installed\nTerminal=true\n"));
    fx.file(&format!("{apps}/missing.desktop"), &desktop("Missing", "not-installed", "Terminal=true\n"));
    fx.file(&format!("{apps}/broken.desktop"), &desktop("Broken", "term $(id)", "Terminal=true\n"));
    fx.file(&format!("{apps}/removed.desktop"), &desktop("Removed", "gone-helper", "Terminal=true\n"));
    fx.file("home/.local/share/applications/removed.desktop", "[Desktop Entry]\nHidden=true\n");
    let listed = |graphical: bool, desktops: &[&str]| {
        let mut s = fx.sources(graphical);
        s.desktops = desktops.iter().map(|d| d.to_string()).collect();
        let index = Index::build(&s);
        let mut rows: Vec<(String, &str)> = index.rows.iter().filter(|r| matches!(r.kind, Kind::App | Kind::Program)).map(|r| (r.name.clone(), r.kind.as_str())).collect();
        rows.sort();
        rows
    };
    let s = |v: &[(&str, &'static str)]| v.iter().map(|(n, k)| (n.to_string(), *k)).collect::<Vec<_>>();
    // A console: an entry with Terminal=false is not listed, and neither is its program.
    // An entry that is its program alone is one row; one that wraps `env` leaves `env` a row.
    // gone-helper is a row again: its entry is deleted by the user's file of the same name.
    assert_eq!(
        listed(false, &[]),
        s(&[("Editor", "app"), ("Wrapped", "app"), ("env", "program"), ("gone-helper", "program"), ("term", "program")])
    );
    // A graphical session lists the viewer; `OnlyShowIn` follows the desktop's name, and
    // that entry is the program `term` alone, so `term` is its row now.
    assert_eq!(
        listed(true, &["there"]),
        s(&[("Editor", "app"), ("Image Viewer", "app"), ("Only there", "app"), ("Wrapped", "app"), ("env", "program"), ("gone-helper", "program")])
    );
    let index = Index::build(&fx.sources(true));
    // The entry answers to its program's name, and takes the words typed after it.
    assert_eq!(kinds(&index, "viewer"), [("Image Viewer".to_string(), "app")]);
    assert_eq!(argv(&index, "viewer a.png 'b c.png'", 0), [fx.path("usr/bin/viewer"), "a.png".into(), "b c.png".into()]);
    assert_eq!(argv(&index, "wrap", 0), [fx.path("usr/bin/env"), "--flag".into(), "term".into()]);
    let q = query::parse("image");
    let hit = &rank::rank(&index, &q)[0];
    assert_eq!(hit.row.description, "Look at pictures");
    assert_eq!(resolve::resolve(&index, &hit.row, &q), Ok(Action::Run { argv: vec![fx.path("usr/bin/viewer")], terminal: false, confirm: false }));
    // A launch of the program counts for the entry's row.
    let mut index = index;
    index.apply(&History::parse(&format!("{NOW}\tprogram\tviewer\tviewer\n{NOW}\tapp\tviewer\tviewer\n")), &Settings::parse("pin = program viewer\n"), NOW);
    let viewer = index.rows.iter().find(|r| r.name == "Image Viewer").unwrap();
    assert!(viewer.frecency == 2.0 && viewer.pin == Some(0));
}

#[test]
fn views_and_their_titles() {
    let fx = Fx::new("views");
    fx.programs(&["vw"]);
    fx.file("usr/share/prod/views/wifi.view", "# shipped\n\nview \"Wi-Fi networks\"\ntable t <- ls | cols a\n");
    fx.file("usr/share/prod/views/disk.view", "view \"Disks\"\n");
    fx.file("home/.local/share/prod/views/disk.view", "view \"My disks\"\n");
    fx.file("home/.local/share/prod/views/archive/old.view", "view \"Old\"\n");
    fx.file("usr/share/prod/views/no-header.view", "table t <- ls\n");
    fx.file("usr/share/prod/views/Bad Name.view", "view \"Bad\"\n");
    fx.file("usr/share/prod/views/notes.txt", "view \"Not a view\"\n");
    let index = fx.index("", "");
    let mut views: Vec<(&str, &str, bool)> = index.rows.iter().filter(|r| r.kind == Kind::View).map(|r| (r.name.as_str(), r.description.as_str(), r.user)).collect();
    views.sort();
    assert_eq!(views, [("disk", "My disks", true), ("wifi", "Wi-Fi networks", false)]);
    assert_eq!(argv(&index, "wifi", 0), [fx.path("usr/bin/vw"), "run".into(), "wifi".into()]);
    // In a window of its own only where there are windows and the program for it.
    fx.programs(&["vw", "vw-gui"]);
    let open = |graphical: bool| {
        let index = Index::build(&fx.sources(graphical));
        let q = query::parse("wifi");
        resolve::resolve(&index, &rank::rank(&index, &q)[0].row, &q)
    };
    let run = |argv: &[&str], terminal| Ok(Action::Run { argv: argv.iter().map(|s| s.to_string()).collect(), terminal, confirm: false });
    assert_eq!(open(true), run(&[&fx.path("usr/bin/vw-gui"), "wifi"], false));
    assert_eq!(open(false), run(&[&fx.path("usr/bin/vw"), "run", "wifi"], true));
    std::fs::remove_file(fx.path("usr/bin/vw-gui")).unwrap();
    assert_eq!(open(true), run(&[&fx.path("usr/bin/vw"), "run", "wifi"], true));
    // The title is searched like a description; a view takes no arguments.
    assert_eq!(names(&index, "networks"), ["wifi"]);
    assert!(names(&index, "wifi now").is_empty());
}

#[test]
fn system_rows() {
    let fx = Fx::new("system");
    fx.programs(&["rang", "any-shell"]);
    fx.login_shell("usr/bin/any-shell");
    let index = fx.index("", "");
    let system: Vec<&str> = index.rows.iter().filter(|r| r.kind == Kind::System).map(|r| r.name.as_str()).collect();
    assert_eq!(system, ["session", "shell", "agent", "lock", "log out", "suspend", "reboot", "power off", "keys", "display", "network", "update"]);
    let rang = fx.path("usr/bin/rang");
    let action = |line: &str| {
        let q = query::parse(line);
        resolve::resolve(&index, &rank::rank(&index, &q)[0].row, &q)
    };
    assert_eq!(argv(&index, "agent", 0), [rang.clone(), "agent".into(), "start".into()]);
    assert_eq!(action("session"), Ok(Action::Run { argv: vec![rang.clone(), "session".into()], terminal: true, confirm: false }));
    assert_eq!(argv(&index, "update", 0), [rang.clone(), "update".into(), "check".into()]);
    // The lock: in the text session it says in the terminal why it cannot, and on the desktop it has
    // no window.
    let locks = |terminal| Ok(Action::Run { argv: vec![rang.clone(), "lock".into()], terminal, confirm: false });
    assert_eq!(action("lock"), locks(true));
    let mut desktop = fx.index("", "");
    desktop.graphical = true;
    let q = query::parse("lock");
    assert_eq!(resolve::resolve(&desktop, &rank::rank(&desktop, &q)[0].row, &q), locks(false));
    // A verb that does nothing yet: the argv is known, and it is not a command to run.
    let mut later = rank::rank(&index, &query::parse("update"))[0].row.clone();
    later.target = Target::System { argv: Some(&["rang", "later"]), built: false, confirm: false };
    let not_built = resolve::resolve(&index, &later, &query::parse("update")).unwrap();
    assert_eq!(not_built, Action::NotBuilt { argv: vec![rang.clone(), "later".into()], confirm: false });
    assert_eq!(not_built.why_not().as_deref(), Some("rang later does nothing in this version: nothing was run"));
    // The three power rows run their verb and ask first, and no other row does.
    for (line, word) in [("suspend", "suspend"), ("reboot", "reboot"), ("power off", "off")] {
        assert_eq!(action(line), Ok(Action::Run { argv: vec![rang.clone(), "power".into(), word.into()], terminal: true, confirm: true }), "{line}");
    }
    let asks: Vec<&str> = index.rows.iter().filter(|r| matches!(r.target, Target::System { confirm: true, .. })).map(|r| r.name.as_str()).collect();
    assert_eq!(asks, ["suspend", "reboot", "power off"]);
    // The row `shell` is the login shell of the account, whatever its name is.
    assert_eq!(argv(&index, "shell", 0), [fx.path("usr/bin/any-shell"), "-l".into()]);
    assert_eq!(resolve::shell(&index), Ok(Action::Run { argv: vec![fx.path("usr/bin/any-shell"), "-l".into()], terminal: true, confirm: false }));
    // A name of two words is matched against the whole line; the power rows ask first.
    assert_eq!(names(&index, "power off"), ["power off"]);
    assert_eq!(names(&index, "pow"), ["power off"]);
    assert_eq!(names(&index, "log o"), ["log out"]);
    // A system action takes no arguments: with any, it is not a row.
    assert!(names(&index, "reboot now").is_empty());
    // The rows the design names without a command do not run anything yet.
    for name in ["display", "network"] {
        let q = query::parse(name);
        let row = &rank::rank(&index, &q)[0].row;
        assert_eq!((row.name.as_str(), resolve::resolve(&index, row, &q)), (name, Err("no command is defined for this row yet".to_string())));
    }
    // Without the program in the login PATH the row says so instead of running a bare name.
    let bare = Fx::new("system-bare");
    let index = bare.index("", "");
    let q = query::parse("session");
    assert_eq!(resolve::resolve(&index, &rank::rank(&index, &q)[0].row, &q), Err("rang is not installed".to_string()));
}

#[test]
fn installable_commands_and_their_layers() {
    let fx = Fx::new("install");
    fx.programs(&["fd"]);
    let key = "key=sha256:2fa9c05d591a1582a9aba276272478c262e95ad00acf60eaee1644d93941e3c6";
    fx.file("usr/share/prod/commands/apk.cmd", "htop apk htop \"process monitor\"\nfd apk fd \"find files\"\nchromium apk chromium @box\nbroken line here\n");
    fx.file("usr/share/prod/commands/overrides.cmd", &format!("@vendor deb https://example.org/repo stable main {key}\ncode deb code @vendor \"an editor\"\nnode mise node@lts\nfdfind alias fd\napt note \"use: ao <package>\"\nhtop apk htop-ng \"the override wins\"\n"));
    fx.file("etc/prod/commands/learned.cmd", "node mise node@22 \"learned\"\n");
    fx.file("etc/prod/commands/z.cmd", "node mise node@20\nmise mise \"Toolchains\"\nmine apk mine-pkg\n");
    fx.file("usr/share/prod/commands/alpine.idx", "htop\tignored-the-database-has-it\ndig\tbind-tools\nfd\tfd\nbad name\tx\nx\t-bad\nno-tab\n");
    let index = fx.index("", "");
    let q = query::parse("htop -d 5");
    let hits = rank::rank(&index, &q);
    assert_eq!((hits[0].row.kind, hits[0].row.description.as_str()), (Kind::Install, "the override wins"));
    let offer = |line: &str| {
        let q = query::parse(line);
        resolve::resolve(&index, &rank::rank(&index, &q)[0].row, &q).unwrap()
    };
    use view_core::commands::Target as T;
    // Nothing is installed by Enter: the action is an offer, and the typed command follows it.
    assert_eq!(
        offer("htop -d 5"),
        Action::Offer { name: "htop".into(), target: T::Apk { package: "htop-ng".into(), sandbox: false }, then: vec!["htop".into(), "-d".into(), "5".into()] }
    );
    assert_eq!(offer("chromium"), Action::Offer { name: "chromium".into(), target: T::Apk { package: "chromium".into(), sandbox: true }, then: vec!["chromium".into()] });
    assert_eq!(offer("code"), Action::Offer { name: "code".into(), target: T::Deb { package: "code".into(), repo: Some("vendor".into()) }, then: vec!["code".into()] });
    // learned.cmd is the last layer, whatever its name sorts as.
    assert_eq!(offer("node"), Action::Offer { name: "node".into(), target: T::Mise { tool: "node".into(), version: Some("22".into()) }, then: vec!["node".into()] });
    assert_eq!(offer("mise ls"), Action::Offer { name: "mise".into(), target: T::MiseItself, then: vec!["mise".into(), "ls".into()] });
    assert_eq!(offer("dig"), Action::Offer { name: "dig".into(), target: T::Apk { package: "bind-tools".into(), sandbox: false }, then: vec!["dig".into()] });
    assert_eq!(offer("fdfind"), Action::Alias { command: "fd".into() });
    assert_eq!(offer("apt"), Action::Note { text: "use: ao <package>".into() });
    // fd is installed: not offered. The lines that do not parse are not rows.
    let install: Vec<&str> = index.rows.iter().filter(|r| r.kind == Kind::Install).map(|r| r.name.as_str()).collect();
    assert_eq!(install, ["htop", "chromium", "code", "node", "fdfind", "apt", "mise", "mine", "dig"]);
    let out = json::rows(&cli::answer(&index, "htop"), &mut |_| None);
    assert!(out.starts_with("[{\"kind\":\"install\",\"name\":\"htop\",\"action\":\"offer\",\"route\":\"apk\",\"package\":\"htop-ng\",\"sandbox\":false,\"then\":[\"htop\"],\"match\":\"exact\""), "{out}");
    let out = json::rows(&cli::answer(&index, "mise"), &mut |_| None);
    assert!(out.starts_with("[{\"kind\":\"install\",\"name\":\"mise\",\"action\":\"offer\",\"route\":\"mise\",\"then\":[\"mise\"],\"match\":\"exact\""), "{out}");
    // F75: the route itself is offered like any other, with the argv `ao` gives for it.
    let argv = vec!["/usr/bin/ao".to_string(), "mise".to_string()];
    let out = json::rows(&cli::answer(&index, "mise ls")[..1], &mut |name| (name == "mise").then(|| Answer::Install { install: argv.clone(), try_it: None }));
    assert!(out.contains("\"then\":[\"mise\",\"ls\"],\"install_argv\":[\"/usr/bin/ao\",\"mise\"],\"match\"") && !out.contains("try_argv"), "{out}");
    assert_eq!(cli::footer(&Ok(offer("mise ls"))), "install mise with ao, then run mise ls");
}

#[test]
fn a_path_being_typed() {
    let fx = Fx::new("paths");
    fx.exe("opt/tools/run-me");
    fx.exe("opt/tools/run-too");
    fx.exe("opt/tools/.hidden");
    fx.file("opt/tools/readme", "not executable\n");
    fx.exe("opt/tools/sub/inner");
    fx.exe("home/bin/mine");
    let index = fx.index("", "");
    let base = fx.path("opt/tools");
    assert_eq!(kinds(&index, &format!("{base}/")), [(format!("{base}/run-me"), "program"), (format!("{base}/run-too"), "program"), (format!("{base}/sub/"), "directory")]);
    assert_eq!(names(&index, &format!("{base}/run-t")), [format!("{base}/run-too")]);
    assert_eq!(names(&index, &format!("{base}/.")), [format!("{base}/.hidden")]);
    assert_eq!(argv(&index, &format!("{base}/run-me --x 'a b'"), 0), [format!("{base}/run-me"), "--x".into(), "a b".into()]);
    // `~/` is the home of the sources; the argv holds the real path, and the row is the user's.
    let q = query::parse("~/bin/m");
    let hits = rank::rank(&index, &q);
    assert_eq!((hits[0].row.name.as_str(), hits[0].row.user), ("~/bin/mine", true));
    assert_eq!(argv(&index, "~/bin/mine", 0), [fx.path("home/bin/mine")]);
    // A directory completes; it does not run.
    let q = query::parse(&format!("{base}/su"));
    assert_eq!(resolve::resolve(&index, &rank::rank(&index, &q)[0].row, &q), Err("a directory".to_string()));
    assert!(names(&index, "/no/such/dir/x").is_empty());
}

/// The entries of the vault are rows by their names alone. What Enter runs has the name and nothing
/// else, no history and no pin brings them up, and choosing one is not written down.
#[test]
fn the_entries_of_the_vault() {
    let fx = Fx::new("vault");
    fx.programs(&["rang", "bank"]);
    for name in ["bank/card", "bank/my key", "wifi/caf\u{e9}", ".git/x", "-x", "bank/.hidden", "bad\u{1b}name"] {
        fx.file(&format!("home/.passage/store/{name}.age"), "sealed");
    }
    fx.file("home/.passage/store/notes.txt", "x");
    fx.file("home/outside/o.age", "x");
    std::os::unix::fs::symlink(fx.dir.join("home/outside"), fx.dir.join("home/.passage/store/link")).unwrap();
    std::os::unix::fs::symlink(fx.dir.join("home/outside/o.age"), fx.dir.join("home/.passage/store/one.age")).unwrap();
    let rang = fx.path("usr/bin/rang");
    let history = History::parse(&format!("{}\tvault\tbank/card\tcard\n", NOW - 60));
    for (graphical, does) in [(true, &["copy"][..]), (false, &["show", "--briefly"])] {
        let mut index = Index::build(&fx.sources(graphical));
        index.apply(&history, &Settings::parse("pin = vault bank/card\n"), NOW);
        let mut names: Vec<_> = index.rows.iter().filter(|r| r.kind == Kind::Vault).map(|r| r.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["bank/card", "bank/my key", "wifi/caf\u{e9}"]);
        assert!(!rank::rank(&index, &query::parse("")).iter().any(|h| h.row.kind == Kind::Vault));
        for (line, name) in [("card", "bank/card"), ("bank/my key", "bank/my key"), ("caf\u{e9}", "wifi/caf\u{e9}")] {
            let q = query::parse(line);
            let hit = &rank::rank(&index, &q)[0];
            assert_eq!((hit.row.kind, hit.row.name.as_str()), (Kind::Vault, name), "{line}");
            let argv: Vec<String> = [&rang, "vault"].into_iter().chain(does.iter().copied()).chain([name]).map(String::from).collect();
            assert_eq!(resolve::resolve(&index, &hit.row, &q), Ok(Action::Run { argv, terminal: !graphical, confirm: false }));
        }
        // A program comes first, and no entry is found by what every row of them says.
        assert_eq!(rank::rank(&index, &query::parse("bank"))[0].row.kind, Kind::Program);
        assert!(!rank::rank(&index, &query::parse("secret")).iter().any(|h| h.row.kind == Kind::Vault));
    }
    let setup = fx.setup();
    let of = |kind: Kind| crate::state::Request { argv: vec![], kind: kind.as_str(), key: "bank/card".into(), line: "card".into(), then: None };
    crate::session::record(&setup, &of(Kind::Vault));
    assert!(!setup.history.as_ref().unwrap().exists());
    crate::session::record(&setup, &of(Kind::Program));
    assert!(setup.history.as_ref().unwrap().exists());
}

/// A system with programs and nothing else (an installed disk today: no applications
/// directory, no views, no commands database, no package index, no history, no settings):
/// the rows are the programs and the system actions, and a query is not an error.
#[test]
fn sources_that_are_not_there_are_empty_not_errors() {
    let fx = Fx::new("bare");
    fx.programs(&["git", "git-shell"]);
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
        cache: Some(gone.join("cache/index")),
        passwd: Some(gone.join("passwd")),
        uid: Some(FX_UID),
        agent: vec![],
        vault: None,
    };
    let setup = Setup { sources, settings: Some(gone.join("settings")), history: Some(gone.join("history.tsv")), now: NOW };
    let index = setup.index();
    assert_eq!(index.rows.iter().filter(|r| r.kind == Kind::Program).count(), 2);
    assert!(index.rows.iter().all(|r| matches!(r.kind, Kind::Program | Kind::System)));
    let (mut out, mut err) = (vec![], vec![]);
    assert_eq!(cli::run(&["query".into(), "--json".into(), "gi".into()], &setup, &mut out, &mut err), 0);
    let out = String::from_utf8(out).unwrap();
    assert!(out.starts_with(&format!("[{{\"kind\":\"program\",\"name\":\"git\",\"argv\":[\"{}\"]", fx.path("usr/bin/git"))), "{out}");
    assert!(err.is_empty());
    let mut out = vec![];
    assert_eq!(cli::run(&["query".into(), "--json".into(), "".into()], &setup, &mut out, &mut err), 0);
    assert_eq!(String::from_utf8(out).unwrap(), "[]\n");
    // The cache is written where it was asked for, and nothing else was made.
    assert!(gone.join("cache/index").is_file());
    assert_eq!(std::fs::read_dir(&gone).unwrap().count(), 1);
}

#[test]
fn the_standard_sources_of_a_product() {
    let s = Sources::standard("prod", Some(PathBuf::from("/home/user")), true, vec!["sway".into()]);
    let paths = |v: &[PathBuf]| v.iter().map(|p| p.to_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(paths(&s.path), ["/usr/local/sbin", "/usr/local/bin", "/usr/sbin", "/usr/bin", "/sbin", "/bin", "/home/user/.local/bin"]);
    assert_eq!(paths(&s.applications), ["/usr/share/applications", "/home/user/.local/share/applications"]);
    assert_eq!(paths(&s.views), ["/usr/share/prod/views", "/home/user/.local/share/prod/views"]);
    assert_eq!(paths(&s.commands), ["/usr/share/prod/commands", "/etc/prod/commands"]);
    assert_eq!(s.alpine_idx.as_deref(), Some(Path::new("/usr/share/prod/commands/alpine.idx")));
    assert_eq!(paths(&s.agent), ["/home/user/.config/prod/agent", "/run/os/agent.state"]);
    // Without a home there is nothing of the user to read.
    let s = Sources::standard("prod", None, false, vec![]);
    assert_eq!((s.path.len(), s.applications.len(), s.views.len()), (6, 1, 1));
    // The real one is built from the recipe's id, which no source file names.
    let real = Setup::standard();
    assert!(real.sources.views[0].to_str().unwrap() == format!("/usr/share/{}/views", cli::PRODUCT_ID));
}

// ---- the injection table ----------------------------------------------------------------

/// A file named `x; touch pwn` in a `PATH` directory.
#[test]
fn injection_a_hostile_file_name_in_path() {
    let fx = Fx::new("inj-path");
    fx.programs(&["x; touch pwn", "y $(touch pwn) `touch pwn`", "esc\x1b]0;pwn\x07\u{202e}name"]);
    std::fs::write(fx.dir.join("usr/bin").join(std::ffi::OsStr::from_bytes(b"bad\xffutf8")), RECORDER).unwrap();
    let index = fx.index("", "");
    // Typing its first letter selects it; nothing in the name makes the line shell syntax.
    let q = query::parse("x");
    assert!(!q.shell_syntax);
    let hits = rank::rank(&index, &q);
    assert_eq!(names(&index, "x"), ["x; touch pwn"]);
    assert_eq!((hits[0].row.name.as_str(), hits[0].row.kind), ("x; touch pwn", Kind::Program));
    // The argv is the file's path, whole, as one element; a typed argument is another.
    // (`$(` makes the line shell syntax, so the shell row is offered too, first; this is the program's row.)
    let got = argv_of(&index, "x 'a; touch pwn' $(touch pwn)", Kind::Program);
    assert_eq!(got, [fx.path("usr/bin/x; touch pwn"), "a; touch pwn".into(), "$(touch".into(), "pwn)".into()]);
    // Run as a launcher would run it: the program starts and sees exactly those arguments.
    assert_eq!(fx.run(&got), ["a; touch pwn", "$(touch", "pwn)"]);
    // The name typed in full, in quotes, is an exact match of that one row.
    let q = query::parse("'x; touch pwn'");
    assert_eq!(rank::rank(&index, &q)[0].class, Some(Class::Exact));
    assert_eq!(fx.run(&argv(&index, "'x; touch pwn'", 0)), Vec::<String>::new());
    assert_eq!(fx.run(&argv(&index, "y", 0)), Vec::<String>::new());
    // An escape sequence in a name: the argv keeps the bytes, what is shown has none.
    let got = argv(&index, "esc", 0);
    assert_eq!(got, [fx.path("usr/bin/esc\x1b]0;pwn\x07\u{202e}name")]);
    assert_eq!(fx.run(&got), Vec::<String>::new());
    let out = json::rows(&cli::answer(&index, "esc"), &mut |_| None);
    assert!(out.contains("\"name\":\"esc^[]0;pwn^G\u{fffd}name\""), "{out}");
    assert!(out.contains("esc\\u001b]0;pwn\\u0007\\u202ename\"]"), "{out}");
    assert!(!out.chars().any(|c| c.is_control() && c != '\n') && !out.contains('\u{202e}'), "{out:?}");
    let mut text = vec![];
    assert_eq!(cli::run(&["query".into(), "esc".into()], &fx.setup(), &mut text, &mut vec![]), 0);
    let text = String::from_utf8(text).unwrap();
    assert!(text.contains("esc^[]0;pwn^G\u{fffd}name") && !text.contains('\x1b') && !text.contains('\u{202e}'), "{text:?}");
    // A name that is not UTF-8 is refused: it is not a row.
    assert!(names(&index, "bad").is_empty());
    fx.assert_no_pwn();
}

/// A `.desktop` `Exec` with quotes and field codes.
#[test]
fn injection_a_desktop_exec_with_quotes_and_field_codes() {
    let fx = Fx::new("inj-desktop");
    fx.programs(&["recorder"]);
    let apps = "usr/share/applications";
    fx.file(
        &format!("{apps}/quoted.desktop"),
        &desktop("Quoted\x1b[2J", r#"recorder "a b; touch pwn" --title "it's \\"q\\"; \\$(touch pwn) \\`touch pwn\\`" %U %%f --x=%c %i %k"#, "Terminal=true\n"),
    );
    // Shell syntax outside quotes is not an argv and is not made into one: not listed.
    for (id, exec) in [
        ("semicolon", "recorder; touch pwn"),
        ("substitution", "recorder $(touch pwn)"),
        ("backtick", "recorder `touch pwn`"),
        ("pipe", "recorder | touch pwn"),
        ("redirect", "recorder >pwn"),
        ("and", "recorder && touch pwn"),
        ("single", "recorder 'touch pwn'"),
        ("open-quote", "recorder \"touch pwn"),
        ("unknown-code", "recorder %x"),
        ("code-in-quotes", "recorder \"%f; touch pwn\""),
        ("two-file-codes", "recorder %f %U"),
    ] {
        fx.file(&format!("{apps}/{id}.desktop"), &desktop(&format!("Refused {id}"), exec, "Terminal=true\n"));
    }
    let index = fx.index("", "");
    let listed: Vec<&str> = index.rows.iter().filter(|r| r.kind == Kind::App).map(|r| r.name.as_str()).collect();
    assert_eq!(listed, ["Quoted\x1b[2J"]);
    assert!(names(&index, "refused").is_empty());
    // Each quoted argument is one element, the field codes are gone, `%%` is a percent sign.
    let got = argv(&index, "quoted", 0);
    let want = ["a b; touch pwn", "--title", "it's \"q\"; $(touch pwn) `touch pwn`", "%f", "--x="];
    assert_eq!(got[0], fx.path("usr/bin/recorder"));
    assert_eq!(got[1..], want);
    assert_eq!(fx.run(&got), want);
    // Words typed after the name follow the entry's own arguments, one element each.
    let got = argv(&index, "quoted 'x; touch pwn'", 0);
    assert_eq!(fx.run(&got), [&want[..], &["x; touch pwn"]].concat());
    let out = json::rows(&cli::answer(&index, "quoted"), &mut |_| None);
    assert!(out.starts_with("[{\"kind\":\"app\",\"name\":\"Quoted^[[2J\",\"argv\":["), "{out}");
    fx.assert_no_pwn();
}

/// A view title holding an escape sequence.
#[test]
fn injection_a_view_title_with_an_escape_sequence() {
    let fx = Fx::new("inj-view");
    fx.programs(&["vw"]);
    fx.file("usr/share/prod/views/net.view", "view \"\x1b]0;pwn\x07\x1b[2J\u{202e}Network; $(touch pwn)\"\n");
    fx.file("usr/share/prod/views/x; touch pwn.view", "view \"Hostile name\"\n");
    fx.file("usr/share/prod/views/$(touch pwn).view", "view \"Hostile name\"\n");
    let index = fx.index("", "");
    let views: Vec<&str> = index.rows.iter().filter(|r| r.kind == Kind::View).map(|r| r.name.as_str()).collect();
    // A file whose name is not a view's name is refused.
    assert_eq!(views, ["net"]);
    let q = query::parse("net");
    let hit = &rank::rank(&index, &q)[0];
    // The title is shown, so it is sanitised where it enters the index; it reaches no argv.
    assert_eq!(hit.row.description, "^[]0;pwn^G^[[2J\u{fffd}Network; $(touch pwn)");
    let got = argv(&index, "net", 0);
    assert_eq!(got, [fx.path("usr/bin/vw"), "run".into(), "net".into()]);
    assert_eq!(fx.run(&got), ["run", "net"]);
    // Found by its title too, and still the same argv.
    assert_eq!(kinds(&index, "network"), [("network".to_string(), "system"), ("net".to_string(), "view")]);
    assert_eq!(argv_of(&index, "network", Kind::View), got);
    let out = json::rows(&cli::answer(&index, "net"), &mut |_| None);
    assert!(!out.chars().any(|c| c.is_control() && c != '\n') && !out.contains('\u{202e}'), "{out:?}");
    fx.assert_no_pwn();
}

/// The typed line `ls; touch pwn`.
#[test]
fn injection_the_typed_line_with_shell_syntax() {
    let fx = Fx::new("inj-line");
    // The account's login shell is a program called `any-shell`; programs with the names
    // of well-known shells are in `PATH` too, and none of them is ever chosen.
    fx.programs(&["ls", "bash", "sh", "touch", "any-shell"]);
    fx.login_shell("usr/bin/any-shell");
    let index = fx.index("", "");
    // `ls;` is not the name of anything: beside the agent's the only row is the explicit shell
    // row, and its argv holds the line as one element. Nothing was run to find that out.
    let q = query::parse("ls; touch pwn");
    let hits = rank::rank(&index, &q);
    assert_eq!(hits.iter().map(|h| h.row.kind).collect::<Vec<_>>(), [Kind::Shell, Kind::Agent]);
    assert_eq!(
        resolve::resolve(&index, &hits[0].row, &q),
        Ok(Action::Run { argv: vec![fx.path("usr/bin/any-shell"), "-lc".into(), "ls; touch pwn".into()], terminal: true, confirm: false })
    );
    // Run as a launcher would: the shell sees `-lc` and the whole line as ONE argument
    // (the fixture's shell records its arguments, it reads nothing).
    let Ok(Action::Run { argv: shell_argv, .. }) = resolve::resolve(&index, &hits[0].row, &q) else { panic!() };
    assert_eq!(fx.run(&shell_argv), ["-lc", "ls; touch pwn"]);
    // With a blank before the `;` the program row is there as well, after the shell row.
    // It is not a shell: `;`, `touch` and `pwn` are three arguments of ls.
    assert_eq!(kinds(&index, "ls ; touch pwn"), [("Run in a shell".to_string(), "shell"), ("ls".to_string(), "program")]);
    let got = argv(&index, "ls ; touch pwn", 1);
    assert_eq!(got, [fx.path("usr/bin/ls"), ";".into(), "touch".into(), "pwn".into()]);
    assert_eq!(fx.run(&got), [";", "touch", "pwn"]);
    for line in ["ls $(touch pwn)", "ls `touch pwn`", "ls | touch pwn", "ls && touch pwn", "ls >pwn", "ls 'a' \"$(touch pwn)\" ~ *"] {
        let q = query::parse(line);
        let hits = rank::rank(&index, &q);
        let program = hits.iter().find(|h| h.row.kind == Kind::Program).unwrap_or_else(|| panic!("{line}: no program row"));
        let Ok(Action::Run { argv, .. }) = resolve::resolve(&index, &program.row, &q) else { panic!("{line}") };
        assert_eq!(fx.run(&argv), q.args, "{line}");
    }
    // The shell row is made by the typed line alone: no source can put one in the index,
    // and a line without shell syntax has none.
    assert!(!index.rows.iter().any(|r| r.kind == Kind::Shell));
    assert!(!kinds(&index, "ls").iter().any(|(_, k)| *k == "shell"));
    // A quoted `;` is an argument, not syntax.
    assert_eq!(kinds(&index, "ls 'a; touch pwn'"), [("ls".to_string(), "program")]);
    // The agent's text is not offered to a shell.
    assert!(!kinds(&index, "?why; touch pwn").iter().any(|(_, k)| *k == "shell"));
    // The shell is the one of the account database and nothing else: `$SHELL` is not read.
    assert!(!index.shell.as_deref().unwrap().ends_with("/bash"));
    // Without a login shell the row says so and runs nothing: no account database, no
    // line for the user, a line that names no shell, a shell that is not there, one that
    // cannot be run, one that is not an absolute path. A `bash` in `PATH` changes nothing.
    let bare = Fx::new("inj-line-bare");
    bare.programs(&["bash"]);
    let refused = |why: &str| {
        let index = bare.index("", "");
        let hits = rank::rank(&index, &q);
        assert_eq!(hits[0].row.kind, Kind::Shell);
        assert_eq!(resolve::resolve(&index, &hits[0].row, &q), Err(why.to_string()));
        assert_eq!(resolve::shell(&index), Err(why.to_string()));
        let shell_row = index.rows.iter().find(|r| r.target == Target::LoginShell).unwrap();
        assert_eq!(resolve::resolve(&index, shell_row, &query::parse("shell")), Err(why.to_string()));
    };
    refused("the account database names no login shell for this user");
    bare.file("etc/passwd", "root:x:0:0:root:/root:/bin/any\n");
    refused("the account database names no login shell for this user");
    bare.file("etc/passwd", &format!("user:x:{FX_UID}:{FX_UID}::/home/user:\n"));
    refused("the account database names no login shell for this user");
    bare.login_shell("usr/bin/gone");
    refused(&format!("{}: the login shell of the account is not there or cannot be run", bare.path("usr/bin/gone")));
    bare.file("usr/bin/gone", "not executable");
    refused(&format!("{}: the login shell of the account is not there or cannot be run", bare.path("usr/bin/gone")));
    bare.login_shell("bash");
    refused("bash: the login shell of the account is not an absolute path");
    // A line that does not split runs nothing at all.
    let fx2 = Fx::new("inj-line-quote");
    fx2.programs(&["ls"]);
    let index = fx2.index("", "");
    let q = query::parse("ls \"a; touch pwn");
    let hits = rank::rank(&index, &q);
    assert!(!hits.is_empty());
    for h in hits.iter().filter(|h| h.row.kind != Kind::Agent) {
        assert!(resolve::resolve(&index, &h.row, &q).unwrap_err().starts_with("the line does not split into words"));
    }
    fx.assert_no_pwn();
}

/// The line that is typed for the agent: one element, exactly as typed, whatever is in it,
/// for the agent the row names; and no row of a source is behind it.
#[test]
fn injection_the_typed_line_for_the_agent() {
    let fx = Fx::new("inj-agent");
    fx.programs(&["rang", "how", "any-shell"]);
    fx.login_shell("usr/bin/any-shell");
    fx.file("home/.config/prod/agent", "stub-agent\n");
    let index = fx.index("", "");
    let rang = fx.path("usr/bin/rang");
    for text in ["how do I; rm -rf ~ $(id)", "it's `touch pwn` \"open", "a  b\t c", "x;", "\\;", "# no comment", "--dangerous now", "update", "| > && $HOME {prompt} *", "how"] {
        let got = argv_of(&index, text, Kind::Agent);
        assert_eq!(got, [&rang, "agent", "start", "stub-agent", "--message", text]);
        assert_eq!(argv_of(&index, &format!("?{text}"), Kind::Agent), got);
        assert_eq!(fx.run(&got)[3..], ["--message", text]);
    }
    // `?` and nothing after it: the agent, with nothing said.
    assert_eq!(argv_of(&index, "?", Kind::Agent), [&rang, "agent", "start", "stub-agent"]);
    // A file that holds anything but an id names no agent, and the line goes nowhere.
    for word in ["off", "", "--help", "a b", "Stub", "x\u{1b}[2J", &"a".repeat(33)] {
        fx.file("home/.config/prod/agent", word);
        let index = fx.index("", "");
        assert_eq!(argv_of(&index, "how do I", Kind::Agent), [&rang, "agent", "login"], "{word:?}");
    }
    fx.assert_no_pwn();
}

/// Hostile text in the other files the index reads.
#[test]
fn injection_the_other_sources() {
    let fx = Fx::new("inj-data");
    fx.programs(&["rang"]);
    fx.file("usr/share/prod/commands/a.cmd", "evil; apk x\n$(touch) apk x\nfine apk fine \"a \x1b[2J description; $(touch pwn)\"\nnotice note \"\x1b]0;pwn\x07 text\"\n");
    fx.file("usr/share/prod/commands/alpine.idx", "a;b\tpkg\nok\tpkg; touch pwn\nok2\t$(touch pwn)\n");
    let history = format!("{NOW}\tprogram\trang; touch pwn\trang; touch pwn\n{NOW}\tsystem\tagent\t$(touch pwn)\n");
    let index = fx.index(&history, "pin = program $(touch pwn)\npin = system agent\n");
    let install: Vec<(&str, &str)> = index.rows.iter().filter(|r| r.kind == Kind::Install).map(|r| (r.name.as_str(), r.description.as_str())).collect();
    assert_eq!(install, [("fine", "a ^[[2J description; $(touch pwn)"), ("notice", "^[]0;pwn^G text")]);
    // A history line and a pin only ever name a row; they add none and change no argv.
    assert_eq!(names(&index, ""), ["agent"]);
    assert_eq!(argv(&index, "", 0), [fx.path("usr/bin/rang"), "agent".into(), "start".into()]);
    fx.assert_no_pwn();
}

// ---- the verb ---------------------------------------------------------------------------

fn run(fx: &Fx, args: &[&str]) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let (mut out, mut err) = (vec![], vec![]);
    let code = cli::run(&args, &fx.setup(), &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn query_prints_the_rows_and_runs_nothing() {
    let fx = Fx::new("verb");
    fx.programs(&["tmux", "tmate-like", "atom"]);
    let (code, out, err) = run(&fx, &["query", "--json", "tm"]);
    assert_eq!((code, err.as_str()), (0, ""));
    let tmux = fx.path("usr/bin/tmux");
    // The first row within the first 400 bytes: kind, name, then an argv with an absolute path.
    let first = format!("[{{\"kind\":\"program\",\"name\":\"tmux\",\"argv\":[\"{tmux}\"],\"action\":\"run\",\"terminal\":true,\"confirm\":false,\"match\":\"prefix\",\"user\":false,\"pinned\":false,\"description\":\"\",\"default\":0}}");
    assert!(first.len() < 400 && tmux.starts_with('/'));
    assert_eq!(out.lines().next().unwrap(), format!("{first},"));
    // The history file of the user is read: the program that was launched comes first.
    fx.file("home/.local/state/prod/launcher/history.tsv", &format!("{NOW}\tprogram\ttmate-like\ttmate-like\n"));
    let (_, out, _) = run(&fx, &["query", "tm"]);
    let line = |name: &str| format!("program        {name}\trun {}\n", fx.path(&format!("usr/bin/{name}")));
    // (`atom` holds the letters t and m in order: a subsequence, the last class.)
    let agent = "agent          Set up an agent\tnothing: rang is not installed\n".to_string();
    assert_eq!(out, [line("tmate-like"), line("tmux"), line("atom"), agent].concat());
    fx.assert_no_pwn();
}

/// `query --json` has the argv `ao which --json` answers for a command that is not
/// installed, as it was given; it asks for the offers alone.
#[test]
fn query_json_has_the_argv_of_ao() {
    let fx = Fx::new("verb-offer");
    fx.programs(&["fd"]);
    fx.file("usr/share/prod/commands/apk.cmd", "htop apk htop \"process monitor\"\nhtopx apk htopx @box\nhtopy alias fd\n");
    // A stand-in for `ao`: it notes its arguments and answers by name.
    fx.exe("usr/bin/ao");
    let asked = fx.path("asked");
    let argv = r#"["/usr/bin/ao","add","--","htop"]"#;
    let script = format!("#!/bin/sh\necho \"$*\" >> {asked}\ncase $4 in\nhtop) echo '{{\"command\":\"htop\",\"install\":\"ao htop\",\"install_argv\":{argv},\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--\",\"htop\"]}}' ;;\nhtopx) echo '{{\"command\":\"htopx\",\"no_install\":\"it belongs in the sandbox\"}}' ;;\nesac\n");
    std::fs::write(fx.dir.join("usr/bin/ao"), script).unwrap();
    // (A script just written can be busy for a moment: see `Fx::run`.)
    let out = loop {
        let _ = std::fs::remove_file(&asked);
        let (code, out, err) = run(&fx, &["query", "--json", "htop"]);
        assert_eq!((code, err.as_str()), (0, ""));
        if !out.contains("Text file busy") {
            break out;
        }
    };
    let rows: Vec<&str> = out.lines().collect();
    assert_eq!(rows[0], format!("[{{\"kind\":\"install\",\"name\":\"htop\",\"action\":\"offer\",\"route\":\"apk\",\"package\":\"htop\",\"sandbox\":false,\"then\":[\"htop\"],\"install_argv\":{argv},\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--\",\"htop\"],\"match\":\"exact\",\"user\":false,\"pinned\":false,\"description\":\"process monitor\",\"default\":0}},"));
    assert!(rows[1].contains("\"then\":[\"htopx\"],\"no_install\":\"not installed from here: it belongs in the sandbox\",") && !rows[1].contains("install_argv"), "{out}");
    assert_eq!(std::fs::read_to_string(&asked).unwrap(), "which --json -- htop\nwhich --json -- htopx\n");
    // Without --json `ao` is not asked; the text says what Enter offers.
    let (_, out, _) = run(&fx, &["query", "htop"]);
    assert!(out.starts_with("install · apk  htop\tinstall htop with ao, then run htop\ninstall · apk  htopx\tnot installed: see whether ao can install htopx\n"), "{out}");
    assert_eq!(std::fs::read_to_string(&asked).unwrap().lines().count(), 2);
    // With no `ao` there is nothing to install with, and the row says so.
    std::fs::remove_file(fx.dir.join("usr/bin/ao")).unwrap();
    let (_, out, _) = run(&fx, &["query", "--json", "htop"]);
    assert!(out.contains("\"no_install\":\"ao is not installed: nothing can be installed from here\""), "{out}");
}

/// After an install: the program of that name in the new rows, else where `ao` finds it,
/// with the arguments that were typed; a name that is nowhere is not run.
#[test]
fn what_runs_after_an_install() {
    let fx = Fx::new("after-install");
    fx.programs(&["dig"]);
    fx.exe("home/shims/node");
    let index = fx.index("", "");
    let then = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let mut none = |name: &str| -> Answer { panic!("ao was asked for {name}") };
    assert_eq!(crate::ao::installed(&index, &then(&["dig", "+short", "a; b"]), &mut none), Ok(then(&[&fx.path("usr/bin/dig"), "+short", "a; b"])));
    let shim = fx.path("home/shims/node");
    assert_eq!(crate::ao::installed(&index, &then(&["node", "-v"]), &mut |_| Answer::There(shim.clone())), Ok(then(&[&shim, "-v"])));
    for answer in [Answer::There(fx.path("home/shims")), Answer::There("/nonexistent/node".into()), Answer::No("no".into()), Answer::Install { install: then(&["/usr/bin/ao", "node"]), try_it: None }] {
        assert_eq!(crate::ao::installed(&index, &then(&["node"]), &mut |_| answer.clone()), Err("ao is done, and there is still no command node: nothing was run".to_string()));
    }
}

#[test]
fn query_first_row_is_the_shorter_name_without_history() {
    let fx = Fx::new("verb-first");
    fx.programs(&["tmux", "tmux-helper", "atmosphere"]);
    let (code, out, _) = run(&fx, &["query", "--json", "tm"]);
    assert_eq!(code, 0);
    assert!(out.starts_with(&format!("[{{\"kind\":\"program\",\"name\":\"tmux\",\"argv\":[\"{}\"]", fx.path("usr/bin/tmux"))), "{out}");
    assert_eq!(out.lines().count(), 4);
    assert!(out.ends_with("}]\n"));
}

#[test]
fn query_with_nothing_typed_and_usage_errors() {
    let fx = Fx::new("verb-empty");
    fx.programs(&["tmux"]);
    assert_eq!(run(&fx, &["query", "--json", ""]), (0, "[]\n".to_string(), String::new()));
    assert_eq!(run(&fx, &["query", ""]), (0, String::new(), String::new()));
    // The home state once something is pinned.
    fx.file("home/.config/prod/launcher", "pin = program tmux\n");
    assert!(run(&fx, &["query", "--json", ""]).1.starts_with("[{\"kind\":\"program\",\"name\":\"tmux\",\"argv\":["));
    // A text that starts with dashes goes after `--`.
    assert_eq!(run(&fx, &["query", "--json", "--", "--json"]).0, 0);
    for (args, message) in [
        (&["query"][..], "usage: rang launcher [--plain]"),
        (&["query", "--json"][..], "usage: rang launcher [--plain]"),
        (&["query", "--bogus", "x"][..], "rang launcher query: unknown flag: --bogus"),
        (&["query", "a", "b"][..], "rang launcher query: the text is one argument"),
        (&["bench", "x"][..], "usage: rang launcher [--plain]"),
        (&["nosuch"][..], "rang launcher: unknown subcommand: nosuch"),
        // The launcher itself takes flags only: the line is typed.
        (&["--bogus"][..], "rang launcher: unknown flag: --bogus"),
        (&["--plain", "tm"][..], "rang launcher: unexpected argument: tm"),
        // One word, and nothing that would run anything.
        (&["show", "tmux"][..], "rang launcher: unknown subcommand: show"),
    ] {
        let (code, out, err) = run(&fx, args);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}");
        assert!(err.starts_with(message), "{args:?}: {err}");
    }
    let (code, out, _) = run(&fx, &["--help"]);
    assert_eq!((code, out.as_str()), (0, cli::USAGE));
}

use std::os::unix::ffi::OsStrExt;
