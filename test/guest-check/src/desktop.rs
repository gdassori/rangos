//! F138: the services of the desktop follow the desktop, on an installed system with the
//! desktop (test/desktop-installed.sh): enabled with it, off when it goes, and what a person
//! set (a service turned off, a link set by hand) survives operations that are not about it.
//!
//! Parts, by `more[0]`: `present` (after the installation), `removed` (after `ao rm` of the
//! desktop), `restored` (after `ao add` of it).
use crate::machine::{root, run};
use crate::Report;

const LINK: &str = "/etc/runlevels/default/bluetooth";

fn link() -> Result<String, String> {
    let said = root(&["sh", "-c", &format!("if [ -L {LINK} ]; then readlink {LINK}; elif [ -e {LINK} ]; then echo other; else echo none; fi")])?;
    Ok(said.trim().to_string())
}

/// What is in /etc is recorded as a person would, so that `rang apply` is not refused by what
/// the test itself left there (the test's own files, and a link turned off or set by hand).
fn record_etc() -> Result<(), String> {
    let script = "git -C /etc add -A; if ! git -C /etc diff --cached --quiet; then git -C /etc -c user.name=root -c user.email=root@localhost commit -q -m 'test: by hand'; fi";
    root(&["sh", "-euc", script]).map(drop)
}

pub fn services(_machine: &crate::machine::Machine, report: &mut Report, more: &[&str]) -> Result<(), String> {
    let mode = more.first().copied().ok_or("desktop-services needs a part: present, removed or restored")?;
    match mode {
        "present" => {
            let script = root(&["sh", "-c", "[ -x /etc/init.d/bluetooth ] && echo yes || echo no"])?.trim().to_string();
            let at = link()?;
            report.check("F138: the service of bluetooth is enabled with the desktop", at == "/etc/init.d/bluetooth" && script == "yes", &format!("link {at}, init script {script}"));
            // The person turns it off. An operation that is not about the desktop leaves it off.
            root(&["rm", "-f", LINK])?;
            let ran = run(&["ao", "--yes", "add", "htop"])?;
            let at = link()?;
            report.check("F138: a service the person turned off stays off through an unrelated ao add", ran.code == Some(0) && at == "none", &format!("{}\nlink {at}", ran.told()));
            record_etc()?;
            let ran = run(&["rang", "apply"])?;
            let at = link()?;
            report.check("F138: ... and through rang apply", ran.code == Some(0) && at == "none", &format!("{}\nlink {at}", ran.told()));
            root(&["ln", "-s", "/etc/init.d/bluetooth", LINK])?;
            record_etc()?;
            let ran = run(&["ao", "--yes", "rm", "htop"])?;
            let at = link()?;
            report.check("F138: and a link the person set stays through the removal too", ran.code == Some(0) && at == "/etc/init.d/bluetooth", &format!("{}\nlink {at}", ran.told()));
        }
        "removed" => {
            let at = link()?;
            report.check("F138: after ao rm of the desktop the service of bluetooth is gone", at == "none", &format!("link {at}"));
            let status = root(&["git", "-C", "/etc", "status", "--porcelain", "--untracked-files=all", "--", "runlevels/default/bluetooth"])?;
            report.check("F138: ... and its removal is recorded in /etc", status.trim().is_empty(), &status);
            record_etc()?;
            let ran = run(&["rang", "apply"])?;
            let at = link()?;
            report.check("F138: rang apply does not turn it on again without the desktop", ran.code == Some(0) && at == "none", &format!("{}\nlink {at}", ran.told()));
        }
        "restored" => {
            let at = link()?;
            report.check("F138: ao add of the desktop enables the service again", at == "/etc/init.d/bluetooth", &format!("link {at}"));
        }
        other => return Err(format!("desktop-services: unknown part {other}")),
    }
    Ok(())
}
