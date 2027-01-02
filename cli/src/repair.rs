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
//! A name says little about a disk: a node of any name can lead to any disk, and a disk can
//! be unplugged and another one put in its place while this runs. So the disk is what the
//! numbers of the node the person named say (major:minor, looked up in /sys), and is held
//! to its `diskseq`, which the kernel gives to every disk anew; the partition and the mapping are
//! compared by number too, once more before every fsck (`Target`).
//!
//! Whatever way this ends, the mapping it opened is closed, and no other. The mapping has a
//! name of its own (with the process id), so the one on the partition under that name is
//! this run's, also when a signal came between the opening and its report. A signal is
//! passed on to the program at work and then acted on here.
use crate::backup::PRODUCT_ID;
use crate::{agent, pkg};
use std::fs::File;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::os::unix::fs::{FileExt, FileTypeExt, MetadataExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const CLEAN: u8 = 0;
const NOT_CHECKED: u8 = 1;
const USAGE_ERROR: u8 = 2;
const NOT_ROOT: u8 = 3;
pub const DAMAGED: u8 = 4;
pub const REPAIRED: u8 = 5;

pub const USAGE: &str = "\
usage: rang repair [--yes] [--json] <disk>
       rang repair --guide
Checks the encrypted root file system of the system installed on <disk> (/dev/sda,
/dev/nvme0n1) and repairs it. Run it from the live medium, in the shell on the second
console (Ctrl-Alt-F2); without a disk it lists those that hold such a system.
It asks for the passphrase of the disk; the recovery key is accepted too. Then fsck.ext4
repairs what can be repaired without losing anything. If damage is left, you see what it
is and are asked before anything of it is discarded.
--yes    agree to that beforehand
--json   the result as one JSON object on stdout, everything else on stderr
--guide  how to recover an installed system step by step, for what this command does not
         repair: a damaged package list, a machine that does not start any more
Exit status: 0 clean, nothing had to be repaired; 5 repaired, and clean now; 4 not
repaired, damage is left; 1 not checked (no such disk, in use, wrong passphrase,
interrupted); 2 usage error; 3 not root.
";

/// The section of rang(1), on this verb and on the watcher.
pub const MAN: &str = "\
.SH REPAIR
.B rang repair
[\\-\\-yes] [\\-\\-json] \\fIdisk\\fR
.br
.B rang repair \\-\\-guide
.PP
Checks and repairs the encrypted root file system of the system installed on \\fIdisk\\fR
(/dev/sda, /dev/nvme0n1). It is run from the live medium, in the shell on the second console
(Ctrl\\-Alt\\-F2). On the installed system it only says so: a file system in use cannot be
repaired. Without a disk it lists the disks that hold an installed system; it never chooses
one. It works on one partition of that disk, the root, and only while nothing else uses it.
A node that has the name of one disk and leads to another is refused, and the command stops
when another disk is in the place of the first one while it runs.
.PP
cryptsetup asks for the passphrase of the disk; the recovery key is accepted too. fsck.ext4
then repairs what it can repair without a decision. If damage is left, it is listed, and
nothing of it is repaired before you agree at the question or with \\-\\-yes: such a repair can
discard damaged files. What only lost its name goes to /lost+found of that system. Where
there is no terminal to ask on, the damage stays. The disk is closed again however this ends.
.PP
With \\-\\-guide it shows how an installed system is recovered step by step: a package list that
cannot be repaired otherwise, and a machine that does not start any more. That page is in the
program, so it is there on the live medium and without a network, for every account.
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
    guide: bool,
}

fn parse_args(args: &[String]) -> Result<Asked, String> {
    let mut a = Asked::default();
    for word in args {
        match word.as_str() {
            "--help" | "-h" => a.help = true,
            "--yes" | "-y" => a.yes = true,
            "--json" => a.json = true,
            "--guide" => a.guide = true,
            w if w.starts_with('-') => return Err(format!("unknown flag: {w}")),
            _ if a.disk.is_some() => return Err("one disk at a time".into()),
            w => a.disk = Some(w.into()),
        }
    }
    if a.guide && (a.yes || a.json || a.disk.is_some()) {
        return Err("--guide stands alone".into());
    }
    Ok(a)
}

