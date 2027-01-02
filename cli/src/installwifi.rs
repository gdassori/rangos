//! `installer-wifi` (T03.1, T11.21, D03.5): what `installer` does with the Wi-Fi networks of the
//! live medium. Another name of `rang` (`bin/rang.rs`), on the medium only.
//!
//! `installer-wifi carry <target>` copies the networks joined on the medium, with their
//! passphrases, to the installed system, so that a laptop without a cable has a network at its
//! first start. Of each network two files, as they are, mode 0600, root's: the profile of
//! NetworkManager and iwd's own file (`Carry::iwd`). It runs after the install commit, and below
//! /etc it writes only what the repository there ignores, asked of git for each file: a passphrase
//! never goes into the history of /etc (X22). What cannot be carried over does not stop the
//! install, which is complete by then: it is counted, and the network is joined again later.
//! The name of a file is the name of the network: nothing of this prints one, no error carries one
//! out, and no program is started with one among its arguments.
//! HUP, INT, TERM and QUIT do not end it half-way: it goes on to its end, which is near, so no
//! passphrase is left under a name that begins with a dot, and no network with one file of two. What
//! the signal then does to the install is up to the installer. SIGKILL and a power cut can leave
//! such a file: it is root's alone, and git ignores it.
//!
//! `installer-wifi join <network>` joins a network in the wizard, and asks for its password if
//! nmcli says that it needs one. nmcli gets it on its stdin: when it asks itself, its 90 s count the
//! typing, and what is typed after them goes to the next program (F174). The exit status says what
//! came of it (`JOINED`, `REFUSED`, `LEFT`, `NAME_NOT_TAKEN`, `TIME_OVER`, `NOT_FOUND`). Here
//! the name of the network is an argument, of this program and of nmcli, which takes it no other
//! way. The password never is.
use crate::diskwatch::{at, DIRECTORY_ITSELF};
use crate::privtty::Unseen;
use crate::{privd, privtty, repair, sub, vaultwifi};
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{fchown, DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

pub const NAME: &str = "installer-wifi";

const PROFILES: &str = "etc/NetworkManager/system-connections";
const IWD: &str = "var/lib/iwd";
/// How long nmcli, which answers for a service, may take.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);
/// git only looks at a few files of the disk.
const GIT_WITHIN: Duration = Duration::from_secs(60);

/// What `join` ends with: the network is joined; it is not, and nothing of the attempt is left; it
/// is not, and a profile of it may be there.
const JOINED: u8 = 0;
const REFUSED: u8 = 1;
const LEFT: u8 = 2;
/// Nothing was tried: no network of this name can be joined here (`can_name`).
const NAME_NOT_TAKEN: u8 = 3;
/// It is not joined, and no password is to blame: NetworkManager did not come to an end in the time
/// nmcli gives it; no such network is on the air.
const TIME_OVER: u8 = 4;
const NOT_FOUND: u8 = 5;

pub fn run(args: &[OsString], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match args {
        [verb, target] if verb == "carry" => match carry(Path::new(target)) {
            Ok(counts) => u8::from(out.write_all(counts.says().as_bytes()).is_err()),
            // Without the path that the error is of.
            Err(e) => {
                let _ = writeln!(err, "{NAME}: {}", e.kind());
                1
            }
        },
        [verb, network] if verb == "join" => match network.to_str().filter(|name| can_name(name)) {
            Some(network) => join_here(network, &mut nmcli, OsStr::new("nmcli")),
            None => {
                let _ = writeln!(err, "{NAME}: no network with such a name can be joined here");
                NAME_NOT_TAKEN
            }
        },
        _ => {
            let _ = writeln!(err, "usage: {NAME} carry <target> | join <network>");
            64
        }
    }
}

/// What an `nmcli` with some arguments said: its exit status and its stdout. `None`: there is none,
/// or no answer in time.
type Nmcli<'a> = &'a mut dyn FnMut(&[&str]) -> Option<(i32, Vec<u8>)>;

fn nmcli(args: &[&str]) -> Option<(i32, Vec<u8>)> {
    let (status, out) = sub::capture_exit(privd::tool("nmcli").args(args).stderr(Stdio::null()), None, 1 << 16, ANSWER_WITHIN)?;
    Some((status.code()?, out))
}

/// The answer of an `nmcli` that succeeded, without the end of its line.
fn answer(nmcli: Nmcli, args: &[&str]) -> Option<Vec<u8>> {
    let (_, mut out) = nmcli(args).filter(|(status, _)| *status == 0)?;
    if out.last() == Some(&b'\n') {
        out.pop();
    }
    Some(out)
}

fn ssid(nmcli: Nmcli, uuid: &str) -> Option<Vec<u8>> {
    answer(nmcli, &["-e", "no", "-g", "802-11-wireless.ssid", "connection", "show", "uuid", uuid])
}

// --- carry ------------------------------------------------------------------------------------

fn carry(target: &Path) -> io::Result<Counts> {
    let (medium, disk) = (File::open("/")?, File::open(target)?);
    Carry { medium, target: disk, owner: (0, 0), nmcli: &mut nmcli, ignored: &mut |path| names_it(git(target), path) }.uninterrupted()
}

/// The question which of the paths on its stdin, below the target's /etc, the history there leaves
/// out. Run inside the target, with no configuration but that of the repository, like `etc_git` of
/// the installer.
fn git(target: &Path) -> Command {
    let mut c = privd::tool("chroot");
    c.arg(target).args(["git", "-c", "maintenance.auto=false", "-c", "gc.auto=0", "-C", "/etc", "check-ignore", "--stdin", "-z"]);
    c.envs([("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null")]);
    c
}

/// True if `git` answers with exactly this path, and succeeds. It gets it on stdin, because it has
/// the name of a network.
fn names_it(mut git: Command, path: &OsStr) -> bool {
    let asked = [path.as_bytes(), b"\0"].concat();
    sub::capture_fed(git.stderr(Stdio::null()), Some(asked.clone()), asked.len(), GIT_WITHIN) == Some((true, asked))
}

/// The Wi-Fi networks of the medium: carried over, never joined there, joined and not carried over.
/// `unread`: profiles of any kind of network, since what cannot be read does not say of which.
#[derive(Debug, Default, PartialEq)]
struct Counts {
    carried: usize,
    unknown: usize,
    failed: usize,
    unread: usize,
}

impl Counts {
    /// A line for each kind of which there are any. Never which network it is.
    fn says(&self) -> String {
        let lines = [
            (self.carried, format!("Wi-Fi networks joined on this medium and carried over: {}\n", self.carried)),
            (self.unknown, format!("Wi-Fi networks not carried over, because this medium was never connected to them: {}\n", self.unknown)),
            (self.failed, format!("WARNING: Wi-Fi networks joined on this medium that could not be carried over: {}. Join them again on the installed system: nmtui, or nmcli --ask device wifi connect <network>\n", self.failed)),
            (self.unread, format!("WARNING: network profiles of this medium that could not be read, and were not carried over: {}\n", self.unread)),
        ];
        lines.into_iter().filter(|(n, _)| *n > 0).map(|(_, line)| line).collect()
    }
}

/// The text of a file with a passphrase, overwritten when it is no longer needed.
struct Secret(Vec<u8>);

impl Drop for Secret {
    fn drop(&mut self) {
        privtty::wipe(&mut self.0);
    }
}

impl Secret {
    /// The whole file, in one piece of memory that never moves: no copy is left behind.
    fn of(mut file: File) -> io::Result<Secret> {
        let mut text = Secret(vec![0; file.metadata()?.len() as usize + 1]);
        let mut n = 0;
        while n < text.0.len() {
            match file.read(&mut text.0[n..]) {
                Ok(0) => {
                    text.0.truncate(n);
                    return Ok(text);
                }
                Ok(more) => n += more,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Err(ErrorKind::InvalidData.into()) // it has grown meanwhile
    }
}

/// `O_NOFOLLOW | O_NONBLOCK` of open(2): a link is not opened, and a pipe is not waited for. The
/// first has another value on other machines.
#[cfg(target_arch = "x86_64")]
const FILE_ITSELF: i32 = 0o400000 | 0o4000;

/// The regular file `name` of `dir`, opened to be read.
fn open_file(dir: &File, name: &OsStr) -> io::Result<File> {
    let file = OpenOptions::new().read(true).custom_flags(FILE_ITSELF).open(at(dir, name))?;
    if file.metadata()?.is_file() { Ok(file) } else { Err(ErrorKind::InvalidInput.into()) }
}

/// The directory `path` below `root`, one name after the other, none of which may be a link.
/// `make`: those that are not there are made, the last one for its owner alone.
fn open_dir(root: &File, path: &str, make: bool) -> io::Result<File> {
    let mut dir = root.try_clone()?;
    let mut names = path.split('/').peekable();
    while let Some(name) = names.next() {
        let to = at(&dir, name.as_ref());
        let open = || OpenOptions::new().read(true).custom_flags(DIRECTORY_ITSELF).open(&to);
        dir = match open() {
            Err(e) if make && e.kind() == ErrorKind::NotFound => {
                let mode = if names.peek().is_some() { 0o755 } else { 0o700 };
                std::fs::DirBuilder::new().mode(mode).create(&to)?;
                open()?
            }
            opened => opened?,
        };
    }
    Ok(dir)
}

/// The value of `key` in the section `of` of a keyfile, the last one if there are more. A line that
/// is no text has none.
fn value<'a>(file: &'a [u8], of: &str, key: &str) -> Option<&'a str> {
    let mut here = false;
    file.split(|b| *b == b'\n').fold(None, |found, line| {
        let line = std::str::from_utf8(line).unwrap_or_default();
        if let Some(s) = vaultwifi::section(line) {
            here = s == of;
        }
        line.split_once('=').filter(|(k, _)| here && k.trim() == key).map(|(_, v)| v.trim_start()).or(found)
    })
}

/// The ending of iwd's file of a network, after its security: `psk` is WPA2 and WPA3 with a
/// passphrase, `8021x` a login, `open` none. `Ok(None)`: a network this machine offered itself (a
/// hotspot), of which iwd never has a file. An error: a security iwd does not have.
fn iwd_kind(profile: &[u8]) -> io::Result<Option<&'static str>> {
    if let Some("ap" | "adhoc" | "mesh") = value(profile, "wifi", "mode") {
        return Ok(None);
    }
    match value(profile, "wifi-security", "key-mgmt").unwrap_or_default() {
        "wpa-psk" | "sae" => Ok(Some("psk")),
        "wpa-eap" => Ok(Some("8021x")),
        "" | "owe" => Ok(Some("open")),
        _ => Err(ErrorKind::Unsupported.into()),
    }
}

