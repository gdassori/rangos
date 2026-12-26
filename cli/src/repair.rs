//! `rang repair` (T04.6, plan/design/04-storage.md D04.10): checks and repairs the
//! encrypted root file system of an installed system, from the live medium.
//!
//! The person names the disk; the command never chooses one. On that disk it works on one
//! partition, the one whose GPT name is `<product id>-root`, and only while nothing else
//! uses it. `cryptsetup` asks for the passphrase itself, on the terminal: it never passes
//! through here. The checking is `fsck.ext4`'s:
//! 1. `-f -p` replays the journal and repairs what e2fsck counts as safe to repair;
//! 2. where that is not enough, `-f -n` lists what is left, and the person is asked;
//! 3. only with that yes (or `--yes`), `-f -y`, and `-f -n` again to see that it is clean.
//!
//! Whatever way this ends, the mapping it opened is closed, and no other. The mapping has a
//! name of its own (with the process id), so the one on the partition under that name is
//! this run's, also when a signal came between the opening and its report. A signal is
//! passed on to the program at work and then acted on here.
use crate::backup::PRODUCT_ID;
use crate::{agent, pkg};
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::os::unix::fs::{FileExt, FileTypeExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const CLEAN: u8 = 0;
const NOT_CHECKED: u8 = 1;
const USAGE_ERROR: u8 = 2;
const NOT_ROOT: u8 = 3;
const DAMAGED: u8 = 4;
const REPAIRED: u8 = 5;

pub const USAGE: &str = "\
usage: rang repair [--yes] [--json] <disk>
Checks the encrypted root file system of the system installed on <disk> (/dev/sda,
/dev/nvme0n1) and repairs it. Run it from the live medium, in the shell on the second
console (Ctrl-Alt-F2); without a disk it lists those that hold such a system.
It asks for the passphrase of the disk; the recovery key is accepted too. Then fsck.ext4
repairs what can be repaired without losing anything. If damage is left, you see what it
is and are asked before anything of it is discarded.
--yes    agree to that beforehand
--json   the result as one JSON object on stdout, everything else on stderr
Exit status: 0 clean, nothing had to be repaired; 5 repaired, and clean now; 4 not
repaired, damage is left; 1 not checked (no such disk, in use, wrong passphrase,
interrupted); 2 usage error; 3 not root.
";

/// The section of rang(1), on this verb and on the watcher.
pub const MAN: &str = "\
.SH REPAIR
.B rang repair
[\\-\\-yes] [\\-\\-json] \\fIdisk\\fR
.PP
Checks and repairs the encrypted root file system of the system installed on \\fIdisk\\fR
(/dev/sda, /dev/nvme0n1). It is run from the live medium, in the shell on the second console
(Ctrl\\-Alt\\-F2). On the installed system it only says so: a file system in use cannot be
repaired. Without a disk it lists the disks that hold an installed system; it never chooses
one. It works on one partition of that disk, the root, and only while nothing else uses it.
.PP
cryptsetup asks for the passphrase of the disk; the recovery key is accepted too. fsck.ext4
then repairs what it can repair without a decision. If damage is left, it is listed, and
nothing of it is repaired before you agree at the question or with \\-\\-yes: such a repair can
discard damaged files. What only lost its name goes to /lost+found of that system. Where
there is no terminal to ask on, the damage stays. The disk is closed again however this ends.
.SH DISK FULL
On the installed system cron measures the root file system at every boot and every five
minutes. From 90 % on, a login shell shows a notice (/run/os/disk.notice). From 95 % on, the
download caches of apk (/var/cache/apk) and of mise (~/.cache/mise of every account) are
emptied, and nothing else is ever deleted. From 98 % on, the notice says that programs are
about to fail. A cache directory that is a link, or on another file system, is left alone.
";

#[derive(Debug, Default, PartialEq)]
struct Asked {
    disk: Option<String>,
    yes: bool,
    json: bool,
    help: bool,
}

fn parse_args(args: &[String]) -> Result<Asked, String> {
    let mut a = Asked::default();
    for word in args {
        match word.as_str() {
            "--help" | "-h" => a.help = true,
            "--yes" | "-y" => a.yes = true,
            "--json" => a.json = true,
            w if w.starts_with('-') => return Err(format!("unknown flag: {w}")),
            _ if a.disk.is_some() => return Err("one disk at a time".into()),
            w => a.disk = Some(w.into()),
        }
    }
    Ok(a)
}

/// How a run ended, for the person: the exit status, and what to say.
#[derive(Debug, PartialEq)]
struct End(u8, String);

impl End {
    fn word(&self) -> &'static str {
        match self.0 {
            CLEAN => "clean",
            REPAIRED => "repaired",
            DAMAGED => "not repaired",
            _ => "not checked",
        }
    }
}

