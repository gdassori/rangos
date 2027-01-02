//! F82: what the sound of a machine needs (`sof-firmware`) goes with the desktop, in the installer's
//! plan, in what an install asks apk for, in the wizard and in the list that the installed system keeps.
//! No virtual machine, no disk, no network: the installer runs in a container of the image's own
//! Alpine branch. Every program that could touch a disk is this one under another name: it
//! records its call in /fix/calls.
//!
//! Usage: installer_sound <checkout>   (test/installer-sound.sh compiles and runs it)
use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const CALLS: &str = "/fix/calls";
const STAND_INS: [&str; 9] = ["mountpoint", "blockdev", "mount", "umount", "cryptsetup", "apk", "modinfo", "sleep", "os-data-init"];
const SOUND: &str = "sof-firmware";
/// The audio device of a laptop whose driver loads sof-firmware.
const AUDIO: &str = "pci:v00008086d000051C8sv00000000sd00000000bc04sc01i00";
const SHOWN: &str = "    with the desktop: audio PCI 8086:51C8, driver snd_sof_pci_intel_tgl: sof-firmware";
/// The desktop of this test, as build.sh writes the list.
const DESKTOP: &str = "sway\nfoot\n";
const RUN: &str = "installer run --disk /dev/vdq --confirm-name vdq --user tester --passphrase-file /fix/pass --user-password-file /fix/userpass";
/// A machine without that device, in a file.
const PLAIN: &str = "--described-machine /fix/plain.txt";

/// What a stand-in answers: its output and its exit status. The real `apk add` fails, which ends the
/// run; without the size of the disk the installer does not ask whether there is room.
fn stand_in(name: &str, args: &[String]) -> (&'static str, u8) {
    match name {
        "mountpoint" | "blockdev" => ("", 1),
        "apk" if args.iter().any(|a| a == "--simulate") => ("OK: 300 MiB in 20 packages\n", 0),
        "apk" if args.last().is_none_or(|a| a != "add") => ("", 1),
        _ => ("", 0),
    }
}

/// What the installer said, and the calls of the stand-ins.
struct Said {
    text: String,
    calls: String,
}

impl Said {
    fn has_line(&self, line: &str) -> bool {
        self.text.lines().any(|l| l == line)
    }
    /// The packages of each `apk add` of an install, asked (`--simulate`) or real.
    fn adds(&self, asked: bool) -> Vec<Vec<&str>> {
        self.calls
            .lines()
            .filter(|l| l.starts_with("apk ") && l.contains(" --simulate ") == asked)
            .filter_map(|l| l.split_once(" add ").map(|(_, p)| p.split(' ').filter(|w| !w.starts_with("--")).collect()))
            .collect()
    }
}

/// `line` of the plan is there, and `sof-firmware` is in the packages of the desktop or not, and
/// never among the firmware that is installed without one.
fn planned(s: &Said, desktop: Option<&str>) -> Result<(), String> {
    let firmware = s.text.lines().find(|l| l.starts_with("  firmware packages: ")).ok_or("no line with the firmware packages")?;
    if firmware.contains(SOUND) {
        return Err("it is among the firmware of a system without a desktop".into());
    }
    let packages = s.text.lines().find_map(|l| l.strip_prefix("    packages: "));
    if packages == desktop { Ok(()) } else { Err(format!("the packages of the desktop are {packages:?}")) }
}

/// The install asked the index for what it then installs, with `sof-firmware` or without.
fn installs(s: &Said, sound: bool) -> Result<(), String> {
    let (asked, real) = (s.adds(true), s.adds(false));
    let Some(real) = real.iter().find(|p| p.contains(&"alpine-base")) else { return Err("it did not come to the install".into()) };
    if real.contains(&SOUND) != sound {
        return Err(format!("the install has {SOUND}: {}", !sound));
    }
    // Without firmware and desktop there is nothing to ask the index for.
    if asked.iter().all(|p| p == real) { Ok(()) } else { Err("it asked the index for something else than it installs".into()) }
}

