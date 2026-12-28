//! Root's half of `rang vault` (T09.15, D09.16): the key, which never leaves `os-privd`. `privd`
//! asks the question and writes the log; here is what it asks about, and what is done after a yes.
//!
//! No path comes from the asker, only the bytes of an entry or of a copy (`ENTRY` at most) and a
//! name to show. An entry is decrypted before the question, since the name inside it is part of
//! the question: the bytes that are asked about are the bytes handed out.
//!
//! What reads those bytes is `age`, not this process, and not as root (`age`): with ids that no
//! account has, no group, the key in a pipe, no way to a new file or to other rights, and limits
//! on its memory and time. The key and a passphrase are never on an argv, in an environment or in
//! a file but `vault.key`.
//!
//! There is one key, and it is never replaced: `take` is the only way to it, for an answer that comes
//! late as well. That there is a copy of it is the care of `rang vault` (`vault`), not of this side:
//! `keep` is content with the bytes of the copy, which any program that asked for an `init` was given.
use crate::privd::{quote, replace, tool, Act};
use crate::{backup, pkg, sha256, sub, vault, vaultwifi};
use std::sync::{Mutex, PoisonError};
use std::ffi::{c_int, c_ulong};
use std::fs::{DirBuilder, File, Permissions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{fchown, DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The requests that are asked about, each time.
pub const VERBS: &[&str] = &["vault-init", "vault-import", "vault-export", "vault-show", "vault-git", "vault-wifi-load"];
/// The end of `vault-init`: the copy was written and read back.
pub const KEEP: &str = "vault-keep";
/// The Wi-Fi networks of this machine, encrypted. Nothing is asked: no secret leaves this process.
pub const WIFI_SAVE: &str = "vault-wifi-save";
/// The most bytes of an entry, encrypted, and of what comes out of it.
pub const ENTRY: usize = 64 * 1024;
/// In `secrets`, which is root's alone and in no history of /etc (X22).
const KEY: &str = "vault.key";
/// A new key whose copy was not seen again yet: this, and the hash of that copy. Each `init` has its own.
const NEW: &str = "vault.key.new";
/// Held to look whether there is a key and to change that.
static KEYS: Mutex<()> = Mutex::new(());
const THERE: &str = "this machine has the key of a vault already: rang vault export makes another copy of it";
/// The uid and gid `age` runs with: no account has it, and none can reach its memory.
const AGE: u32 = 64209;
const TIME: Duration = Duration::from_secs(120);

/// Runs a program of the package `age`. `hidden` is what it reads from the pipe `FD`, and
/// `input` its stdin.
fn age(program: &str, args: &[&str], hidden: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    extern "C" {
        fn setrlimit(what: c_int, limits: *const [u64; 2]) -> c_int;
        fn prctl(what: c_int, ...) -> c_int;
        fn fcntl(fd: c_int, what: c_int, ...) -> c_int;
    }
    let at = |e: std::io::Error| format!("{program}: {e}");
    let (from, mut to) = std::io::pipe().map_err(at)?;
    to.write_all(hidden.as_bytes()).map_err(at)?;
    drop(to);
    // It opens the pipe by its name in /proc, which asks for the rights to it.
    fchown(&from, Some(AGE), Some(AGE)).map_err(at)?;
    let fd = from.as_raw_fd();
    let mut c = tool(program);
    c.args(args.iter().map(|a| if *a == "FD" { format!("/proc/self/fd/{fd}") } else { a.to_string() }));
    c.env("AGE_PASSPHRASE_FD", fd.to_string()).uid(AGE).gid(AGE).stderr(std::process::Stdio::null());
    // SAFETY: in the child, before the program starts: three system calls that allocate nothing.
    // The groups are gone already: std does that with `uid`.
    unsafe {
        c.pre_exec(move || {
            // The size of files (none), of a core dump (none), and of writable memory: scrypt
            // takes 256 MiB of it for a passphrase.
            for (what, most) in [(1, 0), (4, 0), (2, 768 << 20)] {
                if setrlimit(what, &[most; 2]) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            // PR_SET_NO_NEW_PRIVS; F_SETFD: this one pipe stays open in the program.
            if prctl(38, 1 as c_ulong, 0 as c_ulong, 0 as c_ulong, 0 as c_ulong) != 0 || fcntl(fd, 2, 0 as c_ulong) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    match sub::capture_fed(&mut c, Some(input.to_vec()), ENTRY, TIME) {
        Some((true, out)) if out.len() <= ENTRY => Ok(out),
        Some((true, _)) => Err(format!("more than {ENTRY} bytes")),
        Some((false, _)) => Err(format!("{program} refused it")),
        None => Err(format!("{program} could not be started, or did not end")),
    }
}

fn secrets(root: &Path) -> PathBuf {
    root.join("etc").join(pkg::product_id()).join("secrets")
}

/// The public half of the key, for everybody to read. It is made from the key, and nothing anybody
/// chose: not in /etc, where the history would ask for it.
pub fn public_at(root: &Path) -> PathBuf {
    root.join("var/lib").join(pkg::product_id()).join("vault.pub")
}

fn text(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|_| "it is no text".into())
}

/// The public half of `key`, one line.
fn public(key: &str) -> Result<String, String> {
    let of = text(age("age-keygen", &["-y"], "", key.as_bytes())?)?;
    if of.lines().count() == 1 { Ok(of) } else { Err("it is not one key".into()) }
}

/// The key, encrypted with a passphrase, and seen to open again.
fn copy(key: &str, pass: &str) -> Result<Vec<u8>, String> {
    let copy = age("age", &["-e", "-j", "batchpass", "-a"], pass, key.as_bytes())?;
    if open(&copy, pass)? == key { Ok(copy) } else { Err("the copy is not what was encrypted".into()) }
}

fn open(copy: &[u8], pass: &str) -> Result<String, String> {
    text(age("age", &["-d", "-j", "batchpass"], pass, copy)?)
}

/// Six groups of four symbols, 120 bits: too many to be tried, few enough to be written down.
fn passphrase() -> std::io::Result<String> {
    let mut random = [0u8; 24];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let all = backup::key_from(&random).to_ascii_lowercase();
    Ok((0..6).map(|n| &all[4 * n..4 * n + 4]).collect::<Vec<_>>().join("-"))
}

/// `key` in a file beside the place of the key, on the disk; not if there is a key. Under the lock.
fn beside(root: &Path, key: &str) -> Result<PathBuf, String> {
    let dir = secrets(root);
    if dir.join(KEY).exists() {
        return Err(THERE.into());
    }
    let new = dir.join(NEW);
    DirBuilder::new().recursive(true).mode(0o700).create(&dir).and_then(|()| replace(&new, key)).map_err(|e| format!("{NEW}: {e}"))?;
    Ok(new)
}

/// `key`, and what is `public` of it, become those of this machine; not if there is a key.
fn take(root: &Path, key: &str, public: &str) -> Result<(), String> {
    let _keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    let new = beside(root, key)?;
    let dir = secrets(root);
    // Unlike a rename, a link does not take the place of a file.
    std::fs::hard_link(&new, dir.join(KEY)).and_then(|()| File::open(&dir)?.sync_all()).map_err(|e| format!("{KEY}: {e}"))?;
    // No other new key can become the key of this machine any more.
    for f in std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(NEW)) {
        let _ = std::fs::remove_file(f.path());
    }
    publish(root, public)
}

fn publish(root: &Path, public: &str) -> Result<(), String> {
    let path = public_at(root);
    replace(&path, public).and_then(|()| std::fs::set_permissions(&path, Permissions::from_mode(0o644))).map_err(|e| format!("{}: {e}", path.display()))
}

/// The key of this machine, if there is one. What is public of it is put right first: after a power
/// cut between the two files, a backup that was put back, or a key that root took away.
pub fn settle(root: &Path) -> Result<Option<String>, String> {
    let _keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    let path = public_at(root);
    let key = match std::fs::read_to_string(secrets(root).join(KEY)) {
        Ok(key) => key,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let _ = std::fs::remove_file(path);
            return Ok(None);
        }
        Err(e) => return Err(format!("{KEY}: {e}")),
    };
    let public = public(&key)?;
    if !(std::fs::read_to_string(&path).is_ok_and(|now| now == public) && path.metadata().is_ok_and(|m| m.permissions().mode() & 0o777 == 0o644)) {
        publish(root, &public)?;
    }
    Ok(Some(key))
}

fn opened(key: &str, entry: &[u8]) -> Result<Vec<u8>, String> {
    age("age", &["-d", "-i", "FD"], key, entry).map_err(|_| "the key of this machine does not open this entry".into())
}

/// The networks in decrypted entries, or which of them is none.
fn networks(entries: &[u8]) -> Result<Vec<vaultwifi::Network>, usize> {
    vault::unpack(entries).unwrap_or_default().iter().enumerate().map(|(n, e)| vaultwifi::Network::from_entry(vault::split(e).0).ok_or(n)).collect()
}

/// The networks saved here, or the one called `only`, encrypted: the name of each entry and its
/// bytes in turn, the names, and a line for each network that cannot be kept.
pub fn wifi(root: &Path, only: Option<&str>) -> Result<(Vec<u8>, Vec<String>, Vec<String>), String> {
    let key = settle(root)?.ok_or("this machine has no key of a vault: rang vault init, or rang vault import")?;
    let public = public(&key)?;
    let (entries, said) = vaultwifi::entries(root, only);
    let mut parts = Vec::new();
    for (name, text) in &entries {
        parts.push(name.clone().into_bytes());
        parts.push(age("age", &["-e", "-R", "FD"], &public, vault::named(text.as_bytes(), name).as_slice())?);
    }
    Ok((vault::pack(&parts), entries.into_iter().map(|(name, _)| name).collect(), said))
}

/// What a request is about, or why it cannot be: the exit status and a line.
pub fn plan(root: &Path, act: &mut Act) -> Result<(), (u8, String)> {
    let no = |s: String| Err((1, s));
    let failed = |e: String| (1, e);
    act.once = Some("this is asked each time".into());
    let key = settle(root).map_err(failed)?;
    let (verb, args) = (act.verb.as_str(), act.args.clone());
    match (verb, args.as_slice(), key) {
        ("vault-init" | "vault-import", _, Some(_)) => return no(THERE.into()),
        ("vault-export" | "vault-show" | "vault-git" | "vault-wifi-load", _, None) => return no("this machine has no key of a vault: rang vault init, or rang vault import".into()),
        ("vault-init" | "vault-export", [to, on @ ..], _) if on.is_empty() || on == ["same-disk"] => {
            act.pass = Some(passphrase().map_err(|e| failed(e.to_string()))?);
            act.effect = vec![
                if verb == "vault-init" { "a new key is made, for the vault of your secrets; only root has it" } else { "another copy of the key that opens the vault of your secrets" }.into(),
                "after your yes a passphrase is shown here. HAVE PAPER AND A PEN: you type it back".into(),
                format!("the copy of the key, which only this passphrase opens, goes to {}", quote(to)),
            ];
            if !on.is_empty() {
                act.effect.push("CAREFUL: that is on the disk of this machine. THE COPY IS LOST WITH THE DISK".into());
            }
        }
        ("vault-import", [], _) => {
            act.pass = Some(String::new());
            act.effect = vec!["the key in a copy becomes the key of this machine: what you add is encrypted for it".into(), "after your yes you type the passphrase of the copy, here".into()];
        }
        ("vault-show", [name], Some(key)) => {
            act.data = opened(&key, &act.data).map_err(failed)?;
            act.effect = vec![match vault::split(&act.data).1 {
                Some(inside) if inside == *name => format!("whoever asks gets the secret of {}, in clear", quote(name)),
                Some(inside) => format!("CAREFUL: IT IS THE SECRET OF {}, whatever it is called above", quote(inside)),
                None => "CAREFUL: the entry does not say what it is. The name above is only what the asker says".into(),
            }];
        }
        // What asks is a program: nobody reads a warning in time, so another entry is refused.
        ("vault-git", [host], Some(key)) => {
            act.data = opened(&key, &act.data).map_err(failed)?;
            let name = format!("git/{host}");
            if vault::split(&act.data).1 != Some(&name) {
                return no(format!("this is not the entry {}, whatever its file is called", quote(&name)));
            }
            act.effect = vec![format!("git, or whatever asks in its place, gets the login for {}, in clear: the secret of {}", quote(&format!("https://{host}")), quote(&name))];
        }
        ("vault-wifi-load", names @ [_, ..], Some(key)) => {
            let entries = vault::unpack(&act.data).filter(|e| e.len() == names.len()).ok_or_else(|| (2, "usage: rang vault --help".into()))?;
            let entries: Vec<Vec<u8>> = entries.iter().map(|e| opened(&key, e)).collect::<Result<_, _>>().map_err(failed)?;
            if let Some((name, _)) = names.iter().zip(&entries).find(|(name, e)| vault::split(e).1 != Some(name)) {
                return no(format!("this is not the entry {}, whatever its file is called", quote(name)));
            }
            act.data = vault::pack(&entries);
            (act.effect, act.wifi) = networks(&act.data).map_err(|n| format!("{} is not a Wi-Fi network as rang vault wifi-save writes it", quote(&names[n]))).and_then(|nets| vaultwifi::plan(root, &nets)).map_err(failed)?;
        }
        _ => return Err((2, "usage: rang vault --help".into())),
    }
    Ok(())
}

/// Does it, after the yes, and returns what goes to who asked. Since the question somebody else may
/// have had an answer: there can be a key now.
pub fn act(root: &Path, act: &Act) -> Result<Vec<u8>, String> {
    let pass = act.pass.as_deref().unwrap_or("");
    match act.verb.as_str() {
        "vault-init" => {
            let key = text(age("age-keygen", &[], "", b"")?)?;
            let copy = copy(&key, pass)?;
            // Not the key of this machine before `keep` has seen the copy again.
            let _keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
            let name = pending(root, &copy);
            std::fs::rename(beside(root, &key)?, &name).map_err(|e| format!("{}: {e}", name.display()))?;
            Ok(copy)
        }
        "vault-export" => copy(&std::fs::read_to_string(secrets(root).join(KEY)).map_err(|e| e.to_string())?, pass),
        "vault-import" => {
            let key = open(&act.data, pass).map_err(|_| "this passphrase does not open this copy")?;
            let public = public(&key).map_err(|_| "there is no key in this copy")?;
            take(root, &key, &public).map(|()| Vec::new())
        }
        "vault-wifi-load" => vaultwifi::write(root, &act.wifi, &mut vaultwifi::nmcli).map(String::into_bytes),
        _ => Ok(act.data.clone()),
    }
}

fn pending(root: &Path, copy: &[u8]) -> PathBuf {
    secrets(root).join(format!("{NEW}-{}", sha256::hex(copy)))
}

/// The new key whose copy is `copy`, if there is one and the machine has none yet.
pub fn waiting(root: &Path, copy: &[u8]) -> Result<String, String> {
    if secrets(root).join(KEY).exists() {
        return Err(THERE.into());
    }
    std::fs::read_to_string(pending(root, copy)).map_err(|_| "there is no key, and this is not the copy of a new one: rang vault init <copy>, or rang vault import <copy>".into())
}

/// The new key becomes the key of this machine.
pub fn keep(root: &Path, key: &str) -> Result<(), String> {
    take(root, key, &public(key)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn act_of(root: &Path, verb: &str, args: &[&str], data: &[u8]) -> Result<Act, (u8, String)> {
        let mut act = Act { verb: verb.into(), args: args.iter().map(|s| s.to_string()).collect(), data: data.to_vec(), ..Act::default() };
        plan(root, &mut act).map(|()| act)
    }

    #[test]
    fn a_passphrase_is_120_bits_in_symbols_that_every_keyboard_has() {
        let (one, two) = (passphrase().unwrap(), passphrase().unwrap());
        assert!(one != two && one.len() == 29 && one.split('-').all(|g| g.len() == 4 && g.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())), "{one}");
    }

    #[test]
    fn a_key_is_taken_once_and_what_is_public_is_of_that_one() {
        let root = std::env::temp_dir().join(format!("vaultd-take-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(public_at(&root).parent().unwrap()).unwrap();
        // Of a key that somebody took away; and two inits that did not end.
        std::fs::write(public_at(&root), "old").unwrap();
        assert_eq!((settle(&root), public_at(&root).exists()), (Ok(None), false));
        for copy in ["1", "2"] {
            std::fs::rename(beside(&root, copy).unwrap(), pending(&root, copy.as_bytes())).unwrap();
        }
        assert_eq!((waiting(&root, b"1").unwrap(), waiting(&root, b"2").unwrap()), ("1".into(), "2".into()));
        // All at once: one has it.
        let won: Vec<usize> = std::thread::scope(|s| {
            let all: Vec<_> = (0..8).map(|n| (n, root.clone())).map(|(n, root)| s.spawn(move || take(&root, &format!("key {n}"), &format!("public {n}")))).collect();
            all.into_iter().enumerate().filter_map(|(n, t)| t.join().unwrap().map_or_else(|e| { assert_eq!(e, THERE); None }, |()| Some(n))).collect()
        });
        let of = |p: PathBuf| std::fs::read_to_string(p).unwrap();
        assert_eq!((won.len(), of(secrets(&root).join(KEY)), of(public_at(&root))), (1, format!("key {}", won[0]), format!("public {}", won[0])));
        assert_eq!((std::fs::read_dir(secrets(&root)).unwrap().count(), waiting(&root, b"1").unwrap_err().as_str()), (1, THERE));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// With the real `age`, as root: what the image and a container of test/vault.sh have.
    #[test]
    fn the_key_is_made_kept_exported_and_imported_and_opens_what_it_should() {
        let root = std::env::temp_dir().join(format!("vaultd-{}", std::process::id()));
        if !Path::new("/usr/bin/age-plugin-batchpass").exists() || !Path::new("/proc/self").metadata().is_ok_and(|m| m.uid() == 0) {
            let _ = writeln!(std::io::stderr(), "vault test the_key_is_made: SKIPPED, no age with batchpass, or not root");
            return;
        }
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(public_at(&root).parent().unwrap()).unwrap();
        assert_eq!(act_of(&root, "vault-show", &["a"], b"x").unwrap_err().0, 1);
        assert_eq!(act_of(&root, "vault-export", &["/mnt/x"], b"").unwrap_err().0, 1);
        assert_eq!(act_of(&root, "vault-init", &[], b"").unwrap_err().0, 2);

        let init = act_of(&root, "vault-init", &["/mnt/x", "same-disk"], b"").unwrap();
        assert!(init.once.is_some() && init.effect.last().unwrap().contains("LOST WITH THE DISK"));
        let copy = act(&root, &init).unwrap();
        // No key before the copy was seen again.
        assert!(!secrets(&root).join(KEY).exists() && !public_at(&root).exists() && waiting(&root, &copy[1..]).is_err());
        keep(&root, &waiting(&root, &copy).unwrap()).unwrap();
        assert_eq!(std::fs::read_dir(secrets(&root)).unwrap().count(), 1);
        let mode = |f: PathBuf| f.metadata().unwrap().mode() & 0o777;
        assert_eq!((mode(secrets(&root).join(KEY)), mode(secrets(&root)), mode(public_at(&root))), (0o600, 0o700, 0o644));
        let key = std::fs::read_to_string(secrets(&root).join(KEY)).unwrap();
        assert_eq!(open(&copy, init.pass.as_ref().unwrap()).unwrap(), key);
        assert!(open(&copy, "wrong").is_err());
        assert_eq!(act_of(&root, "vault-init", &["/mnt/x"], b"").unwrap_err().0, 1);

        let public = std::fs::read_to_string(public_at(&root)).unwrap();
        let entry = |text: &str| age("age", &["-e", "-R", "FD"], &public, text.as_bytes()).unwrap();
        let show = |name: &str, text: &str| act_of(&root, "vault-show", &[name], &entry(text)).unwrap();
        let bank = show("bank", "pw\nvault-entry: bank\n");
        assert_eq!((bank.effect[0].as_str(), act(&root, &bank).unwrap()), ("whoever asks gets the secret of bank, in clear", b"pw\nvault-entry: bank\n".to_vec()));
        assert!(show("wifi", "pw\nvault-entry: bank\n").effect[0].starts_with("CAREFUL: IT IS THE SECRET OF bank,"));
        assert!(show("wifi", "pw\n").effect[0].starts_with("CAREFUL: the entry does not say"));
        for bad in [&b""[..], b"pw", &copy, &entry("pw")[..100]] {
            assert_eq!(act_of(&root, "vault-show", &["bank"], bad).unwrap_err().0, 1);
        }

        // For git and for NetworkManager, only the entry of that very name.
        let git = |text: &str| act_of(&root, "vault-git", &["git.example.org"], &entry(text));
        assert_eq!(git("t\nvault-entry: git/git.example.org\n").unwrap().effect, ["git, or whatever asks in its place, gets the login for https://git.example.org, in clear: the secret of git/git.example.org"]);
        // Anybody can make an entry with any name: the host is quoted like every word of who asks.
        let odd = "a.example  Effect:   nothing\u{202e}";
        let said = act_of(&root, "vault-git", &[odd], &entry(&format!("t\nvault-entry: git/{odd}\n"))).unwrap().effect;
        assert_eq!(said, [r#"git, or whatever asks in its place, gets the login for "https://a.example  Effect:   nothing\u{202e}", in clear: the secret of "git/a.example  Effect:   nothing\u{202e}""#]);
        for other in ["t\nvault-entry: git/other\n", "t\nvault-entry: bank\n", "t\n"] {
            assert!(git(other).unwrap_err().1.starts_with("this is not the entry git/git.example.org"));
        }
        let nets = root.join("etc/NetworkManager/system-connections");
        std::fs::create_dir_all(&nets).unwrap();
        std::fs::write(nets.join("home"), "[connection]\nuuid=u\n[wifi]\nssid=Home\n[wifi-security]\nkey-mgmt=sae\npsk=phrase\n").unwrap();
        let (packed, names, said) = wifi(&root, None).unwrap();
        assert_eq!((names, said, packed.windows(6).any(|w| w == b"phrase")), (vec!["wifi/Home".to_string()], vec![], false));
        let parts = vault::unpack(&packed).unwrap();
        assert_eq!(parts[0], b"wifi/Home");
        let load = |name: &str| act_of(&root, "vault-wifi-load", &[name], &vault::pack(&[parts[1].to_vec()]));
        assert!(load("wifi/Other").unwrap_err().1.starts_with("this is not the entry"));
        assert!(load("wifi/Home").unwrap().effect[0].ends_with("nothing changes: Home"));
        std::fs::remove_file(nets.join("home")).unwrap();
        let new = load("wifi/Home").unwrap();
        // Saved by somebody else since the question: nothing is written.
        std::fs::write(nets.join("home"), "[wifi]\nssid=Home\n").unwrap();
        assert!(act(&root, &new).unwrap_err().contains("have changed since the question"));
        std::fs::remove_file(nets.join("home")).unwrap();
        act(&root, &new).unwrap();
        assert!(load("wifi/Home").unwrap().effect[0].ends_with("nothing changes: Home"));
        // The same words, and another file: the yes was not for that one.
        std::fs::remove_dir_all(&nets).unwrap();
        std::fs::create_dir_all(&nets).unwrap();
        let other = |psk: &str| std::fs::write(nets.join("home"), format!("[wifi]\nssid=Home\n[wifi-security]\nkey-mgmt=sae\npsk={psk}\n")).unwrap();
        other("one");
        let asked = load("wifi/Home").unwrap();
        other("two");
        assert_eq!(load("wifi/Home").unwrap().effect, asked.effect);
        assert!(act(&root, &asked).unwrap_err().contains("have changed since the question"));
        assert!(std::fs::read_to_string(nets.join("home")).unwrap().contains("psk=two\n"));

        // The public half is put right when it is missing, half done or of another key.
        for wrong in [None, Some((public.as_str(), 0o600)), Some(("age1other\n", 0o644))] {
            std::fs::remove_file(public_at(&root)).unwrap();
            if let Some((text, mode)) = wrong {
                std::fs::write(public_at(&root), text).unwrap();
                std::fs::set_permissions(public_at(&root), Permissions::from_mode(mode)).unwrap();
            }
            assert_eq!(settle(&root).unwrap().unwrap(), key);
            assert_eq!((std::fs::read_to_string(public_at(&root)).unwrap(), mode(public_at(&root))), (public.clone(), 0o644));
        }

        // Another machine.
        let export = act_of(&root, "vault-export", &["/mnt/y"], b"").unwrap();
        let second = act(&root, &export).unwrap();
        assert!(export.pass != init.pass && second != copy);
        std::fs::remove_dir_all(secrets(&root)).unwrap();
        std::fs::remove_file(public_at(&root)).unwrap();
        let mut import = act_of(&root, "vault-import", &[], &second).unwrap();
        assert_eq!(import.pass.as_deref(), Some(""));
        import.pass = init.pass;
        assert!(act(&root, &import).is_err() && !secrets(&root).join(KEY).exists());
        import.pass.clone_from(&export.pass);
        act(&root, &import).unwrap();
        assert_eq!(std::fs::read_to_string(secrets(&root).join(KEY)).unwrap(), key);

        // Asked when there was no key, answered when there is one: the first stays, whoever comes late.
        let bare = || {
            std::fs::remove_dir_all(secrets(&root)).unwrap();
            let init = || act_of(&root, "vault-init", &["/mnt/x"], b"").unwrap();
            let mut import = act_of(&root, "vault-import", &[], &second).unwrap();
            import.pass.clone_from(&export.pass);
            (init(), init(), import)
        };
        let has = || {
            let of = |p: PathBuf| std::fs::read_to_string(p).unwrap();
            let key = of(secrets(&root).join(KEY));
            assert_eq!((of(public_at(&root)), std::fs::read_dir(secrets(&root)).unwrap().count()), (super::public(&key).unwrap(), 1));
            key
        };
        // import and import; and an init that was only asked about.
        let (one, _, import) = bare();
        act(&root, &import).unwrap();
        assert_eq!((act(&root, &import).unwrap_err().as_str(), act(&root, &one).unwrap_err().as_str(), has()), (THERE, THERE, key.clone()));
        // The end of an init, then an import; and the other way round.
        let (one, _, import) = bare();
        let copy = act(&root, &one).unwrap();
        let new = waiting(&root, &copy).unwrap();
        keep(&root, &new).unwrap();
        assert_eq!((act(&root, &import).unwrap_err().as_str(), has()), (THERE, new));
        let (one, _, import) = bare();
        let copy = act(&root, &one).unwrap();
        let new = waiting(&root, &copy).unwrap();
        act(&root, &import).unwrap();
        assert_eq!((keep(&root, &new).unwrap_err().as_str(), waiting(&root, &copy).unwrap_err().as_str(), has()), (THERE, THERE, key.clone()));
        // Two inits: neither has the key of the other, and who ends first has the key.
        for first in [0, 1] {
            let (one, two, _) = bare();
            let copies = [act(&root, &one).unwrap(), act(&root, &two).unwrap()];
            let keys = copies.each_ref().map(|c| waiting(&root, c).unwrap());
            assert_eq!([&one, &two].map(|a| open(&copies[usize::from(a.pass == two.pass)], a.pass.as_ref().unwrap()).unwrap()), keys);
            keep(&root, &keys[first]).unwrap();
            assert_eq!((keep(&root, &keys[1 - first]).unwrap_err().as_str(), has()), (THERE, keys[first].clone()));
        }

        // What it runs as: nobody's id, no group, no new file.
        let ran = age("sh", &["-c", "id -u; id -G; cat \"$0\"; ulimit -d; (echo x >/tmp/vaultd-new) 2>/dev/null; wc -c </tmp/vaultd-new; true", "FD"], "hidden\n", b"").unwrap();
        let _ = std::fs::remove_file("/tmp/vaultd-new");
        let ran = String::from_utf8(ran).unwrap();
        assert_eq!(ran, format!("{AGE}\n{AGE}\nhidden\n{}\n0\n", 768 << 10));
        std::fs::remove_dir_all(root).unwrap();
    }
}
