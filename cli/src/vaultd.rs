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
use crate::privd::{quote, replace, tool, Act};
use crate::{backup, pkg, sha256, sub, vault};
use std::ffi::{c_int, c_ulong};
use std::fs::{DirBuilder, File, Permissions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{fchown, DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The requests that are asked about, each time.
pub const VERBS: &[&str] = &["vault-init", "vault-import", "vault-export", "vault-show"];
/// The end of `vault-init`: the copy was written and read back.
pub const KEEP: &str = "vault-keep";
/// The most bytes of an entry, encrypted, and of what comes out of it.
pub const ENTRY: usize = 64 * 1024;
/// In `secrets`, which is root's alone and in no history of /etc (X22).
const KEY: &str = "vault.key";
const NEW: &str = "vault.key.new";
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

/// The key to `name` in `secrets`, then what is public of it.
fn write(root: &Path, name: &str, key: &str) -> Result<(), String> {
    let at = |e: std::io::Error| format!("{name}: {e}");
    DirBuilder::new().recursive(true).mode(0o700).create(secrets(root)).map_err(at)?;
    replace(&secrets(root).join(name), key).map_err(at)?;
    if name == KEY { publish(root, key) } else { Ok(()) }
}

fn publish(root: &Path, key: &str) -> Result<(), String> {
    let path = public_at(root);
    replace(&path, &public(key)?).and_then(|()| std::fs::set_permissions(&path, Permissions::from_mode(0o644))).map_err(|e| format!("{}: {e}", path.display()))
}

/// What a request is about, or why it cannot be: the exit status and a line.
pub fn plan(root: &Path, act: &mut Act) -> Result<(), (u8, String)> {
    let no = |s: String| Err((1, s));
    let failed = |e: String| (1, e);
    act.once = Some("this is asked each time".into());
    let key = std::fs::read_to_string(secrets(root).join(KEY)).ok();
    if let Some(key) = key.as_ref().filter(|_| !public_at(root).exists()) {
        // A power cut between the two files, or a backup that was put back.
        publish(root, key).map_err(failed)?;
    }
    let (verb, args) = (act.verb.as_str(), act.args.clone());
    match (verb, args.as_slice(), key) {
        ("vault-init" | "vault-import", _, Some(_)) => return no("this machine has the key of a vault already: rang vault export makes another copy of it".into()),
        ("vault-export" | "vault-show", _, None) => return no("this machine has no key of a vault: rang vault init, or rang vault import".into()),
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
            act.data = age("age", &["-d", "-i", "FD"], &key, &act.data).map_err(|_| failed("the key of this machine does not open this entry".into()))?;
            act.effect = vec![match vault::split(&act.data).1 {
                Some(inside) if inside == *name => format!("whoever asks gets the secret of {}, in clear", quote(name)),
                Some(inside) => format!("CAREFUL: IT IS THE SECRET OF {}, whatever it is called above", quote(inside)),
                None => "CAREFUL: the entry does not say what it is. The name above is only what the asker says".into(),
            }];
        }
        _ => return Err((2, "usage: rang vault --help".into())),
    }
    Ok(())
}

/// Does it, after the yes, and returns what goes to who asked.
pub fn act(root: &Path, act: &Act) -> Result<Vec<u8>, String> {
    let pass = act.pass.as_deref().unwrap_or("");
    match act.verb.as_str() {
        "vault-init" => {
            let key = text(age("age-keygen", &[], "", b"")?)?;
            let copy = copy(&key, pass)?;
            // Not the key of this machine before `keep` has seen the copy again.
            write(root, NEW, &format!("{}\n{key}", sha256::hex(&copy)))?;
            Ok(copy)
        }
        "vault-export" => copy(&std::fs::read_to_string(secrets(root).join(KEY)).map_err(|e| e.to_string())?, pass),
        "vault-import" => {
            let key = open(&act.data, pass).map_err(|_| "this passphrase does not open this copy")?;
            public(&key).map_err(|_| "there is no key in this copy")?;
            write(root, KEY, &key).map(|()| Vec::new())
        }
        _ => Ok(act.data.clone()),
    }
}

/// The new key whose copy is `copy`, if there is one.
pub fn waiting(root: &Path, copy: &[u8]) -> Option<String> {
    let new = std::fs::read_to_string(secrets(root).join(NEW)).ok()?;
    new.split_once('\n').filter(|(of, _)| *of == sha256::hex(copy)).map(|(_, key)| key.to_string())
}

/// The new key becomes the key of this machine.
pub fn keep(root: &Path, key: &str) -> Result<(), String> {
    if secrets(root).join(KEY).exists() {
        return Err("this machine has the key of a vault already".into());
    }
    write(root, KEY, key)?;
    std::fs::remove_file(secrets(root).join(NEW)).map_err(|e| e.to_string())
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
        assert!(!secrets(&root).join(KEY).exists() && !public_at(&root).exists() && waiting(&root, &copy[1..]).is_none());
        keep(&root, &waiting(&root, &copy).unwrap()).unwrap();
        assert!(!secrets(&root).join(NEW).exists());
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

        // The public half is made again when it is missing: after a power cut, or a backup.
        std::fs::remove_file(public_at(&root)).unwrap();
        show("a", "pw");
        assert_eq!(std::fs::read_to_string(public_at(&root)).unwrap(), public);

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
        import.pass = export.pass;
        act(&root, &import).unwrap();
        assert_eq!(std::fs::read_to_string(secrets(&root).join(KEY)).unwrap(), key);

        // What it runs as: nobody's id, no group, no new file.
        let ran = age("sh", &["-c", "id -u; id -G; cat \"$0\"; ulimit -d; (echo x >/tmp/vaultd-new) 2>/dev/null; wc -c </tmp/vaultd-new; true", "FD"], "hidden\n", b"").unwrap();
        let _ = std::fs::remove_file("/tmp/vaultd-new");
        let ran = String::from_utf8(ran).unwrap();
        assert_eq!(ran, format!("{AGE}\n{AGE}\nhidden\n{}\n0\n", 768 << 10));
        std::fs::remove_dir_all(root).unwrap();
    }
}
