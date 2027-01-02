//! `rang power` and `rang brightness` (T03.4, plan/design/03-base-system.md D03.7).
//!
//! What a machine has is read from /sys as the user, and a machine that does not have it is
//! no error: the answer says so (`"available":false` and a reason) and the exit status is 0.
//!
//! What only root can change goes through the root half (`run_priv`): this binary under the
//! name `power-priv`, a link in `/usr/libexec/os`, which one doas rule of the installed system
//! lets the user run without a password. It takes a closed list of words and nothing else: put
//! the machine to sleep, turn it off, restart it, choose a profile, set a brightness. Whoever
//! holds the machine can do all of that with its keys, so there is nothing in it to guard with
//! a password. `loginctl suspend` as the user is refused: there is no polkit (D03.5).
//!
//! `rang power auto` is what the udev rule for power supplies runs, as root: `balanced` when
//! the machine comes to mains power, `saver` when the battery falls below 30 %. It acts when
//! that changes and not before, so that a profile chosen in between stays. A change counts as
//! done when the profile was taken: after a refusal the next event tries again. At the end it takes the
//! notice of a low battery away when a charger came (`battery.rs`).
use crate::{agent::json_string, battery, pkg, sub};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The name of the root half, and where it is. The doas rule names this path.
pub const PRIV_NAME: &str = "power-priv";
const HELPER: &str = "/usr/libexec/os/power-priv";
/// The login manager (elogind), which puts the machine to sleep or turns it off: it holds the
/// locks of programs that must finish first.
const LOGINCTL: &str = "/usr/bin/loginctl";
/// The source of the power the profile was last settled for: `ac`, `battery` or `low`.
const SOURCE: &str = "run/os/power.source";
/// The profile that was chosen last (`current`).
const CHOSEN: &str = "run/os/power.profile";
/// On battery, below this many percent, `auto` chooses `saver`.
const LOW: u64 = 30;

const DENIED: u8 = 3;

pub const USAGE: &str = "\
usage: rang power [--json]
       rang power profile {saver|balanced|performance} [--json]
       rang power {suspend|off|reboot} [--json]
Without a word: the profile, the mains power and the battery, and whether this machine can
be put to sleep. No password is asked for any of it.
--json   one JSON object on stdout: \"available\":false and a \"reason\" where this machine
         has no such thing, which is no error
Exit status: 0 done, or not available here; 1 failed; 2 usage error; 3 not allowed.
";
pub const BRIGHTNESS_USAGE: &str = "\
usage: rang brightness [--keyboard] [--json] [<n>%|+<n>%|-<n>%]
The brightness of the built-in screen, in percent of the most it can: shown, set, or
changed by so much. A screen is never made darker than its lowest visible step.
--keyboard   the light of the keyboard instead, which can be turned off (0%)
--json       one JSON object on stdout: \"available\":false and a \"reason\" where this machine
             has no such light, which is no error
Exit status: 0 done, or not available here; 1 failed; 2 usage error; 3 not allowed.
";
pub const MAN: &str = "\
.SH POWER
.B rang power
[\\-\\-json]
.br
.B rang power profile
{saver|balanced|performance} [\\-\\-json]
.br
.B rang power
{suspend|off|reboot} [\\-\\-json]
.PP
Shows and changes how the machine uses its power. None of it asks for a password, and it
works without a terminal. A machine that has no profiles, no battery or no way to sleep is no
error: the answer says that it is not available, and why, and the exit status is 0.
.PP
A profile is written to the firmware's own setting where there is one
(/sys/firmware/acpi/platform_profile), and as the energy preference of each processor. When
the machine comes to mains power the profile becomes balanced, and when its battery falls below 30
percent, saver; between these two moments the one you chose stays.
.PP
From 10 percent of the battery down, an installed system says so above the launcher, at a login
and, once, as a notification of the desktop (/run/os/battery.notice). At 4 percent it puts the
machine to sleep, which keeps what is open for as long as the battery lasts. Woken without a
charger, it sleeps again at every percent less. cron runs this every minute (os\\-battery).
.PP
suspend, off and reboot are asked of the login manager. The answer is printed when it has
taken the request, a moment before the machine does it.
.PP
The fields with \\-\\-json. Without a word: profile (saver, balanced, performance, custom or
null), profiles (those that can be chosen, a list), ac (true on mains power, false on battery,
null if not known), battery (null, or percent and status) and suspend (true or false). With
one: action, available, done (true when it was done or, for the last three, asked for), profile
for a profile, and reason when available is false.
.SH BRIGHTNESS
.B rang brightness
[\\-\\-keyboard] [\\-\\-json] [\\fIn\\fR%|+\\fIn\\fR%|\\-\\fIn\\fR%]
.PP
The brightness of the built\\-in screen in percent of the most it can: shown, set, or changed
by so much, by one step at least. A screen is never made darker than its lowest step above
off. With \\-\\-keyboard it is the light of the keyboard, which can be turned off. The fields
with \\-\\-json: available, device (its name in /sys, or null), percent (after the change, or
null) and reason when available is false. A screen on a cable is not in it.
";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Profile {
    Saver,
    Balanced,
    Performance,
}