/// The page that the notices of the system send a person to. It is needed where nothing else is to
/// be had: on the live medium, without a network, on a system that is damaged (F103).
const GUIDE: &str = include_str!("../../docs/recovery.md");

/// The page as it is read on a console: its paragraphs set anew in `WIDTH` columns, and without what
/// stands in it for the tests and for a browser.
fn guide(page: &str) -> String {
    let (mut text, mut block, mut code) = (String::new(), String::new(), false);
    for l in page.lines().chain([""]) {
        let (fence, item) = (l.starts_with("```"), l.starts_with("- "));
        if fence || code || item || l.is_empty() || l.starts_with('#') {
            text += &set(&block);
            block.clear();
        }
        code ^= fence;
        if fence || l.starts_with("<!--") {
            continue;
        } else if code && !l.is_empty() {
            text += &format!("    {l}\n");
        } else if l.is_empty() || l.starts_with('#') {
            text += &format!("{l}\n");
        } else {
            block += &format!("{l} ");
        }
    }
    // The line of the end of the page.
    text.pop();
    text
}

const WIDTH: usize = 78;

/// One paragraph or one item of a list, with the lines of an item below its text. A link to another
/// part of the page is the name of that part.
fn set(block: &str) -> String {
    let mut plain = block.to_string();
    while let Some((before, rest)) = plain.split_once("](#") {
        let (Some((lead, name)), Some((_, after))) = (before.rsplit_once('['), rest.split_once(')')) else { break };
        plain = format!("{lead}\"{name}\"{after}");
    }
    let indent = if plain.starts_with("- ") { "  " } else { "" };
    let (mut text, mut line) = (String::new(), String::new());
    for word in plain.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > WIDTH {
            text += &format!("{line}\n");
            line = format!("{indent}{word}");
        } else {
            line += if line.is_empty() { "" } else { " " };
            line += word;
        }
    }
    if line.is_empty() { text } else { format!("{text}{line}\n") }
}

/// Shows `text`: in `pager` on a terminal, where it is longer than the screen; else, and when there
/// is no such program, as it is.
fn show(text: &str, pager: Option<&str>, out: &mut dyn Write) {
    if let Some(mut less) = pager.and_then(|p| Command::new(p).stdin(Stdio::piped()).spawn().ok()) {
        // Who leaves it before the end has read enough.
        let _ = less.stdin.take().map(|mut to| to.write_all(text.as_bytes()));
        let _ = less.wait();
        return;
    }
    let _ = out.write_all(text.as_bytes());
}

/// How a run ended, for the person: the exit status, and what to say.
#[derive(Debug, PartialEq)]
pub struct End(pub u8, pub String);

impl End {
    pub fn word(&self) -> &'static str {
        match self.0 {
            CLEAN => "clean",
            REPAIRED => "repaired",
            DAMAGED => "not repaired",
            _ => "not checked",
        }
    }
}

