//! The desktop's layer surface skin (D08.10, T08.19): one `wlr-layer-shell` surface on the
//! `overlay` layer, with exclusive keyboard focus, drawn in software into `wl_shm`. It uses
//! the same core `State` as the text skin; nothing here changes the rows, the keys or the
//! foot-hosted fallback of the console and tmux popup.
pub mod font;
pub mod paint;
pub mod palette;
mod wayland;

use crate::cli::{self, PRODUCT_ID};
use crate::state::{Key, State, Step};
use crate::{ao, resident, session, status, window};
use paint::{Layout, Motion};
use palette::Palette;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use wayland::Event;

/// Key to first frame budget (D08.10, "Latency budget").
pub const FRAME_BUDGET_MS: f64 = 50.0;

/// The animation of D08.10: 120 ms fade + 8 px rise, 80 ms selection slide; 0 with reduced motion.
fn motion_at(shown: Instant, from_row: f32, selected: usize, motion_ms: u32, now: Instant) -> (Motion, bool) {
    if motion_ms == 0 {
        return (Motion::still(), false);
    }
    let t = now.duration_since(shown).as_millis().min(motion_ms as u128) as f32 / motion_ms as f32;
    let alpha = (((t * 215.0) as u32) + 40).min(255) as u8;
    let rise = ((1.0 - t) * 8.0).round() as i32;
    let sel_t = (now.duration_since(shown).as_millis().min(80) as f32 / 80.0).clamp(0.0, 1.0);
    let pending = now.duration_since(shown) < Duration::from_millis(motion_ms as u64)
        || (sel_t < 1.0 && from_row != selected as f32);
    (Motion { alpha, rise, from_row, progress: sel_t }, pending)
}

/// What a click on `row` does (F173): select that row and take the core's Pick result. An
/// ordinary row runs at once; the row of the agent is only selected, because sending the
/// typed line to the agent needs the explicit Enter (`state.rs`, D08.10; Codex review).
fn click_step(st: &mut State, row: usize, loaded: Option<&cli::Loaded>) -> Step {
    if row >= st.rows.len() {
        return Step::Stay;
    }
    st.key(Key::Pick(row), loaded)
}

/// The word a socket command asks for, given whether the resident has a shell and whether
/// its layer surface is shown (F173: `toggle` must ask about the surface, not the shell).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Act {
    Open,
    Show,
    Hide,
    Stay,
    Hidden,
    Unknown,
}

fn action_for(word: &str, has_shell: bool, visible: bool) -> Act {
    match word {
        "show" if visible => Act::Stay,
        "show" if !has_shell => Act::Open,
        "show" => Act::Show,
        "hide" => Act::Hide,
        "toggle" if visible => Act::Hide,
        "toggle" if has_shell => Act::Show,
        "toggle" => Act::Open,
        "shown" if visible => Act::Stay,
        "shown" => Act::Hidden,
        _ => Act::Unknown,
    }
}

/// How long the resident may sleep before it next has work (F173): `None` blocks until an
/// event on a descriptor it polls, so a hidden or idle launcher does not wake on a timer.
fn wait_timeout(visible: bool, animating: bool, repeat_due: Option<Instant>, now: Instant) -> Option<Duration> {
    if !visible {
        return None;
    }
    let mut out = animating.then(|| Duration::from_millis(16));
    if let Some(due) = repeat_due {
        let left = due.saturating_duration_since(now);
        out = Some(out.map_or(left, |was| was.min(left)));
    }
    out
}

/// Whether an empty Wayland wake still needs a frame (F173): the final frame of an
/// animation (the timer was armed while pending, even if it has just settled), a frame still
/// pending, or a visible state refresh that has not been painted yet.
fn idle_draw(was_animating: bool, pending_now: bool, dirty: bool) -> bool {
    was_animating || pending_now || dirty
}

