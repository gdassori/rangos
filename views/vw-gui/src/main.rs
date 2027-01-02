// SPDX-License-Identifier: Apache-2.0
//! `vw-gui <file.view | name>`: a view in a window of its own on the desktop (D07.4). The file,
//! the checks, the sources, the keys and the confirmations are those of `vw run`; here are the
//! window and how it looks.
//!
//! Exit codes as `vw run`: 0 normal quit, 1 the file failed `check`, 2 bad usage or file not
//! found, 3 no window, 4 view archived or unknown name, 130 `Ctrl-c`. Started without a terminal
//! (from the launcher) nobody reads that: then the view opens in a terminal window instead.
mod draw;
mod lively;
mod place;
mod raster;
mod window;

use std::io::IsTerminal;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use view_core::live::Live;
use view_core::model::{Key, Modal, Model, Quit};
use window::{In, Window};

const USAGE: &str = "usage: vw-gui <file.view | name>";
const FONTS: &str = "/usr/share/fonts/dejavu";
/// What the window asks to be; a tiling compositor gives it another size.
const SIZE: (u32, u32) = (960, 640);
/// How often what is on the screen is compared with the model.
const TICK: Duration = Duration::from_millis(100);
/// The same while tiles are on their way: the compositor asks for a picture 60 times a second or so.
const STEP: Duration = Duration::from_millis(4);

/// The view has been on the screen.
static SHOWN: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let target = match &args[..] {
        [flag] if flag == "-h" || flag == "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [target] | [_, target] if args.len() == 1 && !target.starts_with('-') || args[0] == "--" && args.len() == 2 => target.clone(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let told = std::panic::take_hook();
    let again = target.clone();
    std::panic::set_hook(Box::new(move |why| {
        told(why);
        if !SHOWN.load(Ordering::SeqCst) {
            in_terminal(&again);
        }
    }));
    match run(&target) {
        Ok(code) => ExitCode::from(code),
        Err(code) => {
            if !SHOWN.load(Ordering::SeqCst) {
                in_terminal(&target);
            }
            ExitCode::from(code)
        }
    }
}

/// The same view as text in a terminal window, in place of this program. Only where nobody has
/// read why there is no window of its own, and there is a desktop; it returns if there is none.
fn in_terminal(target: &str) {
    if std::io::stderr().is_terminal() || std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    let words = ["--", "/usr/libexec/os/os-launcher", "run", "--", "/usr/bin/vw", "run", "--", target];
    let e = Command::new("/usr/bin/foot").args(words).exec();
    eprintln!("vw-gui: foot: {e}");
}

/// The colours of the user's theme: `rang` owns that question (D08.10).
fn colours() -> draw::Colours {
    let out = Command::new("/usr/bin/rang").args(["theme", "--json"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let json = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    json.and_then(|j| draw::Colours::of_json(&j)).unwrap_or_else(draw::Colours::shipped)
}

/// `PRODUCT_ID.view.<name>`: what a rule of the compositor can name.
fn app_id(target: &str) -> String {
    let name = Path::new(target).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "-_".contains(c) { c } else { '-' }).collect();
    let id = view_core::open::product_id(Path::new("/")).unwrap_or_else(|| "os".into());
    format!("{id}.view.{name}")
}

/// `Err`: there was no view to show or no window to show it in, and the reason has been printed.
fn run(target: &str) -> Result<u8, u8> {
    let (mut model, mut live) = view_core::open::open_live("vw-gui", target)?;
    let no = |why: String| {
        eprintln!("vw-gui: {why}");
        3
    };
    let got = Arc::new(AtomicUsize::new(0));
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGHUP, signal_hook::consts::SIGINT] {
        let _ = signal_hook::flag::register_usize(sig, got.clone(), sig as usize);
    }
    let fonts = draw::fonts(Path::new(FONTS)).map_err(no)?;
    let title = view_core::sanitize::line(&model.view.title);
    let mut window = Window::open(&app_id(target), &title, SIZE).map_err(no)?;
    let mut ui = draw::Ui::new(fonts, colours());
    model.start(Instant::now());
    let code = show(&mut model, &mut live, &mut window, &mut ui, &got).map_err(no);
    // The commands still running get SIGTERM, then SIGKILL after 2 s.
    model.stop();
    code
}

