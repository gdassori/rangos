//! Substantive checks of the T08.4 portals and boxed-apps test (compiled with rustc by
//! test/portals.sh; the legacy VM driver only boots the desktop image and sends the guest
//! script, which emits tagged `PORTALS|<key>=<value>` lines here).
//!
//! Two arguments: the product id and the repository root. The checker reads the source and
//! recipe under the root for the static checks (recipe/lock package set, portals.conf,
//! session-sway wiring, the Rust os-session-audio and its links, build/installer copies,
//! the wlr portal service) and reads the guest transcript from stdin for every runtime
//! assertion. `#[cfg(test)]` fixtures cover missing markers, failed evidence and the
//! logout predicate's positive/negative control.
use std::collections::HashMap;
use std::io::{self, Read};
use std::process::ExitCode;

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

    fn one(&'a self, key: &str) -> Result<&'a str, String> {
        match self.0.get(key).map(|v| v.as_slice()) {
            Some([one]) => Ok(*one),
            Some(many) => Err(format!("marker PORTALS|{key}= appears {} times, expected once", many.len())),
            None => Err(format!("required marker PORTALS|{key}= is missing")),
        }
    }

    fn maybe(&'a self, key: &str) -> Option<&'a str> {
        self.0.get(key).and_then(|v| v.last().copied())
    }
}

fn check(out: &mut Vec<(bool, String)>, good: bool, desc: impl Into<String>) {
    out.push((good, desc.into()));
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
fn check_static(root: &str, id: &str, out: &mut Vec<(bool, String)>) {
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
    check(
        out,
        portals.lines().any(|l| l.trim() == "org.freedesktop.impl.portal.ScreenCast=wlr"),
        "portals.conf names wlr for ScreenCast",
    );
    check(
        out,
        portals.lines().any(|l| l.trim() == "org.freedesktop.impl.portal.Screenshot=wlr"),
        "portals.conf names wlr for Screenshot",
    );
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
    check(
        out,
        build.contains("xdg-desktop-portal/portals.conf"),
        "build.sh installs portals.conf where the frontend looks",
    );
    let installer = text(root, "overlay/usr/sbin/installer");
    check(
        out,
        installer.contains("xdg-desktop-portal/portals.conf"),
        "the installer copies portals.conf to an installed system",
    );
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
    let _ = id;
}

/// Runtime assertions over the guest transcript (pure: fixtures exercise it directly).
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
    one(&mut out, "conf_screencast", "yes", "the product's portals.conf names wlr for ScreenCast");
    one(&mut out, "conf_screenshot", "yes", "the product's portals.conf names wlr for Screenshot");
    one(&mut out, "pw_nodes", "yes", "Done-check: pw-cli ls Node lists the PipeWire nodes of the session");
    one(&mut out, "pw_driver", "yes", "Done-check: pw-cli ls Node lists the PipeWire Dummy-Driver");
    one(&mut out, "pulse_socket", "yes", "the PulseAudio socket of pipewire-pulse is in the runtime directory");
    one(&mut out, "frontend_screencast", "yes", "the frontend offers ScreenCast");
    one(&mut out, "frontend_screenshot", "absent", "the frontend does not register Screenshot without an Access backend");
    one(&mut out, "cast_rc", "0", "Done-check: the ScreenCast portal answers through the wlroots backend (its properties)");
    match f.one("frontend_config_dirs") {
        Ok(v) => check(
            &mut out,
            v.starts_with(&format!("XDG_CONFIG_DIRS=/usr/share/{id}/xdg:")),
            format!("the portal frontend runs with the product's directory first in XDG_CONFIG_DIRS ({v})"),
        ),
        Err(e) => check(&mut out, false, format!("the portal frontend runs with the product's directory first in XDG_CONFIG_DIRS: {e}")),
    }
    match f.one("cast_no_backend_rc") {
        Ok(v) => check(&mut out, v != "0", format!("negative control: without the wlr portal the ScreenCast read finds no backend (rc {v})")),
        Err(e) => check(&mut out, false, format!("negative control: without the wlr portal the ScreenCast read finds no backend: {e}")),
    }
    one(&mut out, "cast_restored_rc", "0", "and with the wlr portal back the ScreenCast read answers again");
    one(&mut out, "xdg_open_rc", "0", "xdg-open exits successfully on the host");
    one(&mut out, "chromium_seen", "yes", "Done-check: xdg-open opens a link with Chromium");
    match f.one("chromium_opened") {
        Ok(v) => check(
            &mut out,
            v.contains("https://portal.example.test/"),
            format!("the Chromium stand-in handler received the opened URL ({v:?})"),
        ),
        Err(e) => check(&mut out, false, format!("the Chromium stand-in handler received the opened URL: {e}")),
    }
    one(&mut out, "create_rc", "0", "ScreenCast.CreateSession initiates a request (CREATERC=0)");
    one(&mut out, "create_request", "yes", "ScreenCast.CreateSession returns a request object path");
    let pre = f.one("pre_frontend");
    let post = f.one("post_frontend");
    match (pre, post) {
        (Ok(pre), Ok(post)) => {
            check(&mut out, !pre.trim().is_empty(), format!("a portal frontend process exists before CreateSession ({pre:?})"));
            check(&mut out, pre.trim() == post.trim(), format!("the frontend PID is unchanged across CreateSession ({pre:?} -> {post:?})"));
        }
        (a, b) => check(
            &mut out,
            false,
            format!("the frontend PID before/after CreateSession is readable ({a:?} -> {b:?})"),
        ),
    }
    for (key, desc) in [
        ("pre_exe", "the frontend executable before CreateSession is /usr/libexec/xdg-desktop-portal"),
        ("post_exe", "the frontend executable after CreateSession is /usr/libexec/xdg-desktop-portal"),
    ] {
        one(&mut out, key, "/usr/libexec/xdg-desktop-portal", desc);
    }
    for (key, desc) in [
        ("pre_comm", "the frontend command name before CreateSession is xdg-desktop-por"),
        ("post_comm", "the frontend command name after CreateSession is xdg-desktop-por"),
    ] {
        one(&mut out, key, "xdg-desktop-por", desc);
    }
    one(&mut out, "logout_status", "LOOKED", "the logout ends PipeWire, WirePlumber and pipewire-pulse with the session");
    match f.one("fixture_status") {
        Ok(v) => check(
            &mut out,
            v == "TIMEOUT",
            format!("fixture: a surviving pipewire-pulse is detected as TIMEOUT, not LOOKED ({v:?})"),
        ),
        Err(e) => check(&mut out, false, format!("fixture: a surviving pipewire-pulse is detected as TIMEOUT: {e}")),
    }
    match f.one("fixture_survivors") {
        Ok(v) => check(
            &mut out,
            v.contains("pipewire-pulse"),
            format!("fixture: the surviving pipewire-pulse is named ({v:?})"),
        ),
        Err(e) => check(&mut out, false, format!("fixture: the surviving pipewire-pulse is named: {e}")),
    }
    let _ = f.maybe("end");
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
            "PORTALS|conf_screencast=yes",
            "PORTALS|conf_screenshot=yes",
            "PORTALS|pw_nodes=yes",
            "PORTALS|pw_driver=yes",
            "PORTALS|pulse_socket=yes",
            "PORTALS|frontend_screencast=yes",
            "PORTALS|frontend_screenshot=absent",
            "PORTALS|cast_rc=0",
            "PORTALS|frontend_config_dirs=XDG_CONFIG_DIRS=/usr/share/rangos-test/xdg:/etc/xdg",
            "PORTALS|cast_no_backend_rc=1",
            "PORTALS|cast_restored_rc=0",
            "PORTALS|xdg_open_rc=0",
            "PORTALS|chromium_seen=yes",
            "PORTALS|chromium_opened=https://portal.example.test/",
            "PORTALS|create_rc=0",
            "PORTALS|create_request=yes",
            "PORTALS|pre_frontend=41",
            "PORTALS|post_frontend=41",
            "PORTALS|pre_exe=/usr/libexec/xdg-desktop-portal",
            "PORTALS|pre_comm=xdg-desktop-por",
            "PORTALS|post_exe=/usr/libexec/xdg-desktop-portal",
            "PORTALS|post_comm=xdg-desktop-por",
            "PORTALS|logout_status=LOOKED",
            "PORTALS|fixture_status=TIMEOUT",
            "PORTALS|fixture_survivors=123 pipewire-pulse",
            "PORTALS|end=yes",
            "PORTALS|guest_rc=0",
        ]
        .join("\n")
    }

    fn failed(text: &str, id: &str) -> Vec<String> {
        check_transcript(text, id).into_iter().filter(|(ok, _)| !ok).map(|(_, d)| d).collect()
    }

    #[test]
    fn good_transcript_passes_every_runtime_check() {
        assert!(failed(&good(), ID).is_empty(), "{:?}", failed(&good(), ID));
    }

    #[test]
    fn missing_login_fails() {
        let t = good().replace("PORTALS|login=yes", "");
        assert!(failed(&t, ID).iter().any(|d| d.contains("a login of the account reaches sway")));
    }

    #[test]
    fn negative_control_must_not_succeed() {
        let t = good().replace("PORTALS|cast_no_backend_rc=1", "PORTALS|cast_no_backend_rc=0");
        assert!(failed(&t, ID).iter().any(|d| d.contains("negative control")));
    }

    #[test]
    fn changed_frontend_pid_fails() {
        let t = good().replace("PORTALS|post_frontend=41", "PORTALS|post_frontend=42");
        assert!(failed(&t, ID).iter().any(|d| d.contains("frontend PID is unchanged")));
    }

    #[test]
    fn fixture_must_report_timeout_and_pipewire_pulse() {
        let t = good().replace("PORTALS|fixture_status=TIMEOUT", "PORTALS|fixture_status=LOOKED");
        assert!(failed(&t, ID).iter().any(|d| d.contains("fixture: a surviving pipewire-pulse")));
        let t = good().replace("PORTALS|fixture_survivors=123 pipewire-pulse", "PORTALS|fixture_survivors=");
        assert!(failed(&t, ID).iter().any(|d| d.contains("surviving pipewire-pulse is named")));
    }

    #[test]
    fn duplicate_marker_is_a_failure_not_a_pass() {
        let t = format!("{}\nPORTALS|cast_rc=1", good());
        assert!(failed(&t, ID).iter().any(|d| d.contains("appears 2 times")));
    }

    #[test]
    fn wrong_product_prefix_in_config_dirs_fails() {
        let t = good().replace("/usr/share/rangos-test/xdg:", "/usr/share/other/xdg:");
        assert!(failed(&t, ID).iter().any(|d| d.contains("XDG_CONFIG_DIRS")));
    }
}
