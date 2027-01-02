// SPDX-License-Identifier: Apache-2.0
//! One window on Wayland, with its pixels in shared memory (`wl_shm`): no GL, so it is the same
//! on a machine without a graphics card (D07.4). It knows nothing of views: it says what came in
//! from the keyboard, the pointer and the compositor, and takes a picture.
use crate::raster::Canvas;
use kbvm::lookup::LookupTable;
use kbvm::{syms, GroupIndex, Keycode, Keysym, ModifierMask};
use std::fs::File;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};
use view_core::model::Key;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::{wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1};
use wayland_protocols::wp::fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

/// A scale of 1, in the unit of the fractional scale protocol.
const ONE: u32 = 120;
/// How many pictures may be with the compositor at once. A frame callback already paces the
/// ordinary case to one at a time; the limit is only there so that a compositor that does not
/// release old buffers cannot make the window grow without bound.
const MAX_BUSY: usize = 6;
/// The left button (linux/input-event-codes.h).
const BTN_LEFT: u32 = 0x110;
/// What a notch of a mouse wheel is in the unit of `wl_pointer.axis`. A finger goes further for
/// the same: it moves what is on the screen, and three rows are this many times higher.
const NOTCH: f64 = 15.0;
const FINGER: f64 = 5.0;

/// Whether the compositor has use for another picture: all submitted pictures have been shown
/// (D07.4: a window that is not shown gets no request for the next one, and its sources rest),
/// and it does not hold on to too many buffers.
fn ready(frames: usize, busy: usize) -> bool {
    frames == 0 && busy < MAX_BUSY
}

/// What came in, in its order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum In {
    /// `again`: the key is held down.
    Key { key: Key, ctrl: bool, shift: bool, again: bool },
    /// Where the pointer is, in points; `None` when it left the window.
    Pointer(Option<(f32, f32)>),
    /// The left button went down.
    Press,
    Wheel { down: bool },
    /// The size or the scale is another one: what is on the screen is not laid out for it.
    Resized,
    /// The compositor waits for a picture, though the size is the same.
    Redraw,
    Close,
}

/// A piece of memory that the compositor reads as well.
struct Memory {
    fd: OwnedFd,
    at: *mut u32,
    len: usize,
}

impl Memory {
    /// `len` pixels, all 0.
    fn new(len: usize) -> std::io::Result<Memory> {
        let bytes = len * 4;
        // SAFETY: a name that ends in 0 and flags; the result is checked before it is a file.
        let fd = unsafe { libc::memfd_create(c"view".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: a file descriptor of this function alone.
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(bytes as u64)?;
        let (prot, flags) = (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED);
        // SAFETY: a new mapping of the whole file, which is as long as that.
        let at = unsafe { libc::mmap(std::ptr::null_mut(), bytes, prot, flags, file.as_raw_fd(), 0) };
        if at == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Memory { fd: file.into(), at: at.cast(), len })
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the mapping of `new`, which lives as long as `self` and starts at a page; the
        // compositor only reads it.
        unsafe { std::slice::from_raw_parts_mut(self.at, self.len) }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: the mapping of `new`, and nothing borrows from it any more.
        unsafe { libc::munmap(self.at.cast(), self.len * 4) };
    }
}

struct Picture {
    id: usize,
    size: (u32, u32),
    memory: Memory,
    buffer: wl_buffer::WlBuffer,
    /// The compositor has it.
    busy: bool,
}

#[derive(Default)]
struct State {
    came: Vec<In>,
    /// The size in points, and what the next configure will make it.
    size: (u32, u32),
    next: (u32, u32),
    scale: u32,
    configured: bool,
    /// The compositor says that this is the window with the keyboard.
    active: bool,
    /// The callbacks of the pictures handed over whose presentation is still waited on, each
    /// with the number of its submission and when it was sent. Until they come, the model rests
    /// and no new picture is requested (D07.4): a hidden window gets no callback and no request.
    frames: Vec<(usize, Instant)>,
    /// The number of the last picture submitted, so each callback names its own picture.
    frame_id: usize,
    pictures: Vec<Picture>,
    keymap: Option<Result<LookupTable, String>>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    group: GroupIndex,
    mods: ModifierMask,
    /// How often a key that is held down comes again, and after how long.
    repeat: Option<(Duration, Duration)>,
    held: Option<(u32, Instant)>,
    pointer: Option<wl_pointer::WlPointer>,
    shapes: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    finger: bool,
    wheel: f64,
}

pub struct Window {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    viewport: Option<wp_viewport::WpViewport>,
    count: usize,
}

impl Window {
    /// Opens a window; it is on the screen with its first picture. `Err` is why there is none.
    pub fn open(app_id: &str, title: &str, size: (u32, u32)) -> Result<Window, String> {
        let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland session: {e}"))?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let missing = |e: wayland_client::globals::BindError| format!("the compositor is not one for this program: {e}");
        let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ()).map_err(missing)?;
        let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
        let shell: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ()).map_err(missing)?;
        let _seat: wl_seat::WlSeat = globals.bind(&qh, 5..=8, ()).map_err(missing)?;
        let mut state = State { size, scale: ONE, ..State::default() };
        state.shapes = globals.bind(&qh, 1..=1, ()).ok();
        // The seat says what it has, and then the keyboard which keys: no window whose keys do
        // nothing.
        for _ in 0..3 {
            queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        }
        if let Some(Err(why)) = &state.keymap {
            return Err(format!("the keyboard layout cannot be read: {why}"));
        }

