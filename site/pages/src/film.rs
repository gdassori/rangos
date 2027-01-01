//! The film of a run on its page. site/film.py describes the object "film" of run.json and
//! judges the file; here it is only shown.

use crate::json::Value;
use crate::run::{number, words, Run};
use crate::text::{esc, general, Unit};
use crate::FILM_RUNS;

pub const FILM_NAME: &str = "film.mp4";
pub const POSTER_NAME: &str = "film-poster.png";

/// The one script a page may carry, on a page that shows a film: a click on an entry of the list
/// moves the film there. Without it an entry is still a link to the film at that second.
const SEEK_SCRIPT: &str = include_str!("../../film-seek.html");

/// Under a film of format 2. The second sentence names everything of it that an install does
/// not bring (test/film-disk-guest.sh, test/qemu.py).
pub const ABOUT: &str = "The installed system on its own screen, in one take at real speed: a virtual machine with a screen, a keyboard and \
    a mouse, used from outside as a person would, from the passphrase of its disk to the login screen after the logout. \
    The film is not a test and decides nothing. \
    The desktop is the one the installer brings when it is chosen. What an install does not bring yet and is on this \
    test disk: the browser, the two views.";

/// Under a film of format 1, the text tests in their terminals (older runs).
fn about_tests(film: &Value) -> String {
    let num = |key| film.get(key).and_then(number);
    let mut facts = Vec::new();
    facts.extend(num("seconds").map(|v| format!("{} of film", Unit::Duration.show(v))));
    facts.extend(num("real_seconds").map(|v| format!("for {} of tests", Unit::Duration.show(v))));
    let mut how = Vec::new();
    how.extend(num("idle_cap_s").map(|v| format!("every silence is cut to {}&nbsp;s", general(v))));
    how.extend(num("speed").map(|v| format!("the rest runs {} times faster", general(v))));
    how.extend(num("line_rate").map(|v| format!("at most {} lines of output appear per second", general(v))));
    let session = match film.get("desktop").and_then(Value::as_str) {
        Some("recording") => "recording of the session of the graphical smoke test, at its own pace,",
        _ => "pictures of the graphical smoke test",
    };
    format!(
        "Every test of the list in the terminal it ran in, as it drew it, then the {session} and the table of the \
         results. Not in real time: {}{}{}. An entry of the list moves the film to its start.",
        facts.join(" "),
        if facts.is_empty() || how.is_empty() { "" } else { "; " },
        how.join(", ")
    )
}

/// An entry of the list; None for one without a time.
fn entry(item: &Value, src: &str) -> Option<String> {
    let start = item.get("start").and_then(number)?;
    let of = |key| item.get(key).and_then(Value::as_str);
    let mut title = esc(&words(item.get("title")));
    if of("kind") == Some("test") {
        title = format!("<code>{title}</code>");
    }
    let result = match of("result") {
        Some(word @ ("pass" | "fail")) => format!(r#" <span class="{word}">{word}</span>"#),
        _ => String::new(),
    };
    let recording = match of("recording") {
        Some("missing") => r#" <span class="muted">(no recording)</span>"#,
        Some("cut") => r#" <span class="muted">(recording cut)</span>"#,
        _ => "",
    };
    let (at, second) = (general(start), start.max(0.0) as u64);
    Some(format!(
        r#"<li><span class="at">{}:{:02}</span><span><a href="{src}#t={at}" data-film-t="{at}">{title}</a>{result}{recording}</span></li>"#,
        second / 60,
        second % 60,
    ))
}

/// The section, and whether it shows a film; None for a run made before there were films. `rel`
/// is the path from the page to the run's directory.
pub fn section(run: &Run, rel: &str) -> Option<(String, bool)> {
    let film = run.dig(&["film"]).filter(|f| f.as_obj().is_some())?;
    let head = r#"<section class="film" aria-labelledby="film"><h2 id="film">Film of the run</h2>"#;
    if let Some(error) = film.get("error").map(|e| words(Some(e))).filter(|e| !e.is_empty()) {
        let why = format!("<p>The film of this run could not be made: {}</p></section>", esc(&error));
        return Some((format!("{head}{why}"), false));
    }
    if !run.dir.join(FILM_NAME).is_file() {
        let gone = format!(
            r#"<p class="muted">The film of this run is no longer kept: films are kept for the latest {FILM_RUNS} runs.</p></section>"#
        );
        return Some((format!("{head}{gone}"), false));
    }
    let side = |key, or: f64| film.get(key).and_then(number).filter(|n| *n >= 1.0).unwrap_or(or) as u32;
    let src = esc(&format!("{rel}{FILM_NAME}"));
    let poster = match film.get("poster") {
        Some(_) => format!(r#" poster="{}""#, esc(&format!("{rel}{POSTER_NAME}"))),
        None => String::new(),
    };
    let about = if film.get("format").and_then(number) == Some(1.0) { about_tests(film) } else { ABOUT.into() };
    let items = film.get("items").and_then(Value::as_arr).unwrap_or(&[]);
    let entries: String = items.iter().filter_map(|i| entry(i, &src)).collect();
    let html = format!(
        r#"{head}<video id="film-video" controls preload="metadata" width="{}" height="{}" src="{src}"{poster}></video><ol>{entries}</ol><p class="about">{about}</p>{}</section>"#,
        side("width", 1280.0),
        side("height", 720.0),
        SEEK_SCRIPT.trim_end(),
    );
    Some((html, true))
}
