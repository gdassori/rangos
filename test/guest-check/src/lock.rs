// SPDX-License-Identifier: Apache-2.0
//! T08.25: the lock screen of the desktop.
//!
//! - `lock`, on an installed disk with the desktop (test/desktop_installed.py), while the window of a
//!   terminal that writes every key to a file has the keyboard: the key, a wrong password and the
//!   right one; the row of the launcher; `rang lock` itself, a locker that dies, idleness, the sleep.
//!   It ends with the screen open, and the window there.
//! - `lock-none`, on that disk without the packages of the desktop: it says what to do instead.
//! - `lock-live`, on the live medium, whose account has no password (test/vw_gui.py): nothing locks.
//!
//! What is typed is typed on the keyboard of the machine, and what is seen is in pictures of grim.
use crate::machine::{password, root, Ended, Machine};
use crate::tiles::{colour, Picture};
use crate::views::{desktop, user};
use crate::Report;

/// What the window in front was given (test/desktop_installed.py, `a_change_of_console`).
const KEYS: &str = "/tmp/keys";

struct Desk<'a> {
    m: &'a mut Machine,
    env: String,
    dir: String,
    password: String,
}

impl Desk<'_> {
    fn new(m: &mut Machine, password: String) -> Result<Desk<'_>, String> {
        let env = desktop(m)?;
        let dir = format!("/run/user/{}", user(m, "id -u")?.trim());
        Ok(Desk { m, env, dir, password })
    }

    fn run(&self, command: &str) -> Result<String, String> {
        user(self.m, &format!("{} {command}", self.env))
    }

    /// As the account, outside of its session, as in a login on another console.
    fn rang_lock(&self) -> Result<Ended, String> {
        self.m.end(self.m.start("rang lock")?, 30.0)
    }

    fn locked(&self) -> bool {
        std::fs::read_to_string(format!("{}/session-sway.locked", self.dir)).is_ok_and(|t| t == "locked\n")
    }

    fn locks(&self, secs: f64) -> bool {
        self.m.until(secs, || self.locked())
    }

    /// Types the password; whether it opened the screen.
    fn opens(&mut self) -> Result<bool, String> {
        self.m.rest(1.0);
        let line = format!("{}\n", self.password);
        self.m.types(&line)?;
        Ok(self.m.until(20.0, || !self.locked()))
    }

    fn lockers(&self) -> Vec<String> {
        let found = root(&["sh", "-c", "pgrep -x swaylock || true"]).unwrap_or_default();
        found.lines().map(str::to_string).collect()
    }

    /// What is on the screen, and what is wrong with it for a lock screen: the ring in the middle, and
    /// nowhere the ground of the terminal, which has the whole workspace.
    fn looks_wrong(&self) -> Result<Vec<String>, String> {
        let file = "/tmp/lock.ppm";
        self.run(&format!("grim -t ppm {file}"))?;
        let p = Picture::read(&std::fs::read(file).map_err(|e| e.to_string())?).ok_or("no picture of grim")?;
        let theme = self.run("rang theme --json")?;
        let (ground, card) = (colour(&theme, "background")?, colour(&theme, "card")?);
        let (x, y) = (p.w / 2, p.h / 2);
        let places = [("inside the ring", x, y, card), ("beside it", x + 200, y, ground), ("the corner, where the window was", p.w - 30, p.h - 30, ground)];
        let other = places.iter().filter(|(_, x, y, c)| p.at(*x, *y) != *c);
        Ok(other.map(|(what, x, y, c)| format!("{what} at {x},{y}: {:?}, not {c:?}", p.at(*x, *y))).collect())
    }

    fn powered(&self, on: bool) -> bool {
        self.run("swaymsg -r -t get_outputs").is_ok_and(|o| o.contains(&format!("\"power\": {on}")))
    }

    fn told(&self) -> String {
        let mark = std::fs::read(format!("{}/session-sway.locked", self.dir));
        format!("the mark: {:?}\n{}", mark.map(|m| String::from_utf8_lossy(&m).into_owned()), root(&["sh", "-c", "ps -o pid,ppid,user,args | grep -E 'swaylock|swayidle|lock --hold|sway ' | grep -v grep"]).unwrap_or_else(|e| e))
    }
}

