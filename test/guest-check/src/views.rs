//! F162 and F65: the views of the product, as the account finds them on a fresh system.
//!
//! - `views-image`, on the live medium of the desktop, before the test changes anything there
//!   (test/vw_gui.py): they are in the image, and have their data on a machine without a radio whose
//!   log is in memory;
//! - `views-session`, in its session, right after the window of a terminal was closed that had a view in
//!   it: a view ends with its terminal, and a view of the account wins over one of the product;
//! - `views-disk`, on an installed disk (test/view-root.py): the installer has put them there, `syslog`
//!   reads the file of the log, and Unmount of `disk` goes from the row to the broker.
use crate::machine::{password, root, shown, Machine};
use crate::{question, Report};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

const VIEWS: [(&str, &str); 5] = [
    ("disk", include_str!("../../../views/examples/disk.view")),
    ("processes", include_str!("../../../views/examples/processes.view")),
    ("services", include_str!("../../../views/examples/services.view")),
    ("syslog", include_str!("../../../views/examples/syslog.view")),
    ("wifi", include_str!("../../../views/examples/wifi.view")),
];

/// `/usr/share/<product>/views`. An installed disk does not have the name of the product in its
/// os-release (F63).
fn directory() -> Result<PathBuf, String> {
    let share = std::fs::read_dir("/usr/share").map_err(|e| format!("/usr/share: {e}"))?;
    share.flatten().map(|d| d.path().join("views")).find(|p| p.join("disk.view").is_file()).ok_or("no views below /usr/share".into())
}

/// The name of the product in the paths.
pub fn product() -> Result<String, String> {
    Ok(directory()?.parent().and_then(|p| p.file_name()).ok_or("no name of the product")?.to_string_lossy().into_owned())
}

/// They are there as they are in the source, root's, and there is no other.
fn there(report: &mut Report) -> Result<(), String> {
    let dir = directory()?;
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        let meta = entry.path().symlink_metadata().map_err(|e| e.to_string())?;
        let text = std::fs::read(entry.path()).map_err(|e| e.to_string())?;
        found.push((entry.file_name().to_string_lossy().into_owned(), meta.is_file(), meta.mode() & 0o7777, meta.uid(), meta.gid(), text));
    }
    found.sort();
    let want: Vec<_> = VIEWS.iter().map(|(name, text)| (format!("{name}.view"), true, 0o644, 0, 0, text.as_bytes().to_vec())).collect();
    let told: Vec<String> = found.iter().map(|(name, file, mode, uid, gid, text)| format!("{name}: a file: {file}, {mode:o} {uid}:{gid}, {} bytes", text.len())).collect();
    report.check("F162: the five views of the product are there as they are in the source, root's and mode 644, and no other", found == want, &told.join("\n"));
    Ok(())
}

/// Each of them has its data for the account without root. What `syslog` and `wifi` printed.
fn have_their_data(m: &Machine, report: &mut Report, line: &str) -> Result<(String, String), String> {
    m.end(m.start(&format!("logger -t f162 '{line}'"))?, 10.0)?;
    let mut said = Vec::new();
    for (name, _) in VIEWS {
        let ended = m.end(m.start(&format!("vw run --once {name}"))?, 30.0)?;
        report.check(&format!("F162: vw run --once {name} has its data here, for the account without root"), ended.code == Some(0), &ended.told());
        said.push(ended.said);
    }
    let wifi = said.pop().unwrap_or_default();
    let syslog = said.pop().unwrap_or_default();
    report.check("F162: syslog shows the log of this system", syslog.contains(&format!("f162: {line}")), &syslog);
    Ok((syslog, wifi))
}

pub fn image(m: &Machine, report: &mut Report) -> Result<(), String> {
    there(report)?;
    let (_, wifi) = have_their_data(m, report, "a line in memory")?;
    report.check("F162: wifi says that there is no card", wifi.contains("text Card\n  missing\n"), &wifi);
    Ok(())
}

/// Runs a command of the account to its end, and wants it to succeed.
pub fn user(m: &Machine, command: &str) -> Result<String, String> {
    let ended = m.end(m.start(command)?, 30.0)?;
    if ended.code == Some(0) { Ok(ended.said) } else { Err(format!("{command}\n{}", ended.told())) }
}

// --- in tmux ---------------------------------------------------------------------------------------

/// A tmux server of this check's own, with one window.
struct Tmux<'a>(&'a Machine);

impl Tmux<'_> {
    fn run(&self, words: &str) -> Result<String, String> {
        user(self.0, &format!("tmux -u -L guest-check {words}"))
    }

    fn sees(&self, text: &str) -> Result<(), String> {
        let mut screen = String::new();
        let came = self.0.until(30.0, || {
            screen = self.run("capture-pane -p").unwrap_or_else(|e| e);
            screen.contains(text)
        });
        if came { Ok(()) } else { Err(format!("not on the screen of the view: {text}\n{screen}")) }
    }

    /// A key, once what it needs is on the screen: before the rows are there it has nothing to move in.
    fn key(&self, needs: &str, keys: &str) -> Result<(), String> {
        self.sees(needs)?;
        self.run(&format!("send-keys {keys}")).map(drop)
    }
}