impl Profile {
    const ALL: [Profile; 3] = [Profile::Saver, Profile::Balanced, Profile::Performance];

    fn word(self) -> &'static str {
        match self {
            Profile::Saver => "saver",
            Profile::Balanced => "balanced",
            Profile::Performance => "performance",
        }
    }

    /// The firmware's names for it, the preferred one first. Which of them a machine has is
    /// in `platform_profile_choices`.
    fn platform(self) -> &'static [&'static str] {
        match self {
            Profile::Saver => &["low-power", "quiet", "cool"],
            Profile::Balanced => &["balanced"],
            Profile::Performance => &["performance", "balanced-performance"],
        }
    }

    /// The names of the processor's energy preference for it, in the same way.
    fn energy(self) -> &'static [&'static str] {
        match self {
            Profile::Saver => &["power", "balance_power"],
            Profile::Balanced => &["balance_performance", "default"],
            Profile::Performance => &["performance"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    Show,
    Profile(Profile),
    Suspend,
    Off,
    Reboot,
    Auto,
}

/// A change of brightness, in percent.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Level {
    To(u64),
    Up(u64),
    Down(u64),
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// The names in a directory, in order: /sys lists them in none.
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    v.sort();
    v
}

/// One thing a profile is written to: its file, what it takes, and what it has now.
struct Control {
    file: PathBuf,
    choices: Vec<String>,
    now: String,
    names: fn(Profile) -> &'static [&'static str],
}

impl Control {
    fn read(file: PathBuf, choices: &Path, names: fn(Profile) -> &'static [&'static str]) -> Option<Control> {
        let choices = read(choices)?.split_whitespace().map(str::to_string).collect();
        Some(Control { now: read(&file)?, file, choices, names })
    }

    fn value(&self, p: Profile) -> Option<&'static str> {
        (self.names)(p).iter().copied().find(|n| self.choices.iter().any(|c| c == n))
    }

    fn profile(&self) -> Option<Profile> {
        Profile::ALL.into_iter().find(|p| (self.names)(*p).contains(&self.now.as_str()))
    }

    fn write(&self, value: &str) -> Result<(), String> {
        // Root may write any file, so a test says which one refuses.
        #[cfg(test)]
        if self.file.with_extension("refuses").exists() {
            return Err(format!("{}: refused by the test", self.file.display()));
        }
        std::fs::write(&self.file, value).map_err(|e| format!("{}: {e}", self.file.display()))
    }
}

/// The firmware's profile first, if there is one, then each processor's.
fn controls(root: &Path) -> Vec<Control> {
    let acpi = root.join("sys/firmware/acpi");
    let mut found: Vec<Control> =
        Control::read(acpi.join("platform_profile"), &acpi.join("platform_profile_choices"), Profile::platform).into_iter().collect();
    let cpus = root.join("sys/devices/system/cpu/cpufreq");
    found.extend(names(&cpus).iter().filter_map(|policy| {
        let d = cpus.join(policy);
        Control::read(d.join("energy_performance_preference"), &d.join("energy_performance_available_preferences"), Profile::energy)
    }));
    found
}

const NO_PROFILES: &str = "this machine has no power profiles: neither its firmware nor its processor offers a choice";

/// The control that says whether `p` is chosen: the first that has it.
fn decides(controls: &[Control], p: Profile) -> Option<&Control> {
    controls.iter().find(|c| c.value(p).is_some())
}

/// Whether `p` can be chosen here.
fn offered(controls: &[Control], p: Profile) -> bool {
    decides(controls, p).is_some()
}

/// The profile of now. A firmware without `saver` goes on saying `balanced` when the processor
/// has taken `saver`: so it is the one that was chosen, as long as the control that decides
/// on it still has it, and otherwise what the first control says (None: a value of its own).
fn current(root: &Path, controls: &[Control]) -> Option<Profile> {
    let chosen = read(&root.join(CHOSEN)).and_then(|w| Profile::ALL.into_iter().find(|p| p.word() == w));
    chosen.filter(|p| decides(controls, *p).is_some_and(|c| c.profile() == Some(*p))).or_else(|| controls.first()?.profile())
}