        let surface = compositor.create_surface(&qh, ());
        // Both or neither: a picture with more pixels than points is told its size in points.
        let scales: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
        let ports: Option<wp_viewporter::WpViewporter> = globals.bind(&qh, 1..=1, ()).ok();
        let viewport = scales.zip(ports).map(|(scales, ports)| {
            scales.get_fractional_scale(&surface, &qh, ());
            ports.get_viewport(&surface, &qh, ())
        });
        let toplevel = shell.get_xdg_surface(&surface, &qh, ()).get_toplevel(&qh, ());
        toplevel.set_app_id(app_id.to_string());
        toplevel.set_title(title.to_string());
        surface.commit();
        while !state.configured {
            queue.blocking_dispatch(&mut state).map_err(|e| e.to_string())?;
        }
        Ok(Window { conn, queue, state, shm, surface, viewport, count: 0 })
    }

    /// Its size in points.
    pub fn size(&self) -> (f32, f32) {
        (self.state.size.0 as f32, self.state.size.1 as f32)
    }

    /// Whether the keyboard is in it.
    pub fn active(&self) -> bool {
        self.state.active
    }

    /// Pixels of a point.
    pub fn scale(&self) -> f32 {
        self.state.scale as f32 / ONE as f32
    }

    /// Whether the compositor has use for a picture now: it has shown the last one (its callback
    /// came), and does not hold on to too many.
    pub fn ready(&self) -> bool {
        self.state.ready()
    }

    /// Waits until something comes, `most` at the longest, and returns what came. `Err`: the
    /// session is over.
    pub fn wait(&mut self, most: Duration) -> Result<Vec<In>, String> {
        let gone = |e: &dyn std::fmt::Display| format!("the session is gone: {e}");
        let mut most = most;
        if let Some((_, at)) = self.state.held {
            most = most.min(at.saturating_duration_since(Instant::now()));
        }
        self.queue.dispatch_pending(&mut self.state).map_err(|e| gone(&e))?;
        let _ = self.conn.flush();
        if self.state.came.is_empty() {
            if let Some(reading) = self.queue.prepare_read() {
                let mut fd = libc::pollfd { fd: reading.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
                // SAFETY: one entry, of this function; a signal ends the wait, and that is all.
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
        if let (Some((code, at)), Some((every, _))) = (self.state.held, self.state.repeat) {
            if now >= at {
                // Of what a slow program missed nothing is made up for.
                self.state.held = Some((code, (at + every).max(now)));
                self.state.key(code, true);
            }
        }
        Ok(std::mem::take(&mut self.state.came))
    }

    /// Hands over a picture that `paint` draws.
    pub fn draw(&mut self, paint: impl FnOnce(&mut Canvas)) -> Result<(), String> {
        let qh = self.queue.handle();
        let (w, h) = self.state.size;
        let pixels = |points: u32| ((points * self.state.scale + ONE / 2) / ONE).max(1);
        let size = (pixels(w), pixels(h));
        // Those of another size go as soon as the compositor has let go of them.
        self.state.pictures.retain(|p| {
            let keep = p.busy || p.size == size;
            if !keep {
                p.buffer.destroy();
            }
            keep
        });
        let free = |p: &Picture| !p.busy && p.size == size;
        let at = match self.state.pictures.iter().position(free) {
            Some(at) => at,
            None => {
                let memory = Memory::new(size.0 as usize * size.1 as usize).map_err(|e| format!("no memory for the picture: {e}"))?;
                let [pw, ph] = [size.0, size.1].map(|n| n as i32);
                let pool = self.shm.create_pool(memory.fd.as_fd(), pw * ph * 4, &qh, ());
                self.count += 1;
                let buffer = pool.create_buffer(0, pw, ph, pw * 4, wl_shm::Format::Argb8888, &qh, self.count);
                pool.destroy();
                self.state.pictures.push(Picture { id: self.count, size, memory, buffer, busy: false });
                self.state.pictures.len() - 1
            }
        };
        let picture = &mut self.state.pictures[at];
        paint(&mut Canvas { px: picture.memory.pixels(), w: size.0 as usize, h: size.1 as usize });
        picture.busy = true;
        if let Some(viewport) = &self.viewport {
            viewport.set_destination(w as i32, h as i32);
        }
        self.surface.attach(Some(&picture.buffer), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.state.frame_id += 1;
        let id = self.state.frame_id;
        self.surface.frame(&qh, id);
        self.surface.commit();
        self.state.frames.push((id, Instant::now()));
        let _ = self.conn.flush();
        Ok(())
    }
}

/// Whether a state is among those of a configure: numbers of four bytes, one after the other.
fn says(states: &[u8], what: xdg_toplevel::State) -> bool {
    states.chunks_exact(4).any(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) == what as u32)
}

/// The key a keysym is for a view. A letter is what the layout makes of the key.
fn key_of(sym: Keysym, letter: Option<char>) -> Option<Key> {
    Some(match sym {
        syms::Return | syms::KP_Enter => Key::Enter,
        syms::Escape => Key::Esc,
        syms::Tab | syms::KP_Tab => Key::Tab,
        syms::ISO_Left_Tab => Key::BackTab,
        syms::BackSpace => Key::Backspace,
        syms::Up | syms::KP_Up => Key::Up,
        syms::Down | syms::KP_Down => Key::Down,
        syms::Left | syms::KP_Left => Key::Left,
        syms::Right | syms::KP_Right => Key::Right,
        syms::Prior | syms::KP_Prior => Key::PageUp,
        syms::Next | syms::KP_Next => Key::PageDown,
        syms::Home | syms::KP_Home => Key::Home,
        syms::End | syms::KP_End => Key::End,
        _ => Key::Char(letter.filter(|c| !c.is_control())?),
    })
}

impl State {
    /// Whether the compositor has use for another picture: all the ones handed over have been
    /// shown (D07.4: a window that is not shown gets no request for the next one, and its sources
    /// rest), and it does not hold on to too many buffers.
    fn ready(&self) -> bool {
        ready(self.frames.len(), self.pictures.iter().filter(|p| p.busy).count())
    }

    /// The callback of one submission came; another picture's callback does not count for it.
    fn frame_done(&mut self, id: usize) {
        self.frames.retain(|(n, _)| *n != id);
    }

    fn key(&mut self, code: u32, again: bool) {
        let Some(Ok(keymap)) = &self.keymap else { return };
        // Alt and a letter, or the key of the desktop and a letter, are no text and no key of a view.
        if self.mods.0 & (ModifierMask::ALT.0 | ModifierMask::MOD4.0) != 0 {
            return;
        }
        let (ctrl, shift) = (self.mods.0 & ModifierMask::CONTROL.0 != 0, self.mods.0 & ModifierMask::SHIFT.0 != 0);
        let found = keymap.lookup(self.group, self.mods, Keycode::from_evdev(code)).with_ctrl_transform(false);
        for sym in found {
            if let Some(key) = key_of(sym.keysym(), sym.char()) {
                let key = if key == Key::Tab && shift { Key::BackTab } else { key };
                self.came.push(In::Key { key, ctrl, shift, again });
            }
        }
    }

    /// A scale the compositor asks for: only a new one changes how the view is laid out.
    fn preferred_scale(&mut self, scale: u32) {
        let scale = scale.max(1);
        if scale != self.scale {
            self.scale = scale;
            self.came.push(In::Resized);
        }
    }

    fn turn(&mut self, by: f64) {
        self.wheel += by;
        let notch = if self.finger { NOTCH * FINGER } else { NOTCH };
        while self.wheel.abs() >= notch {
            self.came.push(In::Wheel { down: self.wheel > 0.0 });
            self.wheel -= notch.copysign(self.wheel);
        }
    }
}

/// The table of the keys from the file the compositor gives.
fn read_keymap(fd: OwnedFd, size: u32) -> Result<LookupTable, String> {
    let mut text = vec![0; size as usize];
    // Not from where the file stands: all who have it share that.
    File::from(fd).read_exact_at(&mut text, 0).map_err(|e| e.to_string())?;
    while text.last() == Some(&0) {
        text.pop();
    }
    let keymap = kbvm::xkb::Context::default().keymap_from_bytes(Vec::new(), None, &text).map_err(|e| e.to_string())?;
    Ok(keymap.to_builder().build_lookup_table())
}

macro_rules! on {
    ($($of:ty, $with:ty: |$state:ident, $on:ident, $event:ident, $data:ident, $qh:ident| $do:block)*) => {$(
        impl Dispatch<$of, $with> for State {
            fn event($state: &mut Self, $on: &$of, $event: <$of as wayland_client::Proxy>::Event, $data: &$with, _: &Connection, $qh: &QueueHandle<Self>) $do
        }
    )*};
}

on! {
    wl_registry::WlRegistry, GlobalListContents: |_s, _on, _event, _data, _qh| {}
    wl_callback::WlCallback, usize: |state, _on, _event, id, _qh| { state.frame_done(*id); }
    wl_buffer::WlBuffer, usize: |state, _on, event, id, _qh| {
        if let wl_buffer::Event::Release = event {
            state.pictures.iter_mut().filter(|p| p.id == *id).for_each(|p| p.busy = false);
        }
    }
    xdg_wm_base::XdgWmBase, (): |_s, base, event, _data, _qh| {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
    xdg_surface::XdgSurface, (): |state, surface, event, _data, _qh| {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            let size = (if state.next.0 > 0 { state.next.0 } else { state.size.0 }, if state.next.1 > 0 { state.next.1 } else { state.size.1 });
            state.came.push(if state.size == size { In::Redraw } else { In::Resized });
            state.size = size;
            state.configured = true;
        }
    }
    xdg_toplevel::XdgToplevel, (): |state, _on, event, _data, _qh| {
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                state.next = (width.max(0) as u32, height.max(0) as u32);
                state.active = says(&states, xdg_toplevel::State::Activated);
            }
            xdg_toplevel::Event::Close => state.came.push(In::Close),
            _ => {}
        }
    }
    wp_fractional_scale_v1::WpFractionalScaleV1, (): |state, _on, event, _data, _qh| {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.preferred_scale(scale);
        }
    }
    wl_seat::WlSeat, (): |state, seat, event, _data, qh| {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event {
            // One that comes back after all of its kind were gone is another object.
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
                    state.came.push(In::Pointer(None));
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
            wl_keyboard::Event::Leave { .. } => state.held = None,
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
            _ => {}
        }
    }
    wl_pointer::WlPointer, (): |state, pointer, event, _data, qh| {
        match event {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                if let Some(shapes) = &state.shapes {
                    let device = shapes.get_pointer(pointer, qh, ());
                    device.set_shape(serial, wp_cursor_shape_device_v1::Shape::Default);
                    device.destroy();
                }
                state.came.push(In::Pointer(Some((surface_x as f32, surface_y as f32))));
            }
            wl_pointer::Event::Leave { .. } => state.came.push(In::Pointer(None)),
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                state.came.push(In::Pointer(Some((surface_x as f32, surface_y as f32))));
            }
            wl_pointer::Event::Button { button: BTN_LEFT, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => {
                state.came.push(In::Press);
            }
            wl_pointer::Event::AxisSource { axis_source } => {
                state.finger = matches!(axis_source, WEnum::Value(wl_pointer::AxisSource::Finger | wl_pointer::AxisSource::Continuous));
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(wl_pointer::Axis::VerticalScroll), value, .. } => state.turn(value),
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wp_viewporter::WpViewporter);
delegate_noop!(State: ignore wp_viewport::WpViewport);
delegate_noop!(State: ignore wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
delegate_noop!(State: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(State: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = r#"xkb_keymap {
        xkb_keycodes { <TAB> = 23; <RET> = 36; <C> = 54; <LFSH> = 50; <UP> = 111; };
        xkb_types { virtual_modifiers Alt; type "TWO_LEVEL" { modifiers = Shift; map[Shift] = Level2; }; type "ONE_LEVEL" { modifiers = none; }; };
        xkb_compat { interpret Any + Any { action = NoAction(); }; };
        xkb_symbols {
            key <TAB> { type = "TWO_LEVEL", [ Tab, ISO_Left_Tab ] };
            key <RET> { type = "ONE_LEVEL", [ Return ] };
            key <C> { type = "TWO_LEVEL", [ c, C ] };
            key <LFSH> { type = "ONE_LEVEL", [ Shift_L ] };
            key <UP> { type = "ONE_LEVEL", [ Up ] };
        };
    };"#;

    /// What a key (the code of the kernel) with modifiers comes to.
    fn pressed(code: u32, mods: ModifierMask) -> Vec<In> {
        let mut memory = Memory::new(MAP.len().div_ceil(4) + 1).unwrap();
        for (px, four) in memory.pixels().iter_mut().zip(MAP.as_bytes().chunks(4)) {
            let mut bytes = [0; 4];
            bytes[..four.len()].copy_from_slice(four);
            *px = u32::from_ne_bytes(bytes);
        }
        let keymap = read_keymap(memory.fd.try_clone().unwrap(), MAP.len() as u32 + 1);
        assert!(keymap.is_ok());
        let mut state = State { keymap: Some(keymap), mods, ..State::default() };
        state.key(code, false);
        state.came
    }

    #[test]
    fn keys_as_the_layout_has_them() {
        let key = |key, ctrl, shift| vec![In::Key { key, ctrl, shift, again: false }];
        let none = ModifierMask(0);
        assert_eq!(pressed(46, none), key(Key::Char('c'), false, false));
        assert_eq!(pressed(46, ModifierMask::SHIFT), key(Key::Char('C'), false, true));
        // Ctrl-c is the letter and Ctrl, not the control character.
        assert_eq!(pressed(46, ModifierMask::CONTROL), key(Key::Char('c'), true, false));
        assert_eq!(pressed(15, ModifierMask::SHIFT), key(Key::BackTab, false, true));
        assert_eq!(pressed(28, none), key(Key::Enter, false, false));
        assert_eq!(pressed(103, none), key(Key::Up, false, false));
        // Alt and the key of the desktop make it none of ours; nor is a bare Shift, or a key
        // that is not on the map.
        for (code, mods) in [(46, ModifierMask::ALT), (28, ModifierMask::MOD4), (42, none), (99, none)] {
            assert_eq!(pressed(code, mods), []);
        }
    }

    #[test]
    fn a_wheel_and_a_finger_turn() {
        let mut state = State::default();
        state.turn(NOTCH * 2.0);
        state.turn(-NOTCH);
        assert_eq!(state.came, [In::Wheel { down: true }, In::Wheel { down: true }, In::Wheel { down: false }]);
        state.came.clear();
        state.finger = true;
        (0..10).for_each(|_| state.turn(NOTCH));
        assert_eq!(state.came.len(), 2);
    }

    #[test]
    fn a_keymap_that_is_none_is_refused() {
        let memory = Memory::new(4).unwrap();
        assert!(read_keymap(memory.fd.try_clone().unwrap(), 16).is_err());
        assert!(read_keymap(memory.fd.try_clone().unwrap(), 17).is_err());
    }

    #[test]
    fn a_window_without_a_callback_rests() {
        // A hidden window gets no frame callback; time passing does not make it advance.
        assert!(!ready(1, 0));
        assert!(!ready(3, 0));
        let old = Instant::now() - Duration::from_secs(60);
        let mut state = State { frames: vec![(1, old)], ..State::default() };
        assert!(!state.ready());
        state.frame_done(1);
        assert!(state.ready());
        // The number of pictures with the compositor stays bounded even once it has released all callbacks.
        assert!(!ready(0, MAX_BUSY));
        assert!(ready(0, MAX_BUSY - 1));
    }

    #[test]
    fn an_older_callback_does_not_clear_a_later_picture() {
        let now = Instant::now();
        // Submission 1 is still outstanding when submission 2 is sent; 1's callback arrives last.
        let mut state = State { frames: vec![(1, now - Duration::from_secs(2)), (2, now)], ..State::default() };
        assert!(!state.ready());
        state.frame_done(1);
        assert_eq!(state.frames.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [2]);
        assert!(!state.ready(), "the newer picture is still waiting for its own callback");
        state.frame_done(2);
        assert!(state.ready());
        // The other arrival order, and an id that belongs to no pending picture.
        let mut state = State { frames: vec![(1, now), (2, now)], ..State::default() };
        state.frame_done(3);
        assert_eq!(state.frames.len(), 2);
        state.frame_done(2);
        assert!(!state.ready());
        state.frame_done(1);
        assert!(state.ready());
    }

    #[test]
    fn a_scale_that_did_not_change_is_no_resize() {
        let mut state = State { scale: ONE, ..State::default() };
        state.preferred_scale(ONE);
        assert_eq!(state.came, []);
        assert_eq!(state.scale, ONE);
        state.preferred_scale(ONE * 3 / 2);
        assert_eq!(state.came, [In::Resized]);
        assert_eq!(state.scale, ONE * 3 / 2);
    }
}
