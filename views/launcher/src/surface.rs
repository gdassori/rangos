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
use crate::{ao, resident, session, window};
use paint::{Canvas, Motion};
use palette::Palette;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wayland::Event;

/// The card's width at scale 1 (D08.10, "Shape").
pub const CARD_W: i32 = 680;
/// Corner radius, hairline, row height and shadow room (D08.10).
pub const RADIUS: i32 = 14;
pub const HAIRLINE: i32 = 1;
pub const ROW_H: i32 = 42;
pub const MARGIN: i32 = 40;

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

/// The card rectangle (x, y, width, height) in surface pixels, as `paint::frame` draws it.
/// Rows are clamped to 9; a card with fewer than 6 rows keeps the 6-row minimum height.
fn card_layout(rows: usize, scale: f32, status: bool, surface_h: u32, rise: i32) -> (f32, f32, f32, f32) {
    let s = scale.max(0.5);
    let rows = rows.min(9);
    let height = paint::card_h(rows.max(6).min(9), scale);
    let status_h = if status { 34.0 * s } else { 0.0 };
    let x0 = MARGIN as f32 * s;
    let y0 = ((surface_h as f32 - height - 28.0 * s - status_h) / 2.0).max(MARGIN as f32 * s) + rise as f32 * s;
    (x0, y0, CARD_W as f32 * s, height)
}

/// The integer input region that follows the card (F173), widened outward to whole pixels.
fn input_rect(rows: usize, scale: f32, status: bool, surface_h: u32, rise: i32) -> (i32, i32, i32, i32) {
    let (x0, y0, w, h) = card_layout(rows, scale, status, surface_h, rise);
    let (x, y) = (x0.floor() as i32, y0.floor() as i32);
    let (x1, y1) = ((x0 + w).ceil() as i32, (y0 + h).ceil() as i32);
    (x, y, x1 - x, y1 - y)
}

/// The row under a pointer in surface pixels, or `None` outside the card and its rows.
fn row_at(point: (f32, f32), rows: usize, scale: f32, status: bool, surface_h: u32, rise: i32) -> Option<usize> {
    let rows = rows.min(9);
    if rows == 0 {
        return None;
    }
    let s = scale.max(0.5);
    let (x0, y0, w, h) = card_layout(rows, scale, status, surface_h, rise);
    let (x, y) = point;
    if x < x0 || x >= x0 + w || y < y0 || y >= y0 + h {
        return None;
    }
    let list_y = y0 + 70.0 * s + 8.0 * s;
    if y < list_y {
        return None;
    }
    let i = ((y - list_y) / (ROW_H as f32 * s)) as usize;
    (i < rows).then_some(i)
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
    Unknown,
}