fn not_checked(why: impl Into<String>) -> End {
    End(NOT_CHECKED, why.into())
}

// ---------------------------------------------------------------------------
// signals
// ---------------------------------------------------------------------------

extern "C" {
    fn signal(sig: i32, handler: usize) -> usize;
    fn siginterrupt(sig: i32, flag: i32) -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
}
const SIGNALS: [i32; 3] = [1, 2, 15]; // HUP, INT, TERM
const SIGTERM: i32 = 15;

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}

/// From here a signal does not end this process; it is noticed where `stopped` is asked. A
/// program started from here gets the default again (exec resets a handler).
fn catch_signals() {
    for s in SIGNALS {
        // SAFETY: the handler only stores into an atomic. `siginterrupt`: the question to the
        // person must end with the signal instead of being asked on.
        unsafe {
            signal(s, on_signal as extern "C" fn(i32) as usize);
            siginterrupt(s, 1);
        }
    }
}

fn stopped() -> bool {
    STOP.load(Ordering::SeqCst)
}

const INTERRUPTED: &str = "interrupted; run it again to go on";

/// Starts `c` and waits for it, passing a signal on. Its exit status; `None`: a signal
/// ended it. `lines`: how many lines of its output to keep (then it is not shown), with the
/// number of all of them.
fn wait_for(c: &mut Command, lines: Option<usize>) -> Result<(Option<i32>, Vec<String>, usize), String> {
    let name = c.get_program().to_string_lossy().into_owned();
    if lines.is_some() {
        c.stdout(Stdio::piped());
    }
    let mut child = c.spawn().map_err(|e| format!("cannot run {name}: {e}"))?;
    let keep = lines.unwrap_or(0);
    let reader = child.stdout.take().map(|pipe| {
        std::thread::spawn(move || {
            let (mut kept, mut all) = (Vec::new(), 0);
            for line in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
                if let Some(line) = finding(&String::from_utf8_lossy(&line)) {
                    all += 1;
                    if kept.len() < keep {
                        kept.push(line);
                    }
                }
            }
            (kept, all)
        })
    });
    let mut told = false;
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| format!("{name}: {e}"))? {
            break s;
        }
        if stopped() && !told {
            // SAFETY: the child has not been waited for, so the number is still its own.
            unsafe { kill(child.id() as i32, SIGTERM) };
            told = true;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (kept, all) = reader.and_then(|r| r.join().ok()).unwrap_or_default();
    Ok((status.code(), kept, all))
}

/// What a line of `fsck.ext4 -n` says about the damage, without the "no" that is not the
/// person's answer; `None` for a line that says nothing about it.
fn finding(line: &str) -> Option<String> {
    let line = line.trim();
    let line = line.strip_suffix(" no").filter(|l| l.ends_with('?')).unwrap_or(line);
    let noise = ["e2fsck ", "Pass ", "IGNORED", "Fix?", "Clear?", "Connect to /lost+found?"].iter().any(|n| line.starts_with(n));
    let summary = line.contains("*****") || line.contains("% non-contiguous");
    (!line.is_empty() && !noise && !summary).then(|| line.chars().filter(|c| !c.is_control()).take(160).collect())
}

// ---------------------------------------------------------------------------
// the disk
// ---------------------------------------------------------------------------

fn read(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path).unwrap_or_default().trim().to_string()
}

