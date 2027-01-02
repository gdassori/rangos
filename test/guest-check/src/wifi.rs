//! A Wi-Fi link that is lost (F116), with the simulated radio of test/wifi.sh:
//!
//! - `wifi-lost <network> <file with the group of the radio>`, joined to the network: out of range and
//!   back it joins again by itself, whenever the last scan was, and also if NetworkManager is late; it
//!   does not when its profile says so, or when the person has left it;
//! - `wifi-refused`, after a wrong passphrase: nobody tries it again.
use crate::machine::{root, Machine};
use crate::Report;
use std::time::{Duration, Instant};

/// Joined again within so many seconds after the network is back: 13 to 20 s were measured, 86 s and
/// more with iwd's own settings. iwd looks for it about 13 and 40 s after that.
const AGAIN: f64 = 60.0;
/// So long a network that must not be joined is watched: longer than iwd leaves an access point alone.
const LEFT: f64 = 40.0;
/// A scan in the kernel's list is forgotten after 30 s.
const OLD: Duration = Duration::from_secs(35);
const AWAY: Duration = Duration::from_secs(5);
/// Longer than it takes to lose the link, and iwd to try the access point that has gone.
const LATE: Duration = Duration::from_secs(4);

struct Link<'a> {
    m: &'a Machine,
    net: &'a str,
    range: &'a str,
}

/// Whether wlan0 is joined to the network, in the lines of `nmcli -t device`.
fn is_joined(devices: &str, net: &str) -> bool {
    devices.lines().any(|l| l.strip_prefix("wlan0:wifi:connected:") == Some(net))
}

/// The last attempt of iwd to join anything.
fn attempt(log: &str) -> Option<&str> {
    log.lines().rfind(|l| l.contains("iwd: event: connect-info"))
}

/// The log, as long as it has anything of iwd: without that, no attempt would mean nothing.
fn log() -> Result<String, String> {
    Some(root(&["logread"])?).filter(|l| attempt(l).is_some()).ok_or("the log has no attempt of iwd".into())
}

impl Link<'_> {
    fn nmcli(&self, args: &[&str]) -> Result<String, String> {
        root(&[&["timeout", "60", "nmcli"], args].concat())
    }

    fn joined(&self) -> bool {
        self.nmcli(&["-t", "-e", "no", "device"]).is_ok_and(|d| is_joined(&d, self.net))
    }

    fn with_address(&self) -> bool {
        self.joined() && root(&["ip", "-4", "addr", "show", "wlan0"]).is_ok_and(|a| a.contains("inet "))
    }

    fn in_range(&self, yes: bool) -> Result<(), String> {
        std::fs::write(self.range, if yes { "1" } else { "2" }).map_err(|e| format!("{}: {e}", self.range))
    }

    /// Out of range until the link is lost and some seconds more.
    fn lose(&self, late: bool) -> Result<(), String> {
        if !self.m.until(30.0, || self.with_address()) {
            return Err(format!("there is no link to lose:\n{}", self.nmcli(&["device"])?));
        }
        let before = log()?;
        let manager = root(&["pidof", "NetworkManager"])?;
        if late {
            root(&["kill", "-STOP", manager.trim()])?;
        }
        let gone = self.in_range(false);
        if late {
            std::thread::sleep(LATE);
            root(&["kill", "-CONT", manager.trim()])?;
        }
        gone?;
        let lost = self.m.until(60.0, || !self.joined());
        std::thread::sleep(AWAY);
        self.in_range(true)?;
        let tried = attempt(&log()?) != attempt(&before);
        println!("out of range; iwd tried the access point that had gone: {}", if tried { "yes" } else { "no" });
        if lost { Ok(()) } else { Err("the link was not lost".into()) }
    }

    fn comes_back(&self, report: &mut Report, what: &str) -> Result<(), String> {
        let back = Instant::now();
        let good = self.m.until(AGAIN, || self.with_address());
        println!("after {} s", back.elapsed().as_secs());
        report.check(&format!("{what}: back in range it joins again by itself"), good, &self.nmcli(&["device"])?);
        // The next check has a link to lose all the same.
        if !good {
            self.up();
        }
        Ok(())
    }

    /// As the person does it. The first attempt can meet what is left of one before.
    fn up(&self) {
        self.m.until(30.0, || self.nmcli(&["connection", "up", self.net]).is_ok());
    }

    fn stays_out(&self, report: &mut Report, what: &str) {
        let came = self.m.until(LEFT, || self.joined());
        report.check(what, !came, "it was joined");
    }
}

pub fn lost(m: &Machine, report: &mut Report, more: &[&str]) -> Result<(), String> {
    let [net, range] = more else { return Err("wifi-lost wants a network and the file with the group of the radio".into()) };
    let link = Link { m, net, range };
    std::thread::sleep(OLD);
    link.lose(false)?;
    link.comes_back(report, "a link lost 35 s after a scan")?;
    for (late, what) in [(false, "a link lost right after a scan (F116)"), (true, "the same, and NetworkManager hears of it late")] {
        link.nmcli(&["device", "wifi", "list", "--rescan", "yes"])?;
        link.lose(late)?;
        link.comes_back(report, what)?;
    }

    link.nmcli(&["connection", "modify", net, "connection.autoconnect", "no"])?;
    link.lose(false)?;
    link.stays_out(report, "a network whose profile has autoconnect off is not joined again");
    link.nmcli(&["connection", "modify", net, "connection.autoconnect", "yes"])?;
    link.up();
    if !m.until(30.0, || link.with_address()) {
        return Err(format!("the network could not be joined again:\n{}", link.nmcli(&["device"])?));
    }
    link.nmcli(&["device", "disconnect", "wlan0"])?;
    link.stays_out(report, "a network the person has left (nmcli device disconnect) is not joined again");
    link.up();
    Ok(())
}

pub fn refused(m: &Machine, report: &mut Report) -> Result<(), String> {
    let before = log()?;
    let tried = m.until(LEFT, || log().is_ok_and(|now| attempt(&now) != attempt(&before)));
    report.check("nobody tries a refused passphrase again", !tried, attempt(&log()?).unwrap_or_default());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_is_this_network_on_this_radio() {
        assert!(is_joined("lo:loopback:connected (externally):lo\nwlan0:wifi:connected:net a\n", "net a"));
        for other in ["wlan0:wifi:connected:net ab\n", "wlan0:wifi:connecting (configuring):net a\n", "wlan1:wifi:connected:net a\n", "wlan0:wifi:disconnected:\n", ""] {
            assert!(!is_joined(other, "net a"), "{other}");
        }
    }

    #[test]
    fn the_last_attempt_is_found() {
        let one = "9:00:01 iwd: event: connect-info, ssid: a\n9:00:02 iwd: event: state, old: x\n";
        assert_eq!(attempt(one), Some("9:00:01 iwd: event: connect-info, ssid: a"));
        assert_eq!(attempt(&format!("{one}9:00:03 iwd: event: connect-info, ssid: a\n")), Some("9:00:03 iwd: event: connect-info, ssid: a"));
        assert_eq!(attempt("9:00:02 iwd: event: state, old: x\n"), None);
    }
}
