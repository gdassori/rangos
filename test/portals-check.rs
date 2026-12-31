//! Substantive checks of the T08.4 portals and boxed-apps test (compiled with rustc by
//! test/portals.sh; the legacy VM driver only boots the desktop image and sends the guest
//! script, which emits raw observations as tagged `PORTALS|<key>=<value>` lines here).
//!
//! Two arguments: the product id and the repository root. The checker reads the source and
//! recipe under the root for the static checks (recipe/lock package set, portals.conf,
//! session-sway wiring, the Rust os-session-audio and its links, build/installer copies,
//! the wlr portal service) and reads the guest transcript from stdin for every runtime
//! predicate. Return codes are parsed as integers, never as pass/fail booleans, and a
//! missing or malformed observation fails. `#[cfg(test)]` fixtures exercise the same
//! predicates, including incomplete/malformed negative-control evidence.
use std::collections::HashMap;
use std::io::{self, Read};
use std::process::ExitCode;

/// The exact NUL-record selector used by test/portals-guest.sh: xargs -0 hands each
/// /proc/<pid>/environ record to this shell loop as one argv, newlines inside other
/// variables included, and only an XDG_CONFIG_DIRS record is printed.
const COLLECTOR: &str =
    r#"for rec do case "$rec" in XDG_CONFIG_DIRS=*) printf "%s\n" "${rec#XDG_CONFIG_DIRS=}";; esac; done"#;

#[derive(Debug, Default)]
struct Fields<'a>(HashMap<&'a str, Vec<&'a str>>);

impl<'a> Fields<'a> {
    fn parse(text: &'a str) -> Self {
        let mut f = Self::default();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("PORTALS|") {
                if let Some((k, v)) = rest.split_once('=') {
                    f.0.entry(k).or_default().push(v);
                }
            }
        }
        f
    }

    fn all(&self, key: &str) -> Vec<&'a str> {
        self.0.get(key).cloned().unwrap_or_default()
    }

    fn one(&'a self, key: &str) -> Result<&'a str, String> {
        match self.0.get(key).map(|v| v.as_slice()) {
            Some([one]) => Ok(*one),
            Some(many) => Err(format!("marker PORTALS|{key}= appears {} times, expected once", many.len())),
            None => Err(format!("required marker PORTALS|{key}= is missing")),
        }
    }
}

fn check(out: &mut Vec<(bool, String)>, good: bool, desc: impl Into<String>) {
    out.push((good, desc.into()));
}

/// Parses exactly one `<marker>=<integer>` line from raw observation lines. Missing, empty,
/// duplicated or non-integer values are errors, never a pass.
fn parse_rc(lines: &[&str], marker: &str) -> Result<i32, String> {
    let prefix = format!("{marker}=");
    let found: Vec<&str> = lines.iter().filter_map(|l| l.trim().strip_prefix(&prefix)).map(str::trim).collect();
    match found.as_slice() {
        [] => Err(format!("{marker}= was not observed (incomplete probe)")),
        [one] => one.parse::<i32>().map_err(|_| format!("{marker}={one:?} is not a valid integer return code")),
        many => Err(format!("{marker}= appears {} times, expected once", many.len())),
    }
}

/// Parses exactly one `<key>=<value>` observation value.
fn parse_value(lines: &[&str], key: &str) -> Result<String, String> {
    let prefix = format!("{key}=");
    let found: Vec<String> =
        lines.iter().filter_map(|l| l.trim().strip_prefix(&prefix)).map(|v| v.trim().to_string()).collect();
    match found.as_slice() {
        [] => Err(format!("{key}= was not observed")),
        [one] => Ok(one.clone()),
        many => Err(format!("{key}= appears {} times, expected once", many.len())),
    }
}

