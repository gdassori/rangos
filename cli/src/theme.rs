//! T08.6: one palette, user-owned UI settings, and generated application fragments.
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicU64, Ordering};

const PRODUCT_ID: &str = env!("RANG_PRODUCT_ID");
const PALETTE: &str = include_str!("../data/theme.palette");
const THEMES: [&str; 3] = ["os-dark", "os-light", "high-contrast"];
const TOKENS: [&str; 13] = [
    "background", "foreground", "accent", "warning", "error", "success", "card",
    "selected", "hairline", "box_line", "muted", "fin_middle", "fin_end",
];
const THEME_HELP: &str = "usage: rang theme [os-dark|os-light|contrast] [--json]\n";
const UI_HELP: &str = "usage: rang ui scale [1.0-2.5] [--json]\n       rang ui motion [on|off] [--json]\n";

pub const MAN: &str = r".SH THEME AND UI SETTINGS
\fBtheme\fR inspects the current theme; \fBtheme os\-dark\fR, \fBtheme os\-light\fR and \fBtheme contrast\fR select a palette. \fBui scale 1.5\fR sets the UI scale (1.0 to 2.5), and \fBui motion off\fR or \fBui motion on\fR controls animation. All commands accept \fB\-\-json\fR, which returns theme, scale, high_contrast, gradient, motion_ms and palette.
.PP
Settings and the generated application fragments belong to the invoking user, under the product directory in XDG_CONFIG_HOME (or ~/.config). Selection, scale and motion are saved together. Changing the theme does not restart applications or replace a user's application configuration: consumers load the generated files. Invalid arguments exit 2; a storage or palette error exits 1.
";

pub(crate) type Colours = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq)]
struct State {
    theme: String,
    scale: f64,
    motion: bool,
}

impl Default for State {
    fn default() -> Self {
        Self { theme: "os-dark".into(), scale: 1.0, motion: true }
    }
}

fn parse_scale(value: &str) -> Option<f64> {
    let scale = value.parse::<f64>().ok()?;
    (scale.is_finite() && (1.0..=2.5).contains(&scale)).then_some(scale)
}

fn parse_state(text: &str) -> Result<State, String> {
    let mut state = State::default();
    let mut seen = std::collections::BTreeSet::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') { continue; }
        let (key, value) = line.split_once('=').ok_or("malformed UI setting")?;
        if !seen.insert(key) { return Err(format!("duplicate UI setting: {key}")); }
        match key {
            "theme" if THEMES.contains(&value) => state.theme = value.into(),
            "scale" => state.scale = parse_scale(value).ok_or("invalid UI scale")?,
            "motion" if value == "on" || value == "off" => state.motion = value == "on",
            _ => return Err(format!("unknown or invalid UI setting: {key}")),
        }
    }
    Ok(state)
}

fn palette(text: &str, name: &str) -> Result<Colours, String> {
    let mut active = false;
    let mut found = false;
    let mut colours = Colours::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') { continue; }
        if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            active = section == name;
            if active {
                if found { return Err(format!("duplicate palette: {name}")); }
                found = true;
            }
            continue;
        }
        if !active { continue; }
        let (key, value) = line.split_once('=').ok_or("malformed palette entry")?;
        if !TOKENS.contains(&key) || value.len() != 7 || !value.starts_with('#')
            || !value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit) {
            return Err(format!("invalid palette token: {key}"));
        }
        if colours.insert(key.into(), value.into()).is_some() {
            return Err(format!("duplicate palette token: {key}"));
        }
    }
    if !found || colours.len() != TOKENS.len() { return Err(format!("incomplete palette: {name}")); }
    Ok(colours)
}

