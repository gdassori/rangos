//! `vw run`: resolve the view, check it, then either print one snapshot (`--once`) or
//! open the TUI. Exit codes (D07.2): 0 normal quit or the `--until` path appeared,
//! 1 the file failed `check`, 2 bad usage or file not found, 3 terminal error,
//! 4 view archived or unknown name, 5 a source failed (`--once`), 130 `Ctrl-c`.
use crate::tui;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture};
use ratatui::crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::crossterm::{cursor, execute};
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

/// The product id of the running system (`ID=` in os-release): the directory name of
/// the shipped and the saved views (D07.8). Never a constant in this binary.
fn product_id() -> Option<String> {
    let text = std::fs::read_to_string("/etc/os-release").ok()?;
    let id = text.lines().find_map(|l| l.strip_prefix("ID="))?.trim().trim_matches(['"', '\'']).to_string();
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))).then_some(id)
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
    if let Some(id) = product_id() {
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

fn restore_terminal() {
    let _ = execute!(io::stdout(), DisableMouseCapture, LeaveAlternateScreen, cursor::Show);
    let _ = disable_raw_mode();
}

fn init_terminal() -> io::Result<()> {
    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen, EnableMouseCapture, cursor::Hide)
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
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        hook(info);
    }));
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
    let mut ui = tui::Ui::default();
    model.start(Instant::now());
    let code = loop {
        let now = Instant::now();
        model.tick(now);
        if terminal.draw(|f| tui::draw(f, model, &mut ui, now)).is_err() {
            break 3;
        }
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
        while event::poll(wait).unwrap_or(false) {
            match event::read() {
                Ok(ev) => {
                    // What is on screen was laid out for another size: no key acts on
                    // it (quitting apart) before the next frame.
                    if matches!(ev, event::Event::Resize(..)) {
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