/// Whether a key counts again while it is held down: one that moves or types does, one that
/// presses, answers or closes something does not.
fn repeats(model: &Model, key: Key, ctrl: bool) -> bool {
    match key {
        Key::Enter | Key::Esc => false,
        Key::Char(c) if ctrl => matches!(c, 'n' | 'p'),
        Key::Char(c) => (model.typing() && model.modal == Modal::None) || "jkhlHL".contains(c),
        _ => true,
    }
}

fn show(model: &mut Model, live: &mut Live, window: &mut Window, ui: &mut draw::Ui, got: &AtomicUsize) -> Result<u8, String> {
    let mut raster = raster::Raster::default();
    let mut last = vec![];
    // The compositor wants a picture whether it differs or not.
    let mut wanted = true;
    model.stands = true;
    loop {
        // The model moves on only with what is on the screen: a click is on the rows that were
        // there. A window that cannot be seen gets no `ready` for its last picture, so the sources
        // of its view rest until it is looked at again (D07.9).
        if window.ready() {
            let now = Instant::now();
            model.tick(now);
            live.look(model, now);
            let (size, scale) = (window.size(), window.scale());
            ui.active = window.active();
            let out = ui.frame(model, size, scale, now);
            raster.update(out.textures_delta);
            if wanted || out.shapes != last {
                last = out.shapes.clone();
                let triangles = ui.tessellate(out.shapes, scale);
                // What is not drawn on is clear: between the tiles one sees what is behind the window.
                window.draw(|to| raster.draw(to, egui::Color32::TRANSPARENT, &triangles, scale))?;
                SHOWN.store(true, Ordering::SeqCst);
                wanted = false;
            }
            model.obscured = draw::too_small(size);
        }
        match model.quit {
            Some(Quit::Normal) => return Ok(0),
            Some(Quit::Interrupted) => return Ok(130),
            None => {}
        }
        match got.load(Ordering::SeqCst) {
            0 => {}
            sig => return Ok(128 + sig as u8),
        }
        // What the sources say can wait for a tenth of a second; a tile on its way cannot.
        for came in window.wait(if ui.moves(Instant::now()) { STEP } else { TICK })? {
            let now = Instant::now();
            match came {
                // What is on the screen was laid out for another size: no key acts on it
                // (quitting apart) before the next picture.
                In::Resized => (model.obscured, wanted) = (true, true),
                In::Redraw => wanted = true,
                In::Key { key, ctrl, shift, again } => {
                    if !again && ui.key(model, key, ctrl) {
                        continue;
                    }
                    if !again || repeats(model, key, ctrl) {
                        model.handle(view_core::model::Event::Key { key, ctrl, shift }, now);
                    }
                }
                In::Pointer(at) => ui.pointer(at, now),
                In::Press => {
                    if let Some(ev) = ui.press(model, now) {
                        model.handle(ev, now);
                    }
                }
                In::Wheel { down } => ui.wheel(model, down).into_iter().for_each(|ev| model.handle(ev, now)),
                In::Close => model.quit = Some(Quit::Normal),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_that_is_held_down_answers_nothing() {
        let (view, _) = view_core::load("view \"V\"\nform f \"F\" -> true {a} confirm\n  field a \"A\"\n");
        let mut model = Model::new(view);
        model.obscured = false;
        let y = |m: &Model| repeats(m, Key::Char('y'), false);
        assert!(model.typing() && y(&model) && !repeats(&model, Key::Enter, false));
        model.handle(view_core::model::Event::key(Key::Enter), Instant::now());
        assert!(matches!(model.modal, Modal::Confirm { .. }) && !y(&model) && repeats(&model, Key::Down, false));
        assert!(!repeats(&model, Key::Esc, false) && !repeats(&model, Key::Char('c'), true));
    }

    #[test]
    fn the_app_id_has_the_name_of_the_view() {
        for (target, name) in [("disk", "disk"), ("/tmp/a b/My view.view", "My-view"), ("", "")] {
            assert!(super::app_id(target).ends_with(&format!(".view.{name}")), "{target}");
        }
    }
}