/// Writes one word for the next call to read.
fn remember(root: &Path, file: &str, word: &str) -> Result<(), String> {
    let path = root.join(file);
    let written = std::fs::create_dir_all(path.parent().unwrap_or(root)).and_then(|()| std::fs::write(&path, format!("{word}\n")));
    written.map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes the profile to every control that has it. The one that decides comes first: when it
/// refuses, nothing is changed and this has failed. A refusal of another one is none: a
/// processor whose governor fixes the preference refuses every write.
fn choose(root: &Path, controls: &[Control], p: Profile) -> Result<(), String> {
    let mut takers = controls.iter().filter_map(|c| c.value(p).map(|value| (c, value)));
    if let Some((c, value)) = takers.next() {
        c.write(value).map_err(|e| format!("the profile was not changed: {e}"))?;
    }
    for (c, value) in takers {
        let _ = c.write(value);
    }
    remember(root, CHOSEN, p.word())
}

/// The profile a person chose. It also settles a change of the source that `auto` could not
/// follow (a refusal): the next event must not take the choice away.
fn choose_by_hand(root: &Path, p: Profile) -> Result<(), String> {
    choose(root, &controls(root), p)?;
    let (ac, battery) = supplies(root);
    source(ac, battery.as_ref()).map_or(Ok(()), |(now, _)| remember(root, SOURCE, now))
}

#[derive(Debug, PartialEq)]
pub(crate) struct Battery {
    pub(crate) percent: u64,
    pub(crate) status: String,
}

/// The power supplies of the machine itself: mains power, and its battery. The battery of a mouse is
/// in the same directory, with the scope `Device`. Of several batteries: the mean, and the
/// status of the first that is doing something.
pub(crate) fn supplies(root: &Path) -> (Option<bool>, Option<Battery>) {
    let dir = root.join("sys/class/power_supply");
    let (mut mains, mut batteries) = (vec![], vec![]);
    for name in names(&dir) {
        let get = |file: &str| read(&dir.join(&name).join(file));
        if get("scope").as_deref() == Some("Device") {
            continue;
        }
        if get("type").as_deref() == Some("Battery") {
            if let Some(percent) = get("capacity").and_then(|c| c.parse::<u64>().ok()) {
                batteries.push((percent.min(100), get("status").unwrap_or_default().to_lowercase()));
            }
        } else if let Some(online) = get("online") {
            mains.push(online != "0");
        }
    }
    let battery = (!batteries.is_empty()).then(|| Battery {
        percent: batteries.iter().map(|b| b.0).sum::<u64>() / batteries.len() as u64,
        status: batteries.iter().map(|b| &b.1).find(|s| *s == "charging" || *s == "discharging").unwrap_or(&batteries[0].1).clone(),
    });
    let ac = match (&battery, mains.is_empty()) {
        (_, false) => Some(mains.contains(&true)),
        (Some(b), true) if b.status == "discharging" => Some(false),
        (Some(b), true) if b.status == "charging" => Some(true),
        _ => None,
    };
    (ac, battery)
}

/// Why this machine cannot be put to sleep, or that it can.
pub(crate) fn can_suspend(root: &Path) -> Result<(), &'static str> {
    let states = read(&root.join("sys/power/state")).unwrap_or_default();
    if !states.split_whitespace().any(|s| s == "mem" || s == "freeze" || s == "standby") {
        return Err("this machine cannot sleep: its kernel offers no sleep state");
    }
    has_login_manager(root)
}

fn has_login_manager(root: &Path) -> Result<(), &'static str> {
    if root.join(&LOGINCTL[1..]).exists() {
        Ok(())
    } else {
        Err("this system has no login manager (elogind), which would do it")
    }
}

/// The word for the source of the power, and the profile that a change to it brings.
fn source(ac: Option<bool>, battery: Option<&Battery>) -> Option<(&'static str, Option<Profile>)> {
    match (ac?, battery) {
        (true, _) => Some(("ac", Some(Profile::Balanced))),
        (false, Some(b)) if b.percent < LOW => Some(("low", Some(Profile::Saver))),
        (false, _) => Some(("battery", None)),
    }
}

fn auto(root: &Path) -> Result<(), String> {
    let (ac, battery) = supplies(root);
    let Some((now, profile)) = source(ac, battery.as_ref()) else { return Ok(()) };
    if read(&root.join(SOURCE)).as_deref() == Some(now) {
        return Ok(());
    }
    if let Some(p) = profile {
        // The driver with the profiles may come after the battery's: then the next event decides.
        let controls = controls(root);
        if !offered(&controls, p) {
            return Ok(());
        }
        choose(root, &controls, p)?;
    }
    remember(root, SOURCE, now)
}

fn parse_power(args: &[String]) -> Result<(Action, bool), String> {
    let json = args.iter().any(|a| a == "--json");
    let words: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--json").collect();
    let action = match words[..] {
        [] => Action::Show,
        ["suspend"] => Action::Suspend,
        ["off"] => Action::Off,
        ["reboot"] => Action::Reboot,
        ["auto"] => Action::Auto,
        ["profile", p] => match Profile::ALL.into_iter().find(|q| q.word() == p) {
            Some(p) => Action::Profile(p),
            None => return Err(format!("no profile is called {p}: saver, balanced or performance")),
        },
        ["profile"] => return Err("which profile: saver, balanced or performance?".to_string()),
        [w, ..] => return Err(format!("not understood: {w}")),
    };
    Ok((action, json))
}

fn show(root: &Path, json: bool, out: &mut dyn Write) {
    let controls = controls(root);
    let profiles: Vec<&str> = Profile::ALL.into_iter().filter(|p| offered(&controls, *p)).map(Profile::word).collect();
    let profile = (!controls.is_empty()).then(|| current(root, &controls).map_or("custom", Profile::word));
    let (ac, battery) = supplies(root);
    let suspend = can_suspend(root);
    if json {
        let list: Vec<String> = profiles.iter().map(|p| json_string(p)).collect();
        let _ = writeln!(
            out,
            "{{\"profile\":{},\"profiles\":[{}],\"ac\":{},\"battery\":{},\"suspend\":{}}}",
            profile.map_or("null".to_string(), json_string),
            list.join(","),
            ac.map_or("null", |a| if a { "true" } else { "false" }),
            battery.map_or("null".to_string(), |b| format!("{{\"percent\":{},\"status\":{}}}", b.percent, json_string(&b.status))),
            suspend.is_ok(),
        );
        return;
    }
    let _ = match profile {
        Some(p) => writeln!(out, "profile  {p} (to choose from: {})", profiles.join(", ")),
        None => writeln!(out, "profile  none: {NO_PROFILES}"),
    };
    let source = match ac {
        Some(true) => "mains",
        Some(false) => "battery",
        None => "not known",
    };
    let _ = writeln!(out, "power    {source}");
    let _ = match battery {
        Some(b) => writeln!(out, "battery  {} %, {}", b.percent, b.status),
        None => writeln!(out, "battery  none"),
    };
    let _ = match suspend {
        Ok(()) => writeln!(out, "suspend  rang power suspend"),
        Err(why) => writeln!(out, "suspend  no: {why}"),
    };
}

