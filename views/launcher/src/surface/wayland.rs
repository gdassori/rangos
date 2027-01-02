//! The Wayland side of the surface skin: one `wlr-layer-shell` surface on the overlay layer,
//! with exclusive keyboard focus and software `wl_shm` buffers recycled between frames.
use crate::state::Key;
use crate::surface::{key_of, paint::Canvas, pastes};
use kbvm::lookup::LookupTable;
use kbvm::{GroupIndex, Keycode, ModifierMask};
use std::fs::File;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const BTN_LEFT: u32 = 0x110;

/// What came from the compositor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// The keys of a terminal for it: the clipboard, or what was selected last.
    Paste { primary: bool },
    Key(Key),
    /// A pointer position in points of the surface; `None` when it left.
    Pointer(Option<(f32, f32)>),
    Press,
    Wheel { down: bool },
    Redraw,
}

struct Memory {
    _fd: OwnedFd,
    at: *mut u32,
    len: usize,
}

impl Memory {
    fn new(len: usize) -> std::io::Result<Memory> {
        let bytes = len * 4;
        // SAFETY: a memfd name ending in 0, with close-on-exec.
        let fd = unsafe { libc::memfd_create(c"launcher".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the descriptor returned by this call alone.
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(bytes as u64)?;
        // SAFETY: a fresh mapping of the whole shared file, which outlives the mapping.
        let at = unsafe { libc::mmap(std::ptr::null_mut(), bytes, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, file.as_raw_fd(), 0) };
        if at == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Memory { _fd: file.into(), at: at.cast(), len })
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the mapping made in `new`, which lives as long as `self`; the compositor reads it.
        unsafe { std::slice::from_raw_parts_mut(self.at, self.len) }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `new`, with no borrows left.
        unsafe { libc::munmap(self.at.cast(), self.len * 4) };
    }
}

struct Picture {
    id: usize,
    size: (u32, u32),
    memory: Memory,
    buffer: wl_buffer::WlBuffer,
    busy: bool,
}

#[derive(Default)]
struct State {
    came: Vec<Event>,
    size: (u32, u32),
    configured: bool,
    waiting: bool,
    pictures: Vec<Picture>,
    count: usize,
    keymap: Option<Result<LookupTable, String>>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    group: GroupIndex,
    mods: ModifierMask,
    repeat: Option<(Duration, Duration)>,
    held: Option<(u32, Instant)>,
    wheel: f64,
    closed: bool,
}

pub struct Surface {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    shm: wl_shm::WlShm,
    compositor: wl_compositor::WlCompositor,
    surface: wl_surface::WlSurface,
    layer: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
    /// Shows a picture of more pixels than the surface has points: one of theirs for each of the screen.
    viewport: Option<wp_viewport::WpViewport>,
    input: Vec<Region>,
}

/// Left, top, width and height of a part of the surface that takes the pointer.
type Region = (i32, i32, i32, i32);

fn read_keymap(fd: OwnedFd, size: u32) -> Result<LookupTable, String> {
    let mut text = vec![0; size as usize];
    File::from(fd).read_exact_at(&mut text, 0).map_err(|e| e.to_string())?;
    while text.last() == Some(&0) {
        text.pop();
    }
    let map = kbvm::xkb::Context::default().keymap_from_bytes(Vec::new(), None, &text).map_err(|e| e.to_string())?;
    Ok(map.to_builder().build_lookup_table())
}

impl Surface {
    /// Maps the layer surface on the overlay layer, with exclusive keyboard focus, and returns
    /// once the compositor has configured it. It is `width` points wide, in the middle of the
    /// screen, and as high as the screen; it takes no click before `set_input`.
    pub fn open(namespace: &str, width: u32) -> Result<Surface, String> {
        let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland session: {e}"))?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let missing = |e: wayland_client::globals::BindError| format!("the compositor is not one for this program: {e}");
        let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ()).map_err(missing)?;
        let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
        let shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals.bind(&qh, 1..=5, ()).map_err(missing)?;
        let _seat: wl_seat::WlSeat = globals.bind(&qh, 5..=8, ()).map_err(missing)?;
        let ports: Option<wp_viewporter::WpViewporter> = globals.bind(&qh, 1..=1, ()).ok();
        let mut state = State { size: (width, 1), ..State::default() };
        for _ in 0..3 {
            queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        }
        if let Some(Err(why)) = &state.keymap {
            return Err(format!("the keyboard layout cannot be read: {why}"));
        }
        let surface = compositor.create_surface(&qh, ());
        let region = compositor.create_region(&qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        let viewport = ports.map(|ports| ports.get_viewport(&surface, &qh, ()));
        let layer = shell.get_layer_surface(&surface, None, zwlr_layer_shell_v1::Layer::Overlay, namespace.to_string(), &qh, ());
        layer.set_size(width, 0);
        layer.set_anchor(zwlr_layer_surface_v1::Anchor::Top | zwlr_layer_surface_v1::Anchor::Bottom);
        layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive);
        // The initial commit, without a buffer, asks the compositor for a configure.
        surface.commit();
        while !state.configured {
            queue.blocking_dispatch(&mut state).map_err(|e| e.to_string())?;
        }
        Ok(Surface { conn, queue, state, shm, compositor, surface, layer, viewport, input: Vec::new() })
    }

