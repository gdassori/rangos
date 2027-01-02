//! The watcher of the battery, `os-battery` (F106, plan/design/03-base-system.md D03.7): a name
//! of the `rang` binary, which cron starts as root on the installed system every minute.
//!
//! While the machine lives on its battery
//! - from 10 % down it writes the notice, `/run/os/battery.notice`, which a login shell and the
//!   launcher show, and a desktop that is running gets it once as a notification;
//! - at 4 % it puts the machine to sleep, which keeps what is open for as long as the battery
//!   lasts. Who wakes it without a charger has the time of one percent: it sleeps again at 3 %,
//!   at 2 % and at 1 %, and not every minute.
//!
//! With the charger in, the notice goes at once: the udev rule for power supplies runs `rang
//! power auto`, which ends with `charger`. Only this program puts the machine to sleep: what
//! udev starts must be over soon.
use crate::{deskd, diskwatch, pkg, power};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// The name this runs under: a link to `/usr/bin/rang` in `/usr/libexec/os`.
pub const NAME: &str = "os-battery";
/// What a login shell shows (`/etc/profile.d/diskwatch.sh`), and the launcher above its box
/// (`session-tty`, `resident.rs`).
const NOTICE: &str = "run/os/battery.notice";
/// The percentage at which the machine was put to sleep last.
const SLEPT: &str = "run/os/battery.slept";

const WARN: u64 = 10;
const SLEEP: u64 = 4;

/// What there is to do about a battery that loses power.
#[derive(Debug, PartialEq)]
struct Step {
    notice: String,
    sleep: bool,
}

/// `None`: nothing, there is enough left. `slept`: the percentage at which the machine was put
/// to sleep last, since it was above `SLEEP` or had a charger.
fn judge(percent: u64, slept: Option<u64>, can_sleep: bool) -> Option<Step> {
    if percent > WARN {
        return None;
    }
    let then = match percent {
        _ if !can_sleep => "This machine cannot sleep: save your work before the battery is empty.".to_string(),
        0 => "The machine goes to sleep to keep your work.".to_string(),
        1..=SLEEP => format!("The machine goes to sleep to keep your work, and again at {} %.", percent - 1),
        _ => format!("At {SLEEP} % the machine goes to sleep."),
    };
    Some(Step {
        notice: format!("The battery is at {percent} %: connect the charger. {then}\n"),
        sleep: can_sleep && percent <= SLEEP && slept.is_none_or(|at| percent < at),
    })
}

/// The percentage of a battery that loses power; `None` with a charger that keeps up, without a
/// battery, and where the kernel does not say. A charger that is too weak does not count.
fn losing(root: &Path) -> Option<u64> {
    let (ac, battery) = power::supplies(root);
    battery.filter(|b| b.status == "discharging" || (ac == Some(false) && b.status != "charging")).map(|b| b.percent)
}

/// Takes the notice away when it does not hold any more.
pub fn charger(root: &Path) {
    if losing(root).is_none_or(|percent| percent > WARN) {
        let _ = std::fs::remove_file(root.join(NOTICE));
    }
}

/// `tell`: says something once, on the desktop and in the log. `sleep`: puts the machine to sleep.
fn watch(root: &Path, tell: &mut dyn FnMut(&str), sleep: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
    let (notice, slept) = (root.join(NOTICE), root.join(SLEPT));
    let percent = losing(root);
    if percent.is_none_or(|p| p > SLEEP) {
        let _ = std::fs::remove_file(&slept);
    }
    let at = std::fs::read_to_string(&slept).ok().and_then(|s| s.trim().parse().ok());
    let Some(step) = percent.and_then(|p| judge(p, at, power::can_suspend(root).is_ok())) else {
        charger(root);
        return Ok(());
    };
    let known = notice.exists();
    diskwatch::write_notice(&notice, &step.notice).map_err(|e| format!("{}: {e}", notice.display()))?;
    if !known || step.sleep {
        tell(step.notice.trim_end());
    }
    if step.sleep {
        // Before the sleep: what comes after it runs when the machine is awake again.
        diskwatch::write_notice(&slept, &format!("{}\n", percent.unwrap_or_default())).map_err(|e| format!("{}: {e}", slept.display()))?;
        sleep().inspect_err(|_| drop(std::fs::remove_file(&slept)))?;
    }
    Ok(())
}

/// In the system log, and on the desktop of everybody who has one.
fn tell(text: &str) {
    let _ = Command::new("logger").args(["-t", NAME, "-p", "daemon.warning", "--", text]).stdin(Stdio::null()).status();
    let users = std::fs::read_dir("/run/user").into_iter().flatten().flatten();
    for uid in users.filter_map(|d| d.file_name().to_str()?.parse().ok()) {
        deskd::tell(uid, text);
    }
}

