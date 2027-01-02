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

/// The surface skin's process: the Wayland surface, the core's state, the palette, the fonts.
struct Shell {
    surface: Option<wayland::Surface>,
    palette: Palette,
    fonts: font::Fonts,
    st: State,
    status: String,
    shown_at: Instant,
    from_row: f32,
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
            key_to_frame: None,
        };
        if show {
            shell.show(err)?;
        }
        Ok(shell)
    }

    fn size_and_input(&self) -> ((u32, u32), (i32, i32, i32, i32)) {
        let rows = self.st.rows.len().clamp(1, 9);
        let size = paint::surface_size(self.palette.scale, !self.status.is_empty());
        let s = self.palette.scale.max(0.5);
        let input = ((MARGIN as f32 * s).round() as i32, (MARGIN as f32 * s).round() as i32,
            (CARD_W as f32 * s).round() as i32, paint::card_h(rows, self.palette.scale).round() as i32);
        (size, input)
    }

    fn draw(&mut self, from_key: bool, err: &mut dyn Write) {
        let Some(surface) = self.surface.as_mut() else { return };
        let (motion, _) = motion_at(self.shown_at, self.from_row, self.st.selected, self.palette.motion_ms, Instant::now());
        let (w, h) = surface.size();
        let mut c = Canvas::new(w as usize, h as usize);
        paint::frame(&mut c, &self.st, &self.palette, &self.fonts, motion, &self.status);
        let took = surface.draw(&c);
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
        let (size, input) = self.size_and_input();
        self.surface = Some(wayland::Surface::open(&format!("{PRODUCT_ID}.launcher"), size, input)?);
        self.shown_at = Instant::now();
        self.from_row = self.st.selected as f32;
        self.draw(false, err);
        Ok(())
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
                match step {
                    Step::Quit => {
                        if let Some((at, _)) = self.key_to_frame.take() {
                            let _ = writeln!(err, "surface: key_to_frame_us={}", at.elapsed().as_micros());
                        }
                        self.hide();
                        return false;
                    }
                    Step::Run(request) => {
                        let launch = |e: &mut dyn Write| {
                            session::record(setup, &request);
                            if let Err(why) = window::terminal(setup, &request) {
                                let _ = writeln!(e, "rang launcher: {why}");
                            }
                        };
                        launch(err);
                        self.hide();
                        return false;
                    }
                    Step::Open(request) => {
                        session::record(setup, &request);
                        if let Err(why) = window::detached(setup, &request.argv) {
                            let _ = writeln!(err, "rang launcher: {why}");
                        }
                        self.hide();
                        return false;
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
                                return false;
                            }
                            _ => {}
                        }
                    }
                    _ => {}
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
                let step = self.st.key(Key::Enter, Some(loaded));
                if matches!(step, Step::Quit) {
                    self.hide();
                    return false;
                }
                self.draw(false, err);
                true
            }
            Event::Pointer(_) | Event::Redraw => {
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
    match word.as_str() {
        "show" if shell.is_none() => match Shell::open(true, err) {
            Ok(s) => {
                *shell = Some(s);
                String::new()
            }
            Err(why) => format!("cannot open its surface: {why}\n"),
        },
        "show" => match shell.as_mut().unwrap().show(err) {
            Ok(()) => String::new(),
            Err(why) => format!("cannot show its surface: {why}\n"),
        },
        "hide" => {
            if let Some(s) = shell.as_mut() {
                s.hide();
            }
            String::new()
        }
        "toggle" => {
            if shell.is_some() {
                shell.as_mut().unwrap().hide();
                String::new()
            } else {
                match Shell::open(true, err) {
                    Ok(s) => {
                        *shell = Some(s);
                        String::new()
                    }
                    Err(why) => format!("cannot open its surface: {why}\n"),
                }
            }
        }
        word => format!("the words are {} (got {word})\n", resident::WORDS.join(", ")),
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
    loop {
        let animating = shell.as_ref().is_some_and(|s| s.next_frame().is_some());
        let wait = if animating { Duration::from_millis(16) } else { Duration::from_millis(50) };
        // Wait on the Wayland connection itself: keys and frame callbacks wake this loop.
        let events = match shell.as_mut() {
            Some(s) => match s.surface.as_mut() {
                Some(w) => match w.wait(wait) {
                    Ok(e) => e,
                    Err(why) => {
                        let _ = writeln!(err, "rang launcher: {why}");
                        break;
                    }
                },
                None => {
                    std::thread::sleep(wait);
                    Vec::new()
                }
            },
            None => {
                std::thread::sleep(wait);
                Vec::new()
            }
        };
        let mut fds = [reading(place.listener.as_raw_fd()), reading(desktop.as_raw_fd())];
        if poll(&mut fds, 0) {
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
                        if s.surface.as_ref().is_some_and(|w| w.closed()) {
                            break;
                        }
                    }
                }
            }
        }
        if let Some(s) = shell.as_mut() {
            if s.surface.as_ref().is_some_and(|w| w.closed()) {
                break;
            }
            if events.is_empty() {
                s.draw(false, err);
            }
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
    let rows = st.rows.len().clamp(1, 9);
    let size = paint::surface_size(palette.scale, false);
    let s = palette.scale.max(0.5);
    let input = ((MARGIN as f32 * s).round() as i32, (MARGIN as f32 * s).round() as i32,
        (CARD_W as f32 * s).round() as i32, paint::card_h(rows, palette.scale).round() as i32);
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
