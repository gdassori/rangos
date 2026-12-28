//! `vw run`: resolve the view, check it, then either print one snapshot (`--once`) or
//! open the TUI. Exit codes (D07.2): 0 normal quit or the `--until` path appeared,
//! 1 the file failed `check`, 2 bad usage or file not found, 3 terminal error,
//! 4 view archived or unknown name, 5 a source failed (`--once`), 130 `Ctrl-c`.
use crate::tui;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event;
use ratatui::Terminal;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use view_core::model::{Model, Quit};

pub const USAGE: &str = "usage: vw run [--once] [--until <path>] <file.view | name>";

pub struct Opts {
    pub once: bool,
    pub until: Option<PathBuf>,
    pub target: String,
}

pub fn parse_args(args: &[String]) -> Option<Opts> {
    let (mut once, mut until, mut target) = (false, None, None);
    let mut it = args.iter();
    let mut flags = true;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--" if flags => flags = false,
            "--once" if flags => once = true,
            "--until" if flags => until = Some(PathBuf::from(it.next()?)),
            s if flags && s.starts_with('-') && s.len() > 1 => return None,
            s if target.is_none() => target = Some(s.to_string()),
            _ => return None,
        }
    }
    // A snapshot has nothing to wait for.
    if once && until.is_some() {
        return None;
    }
    Some(Opts { once, until, target: target? })
}

/// A file path, or the name of a saved or shipped view. `Err` is the exit code, with
/// the reason already printed.
fn resolve(target: &str) -> Result<PathBuf, u8> {
    let is_name = !target.is_empty() && target.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'));
    if !is_name || Path::new(target).is_file() {
        let p = PathBuf::from(target);
        if p.is_file() {
            return Ok(p);
        }
        eprintln!("vw run: {target}: no such file");
        return Err(2);
    }
    let mut archived = false;
    // The product id is the recipe's, as for `vw catalog`: the installed system's own
    // os-release does not carry it (F63).
    if let Some(id) = crate::catalog::product_id(Path::new("/")) {
        let saved =
            std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share").join(&id).join("views"));
        let shipped = Path::new("/usr/share").join(&id).join("views");
        for dir in saved.iter().chain([&shipped]) {
            let p = dir.join(format!("{target}.view"));
            if p.is_file() {
                return Ok(p);
            }
        }
        archived = saved.is_some_and(|d| d.join("archive").join(format!("{target}.view")).is_file());
    }
    if archived {
        eprintln!("vw run: view '{target}' is archived");
    } else {
        eprintln!("vw run: no view named '{target}'");
    }
    Err(4)
}

/// The terminal of a view: full screen (`tui_kit`), with the mouse.
fn restore_terminal() {
    tui_kit::leave(true);
}

fn init_terminal() -> io::Result<()> {
    tui_kit::enter(true)
}

pub fn run(o: &Opts) -> u8 {
    let path = match resolve(&o.target) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("vw run: {}: {e}", path.display());
            return 2;
        }
    };
    // Parse or check errors: the `vw check` lines, exit 1, no TUI.
    let (view, diags) = view_core::load(&src);
    if diags.iter().any(|d| !d.warn) {
        for d in diags.iter().filter(|d| !d.warn) {
            // A message can quote the file: it is as untrusted as command output.
            let line = format!("{}:{}:{}: error: {}", path.display(), d.line, d.col, d.msg);
            println!("{}", view_core::sanitize::line(&line));
        }
        return 1;
    }
    let mut model = Model::new(view);
    model.confirm_all = view_core::imported(&src);
    // The hash is of what was read, not of what the file is later. It stands first: a request
    // has room for 300 characters.
    let file = std::fs::canonicalize(&path).unwrap_or(path);
    let origin = format!("view sha256={} {}", crate::sha256::hex(src.as_bytes()), file.display());
    model.origin = origin.chars().take(300).collect();
    if o.once {
        let (snapshot, ok) = model.run_once();
        print!("{snapshot}");
        return if ok { 0 } else { 5 };
    }
    let term = std::env::var("TERM").unwrap_or_default();
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("vw run: not a terminal (use --once for a snapshot)");
        return 3;
    }
    if term.is_empty() || term == "dumb" {
        eprintln!("vw run: the terminal type is unknown (TERM is not set or is 'dumb')");
        return 3;
    }
    tui_loop(&mut model, o.until.as_deref())
}