/// `disk`, by its name: its Unmount, from the row to the broker and the person.
pub fn disk(m: &mut Machine, report: &mut Report) -> Result<(), String> {
    let password = password()?;
    there(report)?;
    have_their_data(m, report, "a line in the file")?;
    let at = "/boot/efi";
    let mounted = || std::fs::read_to_string("/proc/mounts").is_ok_and(|all| all.lines().any(|l| l.split(' ').nth(1) == Some(at)));
    if !mounted() {
        return Err(format!("nothing is mounted at {at}"));
    }
    let view = Tmux(m);
    view.run("new-session -d -x 110 -y 30 'vw run disk; sleep 1000'")?;
    view.key(at, "/")?;
    view.run("send-keys -l boot/efi")?;
    view.key(" 1/", "Enter")?;
    view.key("█ /dev/", "Tab")?;
    view.key("█ Unmount", "Enter")?;
    view.key("as root?", "y")?;
    question::asked(m, report, "F162: Unmount of the view disk is asked on console 12, with the mount point of the row", "umount -- /boot/efi");
    question::yes(m)?;
    m.types(&format!("{password}\n"))?;
    let told = Tmux(m).sees("Unmount: ok");
    report.check("F162: and the yes unmounts it", told.is_ok() && !mounted(), &format!("{told:?}\n{}", shown(12)));
    Tmux(m).run("kill-server")?;
    root(&["mount", at])?;
    Ok(())
}

// --- in the session of the desktop -------------------------------------------------------------------

/// The processes of `vw`, the one that draws in a terminal.
fn vws() -> usize {
    let Ok(all) = std::fs::read_dir("/proc") else { return 0 };
    all.flatten().filter(|p| std::fs::read_to_string(p.path().join("comm")).is_ok_and(|c| c == "vw\n")).count()
}

/// What a program of the session has in its environment.
fn environment(names: &[String], dir: &str) -> Result<String, String> {
    let find = |start: &str, end: &str| {
        let mut all: Vec<&String> = names.iter().filter(|n| n.starts_with(start) && n.ends_with(end)).collect();
        all.sort();
        all.pop().cloned().ok_or(format!("no {start}*{end} in {dir}"))
    };
    let wayland = names.iter().find(|n| n.strip_prefix("wayland-").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))).ok_or(format!("no wayland socket in {dir}"))?;
    Ok(format!("env XDG_RUNTIME_DIR={dir} XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland WAYLAND_DISPLAY={wayland} SWAYSOCK={dir}/{}", find("sway-ipc.", ".sock")?))
}

/// The environment of a program of the session that runs now.
pub fn desktop(m: &Machine) -> Result<String, String> {
    let uid = user(m, "id -u")?.trim().to_string();
    let dir = format!("/run/user/{uid}");
    let names: Vec<String> = std::fs::read_dir(&dir).map_err(|e| format!("{dir}: {e}"))?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    environment(&names, &dir)
}

pub fn session(m: &Machine, report: &mut Report) -> Result<(), String> {
    let processes = || root(&["top", "-b", "-n", "1"]).unwrap_or_default().lines().take(12).collect::<Vec<_>>().join("\n");
    report.check("F65: the window of a terminal is closed: the view in it ends", m.until(10.0, || vws() == 0), &processes());
    let view = Tmux(m);
    view.run("new-session -d 'vw run processes'")?;
    let there = m.until(20.0, || vws() == 1);
    m.rest(3.0); // it has drawn by now
    view.run("kill-pane")?;
    report.check("F65: and so does one whose pane of tmux is killed", there && m.until(10.0, || vws() == 0), &format!("was there: {there}\n{}", processes()));

    let env = desktop(m)?;
    let product = product()?;
    let own = format!("/home/{}/.local/share/{product}/views", m.account);
    user(m, &format!("sh -c 'mkdir -p {own}; echo \"view \\\"My disks\\\"\" > {own}/disk.view'"))?;
    let has = |title: &str| user(m, &format!("{env} swaymsg -r -t get_tree")).is_ok_and(|tree| tree.contains(&format!("\"name\": \"{title}\"")));
    let window = m.start(&format!("{env} vw-gui disk"))?;
    let mine = m.until(20.0, || has("My disks"));
    report.check("F162: a view of the account wins over the one of the product with its name", mine && !has("Disk"), "");
    user(m, &format!("{env} swaymsg '[title=\"^My disks$\"] kill'"))?;
    m.end(window, 20.0)?;
    user(m, &format!("rm {own}/disk.view"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_has_the_newest_sway_and_the_socket_of_wayland() {
        let names = |all: &[&str]| all.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let env = environment(&names(&["bus", "sway-ipc.1000.20.sock", "wayland-1.lock", "wayland-1", "sway-ipc.1000.10.sock"]), "/run/user/1000").unwrap();
        assert!(env.ends_with("WAYLAND_DISPLAY=wayland-1 SWAYSOCK=/run/user/1000/sway-ipc.1000.20.sock"), "{env}");
        assert!(environment(&names(&["bus", "wayland-1"]), "x").is_err());
        assert!(environment(&names(&["sway-ipc.1000.10.sock", "wayland-1.lock"]), "x").is_err());
    }

    #[test]
    fn the_views_of_the_source_are_the_five_in_order() {
        let mut names: Vec<String> = std::fs::read_dir("../../views/examples").unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".view")).collect();
        names.sort();
        assert_eq!(names, VIEWS.map(|(n, _)| format!("{n}.view")));
    }
}
