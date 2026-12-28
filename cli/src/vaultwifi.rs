//! Wi-Fi networks in the vault (T09.16, D09.16), root's half: `vaultd` asks and logs, here is what a
//! saved network is, as a profile of NetworkManager and as an entry.
//!
//! An entry can be made by any program of the user, so no profile is ever taken from one: only the
//! name of the network, the kind of its security and the passphrase are, and what is written from
//! them is written here. A profile that is there keeps all its other settings.
use crate::privd::{quote, replace, tool};
use crate::{sub, vault};
use std::path::{Path, PathBuf};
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
fn section(line: &str) -> Option<&str> {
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

/// The Wi-Fi profiles of this machine: the file, the text, the name of the network.
fn saved(root: &Path) -> Vec<(PathBuf, String, String)> {
    let files = std::fs::read_dir(root.join(DIR)).into_iter().flatten().flatten();
    // NetworkManager reads no file whose name starts with a dot either.
    let files = files.filter(|f| f.file_type().is_ok_and(|t| t.is_file()) && !f.file_name().to_string_lossy().starts_with('.'));
    let read = |f: std::fs::DirEntry| {
        let text = std::fs::read_to_string(f.path()).ok()?;
        let name = ssid(&text)?;
        Some((f.path(), text, name))
    };
    let mut found: Vec<_> = files.filter_map(read).collect();
    found.sort();
    found
}

/// The entry of each saved network, or of the one called `only`: its name and its text. And what
/// cannot be kept, a line for each. Two networks that would have one name are numbered.
pub fn entries(root: &Path, only: Option<&str>) -> (Vec<(String, String)>, Vec<String>) {
    let (mut nets, mut said, mut names): (Vec<Network>, Vec<String>, Vec<String>) = Default::default();
    for (_, text, ssid) in saved(root).iter().filter(|s| only.is_none_or(|o| o == s.2)) {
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

/// The files to write, and their text.
type Writes = Vec<(PathBuf, String)>;

/// What giving `nets` back does, for the question, and the files to write. It is made again after
/// the yes: when it says something else then, nothing is written.
pub fn plan(root: &Path, nets: &[Network]) -> Result<(Vec<String>, Writes), String> {
    if !root.join(DIR).is_dir() {
        return Err("there is no NetworkManager here".into());
    }
    let (saved, mut writes, mut fates): (_, Writes, [Vec<String>; 6]) = (saved(root), Vec::new(), Default::default());
    for net in nets {
        let mut is = |fate: usize| {
            let name = quote(&net.ssid);
            if !fates[fate].contains(&name) {
                fates[fate].push(name);
            }
        };
        if nets.iter().filter(|other| other.ssid == net.ssid).count() > 1 {
            is(5);
            continue;
        }
        let here: Vec<_> = saved.iter().filter(|s| s.2 == net.ssid).collect();
        if here.is_empty() {
            let uuid = std::fs::read_to_string("/proc/sys/kernel/random/uuid").map_err(|e| e.to_string())?;
            is(0);
            writes.push((root.join(DIR).join(format!("{}.nmconnection", uuid.trim())), net.new_profile(uuid.trim())));
        }
        for (file, text, _) in here {
            match Network::of(text, &net.ssid) {
                Ok(old) if (&old.psk, &old.kind) == (&net.psk, &net.kind) => is(3),
                Err(OWN) => is(4),
                _ => {
                    let told = value(text, "connection", "autoconnect").is_some_and(|a| ["false", "0", "no"].contains(&a.trim()));
                    is(1 + usize::from(told));
                    writes.push((file.clone(), net.into(text)));
                }
            }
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
    Ok((SAYS.iter().zip(fates).filter(|(_, names)| !names.is_empty()).map(|(says, names)| format!("{says}: {}", names.join(", "))).collect(), writes))
}

/// Writes the files and has NetworkManager read them. A file is changed whole or not at all.
pub fn write(root: &Path, writes: Writes) -> Result<String, String> {
    let dir = root.join(DIR);
    let mut unread = 0;
    for (file, text) in writes {
        let new = dir.join(".vault-wifi");
        replace(&new, &text).and_then(|()| std::fs::rename(&new, &file)).and_then(|()| std::fs::File::open(&dir)?.sync_all()).map_err(|e| format!("{}: {e}", dir.display()))?;
        let nmcli = |args: &[&str]| sub::capture(tool("nmcli").args(args).stderr(std::process::Stdio::null()), 4096, Duration::from_secs(20));
        nmcli(&["connection", "load", &file.to_string_lossy()]);
        // It exits 0 also for a file it did not take.
        let uuid = value(&text, "connection", "uuid").unwrap_or("").trim();
        if !nmcli(&["-g", "connection.uuid", "connection", "show", "uuid", uuid]).is_some_and(|(done, is)| done && String::from_utf8_lossy(&is).trim() == uuid) {
            unread += 1;
        }
    }
    Ok(if unread == 0 { String::new() } else { format!("NetworkManager has not taken {unread} of them now: it reads them when it starts") })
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
        assert!(says[0].starts_with("New here, and THIS MACHINE CONNECTS TO IT BY ITSELF") && says[0].ends_with(": new") && writes.len() == 1);
        put("A B.nmconnection", HOME);
        put(".vault-wifi", HOME);
        let same = Network::of(HOME, "x;y\\z").unwrap();
        let (says, writes) = plan(&root, &[same.clone()]).unwrap();
        assert!(says[0].contains("already, nothing changes: ") && writes.is_empty());
        let (says, writes) = plan(&root, &[net("x;y\\z", "another \\ one")]).unwrap();
        assert!(says[0].contains("WHICH IS REPLACED") && says[0].contains("only when told: "), "{says:?}");
        // Without a NetworkManager that runs, the file is there all the same, and only it.
        write(&root, writes).unwrap();
        assert_eq!(std::fs::read_dir(root.join(DIR)).unwrap().count(), 1);
        let now = std::fs::read_to_string(root.join(DIR).join("A B.nmconnection")).unwrap();
        assert_eq!(now, HOME.replace("psk=\\slead\\\\back;semi#1", "psk=another \\\\ one"));
        // An open network gets a passphrase; one with a login of its own stays; two for one are none.
        put("open", &profile("open", ""));
        put("work", &profile("work", "[wifi-security]\nkey-mgmt=wpa-eap\n"));
        let (_, writes) = plan(&root, &[net("open", "12345678")]).unwrap();
        assert_eq!(Network::of(&writes[0].1, "open"), Ok(net("open", "12345678")));
        let (says, writes) = plan(&root, &[net("work", "12345678"), net("n", "12345678"), net("n", "87654321"), net("a", "12345678"), net("b c", "12345678")]).unwrap();
        assert_eq!((says.len(), writes.len()), (3, 2));
        assert!(says[0].ends_with(": a, \"b c\"") && says[1].contains("login of its own, which stays") && says[2].starts_with("NOT DONE") && says[2].ends_with(": n"), "{says:?}");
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
