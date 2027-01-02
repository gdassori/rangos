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
use view_core::live::Live;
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

/// The terminal of a view: full screen (`tui_kit`), with the mouse.
fn restore_terminal() {
    tui_kit::leave(true);
}

fn init_terminal() -> io::Result<()> {
    tui_kit::enter(true)
}

pub fn run(o: &Opts) -> u8 {
    let (mut model, mut live) = match view_core::open::open_live("vw run", &o.target) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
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
    tui_loop(&mut model, &mut live, o.until.as_deref())
}

fn tui_loop(model: &mut Model, live: &mut Live, until: Option<&Path>) -> u8 {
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
        live.look(model, now);
        let drawn = match terminal.draw(|f| tui::draw(f, model, &mut ui, now)) {
            Ok(frame) => frame.area.as_size(),
            // The terminal is gone: its signal comes with it, if anything of it comes here at all.
            Err(_) => break if got.load(Ordering::SeqCst) == 0 { 3 } else { 128 + got.load(Ordering::SeqCst) as u8 },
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
    // It would show the cursor once more; on a terminal that is gone that fails, and it says so
    // on the same terminal, which is a panic (F65).
    std::mem::forget(terminal);
    // The commands still running get SIGTERM, then SIGKILL after 2 s.
    model.stop();
    code
}