fn names_in(dir: impl AsRef<Path>) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// The partitions of the disk `name` that are called `<product id>-root`.
fn roots_of(sys: &Path, name: &str) -> Vec<String> {
    let disk = sys.join("block").join(name);
    let want = format!("PARTNAME={PRODUCT_ID}-root");
    let is_root = |p: &String| disk.join(p).join("partition").exists() && read(disk.join(p).join("uevent")).lines().any(|l| l == want);
    names_in(&disk).into_iter().filter(is_root).collect()
}

/// One line for each disk with a root of this system on it.
fn candidates(sys: &Path) -> Vec<String> {
    names_in(sys.join("block"))
        .iter()
        .filter(|name| !roots_of(sys, name).is_empty())
        .map(|name| {
            let dir = sys.join("block").join(name);
            let gb = read(dir.join("size")).parse::<u64>().unwrap_or(0) * 512 / 100_000_000;
            format!("  /dev/{name}  {}.{} GB  {}", gb / 10, gb % 10, read(dir.join("device/model"))).trim_end().to_string()
        })
        .collect()
}

/// The root partition of the disk `name` (`vda` -> `vda2`), or why there is none to use.
fn find_root(sys: &Path, name: &str) -> Result<String, String> {
    if !sys.join("block").join(name).exists() {
        return Err(match std::fs::canonicalize(sys.join("class/block").join(name)).ok().filter(|p| p.join("partition").exists()) {
            Some(p) => format!(
                "/dev/{name} is a partition; name the whole disk: /dev/{}",
                p.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy()
            ),
            None => format!("/dev/{name} is not a disk"),
        });
    }
    match roots_of(sys, name).as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!("/dev/{name} has no partition named {PRODUCT_ID}-root: there is no installed system on it that this command knows")),
        _ => Err(format!("/dev/{name} has more than one partition named {PRODUCT_ID}-root; this command does not choose between them")),
    }
}

/// The device-mapper names of what holds the partition open.
fn held_by(sys: &Path, part: &str) -> Vec<String> {
    let dir = sys.join("class/block").join(part).join("holders");
    names_in(&dir).iter().map(|h| Some(read(dir.join(h).join("dm/name"))).filter(|n| !n.is_empty()).unwrap_or_else(|| h.clone())).collect()
}

/// Whether this system runs from a disk: then what `/` is mounted from is a device. The
/// live medium's `/` is in memory.
fn runs_from_disk(mounts: &str) -> bool {
    mounts.lines().filter_map(|l| l.split_once(' ')).any(|(from, rest)| from.starts_with("/dev/") && rest.starts_with("/ "))
}

/// What the superblock says about the file system.
#[derive(Debug, PartialEq, Clone, Copy)]
struct State {
    /// The changes of the last moments are in the journal and not yet in place.
    journal: bool,
    /// The system found an error while it ran.
    errors: bool,
    /// Marked as cleanly unmounted.
    valid: bool,
}

impl State {
    fn clean(self) -> bool {
        self.valid && !self.errors && !self.journal
    }
}

/// `sb`: the 1024 bytes at offset 1024. `None`: not a superblock of ext4.
fn state(sb: &[u8]) -> Option<State> {
    let word = |at: usize| Some(u16::from_le_bytes([*sb.get(at)?, *sb.get(at + 1)?]));
    (word(0x38)? == 0xEF53).then_some(())?;
    let marks = word(0x3A)?;
    Some(State { journal: word(0x60)? & 4 != 0, errors: marks & 2 != 0, valid: marks & 1 != 0 })
}

fn state_of(dev: &str) -> Option<State> {
    let mut sb = [0; 1024];
    std::fs::File::open(dev).ok()?.read_exact_at(&mut sb, 1024).ok()?;
    state(&sb)
}

// ---------------------------------------------------------------------------
// the repair
// ---------------------------------------------------------------------------

/// The mapping this run has opened, closed when it goes out of scope.
struct Opened {
    name: String,
}