/// The name of iwd's file: that of the network, or `=` and its bytes in hexadecimal if it has a
/// character that iwd does not take.
fn iwd_name(ssid: &[u8], kind: &str) -> OsString {
    let plain = ssid.iter().all(|b| b.is_ascii_alphanumeric() || b"_ -".contains(b));
    let mut name = if plain { ssid.to_vec() } else { [b"=", ssid.iter().map(|b| format!("{b:02x}")).collect::<String>().as_bytes()].concat() };
    name.extend([b".", kind.as_bytes()].concat());
    OsString::from_vec(name)
}

/// What is done to a new file, for the tests: each of it can fail there.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Make,
    Write,
    Owner,
    Mode,
    Link,
}

/// What a test does before a step; an error is that of the step.
#[cfg(test)]
type Hook = Box<dyn FnMut(Step, &str) -> io::Result<()>>;
#[cfg(test)]
thread_local!(static HOOK: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) });

fn step(step: Step, dir: &str) -> io::Result<()> {
    #[cfg(test)]
    return HOOK.with_borrow_mut(|hook| hook.as_mut().map_or(Ok(()), |hook| hook(step, dir)));
    #[cfg(not(test))]
    {
        let _ = (step, dir);
        Ok(())
    }
}

struct Carry<'a> {
    medium: File,
    target: File,
    /// Whose the new files are: root's.
    owner: (u32, u32),
    nmcli: Nmcli<'a>,
    /// Whether the repository of the target's /etc ignores this path below it.
    ignored: &'a mut dyn FnMut(&OsStr) -> bool,
}

impl Carry<'_> {
    /// `all`, which no signal ends half-way.
    fn uninterrupted(mut self) -> io::Result<Counts> {
        repair::catch_signals_not_ignored();
        self.all()
    }

    fn all(&mut self) -> io::Result<Counts> {
        let mut counts = Counts::default();
        let dir = match open_dir(&self.medium, PROFILES, false) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(counts), // no NetworkManager
            dir => dir?,
        };
        let mut names = std::fs::read_dir(at(&dir, OsStr::new("")))?.map(|f| f.map(|f| f.file_name())).collect::<io::Result<Vec<_>>>()?;
        // NetworkManager reads no file whose name starts with a dot either.
        names.retain(|name| !name.as_bytes().starts_with(b"."));
        names.sort();
        for name in names {
            let Ok(profile) = open_file(&dir, &name).and_then(Secret::of) else {
                // What is neither a file nor a link is no profile.
                let is = at(&dir, &name).symlink_metadata();
                counts.unread += usize::from(is.is_ok_and(|is| is.is_file() || is.is_symlink()));
                continue;
            };
            if !matches!(value(&profile.0, "connection", "type"), Some("wifi" | "802-11-wireless")) {
                continue;
            }
            let uuid = value(&profile.0, "connection", "uuid").unwrap_or_default();
            *if !self.joined(uuid) {
                &mut counts.unknown
            } else if self.network(&name, &profile, uuid).is_ok() {
                &mut counts.carried
            } else {
                &mut counts.failed
            } += 1;
        }
        Ok(counts)
    }

    /// True if NetworkManager has a time at which it was connected with this profile, on this
    /// medium. Anything else is no: a mistyped passphrase leaves a profile too, with the time 0 or
    /// none. NetworkManager itself is asked first (it knows a join of this moment). If it does not
    /// say, the file it keeps the times in does: not enough to carry the network, whose name only
    /// NetworkManager has (`iwd`), but one that was joined is then said to be lost, and not to have
    /// never been joined.
    fn joined(&mut self, uuid: &str) -> bool {
        if !uuid.starts_with(|c: char| c.is_ascii_alphanumeric()) || !uuid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return false;
        }
        let asked = answer(self.nmcli, &["-g", "connection.timestamp", "connection", "show", "uuid", uuid]);
        let time = asked.or_else(|| {
            let dir = open_dir(&self.medium, "var/lib/NetworkManager", false).ok()?;
            let times = Secret::of(open_file(&dir, OsStr::new("timestamps")).ok()?).ok()?;
            value(&times.0, "timestamps", uuid).map(|t| t.as_bytes().to_vec())
        });
        time.is_some_and(|t| t.iter().all(u8::is_ascii_digit) && t.iter().any(|b| *b != b'0'))
    }

    /// Both files, or none: a profile alone would never be joined. All that can be known before is
    /// looked up before the first one is written. Of two files only one that was written here is
    /// taken away again.
    fn network(&mut self, name: &OsStr, profile: &Secret, uuid: &str) -> io::Result<()> {
        let iwd = self.iwd(&profile.0, uuid)?;
        let new = if self.carried(PROFILES, name, profile) {
            self.left_out(PROFILES, name)?;
            None
        } else {
            Some(self.put(PROFILES, name, profile)?)
        };
        let Some((file, text)) = iwd else { return Ok(()) };
        self.put(IWD, &file, &text).map(drop).inspect_err(|_| drop(new.map(|dir| std::fs::remove_file(at(&dir, name)))))
    }

    /// True if this file is on the disk already, as `put` leaves it: by another profile of the same
    /// network, or when `carry` ran before.
    fn carried(&self, path: &str, name: &OsStr, text: &Secret) -> bool {
        let there = || {
            let file = open_file(&open_dir(&self.target, path, false)?, name)?;
            self.roots_alone(&file)?;
            Secret::of(file)
        };
        there().is_ok_and(|there| there.0 == text.0)
    }

    /// What iwd itself keeps of the network of this profile, the name and the text of its file, if
    /// there is one to be written. iwd is the one that joins a network by itself, and only one it has
    /// a file for; NetworkManager writes that file when a profile is made, never for one it finds at
    /// its start. An open network has a file too, and needs it as much. So a network that was joined
    /// and has no file, or whose name or security is not known here, is a failure.
    fn iwd(&mut self, profile: &[u8], uuid: &str) -> io::Result<Option<(OsString, Secret)>> {
        let Some(kind) = iwd_kind(profile)? else { return Ok(None) };
        let ssid = ssid(self.nmcli, uuid).filter(|s| !s.is_empty()).ok_or(ErrorKind::NotFound)?;
        let name = iwd_name(&ssid, kind);
        let text = Secret::of(open_file(&open_dir(&self.medium, IWD, false)?, &name)?)?;
        if self.carried(IWD, &name, &text) {
            return Ok(None);
        }
        self.free(IWD, &name)?;
        Ok(Some((name, text)))
    }

    /// An error if there is anything of this name on the disk, or a link on the way.
    fn free(&self, path: &str, name: &OsStr) -> io::Result<()> {
        match open_dir(&self.target, path, false).and_then(|dir| at(&dir, name).symlink_metadata()) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            there => Err(there.map_or_else(|e| e, |_| ErrorKind::AlreadyExists.into())),
        }
    }

    /// Writes one file of the medium at the same place on the disk, and returns its directory. What
    /// is there already, or a link on the way, is not touched: the text goes into a new file, which
    /// gets its name by a link(2), that replaces nothing, when it is whole and root's alone. Until
    /// then its name begins with a dot, so neither NetworkManager nor iwd would read it.
    fn put(&mut self, path: &str, name: &OsStr, text: &Secret) -> io::Result<File> {
        self.free(path, name)?;
        self.left_out(path, name)?;
        let dir = open_dir(&self.target, path, true)?;
        let random = std::fs::read_to_string("/proc/sys/kernel/random/uuid")?;
        let new = OsString::from(format!(".wifi-{}", random.trim()));
        step(Step::Make, path)?;
        let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(at(&dir, &new))?;
        // Empty until git has answered for this name too.
        let done = self.left_out(path, &new).and_then(|()| self.fill(file, path, text)).and_then(|()| {
            step(Step::Link, path)?;
            std::fs::hard_link(at(&dir, &new), at(&dir, name))
        });
        let _ = std::fs::remove_file(at(&dir, &new));
        done.map(|()| dir)
    }

    /// An error if the history of /etc would keep a file of this name.
    fn left_out(&mut self, path: &str, name: &OsStr) -> io::Result<()> {
        let Some(below) = path.strip_prefix("etc/") else { return Ok(()) };
        if (self.ignored)(Path::new(below).join(name).as_os_str()) { Ok(()) } else { Err(ErrorKind::PermissionDenied.into()) }
    }

    fn fill(&self, mut file: File, path: &str, text: &Secret) -> io::Result<()> {
        step(Step::Write, path).inspect_err(|_| drop(file.write_all(&text.0[..text.0.len() / 2])))?;
        file.write_all(&text.0)?;
        step(Step::Owner, path)?;
        fchown(&file, Some(self.owner.0), Some(self.owner.1))?;
        step(Step::Mode, path)?;
        file.set_permissions(Permissions::from_mode(0o600))?;
        self.roots_alone(&file)
    }

    /// An error if anybody but root could read this file, or change it.
    fn roots_alone(&self, file: &File) -> io::Result<()> {
        let is = file.metadata()?;
        if (is.mode() & 0o7777, is.uid(), is.gid()) == (0o600, self.owner.0, self.owner.1) { Ok(()) } else { Err(ErrorKind::PermissionDenied.into()) }
    }
}

