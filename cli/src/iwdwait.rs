//! `iwd-wait` (F126, D03.5): NetworkManager starts when iwd is on the bus. Another name of `rang`
//! (`bin/rang.rs`), for `start_pre` in `/etc/conf.d/networkmanager`, on the medium and the disk.
//!
//! With a Wi-Fi radio in the machine, NetworkManager asks for iwd on D-Bus once. If iwd is not there
//! yet, there is no Wi-Fi until NetworkManager is started again, and OpenRC, which starts iwd first,
//! does not wait for it to be there. Without a radio, or when iwd does not run, nothing waits.
//!
//! Exit status: 0, whatever came of it: NetworkManager starts all the same, for the wired network.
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
    "string:net.connman.iwd",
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
            let _ = writeln!(err, "iwd is not on the bus after {} s: there may be no Wi-Fi until this service is started again", AT_MOST.as_secs());
            return;
        }
        pause();
    }
}

/// Is there a radio, and an iwd that runs? A program that starts iwd under its name counts.
fn expected(root: &Path) -> bool {
    let filled = |dir: &str| std::fs::read_dir(root.join(dir)).is_ok_and(|mut d| d.next().is_some());
    filled("sys/class/ieee80211")
        && std::fs::read_dir(root.join("proc")).into_iter().flatten().flatten().any(|p| {
            p.file_name().as_encoded_bytes().first().is_some_and(u8::is_ascii_digit)
                && std::fs::read(p.path().join("comm")).is_ok_and(|name| name == b"iwd\n")
        })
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

    /// Runs `wait`: iwd is on the bus from the `there`th question on, and ends after `lives` looks.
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
    fn it_goes_on_as_soon_as_iwd_is_there_and_not_before() {
        assert_eq!(waited(1, 1000), (1, String::new()));
        assert_eq!(waited(30, 1000), (30, String::new()));
    }

    #[test]
    fn it_does_not_wait_for_an_iwd_that_does_not_run_or_has_ended() {
        assert_eq!(waited(5, 0), (0, String::new()));
        assert_eq!(waited(1000, 7), (7, String::new()));
    }

    #[test]
    fn it_ends_with_a_line_when_iwd_hangs() {
        let (asked, said) = waited(u32::MAX, u32::MAX);
        assert_eq!(asked, 101);
        assert!(said.starts_with("iwd is not on the bus after 10 s: ") && said.ends_with("again\n"), "{said}");
    }

    #[test]
    fn a_radio_and_a_running_iwd_are_both_needed() {
        let root = std::env::temp_dir().join(format!("iwd-wait-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let proc = |pid: &str, comm: &str| {
            fs::create_dir_all(root.join("proc").join(pid)).unwrap();
            fs::write(root.join("proc").join(pid).join("comm"), comm).unwrap();
        };
        assert!(!expected(&root), "nothing there");
        fs::create_dir_all(root.join("sys/class/ieee80211")).unwrap();
        proc("12", "iwd\n");
        assert!(!expected(&root), "no radio");
        fs::create_dir(root.join("sys/class/ieee80211/phy0")).unwrap();
        assert!(expected(&root));
        for other in ["iwd-wait\n", "iwctl\n", ""] {
            proc("12", other);
            assert!(!expected(&root), "{other:?}");
        }
        proc("irq", "iwd\n");
        assert!(!expected(&root), "no process");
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
