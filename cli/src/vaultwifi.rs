//! Wi-Fi networks in the vault (T09.16, D09.16), root's half: `vaultd` asks and logs, here is what a
//! saved network is, as a profile of NetworkManager and as an entry.
//!
//! An entry can be made by any program of the user, so no profile is ever taken from one: only the
//! name of the network, the kind of its security and the passphrase are, and what is written from
//! them is written here. A profile that is there keeps all its other settings.
use crate::privd::{quote, replace, tool};
use crate::{sub, vault};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

const DIR: &str = "etc/NetworkManager/system-connections";
/// What has one passphrase for everybody. What is not here has a login of its own, or none at all.
const KINDS: &[&str] = &["wpa-psk", "sae"];
const OWN: &str = "it has a login of its own, or an old kind of security";
const NEW: &str = "[connection]\nid=@ID@\nuuid=@UUID@\ntype=wifi\n\n[wifi]\nssid=@SSID@\nhidden=@HIDDEN@\n\n[ipv4]\nmethod=auto\n\n[ipv6]\nmethod=auto\n";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub ssid: String,
    kind: String,
    psk: String,
    hidden: bool,
}

/// A value of a keyfile, as GLib writes and reads it.
fn escaped(s: &str) -> String {
    let s = s.replace('\\', "\\\\");
    if s.starts_with(' ') { s.replacen(' ', "\\s", 1) } else { s }
}
fn plain(s: &str) -> String {
    let (mut out, mut from) = (String::new(), s.chars());
    while let Some(c) = from.next() {
        out.push(match c {
            '\\' => match from.next() {
                Some('s') => ' ',
                Some('t') => '\t',
                Some('n') => '\n',
                Some('r') => '\r',
                Some(c) => c,
                None => '\\',
            },
            c => c,
        });
    }
    out
}

/// The sections as they are called in a file of today; an older one has the long names.
pub(crate) fn section(line: &str) -> Option<&str> {
    Some(match line.trim().strip_prefix('[')?.strip_suffix(']')? {
        "802-11-wireless" => "wifi",
        "802-11-wireless-security" => "wifi-security",
        other => other,
    })
}

/// The value of `key` in the section `of`.
fn value<'a>(profile: &'a str, of: &str, key: &str) -> Option<&'a str> {
    let mut here = false;
    profile.lines().fold(None, |found, line| {
        if let Some(s) = section(line) {
            here = s == of;
        }
        line.split_once('=').filter(|(k, _)| here && k.trim() == key).map(|(_, v)| v.trim_start()).or(found)
    })
}

/// The name of the network of a profile: the text, or its bytes as numbers. `None`: no Wi-Fi, or no text.
fn ssid(profile: &str) -> Option<String> {
    let raw = value(profile, "wifi", "ssid")?;
    let numbers: Option<Vec<u8>> = raw.trim_end().strip_suffix(';').and_then(|r| r.split(';').map(|n| n.trim().parse().ok()).collect());
    numbers.map_or_else(|| Some(plain(raw).replace("\\;", ";")), |bytes| String::from_utf8(bytes).ok())
}