pub fn not_checked(why: impl Into<String>) -> End {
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
pub fn catch_signals() {
    for s in SIGNALS {
        // SAFETY: the handler only stores into an atomic. `siginterrupt`: the question to the
        // person must end with the signal instead of being asked on.
        unsafe {
            signal(s, on_signal as extern "C" fn(i32) as usize);
            siginterrupt(s, 1);
        }
    }
}

/// The same for a program that always comes to its end, with the key for QUIT too. A signal that
/// whoever started it has ignored stays so, also for the programs started from here.
pub(crate) fn catch_signals_not_ignored() {
    const QUIT: i32 = 3;
    const SIG_IGN: usize = 1;
    for s in SIGNALS.into_iter().chain([QUIT]) {
        // SAFETY: as above; the handler is back to what it was where that was no handler.
        unsafe {
            if signal(s, on_signal as extern "C" fn(i32) as usize) == SIG_IGN {
                signal(s, SIG_IGN);
            }
        }
    }
}

/// Also used by `os-rescue` (T04.14), a binary module outside this crate, so this stays `pub`.
pub fn stopped() -> bool {
    STOP.load(Ordering::SeqCst)
}

const INTERRUPTED: &str = "interrupted; run it again to go on";

/// Starts `c` and waits for it, passing a signal on. Its exit status; `None`: a signal
/// ended it. `lines`: how many lines of its output to keep (then it is not shown), with the
/// number of all of them.
pub(crate) fn wait_for(c: &mut Command, lines: Option<usize>) -> Result<(Option<i32>, Vec<String>, usize), String> {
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

pub fn read(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path).unwrap_or_default().trim().to_string()
}

pub fn names_in(dir: impl AsRef<Path>) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// The partitions that are called `<product id>-root`, of the disk whose directory in /sys
/// is `disk`.
pub fn roots_of(disk: &Path) -> Vec<String> {
    let want = format!("PARTNAME={PRODUCT_ID}-root");
    let is_root = |p: &String| disk.join(p).join("partition").exists() && read(disk.join(p).join("uevent")).lines().any(|l| l == want);
    names_in(disk).into_iter().filter(is_root).collect()
}

/// One line for each disk with a root of this system on it.
fn candidates(sys: &Path) -> Vec<String> {
    names_in(sys.join("block"))
        .iter()
        .filter(|name| !roots_of(&sys.join("block").join(name)).is_empty())
        .map(|name| {
            let dir = sys.join("block").join(name);
            let gb = read(dir.join("size")).parse::<u64>().unwrap_or(0) * 512 / 100_000_000;
            format!("  /dev/{name}  {}.{} GB  {}", gb / 10, gb % 10, read(dir.join("device/model"))).trim_end().to_string()
        })
        .collect()
}

/// `major:minor`, as the `dev` files of /sys write it.
fn number(rdev: u64) -> String {
    let major = (rdev >> 8 & 0xfff) | (rdev >> 32 & !0xfff);
    let minor = (rdev & 0xff) | (rdev >> 12 & 0xffff_ff00);
    format!("{major}:{minor}")
}

/// A block device's node, opened, and its number. While it is open the kernel gives the
/// number to no other device.
pub fn open_node(path: &Path) -> Result<(File, String), String> {
    let is_disk = |m: &std::fs::Metadata| m.file_type().is_block_device();
    // Looked at first: opening something else than a disk can wait for ever.
    let node = match std::fs::metadata(path) {
        Ok(m) if is_disk(&m) => File::open(path),
        Ok(_) => return Err(format!("{} is not a disk", path.display())),
        Err(e) => Err(e),
    };
    let node = node.map_err(|e| format!("{}: {e}", path.display()))?;
    match node.metadata() {
        Ok(m) if is_disk(&m) => Ok((node, number(m.rdev()))),
        _ => Err(format!("{} is not a disk", path.display())),
    }
}

/// The root partition this run works on, by the numbers of the kernel.
#[derive(Debug)]
pub struct Target {
    pub sys: PathBuf,
    /// The names, `vda` and `vda2`: for messages, and to find the nodes, whose numbers are
    /// then compared with these.
    pub disk: String,
    pub part: String,
    pub disk_no: String,
    pub part_no: String,
    /// The kernel counts the disks it has seen: another disk under the same name and number
    /// has another `diskseq`.
    pub seq: String,
}

impl Target {
    /// The disk with the number `no`, which the node `node` has, and the one root on it; or
    /// why there is none to use.
    pub fn find(sys: &Path, node: &Path, no: &str) -> Result<Target, String> {
        let shown = node.display();
        let name_of = |p: Option<&Path>| p.and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
        let dir = std::fs::canonicalize(sys.join("dev/block").join(no)).map_err(|_| format!("{shown} is not a disk of this machine any more"))?;
        let disk = name_of(Some(&dir));
        if dir.join("partition").exists() {
            return Err(format!("{shown} is a partition; name the whole disk: /dev/{}", name_of(dir.parent())));
        }
        if disk != name_of(Some(node)) {
            return Err(format!("{shown} has the name of one disk and leads to another, /dev/{disk}. If that is the one you mean, name it"));
        }
        let part = match roots_of(&dir).as_slice() {
            [one] => one.clone(),
            [] => return Err(format!("{shown} has no partition named {PRODUCT_ID}-root: there is no installed system on it that this command knows")),
            _ => return Err(format!("{shown} has more than one partition named {PRODUCT_ID}-root; this command does not choose between them")),
        };
        let (part_no, seq) = (read(dir.join(&part).join("dev")), read(dir.join("diskseq")));
        if part_no.is_empty() || seq.is_empty() {
            return Err(format!("the kernel does not say which disk {shown} is (no dev or diskseq in {})", dir.display()));
        }
        Ok(Target { sys: sys.into(), disk, part, disk_no: no.into(), part_no, seq })
    }

    fn dir_of(&self, no: &str) -> PathBuf {
        self.sys.join("dev/block").join(no)
    }

    /// What holds the partition open: `(device-mapper name, directory in /sys)`.
    pub fn holders(&self) -> Vec<(String, PathBuf)> {
        let dir = self.dir_of(&self.part_no).join("holders");
        let named = |h: String| {
            let of = dir.join(&h);
            (Some(read(of.join("dm/name"))).filter(|n| !n.is_empty()).unwrap_or(h), of)
        };
        names_in(&dir).into_iter().map(named).collect()
    }

    /// Whether the disk is the one it was at the start.
    fn same_disk(&self) -> Result<(), String> {
        let dir = self.dir_of(&self.disk_no);
        if read(dir.join("diskseq")) == self.seq && read(dir.join(&self.part).join("dev")) == self.part_no {
            Ok(())
        } else {
            Err(format!("/dev/{} is not the disk it was at the start: it was unplugged, or another one is in its place. Nothing more was done to it", self.disk))
        }
    }

    /// The number of the mapping `name`, which has to sit on this partition and on nothing
    /// else.
    fn mapping(&self, name: &str) -> Result<String, String> {
        let wrong = || format!("/dev/mapper/{name} does not lead to /dev/{} alone. Nothing more was done to it", self.part);
        let (_, dir) = self.holders().into_iter().find(|(n, _)| n == name).ok_or_else(wrong)?;
        let slaves: Vec<String> = names_in(dir.join("slaves")).iter().map(|s| read(dir.join("slaves").join(s).join("dev"))).collect();
        let no = read(dir.join("dev"));
        if slaves == [self.part_no.as_str()] && !no.is_empty() { Ok(no) } else { Err(wrong()) }
    }

    /// All of it, before a program is given the mapping `name`: the same disk, the mapping on
    /// its root, and the node of the mapping leading to that mapping.
    pub fn check(&self, name: &str) -> Result<(), String> {
        self.same_disk()?;
        let node = Path::new("/dev/mapper").join(name);
        let (_, no) = open_node(&node)?;
        if self.mapping(name)? == no { Ok(()) } else { Err(format!("{} leads to another device than its name says. Nothing more was done to it", node.display())) }
    }
}

/// Whether this system runs from a disk: then what `/` is mounted from is a device. The
/// live medium's `/` is in memory.
pub fn runs_from_disk(mounts: &str) -> bool {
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

/// The mapping this run has opened, closed when it goes out of scope unless it was explicitly
/// kept or closed with a checked outcome.
pub struct Opened {
    name: String,
    armed: bool,
}

impl Opened {
    pub(crate) fn new(name: String) -> Self {
        Self { name, armed: true }
    }

    /// Leave this mapping open on purpose: `os-rescue` opens one for the live session, and
    /// closes it again with `os-rescue close` after the person has used the mounted root.
    pub fn keep(mut self) {
        self.armed = false;
    }

    /// Close this mapping now, returning whether it really was closed.
    pub fn close(&mut self) -> Result<(), String> {
        if !self.armed {
            return Ok(());
        }
        close_mapping(&self.name)?;
        self.armed = false;
        Ok(())
    }

    /// Stop the destructor from trying again after an explicit close attempt was made.
    pub fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if self.armed {
            let _ = close_mapping(&self.name);
        }
    }
}

/// Closes a mapping of ours, trying a few times so a busy device-mapper table can settle.
/// Returns an error when the mapping is still open, so a caller that must release a disk can
/// say so instead of claiming it is closed.
pub fn close_mapping(name: &str) -> Result<(), String> {
    for wait in [0, 1, 2] {
        std::thread::sleep(Duration::from_secs(wait));
        // In a process group of its own: a second Ctrl-C must not stop it halfway.
        let mut c = Command::new("cryptsetup");
        c.args(["close", name]).stdin(Stdio::null()).stdout(Stdio::null()).process_group(0);
        if wait < 2 {
            c.stderr(Stdio::null());
        }
        if c.status().is_ok_and(|s| s.success()) {
            return Ok(());
        }
    }
    let why = format!("cryptsetup close {name} failed; the mapping may still be open");
    eprintln!("rang repair: the disk could not be closed again; before you use it: {why}");
    Err(why)
}

/// Opens the partition under `name`; the person types the passphrase at `cryptsetup`'s own prompt.
pub fn open_named(target: &Target, name: &str) -> Result<Opened, End> {
    let dev = format!("/dev/{}", target.part);
    // The live medium loads these when they are first needed; asked for here, a failure to
    // do so shows in cryptsetup's own words below.
    for module in ["dm_mod", "dm_crypt", "xts", "aesni_intel"] {
        let _ = Command::new("modprobe").arg(module).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    // Open until cryptsetup has opened it itself, so that its number stays its own.
    let (_node, no) = open_node(Path::new(&dev)).map_err(not_checked)?;
    if no != target.part_no {
        return Err(not_checked(format!("{dev} leads to another device than its name says. Nothing was opened")));
    }
    target.same_disk().map_err(not_checked)?;
    let status = wait_for(Command::new("cryptsetup").args(["open", "--type", "luks", &dev, name]).stdout(std::io::stderr()), None);
    // What has to be closed: what cryptsetup says it has made (it refuses a name that is
    // taken), and, where a signal came before it could say so, what is on the partition
    // under this run's name. A mapping of this name that is neither is somebody else's.
    let made = matches!(status, Ok((Some(0), ..))) || target.holders().iter().any(|(n, _)| n == name);
    let opened = made.then(|| Opened::new(name.into()));
    match (status, opened) {
        _ if stopped() => Err(not_checked(INTERRUPTED)),
        (Ok((Some(0), ..)), Some(o)) => target.check(&o.name).map(|()| o).map_err(not_checked),
        (Ok((Some(2), ..)), _) => Err(not_checked("that is not the passphrase of this disk, nor its recovery key. Nothing was changed")),
        (Err(e), _) => Err(not_checked(e)),
        _ => Err(not_checked(format!("{dev} could not be opened (cryptsetup says why above). Nothing was changed"))),
    }
}

/// Opens the partition under a name of its own.
fn open(target: &Target) -> Result<Opened, End> {
    open_named(target, &format!("{PRODUCT_ID}-repair-{}", std::process::id()))
}

/// The exit status of `fsck.ext4`, a sum of these.
const FSCK_CHANGED: i32 = 1 | 2;
const FSCK_LEFT: i32 = 4;
const FSCK_FAILED: i32 = 8;

pub struct Repair<'a> {
    /// The disk as the person named it.
    pub disk: &'a str,
    pub target: &'a Target,
    /// The mapping, and its node.
    pub name: &'a str,
    pub dev: String,
    pub yes: bool,
    pub say: &'a mut dyn Write,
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
        // Minutes can have gone by since the last time, at the question above all.
        self.target.check(self.name).map_err(not_checked)?;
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

    pub fn run(&mut self) -> Result<End, End> {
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
    let path = std::fs::canonicalize(disk).map_err(|e| not_checked(format!("{disk}: {e}")))?;
    let (_node, no) = open_node(&path).map_err(not_checked)?;
    let target = Target::find(Path::new("/sys"), &path, &no).map_err(not_checked)?;
    let held: Vec<String> = target.holders().into_iter().map(|(name, _)| name).collect();
    if !held.is_empty() {
        return Err(not_checked(format!(
            "/dev/{} is in use (as /dev/mapper/{}). Unmount it and close it first: cryptsetup close {}",
            target.part,
            held.join(", /dev/mapper/"),
            held[0]
        )));
    }
    let _ = writeln!(say, "Checking the root file system on /dev/{}.", target.part);
    let _ = say.flush();
    catch_signals();
    let opened = open(&target)?;
    let end = Repair { disk, target: &target, name: &opened.name, dev: format!("/dev/mapper/{}", opened.name), yes, say }.run();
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
            let _ = writeln!(err, "rang repair: {e}\nusage: rang repair [--yes] [--json] <disk> | --guide (rang repair --help)");
            return USAGE_ERROR;
        }
    };
    if asked.help {
        let _ = write!(out, "{USAGE}");
        return 0;
    }
    if asked.guide {
        show(&guide(GUIDE), std::io::stdout().is_terminal().then_some("less"), out);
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
        assert_eq!(words(&["--guide"]).unwrap(), Asked { guide: true, ..Asked::default() });
        for more in ["/dev/vda", "--yes", "--json"] {
            assert!(words(&["--guide", more]).is_err(), "{more}");
        }
    }

    #[test]
    fn the_guide_has_the_steps_and_nothing_for_the_tests() {
        let page = "# A\n\n<!-- recovery-step: x -->\n```sh\nmount a\n\n  b\n```\n\nText.\n";
        assert_eq!(guide(page), "# A\n\n    mount a\n\n      b\n\nText.\n");
        let long = format!("- {} [B c](#b-c):\n  end\n- two\n\n## B c\n", "word ".repeat(15).trim());
        assert_eq!(guide(&long), format!("- {}\n  \"B c\": end\n- two\n\n## B c\n", "word ".repeat(15).trim()));
        let shown = guide(GUIDE);
        assert!(!shown.contains("<!--") && !shown.contains("```") && !shown.contains("](#"));
        assert!(shown.lines().all(|l| l.starts_with("    ") || l.chars().count() <= WIDTH));
        // Every word is there, but for the links.
        assert_eq!(shown.matches("installed").count(), GUIDE.lines().filter(|l| !l.starts_with("<!--")).collect::<String>().matches("installed").count());
        // Not one command is lost, and the part that the check of the ESP names is there.
        let mut code = false;
        let commands: Vec<&str> = GUIDE.lines().filter(|l| if l.starts_with("```") { code = !code; false } else { code && !l.is_empty() }).collect();
        assert!(commands.len() > 30 && commands.iter().all(|c| shown.contains(&format!("\n    {c}\n"))));
        let named = include_str!("../../templates/esp-check").lines().find_map(|l| l.strip_prefix("WAY_OUT='rang repair --guide, \"")?.strip_suffix("\".'")).unwrap();
        assert!(shown.contains(&format!("\n## {named}\n")), "{named}");
    }

    #[test]
    fn the_guide_is_shown_with_a_pager_and_without_one() {
        let shown = |pager: Option<&str>| {
            let mut out = vec![];
            show("one\ntwo\n", pager, &mut out);
            String::from_utf8(out).unwrap()
        };
        assert_eq!(shown(None), "one\ntwo\n");
        assert_eq!(shown(Some("/nonexistent/less")), "one\ntwo\n");
        // It takes the text, here without reading it.
        assert_eq!(shown(Some("true")), "");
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
    /// The first disk is 8:0 with the partitions 8:1 and on, the second 8:16.
    struct Sys(PathBuf);
    impl Drop for Sys {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    impl Sys {
        fn new(test: &str, disks: &[(&str, &[(&str, &str)])]) -> Sys {
            let top = std::env::temp_dir().join(format!("rang-repair-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&top);
            std::fs::create_dir_all(top.join("dev/block")).unwrap();
            let t = Sys(top);
            for (i, (disk, parts)) in disks.iter().enumerate() {
                let d = format!("block/{disk}");
                std::fs::create_dir_all(t.0.join(&d).join("queue")).unwrap();
                t.put(&format!("{d}/size"), "4000000");
                t.put(&format!("{d}/diskseq"), &(i + 1).to_string());
                t.device(&d, &format!("8:{}", i * 16));
                for (j, (part, name)) in parts.iter().enumerate() {
                    let p = format!("{d}/{part}");
                    std::fs::create_dir_all(t.0.join(&p).join("holders")).unwrap();
                    t.put(&format!("{p}/partition"), "1");
                    t.put(&format!("{p}/uevent"), &format!("DEVTYPE=partition\nPARTNAME={name}"));
                    t.device(&p, &format!("8:{}", i * 16 + j + 1));
                }
            }
            t
        }
        fn put(&self, file: &str, text: &str) {
            std::fs::write(self.0.join(file), format!("{text}\n")).unwrap();
        }
        fn link(&self, to: &str, from: &str) {
            std::os::unix::fs::symlink(self.0.join(to), self.0.join(from)).unwrap();
        }
        fn device(&self, dir: &str, no: &str) {
            self.put(&format!("{dir}/dev"), no);
            self.link(dir, &format!("dev/block/{no}"));
        }
        /// The mapping `dm-<n>` with the name `name` on these partitions.
        fn mapping(&self, n: u32, name: &str, on: &[&str]) {
            let d = format!("block/dm-{n}");
            std::fs::create_dir_all(self.0.join(&d).join("dm")).unwrap();
            std::fs::create_dir_all(self.0.join(&d).join("slaves")).unwrap();
            self.put(&format!("{d}/dm/name"), name);
            self.device(&d, &format!("252:{n}"));
            for part in on {
                self.link(&format!("block/{part}"), &format!("{d}/slaves/{}", part.replace('/', "-")));
                self.link(&d, &format!("block/{part}/holders/dm-{n}"));
            }
        }
        fn find(&self, node: &str, no: &str) -> Result<Target, String> {
            Target::find(&self.0, Path::new(node), no)
        }
    }

    fn two_disks(test: &str) -> Sys {
        let root = format!("{PRODUCT_ID}-root");
        Sys::new(test, &[("vda", &[("vda1", "esp"), ("vda2", &root)]), ("vdb", &[("vdb1", &root)])])
    }

    #[test]
    fn a_number_is_written_as_sys_writes_it() {
        assert_eq!((number(0x0801), number(0xfd00)), ("8:1".into(), "253:0".into()));
        // 259:300, as makedev(3) packs it
        assert_eq!(number(0x103 << 8 | 300 & 0xff | (300 & !0xff) << 12), "259:300");
        let null = std::fs::metadata("/dev/null").unwrap().rdev();
        assert_eq!(number(null), "1:3");
        assert!(open_node(Path::new("/dev/null")).unwrap_err().ends_with("is not a disk"));
        assert!(open_node(Path::new("/dev/no-such-disk")).is_err());
    }

    #[test]
    fn the_root_is_found_by_its_name_and_never_guessed() {
        let root = format!("{PRODUCT_ID}-root");
        let esp = format!("{PRODUCT_ID}-esp");
        let near = format!("{PRODUCT_ID}-root2");
        let t = Sys::new(
            "find",
            &[
                ("vda", &[("vda1", &esp), ("vda2", &root)]),
                ("nvme0n1", &[("nvme0n1p1", &esp), ("nvme0n1p2", &root)]),
                ("sdb", &[("sdb1", "data"), ("sdb2", &near)]),
                ("sdc", &[("sdc1", &root), ("sdc2", &root)]),
                ("sdd", &[]),
            ],
        );
        let found = t.find("/dev/vda", "8:0").unwrap();
        assert_eq!((found.disk.as_str(), found.part.as_str(), found.part_no.as_str(), found.seq.as_str()), ("vda", "vda2", "8:2", "1"));
        assert_eq!(t.find("/dev/nvme0n1", "8:16").unwrap().part, "nvme0n1p2");
        assert!(t.find("/dev/sdb", "8:32").unwrap_err().contains("no partition named"));
        assert!(t.find("/dev/sdd", "8:64").unwrap_err().contains("no partition named"));
        assert!(t.find("/dev/sdc", "8:48").unwrap_err().contains("does not choose"));
        assert_eq!(t.find("/dev/vda2", "8:2").unwrap_err(), "/dev/vda2 is a partition; name the whole disk: /dev/vda");
        assert_eq!(t.find("/dev/sdz", "8:240").unwrap_err(), "/dev/sdz is not a disk of this machine any more");
        assert_eq!(candidates(&t.0), ["  /dev/nvme0n1  2.0 GB", "  /dev/sdc  2.0 GB", "  /dev/vda  2.0 GB"]);
    }

    #[test]
    fn a_node_with_the_name_of_one_disk_and_the_number_of_another_is_refused() {
        let t = two_disks("names");
        for (node, no, really) in [("/dev/vda", "8:16", "/dev/vdb"), ("/dev/vdb", "8:0", "/dev/vda"), ("/run/x", "8:0", "/dev/vda")] {
            assert_eq!(t.find(node, no).unwrap_err(), format!("{node} has the name of one disk and leads to another, {really}. If that is the one you mean, name it"));
        }
        // the name of a disk, the number of a partition
        assert_eq!(t.find("/dev/vda", "8:17").unwrap_err(), "/dev/vda is a partition; name the whole disk: /dev/vdb");
    }

    #[test]
    fn another_disk_in_the_place_of_the_first_is_noticed() {
        let t = two_disks("seq");
        let found = t.find("/dev/vda", "8:0").unwrap();
        assert_eq!(found.same_disk(), Ok(()));
        t.put("block/vda/diskseq", "9");
        assert!(found.same_disk().unwrap_err().contains("is not the disk it was at the start"));
        t.put("block/vda/diskseq", "1");
        t.put("block/vda/vda2/dev", "8:3");
        assert!(found.same_disk().is_err());
        std::fs::remove_dir_all(t.0.join("block/vda")).unwrap();
        assert!(found.same_disk().is_err());
        // a kernel that does not count them: then this cannot be known
        std::fs::remove_file(t.0.join("block/vdb/diskseq")).unwrap();
        assert!(t.find("/dev/vdb", "8:16").unwrap_err().contains("does not say which disk"));
    }

    #[test]
    fn a_mapping_counts_only_when_it_is_on_that_partition_alone() {
        let t = two_disks("slaves");
        let found = t.find("/dev/vda", "8:0").unwrap();
        assert!(found.holders().is_empty());
        t.mapping(0, "good", &["vda/vda2"]);
        t.mapping(1, "elsewhere", &["vdb/vdb1"]);
        t.mapping(2, "both", &["vda/vda2", "vdb/vdb1"]);
        t.mapping(3, "none", &[]);
        assert_eq!(found.holders().into_iter().map(|h| h.0).collect::<Vec<_>>(), ["good", "both"]);
        assert_eq!(found.mapping("good"), Ok("252:0".into()));
        for name in ["elsewhere", "both", "none", "not there"] {
            assert!(found.mapping(name).unwrap_err().contains("does not lead to /dev/vda2 alone"), "{name}");
        }
    }
}
