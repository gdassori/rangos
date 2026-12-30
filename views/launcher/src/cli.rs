//! The verbs of `rang launcher` that the core answers: `query` and `bench`.
use crate::history::{History, Settings};
use crate::index::{Index, Sources};
use crate::rank::Hit;
use crate::resolve::Action;
use crate::{ao, bench, json, query, rank, resident, resolve, window};
use std::io::Write;
use std::path::PathBuf;
use view_core::commands::Target as Cmd;
use view_core::{runtime, sanitize};

pub const USAGE: &str = "usage: rang launcher [--plain] [--dry-run] [--print-timings] [--home]\n                     [--popup] [--notice <file>]\n       rang launcher show | hide | toggle\n       rang launcher query [--json] [--] <text>\n       rang launcher query --json --state\n       rang launcher bench [--json]\n";

/// The product id of the recipe, handed over by `build.rs`: the name of the product's
/// directories. Never a constant in a source file.
pub const PRODUCT_ID: &str = env!("LAUNCHER_PRODUCT_ID");

/// Where one user's launcher reads from, and the time.
#[derive(Debug, Clone, Default)]
pub struct Setup {
    pub sources: Sources,
    /// `~/.config/PRODUCT_ID/launcher`.
    pub settings: Option<PathBuf>,
    /// `~/.local/state/PRODUCT_ID/launcher/history.tsv`.
    pub history: Option<PathBuf>,
    /// Seconds since the epoch.
    pub now: i64,
}

impl Setup {
    /// The running system, as the environment of this process describes its user: `HOME`,
    /// `WAYLAND_DISPLAY` (a graphical session), `XDG_CURRENT_DESKTOP` and `XDG_CACHE_HOME`.
    /// `PATH` is not read.
    pub fn standard() -> Setup {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let home = var("HOME").map(PathBuf::from).filter(|h| h.is_absolute());
        let desktops = var("XDG_CURRENT_DESKTOP").map(|v| v.split(':').map(str::to_string).collect()).unwrap_or_default();
        let now = now();
        let xdg_cache = var("XDG_CACHE_HOME").map(PathBuf::from);
        let cache = crate::cache::default_path(PRODUCT_ID, home.as_deref(), xdg_cache.as_deref());
        Setup {
            settings: home.as_ref().map(|h| h.join(".config").join(PRODUCT_ID).join("launcher")),
            history: home.as_ref().map(|h| h.join(".local/state").join(PRODUCT_ID).join("launcher/history.tsv")),
            sources: Sources { cache, ..Sources::standard(PRODUCT_ID, home, var("WAYLAND_DISPLAY").is_some(), desktops) },
            now,
        }
    }

    /// The index of this user: the sources, then the history and the pins.
    pub fn index(&self) -> Index {
        self.load().index
    }

    /// What a skin works from: the index, the lines `Up` recalls, and whether launches
    /// are recorded.
    pub fn load(&self) -> Loaded {
        let read = |p: &Option<PathBuf>| p.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let (history, settings) = (History::parse(&read(&self.history)), Settings::parse(&read(&self.settings)));
        let mut index = Index::build(&self.sources);
        index.apply(&history, &settings, self.now);
        // A line of the history file is recalled only if it could have been typed.
        let typable = |l: &&str| sanitize::line(l) == **l;
        let lines = history.lines().into_iter().filter(typable).map(str::to_string).collect();
        Loaded { index, lines, record: settings.history }
    }

    /// The same places, read at the time it is now.
    pub fn at_now(&self) -> Setup {
        Setup { now: now(), ..self.clone() }
    }
}

/// Seconds since the epoch.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// What `Setup::load` read.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    pub index: Index,
    /// The typed lines of the history, latest first, each one once.
    pub lines: Vec<String>,
    /// Launches are written to the history (`history = off` in the settings stops it).
    pub record: bool,
}

/// The rows of a typed line and the action of each, in order.
pub fn answer(index: &Index, text: &str) -> Vec<(Hit, Result<Action, String>)> {
    let q = query::parse(text);
    rank::rank(index, &q)
        .into_iter()
        .map(|hit| {
            let action = resolve::resolve(index, &hit.row, &q);
            (hit, action)
        })
        .collect()
}

/// What Enter would do, as the footer of a skin says it.
pub fn footer(action: &Result<Action, String>) -> String {
    let argv = |a: &[String]| sanitize::line(&runtime::display(a));
    match action {
        Ok(Action::Run { argv: a, confirm, .. }) => format!("run {}{}", argv(a), if *confirm { "  (asks first)" } else { "" }),
        Ok(Action::NotBuilt { argv: a, .. }) => format!("not available yet: run {}", argv(a)),
        Ok(Action::Offer { name, target, then }) => {
            // What the entry names, where `ao` has a route for it. For the others (the
            // sandbox, an external package) `ao` knows whether it has one: it is asked on Enter.
            let what = match target {
                Cmd::Apk { package, sandbox: false } => package,
                Cmd::Mise { tool, .. } => tool,
                Cmd::MiseItself => "mise",
                _ => return format!("not installed: see whether ao can install {}", sanitize::line(name)),
            };
            format!("install {} with ao, then run {}", sanitize::line(what), argv(then))
        }
        Ok(Action::Alias { command }) => format!("the same as {}", sanitize::line(command)),
        Ok(Action::Note { text }) => sanitize::line(text),
        Err(why) => format!("nothing: {}", sanitize::line(why)),
    }
}