/// The shipped palette is public data for all session consumers. The identical embedded
/// source permits running a freshly built CLI before installing the product data.
fn palette_source() -> Result<std::borrow::Cow<'static, str>, String> {
    let path = Path::new("/usr/share").join(PRODUCT_ID).join("theme/palette");
    match fs::read_to_string(&path) {
        Ok(text) => Ok(std::borrow::Cow::Owned(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(std::borrow::Cow::Borrowed(PALETTE)),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

pub(crate) fn config_dir() -> Result<PathBuf, String> {
    // XDG specifies that relative values are ignored.
    if let Some(path) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Ok(path.join(PRODUCT_ID));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .ok_or("HOME is not an absolute path")?;
    Ok(home.join(".config").join(PRODUCT_ID))
}

/// Resolve the active palette without changing the user's settings. A new
/// session consumes the same canonical tokens as the generated fragments.
pub(crate) fn current_colours(err: &mut dyn Write) -> Result<Colours, String> {
    session_palette(config_dir().and_then(|dir| read_colours(&dir)), err)
}

fn read_colours(dir: &Path) -> Result<Colours, String> {
    let _lock = lock(dir, false)?;
    let state = read_state(dir)?;
    palette(&palette_source()?, &state.theme)
}

fn session_palette(colours: Result<Colours, String>, err: &mut dyn Write) -> Result<Colours, String> {
    match colours {
        Ok(colours) => Ok(colours),
        Err(_) => {
            // A colour preference is never a prerequisite to opening a session.
            let _ = writeln!(err, "rang session: cannot read UI settings or palette; using os-dark");
            palette(PALETTE, "os-dark")
        }
    }
}

#[cfg(test)]
pub(crate) fn embedded_palette(name: &str) -> Colours {
    palette(PALETTE, name).expect("a shipped theme")
}

// The visible theme directory is an atomic pointer to one of two generated snapshots.
const SLOTS: [&str; 2] = [".theme-a", ".theme-b"];

fn current_slot(dir: &Path) -> Result<Option<PathBuf>, String> {
    match fs::read_link(dir.join("theme")) {
        Ok(slot) if SLOTS.iter().any(|name| slot == Path::new(name)) => Ok(Some(slot)),
        Ok(_) => Err("theme points outside the managed snapshots".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read managed theme pointer: {e}")),
    }
}

fn read_state(dir: &Path) -> Result<State, String> {
    let Some(slot) = current_slot(dir)? else { return Ok(State::default()) };
    match fs::read_to_string(dir.join(slot).join("ui.conf")) {
        Ok(text) => parse_state(&text),
        Err(e) => Err(format!("cannot read UI settings: {e}")),
    }
}

/// Reserve a new temporary entry. An interrupted writer with the same PID may have
/// left some names behind, so skip collisions without modifying those entries.
fn create_temporary<T>(
    dir: &Path,
    prefix: &str,
    mut create: impl FnMut(&Path) -> io::Result<T>,
) -> io::Result<(PathBuf, T)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("{prefix}-{}-{sequence}", std::process::id()));
        match create(&path) {
            Ok(entry) => return Ok((path, entry)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

/// Atomic replacement in the managed directory. A failed write leaves the old file in place.
fn replace(path: &Path, contents: &str) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing parent"))?;
    let (temporary, mut file) = create_temporary(parent, ".theme", |candidate| {
        OpenOptions::new().create_new(true).write(true).open(candidate)
    })?;
    let result = (|| {
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() { let _ = fs::remove_file(&temporary); }
    result
}

/// The colours of the launcher's own window (D08.10), for the terminal that is only for it: the
/// window is the card, and what the launcher draws with has entries of the palette of its own,
/// 16 to 19 and the fin in 232 to 255 (`views/launcher/src/draw.rs`, `card`).
fn launcher<'a>(rgb: &dyn Fn(&str) -> &'a str) -> String {
    let mut out = format!(
        "# Managed by rang theme\n[colors-dark]\nbackground={}\nforeground={}\ncursor={} {}\nselection-background={}\nselection-foreground={}\n",
        rgb("card"), rgb("foreground"), rgb("card"), rgb("accent"), rgb("selected"), rgb("foreground"));
    for (entry, token) in [(16, "selected"), (17, "hairline"), (18, "muted"), (19, "accent")] {
        out += &format!("{entry}={}\n", rgb(token));
    }
    let part = |hex: &str, i: usize| u32::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap_or(0);
    let stops = [rgb("accent"), rgb("fin_middle"), rgb("fin_end")];
    for step in 0..24u32 {
        // 46 parts from end to end, 23 to each side of the middle one.
        let (from, to, at) = if step * 2 < 23 { (stops[0], stops[1], step * 2) } else { (stops[1], stops[2], step * 2 - 23) };
        let mix = |i| (part(from, i) * (23 - at) + part(to, i) * at) / 23;
        out += &format!("{}={:02x}{:02x}{:02x}\n", 232 + step, mix(0), mix(1), mix(2));
    }
    out
}

/// What `output bg` of sway gets: the picture, or the colour alone on a system that has none (one
/// installed from core-vm). Sway puts an error on the screen for a file that is not there.
fn wallpaper(file: &str, ground: &str) -> String {
    if Path::new(file).is_file() { format!("{file} fill {ground}") } else { format!("{ground} solid_color") }
}

fn fragments(state: &State, colours: &Colours) -> Vec<(&'static str, String)> {
    let c = |key: &str| colours[key].as_str();
    let bg = c("background");
    let fg = c("foreground");
    let accent = c("accent");
    let card = c("card");
    let selected = c("selected");
    let line = if state.theme == "high-contrast" { fg } else { c("hairline") };
    let error = c("error");
    let rgb = |key: &str| colours[key].trim_start_matches('#');
    // sway's output carries the scale, and every window on it is drawn larger: a font that grew with
    // it too would grow twice (F133).
    const SIZE: &str = "12";
    // No arbitrary strings from the user's config enter any generated command.
    vec![
        ("foot.ini", format!(
            "# Managed by rang theme\n[main]\nfont=DejaVu Sans Mono:size={SIZE}\n[colors-dark]\nbackground={}\nforeground={}\nselection-background={}\nselection-foreground={}\nregular1={}\nregular2={}\nregular7={}\nbright1={}\nbright2={}\ndim7={}\n",
            rgb("background"), rgb("foreground"), rgb("selected"), rgb("foreground"),
            rgb("error"), rgb("success"), rgb("foreground"), rgb("error"), rgb("success"), rgb("muted"))),
        ("launcher.ini", launcher(&rgb)),
        ("sway.conf", format!(
            "# Managed by rang theme\nclient.focused {accent} {selected} {fg} {accent} {accent}\nclient.focused_inactive {line} {card} {fg} {line} {line}\nclient.unfocused {line} {bg} {fg} {line} {line}\nclient.urgent {error} {card} {fg} {error} {error}\noutput * scale {}\noutput * bg {}\n",
            state.scale, wallpaper(&format!("/usr/share/{PRODUCT_ID}/wallpaper/{}.png", state.theme), bg))),
        ("swaynag.conf", format!(
            "# Managed by rang theme\n[error]\nfont=DejaVu Sans Mono {SIZE}\nedge=bottom\nbackground={}\ntext={}\nborder={}\nborder-bottom={}\nbutton-background={}\nbutton-text={}\n",
            rgb("card"), rgb("foreground"), rgb("accent"), rgb("accent"), rgb("selected"), rgb("foreground"))),
        ("mako.conf", format!(
            "# Managed by rang theme\nbackground-color={card}\ntext-color={fg}\nborder-color={accent}\nfont=DejaVu Sans {SIZE}\n[urgency=critical]\nborder-color={error}\n")),
        // Shown all the time: without the ring a locked screen looks like a desktop without windows.
        ("swaylock.conf", {
            let picture = format!("/usr/share/{PRODUCT_ID}/wallpaper/{}.png", state.theme);
            let image = if Path::new(&picture).is_file() { format!("image={picture}\nscaling=fill\n") } else { String::new() };
            let mut out = format!("# Managed by rang theme\ncolor={}\n{image}font=DejaVu Sans\nfont-size=20\nindicator-idle-visible\nindicator-radius=72\nindicator-thickness=10\nshow-failed-attempts\n", rgb("background"));
            // The ring is of the accent while the password is looked at, and red when it was wrong.
            for (part, usual, looks, wrong) in [("ring", line, accent, error), ("inside", card, card, card), ("line", bg, bg, bg)] {
                for (state, colour) in [("", usual), ("-clear", usual), ("-caps-lock", usual), ("-ver", looks), ("-wrong", wrong)] {
                    out += &format!("{part}{state}-color={}\n", colour.trim_start_matches('#'));
                }
            }
            out += &format!("text-color={0}\ntext-clear-color={0}\ntext-caps-lock-color={1}\ntext-ver-color={0}\ntext-wrong-color={2}\n", rgb("foreground"), rgb("warning"), rgb("error"));
            out += &format!("key-hl-color={0}\nbs-hl-color={1}\ncaps-lock-key-hl-color={0}\ncaps-lock-bs-hl-color={1}\nseparator-color=00000000\n", rgb("accent"), rgb("warning"));
            out
        }),
        ("tmux.conf", format!(
            "# Managed by rang theme\nset -g status-style 'fg={fg},bg={bg}'\nset -g window-status-current-style 'fg={fg},bg={selected},bold'\nset -g pane-border-style 'fg={line}'\nset -g pane-active-border-style 'fg={accent}'\nset -g message-style 'fg={fg},bg={card}'\n")),
        ("console.palette", {
            // Linux VT backgrounds can use entries 0-7 only. Reserve magenta/cyan
            // for the surfaces; ordinary SGR 31/32 (e.g. git diff) remain readable.
            // Entry 12 is the launcher's bright-blue accent mark.
            let roles = ["background", "error", "success", "warning", "accent", "card",
                "selected", "foreground", "muted", "error", "success", "warning",
                "accent", "fin_end", "box_line", "foreground"];
            roles.iter().enumerate().map(|(i, role)| format!("\x1b]P{i:x}{}", rgb(role))).collect()
        }),
    ]
}

/// Lock writers while they read-modify-write settings. An inspection uses an existing
/// shared lock but does not create a settings directory or file.
fn lock(dir: &Path, writing: bool) -> Result<Option<fs::File>, String> {
    let path = dir.join(".ui.lock");
    let file = if writing {
        fs::create_dir_all(dir).map_err(|e| format!("cannot create settings directory: {e}"))?;
        OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
    } else {
        fs::File::open(path)
    };
    let file = match file {
        Ok(file) => file,
        Err(e) if !writing && e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot open UI lock: {e}")),
    };
    let locked = if writing { file.lock() } else { file.lock_shared() };
    locked.map_err(|e| format!("cannot lock UI settings: {e}"))?;
    Ok(Some(file))
}

/// Stage all files in the inactive slot. Only the final symlink rename exposes the new
/// state, so a failure in any individual fragment leaves the previous theme intact.
fn save(dir: &Path, state: &State, colours: &Colours) -> Result<(), String> {
    let current = current_slot(dir)?;
    let next = if current.as_deref() == Some(Path::new(SLOTS[0])) { SLOTS[1] } else { SLOTS[0] };
    let generated = dir.join(next);
    match fs::symlink_metadata(&generated) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err("inactive theme slot is not a directory".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound =>
            fs::create_dir(&generated).map_err(|e| format!("cannot create theme slot: {e}"))?,
        Err(e) => return Err(format!("cannot inspect theme slot: {e}")),
    }
    for (name, text) in fragments(state, colours) {
        replace(&generated.join(name), &text).map_err(|e| format!("cannot write {name}: {e}"))?;
    }
    let text = format!("theme={}\nscale={}\nmotion={}\n", state.theme, state.scale,
                       if state.motion { "on" } else { "off" });
    replace(&generated.join("ui.conf"), &text).map_err(|e| format!("cannot save UI settings: {e}"))?;
    let (link, ()) = create_temporary(dir, ".theme-pointer", |candidate| symlink(next, candidate))
        .map_err(|error| format!("cannot prepare theme pointer: {error}"))?;
    if let Err(e) = fs::rename(&link, dir.join("theme")) {
        let _ = fs::remove_file(&link);
        return Err(format!("cannot activate theme: {e}"));
    }
    Ok(())
}

fn json_state(state: &State, colours: &Colours) -> String {
    // The parser admits only the fixed ASCII keys and hexadecimal values above.
    let tokens: Vec<String> = colours.iter().map(|(key, value)| format!("\"{key}\":\"{value}\"")).collect();
    let contrast = state.theme == "high-contrast";
    format!("{{\"theme\":\"{}\",\"scale\":{},\"high_contrast\":{},\"gradient\":{},\"motion_ms\":{},\"palette\":{{{}}}}}",
        state.theme, state.scale, contrast, !contrast, if state.motion { 120 } else { 0 }, tokens.join(","))
}

#[derive(Debug, PartialEq)]
enum Change {
    Inspect,
    Theme(String),
    Scale(f64),
    Motion(bool),
}

fn parse_args(verb: &str, args: &[String]) -> Result<(Change, bool), String> {
    let mut json = false;
    let mut words = Vec::new();
    for arg in args {
        if arg == "--json" {
            if json { return Err("duplicate --json".into()); }
            json = true;
        } else if arg.starts_with('-') {
            return Err(format!("unknown flag: {arg}"));
        } else {
            words.push(arg.as_str());
        }
    }
    let change = match (verb, words.as_slice()) {
        ("theme", []) | ("ui", ["scale"]) | ("ui", ["motion"]) => Change::Inspect,
        ("theme", ["contrast"]) => Change::Theme("high-contrast".into()),
        ("theme", [name]) if THEMES.contains(name) => Change::Theme((*name).into()),
        ("ui", ["scale", value]) => Change::Scale(parse_scale(value).ok_or("scale must be between 1.0 and 2.5")?),
        ("ui", ["motion", "on"]) => Change::Motion(true),
        ("ui", ["motion", "off"]) => Change::Motion(false),
        _ => return Err("invalid arguments".into()),
    };
    Ok((change, json))
}

pub fn run(verb: &str, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if args.len() == 1 && args[0] == "--help" {
        let _ = write!(out, "{}", if verb == "theme" { THEME_HELP } else { UI_HELP });
        return 0;
    }
    let (change, json) = match parse_args(verb, args) {
        Ok(result) => result,
        Err(reason) => { let _ = writeln!(err, "rang {verb}: {reason}"); return 2; }
    };
    let result = (|| -> Result<(), String> {
        let dir = config_dir()?;
        let changed = change != Change::Inspect;
        let _lock = lock(&dir, changed)?;
        let (mut state, repair) = match read_state(&dir) {
            Ok(state) => (state, false),
            Err(_) if changed => (State::default(), true),
            Err(reason) => return Err(reason),
        };
        match change {
            Change::Inspect => {}
            Change::Theme(name) => state.theme = name,
            Change::Scale(scale) => state.scale = scale,
            Change::Motion(on) => state.motion = on,
        }
        let colours = palette(&palette_source()?, &state.theme)?;
        if changed {
            // save still checks the pointer and refuses an unmanaged path.
            save(&dir, &state, &colours)?;
            if repair {
                let _ = writeln!(err, "rang {verb}: damaged UI settings replaced; unspecified settings reset to defaults");
            }
        }
        if json {
            writeln!(out, "{}", json_state(&state, &colours))
        } else {
            writeln!(out, "{} theme, scale {}, motion {}", state.theme, state.scale,
                     if state.motion { "on" } else { "off" })
        }.map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => 0,
        Err(reason) => { let _ = writeln!(err, "rang {verb}: {reason}"); 1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_theme_has_the_same_tokens() {
        for name in THEMES {
            let colours = palette(PALETTE, name).unwrap();
            assert_eq!(colours.len(), TOKENS.len());
        }
    }

    #[test]
    fn invalid_settings_are_refused() {
        for scale in ["0.9", "2.51", "NaN", "inf", "1; reboot"] {
            assert!(parse_scale(scale).is_none());
        }
        assert!(parse_state("theme=other\n").is_err());
        assert!(parse_state("scale=1\nscale=2\n").is_err());
    }

    #[test]
    fn all_fragments_use_selected_palette_and_scale() {
        let state = State { theme: "high-contrast".into(), scale: 1.5, motion: false };
        let colours = palette(PALETTE, &state.theme).unwrap();
        let generated: BTreeMap<_, _> = fragments(&state, &colours).into_iter().collect();
        // The output alone carries the scale (F133).
        assert!(generated["foot.ini"].contains("font=DejaVu Sans Mono:size=12\n"));
        assert!(generated["swaynag.conf"].contains("font=DejaVu Sans Mono 12\n"));
        assert!(generated["mako.conf"].contains("font=DejaVu Sans 12\n"));
        assert!(generated["foot.ini"].contains("[colors-dark]"));
        assert!(!generated["foot.ini"].contains("[colors]"));
        assert!(generated["foot.ini"].contains("regular7=ffffff"));
        assert!(generated["foot.ini"].contains("dim7=ffffff"));
        assert!(generated["sway.conf"].contains("output * scale 1.5"));
        // The machine of a test has no wallpaper: the colour alone.
        assert!(generated["sway.conf"].contains("output * bg #000000 solid_color\n"));
        let there = std::env::current_exe().unwrap().display().to_string();
        assert_eq!(wallpaper(&there, "#000000"), format!("{there} fill #000000"));
        assert!(generated["launcher.ini"].contains("background=000000\nforeground=ffffff\n"));
        // The fin goes from its first colour to its last one; in high contrast it is one colour.
        assert!(generated["launcher.ini"].contains("\n232=99ccff\n") && generated["launcher.ini"].ends_with("\n255=99ccff\n"));
        let dark: BTreeMap<_, _> = fragments(&State::default(), &embedded_palette("os-dark")).into_iter().collect();
        assert!(dark["launcher.ini"].contains("\n232=6fb1ff\n") && dark["launcher.ini"].ends_with("\n255=f08bd8\n"));
        assert!(generated["swaynag.conf"].contains("text=ffffff"));
        assert!(generated["mako.conf"].contains("background-color=#000000"));
        assert!(generated["swaylock.conf"].contains("text-color=ffffff"));
        assert!(generated["tmux.conf"].contains("fg=#ffffff,bg=#000000"));
        assert_eq!(generated["console.palette"].matches("\x1b]P").count(), 16);
        let json = json_state(&state, &colours);
        assert!(json.contains("\"motion_ms\":0"));
        assert!(json.contains("\"gradient\":false"));
    }

    #[test]
    fn console_launcher_marks_use_the_plain_accent_in_every_theme() {
        for theme in THEMES {
            let state = State { theme: theme.into(), ..State::default() };
            let colours = palette(PALETTE, theme).unwrap();
            let generated: BTreeMap<_, _> = fragments(&state, &colours).into_iter().collect();
            let accent = colours["accent"].trim_start_matches('#');
            assert!(generated["console.palette"].contains(&format!("\x1b]Pc{accent}")), "{theme}");
            for (index, role) in [(1, "error"), (2, "success"), (5, "card"), (6, "selected"),
                                  (9, "error"), (10, "success")] {
                let rgb = colours[role].trim_start_matches('#');
                assert!(generated["console.palette"].contains(&format!("\x1b]P{index:x}{rgb}")), "{theme}/{role}");
            }
        }
    }

    #[test]
    fn damaged_settings_are_read_only_at_session_start() {
        let dir = std::env::temp_dir().join(format!("theme-session-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let state = State { theme: "os-light".into(), ..State::default() };
        save(&dir, &state, &palette(PALETTE, &state.theme).unwrap()).unwrap();
        let ui = dir.join("theme/ui.conf");
        fs::write(&ui, "scale=9\n").unwrap();
        let pointer = fs::read_link(dir.join("theme")).unwrap();
        for missing in [false, true] {
            if missing { fs::remove_file(&ui).unwrap(); }
            let mut err = Vec::new();
            assert_eq!(session_palette(read_colours(&dir), &mut err).unwrap(), embedded_palette("os-dark"));
            assert_eq!(String::from_utf8(err).unwrap().lines().count(), 1);
            assert_eq!(fs::read_link(dir.join("theme")).unwrap(), pointer);
            if missing { assert!(!ui.exists()); }
            else { assert_eq!(fs::read_to_string(&ui).unwrap(), "scale=9\n"); }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_writers_do_not_reserve_temporary_names_forever() {
        let dir = std::env::temp_dir().join(format!("theme-retry-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut stale = None;
        let (live, ()) = create_temporary(&dir, ".theme-pointer", |candidate| {
            if stale.is_none() {
                symlink(".theme-a", candidate)?;
                stale = Some(candidate.to_owned());
            }
            symlink(".theme-b", candidate)
        }).unwrap();
        let stale = stale.unwrap();
        assert_ne!(stale, live);
        assert_eq!(fs::read_link(stale).unwrap(), Path::new(".theme-a"));
        assert_eq!(fs::read_link(live).unwrap(), Path::new(".theme-b"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_generation_cannot_change_active_theme() {
        let dir = std::env::temp_dir().join(format!("theme-fault-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let initial = State::default();
        save(&dir, &initial, &palette(PALETTE, &initial.theme).unwrap()).unwrap();
        let original = fs::read(dir.join("theme/foot.ini")).unwrap();
        // The second snapshot starts writing foot.ini and then cannot replace sway.conf.
        fs::create_dir_all(dir.join(".theme-b/sway.conf")).unwrap();
        let changed = State { theme: "os-light".into(), ..initial.clone() };
        assert!(save(&dir, &changed, &palette(PALETTE, &changed.theme).unwrap()).is_err());
        assert_eq!(read_state(&dir).unwrap(), initial);
        assert_eq!(fs::read(dir.join("theme/foot.ini")).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn inspection_does_not_create_state_and_updates_preserve_other_settings() {
        let dir = std::env::temp_dir().join(format!("theme-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        (|| {
            assert_eq!(read_state(&dir).unwrap(), State::default());
            assert!(!dir.join("theme").exists());
            assert!(!dir.join(".ui.lock").exists());
            let state = State { theme: "os-light".into(), scale: 1.25, motion: false };
            save(&dir, &state, &palette(PALETTE, &state.theme).unwrap()).unwrap();
            assert_eq!(read_state(&dir).unwrap(), state);
            assert!(dir.join("theme/foot.ini").is_file());
        })();
        fs::remove_dir_all(&dir).unwrap();
    }
}
