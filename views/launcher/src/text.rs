//! The text skin on a real terminal (D08.10): the loop that owns it. It draws the `State`
//! (`draw`), maps the terminal's keys to the box's (`state::Key`), and takes the steps a
//! key asks for: a program in the foreground of this terminal (`job`), and the box again
//! when it ends. In a popup of tmux and on the desktop the program is a window instead
//! (`window`).
//!
//! The first frame is drawn before anything is read: the sources are read by a thread
//! and the rows arrive behind the frame; typing is taken from the first frame on. Once
//! they are there the loop sleeps until a key, the next minute (the clock), or a change
//! of a state file (`status::watch`): there is no other timer. The sources are read
//! again, the same way, when a line is begun and they were read a while ago (a program
//! installed from another terminal shows without leaving the launcher), and after every
//! program the launcher ran.
use crate::ao;
use crate::cli::{Loaded, Setup};
use crate::draw::{self, Theme};
use crate::job::{self, Ended, Tty};
use crate::session::{self, Opts};
use crate::state::{Key, Request, State, Step, Then};
use crate::status::{self, Places};
use crate::window;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode, size, Clear, ClearType};
use ratatui::crossterm::{cursor, execute};
use ratatui::Terminal;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};
use view_core::{runtime, sanitize};

/// When the process started: `main` sets it first thing, for `--print-timings`.
pub static STARTED: OnceLock<Instant> = OnceLock::new();

/// A program that ran for less than this, or that failed, keeps its output on screen
/// until a key is pressed.
pub(crate) const HOLD_UNDER: Duration = Duration::from_millis(1500);

/// Whether the output is the whole point of the command, however long it took: that of
/// `rang update check`, which asks the network first.
pub(crate) fn is_report(argv: &[String]) -> bool {
    argv.ends_with(&["update".into(), "check".into()])
}

/// The sources are read again when a line is begun and they were read longer ago than this.
const READ_AGAIN_AFTER: Duration = Duration::from_secs(5);

/// The console of the kernel sends Alt with a key as two characters, `ESC` and the key, and
/// hands them over one by one: the first can be read before the second is there, and is then
/// the key Esc. What follows an Esc within this time was pressed with Alt.
const ESCAPE: Duration = Duration::from_millis(50);

/// The key that was pressed with Alt, when `next` came right after an Esc: one of those that
/// mean something to the box with it. Anything else is a key of its own.
fn with_alt(next: &Event) -> Option<Event> {
    match next {
        Event::Key(k) if k.modifiers.is_empty() && matches!(k.code, KeyCode::Enter | KeyCode::Char('1'..='9')) => {
            Some(Event::Key(KeyEvent::new(k.code, KeyModifiers::ALT)))
        }
        _ => None,
    }
}

/// The next event of the terminal; `waiting` holds one that was read ahead.
fn next_event(waiting: &mut Option<Event>) -> io::Result<Event> {
    let got = match waiting.take() {
        Some(e) => e,
        None => event::read()?,
    };
    let escape = matches!(&got, Event::Key(k) if k.code == KeyCode::Esc && k.modifiers.is_empty());
    if escape && tui_kit::poll(ESCAPE)? {
        let next = event::read()?;
        if let Some(chord) = with_alt(&next) {
            return Ok(chord);
        }
        *waiting = Some(next);
    }
    Ok(got)
}

/// The terminal's key as a key of the box.
pub fn translate(k: &KeyEvent) -> Option<Key> {
    if k.kind == KeyEventKind::Release {
        return None;
    }
    let (ctrl, alt) = (k.modifiers.contains(KeyModifiers::CONTROL), k.modifiers.contains(KeyModifiers::ALT));
    Some(match k.code {
        KeyCode::Char(c) if ctrl => match c.to_ascii_lowercase() {
            'c' => Key::Esc,
            'u' => Key::Clear,
            'w' => Key::Word,
            'p' => Key::Up,
            'n' => Key::Down,
            'k' => Key::EndJob,
            'h' => Key::Backspace,
            'i' => Key::Tab,
            // A line feed, as a raw terminal gives it, is Enter too, and with Alt it is Alt+Enter.
            'j' | 'm' if alt => Key::AltEnter,
            'j' | 'm' => Key::Enter,
            _ => return None,
        },
        KeyCode::Char(c @ '1'..='9') if alt => Key::Pick(c as usize - '1' as usize),
        KeyCode::Char(_) if alt => return None,
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter if alt => Key::AltEnter,
        KeyCode::Enter => Key::Enter,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Tab => Key::Tab,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Esc => Key::Esc,
        KeyCode::F(1) => Key::Help,
        _ => return None,
    })
}