    /// The Wayland connection's descriptor, so the resident can wait on it together with
    /// its socket and the desktop connection in one `poll`, without a timer.
    pub fn poll_fd(&self) -> std::os::fd::RawFd {
        self.conn.as_fd().as_raw_fd()
    }

    /// When a held key repeats next, if the keyboard repeats it.
    pub fn repeat_due(&self) -> Option<Instant> {
        match (self.state.held, self.state.repeat) {
            (Some((_, at)), Some(_)) => Some(at),
            _ => None,
        }
    }

    /// Makes the accepting input region follow the card (F173): the compositor only sends
    /// pointer events inside it. It is applied by the surface's next commit (`draw`).
    pub fn set_input(&mut self, input: &[Region]) {
        if input == self.input.as_slice() {
            return;
        }
        let qh = self.queue.handle();
        let region = self.compositor.create_region(&qh, ());
        for (x, y, w, h) in input {
            region.add(*x, *y, *w, *h);
        }
        self.surface.set_input_region(Some(&region));
        region.destroy();
        self.input = input.to_vec();
    }

    /// Waits for input or a frame callback, at most `most`, and returns what came.
    pub fn wait(&mut self, most: Duration) -> Result<Vec<Event>, String> {
        let gone = |e: &dyn std::fmt::Display| format!("the session is gone: {e}");
        let mut most = most;
        if let (Some((_, at)), Some((_every, _))) = (self.state.held, self.state.repeat) {
            most = most.min(at.saturating_duration_since(Instant::now()));
        }
        self.queue.dispatch_pending(&mut self.state).map_err(|e| gone(&e))?;
        let _ = self.conn.flush();
        if self.state.came.is_empty() {
            if let Some(reading) = self.queue.prepare_read() {
                let mut fd = libc::pollfd { fd: reading.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
                // SAFETY: one descriptor of this call; a signal ends the wait, and nothing else.
                let n = unsafe { libc::poll(&mut fd, 1, most.as_millis() as i32 + 1) };
                if n > 0 {
                    match reading.read() {
                        Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(e) => return Err(gone(&e)),
                        Ok(_) => {}
                    }
                }
            }
            self.queue.dispatch_pending(&mut self.state).map_err(|e| gone(&e))?;
        }
        let now = Instant::now();
        if let (Some((code, at)), Some((_every, _))) = (self.state.held, self.state.repeat) {
            if now >= at {
                self.state.held = Some((code, (at + _every).max(now)));
                self.state.key(code, true);
            }
        }
        Ok(std::mem::take(&mut self.state.came))
    }

    /// Paints `canvas` into a `wl_shm` buffer and commits it. Returns how long this took.
    pub fn draw(&mut self, canvas: &Canvas) -> Duration {
        let started = Instant::now();
        let qh = self.queue.handle();
        let size = (canvas.w as u32, canvas.h as u32);
        self.state.pictures.retain(|p| {
            let keep = p.busy || p.size == size;
            if !keep {
                p.buffer.destroy();
            }
            keep
        });
        let free = self.state.pictures.iter().position(|p| !p.busy && p.size == size);
        let at = match free {
            Some(at) => at,
            None if self.state.pictures.len() >= 3 => {
                // Bound the shm memory: three buffers of one size, reused in turn.
                let oldest = self.state.pictures.iter().position(|p| p.size == size).unwrap_or(0);
                self.state.pictures[oldest].busy = false;
                oldest
            }
            None => {
                let memory = Memory::new(size.0 as usize * size.1 as usize).expect("shm memory");
                let [pw, ph] = [size.0 as i32, size.1 as i32];
                let pool = self.shm.create_pool(memory._fd.as_fd(), pw * ph * 4, &qh, ());
                self.state.count += 1;
                let buffer = pool.create_buffer(0, pw, ph, pw * 4, wl_shm::Format::Argb8888, &qh, self.state.count);
                pool.destroy();
                self.state.pictures.push(Picture { id: self.state.count, size, memory, buffer, busy: false });
                self.state.pictures.len() - 1
            }
        };
        let picture = &mut self.state.pictures[at];
        assert_eq!(canvas.px.len(), picture.memory.len);
        picture.memory.pixels().copy_from_slice(&canvas.px);
        picture.busy = true;
        if let Some(viewport) = &self.viewport {
            viewport.set_destination(self.state.size.0 as i32, self.state.size.1 as i32);
        }
        self.surface.attach(Some(&picture.buffer), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.surface.frame(&qh, ());
        self.surface.commit();
        self.state.waiting = true;
        let _ = self.conn.flush();
        started.elapsed()
    }

    /// The size of the surface in points.
    pub fn size(&self) -> (u32, u32) {
        self.state.size
    }

    /// The pixels to draw for each point when the screen has `scale` of them: one, where the
    /// compositor cannot show a picture of another size.
    pub fn scale(&self, scale: f32) -> f32 {
        if self.viewport.is_some() { scale } else { 1.0 }
    }

    /// Destroys the layer surface and its shm buffers. Hidden is ended, not kept: sway always
    /// gives an exclusive layer surface the keyboard when it is created anew, even over a
    /// fullscreen window (D08.10, "Where it runs").
    pub fn close(mut self) {
        for p in self.state.pictures.drain(..) {
            p.buffer.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.layer.destroy();
        self.surface.destroy();
    }

    /// Whether the compositor closed the layer surface.
    pub fn closed(&self) -> bool {
        self.state.closed
    }
}

/// The key a compositor key event gives after Alt (F173): Alt+Enter is the terminal action,
/// Alt+Esc hides, Alt+1..9 picks that row (not the digit as text), and every other Alt
/// combination does nothing here.
fn alt_key(key: Key, alt: bool) -> Option<Key> {
    if !alt {
        return Some(key);
    }
    match key {
        Key::Enter => Some(Key::AltEnter),
        Key::Esc => Some(Key::Esc),
        Key::Char(c @ '1'..='9') => Some(Key::Pick(c as usize - '1' as usize)),
        _ => None,
    }
}

impl State {
    fn key(&mut self, code: u32, again: bool) {
        let Some(Ok(keymap)) = &self.keymap else { return };
        if self.mods.0 & ModifierMask::MOD4.0 != 0 {
            return;
        }
        let ctrl = self.mods.0 & ModifierMask::CONTROL.0 != 0;
        let shift = self.mods.0 & ModifierMask::SHIFT.0 != 0;
        let alt = self.mods.0 & ModifierMask::ALT.0 != 0;
        for sym in keymap.lookup(self.group, self.mods, Keycode::from_evdev(code)).with_ctrl_transform(false) {
            if let Some(primary) = pastes(sym.keysym(), sym.char(), ctrl, shift) {
                self.came.push(Event::Paste { primary });
                break;
            }
            if let Some(key) = key_of(sym.keysym(), sym.char(), ctrl, shift).and_then(|key| alt_key(key, alt)) {
                self.came.push(Event::Key(key));
                break;
            }
        }
        let _ = again;
    }
}

macro_rules! on {
    ($($of:ty, $with:ty: |$state:ident, $on:ident, $event:ident, $data:ident, $qh:ident| $do:block)*) => {$(
        impl Dispatch<$of, $with> for State {
            fn event($state: &mut Self, $on: &$of, $event: <$of as wayland_client::Proxy>::Event, $data: &$with, _: &Connection, $qh: &QueueHandle<Self>) $do
        }
    )*};
}

on! {
    wl_registry::WlRegistry, wayland_client::globals::GlobalListContents: |_s, _on, _event, _data, _qh| {}
    wl_callback::WlCallback, (): |state, _on, _event, _data, _qh| { state.waiting = false; }
    wl_buffer::WlBuffer, usize: |state, _on, event, id, _qh| {
        if let wl_buffer::Event::Release = event {
            state.pictures.iter_mut().filter(|p| p.id == *id).for_each(|p| p.busy = false);
        }
    }
    zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, (): |state, layer, event, _data, _qh| {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                layer.ack_configure(serial);
                state.size = (width.max(1), height.max(1));
                state.configured = true;
                state.came.push(Event::Redraw);
            }
            zwlr_layer_surface_v1::Event::Closed => {
                state.closed = true;
                state.came.push(Event::Redraw);
            }
            _ => {}
        }
    }
    wl_seat::WlSeat, (): |state, seat, event, _data, qh| {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event {
            match (has.contains(wl_seat::Capability::Keyboard), &state.keyboard) {
(true, None) => state.keyboard = Some(seat.get_keyboard(qh, ())),
                (false, Some(keyboard)) => {
                    keyboard.release();
                    (state.keyboard, state.held) = (None, None);
                }
                _ => {}
            }
            match (has.contains(wl_seat::Capability::Pointer), &state.pointer) {
                (true, None) => state.pointer = Some(seat.get_pointer(qh, ())),
                (false, Some(pointer)) => {
                    pointer.release();
                    state.pointer = None;
                }
                _ => {}
            }
        }
    }
    wl_keyboard::WlKeyboard, (): |state, _on, event, _data, _qh| {
        match event {
            wl_keyboard::Event::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } => {
                state.keymap = Some(read_keymap(fd, size));
            }
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => {
                let repeats = matches!(&state.keymap, Some(Ok(k)) if k.repeats(Keycode::from_evdev(key)));
                if repeats {
                    state.held = state.repeat.map(|(_, after)| (key, Instant::now() + after));
                }
                state.key(key, false);
            }
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Released), .. } => {
                state.held = state.held.filter(|(held, _)| *held != key);
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                state.group = GroupIndex(group);
                state.mods = ModifierMask(mods_depressed | mods_latched | mods_locked);
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.repeat = (rate > 0).then(|| (Duration::from_secs(1) / rate as u32, Duration::from_millis(delay.max(0) as u64)));
                state.held = None;
            }
            wl_keyboard::Event::Leave { .. } => state.held = None,
            _ => {}
        }
    }
    wl_pointer::WlPointer, (): |state, _on, event, _data, _qh| {
        match event {
            wl_pointer::Event::Enter { surface_x, surface_y, .. } => state.came.push(Event::Pointer(Some((surface_x as f32, surface_y as f32)))),
            wl_pointer::Event::Leave { .. } => state.came.push(Event::Pointer(None)),
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => state.came.push(Event::Pointer(Some((surface_x as f32, surface_y as f32)))),
            wl_pointer::Event::Button { button: BTN_LEFT, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => state.came.push(Event::Press),
            wl_pointer::Event::Axis { axis: WEnum::Value(wl_pointer::Axis::VerticalScroll), value, .. } => {
                state.wheel += value;
                while state.wheel.abs() >= 15.0 {
                    state.came.push(Event::Wheel { down: state.wheel > 0.0 });
                    state.wheel -= 15.0 * state.wheel.signum();
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
delegate_noop!(State: ignore wl_region::WlRegion);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wp_viewporter::WpViewporter);
delegate_noop!(State: ignore wp_viewport::WpViewport);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_digits_pick_rows_and_other_alt_keys_are_dropped() {
        for (c, row) in [('1', 0), ('2', 1), ('9', 8)] {
            assert_eq!(alt_key(Key::Char(c), true), Some(Key::Pick(row)), "Alt+{c}");
        }
        assert_eq!(alt_key(Key::Enter, true), Some(Key::AltEnter));
        assert_eq!(alt_key(Key::Esc, true), Some(Key::Esc));
        assert_eq!(alt_key(Key::Char('0'), true), None);
        assert_eq!(alt_key(Key::Char('a'), true), None);
        assert_eq!(alt_key(Key::Down, true), None);
        // Without Alt every key is unchanged.
        assert_eq!(alt_key(Key::Char('1'), false), Some(Key::Char('1')));
        assert_eq!(alt_key(Key::Enter, false), Some(Key::Enter));
        assert_eq!(alt_key(Key::Esc, false), Some(Key::Esc));
    }
}
