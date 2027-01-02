//! `rang vault` (T09.15, D09.16): the secrets of the person, one encrypted file for each, in a
//! git repository. The files are those of `passage`, which reads them with a copy of the key.
//!
//! This is a program of the account and has no more rights than any other. It encrypts, with the
//! public half of the key that root keeps, writes the files and runs git. The key is with
//! `os-privd` (`vaultd`), which asks the person before it decrypts anything.
//!
//! Nothing is lost: an entry is replaced or removed only when git has it as it is on the disk
//! (`Vault::committed`), a new one never takes the place of anything (`Vault::put`), a file that was
//! written and not committed is committed by the next command (`Vault::settle`), and of an entry
//! changed on two machines both stay (`Vault::merge`).
//! What a remote sends is only files: no link in it is followed (`Vault::path`), and nothing it says
//! about how git should treat them is obeyed (`Vault::own`).
//! The key becomes the key of this machine after its copy was read back from the medium (`copy`).
use crate::vaultd::{public_at, ENTRY, KEEP, WIFI_SAVE};
use crate::{agent::json_string, privcmd, privd, sub};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const HELP: &str = "\
usage: rang vault [--json] <command>
  init <copy>      make the key, and write a copy of it to the file <copy>; without a
                   file: an empty vault for the key that is there
  import <copy>    take the key of another machine from its copy
  export <copy>    write one more copy of the key, with a passphrase of its own
  add <name>       keep a secret: typed twice, or read from a file or a pipe
  show <name>      print a secret, after a question on console 12 (Ctrl+Alt+F12)
  copy <name>      its first line in the clipboard of the desktop for 45 s, after the same
                   question
  rm <name>        remove an entry; git keeps what it was
  list             the names of the entries
  sync             bring in what other machines did, and send what this one did
  wifi-save [<network>]  keep the Wi-Fi networks saved here, or that one
  wifi-load [<network>]  give the networks in the vault, or that one, to NetworkManager
  git <operation>  the credential helper: git config --global credential.helper '!rang vault git'