/// Parses `FIRST=<value> SECOND=<value>` on one observation line.
fn parse_pair(lines: &[&str], first: &str, second: &str) -> Result<(String, String), String> {
    let prefix = format!("{first}=");
    let sep = format!(" {second}=");
    let found: Vec<Result<(String, String), String>> = lines
        .iter()
        .filter_map(|l| l.trim().strip_prefix(&prefix))
        .map(|rest| match rest.split_once(&sep) {
            Some((a, b)) => Ok((a.trim().to_string(), b.trim().to_string())),
            None => Err(format!("{first}= line lacks {second}=")),
        })
        .collect();
    match found.as_slice() {
        [] => Err(format!("{first}= was not observed")),
        [Ok(one)] => Ok(one.clone()),
        [Err(e)] => Err(e.clone()),
        many => Err(format!("{first}= appears {} times, expected once", many.len())),
    }
}

fn text(root: &str, rel: &str) -> String {
    std::fs::read_to_string(format!("{root}/{rel}")).unwrap_or_default()
}

fn dep_list(recipe: &str, key: &str) -> Option<String> {
    for line in recipe.lines() {
        if let Some(rest) = line.strip_prefix(&format!("{key}=")) {
            let rest = rest.trim();
            let val = rest.strip_prefix('"').and_then(|r| r.rsplit_once('"').map(|(v, _)| v)).unwrap_or(rest);
            return Some(val.split_whitespace().map(String::from).collect::<Vec<_>>().join(" "));
        }
    }
    None
}

/// Static checks against the tree under `root`.
fn check_static(root: &str, _id: &str, out: &mut Vec<(bool, String)>) {
    let recipe = text(root, "recipe.conf");
    let desktop = dep_list(&recipe, "PACKAGES_desktop").unwrap_or_default();
    for p in ["xdg-desktop-portal", "xdg-desktop-portal-wlr", "xdg-utils", "pipewire-pulse", "wireplumber", "pipewire-tools"] {
        check(out, desktop.split(' ').any(|x| x == p), format!("the desktop variant installs {p}"));
    }
    let lock_rel = recipe
        .lines()
        .find_map(|l| l.strip_prefix("LOCK_FILE_desktop=").map(|v| v.trim().trim_matches('"').to_string()))
        .unwrap_or_else(|| "recipe/desktop.lock".to_string());
    let lock = text(root, &lock_rel);
    for p in ["xdg-desktop-portal", "xdg-desktop-portal-wlr", "xdg-utils", "xdg-document-portal", "pipewire-pulse", "wireplumber", "pipewire-tools"] {
        check(out, lock.lines().any(|l| l.strip_prefix(&format!("{p} ")).is_some()), format!("the desktop lock contains {p}"));
    }
    let portals = text(root, "cli/data/session/portals.conf");
    check(out, portals.lines().any(|l| l.trim() == "org.freedesktop.impl.portal.ScreenCast=wlr"), "portals.conf names wlr for ScreenCast");
    check(out, portals.lines().any(|l| l.trim() == "org.freedesktop.impl.portal.Screenshot=wlr"), "portals.conf names wlr for Screenshot");
    let sway = text(root, "cli/data/session/session-sway");
    check(out, sway.contains("os-session-audio"), "session-sway starts the session audio when it is there");
    let cfg = sway.find("XDG_CONFIG_DIRS");
    let bus = sway.find("dbus-daemon --session");
    check(
        out,
        matches!((cfg, bus), (Some(c), Some(b)) if c < b),
        "session-sway sets XDG_CONFIG_DIRS before it starts the bus (the portals inherit its environment)",
    );
    check(
        out,
        !std::path::Path::new(&format!("{root}/cli/data/session/os-session-audio")).exists(),
        "os-session-audio is not a shell script under cli/data/session",
    );
    check(
        out,
        std::path::Path::new(&format!("{root}/cli/src/session_audio.rs")).exists(),
        "os-session-audio is implemented in Rust (cli/src/session_audio.rs)",
    );
    let build = text(root, "build.sh");
    check(
        out,
        build.lines().any(|l| l.contains("ln -sf /usr/bin/rang") && l.contains("os-session-audio")),
        "build.sh links os-session-audio to the rang binary",
    );
    check(out, build.contains("xdg-desktop-portal/portals.conf"), "build.sh installs portals.conf where the frontend looks");
    let installer = text(root, "overlay/usr/sbin/installer");
    check(out, installer.contains("xdg-desktop-portal/portals.conf"), "the installer copies portals.conf to an installed system");
    check(
        out,
        installer.lines().any(|l| l.contains("ln -sf /usr/bin/rang") && l.contains("os-session-audio")),
        "the installer links os-session-audio to the rang binary on an installed system",
    );
    let service = text(root, "cli/data/session/wlr-portal.service");
    check(
        out,
        service.lines().any(|l| l.trim() == "Exec=/usr/libexec/os/os-portal-wlr"),
        "the wlroots portal backend is started through the product's wrapper (the bus predates sway's socket)",
    );
    let guest = text(root, "test/portals-guest.sh");
    check(
        out,
        guest.contains(COLLECTOR) && guest.contains("xargs -0") && !guest.contains("frontend_env"),
        "the portals guest selects only the required XDG_CONFIG_DIRS record, preserving NUL record boundaries",
    );
}