impl Drop for Opened {
    fn drop(&mut self) {
        for wait in [0, 1, 2] {
            std::thread::sleep(Duration::from_secs(wait));
            // In a process group of its own: a second Ctrl-C must not stop it halfway.
            let mut c = Command::new("cryptsetup");
            c.args(["close", &self.name]).stdin(Stdio::null()).stdout(Stdio::null()).process_group(0);
            if wait < 2 {
                c.stderr(Stdio::null());
            }
            if c.status().is_ok_and(|s| s.success()) {
                return;
            }
        }
        eprintln!("rang repair: the disk could not be closed again; before you use it: cryptsetup close {}", self.name);
    }
}

/// Opens the partition; the person types the passphrase at `cryptsetup`'s own prompt.
fn open(sys: &Path, part: &str) -> Result<Opened, End> {
    let name = format!("{PRODUCT_ID}-repair-{}", std::process::id());
    let dev = format!("/dev/{part}");
    // The live medium loads these when they are first needed; asked for here, a failure to
    // do so shows in cryptsetup's own words below.
    for module in ["dm_mod", "dm_crypt", "xts", "aesni_intel"] {
        let _ = Command::new("modprobe").arg(module).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let status = wait_for(Command::new("cryptsetup").args(["open", "--type", "luks", &dev, &name]).stdout(std::io::stderr()), None);
    // Asked of the kernel, not of the exit status: opened is what has to be closed.
    let opened = held_by(sys, part).contains(&name).then(|| Opened { name });
    match (status, opened) {
        _ if stopped() => Err(not_checked(INTERRUPTED)),
        (Ok((Some(0), ..)), Some(o)) => Ok(o),
        (Ok((Some(2), ..)), _) => Err(not_checked("that is not the passphrase of this disk, nor its recovery key. Nothing was changed")),
        (Err(e), _) => Err(not_checked(e)),
        _ => Err(not_checked(format!("{dev} could not be opened (cryptsetup says why above). Nothing was changed"))),
    }
}

/// The exit status of `fsck.ext4`, a sum of these.
const FSCK_CHANGED: i32 = 1 | 2;
const FSCK_LEFT: i32 = 4;
const FSCK_FAILED: i32 = 8;

struct Repair<'a> {
    disk: &'a str,
    dev: String,
    yes: bool,
    say: &'a mut dyn Write,
}

