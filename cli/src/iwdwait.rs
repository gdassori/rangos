//! `iwd-wait` (F126, F182, D03.5): iwd starts when NetworkManager has asked for it. Another name of
//! `rang` (`bin/rang.rs`), for `start_pre` in `/etc/conf.d/iwd`, on the medium and the disk.
//!
//! NetworkManager asks for iwd on D-Bus before it takes its own name there, and the bus lets it wait
//! for iwd. Then it has iwd's list of objects before iwd can have joined a network: one that is joined
//! while it reads the list it misses. Without a radio, or without NetworkManager, nothing waits.
//!
//! Exit status: 0, whatever came of it: iwd starts all the same.
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const NAME: &str = "iwd-wait";

const AT_MOST: Duration = Duration::from_secs(10);
const AGAIN: Duration = Duration::from_millis(100);
const ON_BUS: [&str; 7] = [
    "--system",
    "--print-reply",
    "--dest=org.freedesktop.DBus",
    "--reply-timeout=2000",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus.NameHasOwner",
    "string:org.freedesktop.NetworkManager",
];

pub fn run(args: &[String], err: &mut dyn Write) -> u8 {
    if !args.is_empty() {
        let _ = writeln!(err, "usage: {NAME}");
        return 2;
    }
    let began = Instant::now();
    wait(
        &mut || expected(Path::new("/")),
        &mut || on_bus(Command::new("/usr/bin/dbus-send").args(ON_BUS)),
        &mut || began.elapsed(),
        &mut || std::thread::sleep(AGAIN),
        err,
    );
    0
}

fn wait(expected: &mut dyn FnMut() -> bool, on_bus: &mut dyn FnMut() -> bool, elapsed: &mut dyn FnMut() -> Duration, pause: &mut dyn FnMut(), err: &mut dyn Write) {
    while expected() && !on_bus() {
        if elapsed() >= AT_MOST {
            let _ = writeln!(err, "NetworkManager is not on the bus after {} s: iwd starts all the same", AT_MOST.as_secs());
            return;
        }
        pause();
    }
}

/// Is there a radio, and has the service of NetworkManager been started?
fn expected(root: &Path) -> bool {
    std::fs::read_dir(root.join("sys/class/ieee80211")).is_ok_and(|mut d| d.next().is_some()) && root.join("run/openrc/started/networkmanager").exists()
}

fn on_bus(ask: &mut Command) -> bool {
    let out = ask.stdin(Stdio::null()).stderr(Stdio::null()).output();
    out.is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim() == "boolean true"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fs;

    /// Runs `wait`: NetworkManager is on the bus from the `there`th question on, and ends after `lives` looks.
    /// Returns how often it was asked for, and what was said.
    fn waited(there: u32, lives: u32) -> (u32, String) {
        let (asked, looks, clock, mut err) = (Cell::new(0), Cell::new(0), Cell::new(Duration::ZERO), vec![]);
        wait(
            &mut || looks.replace(looks.get() + 1) < lives,
            &mut || {
                asked.set(asked.get() + 1);
                asked.get() >= there
            },
            &mut || clock.get(),
            &mut || clock.set(clock.get() + AGAIN),
            &mut err,
        );
        (asked.get(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn it_goes_on_as_soon_as_networkmanager_is_there_and_not_before() {
        assert_eq!(waited(1, 1000), (1, String::new()));
        assert_eq!(waited(30, 1000), (30, String::new()));
    }

    #[test]
    fn it_does_not_wait_for_a_service_that_is_not_started_or_has_ended() {
        assert_eq!(waited(5, 0), (0, String::new()));
        assert_eq!(waited(1000, 7), (7, String::new()));
    }

    #[test]
    fn it_ends_with_a_line_when_networkmanager_hangs() {
        let (asked, said) = waited(u32::MAX, u32::MAX);
        assert_eq!(asked, 101);
        assert!(said.starts_with("NetworkManager is not on the bus after 10 s: ") && said.ends_with("the same\n"), "{said}");
    }

    #[test]
    fn a_radio_and_a_started_networkmanager_are_both_needed() {
        let root = std::env::temp_dir().join(format!("iwd-wait-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert!(!expected(&root), "nothing there");
        fs::create_dir_all(root.join("sys/class/ieee80211")).unwrap();
        fs::create_dir_all(root.join("run/openrc/started")).unwrap();
        fs::write(root.join("run/openrc/started/networkmanager"), "").unwrap();
        assert!(!expected(&root), "no radio");
        fs::create_dir(root.join("sys/class/ieee80211/phy0")).unwrap();
        assert!(expected(&root));
        fs::remove_file(root.join("run/openrc/started/networkmanager")).unwrap();
        assert!(!expected(&root), "no NetworkManager");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_a_clear_yes_of_the_bus_counts() {
        let says = |script: &str| on_bus(Command::new("/bin/sh").args(["-c", script]));
        assert!(says("echo 'method return time=1.2 sender=x'; echo '   boolean true'"));
        assert!(!says("echo '   boolean false'"));
        assert!(!says("echo '   boolean true'; exit 1"), "a failed question");
        assert!(!says("echo 'boolean true' >&2"));
        assert!(!on_bus(&mut Command::new("/nonexistent/dbus-send")));
    }
}