impl Network {
    /// The network of a profile, or why it cannot be kept.
    fn of(profile: &str, ssid: &str) -> Result<Network, &'static str> {
        let kind = value(profile, "wifi-security", "key-mgmt").unwrap_or("").trim();
        if !KINDS.contains(&kind) {
            return Err(if kind.is_empty() { "it has no passphrase" } else { OWN });
        }
        let psk = value(profile, "wifi-security", "psk").map(plain).ok_or("its passphrase is not saved here")?;
        let hidden = value(profile, "wifi", "hidden").is_some_and(|h| ["true", "1", "yes"].contains(&h.trim()));
        Network { ssid: ssid.into(), kind: kind.into(), psk, hidden }.sound().ok_or("its name or its passphrase has bytes that are no text")
    }

    fn sound(self) -> Option<Network> {
        let text = |s: &str, least, most| (least..=most).contains(&s.len()) && !s.chars().any(char::is_control);
        let least = if self.kind == "sae" { 1 } else { 8 };
        (KINDS.contains(&self.kind.as_str()) && text(&self.ssid, 1, 32) && text(&self.psk, least, 128)).then_some(self)
    }

    /// An entry, without the line of its name. The passphrase comes first, as `passage` has it.
    fn entry(&self) -> String {
        format!("{}\nssid: {}\nkey-mgmt: {}\n{}", self.psk, self.ssid, self.kind, if self.hidden { "hidden: true\n" } else { "" })
    }

    pub fn from_entry(secret: &[u8]) -> Option<Network> {
        let mut lines = std::str::from_utf8(secret).ok()?.split('\n');
        let mut net = Network { psk: lines.next()?.into(), ..Network::default() };
        for line in lines {
            match line.split_once(": ") {
                Some(("ssid", v)) => net.ssid = v.into(),
                Some(("key-mgmt", v)) => net.kind = v.into(),
                Some(("hidden", v)) => net.hidden = v == "true",
                _ => {}
            }
        }
        net.sound()
    }

    /// `profile` with this passphrase, and everything else as it was.
    fn into(&self, profile: &str) -> String {
        let mine = format!("key-mgmt={}\npsk={}\n", self.kind, escaped(&self.psk));
        let (mut here, mut found, mut out) = (false, false, String::new());
        for line in profile.lines() {
            if let Some(s) = section(line) {
                here = s == "wifi-security";
            }
            if here && line.split_once('=').is_some_and(|(k, _)| ["key-mgmt", "psk", "psk-flags"].contains(&k.trim())) {
                continue;
            }
            out += &format!("{line}\n");
            if here && section(line).is_some() {
                found = true;
                out += &mine;
            }
        }
        if found { out } else { format!("{out}\n[wifi-security]\n{mine}") }
    }

    fn new_profile(&self, uuid: &str) -> String {
        // The bytes as numbers: then nothing in the name is a sign of the file.
        let ssid: String = self.ssid.bytes().map(|b| format!("{b};")).collect();
        self.into(&NEW.replace("@UUID@", uuid).replace("@SSID@", &ssid).replace("@HIDDEN@", &self.hidden.to_string()).replace("@ID@", &escaped(&self.ssid)))
    }
}

/// A Wi-Fi profile: the file, the text, the name of the network.
type Profile = (PathBuf, String, String);

/// The profiles of this machine, of the networks that are `wanted`.
fn saved(root: &Path, wanted: impl Fn(&str) -> bool) -> Vec<Profile> {
    let files = std::fs::read_dir(root.join(DIR)).into_iter().flatten().flatten();
    // NetworkManager reads no file whose name starts with a dot either.
    let files = files.filter(|f| f.file_type().is_ok_and(|t| t.is_file()) && !f.file_name().to_string_lossy().starts_with('.'));
    let read = |f: std::fs::DirEntry| {
        let text = std::fs::read_to_string(f.path()).ok()?;
        let name = ssid(&text)?;
        wanted(&name).then(|| (f.path(), text, name))
    };
    let mut found: Vec<_> = files.filter_map(read).collect();
    found.sort();
    found
}

/// The entry of each saved network, or of the one called `only`: its name and its text. And what
/// cannot be kept, a line for each. Two networks that would have one name are numbered.
pub fn entries(root: &Path, only: Option<&str>) -> (Vec<(String, String)>, Vec<String>) {
    let (mut nets, mut said, mut names): (Vec<Network>, Vec<String>, Vec<String>) = Default::default();
    for (_, text, ssid) in &saved(root, |s| only.is_none_or(|o| o == s)) {
        match Network::of(text, ssid) {
            Ok(net) if nets.contains(&net) => {}
            Ok(net) => {
                let name = vault::wifi_name(ssid);
                let same = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name}.{n}") }).find(|n| !names.contains(n));
                names.extend(same);
                nets.push(net);
            }
            Err(why) => said.push(format!("{} is not kept: {why}", quote(ssid))),
        }
    }
    if let Some(only) = only.filter(|_| nets.is_empty() && said.is_empty()) {
        said.push(format!("no network called {} is saved here", quote(only)));
    }
    (names.into_iter().zip(nets).map(|(name, net)| (name, net.entry())).collect(), said)
}

/// What a yes to a `wifi-load` is given to. The words of the question are a summary, and can be the
/// same for something else.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    nets: Vec<String>,
    /// Every profile that these networks had here.
    seen: Vec<Profile>,
    writes: Vec<Profile>,
}