impl Repair<'_> {
    fn say(&mut self, text: &str) {
        let _ = writeln!(self.say, "{text}");
        let _ = self.say.flush();
    }

    fn fsck(&self, how: &str, lines: Option<usize>) -> Result<(i32, Vec<String>, usize), End> {
        let mut c = Command::new("fsck.ext4");
        c.args(["-f", how]).stdin(Stdio::null());
        if lines.is_none() {
            // On stderr with everything else that is not the result.
            c.stdout(std::io::stderr());
            // The checks of a large disk take minutes: a bar, where somebody is looking.
            if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
                c.args(["-C", "0"]).stdin(Stdio::inherit());
            }
        }
        c.arg(&self.dev);
        let (code, kept, all) = wait_for(&mut c, lines).map_err(not_checked)?;
        match code {
            _ if stopped() => Err(not_checked(INTERRUPTED)),
            Some(code @ 0..=15) => Ok((code, kept, all)),
            Some(code) => Err(not_checked(format!("fsck.ext4 ended with status {code}"))),
            None => Err(not_checked("fsck.ext4 was stopped by a signal; run it again")),
        }
    }

    fn agreed(&mut self) -> Result<bool, End> {
        if self.yes {
            return Ok(true);
        }
        if !std::io::stdin().is_terminal() {
            return Ok(false);
        }
        let _ = write!(self.say, "Repair it now? [y/N] ");
        let _ = self.say.flush();
        let mut answer = [0; 64];
        let n = std::io::stdin().read(&mut answer).unwrap_or(0);
        if stopped() {
            self.say("");
            return Err(not_checked(INTERRUPTED));
        }
        Ok(matches!(String::from_utf8_lossy(&answer[..n]).trim(), "y" | "Y" | "yes"))
    }

    fn repaired(&self, more: &str) -> End {
        End(REPAIRED, format!("the file system on {} was repaired and is clean now{more}. The system can be started from it", self.disk))
    }

    fn run(&mut self) -> Result<End, End> {
        let before = state_of(&self.dev);
        self.say(match before {
            None => "Its first block does not describe a file system any more.",
            Some(s) if s.errors => "The system has marked it as damaged.",
            Some(s) if s.journal => "It was not closed properly: the last changes are still in its journal.",
            Some(s) if !s.valid => "It was not closed properly.",
            Some(_) => "It is marked as clean; checking it all the same.",
        });
        let (code, ..) = self.fsck("-p", None)?;
        if code & (FSCK_LEFT | FSCK_FAILED) == 0 && state_of(&self.dev).is_some_and(State::clean) {
            return Ok(if code & FSCK_CHANGED == 0 && before.is_some_and(State::clean) {
                End(CLEAN, format!("the file system on {} is clean; nothing had to be repaired", self.disk))
            } else {
                self.repaired("")
            });
        }

        self.say("\nThere is damage that cannot be repaired without a decision. Looking at all of it; this changes nothing.");
        let (code, found, all) = self.fsck("-n", Some(20))?;
        if code & FSCK_FAILED != 0 {
            return Ok(End(
                DAMAGED,
                format!("there is no file system on {} that fsck.ext4 can read, not even through its spare copies. It was left as it is; what you have is your backup", self.disk),
            ));
        }
        self.say("What fsck.ext4 found:");
        for line in &found {
            self.say(&format!("  {line}"));
        }
        if all > found.len() {
            self.say(&format!("  ... and {} more", all - found.len()));
        }
        self.say(
            "Repairing this can discard damaged files and folders, or parts of them. What only lost its name\n\
             goes to /lost+found of that system. It cannot be undone: if something on the disk is not in a\n\
             backup, copy the whole disk first.",
        );
        if !self.agreed()? {
            return Ok(End(DAMAGED, format!("damage is left on {}: repairing it needs your yes (at the question, or --yes)", self.disk)));
        }
        // A second round finds what the first one could only see once it had finished.
        for _ in 0..2 {
            self.fsck("-y", None)?;
            if self.fsck("-n", Some(0))?.0 == 0 && state_of(&self.dev).is_some_and(State::clean) {
                return Ok(self.repaired("; what lost its name is in /lost+found"));
            }
        }
        Ok(End(DAMAGED, format!("fsck.ext4 could not repair the file system on {}. Copy what can still be read, then install again and restore your backup", self.disk)))
    }
}