// --- join -------------------------------------------------------------------------------------

/// False for a name that nmcli would take for an option of its own: `--ask` or `--show-secrets`, also
/// shortened and with one dash, which it looks for among all its arguments.
fn can_name(network: &str) -> bool {
    let option = network.strip_prefix("--").or(network.strip_prefix('-')).unwrap_or_default();
    option.is_empty() || !["ask", "show-secrets"].iter().any(|o| o.starts_with(option))
}

/// `join` on this terminal, with `program` as the nmcli that joins. A signal ends that one, or the
/// question, and then its profile is deleted here. From the start to the end nothing typed is shown,
/// and nothing of it is left for the next program. Without a terminal nmcli asks itself, as it can.
fn join_here(network: &str, nmcli: Nmcli, program: &OsStr) -> u8 {
    repair::catch_signals_not_ignored();
    let tag = std::fs::read_to_string("/proc/sys/kernel/random/uuid").ok();
    let terminal = io::stdin().as_fd().try_clone_to_owned().ok().and_then(|tty| Unseen::new(tty.into()));
    join(network, tag.as_deref().map(str::trim), nmcli, &mut |args| match &terminal {
        Some(terminal) => connect(program, args, terminal),
        None => repair::wait_for(Command::new(program).arg("--ask").args(args), None).ok()?.0,
    })
}

/// The exit status of the nmcli that had the last word. The first one gets no password: it joins an
/// open or a saved network, or says at once that it needs one. There is no limit on the typing.
fn connect(program: &OsStr, args: &[&str], terminal: &Unseen) -> Option<i32> {
    eprintln!("Joining the network. This can take a minute or two.");
    let (mut status, mut said) = heard(program, args, b"").ok()?;
    if said.contains("cannot ask without '--ask'") {
        // Ctrl-U first: nmcli puts a saved password, which was refused, before what it reads.
        let mut password = terminal.line("Password (not shown while you type; Enter alone leaves it): ", repair::stopped)?;
        let mut input = Vec::with_capacity(password.len() + 2);
        input.push(0x15);
        input.append(&mut password);
        input.push(b'\n');
        privtty::wipe(&mut password);
        let args = [&["--ask"], args].concat();
        // After a refused one NetworkManager tries the saved password once more before it asks.
        for _ in 0..2 {
            (status, said) = heard(program, &args, &input).ok()?;
            if status != Some(4) || said.contains("Password") {
                break;
            }
        }
        privtty::wipe(&mut input);
    }
    for line in said.lines().filter(|l| l.starts_with("Error: ")) {
        eprintln!("{line}");
    }
    status
}

/// Runs `program` with `input` as its stdin: its exit status, and all that it said. Both are small
/// enough for a pipe to hold them.
fn heard(program: &OsStr, args: &[&str], input: &[u8]) -> io::Result<(Option<i32>, String)> {
    let (stdin, mut to) = io::pipe()?;
    to.write_all(input)?;
    drop(to);
    let (mut from, says) = io::pipe()?;
    let mut c = Command::new(program);
    // In English: what it says is read here.
    c.args(args).env("LC_ALL", "C.UTF-8").stdin(stdin).stdout(says.try_clone()?).stderr(says);
    let (status, ..) = repair::wait_for(&mut c, None).map_err(io::Error::other)?;
    drop(c);
    let mut said = Vec::new();
    from.read_to_end(&mut said)?;
    Ok((status, String::from_utf8_lossy(&said).into_owned()))
}

/// Joins `network`. The profile of a refused attempt keeps what was typed, and at the next one nmcli
/// would write the new password after the old one: it is deleted. So that it can only be our own, it
/// gets a name nothing else has, the network's and `tag`, until it has joined. With a name, nmcli
/// does not use a profile of this network that is there already: then it gets none.
fn join(network: &str, tag: Option<&str>, nmcli: Nmcli, connect: &mut dyn FnMut(&[&str]) -> Option<i32>) -> u8 {
    let name = tag.filter(|_| is_new(network, nmcli)).map(|tag| format!("{network} {tag}"));
    let mut args = vec!["device", "wifi", "connect", network];
    args.extend(name.iter().flat_map(|name| ["name", name.as_str()]));
    let status = connect(&args);
    if status == Some(0) {
        if let Some(name) = &name {
            // One that cannot be renamed is joined all the same.
            nmcli(&["connection", "modify", "id", name, "connection.id", network]);
        }
        return JOINED;
    }
    // 10: there is no such profile.
    let gone = name.is_some_and(|name| matches!(nmcli(&["connection", "delete", "id", &name]), Some((0 | 10, _))));
    match status {
        Some(3) => TIME_OVER,
        Some(10) => NOT_FOUND,
        _ if gone => REFUSED,
        _ => LEFT,
    }
}