/// The old file while a new one is tried. One that is there from before can be the only copy of a
/// passphrase: `write` could not put it back, or did not come to its end. Root has to look at it.
fn old_file(root: &Path) -> Result<PathBuf, String> {
    let old = root.join(DIR).join(".vault-wifi.old");
    if old.symlink_metadata().is_ok() {
        return Err(format!("{} is the old file of a network, left when it was not put back: nothing is written before root has moved it to its name or removed it", quote(&old.to_string_lossy())));
    }
    Ok(old)
}

/// What giving `nets` back does, for the question, and exactly.
pub fn plan(root: &Path, nets: &[Network]) -> Result<(Vec<String>, Plan), String> {
    if !root.join(DIR).is_dir() {
        return Err("there is no NetworkManager here".into());
    }
    old_file(root)?;
    let names: Vec<String> = nets.iter().map(|n| n.ssid.clone()).collect();
    let seen = saved(root, |s| names.iter().any(|n| n == s));
    let (mut writes, mut fates): (_, [Vec<String>; 6]) = (Vec::new(), Default::default());
    for net in nets {
        let name = quote(&net.ssid);
        if names.iter().filter(|n| **n == net.ssid).count() > 1 {
            if !fates[5].contains(&name) {
                fates[5].push(name);
            }
            continue;
        }
        let (here, mut is): (Vec<_>, [usize; 5]) = (seen.iter().filter(|s| s.2 == net.ssid).collect(), [0; 5]);
        if here.is_empty() {
            let uuid = std::fs::read_to_string("/proc/sys/kernel/random/uuid").map_err(|e| e.to_string())?;
            is[0] += 1;
            writes.push((root.join(DIR).join(format!("{}.nmconnection", uuid.trim())), net.new_profile(uuid.trim()), net.ssid.clone()));
        }
        for (file, text, _) in &here {
            match Network::of(text, &net.ssid) {
                Ok(old) if (&old.psk, &old.kind) == (&net.psk, &net.kind) => is[3] += 1,
                Err(OWN) => is[4] += 1,
                _ => {
                    let told = value(text, "connection", "autoconnect").is_some_and(|a| ["false", "0", "no"].contains(&a.trim()));
                    is[1 + usize::from(told)] += 1;
                    writes.push((file.clone(), net.into(text), net.ssid.clone()));
                }
            }
        }
        for (fate, n) in is.into_iter().enumerate().filter(|(_, n)| *n > 0) {
            fates[fate].push(if here.len() > 1 { format!("{name} ({n} of its {} profiles)", here.len()) } else { name.clone() });
        }
    }
    const SAYS: [&str; 6] = [
        "New here, and THIS MACHINE CONNECTS TO IT BY ITSELF from now on",
        "Saved here with another passphrase or none, WHICH IS REPLACED and not kept; the machine connects by itself",
        "Saved here with another passphrase or none, WHICH IS REPLACED and not kept; the machine connects only when told",
        "Saved here with this passphrase already, nothing changes",
        "Saved here with a login of its own, which stays: nothing changes",
        "NOT DONE, two of these entries are for it: name one of them",
    ];
    let says = SAYS.iter().zip(fates).filter(|(_, names)| !names.is_empty()).map(|(says, names)| format!("{says}: {}", names.join(", "))).collect();
    Ok((says, Plan { nets: names, seen, writes }))
}

/// What came of an `nmcli` with some arguments.
pub enum Said {
    /// The exit status, and the answer with what is on stderr.
    Ended(i32, Vec<u8>),
    Hangs,
    /// This machine has none.
    Absent,
}
type Nmcli<'a> = &'a mut dyn FnMut(&[&str]) -> Said;
/// The exit status that `nmcli` has for this, and for nothing else.
const NOT_RUNNING: i32 = 8;

pub fn nmcli(args: &[&str]) -> Said {
    if !Path::new(tool("nmcli").get_program()).is_absolute() {
        return Said::Absent;
    }
    let mut c = tool("sh");
    c.args(["-c", "exec nmcli \"$@\" 2>&1", "nmcli"]);
    // Less than the 25 s after which D-Bus gives up: `nmcli` says "not running" then, also of a
    // NetworkManager that runs and does not answer.
    let ended = sub::capture_exit(c.args(args), None, 1 << 16, Duration::from_secs(20));
    ended.map_or(Said::Hangs, |(status, out)| Said::Ended(status.code().unwrap_or(-1), out))
}

