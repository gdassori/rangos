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
//! The name of a file is the name of the network: nothing here prints one, no error carries one
//! out, and no program is started with one among its arguments.
//!
//! `installer-wifi join <network>` joins a network in the wizard: nmcli asks for the password
//! itself, on the terminal. Its exit status says what came of it (`JOINED`, `REFUSED`, `LEFT`).
use crate::diskwatch::{at, DIRECTORY_ITSELF};
use crate::{privd, privtty, repair, sub, vaultwifi};
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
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

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match args {
        [verb, target] if verb == "carry" => match carry(Path::new(target)) {
            Ok(counts) => u8::from(out.write_all(counts.says().as_bytes()).is_err()),
            // Without the path that the error is of.
            Err(e) => {
                let _ = writeln!(err, "{NAME}: {}", e.kind());
                1
            }
        },
        [verb, network] if verb == "join" => {
            // Not before the attempt: a signal ends nmcli, and then the profile is deleted here.
            repair::catch_signals();
            let tag = std::fs::read_to_string("/proc/sys/kernel/random/uuid").ok();
            join(network, tag.as_deref().map(str::trim), &mut nmcli, &mut |args| {
                repair::wait_for(Command::new("nmcli").args(args), None).is_ok_and(|(status, ..)| status == Some(0))
            })
        }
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
    Carry { medium, target: disk, owner: (0, 0), nmcli: &mut nmcli, ignored: &mut |path| ignored(target, path) }.all()
}

/// True if the history of the target's /etc leaves `path` out, a path below it. It goes to git on
/// stdin, because it has the name of a network; what git names in its answer is what it ignores.
/// Run inside the target, with no configuration but that of the repository, like `etc_git` of the
/// installer.
fn ignored(target: &Path, path: &OsStr) -> bool {
    let mut c = privd::tool("chroot");
    c.arg(target).args(["git", "-c", "maintenance.auto=false", "-c", "gc.auto=0", "-C", "/etc", "check-ignore", "--stdin", "-z"]);
    c.envs([("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null")]).stderr(Stdio::null());
    let asked = [path.as_bytes(), b"\0"].concat();
    sub::capture_fed(&mut c, Some(asked.clone()), asked.len(), GIT_WITHIN) == Some((true, asked))
}

/// The Wi-Fi networks of the medium: carried over, never joined there, joined and not carried over.
#[derive(Debug, Default, PartialEq)]
struct Counts {
    carried: usize,
    unknown: usize,
    failed: usize,
}