fn action_for(word: &str, has_shell: bool, visible: bool) -> Act {
    match word {
        "show" if !has_shell => Act::Open,
        "show" => Act::Show,
        "hide" => Act::Hide,
        "toggle" if visible => Act::Hide,
        "toggle" if has_shell => Act::Show,
        "toggle" => Act::Open,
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

/// Bookkeeping at the top of the resident loop (F173): `settling` remembers that a previous
/// iteration had an animation pending. If it has settled since (the 16 ms timer expired before
/// the loop looked again), the settled frame must be painted once before blocking on fds;
/// otherwise the last intermediate opacity/rise/input region stays on screen (seen in CI as
/// light card #fafafa). Returns whether to paint the settled frame now.
fn settled_due(visible: bool, pending_now: bool, settling: &mut bool) -> bool {
    if !visible {
        *settling = false;
        return false;
    }
    if pending_now {
        *settling = true;
        return false;
    }
    let due = *settling;
    *settling = false;
    due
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
    /// Last pointer position in surface pixels, while it is inside the surface.
    pointer: Option<(f32, f32)>,
    /// Visible state changed (for example after a socket command refreshed the index) and
    /// has not been painted yet.
    dirty: bool,
    /// A key has arrived; draw at once, and record how long the frame took.
    key_to_frame: Option<(Instant, Duration)>,
}

impl Shell {
    fn open(show: bool, err: &mut dyn Write) -> Result<Shell, String> {
        let started = Instant::now();
        let setup = cli::Setup::standard();
        let loaded = setup.load();
        let palette = palette::configured();
        let fonts = font::Fonts::load(&palette::font_dir(), palette.scale)?;
        let mut st = State::default();
        st.home = true;
        st.refresh(Some(&loaded));
        let status = crate::status::line(&crate::status::Places::standard());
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
            key_to_frame: None,
        };
        if show {
            shell.show(err)?;
        }
        Ok(shell)
    }

    fn surface_size(&self) -> (u32, u32) {
        paint::surface_size(self.palette.scale, !self.status.is_empty())
    }

    fn draw(&mut self, from_key: bool, err: &mut dyn Write) {
        let Some(surface) = self.surface.as_mut() else { return };
        let (motion, _) = motion_at(self.shown_at, self.from_row, self.st.selected, self.palette.motion_ms, Instant::now());
        let (w, h) = surface.size();
        // Follow the card: rows and status set its height, the palette its scale, motion its rise.
        surface.set_input(input_rect(self.st.rows.len(), self.palette.scale, !self.status.is_empty(), h, motion.rise));
        let mut c = Canvas::new(w as usize, h as usize);
        paint::frame(&mut c, &self.st, &self.palette, &self.fonts, motion, &self.status);
        let took = surface.draw(&c);
        self.dirty = false;
        if from_key {
            if let Some((at, _)) = self.key_to_frame.take() {
                let _ = writeln!(err, "surface: key_to_frame_us={}", at.elapsed().as_micros());
            }
            let _ = took;
        }
    }

    /// Whether an animation frame is still due, and how long until it.
    fn next_frame(&self) -> Option<Duration> {
        let (_, pending) = motion_at(self.shown_at, self.from_row, self.st.selected, self.palette.motion_ms, Instant::now());
        if pending { Some(Duration::from_millis(16)) } else { None }
    }

    fn hide(&mut self) {
        if let Some(surface) = self.surface.take() {
            surface.close();
        }
    }

    /// The theme may have changed while hidden (`rang theme os-light`): read the configured
    /// palette anew for each show, as the foot-hosted skin does.
    fn refresh_palette(&mut self) {
        let palette = palette::configured();
        if palette.scale != self.palette.scale {
            if let Ok(fonts) = font::Fonts::load(&palette::font_dir(), palette.scale) {
                self.fonts = fonts;
            }
        }
        self.palette = palette;
    }

    fn show(&mut self, err: &mut dyn Write) -> Result<(), String> {
        self.refresh_palette();
        self.hide();
        let size = self.surface_size();
        self.shown_at = Instant::now();
        self.from_row = self.st.selected as f32;
        self.pointer = None;
        let (motion, _) = motion_at(self.shown_at, self.from_row, self.st.selected, self.palette.motion_ms, self.shown_at);
        let input = input_rect(self.st.rows.len(), self.palette.scale, !self.status.is_empty(), size.1, motion.rise);
        self.surface = Some(wayland::Surface::open(&format!("{PRODUCT_ID}.launcher"), size, input)?);
        self.draw(false, err);
        Ok(())
    }

    /// Takes a step returned by the core: launches, hides or stays. True if still shown.
    fn take_step(&mut self, step: Step, setup: &cli::Setup, loaded: &cli::Loaded, err: &mut dyn Write) -> bool {
        match step {
            Step::Quit => {
                self.hide();
                false
            }
            Step::Run(request) => {
                session::record(setup, &request);
                if let Err(why) = window::terminal(setup, &request) {
                    let _ = writeln!(err, "rang launcher: {why}");
                }
                self.hide();
                false
            }
            Step::Open(request) => {
                session::record(setup, &request);
                if let Err(why) = window::detached(setup, &request.argv) {
                    let _ = writeln!(err, "rang launcher: {why}");
                }
                self.hide();
                false
            }
            Step::Ask(then) => {
                let answer = ao::ask(&loaded.index, &then.words[0]);
                match self.st.answered(then, answer) {
                    Step::Run(request) | Step::Open(request) => {
                        session::record(setup, &request);
                        if let Err(why) = window::terminal(setup, &request) {
                            let _ = writeln!(err, "rang launcher: {why}");
                        }
                        self.hide();
                        false
                    }
                    _ => true,
                }
            }
            _ => true,
        }
    }

    /// One event from the compositor, plus whether the surface is still shown.
    fn event(&mut self, event: Event, setup: &cli::Setup, loaded: &cli::Loaded, err: &mut dyn Write) -> bool {
        match event {
            Event::Key(key) => {
                let at = Instant::now();
                let before = self.st.selected;
                self.key_to_frame = Some((at, Duration::ZERO));
                let step = self.st.key(key, Some(loaded));
                if self.st.selected != before {
                    self.from_row = before as f32;
                    self.shown_at = Instant::now() - Duration::from_millis(40);
                }
                if matches!(step, Step::Quit) {
                    if let Some((at, _)) = self.key_to_frame.take() {
                        let _ = writeln!(err, "surface: key_to_frame_us={}", at.elapsed().as_micros());
                    }
                }
                if !self.take_step(step, setup, loaded, err) {
                    return false;
                }
                self.draw(true, err);
                true
            }
            Event::Wheel { down } => {
                if down {
                    let _ = self.st.key(Key::Down, Some(loaded));
                } else {
                    let _ = self.st.key(Key::Up, Some(loaded));
                }
                self.draw(false, err);
                true
            }
            Event::Press => {
                let h = self.surface.as_ref().map_or(0, |s| s.size().1);
                let (motion, _) = motion_at(self.shown_at, self.from_row, self.st.selected, self.palette.motion_ms, Instant::now());
                let row = self.pointer.and_then(|point| {
                    row_at(point, self.st.rows.len(), self.palette.scale, !self.status.is_empty(), h, motion.rise)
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
                self.draw(false, err);
                true
            }
            Event::Pointer(pos) => {
                self.pointer = pos;
                self.draw(false, err);
                true
            }
            Event::Redraw => {
                self.draw(false, err);
                true
            }
        }
    }
}

/// Keys as the core's `State` takes them from the compositor's keyboard.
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

fn serve(caller: &mut UnixStream, shell: &mut Option<Shell>, _setup: &cli::Setup, _loaded: &cli::Loaded, err: &mut dyn Write) -> String {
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
        Act::Open => match Shell::open(true, err) {
            Ok(s) => {
                *shell = Some(s);
                String::new()
            }
            Err(why) => format!("cannot open its surface: {why}\n"),
        },
        Act::Show => match shell.as_mut().map(|s| s.show(err)) {
            Some(Ok(())) => String::new(),
            Some(Err(why)) => format!("cannot show its surface: {why}\n"),
            None => "cannot show its surface: no shell".to_string(),
        },
        Act::Hide => {
            if let Some(s) = shell.as_mut() {
                s.hide();
            }
            String::new()
        }
        Act::Unknown => format!("the words are {} (got {word})\n", resident::WORDS.join(", ")),
    }
}

/// `os-launcher --resident [--show]`, with the layer surface instead of foot.
pub fn resident_run(show: bool, err: &mut dyn Write) -> u8 {
    let started = runtime().and_then(|dir| {
        let display = std::env::var_os("WAYLAND_DISPLAY").ok_or("WAYLAND_DISPLAY is not set: this is no graphical session")?;
        let desktop = UnixStream::connect(dir.join(display)).map_err(|e| format!("the desktop does not answer: {e}"))?;
        Ok((listen(socket(&dir), Duration::from_secs(5))?, desktop))
    });
    let (place, desktop) = match started {
        Ok(s) => s,
        Err(why) => {
            let _ = writeln!(err, "rang launcher: {why}");
            return 1;
        }
    };
    let setup = cli::Setup::standard();
    let mut loaded = setup.load();
    let mut shell = match Shell::open(show, err) {
        Ok(s) => Some(s),
        Err(why) => {
            let _ = writeln!(err, "rang launcher: {why}");
            return 1;
        }
    };
    let mut settling = false;
    loop {
        let (visible, animating, repeat_due) = match shell.as_ref() {
            Some(s) => {
                let vis = s.surface.is_some();
                let anim = vis && s.next_frame().is_some();
                let rep = s.surface.as_ref().and_then(|w| w.repeat_due());
                (vis, anim, rep)
            }
            None => (false, false, None),
        };
        if settled_due(visible, animating, &mut settling) {
            if let Some(s) = shell.as_mut() {
                s.draw(false, err);
            }
        }
        let wait = wait_timeout(visible, animating, repeat_due, Instant::now());
        let mut fds = vec![reading(place.listener.as_raw_fd()), reading(desktop.as_raw_fd())];
        if let Some(fd) = shell.as_ref().and_then(|s| s.surface.as_ref()).map(|w| w.poll_fd()) {
            fds.push(reading(fd));
        }
        let timeout = wait.map_or(-1, |d| d.as_millis().min(i32::MAX as u128) as i32);
        poll(&mut fds, timeout);
        if fds[1].revents != 0 {
            break;
        }
        if fds[0].revents != 0 {
            if let Ok((mut caller, _)) = place.listener.accept() {
                let answer = serve(&mut caller, &mut shell, &setup, &loaded, err);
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
        if events.is_empty() {
            // Eventless wakes paint only for animation (including the settled final frame)
            // or a visible state refresh (F173); no idle repaint.
            let pending_now = s.next_frame().is_some();
            if s.surface.is_some() && idle_draw(animating, pending_now, s.dirty) {
                s.draw(false, err);
                settling = pending_now;
            }
        } else {
            s.dirty = false;
            let visible = events.into_iter().try_fold(true, |shown, event| Some(s.event(event, &setup, &loaded, err) && shown));
            if visible == Some(false) {
                // A launch or hide ended the surface; the core's box is fresh on the next show.
                s.st.reset(Some(&loaded));
            }
        }
    }
    0
}

/// Spike: the full card on a layer surface, with the keyboard; kept as an isolated entry point.
pub fn spike(err: &mut dyn Write) -> u8 {
    let started = Instant::now();
    let mut shell = match Shell::open(true, err) {
        Ok(s) => s,
        Err(why) => {
            let _ = writeln!(err, "rang launcher surface: {why}");
            return 1;
        }
    };
    shell.st.home = false;
    let _ = writeln!(err, "surface: pid={} rows={} start_to_frame_us={} bytes={} rss_kb={}",
        std::process::id(), shell.st.rows.len(), started.elapsed().as_micros(),
        std::fs::metadata("/proc/self/exe").map(|m| m.len()).unwrap_or(0), rss_kb());
    let setup = cli::Setup::standard();
    let loaded = setup.load();
    loop {
        let most = shell.next_frame().unwrap_or(Duration::from_millis(100));
        match shell.surface.as_mut().map(|s| s.wait(most)).unwrap_or(Ok(Vec::new())) {
            Ok(events) => {
                if events.is_empty() {
                    shell.draw(false, err);
                }
                for event in events {
                    if !shell.event(event, &setup, &loaded, err) {
                        return 0;
                    }
                }
            }
            Err(why) => {
                let _ = writeln!(err, "rang launcher surface: {why}");
                return 1;
            }
        }
    }
}

/// `rang launcher bench --show`: measures the key-to-first-frame latency of the surface skin
/// on a throwaway layer surface, in the session's own compositor.
pub fn bench_show(out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let started = Instant::now();
    let setup = cli::Setup::standard();
    let loaded = setup.load();
    let palette = palette::configured();
    let fonts = match font::Fonts::load(&palette::font_dir(), palette.scale) {
        Ok(f) => f,
        Err(why) => {
            let _ = writeln!(err, "rang launcher bench: {why}");
            return 1;
        }
    };
    let mut st = State::default();
    st.home = true;
    st.refresh(Some(&loaded));
    let size = paint::surface_size(palette.scale, false);
    let input = input_rect(st.rows.len(), palette.scale, false, size.1, 0);
    let mut surface = match wayland::Surface::open(&format!("{PRODUCT_ID}.launcher-bench"), size, input) {
        Ok(s) => s,
        Err(why) => {
            let _ = writeln!(err, "rang launcher bench: {why}");
            return 1;
        }
    };
    let (w, h) = surface.size();
    let frame = |st: &State| {
        let mut c = Canvas::new(w as usize, h as usize);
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
    }

    #[test]
    fn input_region_follows_the_card_geometry() {
        let h = paint::surface_size(1.0, false).1;
        // Fewer than six rows keep the six-row card height and sit lower than MARGIN.
        let few = input_rect(3, 1.0, false, h, 0);
        assert_eq!(few, (40, 103, 680, 378));
        assert_ne!(few, (40, 40, 680, paint::card_h(3, 1.0).round() as i32), "old fixed region");
        // Nine rows fill the surface: card at the top margin.
        assert_eq!(input_rect(9, 1.0, false, h, 0), (40, 40, 680, 504));
        // A rise moves the card and its input region together (8 px at the start of a show).
        assert_eq!(input_rect(3, 1.0, false, h, 8), (40, 111, 680, 378));
        // Scale 2 widens and moves it.
        let h2 = paint::surface_size(2.0, false).1;
        assert_eq!(input_rect(9, 2.0, false, h2, 0), (80, 80, 1360, 1008));
    }

    #[test]
    fn a_click_finds_the_row_under_the_pointer_and_does_nothing_outside() {
        let h = paint::surface_size(1.0, false).1;
        // rows=3: card y=103, list starts 103+78=181, each row 42 high.
        assert_eq!(row_at((100.0, 181.0), 3, 1.0, false, h, 0), Some(0));
        assert_eq!(row_at((100.0, 244.0), 3, 1.0, false, h, 0), Some(1));
        assert_eq!(row_at((100.0, 306.5), 3, 1.0, false, h, 0), Some(2));
        assert_eq!(row_at((100.0, 180.0), 3, 1.0, false, h, 0), None, "text field");
        assert_eq!(row_at((100.0, 307.0), 3, 1.0, false, h, 0), None, "below the rows");
        assert_eq!(row_at((39.0, 244.0), 3, 1.0, false, h, 0), None, "left of card");
        assert_eq!(row_at((720.0, 244.0), 3, 1.0, false, h, 0), None, "right of card");
        // No rows: no click target.
        assert_eq!(row_at((100.0, 244.0), 0, 1.0, false, h, 0), None);
        // Status line changes the surface height but the card stays where painted.
        let hs = paint::surface_size(1.0, true).1;
        assert_eq!(row_at((100.0, 244.0), 3, 1.0, true, hs, 0), Some(1));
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
        // Timer armed while pending; by the time the loop looks again motion_at reports settled
        // (next_frame None). The settling flag must remember the pending frame and paint the
        // settled one once, instead of blocking with the last intermediate frame on screen.
        let shown = Instant::now() - Duration::from_millis(200);
        let (_, was_animating) = motion_at(shown, 0.0, 1, 120, shown + Duration::from_millis(50));
        let (_, pending_now) = motion_at(shown, 0.0, 1, 120, Instant::now());
        assert!(was_animating && !pending_now);
        let mut settling = false;
        // Loop while the animation is still pending: arm the timer, no final paint yet.
        assert!(!settled_due(true, true, &mut settling));
        assert!(settling);
        // Loop after the deadline: pending_now is false, settling remembers -> paint final once.
        assert!(settled_due(true, false, &mut settling), "final settled frame missed");
        assert!(!settling);
        // Next loop truly idle: no draw, block forever.
        assert!(!settled_due(true, false, &mut settling));
        // Hidden clears any settling state.
        assert!(!settled_due(true, true, &mut settling));
        assert!(!settled_due(false, false, &mut settling));
        assert!(!settling);
        // idle_draw for eventless timer wake / dirty refresh / truly idle / still pending.
        assert!(idle_draw(true, false, false));
        assert!(idle_draw(false, true, false));
        assert!(idle_draw(false, false, true), "refreshed visible state not painted");
        assert!(!idle_draw(false, false, false));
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