fn tui_loop(model: &mut Model, until: Option<&Path>) -> u8 {
    // A panic restores the terminal before its message is printed.
    tui_kit::leave_on_panic(true);
    // SIGTERM, SIGHUP and a SIGINT sent from outside end the view cleanly; SIGTSTP stops
    // it and SIGCONT redraws. Raw mode turns the keys for these off: no key suspends.
    let got = Arc::new(AtomicUsize::new(0));
    let cont = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGHUP, signal_hook::consts::SIGINT] {
        let _ = signal_hook::flag::register_usize(sig, got.clone(), sig as usize);
    }
    let _ = signal_hook::flag::register(signal_hook::consts::SIGCONT, cont.clone());
    let stop = Arc::new(AtomicBool::new(false));
    let _ = signal_hook::flag::register(signal_hook::consts::SIGTSTP, stop.clone());

    if let Err(e) = init_terminal() {
        restore_terminal();
        eprintln!("vw run: cannot set up the terminal: {e}");
        return 3;
    }
    let mut terminal = match Terminal::new(CrosstermBackend::new(io::stdout())) {
        Ok(t) => t,
        Err(e) => {
            restore_terminal();
            eprintln!("vw run: cannot set up the terminal: {e}");
            return 3;
        }
    };
    let mut ui = tui::Ui::new(tui_kit::look::Theme::of_terminal());
    model.start(Instant::now());
    let code = loop {
        let now = Instant::now();
        model.tick(now);
        let drawn = match terminal.draw(|f| tui::draw(f, model, &mut ui, now)) {
            Ok(frame) => frame.area.as_size(),
            Err(_) => break 3,
        };
        match model.quit {
            Some(Quit::Normal) => break 0,
            Some(Quit::Interrupted) => break 130,
            None => {}
        }
        // `--until`: the path appeared (X9), e.g. an installer step is done.
        if until.is_some_and(|p| p.exists()) {
            break 0;
        }
        match got.load(Ordering::SeqCst) {
            0 => {}
            sig => break 128 + sig as u8,
        }
        // Asked to stop (SIGTSTP): give the terminal back, then really stop. Nothing
        // runs while the process is stopped, so no timer fires; SIGCONT comes back here.
        if stop.swap(false, Ordering::SeqCst) {
            restore_terminal();
            let _ = signal_hook::low_level::raise(signal_hook::consts::SIGSTOP);
            cont.store(true, Ordering::SeqCst);
        }
        if cont.swap(false, Ordering::SeqCst) {
            let _ = init_terminal();
            let _ = terminal.clear();
        }
        // Wait for input a short while, then take everything that is there.
        let mut wait = Duration::from_millis(50);
        while tui_kit::poll(wait).unwrap_or(false) {
            match event::read() {
                Ok(ev) => {
                    // What is on screen was laid out for another size: no key acts on
                    // it (quitting apart) before the next frame. A key can be read before the
                    // event of a change that came with it: the size itself is asked.
                    if matches!(ev, event::Event::Resize(..)) || terminal.size().ok() != Some(drawn) {
                        model.obscured = true;
                    }
                    if let Some(e) = tui::translate(&ev, &ui) {
                        model.handle(e, Instant::now());
                    }
                }
                Err(_) => break,
            }
            wait = Duration::ZERO;
        }
    };
    restore_terminal();
    // The commands still running get SIGTERM, then SIGKILL after 2 s.
    model.stop();
    code
}