/// Whether a program's output is held. `short`: it ran for less than `HOLD_UNDER`. A shell
/// that was used ends with the status of its last command, and one left at once with 0:
/// only both together are a shell that did not come up.
pub(crate) fn holds(code: i32, short: bool, shell: bool) -> bool {
    if shell {
        code != 0 && short
    } else {
        code != 0 || short
    }
}

/// The line that holds a program's output: `[exit N] press a key`, on the screen the
/// program wrote to, until any key. A pasted text is none: what follows its first character
/// would go into the box, line ends and all.
pub(crate) fn hold(code: i32) {
    let _ = enable_raw_mode();
    // On a line of its own, whether or not the program ended its last one, and without
    // asking the terminal where its cursor is (the answer is input, which may never
    // come): a line's width of blanks ends on the same line when the cursor was at its
    // start, on the next one when it was not; then back to the start, and erase.
    let start = match size() {
        Ok((cols, _)) if cols > 0 => format!("{}\r\x1b[K", " ".repeat(cols as usize)),
        _ => "\r\n".to_string(),
    };
    let mut out = io::stdout();
    let _ = tui_kit::mark_pastes(true);
    let _ = write!(out, "{start}[exit {code}] press a key");
    let _ = out.flush();
    loop {
        match event::read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = write!(out, "\r\n");
    let _ = tui_kit::mark_pastes(false);
    let _ = disable_raw_mode();
}

/// The terminal is the box's.
fn enter() -> io::Result<()> {
    tui_kit::enter(false)?;
    tui_kit::mark_pastes(true)
}

/// The screen blank, the cursor at its top, and nothing remembered of the last frame: the
/// next one is drawn whole. It is how the launcher starts (the console has no second
/// screen, and what was on it is not part of the box), how the terminal is handed to a
/// program (which would otherwise write into the middle of the box) and how it is left.
/// Not `Terminal::clear`: that asks the terminal where its cursor is and waits for the
/// answer, which a terminal need not give and another reader of the console can take.
fn blank(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> io::Result<()> {
    execute!(io::stdout(), Clear(ClearType::All), cursor::MoveTo(0, 0))?;
    // Each call empties the buffer of the frame before the current one: two empty both.
    terminal.swap_buffers();
    terminal.swap_buffers();
    Ok(())
}

/// What is run in the foreground: a new program, or the suspended one again.
enum Fore {
    Start(Request),
    Resume(Started),
}

/// A program of the launcher, its argv as it is shown, and what runs after it (`Request`).
struct Started {
    job: job::Job,
    /// A shell by itself: its status is that of the last command typed in it.
    shell: bool,
    report: bool,
    shown: String,
    then: Option<Then>,
}

/// The program in a window of its own, and the launch in the history (that of a command to be
/// installed first comes when it runs).
fn in_window(opts: &Opts, setup: &Setup, request: &Request) -> Result<(), String> {
    if opts.window {
        window::terminal(setup, request)?;
    } else {
        window::open(request)?;
    }
    session::record(setup, request);
    Ok(())
}

/// A graphical program, started, and the launch in the history.
fn open_program(setup: &Setup, request: &Request) -> Result<(), String> {
    window::detached(setup, &request.argv).map_err(|e| format!("cannot run {}: {e}", sanitize::line(&request.argv[0])))?;
    session::record(setup, request);
    Ok(())
}

pub fn run(opts: &Opts, setup: &Setup) -> u8 {
    let started = *STARTED.get_or_init(Instant::now);
    let tty = Tty::here();
    // SIGTERM, SIGHUP (the terminal went away) and a SIGINT sent from outside end the
    // launcher, with the terminal given back: while the box is on it, blank, as on
    // leaving. The keys for these are read as keys: raw mode turns them off.
    let boxed = Arc::new(AtomicBool::new(false));
    let on_screen = boxed.clone();
    tty.end_on_signals(move || {
        if on_screen.load(Ordering::SeqCst) {
            let _ = execute!(io::stdout(), Clear(ClearType::All), cursor::MoveTo(0, 0));
            tui_kit::leave(false);
        } else {
            // It may be the line that holds a program's output.
            let _ = tui_kit::mark_pastes(false);
        }
    });

    // The sources, behind the first frame. A reading has a number: only the latest one
    // asked for is taken.
    let (tx, rx) = mpsc::channel::<(u32, Loaded)>();
    let read = |number: u32| {
        let (tx, reader) = (tx.clone(), setup.at_now());
        std::thread::spawn(move || {
            let _ = tx.send((number, reader.load()));
        });
    };
    let (mut reading, mut number, mut read_at) = (true, 0u32, Instant::now());
    read(number);

    tui_kit::leave_on_panic(false);
    let entered = enter().and_then(|()| Terminal::new(CrosstermBackend::new(io::stdout()))).and_then(|mut t| blank(&mut t).map(|()| t));
    let mut terminal = match entered {
        Ok(t) => t,
        Err(e) => {
            tui_kit::leave(false);
            eprintln!("rang launcher: cannot set up the terminal: {e}");
            return 3;
        }
    };
    boxed.store(true, Ordering::SeqCst);

    // The status fields: asked for now, when a state file changes, and when the minute does,
    // by a thread, so that neither the first frame nor a key waits for them. An answer wakes
    // the loop the one way the terminal's event source can be woken from another thread: the
    // signal it already listens to for a new size, from the first poll on.
    let _ = tui_kit::poll(Duration::ZERO);
    let places = Places::standard();
    let (ask, told) = status::reader(places.clone(), || {
        // SAFETY: a signal to this process, handled by the terminal's event source.
        unsafe { libc::kill(libc::getpid(), libc::SIGWINCH) };
    });
    let _ = ask.send(());
    let changed = ask.clone();
    status::watch(&places.state, move || {
        let _ = changed.send(());
    });
    let mut status_line = String::new();

    let theme = Theme::of_terminal();
    let mut st = State::new(opts.home, opts.dry_run);
    st.notices = status::notices(&opts.notices);
    let mut loaded: Option<Loaded> = None;
    let mut suspended: Option<Started> = None;
    let (mut first_frame, mut rows_frame) = (None, None);
    let code = 'main: loop {
        while let (true, Ok((n, l))) = (reading, rx.try_recv()) {
            if n == number {
                st.refresh(Some(&l));
                (loaded, reading, read_at) = (Some(l), false, Instant::now());
            }
        }
        if let Some(line) = told.try_iter().last() {
            status_line = line;
            // Asked for after a change in the directory that has the notice of the disk too.
            st.notices = status::notices(&opts.notices);
        }
        let drawn = terminal.draw(|f| {
            let area = f.area();
            // Under a popup the status line of tmux has the same fields.
            let status_line = if opts.popup { "" } else { &status_line };
            let cursor = if opts.window {
                draw::card(f.buffer_mut(), area, &st, status_line)
            } else {
                draw::draw(f.buffer_mut(), area, &st, status_line, &theme)
            };
            f.set_cursor_position(cursor);
        });
        if drawn.is_err() {
            break 3;
        }
        first_frame.get_or_insert_with(|| started.elapsed());
        if loaded.is_some() {
            rows_frame.get_or_insert_with(|| started.elapsed());
        }
        // Sleep until a key. While the sources are being read: a moment, they are on
        // their way.
        let wait = if reading { Duration::from_millis(2) } else { Duration::from_millis(status::clock().1 * 1000 + 50) };
        match tui_kit::poll(wait) {
            Ok(true) => {}
            Ok(false) => {
                // The minute changed (or the sources are still being read).
                if !reading {
                    let _ = ask.send(());
                }
                continue;
            }
            Err(_) => break 3,
        }
        // Everything that is there, then one frame.
        let (mut more, mut waiting) = (true, None);
        while more {
            let begun = st.text.is_empty();
            let mut step = match next_event(&mut waiting) {
                Ok(Event::Key(k)) => translate(&k).map_or(Step::Stay, |key| st.key(key, loaded.as_ref())),
                Ok(Event::Paste(text)) => {
                    st.paste(&text, loaded.as_ref());
                    Step::Stay
                }
                Ok(_) => Step::Stay,
                Err(_) => break 'main 3,
            };
            if begun && !st.text.is_empty() && !reading && read_at.elapsed() >= READ_AGAIN_AFTER {
                number += 1;
                reading = true;
                read(number);
            }
            if let Step::Ask(then) = step {
                // A lookup in local files, which `ao` answers at once: the box waits for it.
                let answer = match &loaded {
                    Some(l) => ao::ask(&l.index, &then.words[0]),
                    None => ao::Answer::No("the rows are not there yet".to_string()),
                };
                step = st.answered(then, answer);
            }
            let fore = match step {
                Step::Stay | Step::Ask(_) => None,
                Step::Quit => break 'main 0,
                // In a popup a program is a window of its own, and the popup is over. (`ao`,
                // asked to install what was typed, stays in the popup: it has questions. On the
                // desktop it has a window like any other program: the key that hides the
                // launcher must not end it.)
                Step::Run(request) if opts.window || (opts.popup && request.then.is_none()) => match in_window(opts, setup, &request) {
                    Ok(()) => break 'main 0,
                    Err(why) => {
                        st.note = Some(why);
                        None
                    }
                },
                Step::Open(request) => match open_program(setup, &request) {
                    Ok(()) if opts.window || opts.popup => break 'main 0,
                    said => {
                        st.reset(loaded.as_ref());
                        st.note = Some(said.err().unwrap_or_else(|| format!("started {}", sanitize::line(&runtime::display(&request.argv)))));
                        None
                    }
                },
                Step::Run(request) => Some(Fore::Start(request)),
                Step::Resume => {
                    st.job = None;
                    suspended.take().map(Fore::Resume)
                }
                Step::EndJob => {
                    if let Some(s) = suspended.take() {
                        job::end(s.job);
                    }
                    st.job = None;
                    st.refresh(loaded.as_ref());
                    None
                }
            };
            if let Some(fore) = fore {
                // The program gets the terminal as the launcher found it, on the screen
                // the launcher was started from.
                let _ = blank(&mut terminal);
                tui_kit::leave(false);
                boxed.store(false, Ordering::SeqCst);
                let mut failed = None;
                // One program, or an install and then the command it was for.
                let mut next = Some(fore);
                while let Some(fore) = next.take() {
                    let (mut program, fresh) = match fore {
                        Fore::Start(request) => {
                            session::record(setup, &request);
                            let shown = sanitize::line(&runtime::display(&request.argv));
                            match job::start(&request.argv, &tty) {
                                Ok(job) => (Started { job, shell: request.is_shell(), report: is_report(&request.argv), shown, then: request.then }, true),
                                Err(e) => {
                                    failed = Some(format!("cannot run {shown}: {e}"));
                                    break;
                                }
                            }
                        }
                        Fore::Resume(mut program) => {
                            job::resume(&mut program.job, &tty);
                            (program, false)
                        }
                    };
                    match job::wait(&mut program.job, &tty) {
                        Ended::Stopped => {
                            st.job = Some(program.shown.clone());
                            suspended = Some(program);
                        }
                        Ended::Exited(code) => {
                            if let (0, Some(then)) = (code, &program.then) {
                                // Where the command is now: the rows from before do not know.
                                let index = setup.at_now().index();
                                match ao::installed(&index, &then.words, &mut |name| ao::ask(&index, name)) {
                                    Ok(argv) if opts.popup => match in_window(opts, setup, &then.request(argv)) {
                                        Ok(()) => break 'main 0,
                                        Err(why) => failed = Some(why),
                                    },
                                    Ok(argv) => {
                                        next = Some(Fore::Start(then.request(argv)));
                                        continue;
                                    }
                                    Err(why) => failed = Some(sanitize::line(&why)),
                                }
                            }
                            if holds(code, program.report || fresh && program.job.started.elapsed() < HOLD_UNDER, program.shell) {
                                hold(code);
                            }
                        }
                    }
                }
                // What the program installed or removed, and this launch, are in the rows.
                // A reading still on its way is older than this one: it is not taken.
                number += 1;
                (loaded, reading, read_at) = (Some(setup.at_now().load()), false, Instant::now());
                st.reset(loaded.as_ref());
                st.note = failed;
                if enter().is_err() || blank(&mut terminal).is_err() {
                    break 'main 3;
                }
                boxed.store(true, Ordering::SeqCst);
                let _ = ask.send(());
                break;
            }
            more = waiting.is_some() || matches!(tui_kit::poll(Duration::ZERO), Ok(true));
        }
    };
    let _ = blank(&mut terminal);
    tui_kit::leave(false);
    tty.restore();
    // A stopped program does not outlive the launcher.
    if let Some(s) = suspended {
        job::end(s.job);
    }
    if opts.timings {
        let ms = |d: Option<Duration>| d.map_or("-".to_string(), |d| format!("{:.2}", d.as_secs_f64() * 1000.0));
        eprintln!("first_frame_ms {}", ms(first_frame));
        eprintln!("rows_frame_ms {}", ms(rows_frame));
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_right_after_an_escape_was_pressed_with_alt() {
        let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
        let becomes = |code| match with_alt(&key(code)) {
            Some(Event::Key(k)) => translate(&k),
            _ => None,
        };
        assert_eq!((becomes(KeyCode::Enter), becomes(KeyCode::Char('2'))), (Some(Key::AltEnter), Some(Key::Pick(1))));
        // Typed after an Esc, and quickly: keys of their own.
        assert_eq!((becomes(KeyCode::Char('t')), becomes(KeyCode::Esc), becomes(KeyCode::Up)), (None, None, None));
        // What was read ahead comes next.
        let mut waiting = Some(key(KeyCode::Up));
        assert_eq!((next_event(&mut waiting).unwrap(), waiting), (key(KeyCode::Up), None));
    }

    #[test]
    fn what_is_held_on_the_screen() {
        // (status, short, a shell)
        assert!(holds(0, true, false) && holds(3, false, false) && holds(3, true, false) && !holds(0, false, false));
        assert!(holds(3, true, true) && !holds(3, false, true) && !holds(0, true, true) && !holds(0, false, true));
    }

    #[test]
    fn the_keys_of_the_terminal() {
        let key = |code, mods| translate(&KeyEvent::new(code, mods));
        let (none, ctrl, alt) = (KeyModifiers::NONE, KeyModifiers::CONTROL, KeyModifiers::ALT);
        assert_eq!(key(KeyCode::Char('t'), none), Some(Key::Char('t')));
        assert_eq!(key(KeyCode::Char('T'), KeyModifiers::SHIFT), Some(Key::Char('T')));
        assert_eq!(key(KeyCode::Enter, none), Some(Key::Enter));
        assert_eq!(key(KeyCode::Enter, alt), Some(Key::AltEnter));
        assert_eq!(key(KeyCode::Char('1'), alt), Some(Key::Pick(0)));
        assert_eq!(key(KeyCode::Char('9'), alt), Some(Key::Pick(8)));
        assert_eq!(key(KeyCode::Char('x'), alt), None);
        assert_eq!(key(KeyCode::Char('c'), ctrl), Some(Key::Esc));
        assert_eq!(key(KeyCode::Esc, none), Some(Key::Esc));
        assert_eq!(key(KeyCode::Char('u'), ctrl), Some(Key::Clear));
        assert_eq!(key(KeyCode::Char('w'), ctrl), Some(Key::Word));
        assert_eq!(key(KeyCode::Char('p'), ctrl), Some(Key::Up));
        assert_eq!(key(KeyCode::Char('n'), ctrl), Some(Key::Down));
        assert_eq!(key(KeyCode::Char('j'), ctrl), Some(Key::Enter));
        assert_eq!(key(KeyCode::Char('j'), ctrl | alt), Some(Key::AltEnter));
        assert_eq!(key(KeyCode::Char('z'), ctrl), None);
        assert_eq!(key(KeyCode::F(1), none), Some(Key::Help));
        assert_eq!(key(KeyCode::F(2), none), None);
        assert_eq!(key(KeyCode::Tab, none), Some(Key::Tab));
        assert_eq!(key(KeyCode::Backspace, none), Some(Key::Backspace));
        let mut released = KeyEvent::new(KeyCode::Char('t'), none);
        released.kind = KeyEventKind::Release;
        assert_eq!(translate(&released), None);
    }
}