/// The surface skin's process: the Wayland surface, the core's state, the palette, the fonts.
struct Shell {
    surface: Option<wayland::Surface>,
    palette: Palette,
    fonts: font::Fonts,
    st: State,
    status: String,
    shown_at: Instant,
    from_row: f32,
    /// Last pointer position in points of the surface, while it is inside the surface.
    pointer: Option<(f32, f32)>,
    /// Visible state changed (for example after a socket command refreshed the index) and
    /// has not been painted yet.
    dirty: bool,
    /// The motion sampled by the last committed frame was still pending (F173). The loop
    /// keeps the timer armed while this is true, even if the clock has since passed the
    /// deadline: what was painted, not what the clock now says, decides whether a settled
    /// frame is still owed (Codex/Claude review of run 53238760254).
    unsettled: bool,
}

impl Shell {
    fn open(show: bool) -> Result<Shell, String> {
        let started = Instant::now();
        let setup = cli::Setup::standard();
        let loaded = setup.load();
        let palette = palette::configured();
        let fonts = font::Fonts::load(&palette::font_dir())?;
        // Not the launcher of the console (`home`), which `Esc` does not leave.
        let mut st = State::default();
        st.refresh(Some(&loaded));
        let status = status::line(&status::Places::standard());
        let mut shell = Shell {
            surface: None,
            palette,
            fonts,
            st,
            status,
            shown_at: started,
            from_row: 0.0,
            pointer: None,
            dirty: false,
            unsettled: false,
        };
        if show {
            shell.show()?;
        }
        Ok(shell)
    }

    fn draw(&mut self) {
        let Some(surface) = self.surface.as_mut() else { return };
        let (motion, pending) = motion_at(self.shown_at, self.from_row, self.st.selected, self.palette.motion_ms, Instant::now());
        // Follow the shapes: the rows set the height of the body, motion its rise.
        surface.set_input(&Layout::of(&self.st, surface.size().1, motion.rise).input());
        self.palette.scale = surface.scale(self.palette.scale);
        let mut c = paint::canvas(surface.size(), self.palette.scale);
        paint::frame(&mut c, &self.st, &self.palette, &self.fonts, motion, &self.status);
        surface.draw(&c);
        self.unsettled = pending;
        self.dirty = false;
    }

    /// Whether an animation frame is still due, and how long until it.
    fn next_frame(&self) -> Option<Duration> {
        let (_, pending) = motion_at(self.shown_at, self.from_row, self.st.selected, self.palette.motion_ms, Instant::now());
        if pending { Some(Duration::from_millis(16)) } else { None }
    }

    fn hide(&mut self) {
        self.unsettled = false;
        if let Some(surface) = self.surface.take() {
            surface.close();
        }
    }

    /// The theme may have changed while hidden (`rang theme os-light`): read the configured
    /// palette anew for each show, as the foot-hosted skin does.
    fn refresh_palette(&mut self) {
        self.palette = palette::configured();
    }

    fn show(&mut self) -> Result<(), String> {
        self.refresh_palette();
        self.hide();
        self.st.notices = status::notices(&resident::notices());
        self.surface = Some(wayland::Surface::open(&format!("{PRODUCT_ID}.launcher"), paint::SURFACE_W)?);
        self.shown_at = Instant::now();
        self.from_row = self.st.selected as f32;
        self.pointer = None;
        self.draw();
        Ok(())
    }

    /// After a launch the surface goes; one that failed leaves it there, with the reason.
    /// True if still shown.
    fn launch(&mut self, setup: &cli::Setup, request: &crate::state::Request, started: Result<(), String>, err: &mut dyn Write) -> bool {
        match started {
            Ok(()) => {
                session::record(setup, request);
                self.hide();
                false
            }
            Err(why) => {
                let _ = writeln!(err, "rang launcher: {why}");
                self.st.note = Some(why);
                true
            }
        }
    }