/// Has NetworkManager take this file, or says why it is not known to have. `nmcli` ends with 0 also
/// for a file that was refused, and names it on stderr. One that was read and is not in the list
/// has the UUID of a profile in another file, which NetworkManager uses instead.
/// `nmcli -s` is not asked for the passphrase: now and then it has none of a profile that has one,
/// and ends with 0 (D09.16).
fn load(file: &str, nmcli: Nmcli) -> Result<(), String> {
    let mut ask = |args: &[&str]| match nmcli(args) {
        Said::Ended(0, out) => Ok(String::from_utf8_lossy(&out).into_owned()),
        Said::Ended(n, out) if out.is_empty() => Err(format!("nmcli ended with {n}")),
        Said::Ended(_, out) => Err(format!("nmcli says {}", quote(String::from_utf8_lossy(&out).trim()))),
        Said::Hangs => Err("no answer in time".into()),
        Said::Absent => Err("there is no nmcli".into()),
    };
    let said = ask(&["connection", "load", file])?;
    if said.contains(file) {
        return Err(format!("nmcli says {}", quote(said.trim())));
    }
    let all = ask(&["-e", "no", "-t", "-f", "FILENAME", "connection", "show"])?;
    if all.lines().any(|l| l == file) { Ok(()) } else { Err("it has no profile from this file".into()) }
}