/// Asks the login manager for `word`.
pub(crate) fn login_manager(word: &str) -> Result<(), String> {
    let mut c = Command::new(LOGINCTL);
    c.args(["--no-wall", word]).env_clear().stdout(Stdio::null());
    match sub::status(&mut c, Duration::from_secs(30)) {
        Some(true) => Ok(()),
        _ => Err(format!("the login manager did not take the request (loginctl {word})")),
    }
}

/// How a request that only root can do goes on in a process that is not root.
enum Way {
    /// This process is root, or a test is.
    Here,
    /// Hand it to the root half.
    Doas,
}

fn way() -> Way {
    if pkg::is_root() {
        Way::Here
    } else {
        Way::Doas
    }
}

/// Hands `words` to the root half. doas takes this process's place, so what the root half
/// prints and its exit status are the answer. `-n`: the rule asks for no password, and where
/// the rule is not there nobody is asked for one in vain.
fn elevate(who: &str, words: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let _ = out.flush();
    let why = if Path::new(HELPER).exists() {
        let e = Command::new("doas").args(["-n", HELPER]).args(words).exec();
        format!("doas: {e}")
    } else {
        format!("{HELPER} is not on this system (it is on an installed one)")
    };
    let _ = writeln!(err, "{who}: only root can do this here: {why}");
    DENIED
}

/// The JSON of an action. `more`: further fields, each with its comma.
fn answer(action: &str, more: &str, refused: Option<&str>, done: bool) -> String {
    match refused {
        Some(why) => format!("{{\"action\":\"{action}\",\"available\":false,\"done\":false{more},\"reason\":{}}}", json_string(why)),
        None => format!("{{\"action\":\"{action}\",\"available\":true,\"done\":{done}{more}}}"),
    }
}

fn power(root: &Path, args: &[String], way: Way, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (action, json) = match parse_power(args) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "rang power: {e}\nusage: rang power [profile <name>|suspend|off|reboot] [--json] (rang power --help)");
            return 2;
        }
    };
    let (word, more, said, refused) = match action {
        Action::Show => {
            show(root, json, out);
            return 0;
        }
        Action::Auto => {
            if let Way::Doas = way {
                let _ = writeln!(err, "rang power auto: the system runs this itself, as root");
                return DENIED;
            }
            let end = auto(root);
            battery::charger(root);
            return match end {
                Ok(()) => 0,
                Err(e) => {
                    let _ = writeln!(err, "rang power auto: {e}");
                    1
                }
            };
        }
        Action::Profile(p) => {
            let found = controls(root);
            let refused = if found.is_empty() {
                Some(NO_PROFILES.to_string())
            } else if !offered(&found, p) {
                Some(format!("this machine has no profile like {}", p.word()))
            } else {
                None
            };
            ("profile", format!(",\"profile\":\"{}\"", p.word()), format!("The power profile is {} now.", p.word()), refused)
        }
        Action::Suspend => ("suspend", String::new(), "The machine goes to sleep.".to_string(), can_suspend(root).err().map(str::to_string)),
        Action::Off => ("off", String::new(), "The machine turns itself off.".to_string(), has_login_manager(root).err().map(str::to_string)),
        Action::Reboot => ("reboot", String::new(), "The machine restarts.".to_string(), has_login_manager(root).err().map(str::to_string)),
    };
    if let Some(why) = refused {
        let _ = if json { writeln!(out, "{}", answer(word, &more, Some(&why), false)) } else { writeln!(out, "Not available: {why}.") };
        return 0;
    }
    if let Way::Doas = way {
        return elevate("rang power", args, out, err);
    }
    let end = match action {
        Action::Profile(p) => choose_by_hand(root, p),
        Action::Suspend => login_manager("suspend"),
        Action::Off => login_manager("poweroff"),
        _ => login_manager("reboot"),
    };
    if json {
        let _ = writeln!(out, "{}", answer(word, &more, None, end.is_ok()));
    }
    match end {
        Ok(()) => {
            if !json {
                let _ = writeln!(out, "{said}");
            }
            0
        }
        Err(e) => {
            let _ = writeln!(err, "rang power: {e}");
            1
        }
    }
}

/// A light: the backlight of the built-in screen, or that of the keyboard.
struct Light {
    name: String,
    file: PathBuf,
    now: u64,
    max: u64,
}