    /// Takes a step returned by the core: launches, hides or stays. True if still shown.
    fn take_step(&mut self, step: Step, setup: &cli::Setup, loaded: &cli::Loaded, err: &mut dyn Write) -> bool {
        match step {
            Step::Quit => {
                self.hide();
                false
            }
            Step::Run(request) => self.launch(setup, &request, window::terminal(setup, &request), err),
            Step::Open(request) => {
                let started = window::detached(setup, &request.argv).map_err(|e| format!("cannot run {}: {e}", view_core::sanitize::line(&request.argv[0])));
                self.launch(setup, &request, started, err)
            }
            Step::Ask(then) => {
                let answer = ao::ask(&loaded.index, &then.words[0]);
                match self.st.answered(then, answer) {
                    Step::Run(request) | Step::Open(request) => self.launch(setup, &request, window::terminal(setup, &request), err),
                    _ => true,
                }
            }
            _ => true,
        }
    }

    /// One event from the compositor, plus whether the surface is still shown. What it changes is
    /// drawn once for all that came together: a slow machine does not fall behind its keys.
    fn event(&mut self, event: Event, setup: &cli::Setup, loaded: &cli::Loaded, err: &mut dyn Write) -> bool {
        match event {
            Event::Key(key) => {
                let before = self.st.selected;
                let step = self.st.key(key, Some(loaded));
                if self.st.selected != before {
                    self.from_row = before as f32;
                    self.shown_at = Instant::now() - Duration::from_millis(40);
                }
                if !self.take_step(step, setup, loaded, err) {
                    return false;
                }
                self.dirty = true;
                true
            }
            Event::Paste { primary } => {
                match clipboard(WL_PASTE, primary) {
                    Ok(text) => self.st.paste(&text, Some(loaded)),
                    Err(why) => self.st.note = Some(why),
                }
                self.dirty = true;
                true
            }
            Event::Wheel { down } => {
                if down {
                    let _ = self.st.key(Key::Down, Some(loaded));
                } else {
                    let _ = self.st.key(Key::Up, Some(loaded));
                }
                self.dirty = true;
                true
            }
            Event::Press => {
                let h = self.surface.as_ref().map_or(0, |s| s.size().1);
                let (motion, _) = motion_at(self.shown_at, self.from_row, self.st.selected, self.palette.motion_ms, Instant::now());
                let row = self.pointer.and_then(|point| {
                    Layout::of(&self.st, h, motion.rise).row_at(&self.st, point)
                });
                let before = self.st.selected;
                let step = match row {
                    Some(row) => click_step(&mut self.st, row, Some(loaded)),
                    None => Step::Stay,
                };
                if self.st.selected != before {
                    self.from_row = before as f32;
                    self.shown_at = Instant::now() - Duration::from_millis(40);
                }
                if !self.take_step(step, setup, loaded, err) {
                    return false;
                }
                self.dirty = true;
                true
            }
            Event::Pointer(pos) => {
                // Nothing shows where the pointer is.
                self.pointer = pos;
                true
            }
            Event::Redraw => {
                self.dirty = true;
                true
            }
        }
    }
}

/// Keys as the core's `State` takes them from the compositor's keyboard.
/// Whether the key pastes, and if so what was selected last (`true`) or the clipboard: the
/// keys of the terminal windows, and Ctrl+V.
pub fn pastes(sym: kbvm::Keysym, letter: Option<char>, ctrl: bool, shift: bool) -> Option<bool> {
    match sym {
        kbvm::syms::Insert | kbvm::syms::KP_Insert if shift => Some(true),
        _ if ctrl && matches!(letter, Some('v' | 'V')) => Some(false),
        _ => None,
    }
}

const WL_PASTE: &str = "/usr/bin/wl-paste";

/// The text of the clipboard, as much as a line can take. A program that owns it and does not
/// answer is waited for half a second.
fn clipboard(program: &str, primary: bool) -> Result<String, String> {
    let mut command = Command::new(program);
    command.args(["--no-newline", "--type", "text"]).args(primary.then_some("--primary"));
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("cannot run {program}: {e}"))?;
    let out = child.stdout.take();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = out.map(|o| o.take(64 * 1024).read_to_end(&mut text));
        let _ = tell.send(text);
    });
    let text = told.recv_timeout(Duration::from_millis(500));
    let _ = child.kill();
    let _ = child.wait();
    match text {
        Ok(text) if !text.is_empty() => Ok(String::from_utf8_lossy(&text).into_owned()),
        _ => Err("there is no text to paste".to_string()),
    }
}