pub fn run(args: &[String], err: &mut dyn Write) -> u8 {
    if !args.is_empty() {
        let _ = writeln!(err, "usage: {NAME}");
        return 2;
    }
    if !pkg::is_root() {
        let _ = writeln!(err, "{NAME}: only root can do this; cron runs it every minute");
        return 3;
    }
    match watch(Path::new("/"), &mut tell, &mut || power::login_manager("suspend")) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "{NAME}: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A made-up root directory with a battery in it.
    struct Fake(PathBuf);

    impl Fake {
        fn new(name: &str) -> Fake {
            let d = std::env::temp_dir().join(format!("rang-battery-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            let f = Fake(d);
            f.put("sys/power/state", "freeze mem").put("usr/bin/loginctl", "");
            f.put("sys/class/power_supply/AC/type", "Mains").put("sys/class/power_supply/BAT0/type", "Battery");
            f
        }

        fn put(&self, path: &str, text: &str) -> &Fake {
            let p = self.0.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, format!("{text}\n")).unwrap();
            self
        }

        fn battery(&self, percent: u64, status: &str, mains: &str) -> &Fake {
            self.put("sys/class/power_supply/AC/online", mains);
            self.put("sys/class/power_supply/BAT0/capacity", &percent.to_string()).put("sys/class/power_supply/BAT0/status", status)
        }

        fn notice(&self) -> Option<String> {
            std::fs::read_to_string(self.0.join(NOTICE)).ok()
        }

        /// One start of the watcher: what it told, and whether it put the machine to sleep.
        fn minute(&self) -> (Vec<String>, bool) {
            let (mut told, mut slept) = (vec![], false);
            watch(&self.0, &mut |t| told.push(t.to_string()), &mut || {
                slept = true;
                Ok(())
            })
            .unwrap();
            (told, slept)
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn from_ten_percent_down_there_is_a_notice_and_it_is_told_once() {
        let f = Fake::new("warn");
        assert_eq!((f.battery(11, "Discharging", "0").minute(), f.notice()), ((vec![], false), None));
        let ten = "The battery is at 10 %: connect the charger. At 4 % the machine goes to sleep.";
        assert_eq!(f.battery(10, "Discharging", "0").minute(), (vec![ten.to_string()], false));
        assert_eq!(f.notice(), Some(format!("{ten}\n")));
        assert_eq!(f.battery(9, "Discharging", "0").minute(), (vec![], false));
        assert!(f.notice().unwrap().starts_with("The battery is at 9 %"));
        assert_eq!((f.battery(9, "Charging", "1").minute(), f.notice()), ((vec![], false), None));
        assert_eq!(f.battery(9, "Discharging", "0").minute().0.len(), 1, "told again after a charger");
    }

    #[test]
    fn at_four_percent_it_sleeps_and_again_only_at_every_percent_less() {
        let f = Fake::new("sleep");
        f.battery(5, "Discharging", "0").minute();
        let (told, slept) = f.battery(4, "Discharging", "0").minute();
        assert_eq!((told.len(), slept), (1, true));
        assert!(told[0].ends_with("and again at 3 %."), "{told:?}");
        assert_eq!(f.minute(), (vec![], false), "woken without a charger: there is the time of one percent");
        assert!(f.battery(3, "Discharging", "0").minute().1);
        assert!(!f.battery(4, "Discharging", "0").minute().1, "the number may waver");
        assert!(f.battery(0, "Discharging", "0").minute().1);
        // With a charger in between it starts anew.
        assert_eq!((f.battery(2, "Charging", "1").minute(), f.notice()), ((vec![], false), None));
        assert!(f.battery(4, "Discharging", "0").minute().1);
    }

    #[test]
    fn a_sleep_that_was_refused_is_asked_for_again() {
        let f = Fake::new("refused");
        f.battery(4, "Discharging", "0");
        assert_eq!(watch(&f.0, &mut |_| (), &mut || Err("no".into())), Err("no".into()));
        assert!(f.minute().1);
    }

    #[test]
    fn a_machine_that_cannot_sleep_says_so() {
        let f = Fake::new("awake");
        f.put("sys/power/state", "disk").battery(3, "Discharging", "0");
        assert!(!f.minute().1);
        assert!(f.notice().unwrap().contains("This machine cannot sleep: save your work"));
    }

    #[test]
    fn what_loses_power_is_what_the_kernel_says() {
        let f = Fake::new("losing");
        for (status, mains, expected) in [
            ("Discharging", "0", Some(7)),
            ("Discharging", "1", Some(7)), // a charger that is too weak
            ("Not charging", "1", None),
            ("Not charging", "0", Some(7)),
            ("Unknown", "0", Some(7)),
            ("Charging", "0", None), // the event of the charger comes a moment later
            ("Full", "1", None),
        ] {
            assert_eq!(losing(&f.battery(7, status, mains).0), expected, "{status} {mains}");
        }
        std::fs::remove_dir_all(f.0.join("sys/class/power_supply/BAT0")).unwrap();
        assert_eq!(losing(&f.0), None);
    }

    #[test]
    fn the_charger_takes_the_notice_away_and_a_low_battery_keeps_it() {
        let f = Fake::new("charger");
        f.battery(8, "Discharging", "0").minute();
        charger(&f.0);
        assert!(f.notice().is_some());
        f.battery(8, "Charging", "1");
        charger(&f.0);
        assert_eq!(f.notice(), None);
    }
}