/// `name() { ... }` of a script, as it stands there.
fn function(script: &str, name: &str) -> Result<String, String> {
    let at = script.find(&format!("\n{name}() {{\n")).ok_or(format!("the installer has no function {name}"))?;
    let end = script[at..].find("\n}\n").ok_or(format!("{name} does not end"))?;
    Ok(script[at + 1..at + end + 3].to_string())
}

/// The value of a plain `NAME="value"` of recipe.conf.
fn recipe(text: &str, name: &str) -> Option<String> {
    let value = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('='))?;
    Some(value.split(" #").next()?.trim().trim_matches('"').to_string())
}

/// /fix of the container; all under `root` in it goes to the same place of the container.
struct Fixture {
    dir: PathBuf,
    image: String,
}

impl Fixture {
    fn put(&self, path: &str, text: &str, mode: u32) -> Result<(), String> {
        let p = self.dir.join(path);
        fs::create_dir_all(p.parent().unwrap_or(&self.dir))
            .and_then(|()| fs::write(&p, text))
            .and_then(|()| fs::set_permissions(&p, fs::Permissions::from_mode(mode)))
            .map_err(|e| format!("{}: {e}", p.display()))
    }

    /// Runs `script` in a new container.
    fn sh(&self, script: &str) -> Result<Said, String> {
        let _ = fs::remove_file(self.dir.join("calls"));
        let mount = format!("{}:/fix", self.dir.display());
        let whole = format!("cp -R /fix/root/. / && mknod /dev/vdq b 240 0 && mknod /dev/vdq1 b 240 1 || exit 99\nexport PATH=/stub:$PATH\n{script}");
        let out = Command::new("docker")
            .args(["run", "--rm", "--network", "none", "-v", &mount, &self.image, "sh", "-c", &whole])
            .output()
            .map_err(|e| format!("docker: {e}"))?;
        if matches!(out.status.code(), Some(99 | 125..)) {
            return Err(format!("the container: {}", String::from_utf8_lossy(&out.stderr)));
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        Ok(Said { text, calls: fs::read_to_string(self.dir.join("calls")).unwrap_or_default() })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn fixture(root: &Path, installer: &str) -> Result<Fixture, String> {
    let read = |p: &str| fs::read_to_string(root.join(p)).map_err(|e| format!("{p}: {e}"));
    let branch = recipe(&read("recipe.conf")?, "ALPINE_BRANCH").ok_or("recipe.conf has no ALPINE_BRANCH")?;
    let dir = std::env::temp_dir().join(format!("installer-sound.{}", std::process::id()));
    let f = Fixture { dir, image: format!("alpine:{}", branch.trim_start_matches('v')) };
    let moved = [("/sys/", "/fix/sys/"), ("/proc/cpuinfo", "/fix/cpuinfo"), ("/proc/cmdline", "/fix/cmdline")];
    let program = moved.iter().fold(installer.to_string(), |t, (from, to)| t.replace(from, to));
    f.put("root/usr/sbin/installer", &program, 0o755)?;
    f.put("root/etc/os-release", "ID=testos\nPRETTY_NAME=\"Test\"\n", 0o644)?;
    f.put("root/usr/share/os/firmware.map", &read("overlay/usr/share/os/firmware.map")?, 0o644)?;
    f.put("root/usr/share/testos/desktop.packages", DESKTOP, 0o644)?;
    for name in ["sway/config", "xdg/foot/foot.ini", "xdg/foot/launcher.ini"] {
        f.put(&format!("root/usr/share/testos/{name}"), "x\n", 0o644)?;
    }
    f.put("root/usr/libexec/os/session-sway", "x\n", 0o755)?;
    f.put("sys/bus/pci/devices/0000:00:1f.3/modalias", &format!("{AUDIO}\n"), 0o644)?;
    f.put("cpuinfo", "vendor_id\t: GenuineIntel\n", 0o644)?;
    f.put("cmdline", "os.test=1\n", 0o644)?;
    f.put("plain.txt", "machine-description 1\ncpu GenuineIntel\n", 0o644)?;
    f.put("pass", "pass", 0o644)?;
    f.put("userpass", "pass\n", 0o644)?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    fs::copy(me, f.dir.join("stand-in")).map_err(|e| format!("stand-in: {e}"))?;
    fs::create_dir_all(f.dir.join("root/stub")).map_err(|e| e.to_string())?;
    for name in STAND_INS {
        let place = if name == "os-data-init" { "root/usr/libexec/os" } else { "root/stub" };
        symlink("/fix/stand-in", f.dir.join(place).join(name)).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(f)
}

fn run(root: &Path) -> Result<bool, String> {
    let path = root.join("overlay/usr/sbin/installer");
    let installer = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let f = fixture(root, &installer)?;
    let mut good = true;
    let mut tell = |what: &str, s: &Said, verdict: Result<(), String>| match verdict {
        Ok(()) => println!("ok   - {what}"),
        Err(why) => {
            good = false;
            println!("FAIL - {what}: {why}:\n{}\n-- calls:\n{}", s.text, s.calls);
        }
    };
    let shown = |s: &Said, yes: bool| if s.has_line(SHOWN) == yes { Ok(()) } else { Err(format!("the device with {SOUND} is shown: {}", !yes)) };

    let s = f.sh("installer plan --disk /dev/vdq --desktop no")?;
    tell("plan, no desktop: the audio device is named with what the desktop would bring, and nothing is picked for it", &s, shown(&s, true).and(planned(&s, None)));
    let s = f.sh("installer plan --disk /dev/vdq --desktop yes")?;
    tell("plan, with the desktop: sof-firmware is one of its packages", &s, shown(&s, true).and(planned(&s, Some("sway foot sof-firmware"))));
    let sized = s.adds(true).last().is_some_and(|p| p.ends_with(&["sway", "foot", SOUND]));
    tell("... and the size that plan gives is with it", &s, if sized { Ok(()) } else { Err("apk was asked for another desktop".into()) });
    let s = f.sh(&format!("installer plan --disk /dev/vdq --desktop yes {PLAIN}"))?;
    tell("plan, a machine whose sound needs nothing: the desktop is as it was", &s, shown(&s, false).and(planned(&s, Some("sway foot"))));

    for (more, sound, what) in [
        ("--desktop yes", true, "run, with the desktop: sof-firmware is installed, and the index was asked for it"),
        ("--desktop no", false, "run, no desktop: it is not installed"),
        (&format!("--desktop yes {PLAIN}"), false, "run, a machine whose sound needs nothing: it is not installed"),
    ] {
        let s = f.sh(&format!("{RUN} {more} < /dev/null"))?;
        tell(what, &s, installs(&s, sound));
    }

    let s = f.sh("installer set desktop yes && installer said")?;
    let sized = s.adds(true).last().is_some_and(|p| p.ends_with(&["sway", "foot", SOUND]));
    tell("the wizard gives the size of the desktop with it", &s, if sized { Ok(()) } else { Err("apk was asked for another desktop".into()) });

    let lay = function(&installer, "install_desktop")?;
    for (sound, list) in [(SOUND, "sway\nfoot\nsof-firmware\n"), ("", DESKTOP)] {
        let s = f.sh(&format!("set -eu; die() {{ echo \"$*\"; exit 1; }}; PRODUCT_ID=testos target=/t fw_sound='{sound}'\n{lay}install_desktop && cat /t/usr/share/testos/desktop.packages"))?;
        let what = if sound.is_empty() { "the installed system of another machine keeps the list of the medium" } else { "the installed system keeps it in the list of the desktop, for an `ao add` later" };
        tell(what, &s, if s.text == list { Ok(()) } else { Err("the list is another one".into()) });
    }

    let needs = function(&installer, "from_needs")?;
    for (locked, more, what) in [
        ("sway 1", " sof-firmware", "from the repository of a machine with the desktop: it is installed too"),
        ("foot 1", "", "from the repository of a machine without one: it is not"),
        ("sway 1\nsof-firmware 1", "", "from a repository that has it: nothing is added"),
    ] {
        let s = f.sh(&format!(
            "set -eu; log() {{ :; }}; base_packages() {{ :; }}; NETWORK_PACKAGES= DOAS_PACKAGES= LOGIN_PACKAGES= fw_packages= timezone_val= from_packages= from_root=/t fw_sound={SOUND}\n\
             mkdir -p /t/out/foreign; printf '{locked}\\n' > /t/out/locked\n{needs}from_needs; echo \"more:$from_more\""
        ))?;
        tell(what, &s, if s.text == format!("more:{more}\n") { Ok(()) } else { Err("another answer".into()) });
    }
    Ok(good)
}

fn main() -> ExitCode {
    let mut args = std::env::args();
    let name = args.next().unwrap_or_default();
    let name = name.rsplit('/').next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    if STAND_INS.contains(&name) {
        let line = format!("{name} {}\n", args.join(" "));
        if let Err(e) = fs::OpenOptions::new().create(true).append(true).open(CALLS).and_then(|mut f| f.write_all(line.as_bytes())) {
            eprintln!("{CALLS}: {e}");
            return ExitCode::from(98);
        }
        let (text, status) = stand_in(name, &args);
        print!("{text}");
        return ExitCode::from(status);
    }
    let [root] = args.as_slice() else {
        eprintln!("usage: installer_sound <checkout>");
        return ExitCode::from(2);
    };
    match run(Path::new(root)) {
        Ok(good) => ExitCode::from(u8::from(!good)),
        Err(e) => {
            println!("FAIL - {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str, calls: &str) -> Said {
        Said { text: text.into(), calls: calls.into() }
    }

    #[test]
    fn a_plan_has_it_with_the_desktop_only() {
        let none = "  firmware packages: intel-ucode\n  desktop: no, a text session\n";
        assert_eq!(planned(&said(none, ""), None), Ok(()));
        assert!(planned(&said(none, ""), Some("sway sof-firmware")).is_err());
        let with = "  firmware packages: intel-ucode\n  desktop: yes\n    packages: sway sof-firmware\n";
        assert_eq!(planned(&said(with, ""), Some("sway sof-firmware")), Ok(()));
        assert!(planned(&said(with, ""), None).is_err());
        assert!(planned(&said("  firmware packages: sof-firmware\n", ""), None).is_err());
        assert!(planned(&said("", ""), None).is_err());
    }

    #[test]
    fn an_install_is_what_the_index_was_asked_for() {
        let ask = "apk --root /a --initdb add\napk --root /a -X m add --simulate alpine-base sof-firmware\n";
        let real = "apk --root /t -X m add alpine-base sof-firmware\n";
        assert_eq!(installs(&said("", &format!("{ask}{real}")), true), Ok(()));
        assert!(installs(&said("", &format!("{ask}{real}")), false).is_err());
        assert!(installs(&said("", ask), true).is_err());
        assert!(installs(&said("", &format!("{ask}apk --root /t add alpine-base\n")), false).is_err());
        assert_eq!(installs(&said("", "apk --root /t add alpine-base\n"), false), Ok(()));
    }

    #[test]
    fn a_function_is_taken_as_it_stands() {
        let script = "a() { b; }\nf() {\n\tx\n}\n\ng() {\n\ty\n}\n";
        assert_eq!(function(script, "f").unwrap(), "f() {\n\tx\n}\n");
        assert!(function(script, "h").is_err());
    }

    #[test]
    fn the_stand_ins_answer_as_the_programs() {
        let args = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(stand_in("apk", &args("--root /a --initdb add")).1, 0);
        assert_eq!(stand_in("apk", &args("add --simulate x")).1, 0);
        assert_eq!(stand_in("apk", &args("add x")).1, 1);
        assert_eq!(stand_in("mountpoint", &[]).1, 1);
        assert_eq!(stand_in("os-data-init", &args("--check /dev/vdq")).1, 0);
    }
}