/// Writes the files, each whole or not at all, and has NetworkManager take them: a file that it does
/// not take is as before then. Nothing is written over what the question did not see: that is looked
/// at again before each file. The error says what was written all the same.
pub fn write(root: &Path, plan: &Plan, nmcli: Nmcli) -> Result<String, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut now = plan.seen.clone();
    if saved(root, |s| plan.nets.iter().any(|n| n == s)) != now {
        return Err("the networks saved here have changed since the question: nothing was changed, ask again".into());
    }
    let dir = root.join(DIR);
    let (new, old) = (dir.join(".vault-wifi"), old_file(root)?);
    let mut stranded = false;
    let (mut done, mut bad, mut late) = (Vec::new(), Vec::new(), 0);
    for write in &plan.writes {
        let (file, text, ssid) = write;
        let name = if plan.writes.iter().filter(|w| w.2 == *ssid).count() == 1 { quote(ssid) } else { format!("{} in {}", quote(ssid), quote(&file.file_name().unwrap_or_default().to_string_lossy())) };
        let there = now.iter().any(|s| s.0 == *file);
        // The old file keeps a name until NetworkManager has the new one.
        let _ = std::fs::remove_file(&old);
        let ready = replace(&new, text).and_then(|()| if there { std::fs::hard_link(file, &old) } else { Ok(()) });
        if !saved(root, |s| s == ssid).iter().eq(now.iter().filter(|s| s.2 == *ssid)) {
            bad.push(format!("{name} has changed since the question: it stays as it is now, and the rest was not done"));
            break;
        }
        if let Err(e) = ready.and_then(|()| std::fs::rename(&new, file)) {
            bad.push(format!("{name} is not written: {e}, and the rest was not done"));
            break;
        }
        let _ = std::fs::File::open(&dir).and_then(|d| d.sync_all()); // without it, a power cut leaves the old one
        let path = file.to_string_lossy();
        let taken = load(&path, nmcli);
        let ours = std::fs::read_to_string(file).is_ok_and(|is| is == *text);
        if taken.is_err() || !ours {
            // Only a clear answer: with any other the file could be one that is refused.
            if matches!(nmcli(&["-g", "RUNNING", "general"]), Said::Ended(NOT_RUNNING, _) | Said::Absent) {
                late += 1;
            } else if !ours {
                bad.push(format!("{name} was changed by something else at the same time: it stays as it is now"));
                continue;
            } else {
                let back = if there { std::fs::rename(&old, file) } else { std::fs::remove_file(file) };
                if let Err(e) = back {
                    stranded = true;
                    bad.push(format!("NetworkManager has not taken {name}, and what was there could not be put back: {e}. {}, and the rest was not done", if there { format!("The old file is {}", quote(&old.to_string_lossy())) } else { format!("The new file is still {}", quote(&path)) }));
                    break;
                }
                nmcli(&["connection", "load", &path]);
                bad.push(format!("NetworkManager has not taken {name}: nothing was changed for it ({})", taken.err().unwrap_or_default()));
                continue;
            }
        }
        now.retain(|s| s.0 != *file);
        now.push(write.clone());
        now.sort();
        done.push(name);
    }
    let _ = std::fs::remove_file(new);
    if !stranded {
        let _ = std::fs::remove_file(old);
    }
    let late = (late > 0).then(|| format!("NetworkManager has not taken {late} of them now: it reads them when it starts"));
    if bad.is_empty() {
        return Ok(late.unwrap_or_default());
    }
    bad.push(if done.is_empty() { format!("nothing {}was written", if stranded { "else " } else { "" }) } else { format!("written: {}", done.join(", ")) });
    bad.extend(late);
    Err(bad.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As NetworkManager 1.58 writes them (nmcli connection add).
    const HOME: &str = "[connection]\nid=A B\nuuid=u1\ntype=wifi\nautoconnect=false\n\n[wifi]\nhidden=true\nmode=infrastructure\nssid=x\\\\;y\\\\z\n\n[wifi-security]\nkey-mgmt=wpa-psk\npsk=\\slead\\\\back;semi#1\n\n[ipv4]\nmethod=auto\ndns=192.0.2.1;\n";

    fn profile(ssid: &str, security: &str) -> String {
        format!("[connection]\nid=x\nuuid=u2\ntype=wifi\n\n[wifi]\nssid={ssid}\n\n{security}")
    }
    fn net(ssid: &str, psk: &str) -> Network {
        Network { ssid: ssid.into(), kind: "wpa-psk".into(), psk: psk.into(), hidden: false }
    }
    fn dir(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("vaultwifi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(DIR)).unwrap();
        root
    }

    #[test]
    fn a_profile_is_read_as_networkmanager_writes_it() {
        assert_eq!(ssid(HOME).unwrap(), "x;y\\z");
        let home = Network::of(HOME, "x;y\\z").unwrap();
        assert_eq!(home, Network { hidden: true, ..net("x;y\\z", " lead\\back;semi#1") });
        for (raw, is) in [("99;97;102;102;195;168;", Some("caff\u{e8}")), ("\\ss1\\\\;2\\\\;", Some(" s1;2;")), ("12", Some("12")), ("300;1;", Some("300;1;")), ("255;254;", None)] {
            assert_eq!(ssid(&profile(raw, "")).as_deref(), is, "{raw}");
        }
        for (security, why) in [("", "no passphrase"), ("[wifi-security]\nkey-mgmt=wpa-eap\n", "a login of its own"), ("[wifi-security]\nkey-mgmt=sae\npsk-flags=1\n", "not saved here"), ("[wifi-security]\nkey-mgmt=wpa-psk\npsk=short\n", "no text")] {
            assert!(Network::of(&profile("x", security), "x").unwrap_err().contains(why), "{security}");
        }
        let old = "[802-11-wireless]\nssid=old\n[802-11-wireless-security]\nkey-mgmt=wpa-psk\npsk=trail   \n";
        assert_eq!(Network::of(old, &ssid(old).unwrap()).unwrap(), net("old", "trail   "));
    }

    #[test]
    fn an_entry_gives_back_what_it_was_made_of_and_nothing_else() {
        for n in [net("x;y\\z", " a\\b #=: "), Network { hidden: true, kind: "sae".into(), ..net(" caff\u{e8} ", "p") }] {
            assert_eq!(Network::from_entry(n.entry().as_bytes()), Some(n.clone()));
            let new = n.new_profile("u");
            assert_eq!(Network::of(&new, &ssid(&new).unwrap()), Ok(n.clone()), "{new}");
            assert_eq!(plain(value(&new, "connection", "id").unwrap()), n.ssid);
        }
        // What somebody else put into an entry: nothing of it is a line of a profile.
        let bad = |entry: &str| assert_eq!(Network::from_entry(entry.as_bytes()), None, "{entry:?}");
        for entry in ["", "12345678", "12345678\nssid: x\n", "12345678\nssid: x\nkey-mgmt: wpa-eap\n", "1234567\nssid: x\nkey-mgmt: wpa-psk\n", "12345678\nssid: a\rb\nkey-mgmt: wpa-psk\n", "12345678\nssid: \nkey-mgmt: sae\n"] {
            bad(entry);
        }
        bad(&format!("12345678\nssid: {}\nkey-mgmt: sae\n", "x".repeat(33)));
        let new = Network::from_entry(b"12345678\nssid: x\nkey-mgmt: sae\n[vpn]\nautoconnect: no\n").unwrap().new_profile("u");
        assert!(!new.contains("vpn") && !new.contains("autoconnect"));
    }

    #[test]
    fn a_saved_network_is_named_in_the_question_and_keeps_its_other_settings() {
        let root = dir("plan");
        let put = |name: &str, text: &str| std::fs::write(root.join(DIR).join(name), text).unwrap();
        let (says, writes) = plan(&root, &[net("new", "12345678")]).unwrap();
        assert!(says[0].starts_with("New here, and THIS MACHINE CONNECTS TO IT BY ITSELF") && says[0].ends_with(": new") && writes.writes.len() == 1);
        put("A B.nmconnection", HOME);
        put(".vault-wifi", HOME);
        let same = Network::of(HOME, "x;y\\z").unwrap();
        let (says, writes) = plan(&root, &[same.clone()]).unwrap();
        assert!(says[0].contains("already, nothing changes: ") && writes.writes.is_empty());
        let (says, writes) = plan(&root, &[net("x;y\\z", "another \\ one")]).unwrap();
        assert!(says[0].contains("WHICH IS REPLACED") && says[0].contains("only when told: "), "{says:?}");
        // Without a NetworkManager that runs, the file is there all the same, and only it.
        assert!(write(&root, &writes, &mut |_| Said::Ended(NOT_RUNNING, vec![])).unwrap().contains("reads them when it starts"));
        assert_eq!(std::fs::read_dir(root.join(DIR)).unwrap().count(), 1);
        let now = std::fs::read_to_string(root.join(DIR).join("A B.nmconnection")).unwrap();
        assert_eq!(now, HOME.replace("psk=\\slead\\\\back;semi#1", "psk=another \\\\ one"));
        // An open network gets a passphrase; one with a login of its own stays; two for one are none.
        put("open", &profile("open", ""));
        put("work", &profile("work", "[wifi-security]\nkey-mgmt=wpa-eap\n"));
        let (_, writes) = plan(&root, &[net("open", "12345678")]).unwrap();
        assert_eq!(Network::of(&writes.writes[0].1, "open"), Ok(net("open", "12345678")));
        let (says, writes) = plan(&root, &[net("work", "12345678"), net("n", "12345678"), net("n", "87654321"), net("a", "12345678"), net("b c", "12345678")]).unwrap();
        assert_eq!((says.len(), writes.writes.len()), (3, 2));
        assert!(says[0].ends_with(": a, \"b c\"") && says[1].contains("login of its own, which stays") && says[2].starts_with("NOT DONE") && says[2].ends_with(": n"), "{says:?}");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// What NetworkManager has in its memory, by file, and which files it takes. As with the real one
    /// `nmcli` ends well when a file is refused, names it, and forgets one that is gone.
    #[derive(Default)]
    struct Manager {
        has: Vec<String>,
        refuses: &'static str,
        fails: bool,
    }
    impl Manager {
        fn ask(&mut self, args: &[&str]) -> Said {
            let said: String = match args {
                ["connection", "load", file] => {
                    let text = std::fs::read_to_string(file).ok();
                    if text.as_ref().is_some_and(|t| !self.refuses.is_empty() && t.contains(self.refuses)) {
                        return Said::Ended(i32::from(self.fails), format!("Could not load file '{file}'\n").into());
                    }
                    self.has.retain(|h| h != file);
                    self.has.extend(text.map(|_| file.to_string()));
                    // What it says after an upgrade is no refusal.
                    "Warning: nmcli (2) and NetworkManager (1) versions don't match.\n".into()
                }
                ["-e", "no", "-t", "-f", "FILENAME", "connection", "show"] => self.has.iter().map(|h| format!("{h}\n")).collect(),
                ["-g", "RUNNING", "general"] => "running\n".into(),
                other => panic!("{other:?}"),
            };
            Said::Ended(0, said.into_bytes())
        }
    }

    #[test]
    fn a_yes_is_for_the_files_that_were_seen_and_one_that_is_refused_is_as_before() {
        let root = dir("write");
        let at = |name: &str| root.join(DIR).join(name);
        let is = |name: &str| std::fs::read_to_string(at(name)).unwrap();
        let home = |psk: &str| profile("Home", &format!("[wifi-security]\nkey-mgmt=wpa-psk\npsk={psk}\n"));
        let put = |name: &str, text: &str| std::fs::write(at(name), text).unwrap();
        let files = || std::fs::read_dir(root.join(DIR)).unwrap().count();
        let asks = |nets: &[Network]| plan(&root, nets).unwrap();
        let give = |yes: &Plan, m: &mut Manager| write(&root, yes, &mut |args| m.ask(args));
        let kept = net("Home", "of the vault");

        // Two profiles of one network: the question says so. The same words for another set of files,
        // or for other texts, are another plan.
        put("a", &home("11111111"));
        put("b", &home("22222222"));
        let (says, yes) = asks(&[kept.clone()]);
        assert!(says[0].ends_with(": Home (2 of its 2 profiles)") && yes.writes.len() == 2, "{says:?}");
        std::fs::rename(at("b"), at("c")).unwrap();
        for changed in ["22222222", "33333333"] {
            put("c", &home(changed));
            assert_eq!(asks(&[kept.clone()]).0, says);
            assert!(give(&yes, &mut Manager::default()).unwrap_err().contains("nothing was changed, ask again"));
            assert_eq!((is("a"), is("c")), (home("11111111"), home(changed)));
        }
        // One more is no longer what was asked, nor one less.
        std::fs::remove_file(at("c")).unwrap();
        assert!(give(&yes, &mut Manager::default()).is_err());

        // It is taken; and a passphrase that is there already is in one of two only.
        assert_eq!(give(&asks(&[kept.clone()]).1, &mut Manager::default()), Ok(String::new()));
        assert_eq!((is("a"), files()), (home("of the vault"), 1));
        put("b", &home("22222222"));
        let (says, _) = asks(&[kept.clone()]);
        assert!(says[0].ends_with(": Home (1 of its 2 profiles)") && says[1].ends_with("nothing changes: Home (1 of its 2 profiles)"), "{says:?}");
        std::fs::remove_file(at("b")).unwrap();

        // Changed after the first look, while another one is written: the rest is not done.
        put("a", &home("11111111"));
        let (_, yes) = asks(&[net("New", "12345678"), kept.clone()]);
        let mut m = Manager::default();
        let e = write(&root, &yes, &mut |args| { put("a", &home("33333333")); m.ask(args) }).unwrap_err();
        assert!(e.starts_with("Home has changed since the question") && e.ends_with("written: New"), "{e}");
        assert_eq!((is("a"), files()), (home("33333333"), 2));
        // The same for a network that was new.
        let (_, yes) = asks(&[net("New", "87654321"), net("Newer", "12345678")]);
        let e = write(&root, &yes, &mut |args| { put("z", &profile("Newer", "")); m.ask(args) }).unwrap_err();
        assert!(e.starts_with("Newer has changed") && e.ends_with("written: New"), "{e}");
        assert_eq!((is("z"), files()), (profile("Newer", ""), 3));
        std::fs::remove_file(at("z")).unwrap();

        // Refused, and the old profile is found with its UUID and its file: the old file is back, a
        // new one is gone, and what else was asked for is done.
        for fails in [true, false] {
            put("a", &home("11111111"));
            let mut m = Manager { fails, ..Manager::default() };
            m.ask(&["connection", "load", &at("a").to_string_lossy()]);
            m.refuses = "of the vault";
            let (_, yes) = asks(&[kept.clone(), net("New", if fails { "aaaaaaaa" } else { "bbbbbbbb" }), net("Newest", "of the vault")]);
            let e = give(&yes, &mut m).unwrap_err();
            assert!(e.starts_with("NetworkManager has not taken Home: nothing was changed for it (nmcli says \"Could not load file '") && e.contains("; NetworkManager has not taken Newest: nothing") && e.ends_with("; written: New"), "{e}");
            assert_eq!((is("a"), files(), m.has.len()), (home("11111111"), 2, 2));
        }
        // It took it, says nmcli, and uses another file for this profile.
        let (_, yes) = asks(&[kept.clone()]);
        let mut m = Manager::default();
        let e = write(&root, &yes, &mut |args| if args[0] == "-e" { Said::Ended(0, b"/run/x\n".to_vec()) } else { m.ask(args) }).unwrap_err();
        assert!(e.ends_with("Home: nothing was changed for it (it has no profile from this file); nothing was written") && is("a") == home("11111111"), "{e}");
        // It hangs, or fails and does not say why (1 is a D-Bus that is not there): nobody knows that
        // it does not run. That it does not, or that there is none, is known: the file stays.
        for (said, stays) in [((|| Said::Hangs) as fn() -> Said, false), (|| Said::Ended(1, vec![]), false), (|| Said::Ended(-1, vec![]), false), (|| Said::Ended(0, vec![]), false), (|| Said::Absent, true), (|| Said::Ended(NOT_RUNNING, vec![]), true)] {
            let (_, yes) = asks(&[kept.clone()]);
            let is_ok = write(&root, &yes, &mut |_| said());
            assert_eq!((is_ok.is_ok(), is("a")), (stays, home(if stays { "of the vault" } else { "11111111" })), "{is_ok:?}");
            put("a", &home("11111111"));
        }
        let (_, yes) = asks(&[kept.clone()]);
        // Refused, but it is not our file any more.
        let e = write(&root, &yes, &mut |args| { put("a", &home("44444444")); m.refuses = "4444"; m.ask(args) }).unwrap_err();
        assert!(e.contains("changed by something else") && is("a") == home("44444444"), "{e}");
        assert_eq!(files(), 2);

        // An old file that was not put back is the only copy: nothing goes over it, asked before or not.
        let (_, yes) = asks(&[kept.clone()]);
        put(".vault-wifi.old", &home("55555555"));
        for e in [plan(&root, &[kept.clone()]).unwrap_err(), give(&yes, &mut m).unwrap_err()] {
            assert!(e.contains(".vault-wifi.old is the old file of a network"), "{e}");
        }
        assert_eq!((is("a"), is(".vault-wifi.old")), (home("44444444"), home("55555555")));
        std::fs::remove_file(at(".vault-wifi.old")).unwrap();
        // Its name is taken by a directory meanwhile, so it cannot be put back: said, with the name.
        let (_, yes) = asks(&[kept.clone(), net("Last", "12345678")]);
        let e = write(&root, &yes, &mut |_| {
            let _ = std::fs::remove_file(at(".vault-wifi.old"));
            let _ = std::fs::create_dir(at(".vault-wifi.old"));
            Said::Hangs
        }).unwrap_err();
        assert!(e.contains("could not be put back") && e.contains(".vault-wifi.old, and the rest was not done; nothing else was written") && at(".vault-wifi.old").exists(), "{e}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_network_with_a_passphrase_is_an_entry_with_a_name_of_its_own() {
        let root = dir("entries");
        let put = |name: &str, text: &str| std::fs::write(root.join(DIR).join(name), text).unwrap();
        let psk = |psk: &str| format!("[wifi-security]\nkey-mgmt=wpa-psk\npsk={psk}\n");
        put("1", &profile("a/b", &psk("11111111")));
        put("2", &profile("a_b", &psk("22222222")));
        put("3", &profile("a/b", &psk("11111111")));
        put("4", &profile("free", ""));
        put("5", "[connection]\ntype=ethernet\n");
        let (all, said) = entries(&root, None);
        assert_eq!(all, [("wifi/a_b".to_string(), "11111111\nssid: a/b\nkey-mgmt: wpa-psk\n".to_string()), ("wifi/a_b.2".into(), "22222222\nssid: a_b\nkey-mgmt: wpa-psk\n".into())]);
        assert_eq!(said, ["free is not kept: it has no passphrase"]);
        assert_eq!(entries(&root, Some("a_b")).0[0].1.lines().next(), Some("22222222"));
        assert_eq!(entries(&root, Some("x")), (vec![], vec!["no network called x is saved here".into()]));
        std::fs::remove_dir_all(root).unwrap();
    }
}