/// How many keys the window has.
fn keys() -> usize {
    std::fs::read(KEYS).map_or(0, |k| k.len())
}

pub fn desk(m: &mut Machine, report: &mut Report) -> Result<(), String> {
    let password = password()?;
    let mut d = Desk::new(m, password)?;

    // The key. The window loses the keyboard, and writes that down.
    d.m.press(&["meta_l", "ctrl", "l"])?;
    let locked = d.locks(20.0);
    d.m.rest(1.5);
    let wrong = d.looks_wrong()?;
    report.check("T08.25: Mod+Ctrl+l locks the screen", locked, &d.told());
    report.check("T08.25: the picture of it has the ring, in the colours of the theme, and nothing of the window", wrong.is_empty(), &wrong.join("\n"));
    let before = keys();
    d.m.types("not it\n")?;
    d.m.rest(4.0);
    let (still, got) = (d.locked() && !d.lockers().is_empty(), keys() - before);
    report.check("T08.25: a wrong password leaves it locked, and the window gets none of the keys", still && got == 0, &format!("{got} keys\n{}", d.told()));
    let opened = d.opens()?;
    let ended = d.m.until(5.0, || d.lockers().is_empty());
    report.check("T08.25: the password of the account opens it", opened && ended, &d.told());
    d.m.types("x")?;
    let back = d.m.until(10.0, || std::fs::read(KEYS).is_ok_and(|k| k.ends_with(b"x")));
    report.check("T08.25: and the window is there as before, with the keyboard", back, &format!("{:?}", std::fs::read_to_string(KEYS)));

    // The launcher.
    d.run("rang launcher show")?;
    d.m.rest(2.0);
    d.m.types("lock\n")?;
    let locked = d.locks(20.0);
    let opened = d.opens()?;
    let windows = d.run("swaymsg -r -t get_tree")?.matches("\"app_id\": \"foot\"").count();
    report.check("T08.25: so does the row `lock` of the launcher, and it leaves no window behind", locked && opened && windows == 0, &format!("locked {locked}, opened {opened}, windows {windows}\n{}", d.told()));

    // The command, twice, and a locker that is killed.
    let first = d.rang_lock()?;
    let at_once = d.locked();
    let second = d.rang_lock()?;
    report.check("T08.25: rang lock ends with 0 when the screen is locked, and so does a second one", (first.code, at_once, second.code) == (Some(0), true, Some(0)), &format!("{}\n{}\n{}", first.told(), second.told(), d.told()));
    let killed = d.lockers();
    root(&["pkill", "-KILL", "-x", "swaylock"])?;
    let again = d.m.until(15.0, || d.lockers().iter().any(|p| !killed.contains(p)));
    d.m.rest(1.0);
    let (locked, wrong) = (d.locked(), d.looks_wrong()?);
    let opened = d.opens()?;
    report.check("T08.25: a locker that is killed opens nothing: another one takes its place, which the password opens", again && locked && wrong.is_empty() && opened, &format!("again {again}, locked {locked}, opened {opened}\n{}\n{}", wrong.join("\n"), d.told()));

    idle(&mut d, report)?;
    sleep(&mut d, report)
}