impl Light {
    /// Of several backlights the firmware's own is the one to use, then the platform's, then
    /// the one of the graphics chip (the kernel's order, Documentation/ABI/stable/
    /// sysfs-class-backlight).
    fn find(root: &Path, keyboard: bool) -> Option<Light> {
        let dir = root.join(if keyboard { "sys/class/leds" } else { "sys/class/backlight" });
        let mut found: Vec<(usize, Light)> = names(&dir)
            .into_iter()
            .filter(|n| !keyboard || n.contains("kbd_backlight"))
            .filter_map(|name| {
                let d = dir.join(&name);
                let number = |f: &str| read(&d.join(f)).and_then(|s| s.parse::<u64>().ok());
                let max = number("max_brightness").filter(|m| *m > 0)?;
                let rank = ["firmware", "platform", "raw"].iter().position(|t| read(&d.join("type")).as_deref() == Some(*t)).unwrap_or(3);
                Some((rank, Light { now: number("brightness")?.min(max), max, file: d.join("brightness"), name }))
            })
            .collect();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().next().map(|(_, l)| l)
    }

    fn percent(&self, value: u64) -> u64 {
        // A light that is on is never called 0 %.
        ((value * 100 + self.max / 2) / self.max).max((value > 0).into())
    }

    /// The value for `level`: a relative change is one step at least, and the result is in
    /// `least..=max`.
    fn target(&self, level: Level, least: u64) -> u64 {
        let raw = |percent: u64| (percent * self.max + 50) / 100;
        let value = match level {
            Level::To(p) => raw(p),
            Level::Up(p) => self.now + raw(p).max(1),
            Level::Down(p) => self.now.saturating_sub(raw(p).max(1)),
        };
        value.clamp(least, self.max)
    }
}

/// `60%`, `+5%`, `-5%`; the sign of percent may be left out.
fn parse_level(word: &str) -> Option<Level> {
    let (make, digits): (fn(u64) -> Level, &str) = match word.as_bytes().first()? {
        b'+' => (Level::Up, &word[1..]),
        b'-' => (Level::Down, &word[1..]),
        _ => (Level::To, word),
    };
    let digits = digits.strip_suffix('%').unwrap_or(digits);
    let number = digits.bytes().all(|b| b.is_ascii_digit()).then(|| digits.parse().ok()).flatten()?;
    (number <= 100).then(|| make(number))
}

fn brightness(root: &Path, args: &[String], way: Way, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (mut json, mut keyboard, mut level) = (false, false, None);
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            "--keyboard" => keyboard = true,
            w => match parse_level(w).filter(|_| level.is_none()) {
                Some(l) => level = Some(l),
                None => {
                    let _ = writeln!(err, "rang brightness: not understood: {w}\nusage: rang brightness [--keyboard] [--json] [<n>%|+<n>%|-<n>%], with <n> from 0 to 100");
                    return 2;
                }
            },
        }
    }
    let Some(light) = Light::find(root, keyboard) else {
        let why = if keyboard {
            "this machine has no light in its keyboard that the system can set"
        } else {
            "this machine has no built-in screen whose brightness the system can set"
        };
        let _ = if json {
            writeln!(out, "{{\"available\":false,\"device\":null,\"percent\":null,\"reason\":{}}}", json_string(why))
        } else {
            writeln!(out, "Not available: {why}.")
        };
        return 0;
    };
    let mut value = light.now;
    if let Some(level) = level {
        if let Way::Doas = way {
            let mut words = vec!["brightness".to_string()];
            words.extend_from_slice(args);
            return elevate("rang brightness", &words, out, err);
        }
        value = light.target(level, if keyboard { 0 } else { 1 });
        if let Err(e) = std::fs::write(&light.file, value.to_string()) {
            let _ = writeln!(err, "rang brightness: not changed: {}: {e}", light.file.display());
            return 1;
        }
    }
    let _ = if json {
        writeln!(out, "{{\"available\":true,\"device\":{},\"percent\":{}}}", json_string(&light.name), light.percent(value))
    } else {
        writeln!(out, "{} %", light.percent(value))
    };
    0
}

fn wants_help(args: &[String]) -> bool {
    args.first().map(String::as_str) == Some("--help")
}

pub fn run_power(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if wants_help(args) {
        let _ = write!(out, "{USAGE}");
        return 0;
    }
    power(Path::new("/"), args, way(), out, err)
}

pub fn run_brightness(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if wants_help(args) {
        let _ = write!(out, "{BRIGHTNESS_USAGE}");
        return 0;
    }
    brightness(Path::new("/"), args, way(), out, err)
}