pub fn key_of(sym: kbvm::Keysym, letter: Option<char>, ctrl: bool, _shift: bool) -> Option<Key> {
    use kbvm::syms;
    Some(match sym {
        syms::Return | syms::KP_Enter => Key::Enter,
        syms::Escape => Key::Esc,
        syms::Tab | syms::KP_Tab => Key::Tab,
        syms::ISO_Left_Tab => return None,
        syms::BackSpace => Key::Backspace,
        syms::Up | syms::KP_Up => Key::Up,
        syms::Down | syms::KP_Down => Key::Down,
        syms::Left | syms::KP_Left => return None,
        syms::Right | syms::KP_Right => return None,
        syms::F1 => Key::Help,
        _ if ctrl && letter == Some('c') => Key::Esc,
        _ if ctrl && letter == Some('u') => Key::Clear,
        _ if ctrl && letter == Some('w') => Key::Word,
        _ if ctrl && letter == Some('k') => Key::EndJob,
        _ if ctrl && letter == Some('p') => Key::Up,
        _ if ctrl && letter == Some('n') => Key::Down,
        _ => Key::Char(letter.filter(|c| !c.is_control())?),
    })
}

/// Resident memory of this process, from the kernel, in kB.
pub fn rss_kb() -> u64 {
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64 / 1024;
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1).and_then(|n| n.parse::<u64>().ok()))
        .map_or(0, |pages| pages * page)
}

fn runtime() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
    dir.ok_or_else(|| "XDG_RUNTIME_DIR is not set: this is no session of a login".to_string())
}

fn socket(runtime: &Path) -> PathBuf {
    runtime.join(PRODUCT_ID).join("launcher.sock")
}

/// The same socket and lock as the foot-hosted resident (`resident.rs`), so `rang launcher`
/// talks to one or the other without knowing which skin is running.
struct Place {
    listener: UnixListener,
    path: PathBuf,
    _alone: File,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn listen(path: PathBuf, wait: Duration) -> Result<Place, String> {
    let lock = path.with_extension("lock");
    let of = |path: &Path, e: io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(path.parent().unwrap_or(&path)).map_err(|e| of(&path, e))?;
    let alone = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(&lock).map_err(|e| of(&lock, e))?;
    let end = Instant::now() + wait;
    loop {
        match alone.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::WouldBlock) => return Err("it is running already".to_string()),
            Err(TryLockError::Error(e)) => return Err(of(&lock, e)),
        }
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| of(&path, e))?;
    let place = Place { listener, path, _alone: alone };
    std::fs::set_permissions(&place.path, std::fs::Permissions::from_mode(0o600)).map_err(|e| of(&place.path, e))?;
    Ok(place)
}

fn poll(fds: &mut [libc::pollfd], wait: libc::c_int) -> bool {
    // SAFETY: poll on descriptors that are open, in an array of the caller.
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) > 0 }
}

fn reading(fd: libc::c_int) -> libc::pollfd {
    libc::pollfd { fd, events: libc::POLLIN, revents: 0 }
}

fn serve(caller: &mut UnixStream, shell: &mut Option<Shell>, loaded: &cli::Loaded) -> String {
    let _ = caller.set_read_timeout(Some(Duration::from_secs(2)));
    let mut said = [0u8; 8];
    let mut n = 0;
    while n < said.len() && !said[..n].contains(&b'\n') {
        match caller.read(&mut said[n..]) {
            Ok(0) | Err(_) => break,
            Ok(more) => n += more,
        }
    }
    let word = String::from_utf8_lossy(&said[..n]).trim_end_matches('\n').to_string();
    let has_shell = shell.is_some();
    let visible = shell.as_ref().is_some_and(|s| s.surface.is_some());
    match action_for(word.as_str(), has_shell, visible) {
        Act::Open => match Shell::open(true) {
            Ok(s) => {
                *shell = Some(s);
                String::new()
            }
            Err(why) => format!("cannot open its surface: {why}\n"),
        },
        Act::Show => match shell.as_mut().map(|s| s.show()) {
            Some(Ok(())) => String::new(),
            Some(Err(why)) => format!("cannot show its surface: {why}\n"),
            None => "cannot show its surface: no shell".to_string(),
        },
        Act::Hide => {
            if let Some(s) = shell.as_mut() {
                s.hide();
                s.st.reset(Some(loaded));
            }
            String::new()
        }
        Act::Stay => String::new(),
        Act::Hidden => resident::HIDDEN.to_string(),
        Act::Unknown => format!("the words are {} (got {word})\n", resident::WORDS.join(", ")),
    }
}