fn idle(d: &mut Desk, report: &mut Report) -> Result<(), String> {
    let share = crate::views::product()?;
    let conf = format!("/home/{}/.config/{share}/lock.conf", d.m.account);
    user(d.m, &format!("sh -c 'printf \"lock 4s\\ndark 9s\\n\" > {conf}'"))?;
    // In the place of the one that the session started.
    let watcher = d.m.start(&format!("{} rang lock --watch", d.env))?;
    let locked = d.locks(20.0);
    let dark = d.m.until(20.0, || d.powered(false));
    report.check("T08.25: without input the screen is locked after the time in lock.conf, and then it goes dark", locked && dark, &format!("locked {locked}, dark {dark}\n{}", d.told()));
    d.m.types("\x1b")?;
    let bright = d.m.until(10.0, || d.powered(true));
    let opened = d.opens()?;
    report.check("T08.25: a key brings the picture back, and the password opens it", bright && opened, &format!("bright {bright}, opened {opened}\n{}", d.told()));
    user(d.m, &format!("rm {conf}"))?;
    // Of the session again, and not of this check: it stays.
    d.run("swaymsg -q exec 'rang lock --watch'")?;
    let over = d.m.end(watcher, 20.0);
    let args = root(&["sh", "-c", "for p in $(pgrep -x swayidle); do tr '\\0' ' ' < /proc/$p/cmdline; echo; done"])?;
    let one = args.lines().count() == 1 && args.contains("timeout 600 /usr/bin/rang lock timeout 900 ");
    report.check("T08.25: without that file it is ten and fifteen minutes, and there is one watcher at a time", over.is_ok() && one, &args);
    Ok(())
}

fn sleep(d: &mut Desk, report: &mut Report) -> Result<(), String> {
    let count = || std::fs::read_to_string("/sys/power/suspend_stats/success").ok().and_then(|n| n.trim().parse::<u32>().ok());
    let before = count().ok_or("the kernel does not count the times it slept")?;
    // Its clock wakes the machine.
    root(&["sh", "-c", "echo 0 > /sys/class/rtc/rtc0/wakealarm; echo +20 > /sys/class/rtc/rtc0/wakealarm"])?;
    root(&["loginctl", "suspend"])?;
    let slept = d.m.until(60.0, || count().is_some_and(|n| n > before));
    let locked = d.locked();
    d.m.rest(2.0);
    let wrong = d.looks_wrong()?;
    report.check("T08.25: the machine sleeps, and what it shows when it wakes is the lock screen", slept && locked && wrong.is_empty(), &format!("slept {slept}, locked {locked}\n{}\n{}", wrong.join("\n"), d.told()));
    let opened = d.opens()?;
    report.check("T08.25: the password opens that too", opened, &d.told());
    Ok(())
}

pub fn none(m: &mut Machine, report: &mut Report) -> Result<(), String> {
    let said = m.end(m.start("rang lock")?, 30.0)?;
    report.check("T08.25: without a desktop rang lock refuses, and names the row that leaves a text session", said.code == Some(1) && said.told().contains("`log out`"), &said.told());
    Ok(())
}

/// Nothing that locks, where nothing could open it again.
pub fn live(m: &mut Machine, report: &mut Report) -> Result<(), String> {
    let d = Desk::new(m, String::new())?;
    let said = d.rang_lock()?;
    d.m.press(&["meta_l", "ctrl", "l"])?;
    let told = d.m.until(20.0, || d.run("sh -c 'makoctl list; makoctl history'").is_ok_and(|n| n.contains("Not locked: this is the live medium")));
    d.m.rest(2.0);
    report.check("T08.25: on the live medium, whose account has no password, rang lock refuses and says why", said.code == Some(1) && said.told().contains("no password"), &said.told());
    report.check("T08.25: its key tells it in a notification, and nothing is locked", told && !d.locked() && d.lockers().is_empty(), &d.told());
    let args = root(&["sh", "-c", "tr '\\0' ' ' < /proc/$(pgrep -x swayidle)/cmdline"])?;
    report.check("T08.25: idle it goes dark and does not lock", args.contains("output * power off") && !args.contains("rang lock timeout") && !args.contains(" lock /usr/bin/rang lock"), &args);
    // The checks that come after this one look at the whole screen.
    d.run("makoctl dismiss --all")?;
    Ok(())
}