/// The root half: the words of `rang power` that change something, or `brightness` and those
/// of `rang brightness`. Every word is checked again here: they come from the user.
pub fn run_priv(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if !pkg::is_root() {
        let _ = writeln!(err, "{PRIV_NAME}: must be run as root; use rang power or rang brightness");
        return DENIED;
    }
    match args.first().map(String::as_str) {
        Some("brightness") => brightness(Path::new("/"), &args[1..], Way::Here, out, err),
        _ => power(Path::new("/"), args, Way::Here, out, err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up root directory.
    struct Fake(PathBuf);

    impl Fake {
        fn new(name: &str) -> Fake {
            let d = std::env::temp_dir().join(format!("rang-power-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Fake(d)
        }

        fn put(&self, path: &str, text: &str) -> &Fake {
            let p = self.0.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, format!("{text}\n")).unwrap();
            self
        }

        /// From now on writing to this file fails, or no longer does.
        fn refuses(&self, path: &str, yes: bool) -> &Fake {
            let mark = Path::new(path).with_extension("refuses");
            if yes {
                return self.put(mark.to_str().unwrap(), "");
            }
            std::fs::remove_file(self.0.join(mark)).unwrap();
            self
        }

        fn get(&self, path: &str) -> String {
            read(&self.0.join(path)).unwrap()
        }

        fn supply(&self, name: &str, files: &[(&str, &str)]) -> &Fake {
            for (f, text) in files {
                self.put(&format!("sys/class/power_supply/{name}/{f}"), text);
            }
            self
        }

        fn laptop(name: &str) -> Fake {
            let f = Fake::new(name);
            f.put(PLATFORM, "balanced").put("sys/firmware/acpi/platform_profile_choices", "low-power balanced performance");
            for cpu in ["policy0", "policy1"] {
                let d = format!("sys/devices/system/cpu/cpufreq/{cpu}");
                f.put(&format!("{d}/energy_performance_preference"), "balance_performance")
                    .put(&format!("{d}/energy_performance_available_preferences"), "default performance balance_performance balance_power power");
            }
            f.supply("AC", &[("type", "Mains"), ("online", "0")]);
            f.supply("BAT0", &[("type", "Battery"), ("capacity", "57"), ("status", "Discharging")]);
            f.put("sys/power/state", "freeze mem disk").put("usr/bin/loginctl", "");
            f
        }

        fn power(&self, words: &str, way: Way) -> (u8, String, String) {
            self.call(power, words, way)
        }

        fn brightness(&self, words: &str) -> (u8, String, String) {
            self.call(brightness, words, Way::Here)
        }

        fn call(&self, f: fn(&Path, &[String], Way, &mut dyn Write, &mut dyn Write) -> u8, words: &str, way: Way) -> (u8, String, String) {
            let (mut out, mut err) = (vec![], vec![]);
            let args: Vec<String> = words.split_whitespace().map(str::to_string).collect();
            let rc = f(&self.0, &args, way, &mut out, &mut err);
            (rc, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const PLATFORM: &str = "sys/firmware/acpi/platform_profile";
    const ENERGY0: &str = "sys/devices/system/cpu/cpufreq/policy0/energy_performance_preference";
    const ENERGY: &str = "sys/devices/system/cpu/cpufreq/policy1/energy_performance_preference";

    #[test]
    fn a_machine_that_has_nothing_says_so_and_that_is_no_error() {
        let f = Fake::new("nothing");
        // Way::Doas: nothing of this needs root, so nobody is asked to become it.
        let (rc, out, err) = f.power("--json", Way::Doas);
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, "{\"profile\":null,\"profiles\":[],\"ac\":null,\"battery\":null,\"suspend\":false}\n");
        let (rc, out, _) = f.power("profile saver --json", Way::Doas);
        assert_eq!(rc, 0);
        assert_eq!(out, format!("{{\"action\":\"profile\",\"available\":false,\"done\":false,\"profile\":\"saver\",\"reason\":\"{NO_PROFILES}\"}}\n"));
        let (rc, out, _) = f.power("suspend --json", Way::Doas);
        assert_eq!(rc, 0);
        assert_eq!(out, "{\"action\":\"suspend\",\"available\":false,\"done\":false,\"reason\":\"this machine cannot sleep: its kernel offers no sleep state\"}\n");
        // A kernel that knows only the disk cannot suspend either: there is no swap to write to.
        f.put("sys/power/state", "disk");
        assert!(can_suspend(&f.0).is_err());
        f.put("sys/power/state", "freeze disk");
        assert_eq!(can_suspend(&f.0), has_login_manager(&f.0));
        assert!(f.power("off", Way::Doas).1.starts_with("Not available: this system has no login manager"));
        for (words, thing) in [("--json", "built-in screen"), ("50% --keyboard --json", "keyboard")] {
            let (rc, out, _) = f.brightness(words);
            assert!(rc == 0 && out.starts_with("{\"available\":false,\"device\":null,\"percent\":null,\"reason\":\"") && out.contains(thing), "{out}");
        }
    }

    #[test]
    fn a_laptop_is_described() {
        let f = Fake::laptop("described");
        assert_eq!(
            f.power("--json", Way::Doas).1,
            "{\"profile\":\"balanced\",\"profiles\":[\"saver\",\"balanced\",\"performance\"],\"ac\":false,\"battery\":{\"percent\":57,\"status\":\"discharging\"},\"suspend\":true}\n"
        );
        assert_eq!(
            f.power("", Way::Doas).1,
            "profile  balanced (to choose from: saver, balanced, performance)\npower    battery\nbattery  57 %, discharging\nsuspend  rang power suspend\n"
        );
        f.put(PLATFORM, "custom");
        assert!(f.power("--json", Way::Doas).1.starts_with("{\"profile\":\"custom\","));
    }

    #[test]
    fn a_profile_goes_to_the_firmware_and_to_every_processor() {
        let f = Fake::laptop("profile");
        for (p, platform, energy) in [("saver", "low-power", "power"), ("performance", "performance", "performance"), ("balanced", "balanced", "balance_performance")] {
            let (rc, out, err) = f.power(&format!("profile {p} --json"), Way::Here);
            assert_eq!((rc, out, err), (0, format!("{{\"action\":\"profile\",\"available\":true,\"done\":true,\"profile\":\"{p}\"}}\n"), String::new()));
            assert_eq!((f.get(PLATFORM).as_str(), f.get(ENERGY).as_str()), (platform, energy));
            assert!(f.power("--json", Way::Here).1.starts_with(&format!("{{\"profile\":\"{p}\"")));
        }
        // What a machine calls it differs; without the firmware's setting the processor's is enough.
        f.put("sys/firmware/acpi/platform_profile_choices", "quiet balanced");
        f.power("profile saver", Way::Here);
        assert_eq!(f.get(PLATFORM), "quiet");
        std::fs::remove_dir_all(f.0.join("sys/firmware")).unwrap();
        assert_eq!(f.power("profile performance", Way::Here).1, "The power profile is performance now.\n");
        assert_eq!(f.get(ENERGY), "performance");
    }

    #[test]
    fn a_refusal_counts_when_it_is_of_the_control_that_decides() {
        let f = Fake::laptop("refusal");
        let shown = || f.power("--json", Way::Here).1.split('"').nth(3).unwrap().to_string();
        // The firmware refuses, the processors would take it: a failure, and nothing is changed.
        f.refuses(PLATFORM, true);
        let (rc, out, err) = f.power("profile saver --json", Way::Here);
        assert_eq!((rc, out.as_str()), (1, "{\"action\":\"profile\",\"available\":true,\"done\":false,\"profile\":\"saver\"}\n"));
        assert!(err.starts_with("rang power: the profile was not changed: ") && err.contains(PLATFORM), "{err}");
        assert_eq!((f.get(PLATFORM).as_str(), f.get(ENERGY).as_str(), shown().as_str()), ("balanced", "balance_performance", "balanced"));
        // A processor refuses beside it: tolerated.
        f.refuses(PLATFORM, false).refuses(ENERGY, true);
        assert_eq!(f.power("profile saver", Way::Here).0, 0);
        assert_eq!((f.get(PLATFORM).as_str(), f.get(ENERGY).as_str(), shown().as_str()), ("low-power", "balance_performance", "saver"));
        // The firmware has no saver: the first processor decides, and what is shown is what was
        // chosen, also when the firmware's word does not change.
        f.refuses(ENERGY, false).put("sys/firmware/acpi/platform_profile_choices", "balanced performance");
        for p in ["balanced", "saver", "balanced", "saver", "performance"] {
            assert_eq!(f.power(&format!("profile {p}"), Way::Here).0, 0);
            assert_eq!(shown(), p);
        }
        f.power("profile balanced", Way::Here);
        f.refuses(ENERGY0, true);
        let (rc, _, err) = f.power("profile saver", Way::Here);
        assert!(rc == 1 && err.contains(ENERGY0), "{rc} {err}");
        assert_eq!((f.get(PLATFORM).as_str(), shown().as_str()), ("balanced", "balanced"));
        // Changed past rang, by a key of the machine: that is what is shown.
        f.put(PLATFORM, "performance");
        assert_eq!(shown(), "performance");
    }

    #[test]
    fn auto_tries_again_after_a_refusal_and_never_against_the_person() {
        let f = Fake::laptop("again");
        let step = |ac: &str, percent: &str| {
            f.supply("AC", &[("online", ac)]).supply("BAT0", &[("capacity", percent)]);
            let (rc, _, err) = f.power("auto", Way::Here);
            assert_eq!(rc == 0, err.is_empty(), "{err}");
            (rc, f.get(PLATFORM))
        };
        f.put(PLATFORM, "performance");
        assert_eq!(step("0", "40"), (0, "performance".into()));
        f.refuses(PLATFORM, true);
        assert_eq!(step("0", "29"), (1, "performance".into()));
        assert_eq!(f.get(SOURCE), "battery", "the change is not done");
        f.refuses(PLATFORM, false);
        assert_eq!(step("0", "29"), (0, "low-power".into()), "the same state again");
        f.power("profile performance", Way::Here);
        assert_eq!(step("0", "28"), (0, "performance".into()), "chosen by hand since");
        // Refused, then a choice by hand before the next event: the choice stays.
        f.refuses(PLATFORM, true);
        assert_eq!(step("1", "28"), (1, "performance".into()));
        f.refuses(PLATFORM, false);
        f.power("profile saver", Way::Here);
        assert_eq!(step("1", "30"), (0, "low-power".into()));
        assert_eq!(step("0", "50"), (0, "low-power".into()));
        assert_eq!(step("1", "50"), (0, "balanced".into()), "the next change brings its profile");
    }

    #[test]
    fn mains_and_battery_are_the_machines_own() {
        let f = Fake::new("supplies");
        assert_eq!(supplies(&f.0), (None, None));
        // The battery of a mouse says nothing about the machine.
        f.supply("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity", "5"), ("status", "Discharging")]);
        assert_eq!(supplies(&f.0), (None, None));
        f.supply("BAT0", &[("type", "Battery"), ("capacity", "20"), ("status", "Not charging")]);
        assert_eq!(supplies(&f.0).0, None);
        f.supply("BAT1", &[("type", "Battery"), ("capacity", "60"), ("status", "Discharging")]);
        assert_eq!(supplies(&f.0), (Some(false), Some(Battery { percent: 40, status: "discharging".into() })));
        // Charged over USB: the adapter is one of several, and one that is on is enough.
        f.supply("AC", &[("type", "Mains"), ("online", "0")]).supply("ucsi-1", &[("type", "USB"), ("online", "1")]);
        assert_eq!(supplies(&f.0).0, Some(true));
    }

    #[test]
    fn auto_acts_when_the_source_changes_and_leaves_a_chosen_profile_alone() {
        let f = Fake::laptop("auto");
        let step = |ac: &str, percent: &str| {
            f.supply("AC", &[("online", ac)]).supply("BAT0", &[("capacity", percent)]);
            assert_eq!(f.power("auto", Way::Here), (0, String::new(), String::new()));
            f.get(PLATFORM)
        };
        f.put(PLATFORM, "performance");
        assert_eq!(step("0", "57"), "performance", "on battery, not low: as it was");
        assert_eq!(f.get(SOURCE), "battery");
        assert_eq!(step("0", "30"), "performance");
        assert_eq!(step("0", "29"), "low-power");
        f.power("profile performance", Way::Here);
        assert_eq!(step("0", "28"), "performance", "chosen by the person since, and still low");
        assert_eq!(step("1", "28"), "balanced");
        f.power("profile performance", Way::Here);
        assert_eq!(step("1", "80"), "performance");
        // The profiles come up after the power supply: the next look sets one.
        std::fs::remove_file(f.0.join(SOURCE)).unwrap();
        std::fs::rename(f.0.join("sys/firmware"), f.0.join("later")).unwrap();
        std::fs::rename(f.0.join("sys/devices"), f.0.join("cpus")).unwrap();
        assert_eq!(f.power("auto", Way::Here).0, 0);
        assert!(!f.0.join(SOURCE).exists());
        std::fs::rename(f.0.join("later"), f.0.join("sys/firmware")).unwrap();
        assert_eq!(step("1", "80"), "balanced");
        // A machine with no battery and no adapter: nothing is written.
        assert_eq!(source(None, None), None);
        assert_eq!(f.power("auto", Way::Doas).0, DENIED);
    }

    #[test]
    fn brightness_is_shown_set_and_changed_by_steps() {
        let f = Fake::new("brightness");
        let file = |d: &str| format!("sys/class/backlight/{d}/brightness");
        for (d, kind, max, now) in [("intel_backlight", "raw", "400", "200"), ("acpi_video0", "firmware", "15", "7")] {
            f.put(&file(d), now).put(&format!("sys/class/backlight/{d}/max_brightness"), max).put(&format!("sys/class/backlight/{d}/type"), kind);
        }
        // The firmware's own of the two.
        assert_eq!(f.brightness("--json"), (0, "{\"available\":true,\"device\":\"acpi_video0\",\"percent\":47}\n".into(), String::new()));
        std::fs::remove_dir_all(f.0.join("sys/class/backlight/acpi_video0")).unwrap();
        for (words, percent, raw) in [("", "50", "200"), ("25%", "25", "100"), ("+5%", "30", "120"), ("-10%", "20", "80"), ("0%", "1", "1"), ("-5%", "1", "1"), ("100", "100", "400"), ("+100%", "100", "400")] {
            assert_eq!(f.brightness(words), (0, format!("{percent} %\n"), String::new()), "{words}");
            assert_eq!(f.get(&file("intel_backlight")), raw, "{words}");
        }
        // Three steps: five percent is less than one of them, and one is what is taken.
        let kbd = "sys/class/leds/tpacpi::kbd_backlight";
        f.put("sys/class/leds/input0::capslock/max_brightness", "1").put("sys/class/leds/input0::capslock/brightness", "0");
        f.put(&format!("{kbd}/brightness"), "0").put(&format!("{kbd}/max_brightness"), "2");
        assert_eq!(f.brightness("--keyboard +5% --json").1, "{\"available\":true,\"device\":\"tpacpi::kbd_backlight\",\"percent\":50}\n");
        assert_eq!(f.brightness("--keyboard -5%").1, "0 %\n");
        assert_eq!(f.get(&format!("{kbd}/brightness")), "0");
    }

    #[test]
    fn what_is_not_understood_changes_nothing() {
        let f = Fake::laptop("words");
        for words in ["profile", "profile turbo", "suspend now", "off off", "hibernate", "--force", "profile saver performance", "../x"] {
            let (rc, out, err) = f.power(words, Way::Here);
            assert!(rc == 2 && out.is_empty() && err.starts_with("rang power: "), "{words}: {rc} {out}{err}");
        }
        for words in ["101%", "x", "+", "-", "%", "5%%", "--5", "10 20", "+-5", "99999999999999999999999"] {
            assert_eq!(f.brightness(words).0, 2, "{words}");
        }
        assert_eq!(f.get(PLATFORM), "balanced");
    }
}