/// Runtime checks over raw guest observations (pure: fixtures exercise it directly).
fn check_transcript(input: &str, id: &str) -> Vec<(bool, String)> {
    let f = Fields::parse(input);
    let mut out = Vec::new();
    let one = |out: &mut Vec<(bool, String)>, key: &str, want: &str, desc: &str| match f.one(key) {
        Ok(v) => check(out, v == want, format!("{desc} (PORTALS|{key}: {v:?})")),
        Err(e) => check(out, false, format!("{desc}: {e}")),
    };
    one(&mut out, "boot", "yes", "the desktop image boots");
    one(&mut out, "login", "yes", "a login of the account reaches sway");
    one(&mut out, "end", "yes", "the guest probes ran to their end");
    one(&mut out, "guest_rc", "0", "the guest script ended successfully");

    let conf = f.all("portals_conf");
    check(
        &mut out,
        conf.iter().any(|l| l.trim() == "org.freedesktop.impl.portal.ScreenCast=wlr"),
        "the product's portals.conf names wlr for ScreenCast",
    );
    check(
        &mut out,
        conf.iter().any(|l| l.trim() == "org.freedesktop.impl.portal.Screenshot=wlr"),
        "the product's portals.conf names wlr for Screenshot",
    );

    let pw = f.all("pw_out");
    check(&mut out, pw.iter().any(|l| l.contains("PipeWire:Interface:Node")), "Done-check: pw-cli ls Node lists the PipeWire nodes of the session");
    check(&mut out, pw.iter().any(|l| l.contains("Dummy-Driver")), "Done-check: pw-cli ls Node lists the PipeWire Dummy-Driver");
    match parse_rc(&f.all("pulse_line"), "PULSE_RC") {
        Ok(0) => check(&mut out, true, "the PulseAudio socket of pipewire-pulse is in the runtime directory (PULSE_RC=0)"),
        Ok(n) => check(&mut out, false, format!("the PulseAudio socket of pipewire-pulse is in the runtime directory (PULSE_RC={n})")),
        Err(e) => check(&mut out, false, format!("the PulseAudio socket of pipewire-pulse is in the runtime directory: {e}")),
    }

    let iface = f.all("iface_out");
    check(
        &mut out,
        iface.iter().any(|l| l.contains("interface org.freedesktop.portal.ScreenCast")),
        "the frontend offers ScreenCast",
    );
    check(
        &mut out,
        !iface.iter().any(|l| l.contains("interface org.freedesktop.portal.Screenshot")),
        "the frontend does not register Screenshot without an Access backend",
    );

    match parse_rc(&f.all("cast_line"), "CALLRC") {
        Ok(0) => check(&mut out, true, "Done-check: the ScreenCast portal answers through the wlroots backend (CALLRC=0)"),
        Ok(n) => check(&mut out, false, format!("Done-check: the ScreenCast portal answers through the wlroots backend (CALLRC={n})")),
        Err(e) => check(&mut out, false, format!("Done-check: the ScreenCast portal answers through the wlroots backend: {e}")),
    }

    let env = f.all("frontend_config_dirs");
    check(
        &mut out,
        env.iter().any(|l| l.starts_with(&format!("/usr/share/{id}/xdg:"))),
        "the portal frontend runs with the product's directory first in XDG_CONFIG_DIRS",
    );

    match parse_rc(&f.all("cast_no_backend_line"), "CALLRC") {
        Ok(n) if n != 0 => check(&mut out, true, format!("negative control: without the wlr portal the ScreenCast read fails (CALLRC={n})")),
        Ok(n) => check(&mut out, false, format!("negative control: without the wlr portal the ScreenCast read must fail, observed CALLRC={n}")),
        Err(e) => check(&mut out, false, format!("negative control: without the wlr portal the ScreenCast read must fail: {e}")),
    }
    match parse_rc(&f.all("cast_restored_line"), "CALLRC") {
        Ok(0) => check(&mut out, true, "and with the wlr portal back the ScreenCast read answers again (CALLRC=0)"),
        Ok(n) => check(&mut out, false, format!("and with the wlr portal back the ScreenCast read answers again (CALLRC={n})")),
        Err(e) => check(&mut out, false, format!("and with the wlr portal back the ScreenCast read answers again: {e}")),
    }

    match parse_rc(&f.all("xdg_open_line"), "OPENED") {
        Ok(0) => check(&mut out, true, "xdg-open exits successfully on the host (OPENED=0)"),
        Ok(n) => check(&mut out, false, format!("xdg-open exits successfully on the host (OPENED={n})")),
        Err(e) => check(&mut out, false, format!("xdg-open exits successfully on the host: {e}")),
    }
    one(&mut out, "chromium_poll_done", "yes", "the Chromium stand-in poll completed");
    let opened = f.all("chromium_opened");
    check(
        &mut out,
        opened.iter().any(|l| l.contains("https://portal.example.test/")),
        format!("the Chromium stand-in handler received the opened URL ({opened:?})"),
    );

    let create = f.all("create_out");
    match parse_rc(&create, "CREATERC") {
        Ok(0) => check(&mut out, true, "ScreenCast.CreateSession initiates a request (CREATERC=0)"),
        Ok(n) => check(&mut out, false, format!("ScreenCast.CreateSession initiates a request (CREATERC={n})")),
        Err(e) => check(&mut out, false, format!("ScreenCast.CreateSession initiates a request: {e}")),
    }
    check(
        &mut out,
        create.iter().any(|l| l.trim().contains("/org/freedesktop/portal/desktop/request/")),
        "ScreenCast.CreateSession returns a request object path",
    );
    match (parse_value(&create, "PRE_FRONTEND"), parse_value(&create, "POST_FRONTEND")) {
        (Ok(pre), Ok(post)) => {
            check(&mut out, !pre.is_empty(), format!("a portal frontend process exists before CreateSession ({pre:?})"));
            check(&mut out, pre == post, format!("the frontend PID is unchanged across CreateSession ({pre:?} -> {post:?})"));
        }
        (a, b) => check(&mut out, false, format!("the frontend PID before/after CreateSession is readable ({a:?} -> {b:?})")),
    }
    for (first, second, desc) in [
        ("PRE_EXE", "PRE_COMM", "the frontend identity before CreateSession"),
        ("POST_EXE", "POST_COMM", "the frontend identity after CreateSession"),
    ] {
        match parse_pair(&create, first, second) {
            Ok((exe, comm)) => {
                check(&mut out, exe == "/usr/libexec/xdg-desktop-portal", format!("{desc}: executable is /usr/libexec/xdg-desktop-portal ({exe})"));
                check(&mut out, comm == "xdg-desktop-por", format!("{desc}: command name is xdg-desktop-por ({comm})"));
            }
            Err(e) => check(&mut out, false, format!("{desc}: {e}")),
        }
    }

    one(&mut out, "logout_wait_done", "yes", "the logout probe completed its bounded wait");
    let logout_survivors: Vec<&str> = f.all("logout_survivor").into_iter().filter(|l| !l.trim().is_empty()).collect();
    check(
        &mut out,
        logout_survivors.is_empty(),
        format!("the logout ends PipeWire, WirePlumber and pipewire-pulse with the session (survivors: {logout_survivors:?})"),
    );
    one(&mut out, "fixture_wait_done", "yes", "the negative fixture probe completed its bounded wait");
    let fixture_survivors = f.all("fixture_survivor");
    check(
        &mut out,
        fixture_survivors.iter().any(|l| l.contains("pipewire-pulse")),
        format!("fixture: a surviving pipewire-pulse is observed and reported ({fixture_survivors:?})"),
    );
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: portals-check <product-id> <repo-root>");
        return ExitCode::from(2);
    }
    let (id, root) = (&args[1], &args[2]);
    let mut input = String::new();
    if let Err(e) = io::stdin().read_to_string(&mut input) {
        eprintln!("portals-check: cannot read transcript: {e}");
        return ExitCode::from(1);
    }
    let mut out = Vec::new();
    check_static(root, id, &mut out);
    out.extend(check_transcript(&input, id));
    let mut failed = 0;
    for (good, desc) in &out {
        if *good {
            println!("ok   - {desc}");
        } else {
            println!("FAIL - {desc}");
            failed += 1;
        }
    }
    if failed == 0 {
        println!("PORTALS-CHECK: {} checks passed", out.len());
        ExitCode::SUCCESS
    } else {
        println!("PORTALS-CHECK: {failed} of {} checks failed", out.len());
        ExitCode::from(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "rangos-test";

    fn good() -> String {
        [
            "PORTALS|boot=yes",
            "PORTALS|login=yes",
            "PORTALS|portals_conf=org.freedesktop.impl.portal.ScreenCast=wlr",
            "PORTALS|portals_conf=org.freedesktop.impl.portal.Screenshot=wlr",
            "PORTALS|pw_out=PipeWire:Interface:Node",
            "PORTALS|pw_out=Dummy-Driver",
            "PORTALS|pulse_line=PULSE_RC=0",
            "PORTALS|iface_out=  interface org.freedesktop.portal.ScreenCast",
            "PORTALS|cast_line=busctl value",
            "PORTALS|cast_line=CALLRC=0",
            "PORTALS|frontend_config_dirs=/usr/share/rangos-test/xdg:/etc/xdg",
            "PORTALS|cast_no_backend_line=busctl error",
            "PORTALS|cast_no_backend_line=CALLRC=1",
            "PORTALS|cast_restored_line=busctl value",
            "PORTALS|cast_restored_line=CALLRC=0",
            "PORTALS|xdg_open_line=OPENED=0",
            "PORTALS|chromium_poll_done=yes",
            "PORTALS|chromium_opened=https://portal.example.test/",
            "PORTALS|create_out=PRE_FRONTEND=41",
            "PORTALS|create_out=PRE_EXE=/usr/libexec/xdg-desktop-portal PRE_COMM=xdg-desktop-por",
            "PORTALS|create_out=('/org/freedesktop/portal/desktop/request/1_2/t084',)",
            "PORTALS|create_out=CREATERC=0",
            "PORTALS|create_out=POST_FRONTEND=41",
            "PORTALS|create_out=POST_EXE=/usr/libexec/xdg-desktop-portal POST_COMM=xdg-desktop-por",
            "PORTALS|logout_wait_done=yes",
            "PORTALS|fixture_wait_done=yes",
            "PORTALS|fixture_survivor=123 pipewire-pulse",
            "PORTALS|end=yes",
            "PORTALS|guest_rc=0",
        ]
        .join("\n")
    }

    fn failed(text: &str, id: &str) -> Vec<String> {
        check_transcript(text, id).into_iter().filter(|(ok, _)| !ok).map(|(_, d)| d).collect()
    }

    fn fails_with(t: &str, needle: &str) {
        let f = failed(t, ID);
        assert!(f.iter().any(|d| d.contains(needle)), "expected failure containing {needle:?}, got {f:?}");
    }

    #[test]
    fn good_transcript_passes_every_runtime_check() {
        let f = failed(&good(), ID);
        assert!(f.is_empty(), "{f:?}");
    }

    #[test]
    fn missing_login_fails() {
        let t = good().replace("PORTALS|login=yes", "");
        fails_with(&t, "a login of the account reaches sway");
    }

    #[test]
    fn negative_control_must_fail_for_the_right_reason_and_carry_a_valid_rc() {
        let t = good().replace("PORTALS|cast_no_backend_line=CALLRC=1", "PORTALS|cast_no_backend_line=CALLRC=0");
        fails_with(&t, "must fail, observed CALLRC=0");
        let t = good().replace("PORTALS|cast_no_backend_line=CALLRC=1", "PORTALS|cast_no_backend_line=CALLRC=");
        fails_with(&t, "not a valid integer return code");
        let t = good().replace("PORTALS|cast_no_backend_line=CALLRC=1", "PORTALS|cast_no_backend_line=CALLRC=abc");
        fails_with(&t, "not a valid integer return code");
        let t = good().replace("PORTALS|cast_no_backend_line=CALLRC=1", "PORTALS|cast_no_backend_line=busctl error");
        fails_with(&t, "CALLRC= was not observed");
        let t = format!("{}\nPORTALS|cast_no_backend_line=CALLRC=2", good());
        fails_with(&t, "appears 2 times");
    }

    #[test]
    fn restored_and_positive_cast_require_valid_zero_rc() {
        let t = good().replace("PORTALS|cast_restored_line=CALLRC=0", "PORTALS|cast_restored_line=CALLRC=1");
        fails_with(&t, "answers again (CALLRC=1)");
        let t = good().replace("PORTALS|cast_line=CALLRC=0", "PORTALS|cast_line=CALLRC=");
        fails_with(&t, "Done-check: the ScreenCast portal answers through the wlroots backend");
    }

    #[test]
    fn changed_frontend_pid_fails() {
        let t = good().replace("PORTALS|create_out=POST_FRONTEND=41", "PORTALS|create_out=POST_FRONTEND=42");
        fails_with(&t, "frontend PID is unchanged");
    }

    #[test]
    fn malformed_frontend_identity_or_missing_rc_fails() {
        let t = good().replace("PRE_EXE=/usr/libexec/xdg-desktop-portal PRE_COMM=xdg-desktop-por", "PRE_EXE=/usr/libexec/xdg-desktop-portal");
        fails_with(&t, "PRE_EXE= line lacks PRE_COMM=");
        let t = good().replace("POST_EXE=/usr/libexec/xdg-desktop-portal POST_COMM=xdg-desktop-por", "POST_EXE=/usr/bin/other POST_COMM=other");
        fails_with(&t, "the frontend identity after CreateSession");
        let t = good().replace("PORTALS|create_out=POST_EXE=/usr/libexec/xdg-desktop-portal POST_COMM=xdg-desktop-por\n", "");
        fails_with(&t, "POST_EXE= was not observed");
        let t = good().replace("PORTALS|create_out=CREATERC=0\n", "");
        fails_with(&t, "CREATERC= was not observed");
        let t = good().replace("/org/freedesktop/portal/desktop/request/1_2/t084", "/tmp/not-a-request");
        fails_with(&t, "request object path");
    }

    #[test]
    fn configuration_and_interface_membership_are_checked_from_raw_lines() {
        let t = good().replace("PORTALS|portals_conf=org.freedesktop.impl.portal.ScreenCast=wlr\n", "");
        fails_with(&t, "names wlr for ScreenCast");
        let t = good().replace("PORTALS|iface_out=  interface org.freedesktop.portal.ScreenCast", "PORTALS|iface_out=  interface org.freedesktop.portal.Screenshot");
        fails_with(&t, "the frontend offers ScreenCast");
        fails_with(&t, "does not register Screenshot");
        let t = good().replace("PORTALS|pw_out=Dummy-Driver", "PORTALS|pw_out=other");
        fails_with(&t, "PipeWire Dummy-Driver");
    }

    #[test]
    fn logout_and_fixture_use_raw_survivor_observations() {
        let t = format!("{}\nPORTALS|logout_survivor=44 pipewire-pulse", good());
        fails_with(&t, "the logout ends PipeWire");
        let t = good().replace("PORTALS|logout_wait_done=yes\n", "");
        fails_with(&t, "logout probe completed");
        let t = good().replace("PORTALS|fixture_survivor=123 pipewire-pulse\n", "");
        fails_with(&t, "a surviving pipewire-pulse is observed");
        let t = good().replace("PORTALS|fixture_survivor=123 pipewire-pulse", "PORTALS|fixture_survivor=123 other-daemon");
        fails_with(&t, "a surviving pipewire-pulse is observed");
    }

    #[test]
    fn pulse_and_xdg_open_require_valid_zero_rc() {
        let t = good().replace("PORTALS|pulse_line=PULSE_RC=0", "PORTALS|pulse_line=PULSE_RC=1");
        fails_with(&t, "PulseAudio socket of pipewire-pulse");
        let t = good().replace("PORTALS|xdg_open_line=OPENED=0", "PORTALS|xdg_open_line=OPENED=");
        fails_with(&t, "xdg-open exits successfully on the host");
        let t = good().replace("PORTALS|chromium_opened=https://portal.example.test/", "PORTALS|chromium_opened=");
        fails_with(&t, "received the opened URL");
    }

    #[test]
    fn duplicate_marker_is_a_failure_not_a_pass() {
        let t = format!("{}\nPORTALS|guest_rc=0", good());
        fails_with(&t, "appears 2 times");
    }

    #[test]
    fn wrong_product_prefix_in_config_dirs_fails() {
        let t = good().replace("/usr/share/rangos-test/xdg:", "/usr/share/other/xdg:");
        fails_with(&t, "XDG_CONFIG_DIRS");
    }

    #[test]
    fn only_the_required_config_dirs_value_is_read_and_unrelated_variables_do_not_pass() {
        // The synthetic transcript carries only the one required value, no other
        // environment variable: the predicate still passes on the whitelisted observation.
        let f = failed(&good(), ID);
        assert!(f.is_empty(), "{f:?}");
        // An unrelated variable emitted in the observation slot is not a valid config dirs value.
        let t = good().replace(
            "PORTALS|frontend_config_dirs=/usr/share/rangos-test/xdg:/etc/xdg",
            "PORTALS|frontend_config_dirs=SECRET_TOKEN=not-a-config-dir",
        );
        fails_with(&t, "XDG_CONFIG_DIRS");
        // A missing required value fails even if some other unrelated line is present.
        let t = good()
            .replace("PORTALS|frontend_config_dirs=/usr/share/rangos-test/xdg:/etc/xdg\n", "")
            .replace("PORTALS|end=yes", "PORTALS|frontend_env=UNRELATED=value\nPORTALS|end=yes");
        fails_with(&t, "XDG_CONFIG_DIRS");
    }

    #[test]
    fn collector_preserves_nul_record_boundaries_with_a_multiline_unrelated_value() {
        use std::process::{Command, Stdio};
        let base = std::env::temp_dir().join(format!("portals-collector-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let env = base.join("environ");
        // An unrelated variable whose value contains a newline and a line that looks like
        // the required record, followed by the real XDG_CONFIG_DIRS record.
        let records: &[u8] =
            b"UNRELATED=first\nXDG_CONFIG_DIRS=/not-the-frontend\nrest\0XDG_CONFIG_DIRS=/usr/share/rangos-test/xdg:/etc/xdg\0LANG=C\0";
        std::fs::write(&env, records).unwrap();
        let input = std::fs::File::open(&env).unwrap();
        let output = Command::new("xargs")
            .args(["-0", "sh", "-c", COLLECTOR, "sh"])
            .stdin(Stdio::from(input))
            .output()
            .unwrap();
        assert!(output.status.success(), "collector failed: {:?}", output);
        let text = String::from_utf8_lossy(&output.stdout);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines, vec!["/usr/share/rangos-test/xdg:/etc/xdg"], "unexpected collector output {text:?}");
        assert!(!text.contains("/not-the-frontend"), "multiline unrelated value leaked: {text:?}");
        let _ = std::fs::remove_dir_all(&base);
    }
}
