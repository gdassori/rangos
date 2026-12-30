//! The Wayland side of the surface skin: one `wlr-layer-shell` surface on the overlay layer,
//! with exclusive keyboard focus and one software `wl_shm` buffer recycled between frames.
use crate::state::Key;
use crate::surface::{key_of, paint::Canvas, CARD_W, MARGIN};
use kbvm::lookup::LookupTable;
use kbvm::{GroupIndex, Keycode, ModifierMask};
use std::fs::File;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

/// What came from the compositor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Key(Key),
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
    group: GroupIndex,
    mods: ModifierMask,
}

pub struct Surface {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    _layer: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
}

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
    /// Maps the layer surface and returns once its first frame is committed and flushed.
    pub fn open(namespace: &str) -> Result<Surface, String> {
        let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland session: {e}"))?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let missing = |e: wayland_client::globals::BindError| format!("the compositor is not one for this program: {e}");
        let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ()).map_err(missing)?;
        let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
        let shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals.bind(&qh, 1..=5, ()).map_err(missing)?;
        let _seat: wl_seat::WlSeat = globals.bind(&qh, 5..=8, ()).map_err(missing)?;
        let mut state = State { size: (CARD_W as u32 + 2 * MARGIN as u32, 580), ..State::default() };
        for _ in 0..3 {
            queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        }
        if let Some(Err(why)) = &state.keymap {
            return Err(format!("the keyboard layout cannot be read: {why}"));
        }
        let surface = compositor.create_surface(&qh, ());
        let layer = shell.get_layer_surface(&surface, None, zwlr_layer_shell_v1::Layer::Overlay, namespace.to_string(), &qh, ());
        layer.set_size(state.size.0, state.size.1);
        layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive);
        // The initial commit, without a buffer, asks the compositor for a configure.
        surface.commit();
        while !state.configured {
            queue.blocking_dispatch(&mut state).map_err(|e| e.to_string())?;
        }
        Ok(Surface { conn, queue, state, shm, surface, _layer: layer })
    }

    /// Waits for input or a frame callback, at most `most`, and returns what came.
    pub fn wait(&mut self, most: Duration) -> Result<Vec<Event>, String> {
        let gone = |e: &dyn std::fmt::Display| format!("the session is gone: {e}");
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
        Ok(std::mem::take(&mut self.state.came))
    }

    /// Paints `canvas` into a `wl_shm` buffer and commits it. Returns how long this took.
    pub fn draw(&mut self, canvas: &Canvas) -> Duration {
        let started = Instant::now();
        let qh = self.queue.handle();
        let size = self.state.size;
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
        self.surface.attach(Some(&picture.buffer), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.surface.frame(&qh, ());
        self.surface.commit();
        self.state.waiting = true;
        let _ = self.conn.flush();
        started.elapsed()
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
            if let Some(key) = key_of(sym.keysym(), sym.char(), ctrl, shift) {
                let key = if alt && key == Key::Enter { Key::AltEnter } else { key };
                self.came.push(Event::Key(key));
                // One key event is enough for one row; do not repeat it from the modifier lookup.
                let _ = again;
                break;
            }
        }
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
            zwlr_layer_surface_v1::Event::Closed => state.came.push(Event::Redraw),
            _ => {}
        }
    }
    wl_seat::WlSeat, (): |state, seat, event, _data, qh| {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event {
            match (has.contains(wl_seat::Capability::Keyboard), &state.keyboard) {
                (true, None) => state.keyboard = Some(seat.get_keyboard(qh, ())),
                (false, Some(keyboard)) => {
                    keyboard.release();
                    state.keyboard = None;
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
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => state.key(key, false),
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                state.group = GroupIndex(group);
                state.mods = ModifierMask(mods_depressed | mods_latched | mods_locked);
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