impl Counts {
    /// A line for each kind of which there are any. Never which network it is.
    fn says(&self) -> String {
        let lines = [
            (self.carried, format!("Wi-Fi networks joined on this medium and carried over: {}\n", self.carried)),
            (self.unknown, format!("Wi-Fi networks not carried over, because this medium was never connected to them: {}\n", self.unknown)),
            (self.failed, format!("WARNING: Wi-Fi networks joined on this medium that could not be carried over: {}. Join them again on the installed system: nmtui, or nmcli --ask device wifi connect <network>\n", self.failed)),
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

/// `O_NOFOLLOW | O_NONBLOCK` of open(2): a link is not opened, and a pipe is not waited for.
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

#[cfg(test)]
thread_local!(static FAILS: std::cell::Cell<Option<(Step, &'static str)>> = const { std::cell::Cell::new(None) });

fn step(step: Step, dir: &str) -> io::Result<()> {
    #[cfg(test)]
    if FAILS.get() == Some((step, dir)) {
        return Err(ErrorKind::ReadOnlyFilesystem.into());
    }
    let _ = (step, dir);
    Ok(())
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
            let Ok(profile) = open_file(&dir, &name).and_then(Secret::of) else { continue };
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
    /// none. NetworkManager itself is asked first (it knows a join of this moment), then the file it
    /// keeps the times in.
    fn joined(&mut self, uuid: &str) -> bool {
        if uuid.is_empty() || !uuid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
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

    /// Both files, or none: a profile alone would never be joined.
    fn network(&mut self, name: &OsStr, profile: &Secret, uuid: &str) -> io::Result<()> {
        let dir = self.put(PROFILES, name, profile)?;
        self.iwd(&profile.0, uuid).inspect_err(|_| drop(std::fs::remove_file(at(&dir, name))))
    }

    /// Copies what iwd itself keeps of the network of this profile. iwd is the one that joins a
    /// network by itself, and only one it has a file for; NetworkManager writes that file when a
    /// profile is made, never for one it finds at its start. An open network has a file too, and
    /// needs it as much. So a network that was joined and has no file, or whose name or security is
    /// not known here, is a failure.
    fn iwd(&mut self, profile: &[u8], uuid: &str) -> io::Result<()> {
        let Some(kind) = iwd_kind(profile)? else { return Ok(()) };
        let ssid = ssid(self.nmcli, uuid).filter(|s| !s.is_empty()).ok_or(ErrorKind::NotFound)?;
        let name = iwd_name(&ssid, kind);
        let text = Secret::of(open_file(&open_dir(&self.medium, IWD, false)?, &name)?)?;
        // A second profile of the same network: its file is there, carried with the first one.
        let there = open_dir(&self.target, IWD, false).and_then(|dir| Secret::of(open_file(&dir, &name)?));
        if there.is_ok_and(|there| there.0 == text.0) {
            return Ok(());
        }
        self.put(IWD, &name, &text).map(drop)
    }

    /// Writes one file of the medium at the same place on the disk, and returns its directory. What
    /// is there already, or a link on the way, is not touched: the text goes into a new file, which
    /// gets its name by a link(2), that replaces nothing, when it is whole and root's alone. Until
    /// then its name begins with a dot, so neither NetworkManager nor iwd would read it.
    fn put(&mut self, path: &str, name: &OsStr, text: &Secret) -> io::Result<File> {
        match open_dir(&self.target, path, false).and_then(|dir| at(&dir, name).symlink_metadata()) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            there => return Err(there.map_or_else(|e| e, |_| ErrorKind::AlreadyExists.into())),
        }
        self.left_out(path, name)?;
        let dir = open_dir(&self.target, path, true)?;
        let random = std::fs::read_to_string("/proc/sys/kernel/random/uuid")?;
        let new = OsString::from(format!(".wifi-{}", random.trim()));
        step(Step::Make, path)?;
        let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(at(&dir, &new))?;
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
        let is = file.metadata()?;
        if (is.mode() & 0o7777, is.uid(), is.gid()) == (0o600, self.owner.0, self.owner.1) { Ok(()) } else { Err(ErrorKind::PermissionDenied.into()) }
    }
}

// --- join -------------------------------------------------------------------------------------

/// Joins `network`. The profile of a refused attempt keeps what was typed, and at the next one nmcli
/// would write the new password after the old one: it is deleted. So that it can only be our own, it
/// gets a name nothing else has, the network's and `tag`, until it has joined. With a name, nmcli
/// does not use a profile of this network that is there already: then it gets none.
fn join(network: &str, tag: Option<&str>, nmcli: Nmcli, connect: &mut dyn FnMut(&[&str]) -> bool) -> u8 {
    let name = tag.filter(|_| is_new(network, nmcli)).map(|tag| format!("{network} {tag}"));
    let mut args = vec!["--ask", "device", "wifi", "connect", network];
    args.extend(name.iter().flat_map(|name| ["name", name.as_str()]));
    let joined = connect(&args);
    match &name {
        Some(name) if joined => {
            // One that cannot be renamed is joined all the same.
            nmcli(&["connection", "modify", "id", name, "connection.id", network]);
            JOINED
        }
        None if joined => JOINED,
        // 10: there is no such profile.
        Some(name) if matches!(nmcli(&["connection", "delete", "id", name]), Some((0 | 10, _))) => REFUSED,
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
            FAILS.set(None);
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
            let w = World { dir, time: None, name: Some(b"Home Net"), ignores: vec![HOME, "twice", "old"], ignores_new: true, owner: (me.uid(), me.gid()) };
            w.write(&format!("medium/{PROFILES}/{HOME}"), &wifi("u3"));
            w.write(&format!("medium/{TIMES}"), "[timestamps]\nu3=1798000001\n");
            for name in ["Home Net.psk", "Home Net.open", "Home Net.8021x", "Old Name.psk", "Other.psk"] {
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
                    _ => None,
                };
                Some(said.map_or((10, b"Error: Home Net\n".to_vec()), |s| (0, [s.as_slice(), b"\n"].concat())))
            };
            let mut ignored = |path: &OsStr| {
                let name = path.to_str().unwrap().strip_prefix("NetworkManager/system-connections/").expect("a path below /etc");
                if !name.starts_with(".wifi-") {
                    return self.ignores.contains(&name);
                }
                // It is there, for its owner alone, and no file has its name yet.
                let dir = self.at("target").join(PROFILES);
                assert_eq!(dir.join(name).metadata().unwrap().mode() & 0o7777, 0o600);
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
            assert_eq!(self.carry().0, failed(1), "{what}");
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
        w.whole("NetworkManager has no answer, the file has it", "Home Net.psk");

        for uuid in ["", "u3 u4", "../u3"] {
            w.profile(&wifi(uuid));
            w.not("the profile has no uuid, or none that is one");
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

    #[test]
    fn only_what_the_repository_of_etc_ignores_is_written() {
        let mut w = World::new("ignored");
        w.write(&format!("medium/{PROFILES}/old"), &profile("u4", "802-11-wireless", "wifi-security", "wpa-psk"));
        w.write(&format!("medium/{TIMES}"), "[timestamps]\nu1=1\nu3=1798000001\nu4=1798000002\n");
        // Neither of these is a network of its own.
        w.write(&format!("medium/{PROFILES}/cable"), &profile("u1", "ethernet", "proxy", ""));
        w.write(&format!("medium/{PROFILES}/.hidden"), &wifi("u3"));
        symlink(HOME, w.at("medium").join(PROFILES).join("link.nmconnection")).unwrap();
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
                FAILS.set(Some((step, dir)));
                w.fails(&format!("{step:?} in {dir}"));
            }
        }
        FAILS.set(None);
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
    fn without_an_answer_of_git_nothing_counts_as_ignored() {
        // The disk has no git, and who is not root cannot even go there.
        let w = World::new("git");
        assert!(!ignored(&w.at("target"), OsStr::new("NetworkManager/system-connections/x")));
    }

    #[test]
    fn a_wrong_call_does_nothing() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        for args in [&[][..], &["carry"], &["join"], &["carry", "a", "b"], &["other", "x"]] {
            assert_eq!(run(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), &mut out, &mut err), 64);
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
            let (["--ask", "device", "wifi", "connect", "Net 1"], rest) = args.split_at(5) else { panic!("{args:?}") };
            let name = match rest {
                [] => None,
                ["name", name] => Some(*name),
                _ => panic!("{args:?}"),
            };
            meanwhile(&mut all.borrow_mut(), name)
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
        assert_eq!(join("Net 1", None, &mut |_| panic!(), &mut |args| args.len() == 5), JOINED);
    }
}