/// True if NetworkManager certainly has no Wi-Fi profile of this network.
fn is_new(network: &str, nmcli: Nmcli) -> bool {
    let Some(all) = answer(nmcli, &["-g", "uuid,type", "connection", "show"]) else { return false };
    let all = String::from_utf8_lossy(&all);
    let mut wifi = all.lines().filter_map(|l| l.strip_suffix(":802-11-wireless"));
    wifi.all(|uuid| ssid(nmcli, uuid).is_some_and(|s| s != network.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    const NEVER: &str = "Wi-Fi networks not carried over, because this medium was never connected to them: 1\n";
    const TIMES: &str = "var/lib/NetworkManager/timestamps";
    const HOME: &str = "Home Net.nmconnection";
    const PHRASE: &str = "made-up-phrase";

    fn carried(n: usize) -> String {
        format!("Wi-Fi networks joined on this medium and carried over: {n}\n")
    }
    fn failed(n: usize) -> String {
        format!("WARNING: Wi-Fi networks joined on this medium that could not be carried over: {n}. Join them again on the installed system: nmtui, or nmcli --ask device wifi connect <network>\n")
    }
    /// A profile as nmcli writes it, of the section `security` with this key-mgmt.
    fn profile(uuid: &str, kind: &str, security: &str, key: &str) -> String {
        let uuid = if uuid.is_empty() { String::new() } else { format!("uuid={uuid}\n") };
        format!("[connection]\nid=Home Net\n{uuid}type={kind}\n\n[wifi]\nssid=Home Net\n\n[{security}]\nkey-mgmt={key}\npsk={PHRASE}\n")
    }
    fn wifi(uuid: &str) -> String {
        profile(uuid, "wifi", "wifi-security", "wpa-psk")
    }

    /// From here this step fails for a file of this directory.
    fn fails(step: Step, dir: &'static str) {
        HOOK.set(Some(Box::new(move |s, d| if (s, d) == (step, dir) { Err(ErrorKind::ReadOnlyFilesystem.into()) } else { Ok(()) })));
    }

    /// A medium and a disk in a directory. The medium has joined the network `Home Net` (u3).
    struct World {
        dir: PathBuf,
        /// What NetworkManager answers for the time and for the name of u3; `None`: it fails.
        time: Option<&'static str>,
        name: Option<&'static [u8]>,
        /// The profiles that the repository of /etc ignores, and whether it ignores the new file.
        ignores: Vec<&'static str>,
        ignores_new: bool,
        owner: (u32, u32),
    }

    impl Drop for World {
        fn drop(&mut self) {
            HOOK.set(None);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl World {
        fn new(name: &str) -> World {
            let dir = std::env::temp_dir().join(format!("installwifi-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let me = std::fs::metadata(&dir).unwrap();
            // In the build these tests are root's, and then the files have to be.
            let w = World { dir, time: None, name: Some(b"Home Net"), ignores: vec![HOME, "twice", "old", "-open 1"], ignores_new: true, owner: (me.uid(), me.gid()) };
            w.write(&format!("medium/{PROFILES}/{HOME}"), &wifi("u3"));
            w.write(&format!("medium/{TIMES}"), "[timestamps]\nu3=1798000001\n");
            for name in ["Home Net.psk", "Home Net.open", "Home Net.8021x", "Old Name.psk", "Other.psk", "-open 1.open"] {
                w.write(&format!("medium/{IWD}/{name}"), &format!("of iwd: {name}"));
            }
            w.empty();
            w
        }
        fn at(&self, path: &str) -> PathBuf {
            self.dir.join(path)
        }
        fn write(&self, path: &str, text: &str) {
            let path = self.at(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        fn profile(&self, text: &str) {
            self.write(&format!("medium/{PROFILES}/{HOME}"), text);
        }
        /// An empty disk, and something beside it that a link can lead to.
        fn empty(&self) {
            for d in ["target", "other"] {
                let _ = std::fs::remove_dir_all(self.at(d));
                std::fs::create_dir_all(self.at(d)).unwrap();
            }
            self.write("other/file", "other\n");
        }
        /// What is said, and the files that are on the disk afterwards.
        fn carry(&self) -> (String, Vec<String>) {
            let mut nmcli = |args: &[&str]| {
                let words = args.join(" ");
                assert!(!words.contains("Home") && !words.contains(PHRASE), "{words}");
                let said = match words.as_str() {
                    "-g connection.timestamp connection show uuid u3" => self.time.map(|t| t.as_bytes().to_vec()),
                    "-e no -g 802-11-wireless.ssid connection show uuid u3" => self.name.map(<[u8]>::to_vec),
                    "-e no -g 802-11-wireless.ssid connection show uuid u4" => Some(b"Old Name".to_vec()),
                    "-e no -g 802-11-wireless.ssid connection show uuid u5" => Some(b"-open 1".to_vec()),
                    _ => None,
                };
                Some(said.map_or((10, b"Error: Home Net\n".to_vec()), |s| (0, [s.as_slice(), b"\n"].concat())))
            };
            let mut ignored = |path: &OsStr| {
                let name = path.to_str().unwrap().strip_prefix("NetworkManager/system-connections/").expect("a path below /etc");
                if !name.starts_with(".wifi-") {
                    return self.ignores.contains(&name);
                }
                // It is there, for its owner alone and empty, and no file has its name yet.
                let dir = self.at("target").join(PROFILES);
                let is = dir.join(name).metadata().unwrap();
                assert_eq!((is.mode() & 0o7777, is.len()), (0o600, 0));
                assert_eq!(dir.read_dir().unwrap().filter(|f| !self.ignores.contains(&f.as_ref().unwrap().file_name().to_str().unwrap())).count(), 1);
                self.ignores_new
            };
            let open = |d: &str| File::open(self.at(d)).unwrap();
            let counts = Carry { medium: open("medium"), target: open("target"), owner: self.owner, nmcli: &mut nmcli, ignored: &mut ignored }.all().unwrap();
            let files = self.tree("target").into_iter().filter(|(_, mode, _)| mode & 0o170000 != 0o040000).map(|(path, ..)| path).collect();
            (counts.says(), files)
        }
        /// Everything below `of`: its path, kind and mode, and its text or where it leads.
        fn tree(&self, of: &str) -> Vec<(String, u32, Vec<u8>)> {
            let (mut all, mut left) = (Vec::new(), vec![self.at(of)]);
            while let Some(path) = left.pop() {
                let is = path.symlink_metadata().unwrap();
                let text = if is.is_symlink() {
                    std::fs::read_link(&path).unwrap().into_os_string().into_vec()
                } else if is.is_dir() {
                    left.extend(path.read_dir().unwrap().map(|f| f.unwrap().path()));
                    Vec::new()
                } else {
                    std::fs::read(&path).unwrap()
                };
                all.push((path.strip_prefix(self.at(of)).unwrap().to_str().unwrap().to_string(), is.mode(), text));
            }
            all.sort();
            all
        }
        /// The network is not carried: it was not joined for certain.
        fn not(&self, what: &str) {
            self.empty();
            assert_eq!(self.carry(), (NEVER.into(), vec![]), "{what}");
        }
        /// The network is carried, with this file of iwd, byte for byte, both for root alone.
        fn whole(&self, what: &str, iwd: &str) {
            self.empty();
            let files = [format!("{PROFILES}/{HOME}"), format!("{IWD}/{iwd}")];
            assert_eq!(self.carry(), (carried(1), files.to_vec()), "{what}");
            for f in files {
                let (from, to) = (self.at("medium").join(&f), self.at("target").join(&f));
                assert_eq!(std::fs::read(from).unwrap(), std::fs::read(&to).unwrap(), "{what}");
                let is = to.metadata().unwrap();
                assert_eq!((is.mode() & 0o7777, is.uid(), is.gid(), is.nlink()), (0o600, self.owner.0, self.owner.1, 1), "{what}");
            }
        }
        /// The network was joined and is not carried: one general line, and nothing is left.
        fn fails(&self, what: &str) {
            self.empty();
            assert_eq!(self.carry(), (failed(1), vec![]), "{what}");
        }
        /// What `there` has put on an empty disk stays as it is, and so does what is beside it.
        fn stays(&self, what: &str, there: impl Fn(&World)) {
            self.empty();
            there(self);
            let before = (self.tree("target"), self.tree("other"));
            // Known before anything is written: no step is made.
            let why = what.to_string();
            HOOK.set(Some(Box::new(move |step, dir| panic!("{why}: {step:?} in {dir}"))));
            assert_eq!(self.carry().0, failed(1), "{what}");
            HOOK.set(None);
            assert_eq!((self.tree("target"), self.tree("other")), before, "{what}");
        }
        fn link(&self, to: &str, path: &str) {
            let path = self.at("target").join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            symlink(self.at(to), path).unwrap();
        }
    }

    #[test]
    fn a_medium_without_a_wifi_network_says_nothing() {
        let w = World::new("none");
        w.profile(&profile("u3", "ethernet", "wifi-security", "wpa-psk"));
        assert_eq!(w.carry(), (String::new(), vec![]), "over cable");
        std::fs::remove_dir_all(w.at("medium/etc")).unwrap();
        assert_eq!(w.carry(), (String::new(), vec![]), "without NetworkManager");
    }

    #[test]
    fn only_a_network_that_was_joined_for_certain_is_carried() {
        let mut w = World::new("joined");
        for t in ["0", "000", "-5", "", " ", "abc", "12x", "1798000001.5", "1798000001 "] {
            w.write(&format!("medium/{TIMES}"), &format!("[timestamps]\nu1=1798000000\nu3={t}\n"));
            w.not(&format!("its time is '{t}'"));
        }
        w.write(&format!("medium/{TIMES}"), "[timestamps]\nu1=1798000000\n");
        w.not("it has no time");
        w.write(&format!("medium/{TIMES}"), "[timestamps]\nu33=1798000001\nxu3=1798000001\n[other]\nu3=1798000001\n");
        w.not("a time of other profiles, and in another section");
        std::fs::remove_file(w.at("medium").join(TIMES)).unwrap();
        w.not("there is no file of times");
        std::fs::create_dir(w.at("medium").join(TIMES)).unwrap();
        w.not("the file of times cannot be read");
        std::fs::remove_dir(w.at("medium").join(TIMES)).unwrap();
        w.write("other.times", "[timestamps]\nu3=1798000001\n");
        symlink(w.at("other.times"), w.at("medium").join(TIMES)).unwrap();
        w.not("the file of times is a link");
        std::fs::remove_file(w.at("medium").join(TIMES)).unwrap();

        // NetworkManager is asked first, and its answer counts.
        w.time = Some("1798000001");
        w.whole("a join of this moment, whose time only NetworkManager has", "Home Net.psk");
        w.write(&format!("medium/{TIMES}"), "[timestamps]\nu3=1798000001\n");
        for t in ["0", ""] {
            w.time = Some(t);
            w.not("NetworkManager says that it was not");
        }
        w.time = None;
        w.whole("NetworkManager says the name and not the time, the file has that", "Home Net.psk");

        w.name = None;
        w.fails("NetworkManager answers nothing: the file says that it was joined, and nothing its name");

        // What is no uuid does not even reach nmcli, which here would say yes to anything.
        for uuid in ["", " ", "u3 u4", "../u3", "u3;id", "-u3", "--help", "caf\u{e9}"] {
            w.profile(&wifi(uuid));
            let open = |d: &str| File::open(w.at(d)).unwrap();
            let mut nmcli = |args: &[&str]| panic!("{args:?}");
            let counts = Carry { medium: open("medium"), target: open("target"), owner: w.owner, nmcli: &mut nmcli, ignored: &mut |_| true }.all();
            assert_eq!(counts.unwrap(), Counts { unknown: 1, ..Counts::default() }, "{uuid}");
        }
    }

    #[test]
    fn iwds_file_is_that_of_the_networks_own_security_and_name() {
        let mut w = World::new("iwd");
        for (section, key, ending) in [
            ("wifi-security", "wpa-psk", "psk"),
            ("wifi-security", "sae", "psk"),
            ("wifi-security", "wpa-eap", "8021x"),
            ("wifi-security", "owe", "open"),
            ("proxy", "wpa-psk", "open"),
            ("802-11-wireless-security", "wpa-psk", "psk"),
        ] {
            w.profile(&profile("u3", "wifi", section, key));
            w.whole(&format!("{section} {key}"), &format!("Home Net.{ending}"));
        }
        for key in ["none", "ieee8021x", "wpa-none"] {
            w.profile(&profile("u3", "wifi", "wifi-security", key));
            w.fails("a security iwd does not have");
        }
        w.profile(&wifi("u3"));
        w.write(&format!("medium/{IWD}/=636166c3a92f31.psk"), "hexadecimal");
        w.name = Some("caf\u{e9}/1".as_bytes());
        w.whole("a name with other characters", "=636166c3a92f31.psk");
        for name in [None, Some(b"".as_slice())] {
            w.name = name;
            w.fails("NetworkManager does not say the name of the network");
        }
        for (ssid, name) in [(b"a_B-9 z".as_slice(), "a_B-9 z.psk"), (b"lab.1", "=6c61622e31.psk"), (b"..", "=2e2e.psk"), (b"=61", "=3d3631.psk"), (b"\xff\n", "=ff0a.psk")] {
            assert_eq!(iwd_name(ssid, "psk"), name);
        }
    }

    #[test]
    fn a_network_goes_over_with_iwds_file_or_not_at_all() {
        let w = World::new("half");
        let iwd = w.at("medium").join(IWD).join("Home Net.psk");
        std::fs::rename(&iwd, w.at("kept")).unwrap();
        w.fails("iwd has no file for it");
        symlink(w.at("kept"), &iwd).unwrap();
        w.fails("iwd's file is a link");
        // Two profiles, and the same of each.
        w.write(&format!("medium/{PROFILES}/twice"), &wifi("u3"));
        w.empty();
        assert_eq!(w.carry(), (failed(2), vec![]));
        std::fs::remove_file(w.at("medium").join(PROFILES).join("twice")).unwrap();

        for mode in ["ap", "adhoc", "mesh"] {
            w.profile(&wifi("u3").replace("ssid=", &format!("mode={mode}\nssid=")));
            w.empty();
            assert_eq!(w.carry(), (carried(1), vec![format!("{PROFILES}/{HOME}")]), "a network this machine offered itself ({mode}) has none");
        }
    }

    #[test]
    fn two_profiles_of_one_network_share_iwds_file() {
        let w = World::new("twice");
        w.write(&format!("medium/{PROFILES}/twice"), &wifi("u3"));
        let files = vec![format!("{PROFILES}/{HOME}"), format!("{PROFILES}/twice"), format!("{IWD}/Home Net.psk")];
        assert_eq!(w.carry(), (carried(2), files));
        // The directories it made are root's alone.
        for d in [IWD, PROFILES] {
            assert_eq!(w.at("target").join(d).metadata().unwrap().mode() & 0o7777, 0o700, "{d}");
        }
        // Compared as a file, never through a link, even to the same text.
        w.empty();
        w.link(&format!("medium/{IWD}/Home Net.psk"), &format!("{IWD}/Home Net.psk"));
        assert_eq!(w.carry(), (failed(2), vec![format!("{IWD}/Home Net.psk")]));
    }

    fn unread(n: usize) -> String {
        format!("WARNING: network profiles of this medium that could not be read, and were not carried over: {n}\n")
    }

    /// An open network, as nmcli writes it: without a section for its security.
    const OPEN: &str = "[connection]\nid=-open 1\nuuid=u5\ntype=wifi\n\n[wifi]\nssid=-open 1\n";

    #[test]
    fn of_several_profiles_each_is_counted_for_itself() {
        let w = World::new("several");
        w.write(&format!("medium/{TIMES}"), "[timestamps]\nu1=1\nu3=1798000001\nu4=1798000002\nu5=1798000003\nu6=1798000004\n");
        w.write(&format!("medium/{PROFILES}/-open 1"), OPEN);
        w.write(&format!("medium/{PROFILES}/old"), &profile("u4", "wifi", "wifi-security", "sae"));
        w.write(&format!("medium/{PROFILES}/never"), &wifi("u7"));
        w.write(&format!("medium/{PROFILES}/lost"), &wifi("u6"));
        w.write(&format!("medium/{PROFILES}/cable"), &profile("u1", "ethernet", "proxy", ""));
        symlink(HOME, w.at("medium").join(PROFILES).join("link")).unwrap();
        let files = ["-open 1", HOME, "old"].map(|f| format!("{PROFILES}/{f}")).into_iter().chain(["-open 1.open", "Home Net.psk", "Old Name.psk"].map(|f| format!("{IWD}/{f}")));
        assert_eq!(w.carry(), (carried(3) + NEVER + &failed(1) + &unread(1), files.collect()));
    }

    #[test]
    fn a_profile_that_cannot_be_read_is_counted() {
        let w = World::new("unread");
        let to = |name: &str| w.at("medium").join(PROFILES).join(name);
        // A directory and a pipe are no profiles.
        std::fs::create_dir(to("directory")).unwrap();
        assert!(Command::new("mkfifo").arg(to("pipe")).status().unwrap().success());
        w.whole("nothing to be read", "Home Net.psk");
        symlink("nowhere", to("link")).unwrap();
        let mut n = 1;
        std::fs::set_permissions(to(HOME), Permissions::from_mode(0)).unwrap();
        // Root reads it all the same.
        let all = if File::open(to(HOME)).is_ok() { carried(1) } else { n += 1; String::new() };
        w.empty();
        assert_eq!(w.carry().0, all + &unread(n));
    }

    #[test]
    fn what_a_first_run_carried_counts_as_carried_in_a_second_one() {
        let mut w = World::new("again");
        w.write(&format!("medium/{PROFILES}/twice"), &wifi("u3"));
        let first = w.carry();
        let before = w.tree("target");
        assert_eq!(first.0, carried(2));
        HOOK.set(Some(Box::new(|step, dir| panic!("{step:?} in {dir}"))));
        assert_eq!((w.carry(), w.tree("target")), (first, before.clone()), "nothing is written again");
        w.ignores = vec!["twice"];
        assert_eq!((w.carry().0, w.tree("target")), (carried(1) + &failed(1), before.clone()), "the history would keep it");
        w.ignores = vec![HOME, "twice"];

        // A run that was killed between the two files.
        let iwd = w.at("target").join(IWD).join("Home Net.psk");
        std::fs::remove_file(&iwd).unwrap();
        fails(Step::Link, IWD);
        assert_eq!(w.carry().0, failed(2));
        HOOK.set(None);
        assert!(w.at("target").join(PROFILES).join(HOME).exists(), "what was there is not taken away");
        assert_eq!((w.carry().0, w.tree("target")), (carried(2), before));
    }

    #[test]
    fn a_file_that_is_equal_and_not_roots_alone_is_not_taken_for_carried() {
        for file in [format!("{PROFILES}/{HOME}"), format!("{IWD}/Home Net.psk")] {
            let mut w = World::new("rights");
            assert_eq!(w.carry().0, carried(1));
            for mode in [0o644, 0o640, 0o400, 0o4600] {
                std::fs::set_permissions(w.at("target").join(&file), Permissions::from_mode(mode)).unwrap();
                let before = w.tree("target");
                assert_eq!((w.carry().0, w.tree("target")), (failed(1), before), "{file} {mode:o}");
            }
            std::fs::set_permissions(w.at("target").join(&file), Permissions::from_mode(0o600)).unwrap();
            assert_eq!(w.carry().0, carried(1));
            let (uid, gid) = w.owner;
            for other in [(uid + 1, gid), (uid, gid + 1)] {
                w.owner = other;
                assert_eq!(w.carry().0, failed(1), "{file} of another owner");
            }
        }
    }

    #[test]
    fn only_what_the_repository_of_etc_ignores_is_written() {
        let mut w = World::new("ignored");
        w.write(&format!("medium/{PROFILES}/old"), &profile("u4", "802-11-wireless", "wifi-security", "wpa-psk"));
        w.write(&format!("medium/{TIMES}"), "[timestamps]\nu1=1\nu3=1798000001\nu4=1798000002\n");
        // Neither of these is a network of its own.
        w.write(&format!("medium/{PROFILES}/cable"), &profile("u1", "ethernet", "proxy", ""));
        w.write(&format!("medium/{PROFILES}/.hidden"), &wifi("u3"));
        let of = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let (home, old) = (format!("{PROFILES}/{HOME}"), format!("{PROFILES}/old"));
        assert_eq!(w.carry(), (carried(2), of(&[&home, &old, "var/lib/iwd/Home Net.psk", "var/lib/iwd/Old Name.psk"])));
        w.ignores = vec!["old"];
        w.empty();
        assert_eq!(w.carry(), (carried(1) + &failed(1), of(&[&old, "var/lib/iwd/Old Name.psk"])));
        w.ignores = vec![];
        w.empty();
        assert_eq!(w.carry(), (failed(2), vec![]));
        assert_eq!(w.tree("target").len(), 1, "no directory is made either");
        w.ignores = vec![HOME, "old"];
        w.ignores_new = false;
        w.empty();
        assert_eq!(w.carry(), (failed(2), vec![]), "not the file the copy is made in");
    }

    #[test]
    fn a_step_that_fails_leaves_nothing_on_the_disk() {
        let w = World::new("steps");
        for dir in [PROFILES, IWD] {
            for step in [Step::Make, Step::Write, Step::Owner, Step::Mode, Step::Link] {
                fails(step, dir);
                w.fails(&format!("{step:?} in {dir}"));
            }
        }
        HOOK.set(None);
        w.stays("the directory of the profiles cannot be made", |w| w.write("target/etc/NetworkManager", ""));
        w.stays("the directory of iwd cannot be made", |w| {
            std::fs::create_dir_all(w.at("target").join(PROFILES)).unwrap();
            w.write("target/var/lib/iwd", "");
        });
        w.whole("and without a failure it is carried", "Home Net.psk");
    }

    #[test]
    fn a_file_that_is_not_roots_gets_no_name() {
        let mut w = World::new("owner");
        // -1 is no owner: fchown(2) changes nothing and says yes.
        w.owner = (u32::MAX, u32::MAX);
        w.fails("the new file has another owner than it should");
    }

    #[test]
    fn what_is_there_already_stays() {
        let mut w = World::new("there");
        for ignored in [true, false] {
            w.ignores = if ignored { vec![HOME] } else { vec![] };
            let home = format!("{PROFILES}/{HOME}");
            w.stays("a file", |w| w.write(&format!("target/{home}"), "theirs"));
            w.stays("the same file", |w| w.write(&format!("target/{home}"), &wifi("u3")));
            w.stays("a link", |w| w.link("other/file", &home));
            w.stays("a dangling link", |w| w.link("other/none", &home));
            w.stays("a link to a directory", |w| w.link("other", &home));
            w.stays("a directory", |w| std::fs::create_dir_all(w.at("target").join(&home)).unwrap());
        }
        w.ignores = vec![HOME];
        for d in [PROFILES, "etc/NetworkManager", "etc"] {
            w.stays(&format!("{d} is a link"), |w| w.link("other", d));
        }
        // The same for iwd's file. The profile is written first, and taken away again.
        let with = |w: &World| std::fs::create_dir_all(w.at("target").join(PROFILES)).unwrap();
        let iwd = format!("{IWD}/Home Net.psk");
        w.stays("a file of iwd", |w| (with(w), w.write(&format!("target/{iwd}"), "theirs")).1);
        w.stays("a link for iwd's file", |w| (with(w), w.link("other/file", &iwd)).1);
        w.stays("a dangling link for iwd's file", |w| (with(w), w.link("other/none", &iwd)).1);
        w.stays("a directory for iwd's file", |w| (with(w), std::fs::create_dir_all(w.at("target").join(&iwd)).unwrap()).1);
        for d in [IWD, "var/lib", "var"] {
            w.stays(&format!("{d} is a link"), |w| (with(w), w.link("other", d)).1);
        }
    }

    #[test]
    fn a_link_on_the_medium_is_not_followed() {
        let w = World::new("links");
        // Two of them also lead to the times.
        for (d, is) in [(IWD, failed(1)), ("var/lib", NEVER.into()), ("var", NEVER.into())] {
            let d = w.at("medium").join(d);
            std::fs::rename(&d, w.at("moved")).unwrap();
            symlink(w.at("moved"), &d).unwrap();
            w.empty();
            assert_eq!(w.carry(), (is, vec![]), "{d:?}");
            std::fs::remove_file(&d).unwrap();
            std::fs::rename(w.at("moved"), &d).unwrap();
        }
        let etc = w.at("medium/etc");
        std::fs::rename(&etc, w.at("moved")).unwrap();
        symlink(w.at("moved"), &etc).unwrap();
        let open = |d: &str| File::open(w.at(d)).unwrap();
        // Not known then how many there are: an error, which the installer says in words.
        let all = Carry { medium: open("medium"), target: open("target"), owner: w.owner, nmcli: &mut |_| None, ignored: &mut |_| true }.all();
        assert!(all.is_err() && w.tree("target").len() == 1);
    }

    #[test]
    fn a_file_that_comes_after_the_look_is_not_overwritten() {
        let w = World::new("late");
        for (dir, name) in [(PROFILES, HOME), (IWD, "Home Net.psk")] {
            w.empty();
            let to = w.at("target").join(dir).join(name);
            let late = to.clone();
            HOOK.set(Some(Box::new(move |step, d| if (step, d) == (Step::Link, dir) { std::fs::write(&late, "theirs") } else { Ok(()) })));
            assert_eq!(w.carry(), (failed(1), vec![format!("{dir}/{name}")]));
            assert_eq!(std::fs::read(to).unwrap(), b"theirs");
        }
    }

    #[test]
    fn what_cannot_go_over_is_known_before_anything_is_written() {
        let mut w = World::new("early");
        HOOK.set(Some(Box::new(|step, dir| panic!("{step:?} in {dir}"))));
        w.profile(&profile("u3", "wifi", "wifi-security", "none"));
        w.fails("a security iwd does not have");
        w.profile(&wifi("u3"));
        w.name = None;
        w.fails("no name");
        w.name = Some(b"Other Net");
        w.fails("no file of iwd");
        assert_eq!(w.tree("target").len(), 1, "no directory either");
    }

    #[test]
    fn a_pipe_is_no_file_and_is_not_waited_for() {
        let w = World::new("pipe");
        assert!(Command::new("mkfifo").arg(w.at("medium/pipe")).status().unwrap().success());
        let dir = File::open(w.at("medium")).unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || tell.send(open_file(&dir, OsStr::new("pipe")).is_err()));
        assert_eq!(told.recv_timeout(Duration::from_secs(10)), Ok(true));
    }

    #[test]
    fn a_file_that_has_grown_is_not_taken_for_whole() {
        // The size that /proc gives for its files is 0, and there is more to read.
        assert!(Secret::of(File::open("/proc/self/status").unwrap()).is_err());
        assert!(Secret::of(File::open("/dev/null").unwrap()).is_ok_and(|s| s.0.is_empty()));
    }

    #[test]
    fn only_the_path_itself_as_gits_answer_says_that_it_is_ignored() {
        // git is not among the tools of the build: a stand-in, which gets what git would.
        let path = OsStr::new("NetworkManager/system-connections/Home Net");
        let says = |script: &str| {
            let mut c = Command::new("sh");
            names_it({ c.args(["-c", script]); c }, path)
        };
        assert!(says("cat"));
        for script in ["cat > /dev/null", "cat; exit 1", "cat; printf 'more\\0'", "cat > /dev/null; printf 'NetworkManager/system-connections/Home\\0'", "tr '\\0' '\\n'", "exit 128"] {
            assert!(!says(script), "{script}");
        }
        assert!(!names_it(Command::new("/nonexistent/git"), path));
        let git = git(Path::new("/disk"));
        let words: Vec<_> = git.get_args().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(words.join(" "), "/disk git -c maintenance.auto=false -c gc.auto=0 -C /etc check-ignore --stdin -z");
        for (key, is) in [("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null"), ("HOME", "/root")] {
            assert!(git.get_envs().any(|e| e == (OsStr::new(key), Some(OsStr::new(is)))), "{key}");
        }
    }

    #[test]
    fn a_wrong_call_does_nothing() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        for args in [&[][..], &["carry"], &["join"], &["carry", "a", "b"], &["other", "x"]] {
            assert_eq!(run(&args.iter().map(OsString::from).collect::<Vec<_>>(), &mut out, &mut err), 64);
        }
        assert_eq!(run(&["carry".into(), "/nonexistent/Home Net".into()], &mut out, &mut err), 1);
        assert!(out.is_empty() && !String::from_utf8(err).unwrap().contains("Home"));
    }

    /// The profiles NetworkManager has: uuid, type, network, name.
    type Saved = Vec<[String; 4]>;

    fn saved(rows: &[[&str; 4]]) -> Saved {
        rows.iter().map(|r| r.map(String::from)).collect()
    }

    /// One attempt to join `Net 1`, with two other profiles there and `more`. `fails`: the call of
    /// nmcli that does. `meanwhile`: what the attempt does, given the name it has to use, and
    /// whether it joins. The exit status, and the names of all profiles afterwards.
    fn attempt(more: &[[&str; 4]], fails: &str, meanwhile: &dyn Fn(&mut Saved, Option<&str>) -> bool) -> (u8, Vec<String>) {
        let all = std::cell::RefCell::new([saved(&[["a1", "802-11-wireless", "Saved Net", "Saved Net"], ["a2", "802-3-ethernet", "", "Net 1"]]), saved(more)].concat());
        let mut nmcli = |args: &[&str]| {
            let mut all = all.borrow_mut();
            if !fails.is_empty() && args.join(" ").starts_with(fails) {
                return Some((8, vec![]));
            }
            let named = |all: &Saved, name: &str| all.iter().position(|p| p[3] == name);
            let said = match args {
                ["-g", "uuid,type", "connection", "show"] => all.iter().map(|p| format!("{}:{}\n", p[0], p[1])).collect(),
                ["-e", "no", "-g", "802-11-wireless.ssid", "connection", "show", "uuid", uuid] => format!("{}\n", all.iter().find(|p| p[0] == *uuid)?[2]),
                ["connection", "delete", "id", name] => match named(&all, name) {
                    Some(at) => format!("{:?}\n", all.remove(at)),
                    None => return Some((10, vec![])),
                },
                ["connection", "modify", "id", name, "connection.id", new] => {
                    let at = named(&all, name)?;
                    all[at][3] = new.to_string();
                    String::new()
                }
                _ => panic!("{args:?}"),
            };
            Some((0, said.into_bytes()))
        };
        let mut connect = |args: &[&str]| {
            let (["device", "wifi", "connect", "Net 1"], rest) = args.split_at(4) else { panic!("{args:?}") };
            let name = match rest {
                [] => None,
                ["name", name] => Some(*name),
                _ => panic!("{args:?}"),
            };
            Some(if meanwhile(&mut all.borrow_mut(), name) { 0 } else { 4 })
        };
        let status = join("Net 1", Some("tag"), &mut nmcli, &mut connect);
        let names = all.borrow().iter().skip(2).map(|p| format!("{}={}", p[0], p[3])).collect();
        (status, names)
    }

    #[test]
    fn a_refused_join_leaves_nothing_of_its_own_and_everything_else() {
        let own = |all: &mut Saved, name: Option<&str>| {
            assert_eq!(name, Some("Net 1 tag"));
            all.extend(saved(&[["own", "802-11-wireless", "Net 1", name.unwrap()]]));
            false
        };
        let theirs = |all: &mut Saved| all.extend(saved(&[["b1", "802-11-wireless", "Net 1", "Net 1"]]));
        let names = |n: &[&str]| n.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(attempt(&[], "", &own), (REFUSED, vec![]), "the profile it made");
        assert_eq!(attempt(&[], "", &|all, _| { theirs(all); false }), (REFUSED, names(&["b1=Net 1"])), "it made none; one made meanwhile stays");
        assert_eq!(attempt(&[], "", &|all, name| { theirs(all); own(all, name) }), (REFUSED, names(&["b1=Net 1"])), "its own, not one made meanwhile");
        let mine = ["a3", "802-11-wireless", "Net 1", "mine"];
        assert_eq!(attempt(&[mine], "", &|_, name| name.is_some()), (LEFT, names(&["a3=mine"])), "one of this network that was there is used, and stays");
        let unnamed = |all: &mut Saved, name: Option<&str>| {
            assert_eq!(name, None);
            theirs(all);
            false
        };
        for fails in ["-g uuid,type", "-e no -g"] {
            assert_eq!(attempt(&[], fails, &unnamed), (LEFT, names(&["b1=Net 1"])), "nmcli {fails} fails: nothing is deleted");
        }
        assert_eq!(attempt(&[], "connection delete", &own), (LEFT, names(&["own=Net 1 tag"])), "it cannot be deleted");
    }

    #[test]
    fn a_join_gets_the_plain_name_of_the_network() {
        let own = |all: &mut Saved, name: Option<&str>| {
            all.extend(saved(&[["own", "802-11-wireless", "Net 1", name.unwrap_or("Net 1")]]));
            true
        };
        assert_eq!(attempt(&[], "", &own), (JOINED, vec!["own=Net 1".into()]));
        assert_eq!(attempt(&[], "connection modify", &own), (JOINED, vec!["own=Net 1 tag".into()]), "one that cannot be renamed is a join");
        assert_eq!(attempt(&[], "-g uuid,type", &own), (JOINED, vec!["own=Net 1".into()]));
        // Without anything random no name is its own.
        assert_eq!(join("Net 1", None, &mut |_| panic!(), &mut |args| (args.len() == 4).then_some(0)), JOINED);
    }

    #[test]
    fn a_name_that_begins_with_a_dash_is_a_name() {
        let mut calls = Vec::new();
        let mut connect = |args: &[&str]| { calls.push(args.join("|")); Some(0) };
        let mut nmcli = |args: &[&str]| {
            assert!(matches!(args, ["-g", "uuid,type", "connection", "show"] | ["connection", "modify", "id", "-open 1 tag", "connection.id", "-open 1"]), "{args:?}");
            Some((0, vec![]))
        };
        assert_eq!(join("-open 1", Some("tag"), &mut nmcli, &mut connect), JOINED);
        assert_eq!(calls, ["device|wifi|connect|-open 1|name|-open 1 tag"]);
    }

    #[test]
    fn a_name_that_nmcli_cannot_take_is_refused_in_words() {
        for name in ["-a", "--a", "-ask", "--ask", "-s", "-show", "--show-secrets"] {
            assert!(!can_name(name), "{name}");
        }
        for name in ["", "-", "--", "---a", "a", "ask", "-A", "-asks", "-open", "-a b", "--show-secrets2", "caf\u{e9}"] {
            assert!(can_name(name), "{name}");
        }
        // No nmcli is started, and the name is not said: the caller has it.
        for name in [b"caf\xe9".as_slice(), b"\xff", b"-a"] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            assert_eq!(run(&["join".into(), OsString::from_vec(name.to_vec())], &mut out, &mut err), NAME_NOT_TAKEN);
            assert_eq!((out.len(), String::from_utf8(err).unwrap().as_str()), (0, "installer-wifi: no network with such a name can be joined here\n"));
        }
    }

    /// Not a test by itself: the process that the tests of signals start, with a directory and what
    /// to do in it. A signal is for a whole process, and here that is all tests.
    #[test]
    fn process_for_the_signals() {
        let Ok(what) = std::env::var("INSTALLWIFI_TEST") else { return };
        let (what, dir) = what.split_once(' ').unwrap();
        let dir = Path::new(dir);
        let kill = |signal: &str| assert!(Command::new("kill").args([signal, &std::process::id().to_string()]).status().unwrap().success());
        if what == "join" {
            let program = dir.join("nmcli");
            let mut nmcli = |args: &[&str]| sub::capture_exit(Command::new(&program).args(args), None, 1 << 16, ANSWER_WITHIN).and_then(|(s, out)| Some((s.code()?, out)));
            std::process::exit(join_here("New Net", &mut nmcli, program.as_os_str()).into());
        }
        let open = |d: &str| File::open(dir.join(d)).unwrap();
        let me = dir.metadata().unwrap();
        let mut nmcli = |args: &[&str]| Some((0, if args.contains(&"connection.timestamp") { b"17\n".to_vec() } else { b"Home Net\n".to_vec() }));
        // The signal comes when the new file is there. With `ignored` it is one for a program that is
        // started from here, as git is.
        let mut ignored = |path: &OsStr| {
            if path.to_str().unwrap().contains("/.wifi-") {
                match what.strip_prefix("ignored") {
                    Some(signal) => assert!(Command::new("sh").args(["-c", "kill $0 $$", signal]).status().unwrap().success()),
                    None => kill(what),
                }
            }
            true
        };
        let counts = Carry { medium: open("medium"), target: open("target"), owner: (me.uid(), me.gid()), nmcli: &mut nmcli, ignored: &mut ignored }.uninterrupted().unwrap();
        std::process::exit(i32::from(counts != Counts { carried: 1, ..Counts::default() }));
    }

    /// `process_for_the_signals`, started by `sh` after this line of it.
    fn process(first: &str, what: &str, dir: &Path) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", &format!("{first}\nexec \"$0\" --exact installwifi::tests::process_for_the_signals --nocapture")]);
        c.arg(std::env::current_exe().unwrap()).env("INSTALLWIFI_TEST", format!("{what} {}", dir.display())).stdin(Stdio::null()).stdout(Stdio::null());
        c
    }

    #[test]
    fn a_signal_does_not_leave_half_of_a_network() {
        let w = World::new("signal");
        let whole = [format!("{PROFILES}/{HOME}"), format!("{IWD}/Home Net.psk")];
        for (first, what) in [("", "-HUP"), ("", "-INT"), ("", "-TERM"), ("", "-QUIT"), ("trap '' HUP", "ignored-HUP")] {
            w.empty();
            let status = process(first, what, &w.dir).status().unwrap();
            let files: Vec<_> = w.tree("target").into_iter().filter(|(_, mode, _)| mode & 0o170000 == 0o100000).map(|f| f.0).collect();
            assert_eq!((status.code(), files), (Some(0), whole.to_vec()), "{what}");
        }
    }

    #[test]
    fn a_signal_while_nmcli_asks_leaves_no_profile_of_the_attempt() {
        let w = World::new("asking");
        // It has one profile, in a file, from the moment it asks.
        let nmcli = r#"#!/bin/sh
cd "${0%/*}" || exit 9
case "$*" in
"-g uuid,type connection show") ;;
"--ask device wifi connect New Net name New Net "*) echo "$7" > profile; echo $$ > asks; exec sleep 60 ;;
"connection delete id "*) [ "$4" = "$(cat profile)" ] || exit 10; rm profile; echo > deleted ;;
*) exit 9 ;;
esac
"#;
        w.write("nmcli", nmcli);
        std::fs::set_permissions(w.at("nmcli"), Permissions::from_mode(0o755)).unwrap();
        for signal in ["-HUP", "-INT", "-TERM", "-QUIT"] {
            for f in ["asks", "deleted"] {
                let _ = std::fs::remove_file(w.at(f));
            }
            let mut child = process("", "join", &w.dir).spawn().unwrap();
            let start = std::time::Instant::now();
            while !std::fs::read_to_string(w.at("asks")).is_ok_and(|s| s.ends_with('\n')) {
                assert!(start.elapsed() < Duration::from_secs(20), "nmcli was not started");
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(w.at("profile").exists());
            assert!(Command::new("kill").args([signal, &child.id().to_string()]).status().unwrap().success());
            let status = child.wait().unwrap();
            assert!(start.elapsed() < Duration::from_secs(50), "{signal}: nmcli was not ended");
            assert_eq!((status.code(), w.at("profile").exists(), w.at("deleted").exists()), (Some(REFUSED.into()), false, true), "{signal}");
        }
    }

    /// An nmcli as the real one is with the network `New Net`, whose password is `right one`: it has
    /// its profile from the first attempt, asks only with --ask, and each answer is a line of `got`.
    /// `before`: what it does first when it is given one.
    fn nmcli_that_needs_a_password(w: &World, before: &str) {
        w.write("nmcli", &format!(r#"#!/bin/sh
cd "${{0%/*}}" || exit 9
case "$*" in
"-g uuid,type connection show") ;;
"connection modify id "*) echo > renamed ;;
"connection delete id "*) rm profile ;;
"device wifi connect New Net name New Net "*)
	echo "$6" > profile; echo "Passwords or encryption keys are required"
	echo "Warning: password for 'psk' not given in 'passwd-file' and nmcli cannot ask without '--ask' option." >&2; exit 4 ;;