/// `os-launcher --resident [--show]`, with the layer surface instead of foot.
/// `Err`: there can be no such surface here (the caller has another skin). `Ok`: the exit
/// status, 0 the desktop ended, 1 it could not start.
pub fn resident_run(show: bool, err: &mut dyn Write) -> Result<u8, String> {
    let started = runtime().and_then(|dir| {
        let display = std::env::var_os("WAYLAND_DISPLAY").ok_or("WAYLAND_DISPLAY is not set: this is no graphical session")?;
        let desktop = UnixStream::connect(dir.join(display)).map_err(|e| format!("the desktop does not answer: {e}"))?;
        Ok((listen(socket(&dir), Duration::from_secs(5))?, desktop))
    });
    let (place, desktop) = match started {
        Ok(s) => s,
        Err(why) => {
            let _ = writeln!(err, "rang launcher: {why}");
            return Ok(1);
        }
    };
    let setup = cli::Setup::standard();
    let mut loaded = setup.load();
    let mut shell = Some(Shell::open(show)?);
    // The status fields, as in the text skin: read by a thread when the minute changes, when a
    // state file does, and when the surface is shown; only while it is shown. Both threads wake
    // the loop with a byte.
    let places = status::Places::standard();
    let (mut woken, wake) = UnixStream::pair().and_then(|(a, b)| a.set_nonblocking(true).map(|()| (a, b))).map_err(|e| e.to_string())?;
    let (told_wake, changed_wake) = (wake.try_clone().map_err(|e| e.to_string())?, wake);
    let (ask, told) = status::reader(places.clone(), move || _ = (&told_wake).write_all(b"r"));
    status::watch(&places.state, move || _ = (&changed_wake).write_all(b"c"));
    let mut minute = None;
    loop {
        let (visible, animating, repeat_due) = match shell.as_ref() {
            Some(s) => {
                let vis = s.surface.is_some();
                // What the last committed frame was, not only what the clock says now.
                let anim = vis && (s.unsettled || s.next_frame().is_some());
                let rep = s.surface.as_ref().and_then(|w| w.repeat_due());
                if !vis {
                    minute = None;
                } else if minute.is_none_or(|at| at <= Instant::now()) {
                    let _ = ask.send(());
                    minute = Some(Instant::now() + Duration::from_millis(status::clock().1 * 1000 + 50));
                }
                (vis, anim, rep)
            }
            None => (false, false, None),
        };
        let wait = wait_timeout(visible, animating, [repeat_due, minute].into_iter().flatten().min(), Instant::now());
        let mut fds = vec![reading(place.listener.as_raw_fd()), reading(desktop.as_raw_fd()), reading(woken.as_raw_fd())];
        if let Some(fd) = shell.as_ref().and_then(|s| s.surface.as_ref()).map(|w| w.poll_fd()) {
            fds.push(reading(fd));
        }
        let timeout = wait.map_or(-1, |d| d.as_millis().min(i32::MAX as u128) as i32);
        poll(&mut fds, timeout);
        if fds[1].revents != 0 {
            break;
        }
        if fds[2].revents != 0 {
            let mut said = [0u8; 64];
            let n = woken.read(&mut said).unwrap_or(0);
            if said[..n].contains(&b'c') {
                // Asked for again, now if it is shown and else when it is.
                minute = None;
            }
            if let (Some(line), Some(s)) = (told.try_iter().last(), shell.as_mut()) {
                s.status = line;
                s.st.notices = status::notices(&resident::notices());
                s.dirty = s.surface.is_some();
            }
        }
        if fds[0].revents != 0 {
            if let Ok((mut caller, _)) = place.listener.accept() {
                let answer = serve(&mut caller, &mut shell, &loaded);
                let _ = caller.write_all(answer.as_bytes());
                loaded = setup.at_now().load();
                if let Some(s) = shell.as_mut() {
                    s.st.refresh(Some(&loaded));
                    if s.surface.is_some() {
                        s.dirty = true;
                    }
                    if s.surface.as_ref().is_some_and(|w| w.closed()) {
                        break;
                    }
                }
            }
        }
        let Some(s) = shell.as_mut() else { continue };
        if s.surface.as_ref().is_some_and(|w| w.closed()) {
            break;
        }
        let events = match s.surface.as_mut() {
            Some(w) => match w.wait(Duration::ZERO) {
                Ok(e) => e,
                Err(why) => {
                    let _ = writeln!(err, "rang launcher: {why}");
                    break;
                }
            },
            None => continue,
        };
        for event in events {
            if !s.event(event, &setup, &loaded, err) {
                // A launch or hide ended the surface, and what came after it was for nobody: a
                // second Enter starts nothing twice. The box is fresh on the next show.
                s.st.reset(Some(&loaded));
                break;
            }
        }
        // One frame: for what came, for an animation (including its settled final frame), or for
        // a visible state refresh (F173); no idle repaint.
        let pending_now = s.next_frame().is_some();
        if s.surface.is_some() && idle_draw(animating, pending_now, s.dirty) {
            s.draw();
        }
    }
    Ok(0)
}

