//! An iwd that is slow to start (F126, test/wifi.sh): this program in the place of iwd's own, which
//! it becomes after a while. It is two seconds late, and if NetworkManager runs by then, later still,
//! until that has asked for iwd in vain: on a slow machine iwd could otherwise be there in time.
use std::fs;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Where the test has put the real one. Its process has the same name.
const REAL: &str = "/usr/libexec/late/iwd";
const LATE: Duration = Duration::from_secs(2);
const AT_MOST: Duration = Duration::from_secs(30);

pub fn run() -> ExitCode {
    let began = Instant::now();
    sleep(LATE);
    while waits(runs("NetworkManager"), &log(), began.elapsed()) {
        sleep(Duration::from_millis(500));
    }
    let why = Command::new(REAL).args(std::env::args_os().skip(1)).exec();
    eprintln!("{REAL}: {why}");
    ExitCode::FAILURE
}

fn waits(manager: bool, log: &str, since: Duration) -> bool {
    manager && !log.contains("failed to acquire IWD") && since < AT_MOST
}

fn runs(name: &str) -> bool {
    fs::read_dir("/proc").into_iter().flatten().flatten().any(|p| fs::read_to_string(p.path().join("comm")).is_ok_and(|n| n.trim_end() == name))
}

fn log() -> String {
    Command::new("logread").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_for_a_manager_that_has_not_asked_yet_and_not_for_ever() {
        let (early, asked) = ("NetworkManager starts", "x\nfailed to acquire IWD Object Manager: y\n");
        assert!(waits(true, early, LATE));
        assert!(!waits(false, early, LATE));
        assert!(!waits(true, asked, LATE));
        assert!(!waits(true, early, AT_MOST));
    }

    #[test]
    fn a_process_is_found_by_its_name() {
        let me = fs::read_to_string("/proc/self/comm").unwrap();
        assert!(runs(me.trim_end()));
        assert!(!runs("no such name"));
    }
}