"--ask device wifi connect New Net name New Net "*)
	{before}
	read -r key; printf '%s\n' "$key" >> got; echo "Password (psk): ****"
	[ "$key" = "$(printf '\025right one')" ] || {{ echo "Error: Connection activation failed." >&2; exit 4; }} ;;
*) exit 9 ;;
esac
"#));
        std::fs::set_permissions(w.at("nmcli"), Permissions::from_mode(0o755)).unwrap();
        for f in ["got", "renamed", "asked"] {
            let _ = std::fs::remove_file(w.at(f));
        }
    }

    /// A person at a terminal where `join` runs.
    struct Person {
        keyboard: File,
        terminal: File,
        was: Vec<u8>,
        child: std::process::Child,
        /// All that the terminal has shown.
        seen: String,
    }

    impl Person {
        fn new(w: &World) -> Person {
            let (keyboard, terminal) = privtty::terminal();
            let mut c = process("", "join", &w.dir);
            let end = || Stdio::from(terminal.try_clone().unwrap());
            c.stdin(end()).stdout(end()).stderr(end());
            let was = Person::settings(&terminal);
            Person { child: c.spawn().unwrap(), keyboard, terminal, was, seen: String::new() }
        }
        fn settings(terminal: &File) -> Vec<u8> {
            let said = Command::new("stty").arg("-a").stdin(terminal.try_clone().unwrap()).output().unwrap();
            assert!(said.status.success());
            said.stdout
        }
        fn types(&mut self, keys: &str) {
            self.keyboard.write_all(keys.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(100));
        }
        fn sees(&mut self, limit: Duration) {
            while privtty::ready(&self.keyboard, limit) {
                let mut some = [0; 4096];
                let n = self.keyboard.read(&mut some).unwrap();
                self.seen += &String::from_utf8_lossy(&some[..n]);
            }
        }
        fn waits_for(&mut self, what: &str) {
            let start = std::time::Instant::now();
            while !self.seen.contains(what) {
                assert!(start.elapsed() < Duration::from_secs(20), "no {what:?} in {:?}", self.seen);
                self.sees(Duration::from_millis(50));
            }
        }
        /// The exit status. The terminal is as it was, has shown none of `typed`, and has nothing
        /// of it for the next program.
        fn leaves(mut self, what: &str, typed: &[&str]) -> Option<i32> {
            let start = std::time::Instant::now();
            let status = loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    break status;
                }
                if start.elapsed() > Duration::from_secs(20) {
                    let _ = self.child.kill();
                    panic!("{what}: it goes on");
                }
                self.sees(Duration::from_millis(50));
            };
            self.sees(Duration::from_millis(100));
            for typed in typed {
                assert!(!self.seen.contains(typed), "{what}: {:?}", self.seen);
            }
            assert!(Person::settings(&self.terminal) == self.was, "{what}");
            // What the next program reads: with what is left from before, if there is any.
            self.keyboard.write_all(b"next\n").unwrap();
            let mut line = [0; 64];
            let n = self.terminal.read(&mut line).unwrap();
            assert_eq!(String::from_utf8_lossy(&line[..n]), "next\n", "{what}");
            status.code()
        }
    }

    #[test]
    fn nothing_typed_at_the_question_is_shown_or_left() {
        let w = World::new("person");
        let wait = |f: &str| {
            let start = std::time::Instant::now();
            while !w.at(f).exists() {
                assert!(start.elapsed() < Duration::from_secs(20), "no {f}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        for (what, before, password, status, got) in [
            ("the right password", "", "right one", JOINED, "\u{15}right one\n"),
            ("another one", "", "other one", REFUSED, "\u{15}other one\n"),
            ("nmcli's time is over", "echo 'Error: Timeout 90 sec expired.' >&2; exit 3", "right one", TIME_OVER, ""),
            ("the network has gone", "exit 10", "right one", NOT_FOUND, ""),
            ("the saved one is tried before it asks", "[ -e tried ] || { echo > tried; exit 4; }", "right one", JOINED, "\u{15}right one\n"),
        ] {
            nmcli_that_needs_a_password(&w, &format!("echo > asked; sleep 1; {before}"));
            let mut person = Person::new(&w);
            person.waits_for("Password");
            let (first, rest) = password.split_at(5);
            person.types(first);
            // No nmcli runs while it is typed, so none has a time that could be over.
            assert!(!w.at("asked").exists(), "{what}");
            person.types(rest);
            person.types("\n");
            wait("asked");
            person.types("more\nafter it");
            assert_eq!(person.leaves(what, &[first, rest, "more", "after it"]), Some(status.into()), "{what}");
            assert_eq!(std::fs::read_to_string(w.at("got")).unwrap_or_default(), got, "{what}");
            assert_eq!((w.at("profile").exists(), w.at("renamed").exists()), (status == JOINED, status == JOINED), "{what}");
            let _ = std::fs::remove_file(w.at("profile"));
        }
    }

    #[test]
    fn a_question_that_is_left_leaves_nothing() {
        let w = World::new("left");
        nmcli_that_needs_a_password(&w, "echo > asked");
        for end in ["-HUP", "-INT", "-TERM", "-QUIT", "\n", "\u{4}", "right\u{3}"] {
            let mut person = Person::new(&w);
            person.waits_for("Password");
            if end.starts_with('-') {
                person.types("right");
                assert!(Command::new("kill").args([end, &person.child.id().to_string()]).status().unwrap().success());
            } else {
                person.types(end);
            }
            assert_eq!(person.leaves(end, &["right"]), Some(REFUSED.into()), "{end:?}");
            assert_eq!((w.at("asked").exists(), w.at("profile").exists()), (false, false), "{end:?}");
        }
    }

    // --- the installer's side: its own functions, run by sh ------------------------------------

    const INSTALLER: &str = include_str!("../../overlay/usr/sbin/installer");

    /// Runs `script` after these functions of the installer, with `helper` (a script, or nothing) in
    /// place of `installer-wifi`. The exit status, stdout, and the arguments the helper had.
    fn installer(w: &World, functions: &[&str], helper: Option<&str>, script: &str) -> (Option<i32>, String, String) {
        const PATH: &str = "/usr/libexec/os/installer-wifi";
        let here = w.at("installer-wifi");
        let _ = (std::fs::remove_file(&here), std::fs::remove_file(w.at("called")));
        if let Some(helper) = helper {
            // What it says on stderr has the name of a network.
            w.write("installer-wifi", &format!("#!/bin/sh\necho \"$*\" > \"${{0%/*}}/called\"\necho Home Net >&2\n{helper}\n"));
            std::fs::set_permissions(&here, Permissions::from_mode(0o755)).unwrap();
        }
        let mut text = String::from("set -eu\n");
        for f in functions {
            let from = INSTALLER.find(&format!("\n{f}() {{")).unwrap_or_else(|| panic!("no {f} in the installer")) + 1;
            let end = if INSTALLER[from..].lines().next().unwrap().ends_with('}') { "\n" } else { "\n}\n" };
            text += &INSTALLER[from..from + INSTALLER[from..].find(end).unwrap() + end.len()];
        }
        assert!(text.matches(PATH).count() <= 1);
        // The one question that has no answer here: whether it is on a terminal.
        let text: String = text.lines().filter(|l| !l.contains("[ ! -t 0 ]")).map(|l| format!("{l}\n")).collect();
        let text = text.replace(PATH, here.to_str().unwrap()) + script;
        let out = Command::new("sh").args(["-c", &text]).env("DIR", &w.dir).env("LC_ALL", "C").output().unwrap();
        let called = std::fs::read(w.at("called")).unwrap_or_default();
        (out.status.code(), String::from_utf8(out.stdout).unwrap(), String::from_utf8_lossy(&called).into_owned())
    }

    const CARRIES: &[&str] = &["log", "carry_wifi"];
    const LOST: &str = "installer: WARNING: the Wi-Fi networks joined on this medium could not be looked through. Join them again on the installed system: nmtui, or nmcli --ask device wifi connect <network>\n";

    #[test]
    fn the_installer_says_each_line_and_goes_on() {
        let w = World::new("lines");
        let carry = |helper| installer(&w, CARRIES, helper, "target='/the disk'\ncarry_wifi 2>&1\necho goes on\n");
        for (helper, says) in [
            (Some(""), ""),
            (Some("echo one: 1; echo '  two: $HOME *'"), "installer: one: 1\ninstaller:   two: $HOME *\n"),
            (Some("echo half; exit 1"), LOST),
            (Some("exit 134"), LOST),
            (None, LOST),
        ] {
            let called = if helper.is_some() { "carry /the disk\n" } else { "" };
            assert_eq!(carry(helper), (Some(0), format!("{says}goes on\n"), called.into()), "{helper:?}");
        }
    }

    #[test]
    fn a_signal_stops_the_install_when_the_carrying_has_ended() {
        let w = World::new("stops");
        for (signal, status) in [("HUP", 129), ("INT", 130), ("TERM", 143)] {
            let helper = format!("kill -{signal} $MAIN; sleep 0.3; echo > \"${{0%/*}}/ended\"");
            let said = installer(&w, &["log", "carry_wifi", "run_signals"], Some(&helper), "background= target=/disk MAIN=$$; export MAIN\nrun_signals\ncarry_wifi\necho goes on\n");
            assert_eq!((said.0, w.at("ended").exists()), (Some(status), true), "{signal}");
            assert!(!said.1.contains("goes on"), "{signal}");
            std::fs::remove_file(w.at("ended")).unwrap();
        }
    }

    #[test]
    fn the_wizard_has_each_name_as_it_is() {
        let w = World::new("names");
        // As nmcli writes them: with a backslash before a colon, unless it is told not to.
        let nmcli = "nmcli() { case \"$*\" in *'-e no'*) echo '70:-lab:1' ;; *) echo '70:-lab\\:1' ;; esac; }\n";
        assert_eq!(installer(&w, &["cmd_wifi_list"], None, &format!("{nmcli}cmd_wifi_list\n")).1, "70:-lab:1\n");

        let state = "STATE_DIR=$DIR STATE_FILE=$DIR/state MARKER=$DIR/marker\nstate_dir() { :; }\nnmcli() { :; }\n";
        for name in [b"-lab:1".as_slice(), b"a=b wifi_ssid=\\", b"caf\xe9"] {
            let octal: String = name.iter().map(|b| format!("\\0{b:03o}")).collect();
            let script = format!("{state}(cmd_wifi_join --ssid=\"$(printf %b '{octal}')\") >&2\nstate_get wifi_ssid >&2\n(cmd_ask)\nstate_get said | od -An -v -tx1\n");
            let (_, said, called) = installer(&w, &["log", "die", "state_get", "state_set", "leave_to_ask", "cmd_wifi_join", "cmd_ask"], Some("exit 0"), &script);
            let hex: String = name.iter().map(|b| format!("{b:02x}")).collect();
            let of = |text: &str| text.bytes().map(|b| format!("{b:02x}")).collect::<String>();
            assert_eq!(said.split_whitespace().collect::<String>(), of("ok: joined ") + &hex + "0a", "{name:?}");
            assert_eq!(called, "join ".to_string() + &String::from_utf8_lossy(name) + "\n");
        }
    }

    #[test]
    fn the_wizard_says_what_came_of_a_join() {
        let w = World::new("wizard");
        let states = "WIZARD=\nstate_get() { case $1 in ask) echo wifi ;; wifi_ssid) echo 'Net 1' ;; esac; }\nstate_set() { [ \"$1\" = ask ] || echo \"$1=$2\"; }\n";
        let short = "said=refused: wifi-join: could not join Net 1; if it has a password, check it and try again\n";
        let long = "said=refused: wifi-join: could not join Net 1; if it has a password, check it. Before another attempt a saved one may have to go, in a shell: nmcli connection delete <network>\n";
        let name = "said=refused: wifi-join: could not join Net 1: no network with such a name can be joined here; use another one, or a cable\n";
        let late = "said=refused: wifi-join: could not join Net 1: the time for it was over; try again\n";
        let away = "said=refused: wifi-join: could not join Net 1: no network of this name is in reach; go nearer and try again, or use another one\n";
        for (helper, status, says) in [(Some("exit 0"), 0, "said=ok: joined Net 1\n"), (Some("exit 1"), 1, short), (Some("exit 2"), 1, long), (Some("exit 3"), 1, name), (Some("exit 4"), 1, late), (Some("exit 5"), 1, away), (Some("exit 64"), 1, long), (Some("kill -ABRT $$"), 1, long), (None, 1, long)] {
            let called = if helper.is_some() { "join Net 1\n" } else { "" };
            assert_eq!(installer(&w, &["die", "cmd_ask"], helper, &format!("{states}cmd_ask\n")), (Some(status), says.into(), called.into()), "{helper:?}");
        }
    }
}
