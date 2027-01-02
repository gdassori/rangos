//! Where the time of a run went: the steps of its jobs, and the graphical smoke test.

use crate::charts::{bar_list, stacked, Stack};
use crate::run::Run;
use crate::text::{count, esc, mark, Unit};

/// What the steps are for, in the order the bars stack them: (name, class of its colour).
pub const KINDS: [(&str, &str); 5] = [
    ("Setup and unpacking", "k0"),
    ("Building", "k1"),
    ("Tests", "k2"),
    ("Desktop and film", "k3"),
    ("Other", "k4"),
];

/// The place in KINDS of a step, by its name.
pub fn kind(step: &str) -> usize {
    let has = |words: &[&str]| words.iter().any(|w| step.contains(w));
    if has(&["setup", "unpack", "tooling", "upload"]) {
        0
    } else if has(&["desktop", "film", "recording"]) {
        3
    } else if has(&["build.sh", "pack the", "build"]) {
        1
    } else if has(&["test", "smoke"]) {
        2
    } else {
        4
    }
}

/// The steps by the job or part that ran them, in the order of the run. Before T10.18 there was
/// one job, and a step had no name before it.
pub fn by_part(steps: &[(String, Option<f64>)]) -> Vec<Stack> {
    let mut parts: Vec<Stack> = Vec::new();
    for (name, seconds) in steps {
        let (part, step) = name.split_once(": ").unwrap_or(("the job", name));
        if !parts.iter().any(|p| p.name == part) {
            parts.push(Stack { name: part.into(), values: vec![0.0; KINDS.len()] });
        }
        if let Some(stack) = parts.iter_mut().find(|p| p.name == part) {
            stack.values[kind(step)] += seconds.unwrap_or(0.0);
        }
    }
    parts
}

/// What the bars show, in a sentence: the build, and the longest of the parts after it.
fn summary(parts: &[Stack]) -> String {
    let (tested, before): (Vec<&Stack>, Vec<&Stack>) = parts.iter().partition(|p| p.name.starts_with("part "));
    let Some(longest) = tested.iter().copied().reduce(|a, b| if b.total() > a.total() { b } else { a }) else {
        return String::new();
    };
    let built: f64 = before.iter().map(|p| p.total()).sum();
    format!(
        "The images are built first ({}). Then {} test them at the same time; the longest here is {}, {}. ",
        Unit::Duration.show(built),
        count(tested.len(), "part", "parts"),
        esc(&longest.name),
        Unit::Duration.show(longest.total())
    )
}

/// What a moment of the graphical smoke test is called.
fn moment(key: &str) -> String {
    match key {
        "sway" => "desktop up (sway)".into(),
        "page" => "web page loaded".into(),
        "luks_prompt" => "passphrase asked for".into(),
        "root_ready" => "root ready after the unlock".into(),
        key => esc(key),
    }
}

fn smoke(run: &Run) -> String {
    let steps = run.smoke_steps();
    let host = run.numbers(&["timings_s"]);
    let guest = run.numbers(&["guest_uptime_s"]);
    let mut out = String::from(r#"<h3 id="smoke">Desktop smoke test</h3>"#);
    if steps.is_empty() && host.is_empty() && guest.is_empty() {
        return out + r#"<p class="muted">This run recorded no steps of it.</p>"#;
    }
    let mut bars: Vec<_> = guest.iter().filter_map(|(k, v)| Some((moment(k), v.filter(|v| *v >= 0.0)?, ""))).collect();
    bars.sort_by(|a, b| a.1.total_cmp(&b.1));
    if !bars.is_empty() {
        out += &format!(
            "<p>When the installed system reached each moment, in seconds since its kernel started.</p>{}",
            bar_list(&bars, Unit::Seconds)
        );
    }
    let bad: Vec<_> = steps.iter().filter(|(_, ok)| !ok).collect();
    let word = |ok| format!("{} {}", mark(ok), if ok { "ok" } else { "failed" });
    let mut rows: String = steps
        .iter()
        .map(|(k, ok)| format!(r#"<tr><th scope="row">{}</th><td>{}</td><td></td></tr>"#, esc(k), word(*ok)))
        .collect();
    for (values, clock) in [(&host, "since power-on, host clock"), (&guest, "guest uptime")] {
        for (k, v) in values {
            rows += &format!(
                r#"<tr><th scope="row">{} <span class="muted">({clock})</span></th><td></td><td class="num">{}</td></tr>"#,
                moment(k),
                Unit::Seconds.show_or_dash(*v)
            );
        }
    }
    out + &format!(
        r#"<details class="fold"{}><summary><span class="name">Its steps and moments as a table</span> <span class="muted">{}</span></summary><div class="scroll"><table><thead><tr><th scope="col">step</th><th scope="col">result</th><th scope="col" class="num">reached after</th></tr></thead><tbody>{rows}</tbody></table></div></details>"#,
        if bad.is_empty() { "" } else { " open" },
        if bad.is_empty() { count(steps.len(), "step ok", "steps ok") } else { count(bad.len(), "step failed", "steps failed") },
    )
}

pub fn section(run: &Run) -> String {
    let mut out = String::from(r#"<section aria-labelledby="timings"><h2 id="timings">Timings</h2>"#);
    let steps = run.steps();
    if steps.is_empty() {
        out += r#"<p class="muted">This run recorded no steps of its jobs.</p>"#;
    } else {
        let parts = by_part(&steps);
        let rows: String = steps
            .iter()
            .map(|(name, s)| {
                format!(r#"<tr><th scope="row">{}</th><td class="num">{}</td></tr>"#, esc(name), Unit::Duration.show_or_dash(*s))
            })
            .collect();
        out += &format!(
            r#"<h3>Where the time went</h3><p>{}All bars have one scale.</p>{}<details class="fold"><summary><span class="name">The steps as a table</span> <span class="muted">{}</span></summary><div class="scroll"><table><thead><tr><th scope="col">job step</th><th scope="col" class="num">duration</th></tr></thead><tbody>{rows}</tbody></table></div></details>"#,
            summary(&parts),
            stacked(&parts, &KINDS),
            count(steps.len(), "step", "steps"),
        );
    }
    out + &smoke(run) + "</section>"
}