/// `rang launcher bench --show`: measures the key-to-first-frame latency of the surface skin
/// on a throwaway layer surface, in the session's own compositor.
pub fn bench_show(out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let started = Instant::now();
    let setup = cli::Setup::standard();
    let loaded = setup.load();
    let palette = palette::configured();
    let fonts = match font::Fonts::load(&palette::font_dir()) {
        Ok(f) => f,
        Err(why) => {
            let _ = writeln!(err, "rang launcher bench: {why}");
            return 1;
        }
    };
    let mut st = State::default();
    st.refresh(Some(&loaded));
    let mut surface = match wayland::Surface::open(&format!("{PRODUCT_ID}.launcher-bench"), paint::SURFACE_W) {
        Ok(s) => s,
        Err(why) => {
            let _ = writeln!(err, "rang launcher bench: {why}");
            return 1;
        }
    };
    let size = surface.size();
    let palette = Palette { scale: surface.scale(palette.scale), ..palette };
    let frame = |st: &State| {
        let mut c = paint::canvas(size, palette.scale);
        paint::frame(&mut c, st, &palette, &fonts, Motion::still(), "");
        c
    };
    surface.draw(&frame(&st));
    let start_to_frame = started.elapsed().as_secs_f64() * 1000.0;
    let mut times = Vec::new();
    for key in [Key::Char('d'), Key::Char('i'), Key::Char('f'), Key::Char('f'), Key::Backspace, Key::Down, Key::Up, Key::Esc] {
        let at = Instant::now();
        let _ = st.key(key, Some(&loaded));
        surface.draw(&frame(&st));
        times.push(at.elapsed().as_secs_f64() * 1000.0);
    }
    surface.close();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = times[times.len() / 2];
    let _ = writeln!(out, "start_to_first_frame_ms {start_to_frame:.2}");
    let _ = writeln!(out, "key_to_first_frame_ms {median:.2}");
    let _ = writeln!(out, "key_to_first_frame_budget_ms {FRAME_BUDGET_MS:.0}");
    let _ = writeln!(out, "within_budget {}", median <= FRAME_BUDGET_MS);
    u8::from(median > FRAME_BUDGET_MS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{Kind, Row, Target};
    use super::paint::Canvas;
    use crate::matcher::Class;
    use crate::rank::Hit;
    use crate::resolve::Action;

    // F173: source-over uses the destination's alpha byte (top 8 bits), never its blue
    // channel (bottom 8 bits): a transparent pixel with blue 255 must not become opaque.
    #[test]
    fn blend_reads_the_destination_alpha_not_its_blue() {
        let mut c = Canvas::new(2, 1);
        // Transparent pixel whose blue channel is 255 (0x0000_00FF).
        c.px[0] = 0x0000_00ff;
        c.blend(0, 0, (255, 0, 0), 128);
        // out alpha = 128 + 0 * 127/255 = 128; red = 128; blue = 127.
        assert_eq!(c.px[0], 0x8080_007f);
        // Opaque destination keeps 255 alpha and mixes normally.
        c.px[1] = 0xff00_00ff;
        c.blend(1, 0, (255, 0, 0), 128);
        assert_eq!(c.px[1], 0xff80_007f);
        // Fully transparent source changes nothing; fully opaque source replaces all.
        c.px[0] = 0x1234_5678;
        c.blend(0, 0, (1, 2, 3), 0);
        assert_eq!(c.px[0], 0x1234_5678);
        c.blend(0, 0, (1, 2, 3), 255);
        assert_eq!(c.px[0], 0xff01_0203);
    }

    fn program_row(name: &str) -> (Hit, Result<Action, String>) {
        let argv = vec![format!("/bin/{name}")];
        let row = Row::new(Kind::Program, name, "", false, Target::Program { path: argv[0].clone() });
        (Hit { row, class: Some(Class::Exact) }, Ok(Action::Run { argv, terminal: true, confirm: false }))
    }

    #[test]
    fn toggle_asks_whether_the_surface_is_shown_not_whether_a_shell_exists() {
        // The resident always has a Shell; hidden means its surface is None.
        assert_eq!(action_for("toggle", true, false), Act::Show);
        assert_eq!(action_for("toggle", true, true), Act::Hide);
        assert_eq!(action_for("toggle", false, false), Act::Open);
        assert_eq!(action_for("show", true, false), Act::Show);
        assert_eq!(action_for("show", false, false), Act::Open);
        assert_eq!(action_for("hide", true, true), Act::Hide);
        assert_eq!(action_for("hide", false, false), Act::Hide);
        assert_eq!(action_for("other", true, true), Act::Unknown);
        // One that is there stays as it is, with what was typed.
        assert_eq!(action_for("show", true, true), Act::Stay);
        assert_eq!((action_for("shown", true, true), action_for("shown", true, false)), (Act::Stay, Act::Hidden));
    }

    #[test]
    fn esc_clears_the_line_and_then_hides() {
        let Ok(mut shell) = Shell::open(false) else { return };
        shell.st.paste("di", None);
        assert!(matches!(shell.st.key(Key::Esc, None), Step::Stay));
        assert!(matches!(shell.st.key(Key::Esc, None), Step::Quit));
    }

    #[test]
    fn the_paste_keys_and_a_clipboard_that_does_not_answer() {
        use kbvm::syms;
        assert_eq!(pastes(syms::v, Some('v'), true, false), Some(false));
        assert_eq!(pastes(syms::V, Some('V'), true, true), Some(false));
        assert_eq!(pastes(syms::Insert, None, false, true), Some(true));
        assert_eq!((pastes(syms::v, Some('v'), false, false), pastes(syms::Insert, None, false, false)), (None, None));
        let dir = std::env::temp_dir().join(format!("launcher-paste-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let program = |name: &str, body: &str| {
            let at = dir.join(name);
            std::fs::write(&at, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
            at.to_string_lossy().into_owned()
        };
        assert_eq!(clipboard(&program("says", "echo \"$*\""), true), Ok("--no-newline --type text --primary\n".to_string()));
        assert!(clipboard(&program("empty", "exit 1"), false).is_err());
        let began = Instant::now();
        assert!(clipboard(&program("silent", "exec sleep 20"), false).is_err());
        assert!(began.elapsed() < Duration::from_secs(5));
        assert!(clipboard("/nonexistent/wl-paste", false).unwrap_err().starts_with("cannot run"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_click_selects_the_row_under_the_pointer_and_returns_its_step() {
        let mut st = State::default();
        st.rows = vec![program_row("one"), program_row("two")];
        st.selected = 0;
        let step = click_step(&mut st, 1, None);
        match step {
            Step::Run(request) => assert_eq!(request.argv, ["/bin/two"]),
            other => panic!("expected Run for row under pointer, got {other:?}"),
        }
        assert_eq!(st.selected, 1);
        assert_eq!(click_step(&mut st, 5, None), Step::Stay);
    }

    /// A synthetic row of the agent: clicking it only selects it; sending the typed line
    /// still needs the separate explicit Enter (Codex architecture blocker).
    fn agent_row() -> (Hit, Result<Action, String>) {
        let argv = vec!["rang".to_string(), "agent".to_string(), "start".to_string(), "di".to_string()];
        let row = Row::new(Kind::Agent, "Ask one", "di", false, Target::Agent);
        (Hit { row, class: None }, Ok(Action::Run { argv, terminal: true, confirm: false }))
    }

    #[test]
    fn a_click_on_the_agent_row_only_selects_and_enter_then_runs_it() {
        let mut st = State::default();
        st.text = "di".to_string();
        st.rows = vec![program_row("one"), agent_row()];
        st.selected = 0;
        assert_eq!(click_step(&mut st, 1, None), Step::Stay, "a click must not send the typed line to the agent");
        assert_eq!(st.selected, 1);
        match st.key(Key::Enter, None) {
            Step::Run(request) => assert_eq!(request.argv, ["rang", "agent", "start", "di"]),
            other => panic!("explicit Enter on the agent row should run it, got {other:?}"),
        }
    }

    #[test]
    fn the_final_animation_frame_and_refresh_are_painted_before_idle() {
        // A frame sampled at 108 ms was still pending, even if painting it finishes at 123 ms
        // and the clock then says settled. What was painted (unsettled) arms the timer; the
        // clock alone would block with the intermediate alpha (CI #fafafa instead of #ffffff).
        let shown = Instant::now();
        let (_, painted_pending) = motion_at(shown, 0.0, 1, 120, shown + Duration::from_millis(108));
        let (_, clock_settled) = motion_at(shown, 0.0, 1, 120, shown + Duration::from_millis(123));
        assert!(painted_pending && !clock_settled);
        // The next loop sees the last painted frame was pending -> timer stays armed, draw owed.
        assert!(idle_draw(painted_pending, clock_settled, false), "settled frame after a pending paint missed");
        // That draw samples the clock at 123 ms: settled, so the last painted frame is settled.
        let settled = clock_settled;
        assert!(!idle_draw(settled, settled, false), "truly idle must not redraw");
        // A visible state refresh is painted without an event.
        assert!(idle_draw(false, false, true), "refreshed visible state not painted");
        // A frame sampled at 120 ms or later is itself the settled one.
        let (_, at_deadline) = motion_at(shown, 0.0, 1, 120, shown + Duration::from_millis(120));
        assert!(!at_deadline);
        // Hidden: no animation timeout.
        assert_eq!(wait_timeout(false, true, None, shown), None);
    }

    #[test]
    fn an_idle_or_hidden_resident_waits_indefinitely() {
        let now = Instant::now();
        assert_eq!(wait_timeout(false, false, None, now), None);
        // Hidden never wakes for animation or repeat.
        assert_eq!(wait_timeout(false, true, Some(now + Duration::from_secs(5)), now), None);
        // Visible and idle: block on the descriptors, no 50 ms timer.
        assert_eq!(wait_timeout(true, false, None, now), None);
        assert_eq!(wait_timeout(true, true, None, now), Some(Duration::from_millis(16)));
        assert_eq!(wait_timeout(true, false, Some(now + Duration::from_secs(2)), now), Some(Duration::from_secs(2)));
        // The shorter of animation frame and repeat deadline.
        assert_eq!(wait_timeout(true, true, Some(now + Duration::from_millis(5)), now), Some(Duration::from_millis(5)));
    }
}