fn query(args: &[String], setup: &Setup, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Some(valid) = crate::look_state::requested(args) {
        if valid { return crate::look_state::read(std::path::Path::new("/usr/bin/rang"), out, err); }
        let _ = writeln!(err, "rang launcher query: --state requires --json and no text");
        return 2;
    }
    let (mut as_json, mut text, mut flags) = (false, None, true);
    for a in args {
        match a.as_str() {
            "--json" if flags => as_json = true,
            "--" if flags => flags = false,
            a if flags && a.starts_with("--") => {
                let _ = writeln!(err, "rang launcher query: unknown flag: {a}");
                return 2;
            }
            a if text.is_none() => text = Some(a),
            _ => {
                let _ = writeln!(err, "rang launcher query: the text is one argument: put it in quotes");
                return 2;
            }
        }
    }
    let Some(text) = text else {
        let _ = write!(err, "{USAGE}");
        return 2;
    };
    let index = setup.index();
    let rows = answer(&index, text);
    if as_json {
        let _ = write!(out, "{}", json::rows(&rows, &mut |name| Some(ao::ask(&index, name))));
    } else {
        for (hit, action) in &rows {
            let kind = match &hit.row.target {
                crate::index::Target::Install(t) => format!("install · {}", t.route()),
                _ => hit.row.kind.as_str().to_string(),
            };
            let tag = if hit.row.user { " [user]" } else { "" };
            let _ = writeln!(out, "{kind:<14} {}{tag}\t{}", sanitize::line(&hit.row.name), footer(action));
        }
    }
    0
}

/// Surface-only paths in a core/text build: fail clearly instead of compiling the skin in.
#[cfg(not(feature = "surface"))]
fn no_surface(err: &mut dyn Write) -> u8 {
    let _ = writeln!(err, "rang launcher: this os-launcher was built without the surface skin (desktop variant)");
    1
}

fn bench(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if args == ["--show"] {
        #[cfg(feature = "surface")]
        {
            return crate::surface::bench_show(out, err);
        }
        #[cfg(not(feature = "surface"))]
        {
            return no_surface(err);
        }
    }
    let as_json = match args {
        [] => false,
        [a] if a == "--json" => true,
        _ => {
            let _ = write!(err, "{USAGE}");
            return 2;
        }
    };
    match bench::run() {
        Ok(report) => {
            let _ = write!(out, "{}", if as_json { report.json() } else { report.text() });
            if report.within_budget() {
                0
            } else {
                let _ = writeln!(err, "rang launcher bench: over budget");
                1
            }
        }
        Err(e) => {
            let _ = writeln!(err, "rang launcher bench: {e}");
            1
        }
    }
}

/// One invocation; `args` is the argv after the program name. Exit status: 0 done, 1 the
/// verb's own failure (`bench` over budget), 2 usage error; of the launcher itself (no
/// verb), see `session`.
pub fn run(args: &[String], setup: &Setup, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match args.first().map(String::as_str) {
        Some("query") => query(&args[1..], setup, out, err),
        Some("bench") => bench(&args[1..], out, err),
        // What a window opened from the popup or on the desktop runs, and what the desktop
        // starts; not verbs for a person.
        Some("run") => window::run(&args[1..], setup, err),
        Some("--resident") => {
            // The surface skin is selected by the desktop session once its budgets are measured;
            // until then the foot-hosted skin stays the default (D08.10, "Fallback").
            if std::env::var_os("RANG_SURFACE").is_some() {
                #[cfg(feature = "surface")]
                {
                    crate::surface::resident_run(args[1..].iter().any(|a| a == "--show"), err)
                }
                #[cfg(not(feature = "surface"))]
                {
                    no_surface(err)
                }
            } else {
                resident::run(args[1..].iter().any(|a| a == "--show"), err)
            }
        }
        // T08.19 layer-surface spike: kept apart from the resident skin until it meets D08.10.
        Some("--surface-spike") => {
            #[cfg(feature = "surface")]
            {
                crate::surface::spike(err)
            }
            #[cfg(not(feature = "surface"))]
            {
                no_surface(err)
            }
        }
        Some("--help") => {
            let _ = write!(out, "{USAGE}");
            0
        }
        Some(word) if args.len() == 1 && resident::WORDS.contains(&word) => resident::say(word, err),
        // No verb: the launcher itself, in this terminal.
        None => crate::session::run(&[], setup, err),
        Some(flag) if flag.starts_with("--") => crate::session::run(args, setup, err),
        Some(other) => {
            let _ = writeln!(err, "rang launcher: unknown subcommand: {other}");
            let _ = write!(err, "{USAGE}");
            2
        }
    }
}