--replace     (add, wifi-save) put the new secret in the place of the old one
--pipe        (show) the output is a file or another program
--briefly     (show) take it off the screen again at a key, or after 45 s
--same-disk   (init, export) the copy may be on the disk of this machine
The vault is ~/.passage/store, a git repository; rang remote set vault says where
its remote is.
Exit status: 0 done; 1 failed; 2 usage error; 3 denied or no answer.
";
pub const MAN: &str = "\
.SH VAULT
\\fBrang vault\\fR keeps passwords, tokens and small files (64 KiB), each in an encrypted file of its own, in the
git repository ~/.passage/store. The files are those of \\fBpassage\\fR(1): with a copy of the key and its
passphrase, passage reads them on any system.
.PP
The key belongs to root. \\fBadd\\fR, \\fBrm\\fR, \\fBlist\\fR and \\fBsync\\fR do not need it and ask nothing. \\fBshow\\fR
and \\fBcopy\\fR ask on console 12, as \\fBrang priv\\fR does, and name the entry; no answer holds for a second time.
.PP
\\fBcopy\\fR puts the first line of the secret, which is the password by the custom of passage, in the clipboard of the desktop, and
takes it out after 45 seconds, or earlier when the command is ended (Ctrl+C) or its terminal is closed. What was copied after it stays. Started
from the launcher, it says in a notification that the line is there. For these seconds every program of the desktop session can read it there. \\fBshow \\-\\-briefly\\fR is for a console, which has no clipboard: the secret is on a
screen of its own until a key is pressed, for 45 seconds at most.
.PP
\\fBinit\\fR makes the key, and a passphrase. The passphrase is shown on console 12, once, to be written on paper and typed
back; the copy of the key goes to the file that is named, on a medium that is not the disk of
this machine, and is read back from it. Before that there is no vault. Look that the file is there before the stick is put away:
a program that asks in the place of \\fBrang vault\\fR can leave you without it, and \\fBrang vault export\\fR makes another one as long as
this machine has the key. \\fBWith the disk, or the key, and without that copy
and its passphrase every secret is lost\\fR: nobody can open them. Mount a USB stick first, with
\\fBdoas mount\\fR; it has to be yours to write to. Without a stick, \\-\\-same\\-disk lets the copy be on the disk, where it is of no use
when the disk fails: carry it away. As long as it is there, \\fBrang vault\\fR says so.
.PP
The copy reads: PASSAGE_IDENTITIES_FILE=\\fIcopy\\fR passage show \\fIname\\fR, with age 1.3 or newer. passage shows a last line,
\\(lqvault\\-entry: \\fIname\\fR\\(rq, which rang vault leaves out: a secret that is a whole file has to lose this line, and the
line end before it.
.PP
Another machine: \\fBrang vault import\\fR \\fIcopy\\fR, then \\fBrang remote set vault\\fR \\fIaddress\\fR, as on the first machine, and
\\fBrang remote pull vault\\fR. \\fBsync\\fR is \\fBrang remote push vault\\fR (see REMOTE). It never forces anything: an
entry that was changed on both machines keeps its name here, and the other one stays beside it as \\fIname\\fR.\\fIcommit\\fR.
.PP
\\fBgit\\fR gets its logins from the vault after \\(lqgit config \\-\\-global credential.helper '!rang vault git'\\(rq. The entry
\\fBgit/\\fIhost\\fR is the one for https://\\fIhost\\fR, with the port if the address has one: the password or token is
its first line, the user a line \\(lqlogin: \\fIname\\fR\\(rq below it, if the address does not say who. Each time console 12 asks, with the host. After a no
git stops, and does not ask in the terminal. For any other host, and for an address without encryption, the vault has no answer and git goes on
without it. It takes git 2.46 or newer.
.PP
\\fBwifi\\-save\\fR keeps the networks that have one passphrase as wifi/\\fInetwork\\fR; it asks nothing, since root encrypts them.
\\fBwifi\\-load\\fR gives them back, on this machine or another one, after a question that says of each network whether it is new and
whether a passphrase saved here is replaced. A network with a login of its own (802.1X) is not kept.
.PP
Who sees the repository reads the names of the entries, how many there are and when they changed. Git keeps every
old version: \\fBrm\\fR takes nothing back. A secret that was printed is with the program that asked, and a program of the account
can read what is typed or shown in its terminals, or remove the vault; the key it cannot read.
If somebody else has the key, change every secret that was ever in the vault, and then make a new one: move ~/.passage away,
remove secrets/vault.key in the directory of the product in /etc, and vault.pub in that in /var/lib, as root, and start with \\fBinit\\fR.
";

pub(crate) type Fail = (u8, String);
pub(crate) fn no<T>(s: impl Into<String>) -> Result<T, Fail> {
    Err((1, s.into()))
}
pub(crate) fn at(path: &Path) -> impl Fn(io::Error) -> Fail + '_ {
    move |e| (1, format!("{}: {e}", path.display()))
}

/// How long a secret is in the clipboard, or on a screen it is taken off again.
const BRIEFLY: Duration = Duration::from_secs(45);
/// `wl-copy` does not say that it has the clipboard, but one that cannot have it ends at once.
const TAKEN: Duration = Duration::from_millis(300);
/// The commands that also do without the word that follows.
const OPTIONAL: &[&str] = &["init", "wifi-save", "wifi-load"];
/// The commands: how many words follow, and the flag there is.
const COMMANDS: &[(&str, usize, &str)] = &[
    ("init", 1, "--same-disk"),
    ("export", 1, "--same-disk"),
    ("import", 1, ""),
    ("add", 1, "--replace"),
    ("show", 1, "--pipe --briefly"),
    ("copy", 1, ""),
    ("rm", 1, ""),
    ("list", 0, ""),
    ("sync", 0, ""),
    ("wifi-save", 1, "--replace"),
    ("wifi-load", 1, ""),
    ("git", 1, ""),
];

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (mut flags, words): (Vec<&str>, Vec<&str>) = args.iter().map(String::as_str).partition(|a| a.starts_with("--"));
    if flags.contains(&"--help") {
        let _ = write!(out, "{HELP}");
        return 0;
    }
    let json = flags.contains(&"--json");
    flags.retain(|f| *f != "--json");
    let command = COMMANDS.iter().find(|c| words.first() == Some(&c.0) && (words.len() == c.1 + 1 || words.len() == 1 && OPTIONAL.contains(&c.0)));
    let Some((command, _, _)) = command.filter(|c| flags.iter().all(|f| c.2.split(' ').any(|known| known == *f)) && !(json && ["show", "git"].contains(&c.0))) else {
        let _ = write!(err, "{HELP}");
        return 2;
    };
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        let _ = writeln!(err, "rang vault: HOME is not set");
        return 1;
    };
    let vault = Vault::of(Path::new(&home));
    let (word, flag) = (words.get(1).copied().unwrap_or(""), !flags.is_empty());
    let done = match *command {
        "init" => vault.init(word, flag, err),
        "export" => vault.copy("vault-export", word, flag, err).map(|_| format!("a copy of the key is in {word}")),
        "import" => vault.import(word, err),
        "add" => vault.add(word, flag),
        "show" => vault.show(word, &flags, out, err).map(|()| String::new()),
        "copy" => vault.to_clipboard(word, err),
        "rm" => vault.rm(word),
        "wifi-save" => vault.wifi_save(words.get(1).copied(), flag, err),
        "wifi-load" => vault.wifi_load(words.get(1).copied(), err),
        "git" => vault.git_login(word, out, err).map(|()| String::new()),
        "list" => vault.list().map(|names| names.join("\n")),
        _ => vault.sync(),
    };
    vault.remind(err);
    let (code, said) = done.map_or_else(|e| e, |said| (0, said));
    if json {
        let _ = writeln!(out, "{{\"verb\":{},\"exit\":{code},\"message\":{}}}", json_string(command), json_string(&said));
    } else if code == 0 && !said.is_empty() {
        let _ = writeln!(out, "{said}");
    } else if !said.is_empty() {
        let _ = writeln!(err, "rang vault: {said}");
    }
    code
}

/// What the last line of an entry starts with: the name it was kept under. A file of the vault can
/// be copied over another one by any program of the account; what is inside cannot be changed.
const NAME_LINE: &str = "\nvault-entry: ";

/// What an entry holds, decrypted: the secret, and the name it says it has.
pub fn split(entry: &[u8]) -> (&[u8], Option<&str>) {
    let found = entry.windows(NAME_LINE.len()).rposition(|w| w == NAME_LINE.as_bytes());
    let name = |n: usize| std::str::from_utf8(&entry[n + NAME_LINE.len()..]).ok()?.strip_suffix('\n').filter(|s| !s.contains('\n'));
    found.and_then(|n| Some((&entry[..n], Some(name(n)?)))).unwrap_or((entry, None))
}

/// What an entry holds before it is encrypted.
pub fn named(secret: &[u8], name: &str) -> Vec<u8> {
    [secret, format!("{NAME_LINE}{name}\n").as_bytes()].concat()
}

/// Several entries in one message: the length of each, and its bytes.
pub fn pack(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.iter().flat_map(|p| [&(p.len() as u32).to_be_bytes(), p.as_slice()].concat()).collect()
}
pub fn unpack(mut bytes: &[u8]) -> Option<Vec<&[u8]>> {
    let mut parts = Vec::new();
    while !bytes.is_empty() {
        let (len, rest) = bytes.split_first_chunk::<4>()?;
        let (part, rest) = rest.split_at_checked(u32::from_be_bytes(*len) as usize)?;
        parts.push(part);
        bytes = rest;
    }
    Some(parts)
}

/// The names and the entries in an answer of the daemon, all of them or none.
fn entries(answer: &[u8]) -> Result<Vec<(&[u8], &[u8])>, Fail> {
    let parts = unpack(answer).filter(|p| p.len() % 2 == 0).ok_or_else(|| (1, "the answer was cut: nothing of it is kept, ask again".to_string()))?;
    Ok(parts.chunks_exact(2).map(|p| (p[0], p[1])).collect())
}

/// The entry of a Wi-Fi network: its name, unless that cannot be the name of a file.
pub fn wifi_name(ssid: &str) -> String {
    let name = format!("wifi/{}", ssid.replace('/', "_"));
    if file(&name).is_ok() { name } else { format!("wifi/_{}_", ssid.replace('/', "_")) }
}

fn base64(bytes: &[u8]) -> String {
    const OF: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let group = |c: &[u8]| {
        let n = c.iter().chain([&0, &0]).take(3).fold(0, |n, b| n << 8 | usize::from(*b));
        (0..4).map(|i| if i <= c.len() { char::from(OF[n >> (18 - 6 * i) & 63]) } else { '=' }).collect::<String>()
    };
    bytes.chunks(3).map(group).collect()
}

/// The file of an entry, below the store.
fn file(name: &str) -> Result<PathBuf, Fail> {
    let fine = |part: &str| !part.is_empty() && !part.starts_with(['.', '-']) && !part.ends_with(".age");
    if name.len() > 200 || name.chars().any(char::is_control) || !name.split('/').all(fine) {
        return Err((2, "a name is words with / between them; no word starts with . or -, or ends in .age".into()));
    }
    Ok(format!("{name}.age").into())
}

/// A name from the repository, for the terminal: one that could steer it is written out.
fn shown(name: &str) -> String {
    if name.chars().any(char::is_control) { privd::quote(name) } else { name.into() }
}

pub(crate) struct Vault {
    store: PathBuf,
    /// The public half of the key of this machine.
    public: PathBuf,
}

impl Vault {
    pub(crate) fn of(home: &Path) -> Vault {
        Vault { store: home.join(".passage/store"), public: public_at(Path::new("/")) }
    }

    /// An empty vault, on a machine that has a key and no vault (`rang remote set vault`).
    pub(crate) fn for_the_key(&self) -> Result<(), Fail> {
        self.key()?;
        self.init("", false, &mut Vec::new()).map(drop)
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>, Fail> {
        let mut c = Command::new("git");
        c.arg("-C").arg(&self.store).args(["-c", "user.name=rang vault", "-c", "user.email=vault@localhost", "-c", "commit.gpgsign=false"]);
        c.args(["-c", "core.excludesFile=/dev/null", "-c", "merge.renames=false", "-c", "merge.ff=true", "-c", "gc.auto=0", "-c", "rerere.enabled=false", "-c", "submodule.recurse=false"]).args(args);
        c.env("GIT_LITERAL_PATHSPECS", "1").env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE");
        let done = c.output().map_err(|e| (1, format!("git: {e}")))?;
        if done.status.success() { Ok(done.stdout) } else { no(format!("git {}: {}", args[0], String::from_utf8_lossy(&done.stderr).trim())) }
    }

    /// A line git prints.
    fn word(&self, args: &[&str]) -> Result<String, Fail> {
        self.git(args).map(|out| String::from_utf8_lossy(&out).trim().to_string())
    }

    /// The place of a file of the vault. No part of the way is a link: a remote can hold one, to any
    /// file of the home.
    fn path(&self, file: &Path) -> Result<PathBuf, Fail> {
        let mut path = self.store.clone();
        for part in file {
            path.push(part);
            if path.is_symlink() {
                return no(format!("{} is a link, which is never followed: remove it", path.display()));
            }
        }
        Ok(path)
    }

    /// Git leaves every byte of the files as it is, and merges none of them, whatever the settings
    /// of the person or a .gitattributes from the remote say. A clone has changed them already where
    /// those said so: a file that is what git made of the committed one is put right.
    fn own(&self) -> Result<(), Fail> {
        const RULES: &str = "* -text -merge -filter -ident !working-tree-encoding\n";
        if !self.store.join(".git").is_dir() {
            return no(if self.public.exists() { "there is a key and no vault: rang remote set vault <address>, then rang remote pull vault; or rang vault init for a new one" } else { "there is no vault: rang vault init, or rang vault import" });
        }
        let info = self.store.join(".git/info");
        if std::fs::read_to_string(info.join("attributes")).is_ok_and(|now| now == RULES) {
            return Ok(());
        }
        for file in self.paths(&["ls-files", "-z"])? {
            let Some(now) = self.path(Path::new(&file)).ok().and_then(|path| std::fs::read(path).ok()) else { continue };
            let of = format!(":{file}");
            let kept = self.git(&["cat-file", "blob", &of])?;
            // As the .gitattributes of the commit says: the one on the disk was changed by itself too.
            if now != kept && self.git(&["--attr-source=HEAD", "cat-file", "--filters", &of]).is_ok_and(|made| made == now) {
                self.put(Path::new(&file), &kept, true)?;
            }
        }
        std::fs::create_dir_all(&info).and_then(|()| std::fs::write(info.join("attributes"), RULES)).map_err(at(&info))
    }

    /// The repository, with nothing left over from a command that was stopped.
    fn ready(&self) -> Result<(), Fail> {
        self.own()?;
        if self.store.join(".git/MERGE_HEAD").exists() {
            self.git(&["merge", "--abort"])?;
        }
        self.settle("what was not committed")
    }

    /// The files git names, each once: entries, and whom they are encrypted for. Nothing else in the
    /// vault is of any concern here, and nothing else is ever committed, a file in clear least of all.
    fn paths(&self, args: &[&str]) -> Result<Vec<String>, Fail> {
        let out = self.git(args)?;
        let mut paths: Vec<String> = String::from_utf8_lossy(&out).split('\0').filter(|p| p.ends_with(".age") || *p == RECIPIENTS).map(str::to_string).collect();
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    /// Commits what differs from the last commit, also what a .gitignore would leave out.
    fn settle(&self, message: &str) -> Result<(), Fail> {
        let add = self.paths(&["ls-files", "-z", "-o", "-m", "-d"])?;
        if !add.is_empty() {
            self.git(&[vec!["add", "-A", "-f", "--"], add.iter().map(String::as_str).collect()].concat())?;
        }
        let paths = self.paths(&["diff", "--cached", "--name-only", "--no-renames", "-z"])?;
        if paths.is_empty() {
            return Ok(());
        }
        self.git(&[vec!["commit", "-q", "-m", message, "--"], paths.iter().map(String::as_str).collect()].concat()).map(drop)
    }

    /// An error unless the last commit has this file as it is on the disk.
    fn committed(&self, file: &Path) -> Result<(), Fail> {
        let path = self.path(file)?;
        if self.git(&["cat-file", "blob", &format!("HEAD:{}", file.display())])? == std::fs::read(&path).map_err(at(&path))? {
            return Ok(());
        }
        no(format!("git does not have {} as it is on the disk; nothing was changed", path.display()))
    }

    /// Makes `file`, on the disk when this returns. Until then it is in .git, where a remote can put
    /// nothing. Only `over`, for a caller that knows that git has what is there, does it take the
    /// place of something.
    fn put(&self, file: &Path, bytes: &[u8], over: bool) -> Result<(), Fail> {
        let path = self.path(file)?;
        let dir = path.parent().unwrap_or(&self.store);
        let new = self.store.join(format!(".git/vault.new.{}", std::process::id()));
        let write = || {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
            let _ = std::fs::remove_file(&new);
            let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
            f.write_all(bytes)?;
            f.sync_all()?;
            if over {
                std::fs::rename(&new, &path)?;
            } else {
                // Unlike a rename, a link does not take the place of a file.
                let made = std::fs::hard_link(&new, &path);
                std::fs::remove_file(&new).and(made)?;
            }
            File::open(dir)?.sync_all()
        };
        write().map_err(at(&path))
    }

    /// The public half of the key of this machine. It is root's: the one in the vault, which
    /// `passage` uses, could be anybody's.
    fn key(&self) -> Result<String, Fail> {
        std::fs::read_to_string(&self.public).or_else(|_| no("this machine has no key of a vault: rang vault init, or rang vault import"))
    }

    /// An error if the vault is not for the key of this machine.
    fn ours(&self) -> Result<(), Fail> {
        let Ok(of) = std::fs::read_to_string(self.store.join(RECIPIENTS)) else { return Ok(()) };
        if of.trim() == self.key()?.trim() {
            return Ok(());
        }
        no("CAREFUL: .age-recipients in the vault is not the key of this machine. passage would encrypt for somebody else; look at git log -p .age-recipients")
    }

    fn init(&self, to: &str, same_disk: bool, err: &mut dyn Write) -> Result<String, Fail> {
        let mut said = Vec::new();
        // After a power cut there can be a key without its public half, and the other way round when
        // root took a key away: the daemon looks, and puts that right.
        match ask(&[KEEP, ""], Some(b""), &mut said) {
            Err((code, e)) if !e.is_empty() && !self.public.exists() => return Err((code, e)),
            _ => {}
        }
        let has_key = self.public.exists();
        if has_key && self.store.join(".git").exists() {
            return no("there is a vault already: rang vault export makes another copy of its key");
        }
        if !has_key {
            if to.is_empty() {
                return no(String::from_utf8_lossy(&said).replace("rang vault: ", "").trim());
            }
            if self.store.exists() {
                return no(format!("{} is there, for a key this machine does not have: rang vault import", self.store.display()));
            }
            let copy = self.copy("vault-init", to, same_disk, err)?;
            // Also when there is a key now: it can be the one of another init, or of an import.
            ask(&[KEEP, ""], Some(&copy), err).map_err(|(code, e)| (code, format!("{e}\nDO NOT RELY ON {to}: it can be the copy of nothing. rang vault init, without a file, looks whether there is a key; if there is, rang vault export makes a copy of it").trim_start().into()))?;
        }
        DirBuilder::new().recursive(true).mode(0o700).create(&self.store).map_err(at(&self.store))?;
        self.git(&["init", "-q", "-b", BRANCH])?;
        self.own()?;
        self.settle("what was there")?;
        self.put(Path::new(RECIPIENTS), self.key()?.as_bytes(), true)?;
        self.settle("a new vault")?;
        let unused = if to.is_empty() { "" } else { ". No copy of it was written: rang vault export" };
        Ok(if has_key { format!("the vault is there; the key was{unused}") } else { format!("the vault is there. {to} is the copy of its key: keep it and the paper with the passphrase in two places, neither of them this machine") })
    }

    /// Has a copy of the key made and writes it to `to`. Returns what was read back.
    fn copy(&self, verb: &str, to: &str, same_disk: bool, err: &mut dyn Write) -> Result<Vec<u8>, Fail> {
        let path = std::path::absolute(to).map_err(at(Path::new(to)))?;
        let dir = path.parent().unwrap_or(Path::new("/"));
        let of = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).map_err(at(p));
        // An empty file is taken over: a command that was stopped at the question leaves one.
        if path.symlink_metadata().is_ok_and(|m| !m.is_file() || m.len() > 0) {
            return no(format!("{to} is there already"));
        }
        if in_memory(&std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default(), of(dir)?) {
            return no(format!("{to} would be in memory, and gone when the machine is turned off"));
        }
        let here = of(dir)? == of(Path::new("/"))?;
        if here && !same_disk {
            return no(format!("{to} would be on the disk of this machine, and lost with it. Mount a USB stick (doas mount), or use --same-disk and carry the copy away"));
        }
        // Before the person writes a passphrase down for nothing.
        let mut f = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(&path).map_err(at(&path))?;
        // Another command with this file: what it writes is neither written over nor removed below.
        alone(f.try_lock(), &path)?;
        if f.metadata().map_err(at(&path))?.len() > 0 {
            return no(format!("{to} is there already"));
        }
        let shown = path.to_string_lossy();
        let mut parts = vec![verb, "", &shown];
        parts.extend(here.then_some("same-disk"));
        let written = ask(&parts, Some(b""), err).and_then(|copy| {
            f.write_all(&copy).and_then(|()| f.sync_all()).map_err(at(&path))?;
            let _ = File::open(dir).and_then(|d| d.sync_all()); // not every filesystem has that
            if read_back(&path).map_err(at(&path))? == copy { Ok(copy) } else { no(format!("{to} does not hold what was written to it: the medium is bad")) }
        });
        if written.is_err() {
            let _ = std::fs::remove_file(&path);
        } else if here {
            let _ = DirBuilder::new().recursive(true).mode(0o700).create(self.store.with_file_name("")).and_then(|()| std::fs::write(self.store.with_file_name("copy-on-this-disk"), &*shown));
        }
        written
    }

    /// Says that a copy is still on the disk it is to survive, as long as it is.
    fn remind(&self, err: &mut dyn Write) {
        let note = self.store.with_file_name("copy-on-this-disk");
        let Ok(path) = std::fs::read_to_string(&note) else { return };
        if Path::new(&path).exists() {
            let _ = writeln!(err, "rang vault: the copy of the key is still on the disk of this machine, and lost with it: carry {path} away");
        } else {
            let _ = std::fs::remove_file(note);
        }
    }

    fn import(&self, from: &str, err: &mut dyn Write) -> Result<String, Fail> {
        ask(&["vault-import", ""], Some(&read(File::open(from), Path::new(from))?), err)?;
        Ok(if self.store.exists() { "the key is there".into() } else { "the key is there. Next: rang remote set vault <address> and rang remote pull vault; or rang vault init for an empty vault".into() })
    }

    fn add(&self, name: &str, replace: bool) -> Result<String, Fail> {
        let file = file(name)?;
        self.ready()?;
        self.ours()?;
        let there = self.path(&file)?.exists();
        if there && !replace {
            return no(format!("there is an entry {name} already; --replace puts the new secret in its place"));
        }
        let entry = named(&secret()?, name);
        let mut age = Command::new("age");
        age.args(["-e", "-R"]).arg(&self.public);
        let Some((true, bytes)) = sub::capture_fed(&mut age, Some(entry), ENTRY, Duration::from_secs(60)) else { return no("age did not encrypt it; nothing was kept") };
        if bytes.len() > ENTRY {
            return no(format!("too long: an entry has at most {ENTRY} bytes, encrypted; nothing was kept"));
        }
        if there {
            self.committed(&file)?;
        }
        self.put(&file, &bytes, there)?;
        self.settle(&format!("{} {name}", if there { "replace" } else { "add" }))?;
        self.committed(&file)?;
        Ok(format!("{name} is kept{}", if there { "; git has the old one" } else { "" }))
    }

    /// A secret, after the question.
    fn asked(&self, name: &str, err: &mut dyn Write) -> Result<Vec<u8>, Fail> {
        self.own()?;
        let path = self.path(&file(name)?)?;
        let entry = read(File::open(&path), &path)?;
        let entry = ask(&["vault-show", "", name], Some(&entry), err)?;
        Ok(split(&entry).0.to_vec())
    }

    fn show(&self, name: &str, flags: &[&str], out: &mut dyn Write, err: &mut dyn Write) -> Result<(), Fail> {
        let terminal = io::stdout().is_terminal();
        if flags.contains(&"--briefly") {
            if !terminal || !io::stdin().is_terminal() || std::env::var("TERM").map_or(true, |t| t.is_empty() || t == "dumb") {
                return Err((2, "this is no terminal that can take the secret off its screen again: rang vault show, without --briefly".into()));
            }
            let tty = io::stdin().as_fd().try_clone_to_owned().map_err(|e| (1, e.to_string()))?;
            return briefly(&tty.into(), &self.asked(name, err)?, out);
        }
        if !terminal && !flags.contains(&"--pipe") {
            return Err((2, "the output is no terminal: the secret would be in a file or with another program. --pipe if that is meant".into()));
        }
        let secret = self.asked(name, err)?;
        let end: &[u8] = if terminal && !secret.ends_with(b"\n") { b"\n" } else { b"" };
        out.write_all(&secret).and_then(|()| out.write_all(end)).and_then(|()| out.flush()).map_err(|e| (1, e.to_string()))
    }

    /// The first line of a secret, in the clipboard for `BRIEFLY`.
    fn to_clipboard(&self, name: &str, err: &mut dyn Write) -> Result<String, Fail> {
        let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        let (Some(_), Some(dir)) = (set("WAYLAND_DISPLAY"), set("XDG_RUNTIME_DIR")) else {
            return no("there is no clipboard here, outside the desktop: rang vault show");
        };
        let (seen, mut said) = (io::stderr().is_terminal(), Vec::new());
        let secret = self.asked(name, if seen { &mut *err } else { &mut said });
        let _ = err.write_all(&said);
        let done = secret.and_then(|secret| first_line_held(&secret, name, &dir, !seen, err));
        if let (Err((_, why)), false) = (&done, seen) {
            on_the_desktop(&format!("{}{why}", String::from_utf8_lossy(&said)));
        }
        done
    }

    fn rm(&self, name: &str) -> Result<String, Fail> {
        let file = file(name)?;
        self.ready()?;
        self.committed(&file)?;
        let path = self.path(&file)?;
        std::fs::remove_file(&path).map_err(at(&path))?;
        self.settle(&format!("remove {name}"))?;
        Ok(format!("{name} is removed; git has what it was"))
    }

    /// The networks this machine has, or one. `os-privd` reads and encrypts them.
    fn wifi_save(&self, only: Option<&str>, replace: bool, err: &mut dyn Write) -> Result<String, Fail> {
        self.ready()?;
        self.ours()?;
        let mut parts = vec![WIFI_SAVE, ""];
        parts.extend(only);
        let (mut got, mut said) = (Vec::new(), Vec::new());
        let mut code = privcmd::talk(&parts, Some(b""), &mut |kind, bytes| if kind == privd::OUT { got.extend_from_slice(bytes) } else { drop(writeln!(err, "rang vault: {}", String::from_utf8_lossy(bytes))) }).map_err(|e| (1, e))?;
        for (name, entry) in entries(&got)? {
            let name = String::from_utf8_lossy(name);
            let file = file(&name)?;
            let there = self.path(&file)?.exists();
            if there && !replace {
                code = 1;
                said.push(format!("{} is there already and stays as it is; --replace puts what is saved here in its place", shown(&name)));
                continue;
            }
            if there {
                self.committed(&file)?;
            }
            self.put(&file, entry, there)?;
            self.settle(&format!("{} {name}", if there { "replace" } else { "add" }))?;
            said.push(format!("{} is kept{}", shown(&name), if there { "; git has the old one" } else { "" }));
        }
        if code == 0 { Ok(said.join("\n")) } else { Err((code, said.join("\n"))) }
    }

    /// The networks in the vault, or one, to NetworkManager.
    fn wifi_load(&self, only: Option<&str>, err: &mut dyn Write) -> Result<String, Fail> {
        self.own()?;
        let all = self.list()?;
        let names: Vec<String> = match only {
            None => all.into_iter().filter(|n| n.starts_with("wifi/")).collect(),
            Some(one) => vec![Some(format!("wifi/{one}")).filter(|n| all.contains(n)).unwrap_or_else(|| wifi_name(one))],
        };
        if names.is_empty() {
            return no("there is no Wi-Fi network in the vault: rang vault wifi-save keeps those of a machine");
        }
        let mut said = String::new();
        // So many fit into a question on a small console.
        for (n, names) in names.chunks(6).enumerate() {
            let entries: Vec<Vec<u8>> = names.iter().map(|n| self.path(&file(n)?).and_then(|p| read(File::open(&p), &p))).collect::<Result<_, _>>()?;
            let parts: Vec<&str> = ["vault-wifi-load", ""].into_iter().chain(names.iter().map(String::as_str)).collect();
            let got = ask(&parts, Some(&pack(&entries)), err).inspect_err(|_| if n > 0 {
                let _ = writeln!(err, "rang vault: the networks of the {n} question(s) before this one are done");
            })?;
            said += &String::from_utf8_lossy(&got);
        }
        Ok(if said.is_empty() { "NetworkManager has them".into() } else { said })
    }

    /// The credential helper of git: `git help credential-helpers` has the protocol. Where the vault
    /// has nothing to say it says nothing, and git goes on. Where it has an entry and does not give
    /// it, `quit` ends git: after a mere failure git would ask in the terminal.
    fn git_login(&self, operation: &str, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), Fail> {
        let mut asked = Vec::new();
        io::stdin().take(ENTRY as u64).read_to_end(&mut asked).map_err(|e| (1, e.to_string()))?;
        let asked = String::from_utf8_lossy(&asked);
        let Some(host) = self.git_host(&asked, err) else { return Ok(()) };
        match operation {
            "get" => {
                let login = self.git_entry(&host, &asked, err);
                let said = login.as_deref().unwrap_or("quit=1\n");
                out.write_all(said.as_bytes()).and_then(|()| out.flush()).map_err(|e| (1, e.to_string()))?;
                login.map(drop)
            }
            // `store`: git has a login that worked. Nothing is ever kept without being told.
            "erase" => no(format!("https://{host} has refused a login. If it was git/{host}: rang vault add --replace git/{host}")),
            _ => Ok(()),
        }
    }

    /// The host git asks about, if it is one with an entry.
    fn git_host(&self, asked: &str, err: &mut dyn Write) -> Option<String> {
        let host = asked.lines().find_map(|l| l.strip_prefix("host="))?.to_lowercase();
        self.store.join(file(&format!("git/{host}")).ok()?).symlink_metadata().ok()?;
        if asked.lines().any(|l| l == "protocol=https") {
            return Some(host);
        }
        let _ = writeln!(err, "rang vault: git/{host} is for https://{host} only, and this address is not encrypted");
        None
    }

    fn git_entry(&self, host: &str, asked: &str, err: &mut dyn Write) -> Result<String, Fail> {
        // Of a user and a password git tells every other helper, and the one called `store` writes
        // them to a file, in clear. Of this form it does not: `ephemeral` is part of it.
        if !asked.lines().any(|l| l == "capability[]=authtype") {
            return no("this git is older than 2.46 and could give the login to other helpers: it gets none");
        }
        self.own()?;
        let path = self.path(&file(&format!("git/{host}"))?)?;
        let entry = ask(&["vault-git", "", host], Some(&read(File::open(&path), &path)?), err)?;
        let secret = std::str::from_utf8(split(&entry).0).map_err(|_| (1, format!("git/{host} is no text")))?;
        let user = asked.lines().find_map(|l| l.strip_prefix("username=")).or_else(|| secret.lines().skip(1).find_map(|l| l.strip_prefix("login: ")));
        let login = base64(format!("{}:{}", user.unwrap_or("git"), secret.lines().next().unwrap_or("")).as_bytes());
        Ok(format!("capability[]=authtype\nauthtype=Basic\ncredential={login}\nephemeral=1\n"))
    }

    fn list(&self) -> Result<Vec<String>, Fail> {
        let files = self.paths(&["ls-files", "-z", "-c", "-o"])?;
        let mut names: Vec<String> = files.iter().filter(|p| self.store.join(p).exists()).filter_map(|p| p.strip_suffix(".age").map(shown)).collect();
        names.sort();
        Ok(names)
    }

    fn sync(&self) -> Result<String, Fail> {
        self.exchange(true)
    }

    /// Brings in what the remote has, and with `send` sends it what is here (`rang remote pull` and
    /// `push`).
    pub(crate) fn exchange(&self, send: bool) -> Result<String, Fail> {
        self.ready()?;
        let Ok(url) = self.word(&["remote", "get-url", "--push", "--all", "origin"]) else {
            return no("the vault has no remote: rang remote set vault <address>");
        };
        if send {
            crate::remote::may_send("vault", &url)?;
        }
        let mut said = Vec::new();
        let mut last = Ok(());
        // Again when another machine was faster.
        for _ in 0..3 {
            last = self.git(&["fetch", "-q", "origin"]).map(drop);
            let theirs = format!("refs/remotes/origin/{BRANCH}");
            if last.is_ok() && self.git(&["rev-parse", "-q", "--verify", &theirs]).is_ok() {
                last = self.merge(&theirs, &mut said);
            }
            if last.is_err() || !send {
                break;
            }
            last = self.git(&["push", "-q", "origin", &format!("HEAD:refs/heads/{BRANCH}")]).map(drop);
            if last.is_ok() {
                break;
            }
        }
        if let Err((_, e)) = self.ours() {
            said.push(e);
        }
        if let Err((code, e)) = last {
            said.push(e);
            return Err((code, said.join("\n")));
        }
        said.push(if send { "the vault here and its remote are the same" } else { "all of the remote is here" }.into());
        Ok(said.join("\n"))
    }

    /// Whether nothing has this name: on the disk, in the index, here or on the other side.
    fn free(&self, file: &str) -> Result<bool, Fail> {
        let known = |of: &str| self.git(&["cat-file", "-e", &format!("{of}:{file}")]).is_ok();
        Ok(self.store.join(file).symlink_metadata().is_err() && self.git(&["ls-files", "-z", "--", file])?.is_empty() && !known("HEAD") && !known("MERGE_HEAD"))
    }

    /// Brings `theirs` in. What was changed on both sides cannot be merged, being encrypted: ours
    /// keeps its name, and theirs gets one of its own.
    fn merge(&self, theirs: &str, said: &mut Vec<String>) -> Result<(), Fail> {
        let before = self.word(&["rev-parse", "-q", "--verify", "HEAD"]).ok();
        if let Err(e) = self.git(&["merge", "-q", "-m", "sync", "--allow-unrelated-histories", theirs]) {
            if !self.store.join(".git/MERGE_HEAD").exists() {
                return Err(e);
            }
            let commit = self.word(&["rev-parse", "--short=10", "MERGE_HEAD"])?;
            // Each line: `<mode> <blob> <stage>\t<path>`; 2 is ours, 3 is theirs.
            let unmerged = self.git(&["ls-files", "-u", "-z"])?;
            let unmerged = String::from_utf8_lossy(&unmerged);
            let mut both: BTreeMap<&str, [Option<&str>; 4]> = BTreeMap::new();
            for (what, path) in unmerged.split('\0').filter_map(|l| l.split_once('\t')) {
                if let [_, blob, stage] = what.split(' ').collect::<Vec<_>>()[..] {
                    both.entry(path).or_default()[stage.parse::<usize>().unwrap_or(0) & 3] = Some(blob);
                }
            }
            let mut paths = Vec::new();
            for (path, [_, _, ours, their]) in both {
                let name = path.strip_suffix(".age").unwrap_or(path);
                let say = shown(name);
                if let Some(blob) = ours.or(their) {
                    // Git put there what it has; before the merge everything was committed (`ready`).
                    self.put(Path::new(path), &self.git(&["cat-file", "blob", blob])?, true)?;
                }
                if let (Some(_), Some(blob)) = (ours, their) {
                    let mut other = format!("{name}.{commit}");
                    let file = |other: &str| format!("{other}{}", &path[name.len()..]);
                    let mut n = 1;
                    while !self.free(&file(&other))? {
                        n += 1;
                        other = format!("{name}.{commit}.{n}");
                    }
                    let file = file(&other);
                    self.put(Path::new(&file), &self.git(&["cat-file", "blob", blob])?, false)?;
                    said.push(format!("{say} was changed on two machines. BOTH ARE KEPT: {say} is the one of this machine, {} the other one", shown(&other)));
                    paths.push(file);
                } else {
                    said.push(format!("{say} was removed on one machine and changed on another: it is kept"));
                }
                paths.push(path.into());
            }
            self.git(&[&["add", "-A", "-f", "--"], paths.iter().map(String::as_str).collect::<Vec<_>>().as_slice()].concat())?;
            self.git(&["commit", "-q", "-m", "sync, with entries changed on two machines"])?;
        }
        if let Some(before) = before {
            let gone = self.paths(&["diff", "--name-only", "--no-renames", "--diff-filter=D", "-z", &before, "HEAD"])?;
            let gone: Vec<String> = gone.iter().filter_map(|p| p.strip_suffix(".age").map(shown)).collect();
            if !gone.is_empty() {
                said.push(format!("{} removed on another machine (git has what they were): {}", gone.len(), gone.join(", ")));
            }
        }
        Ok(())
    }
}

/// The branch of the remote, whatever the one here is called.
const BRANCH: &str = "main";
/// For whom `passage` encrypts.
const RECIPIENTS: &str = ".age-recipients";

/// A request to `os-privd`: what it hands out, or its exit status. What it says goes to `err`.
fn ask(parts: &[&str], data: Option<&[u8]>, err: &mut dyn Write) -> Result<Vec<u8>, Fail> {
    let mut got = Vec::new();
    let code = privcmd::talk(parts, data, &mut |kind, bytes| match kind {
        privd::OUT => got.extend_from_slice(bytes),
        _ => drop(writeln!(err, "rang vault: {}", String::from_utf8_lossy(bytes))),
    });
    match code {
        Ok(0) => Ok(got),
        Ok(code) => Err((code, String::new())),
        Err(e) => no(e),
    }
}

/// An error unless this command has the lock of the file, whatever the reason.
fn alone(lock: Result<(), TryLockError>, path: &Path) -> Result<(), Fail> {
    lock.map_err(|e| match e {
        TryLockError::WouldBlock => (1, format!("{} is written by another command", path.display())),
        TryLockError::Error(e) => at(path)(e),
    })
}

/// At most what an entry may have.
fn read(from: io::Result<impl Read>, path: &Path) -> Result<Vec<u8>, Fail> {
    let mut bytes = Vec::new();
    from.and_then(|f| f.take(ENTRY as u64 + 1).read_to_end(&mut bytes)).map_err(at(path))?;
    if bytes.len() > ENTRY { no(format!("{}: more than {ENTRY} bytes", path.display())) } else { Ok(bytes) }
}

/// The file as it is on its medium: what the kernel still has of it in memory is dropped first.
fn read_back(path: &Path) -> io::Result<Vec<u8>> {
    extern "C" {
        fn posix_fadvise(fd: i32, from: i64, len: i64, advice: i32) -> i32;
    }
    let mut f = File::open(path)?;
    // SAFETY: a call with four numbers; 4 is POSIX_FADV_DONTNEED.
    unsafe { posix_fadvise(f.as_raw_fd(), 0, 0, 4) };
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Whether the filesystem `dev` is one that is only in memory.
fn in_memory(mountinfo: &str, dev: u64) -> bool {
    let number = format!("{}:{}", (dev >> 8) & 0xfff | (dev >> 32) & !0xfff, dev & 0xff | (dev >> 12) & 0xfff00);
    mountinfo.lines().filter(|l| l.split(' ').nth(2) == Some(&number)).any(|l| l.split(" - ").nth(1).is_some_and(|k| k.starts_with("tmpfs ") || k.starts_with("ramfs ")))
}

/// The first line of a secret, in the clipboard for `BRIEFLY`.
/// `tell`: nobody reads what is written here, so a notification of the desktop says it.
fn first_line_held(secret: &[u8], name: &str, runtime: &OsStr, tell: bool, err: &mut dyn Write) -> Result<String, Fail> {
    let first = secret.split(|b| *b == b'\n').next().unwrap_or_default();
    let first = first.strip_suffix(b"\r").unwrap_or(first);
    if first.is_empty() {
        return no(format!("the first line of {name} is empty: rang vault show"));
    }
    // It keeps what it is given in a file, which it removes before it gives it to anybody: in
    // memory, not on the disk.
    let mut c = Command::new("wl-copy");
    c.args(["--foreground", "--sensitive", "--type", "text/plain"]).env("TMPDIR", runtime);
    let _ = writeln!(err, "rang vault: the first line of {name} goes to the clipboard, for {} s", BRIEFLY.as_secs());
    let copied = || {
        if tell {
            let _ = Command::new("notify-send").args(["--app-name", "rang", "--", &format!("{name}: copied, for {} s", BRIEFLY.as_secs())]).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        }
    };
    Ok(if held(c, first, TAKEN, BRIEFLY, copied)? { "it is out of the clipboard again" } else { "something else was copied" }.into())
}

/// Says why there is nothing in the clipboard, over the windows: the launcher that asked is gone, and
/// Enter would seem to do nothing. A no of just now needs no words.
fn on_the_desktop(why: &str) {
    let last = why.lines().last().unwrap_or_default();
    let (why, Ok(settings)) = (last.strip_prefix("rang vault: ").unwrap_or(last), crate::theme::config_dir()) else { return };
    if why != "denied" {
        let _ = Command::new("swaynag").arg("-c").arg(settings.join("theme/swaynag.conf")).args(["-m", &format!("rang vault: {why}"), "-s", "Close"]).spawn();
    }
}

/// Has `c`, which gets `line` on its stdin, hold the clipboard. It ends by itself when something else
/// is copied, and only it is ended here: what came after it is never taken away. `copied` is called
/// once, when it has the line and is still there after `taken`. Returns whether it was there until `limit`.
fn held(mut c: Command, line: &[u8], taken: Duration, limit: Duration, copied: impl FnOnce()) -> Result<bool, Fail> {
    sub::ends_with_us(&mut c);
    let failed = |e: io::Error| (1, format!("wl-copy: {e}"));
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::null()).spawn().map_err(failed)?;
    let given = child.stdin.take().map_or(Ok(()), |mut to| to.write_all(line));
    let (start, mut copied) = (Instant::now(), Some(copied));
    while given.is_ok() && start.elapsed() < limit {
        // The time first: then the answer below is from after it.
        let long_enough = start.elapsed() >= taken;
        match child.try_wait().map_err(failed)? {
            Some(status) if status.success() => return Ok(false),
            Some(_) => return no("wl-copy ended: the clipboard did not take it, or the desktop has ended"),
            None if long_enough => copied.take().into_iter().for_each(|say| say()),
            None => {}
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    given.map(|()| true).map_err(failed)
}

/// `stty` on a terminal; what it says.
fn stty(tty: impl Into<Stdio>, args: &[&str]) -> Option<Vec<u8>> {
    Command::new("stty").args(args).stdin(tty).output().ok().filter(|o| o.status.success()).map(|o| o.stdout)
}

extern "C" {
    fn tcflush(fd: i32, queue: i32) -> i32;
}
const TCIFLUSH: i32 = 0;

/// The secret on a screen of its own, or on the only one a console has, until a key or for `BRIEFLY`.
fn briefly(mut tty: &File, secret: &[u8], out: &mut dyn Write) -> Result<(), Fail> {
    let stty = |args: &[&str]| stty(tty.try_clone().ok()?, args);
    // No key ends the program with the secret on the screen, and none is waited for more than 1 s.
    let quiet = ["-echo", "-isig", "-icanon", "min", "0", "time", "10"];
    let Some(was) = stty(&["-g"]).filter(|_| stty(&quiet).is_some()) else { return no("the terminal cannot be told to wait for a key") };
    let shown = [b"\x1b[?1049h\x1b[H\x1b[2J", secret, format!("\n\n[any key, or {} s: it goes away]", BRIEFLY.as_secs()).as_bytes()].concat();
    // What was typed ahead goes; every key from here on takes the secret away, also the first moment.
    // SAFETY: tcflush takes no pointer, and the descriptor is open.
    unsafe { tcflush(tty.as_raw_fd(), TCIFLUSH) };
    let shown = out.write_all(&shown).and_then(|()| out.flush());
    let start = Instant::now();
    while shown.is_ok() && start.elapsed() < BRIEFLY && matches!(tty.read(&mut [0; 64]), Ok(0)) {}
    let gone = out.write_all(b"\x1b[H\x1b[2J\x1b[?1049l").and_then(|()| out.flush());
    stty(&[String::from_utf8_lossy(&was).trim()]);
    shown.and(gone).map_err(|e| (1, e.to_string()))
}

/// The secret: typed twice without being shown, or all there is on a stdin that is no terminal.
fn secret() -> Result<Vec<u8>, Fail> {
    let stdin = io::stdin();
    let secret = if stdin.is_terminal() {
        // Ctrl+C ends the line and is its last byte: the terminal is put right whatever is typed.
        let Some(was) = stty(Stdio::inherit(), &["-g"]).filter(|_| stty(Stdio::inherit(), &["-echo", "-isig", "eol", "^C"]).is_some()) else { return no("the terminal cannot be told not to show what is typed") };
        let line = |what: &str| -> io::Result<Vec<u8>> {
            let _ = write!(io::stderr(), "{what}");
            let mut from = stdin.lock();
            let line = from.fill_buf()?.to_vec();
            from.consume(line.len());
            let _ = writeln!(io::stderr());
            Ok(line)
        };
        let typed = line("The secret (not shown): ").and_then(|one| if one.ends_with(b"\n") && one.len() > 1 { Ok((line("Once more: ")?, one)) } else { Ok((Vec::new(), one)) });
        stty(Stdio::inherit(), &[String::from_utf8_lossy(&was).trim()]);
        let (two, mut one) = typed.map_err(|e| (1, e.to_string()))?;
        if one != two {
            return no("not the same twice, or none; nothing was kept");
        }
        one.pop();
        one
    } else {
        read(Ok(stdin.lock()), Path::new("the secret"))?
    };
    if secret.is_empty() { no("there is no secret on stdin; nothing was kept") } else { Ok(secret) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine: its vault, and a public key.
    fn machine(dir: &Path, name: &str) -> Vault {
        let home = dir.join(name);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("vault.pub"), "age1one\n").unwrap();
        Vault { store: home.join(".passage/store"), public: home.join("vault.pub") }
    }
    /// The build container has no git and no age: these tests say there that they were skipped,
    /// and test/vault.sh does the same on an installed disk.
    fn no_git(test: &str) -> bool {
        let none = Command::new("git").arg("--version").output().is_err();
        let _ = writeln!(io::stderr(), "vault test {test}: {}", if none { "SKIPPED, no git" } else { "ran, with git" });
        none
    }
    /// Stand-ins for `wl-copy`: one that keeps the clipboard, one that is replaced, one that fails.
    #[test]
    fn the_clipboard_is_held_for_a_while_and_what_came_after_is_left_alone() {
        let d = dir("held");
        let run = |script: &str, taken: u64, limit: u64| {
            let mut c = Command::new("sh");
            c.args(["-c", script, "sh"]).arg(d.join("got"));
            let start = Instant::now();
            let mut told = 0;
            (held(c, b"a secret", Duration::from_millis(taken), Duration::from_millis(limit), || told += 1), start.elapsed(), told)
        };
        // Time enough for a slow machine to start a shell that writes two lines.
        let (done, took, told) = run("cat > \"$1\"; echo $$ >> \"$1\"; exec sleep 60", 0, 3_000);
        assert!(done == Ok(true) && took >= Duration::from_secs(3) && took < Duration::from_secs(30), "{done:?} {took:?}");
        assert_eq!(told, 1, "said once that it is copied");
        let got = std::fs::read_to_string(d.join("got")).unwrap();
        let pid = got.strip_prefix("a secret").unwrap().trim();
        assert!(!Path::new("/proc").join(pid).exists(), "{got}");
        let (done, took, _) = run("cat > \"$1\"", 0, 60_000);
        assert!(done == Ok(false) && took < Duration::from_secs(30), "{done:?} {took:?}");
        // However slow this machine is, the end comes before `taken` is over.
        let (done, _, told) = run("cat > \"$1\"; exit 1", 60_000, 60_000);
        assert_eq!((done.unwrap_err().0, told), (1, 0), "a clipboard that did not take it is not called copied");
        assert_eq!(held(Command::new("/nonexistent/wl-copy"), b"x", Duration::ZERO, Duration::ZERO, || ()).unwrap_err().0, 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vault-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn keep(v: &Vault, name: &str, text: &str) {
        v.put(&file(name).unwrap(), text.as_bytes(), true).unwrap();
        v.settle(&format!("add {name}")).unwrap();
    }
    fn holds(v: &Vault, name: &str) -> String {
        std::fs::read_to_string(v.store.join(file(name).unwrap())).unwrap()
    }
    /// Two machines with one key and one remote; both have what `names` says.
    fn two(dir: &Path, names: &[&str]) -> (Vault, Vault) {
        let (a, b) = (machine(dir, "a"), machine(dir, "b"));
        assert!(Command::new("git").args(["init", "-q", "--bare"]).arg(dir.join("remote")).status().unwrap().success());
        for v in [&a, &b] {
            assert!(v.init("", false, &mut Vec::new()).is_ok());
            v.git(&["remote", "add", "origin", dir.join("remote").to_str().unwrap()]).unwrap();
        }
        names.iter().for_each(|n| keep(&a, n, &format!("{n} 1")));
        a.sync().unwrap();
        b.sync().unwrap();
        // The two first commits are one and the same only when both were made in the same second; else `b`
        // has joined two histories, and `a` needs that too to begin where `b` does.
        a.sync().unwrap();
        assert_eq!(b.list().unwrap(), names);
        (a, b)
    }

    #[test]
    fn the_name_in_an_entry_is_its_last_line_and_the_secret_comes_out_as_it_went_in() {
        for secret in ["pw", "", "pw\n", "a\nb\n\n", "a\nvault-entry: x\n", "\n"] {
            let entry = format!("{secret}{NAME_LINE}bank/x\n");
            assert_eq!(split(entry.as_bytes()), (secret.as_bytes(), Some("bank/x")), "{secret:?}");
        }
        for plain in [&b"pw"[..], b"pw\nmore\n", b"vault-entry: x\n", b"\nvault-entry: x", b"\nvault-entry: x\ny\n", b"\nvault-entry: \xff\n", b""] {
            assert_eq!(split(plain), (plain, None));
        }
    }

    #[test]
    fn entries_in_one_message_come_out_as_they_went_in() {
        let parts = [b"a".to_vec(), vec![], vec![0; 300]];
        assert_eq!(unpack(&pack(&parts)).unwrap(), parts);
        assert!(unpack(&pack(&parts)[..200]).is_none() && unpack(b"\0\0").is_none() && unpack(b"").unwrap().is_empty());
        let answer = pack(&[b"a".to_vec(), b"1".to_vec(), b"b".to_vec(), b"2".to_vec()]);
        assert_eq!(entries(&answer).unwrap(), [(&b"a"[..], &b"1"[..]), (b"b", b"2")]);
        assert!(entries(b"").unwrap().is_empty());
        // Cut inside a part, inside a length, and between a name and its entry.
        for cut in [1, 3, 6] {
            let (code, said) = entries(&answer[..answer.len() - cut]).unwrap_err();
            assert_eq!((code, said.contains("was cut")), (1, true), "{cut}");
        }
        assert!(entries(&answer[..answer.len() - 5]).is_err());
        for (of, is) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("git:\u{e9}\u{ff}?>", "Z2l0OsOpw78/Pg==")] {
            assert_eq!(base64(of.as_bytes()), is);
        }
    }

    #[test]
    fn a_network_is_an_entry_whatever_it_is_called() {
        for (ssid, name) in [("Home Net", "wifi/Home Net"), ("a/b", "wifi/a_b"), (".x", "wifi/_.x_"), ("-=x=-", "wifi/_-=x=-_"), ("x.age", "wifi/_x.age_"), ("../..", "wifi/_.._.._")] {
            assert_eq!(wifi_name(ssid), name);
            assert!(file(name).is_ok());
        }
    }

    #[test]
    fn git_is_answered_for_https_and_a_host_that_has_an_entry_and_never_by_a_mere_failure() {
        let d = dir("git");
        let v = machine(&d, "a");
        std::fs::create_dir_all(v.store.join("git")).unwrap();
        std::fs::write(v.store.join("git/git.example.org:8443.age"), "x").unwrap();
        let host = |asked: &str| v.git_host(asked, &mut Vec::new());
        assert_eq!(host("protocol=https\nhost=Git.example.org:8443\n").unwrap(), "git.example.org:8443");
        for none in ["protocol=http\nhost=git.example.org:8443\n", "protocol=https\nhost=git.example.org\n", "protocol=https\nhost=../git/git.example.org:8443\n", "protocol=https\nhost=\n", "protocol=https\n", ""] {
            assert_eq!(host(none), None, "{none}");
        }
        let old = v.git_entry("git.example.org:8443", "protocol=https\nhost=git.example.org:8443\n", &mut Vec::new());
        assert!(old.unwrap_err().1.contains("older than 2.46"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_name_stays_in_the_vault() {
        for good in ["a", "bank/card", "a b", "caf\u{e9}", "mail/me@example.org", "x.age.y"] {
            assert_eq!(file(good).unwrap(), PathBuf::from(format!("{good}.age")));
        }
        for bad in ["", "/a", "a/", "a//b", "../a", "a/../b", ".git/x", ".a", "-a", "a\nb", "a\0", "x.age", "x.age/y", &"a".repeat(201)] {
            assert_eq!(file(bad).unwrap_err().0, 2, "{bad:?}");
        }
    }

    #[test]
    fn an_entry_changed_on_two_machines_is_there_twice_and_nothing_is_lost() {
        if no_git("an_entry_changed_on_two_machines") {
            return;
        }
        let d = dir("both");
        let (a, b) = two(&d, &["bank", "gone/a", "gone/b", "same"]);
        keep(&a, "bank", "bank of a");
        keep(&a, "gone/a", "changed by a");
        a.rm("gone/b").unwrap();
        a.rm("same").unwrap();
        keep(&a, "new", "new of a");
        a.sync().unwrap();
        keep(&b, "bank", "bank of b");
        b.rm("gone/a").unwrap();
        keep(&b, "gone/b", "changed by b");
        keep(&b, "new", "new of b");
        let commit = a.word(&["rev-parse", "--short=10", "HEAD"]).unwrap();
        let said = b.sync().unwrap();
        assert!(said.contains(&format!("BOTH ARE KEPT: bank is the one of this machine, bank.{commit} the other one")), "{said}");
        assert!(said.contains("gone/a was removed on one machine and changed on another: it is kept"), "{said}");
        assert!(said.contains("1 removed on another machine (git has what they were): same"), "{said}");
        let names = ["bank", &format!("bank.{commit}"), "gone/a", "gone/b", "new", &format!("new.{commit}")].map(str::to_string);
        assert_eq!(b.list().unwrap(), names);
        assert_eq!((holds(&b, "bank"), holds(&b, &names[1])), ("bank of b".into(), "bank of a".into()));
        assert_eq!((holds(&b, "gone/a"), holds(&b, "gone/b")), ("changed by a".into(), "changed by b".into()));
        assert_eq!((holds(&b, "new"), holds(&b, &names[5])), ("new of b".into(), "new of a".into()));
        // The first machine gets the same, and says nothing of two versions: it is decided.
        assert!(!a.sync().unwrap().contains("BOTH"));
        assert_eq!((a.list().unwrap(), holds(&a, "bank")), (b.list().unwrap(), "bank of b".into()));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The commit in the name is the last one of the remote. A name with it can be on this side; that
    /// it is on the other side, in that very commit, is for the next test, which asks `free`.
    #[test]
    fn the_name_for_the_other_one_of_two_is_never_that_of_a_third() {
        if no_git("the_name_for_the_other_one") {
            return;
        }
        let d = dir("third");
        let (a, b) = two(&d, &["bank", "card", "mail", "wifi"]);
        for n in ["bank", "wifi", "mail", "card"] {
            keep(&a, n, &format!("{n} of a"));
            keep(&b, n, &format!("{n} of b"));
        }
        std::fs::write(a.store.join(RECIPIENTS), "age1a\n").unwrap();
        std::fs::write(b.store.join(RECIPIENTS), "age1b\n").unwrap();
        a.settle("x").unwrap();
        a.git(&["push", "-q", "origin", "HEAD:refs/heads/main"]).unwrap();
        let commit = a.word(&["rev-parse", "--short=10", "HEAD"]).unwrap();
        // In the way: entries, a directory, a file git does not know, and a link.
        let on = |name: &str| format!("{name}.{commit}");
        keep(&b, &on("bank"), "a third");
        keep(&b, &format!("{}.2", on("bank")), "a fourth");
        std::fs::create_dir(b.store.join(format!("{}.age", on("wifi")))).unwrap();
        std::fs::write(b.store.join(format!("{RECIPIENTS}.{commit}")), "mine").unwrap();
        std::os::unix::fs::symlink("nowhere", b.store.join(format!("{}.age", on("card")))).unwrap();
        let said = b.sync().unwrap();
        for (name, other) in [("bank", format!("{}.3", on("bank"))), ("wifi", format!("{}.2", on("wifi"))), ("card", format!("{}.2", on("card"))), ("mail", on("mail"))] {
            assert!(said.contains(&format!("BOTH ARE KEPT: {name} is the one of this machine, {other} the other one")), "{said}");
            assert_eq!((holds(&b, name), holds(&b, &other)), (format!("{name} of b"), format!("{name} of a")));
        }
        assert_eq!((holds(&b, &on("bank")), holds(&b, &format!("{}.2", on("bank")))), ("a third".into(), "a fourth".into()));
        let of = |f: String| std::fs::read_to_string(b.store.join(f)).unwrap();
        assert_eq!((of(format!("{RECIPIENTS}.{commit}")), of(format!("{RECIPIENTS}.{commit}.2")), of(RECIPIENTS.into())), ("mine".into(), "age1a\n".into(), "age1b\n".into()));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_name_that_the_index_or_one_of_the_two_sides_has_is_not_free() {
        if no_git("a_name_that_the_index") {
            return;
        }
        let d = dir("free");
        let (a, b) = two(&d, &["bank", "of-both"]);
        keep(&a, "bank", "1");
        keep(&a, "of-them", "1");
        a.rm("of-both").unwrap();
        a.sync().unwrap();
        keep(&b, "bank", "2");
        keep(&b, "of-us", "1");
        b.git(&["fetch", "-q", "origin"]).unwrap();
        assert!(b.git(&["merge", "-q", "-m", "sync", "origin/main"]).is_err());
        // Not on the disk: `of-both` is only in HEAD now, `staged` only in the index, and `of-them`,
        // out of the index, only on their side.
        std::fs::write(b.store.join("staged.age"), "1").unwrap();
        b.git(&["add", "staged.age"]).unwrap();
        b.git(&["rm", "-q", "--cached", "of-them.age"]).unwrap();
        for f in ["staged.age", "of-them.age", "of-us.age"] {
            std::fs::remove_file(b.store.join(f)).unwrap();
        }
        assert!(!b.store.join("of-both.age").exists());
        for (f, free) in [("of-both.age", false), ("staged.age", false), ("of-them.age", false), ("of-us.age", false), ("bank.age", false), ("other.age", true)] {
            assert_eq!(b.free(f).unwrap(), free, "{f}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The two ends of a new terminal: the keyboard and the screen of the person, and that of the program.
    fn terminal() -> (File, File) {
        extern "C" {
            fn ioctl(fd: i32, request: i32, ...) -> i32;
        }
        const TIOCSPTLCK: i32 = 0x4004_5431;
        const TIOCGPTPEER: i32 = 0x5441;
        let person = File::options().read(true).write(true).open("/dev/ptmx").unwrap();
        // SAFETY: the first request reads one int, the second gives a new descriptor, which is ours.
        let program = unsafe {
            assert_eq!(ioctl(person.as_raw_fd(), TIOCSPTLCK, &0i32), 0);
            let fd = ioctl(person.as_raw_fd(), TIOCGPTPEER, 0o402); // O_RDWR | O_NOCTTY
            assert!(fd >= 0);
            std::os::fd::FromRawFd::from_raw_fd(fd)
        };
        (person, program)
    }

    #[test]
    fn a_key_typed_ahead_does_not_take_the_secret_away_and_the_first_one_after_it_does() {
        /// The screen: the key comes from it, in the very moment that the secret is there.
        struct Screen<'a>(&'a File, bool, Option<Instant>);
        impl Write for Screen<'_> {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                if b.windows(6).any(|w| w == b"secret") {
                    self.2 = Some(Instant::now());
                    if self.1 {
                        self.0.write_all(b"x")?;
                    }
                }
                Ok(b.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for at_once in [true, false] {
            let (mut person, program) = terminal();
            person.write_all(b"ahead\n").unwrap();
            let mut late = person.try_clone().unwrap();
            let mut screen = Screen(&person, at_once, None);
            // The one that comes later is there for the case that nothing else ends it.
            let key = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(3));
                let _ = late.write_all(b"y");
            });
            briefly(&program, b"secret", &mut screen).unwrap();
            let shown = screen.2.unwrap().elapsed();
            assert_eq!(shown < Duration::from_secs(1), at_once, "{shown:?}");
            key.join().unwrap();
        }
    }

    #[test]
    fn a_command_that_was_stopped_is_finished_or_undone_by_the_next() {
        if no_git("a_command_that_was_stopped") {
            return;
        }
        let d = dir("stopped");
        let (a, b) = two(&d, &["bank"]);
        // Written, not committed.
        a.put(Path::new("late.age"), b"late", false).unwrap();
        // No secret in clear goes along with it.
        std::fs::write(a.store.join("clear.txt"), "clear").unwrap();
        a.ready().unwrap();
        a.committed(Path::new("late.age")).unwrap();
        assert!(a.git(&["show", "HEAD:clear.txt"]).is_err());
        // In the middle of a merge.
        keep(&a, "bank", "bank of a");
        a.sync().unwrap();
        keep(&b, "bank", "bank of b");
        b.git(&["fetch", "-q", "origin"]).unwrap();
        assert!(b.git(&["merge", "-q", "-m", "sync", "origin/main"]).is_err() && b.store.join(".git/MERGE_HEAD").exists());
        assert!(b.sync().unwrap().contains("BOTH ARE KEPT"));
        assert_eq!((holds(&b, "bank"), b.list().unwrap().len()), ("bank of b".into(), 3));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn what_a_remote_holds_is_neither_followed_nor_obeyed() {
        if no_git("what_a_remote_holds") {
            return;
        }
        let d = dir("remote");
        let (a, b) = two(&d, &["bank", "wifi"]);
        let crlf = "age\r\nx\n$Id$\r\n";
        // The other machine is not ours any more: rules for git, links to a file and to a
        // directory of the home, a name that would steer the terminal.
        let home = d.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("mine.age"), "mine").unwrap();
        std::fs::write(a.store.join(".gitattributes"), "* text eol=crlf merge=union ident working-tree-encoding=UTF-16\n").unwrap();
        std::fs::write(a.store.join(".gitignore"), "*\n").unwrap();
        for (link, to) in [("bank.new", "mine.age"), ("link.age", "mine.age"), ("dir", "")] {
            std::os::unix::fs::symlink(home.join(to), a.store.join(link)).unwrap();
        }
        a.git(&["add", "-A", "-f"]).unwrap();
        a.git(&["commit", "-q", "-m", "x"]).unwrap();
        keep(&a, "bank", "one\r\nof a\n");
        keep(&a, "crlf", crlf);
        a.sync().unwrap();

        keep(&b, "bank", "one\r\nof b\n");
        assert!(b.sync().unwrap().contains("BOTH ARE KEPT"));
        let other = b.list().unwrap().into_iter().find(|n| n.starts_with("bank.")).unwrap();
        assert_eq!((holds(&b, "bank"), holds(&b, &other), holds(&b, "crlf")), ("one\r\nof b\n".into(), "one\r\nof a\n".into(), crlf.into()));
        // A new one, past the .gitignore.
        keep(&b, "crlf2", crlf);
        b.committed(Path::new("crlf2.age")).unwrap();
        for name in ["link", "dir/mine"] {
            let f = file(name).unwrap();
            assert!(b.put(&f, b"x", true).unwrap_err().1.contains("is a link"));
            assert!(b.rm(name).unwrap_err().1.contains("is a link") && b.show(name, &["--pipe"], &mut Vec::new(), &mut Vec::new()).unwrap_err().1.contains("is a link"));
        }
        b.put(Path::new("bank.age"), b"new", true).unwrap();
        assert_eq!(std::fs::read_to_string(home.join("mine.age")).unwrap(), "mine");
        b.sync().unwrap();

        // A clone made with plain git, whose settings and that .gitattributes changed the files.
        let c = machine(&d, "c");
        let clone = Command::new("git").args(["-c", "core.autocrlf=true", "clone", "-q", "-b", "main", "-c", "core.autocrlf=true"]).arg(d.join("remote")).arg(&c.store).status();
        assert!(clone.unwrap().success() && holds_not(&c, "crlf", crlf));
        c.put(Path::new("wifi.age"), b"by hand", true).unwrap();
        c.ready().unwrap();
        assert_eq!((holds(&c, "crlf"), holds(&c, "crlf2"), holds(&c, "wifi")), (crlf.into(), crlf.into(), "by hand".into()));
        c.sync().unwrap();
        b.sync().unwrap();
        assert_eq!((holds(&b, "crlf"), holds(&b, "wifi")), (crlf.into(), "by hand".into()));
        assert_eq!(shown("a\x1b[2J"), "\"a\\u{1b}[2J\"");
        std::fs::remove_dir_all(d).unwrap();
    }
    fn holds_not(v: &Vault, name: &str, text: &str) -> bool {
        std::fs::read(v.store.join(file(name).unwrap())).unwrap() != text.as_bytes()
    }

    #[test]
    fn nothing_is_replaced_that_git_does_not_have() {
        if no_git("nothing_is_replaced") {
            return;
        }
        let d = dir("have");
        let v = machine(&d, "a");
        assert_eq!(v.ready().unwrap_err().0, 1);
        v.init("", false, &mut Vec::new()).unwrap();
        assert!(v.init("", false, &mut Vec::new()).unwrap_err().1.starts_with("there is a vault already"));
        keep(&v, "bank", "1");
        assert!(v.add("bank", false).unwrap_err().1.contains("--replace"));
        // Somebody told git to leave entries out.
        std::fs::write(v.store.join(".gitignore"), "*.age\n").unwrap();
        v.put(Path::new("x.age"), b"1", false).unwrap();
        // What is new takes the place of nothing, not of a link either; and leaves nothing in .git.
        std::os::unix::fs::symlink("nowhere", v.store.join("way")).unwrap();
        std::fs::create_dir(v.store.join("dir.age")).unwrap();
        for way in ["bank.age", "way", "dir.age"] {
            assert!(v.put(Path::new(way), b"2", false).is_err(), "{way}");
        }
        assert_eq!(holds(&v, "bank"), "1");
        assert!(!std::fs::read_dir(v.store.join(".git")).unwrap().any(|f| f.unwrap().file_name().to_string_lossy().starts_with("vault.new")));
        assert!(v.committed(Path::new("x.age")).is_err());
        v.rm("x").unwrap();
        assert_eq!(v.git(&["show", "HEAD~1:x.age"]).unwrap(), b"1");
        // Nor is anything kept for another key than that of this machine.
        std::fs::write(v.store.join(".age-recipients"), "age1other\n").unwrap();
        assert!(v.add("y", false).unwrap_err().1.starts_with("CAREFUL"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_copy_is_not_made_in_memory_or_over_a_file_and_on_the_same_disk_only_when_told() {
        let info = "22 1 254:1 / / rw,relatime - ext4 /dev/mapper/root rw\n30 22 0:26 / /tmp rw,nosuid - tmpfs tmpfs rw\n31 22 0:40 / /mnt rw - fuse.sshfs x rw\n";
        assert!(in_memory(info, 26) && !in_memory(info, 40) && !in_memory(info, 254 << 8 | 1));
        let v = machine(&std::env::temp_dir(), &format!("vault-copy-{}", std::process::id()));
        let to = v.public.with_file_name("copy");
        let copy = |to: &Path, same| v.copy("vault-init", to.to_str().unwrap(), same, &mut Vec::new()).unwrap_err().1;
        assert!(copy(&v.public, true).ends_with("is there already"));
        // Nor one that another command is about to write: it stays.
        let other = File::create(&to).unwrap();
        other.lock().unwrap();
        assert!(copy(&to, true).contains("by another command") && to.exists());
        // Not `drop`: a child that another test starts at this moment has the file, and its lock, as well.
        other.unlock().unwrap();
        assert_eq!(alone(Err(TryLockError::Error(io::Error::from_raw_os_error(37))), Path::new("/x")).unwrap_err(), (1, "/x: No locks available (os error 37)".into()));
        // Where no daemon answers, or none that lets this account ask, nothing is left of the file; nor is a file in the way that a
        // command left empty when it was stopped.
        std::fs::write(&to, "").unwrap();
        let said = copy(&to, true);
        assert!(!to.exists() && !said.is_empty());
        if to.parent().unwrap().metadata().unwrap().dev() == Path::new("/").metadata().unwrap().dev() {
            assert!(copy(&to, false).contains("--same-disk"));
        }
        v.remind(&mut Vec::new());
        std::fs::create_dir_all(v.store.parent().unwrap()).unwrap();
        let note = v.store.with_file_name("copy-on-this-disk");
        for there in [true, false] {
            std::fs::write(&note, if there { v.public.clone() } else { to.clone() }.to_str().unwrap()).unwrap();
            let mut said = Vec::new();
            v.remind(&mut said);
            assert_eq!((said.is_empty(), note.exists()), (!there, there));
        }
        std::fs::remove_dir_all(v.public.parent().unwrap()).unwrap();
    }

    #[test]
    fn usage_errors_are_told_before_anything_is_done() {
        for bad in [&[][..], &["add"], &["add", "a", "b"], &["add", "a", "--pipe"], &["show", "a", "--json"], &["list", "a"], &["nosuch"], &["rm", "a", "--force"]] {
            let args: Vec<String> = bad.iter().map(|s| s.to_string()).collect();
            assert_eq!(run(&args, &mut Vec::new(), &mut Vec::new()), 2, "{bad:?}");
        }
    }
}