/// From the name of a disk to the end of its repair.
fn repair(disk: &str, yes: bool, say: &mut dyn Write) -> Result<End, End> {
    let sys = Path::new("/sys");
    let path = std::fs::canonicalize(disk).map_err(|e| not_checked(format!("{disk}: {e}")))?;
    if !std::fs::metadata(&path).is_ok_and(|m| m.file_type().is_block_device()) {
        return Err(not_checked(format!("{disk} is not a disk")));
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let part = find_root(sys, &name).map_err(not_checked)?;
    let held = held_by(sys, &part);
    if !held.is_empty() {
        return Err(not_checked(format!(
            "/dev/{part} is in use (as /dev/mapper/{}). Unmount it and close it first: cryptsetup close {}",
            held.join(", /dev/mapper/"),
            held[0]
        )));
    }
    let _ = writeln!(say, "Checking the root file system on /dev/{part}.");
    let _ = say.flush();
    catch_signals();
    let opened = open(sys, &part)?;
    let end = Repair { disk, dev: format!("/dev/mapper/{}", opened.name), yes, say }.run();
    drop(opened);
    end
}

const RUNNING: &str = "\
rang repair: not checked: this system is running from its disk, and a file system in use cannot
be repaired.
Start the machine from the live medium, the USB stick it was installed from. There, press
Ctrl-Alt-F2 for a shell and type: rang repair
It lists the disks it can work on. The disk's passphrase or recovery key is needed.
";

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let asked = match parse_args(args) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "rang repair: {e}\nusage: rang repair [--yes] [--json] <disk> (rang repair --help)");
            return USAGE_ERROR;
        }
    };
    if asked.help {
        let _ = write!(out, "{USAGE}");
        return 0;
    }
    if runs_from_disk(&read("/proc/mounts")) {
        let _ = write!(err, "{RUNNING}");
        if asked.json {
            let _ = writeln!(out, "{{\"result\":\"not checked\"}}");
        }
        return NOT_CHECKED;
    }
    if !pkg::is_root() {
        let _ = writeln!(err, "rang repair: only root can open the disk");
        return NOT_ROOT;
    }
    let Some(disk) = asked.disk else {
        let found = candidates(Path::new("/sys"));
        let _ = if found.is_empty() {
            writeln!(err, "rang repair: no disk of this machine holds an installed system (a partition named {PRODUCT_ID}-root)")
        } else {
            writeln!(err, "rang repair: name the disk to repair. An installed system is on:\n{}", found.join("\n"))
        };
        return USAGE_ERROR;
    };
    let (Ok(end) | Err(end)) = repair(&disk, asked.yes, err);
    let _ = err.flush();
    if asked.json {
        let _ = writeln!(out, "{{\"disk\":{},\"result\":\"{}\"}}", agent::json_string(&disk), end.word());
    }
    let line = format!("rang repair: {}: {}.", end.word(), end.1);
    let _ = if asked.json || end.0 == NOT_CHECKED || end.0 == DAMAGED { writeln!(err, "{line}") } else { writeln!(out, "{line}") };
    end.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn words(w: &[&str]) -> Result<Asked, String> {
        parse_args(&w.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn one_disk_and_known_flags_only() {
        assert_eq!(words(&["/dev/vda", "--yes"]).unwrap(), Asked { disk: Some("/dev/vda".into()), yes: true, ..Asked::default() });
        assert_eq!(words(&[]).unwrap(), Asked::default());
        assert!(words(&["--force", "/dev/vda"]).is_err());
        assert!(words(&["/dev/vda", "/dev/vdb"]).is_err());
    }

    /// The help states every exit status there is, and the ends have the words it uses.
    #[test]
    fn the_exit_statuses_are_apart_and_documented() {
        let all = [CLEAN, NOT_CHECKED, USAGE_ERROR, NOT_ROOT, DAMAGED, REPAIRED];
        for (i, n) in all.iter().enumerate() {
            assert!(!all[..i].contains(n));
        }
        for text in ["0 clean", "5 repaired", "4 not\nrepaired", "1 not checked", "2 usage", "3 not root"] {
            assert!(USAGE.contains(text), "{text}");
        }
        let words: Vec<_> = [CLEAN, REPAIRED, DAMAGED, NOT_CHECKED].iter().map(|n| End(*n, String::new()).word()).collect();
        assert_eq!(words, ["clean", "repaired", "not repaired", "not checked"]);
    }

    #[test]
    fn only_a_root_on_a_device_is_a_system_that_runs_from_its_disk() {
        assert!(runs_from_disk("proc /proc proc rw 0 0\n/dev/mapper/x-root / ext4 rw 0 0\n"));
        assert!(!runs_from_disk("rootfs / rootfs rw 0 0\n/dev/mapper/x /mnt ext4 rw 0 0\n/dev/vdb1 /media vfat rw 0 0\n"));
        assert!(!runs_from_disk("none / tmpfs rw 0 0\n"));
    }

    #[test]
    fn the_superblock_says_whether_it_is_clean() {
        let sb = |magic: u16, marks: u16, incompat: u16| {
            let mut b = [0u8; 1024];
            b[0x38..0x3A].copy_from_slice(&magic.to_le_bytes());
            b[0x3A..0x3C].copy_from_slice(&marks.to_le_bytes());
            b[0x60..0x62].copy_from_slice(&incompat.to_le_bytes());
            state(&b)
        };
        assert!(sb(0xEF53, 1, 0x2C2).unwrap().clean());
        assert_eq!(sb(0xEF53, 1, 0x2C6), Some(State { journal: true, errors: false, valid: true }));
        assert_eq!(sb(0xEF53, 3, 0x2C2), Some(State { journal: false, errors: true, valid: true }));
        assert_eq!(sb(0xEF53, 0, 0x2C2), Some(State { journal: false, errors: false, valid: false }));
        assert_eq!((sb(0, 1, 0), state(&[])), (None, None));
    }

    #[test]
    fn the_findings_leave_out_what_says_nothing_about_the_damage() {
        let kept = |l: &str| finding(l);
        assert_eq!(kept("Unattached inode 14").as_deref(), Some("Unattached inode 14"));
        assert_eq!(kept("Entry 'd' in / (2) has deleted/unused inode 13.  Clear? no").as_deref(), Some("Entry 'd' in / (2) has deleted/unused inode 13.  Clear?"));
        assert_eq!(kept("a name that ends in piano").as_deref(), Some("a name that ends in piano"));
        assert_eq!(kept("a \u{1b}[31mname\u{7}").as_deref(), Some("a [31mname"));
        for l in ["", "Fix? no", "Connect to /lost+found? no", "Pass 1: Checking inodes, blocks, and sizes", "e2fsck 1.47.4 (6-Mar-2025)",
            "x-root: ********** WARNING: Filesystem still has errors **********", "x-root: 17/16384 files (0.0% non-contiguous), 9550/65536 blocks"] {
            assert_eq!(kept(l), None, "{l}");
        }
    }

    /// A made-up /sys: the disks with their partitions, `(disk, [(partition, its name)])`.
    fn sys(test: &str, disks: &[(&str, &[(&str, &str)])]) -> PathBuf {
        let top = std::env::temp_dir().join(format!("rang-repair-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(top.join("class/block")).unwrap();
        for (disk, parts) in disks {
            let d = top.join("block").join(disk);
            std::fs::create_dir_all(d.join("queue")).unwrap();
            std::fs::write(d.join("size"), "4000000\n").unwrap();
            std::os::unix::fs::symlink(&d, top.join("class/block").join(disk)).unwrap();
            for (part, name) in *parts {
                let p = d.join(part);
                std::fs::create_dir_all(p.join("holders")).unwrap();
                std::fs::write(p.join("partition"), "1\n").unwrap();
                std::fs::write(p.join("uevent"), format!("DEVTYPE=partition\nPARTNAME={name}\n")).unwrap();
                std::os::unix::fs::symlink(&p, top.join("class/block").join(part)).unwrap();
            }
        }
        top
    }

    #[test]
    fn the_root_is_found_by_its_name_and_never_guessed() {
        let root = format!("{PRODUCT_ID}-root");
        let esp = format!("{PRODUCT_ID}-esp");
        let near = format!("{PRODUCT_ID}-root2");
        let t = sys(
            "find",
            &[
                ("vda", &[("vda1", &esp), ("vda2", &root)]),
                ("nvme0n1", &[("nvme0n1p1", &esp), ("nvme0n1p2", &root)]),
                ("sdb", &[("sdb1", "data"), ("sdb2", &near)]),
                ("sdc", &[("sdc1", &root), ("sdc2", &root)]),
                ("sdd", &[]),
            ],
        );
        assert_eq!(find_root(&t, "vda").unwrap(), "vda2");
        assert_eq!(find_root(&t, "nvme0n1").unwrap(), "nvme0n1p2");
        assert!(find_root(&t, "sdb").unwrap_err().contains("no partition named"));
        assert!(find_root(&t, "sdd").unwrap_err().contains("no partition named"));
        assert!(find_root(&t, "sdc").unwrap_err().contains("does not choose"));
        assert_eq!(find_root(&t, "vda2").unwrap_err(), "/dev/vda2 is a partition; name the whole disk: /dev/vda");
        assert_eq!(find_root(&t, "sdz").unwrap_err(), "/dev/sdz is not a disk");
        assert_eq!(candidates(&t), ["  /dev/nvme0n1  2.0 GB", "  /dev/sdc  2.0 GB", "  /dev/vda  2.0 GB"]);

        assert!(held_by(&t, "vda2").is_empty());
        std::fs::create_dir_all(t.join("block/vda/vda2/holders/dm-0/dm")).unwrap();
        std::fs::write(t.join("block/vda/vda2/holders/dm-0/dm/name"), "x-root\n").unwrap();
        assert_eq!(held_by(&t, "vda2"), ["x-root"]);
        std::fs::remove_dir_all(&t).unwrap();
    }
}
