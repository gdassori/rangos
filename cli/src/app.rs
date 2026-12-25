// SPDX-License-Identifier: Apache-2.0
//! `ao --app <pkg>` (T05.9, D05.2): installs a package into the apps sysroot on /data,
//! bootstrapping the sysroot on first use. Running it (`os-app`, `ns`/`direct` launch
//! modes) is a shell wrapper, not this binary; see overlay/usr/bin/os-app.
//!
//! Split into pure argument/precondition logic (unit-tested below) and a thin `run_live`
//! that gathers the real environment (is /data mounted, is this os.test=1, the recipe's
//! mirror/branch) and does the actual `apk`/filesystem work, which the tests do not cover.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct AppArgs {
    pub pkg: Option<String>,
    pub json: bool,
}

/// Parses the arguments after `--app` (e.g. `jq`, `jq --json`). The only recognized flag is
/// `--json`; any other `--flag`, or a second bare word, is a usage error.
pub fn parse_app_args(args: &[String]) -> Result<AppArgs, String> {
    let mut json = false;
    let mut pkg: Option<String> = None;
    for a in args {
        if a == "--json" {
            json = true;
        } else if a.starts_with("--") {
            return Err(format!("unknown flag: {a}"));
        } else if pkg.is_none() {
            pkg = Some(a.clone());
        } else {
            return Err(format!("unexpected extra argument: {a}"));
        }
    }
    Ok(AppArgs { pkg, json })
}

/// `/etc/apk/repositories` content for a freshly initialized sysroot: same mirror and
/// branch as the core recipe (D05.2).
pub fn repositories(mirror: &str, branch: &str) -> String {
    format!("{mirror}/{branch}/main\n{mirror}/{branch}/community\n")
}

/// Checks preconditions that do not need any I/O, given the already-observed environment.
/// Returns the package name to install, or the (exit code, stderr message) to report.
/// Order matters: a usage error always wins, then "no /data" (recoverable: attach a disk),
/// then the root-handling gate (C15: the privilege broker, T06.2, does not exist yet, so
/// under `os.test=1` the test harness already runs as root and this proceeds directly;
/// otherwise there is no way yet to gain root and the call is refused).
pub fn check_preconditions(
    parsed: &Result<AppArgs, String>,
    data_mounted: bool,
    os_test: bool,
) -> Result<(String, bool), (u8, String)> {
    let parsed = match parsed {
        Ok(p) => p,
        Err(e) => return Err((2, format!("ao --app: {e}"))),
    };
    let Some(pkg) = &parsed.pkg else {
        return Err((2, "ao --app: missing package name".to_string()));
    };
    if !data_mounted {
        return Err((1, "ao --app: no /data (T04.10): attach a data disk first".to_string()));
    }
    if !os_test {
        return Err((3, "ao --app: needs rang priv (T06.2), not available yet".to_string()));
    }
    Ok((pkg.clone(), parsed.json))
}

/// True if /proc/mounts lists a filesystem mounted at exactly `/data`.
fn data_mounted(proc_mounts: &str) -> bool {
    proc_mounts.lines().any(|l| l.split_whitespace().nth(1) == Some("/data"))
}

/// True if the kernel cmdline carries the `os.test=1` token.
fn os_test_cmdline(cmdline: &str) -> bool {
    cmdline.split_whitespace().any(|t| t == "os.test=1")
}

fn read_to_string_or_empty(path: &str) -> String {
    let mut s = String::new();
    if let Ok(mut f) = std::fs::File::open(path) {
        let _ = f.read_to_string(&mut s);
    }
    s
}

/// Mirror/branch for the sysroot bootstrap: read from `/etc/os/apps-sysroot.conf`
/// (rendered by build.sh from recipe.conf, T05.9), falling back to the values recipe.conf
/// pins today if the file is missing (e.g. a pre-T05.9 image).
fn mirror_and_branch(conf_path: &str) -> (String, String) {
    let mut mirror = "https://dl-cdn.alpinelinux.org/alpine".to_string();
    let mut branch = "v3.25".to_string();
    for line in read_to_string_or_empty(conf_path).lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("ALPINE_MIRROR=") {
            mirror = v.to_string();
        } else if let Some(v) = line.strip_prefix("ALPINE_BRANCH=") {
            branch = v.to_string();
        }
    }
    (mirror, branch)
}

/// Real entry point for `ao --app`, called from the dispatcher. Gathers the environment
/// from the live system and does the actual bootstrap/install.
pub fn run_live(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parsed = parse_app_args(args);
    let mounted = data_mounted(&read_to_string_or_empty("/proc/mounts"));
    let test_mode = os_test_cmdline(&read_to_string_or_empty("/proc/cmdline"));
    let (pkg, json) = match check_preconditions(&parsed, mounted, test_mode) {
        Ok(v) => v,
        Err((code, msg)) => {
            let _ = writeln!(err, "{msg}");
            return code;
        }
    };
    let (mirror, branch) = mirror_and_branch("/etc/os/apps-sysroot.conf");
    let data_root = PathBuf::from("/data");
    install(&pkg, json, &data_root, &mirror, &branch, out, err)
}

/// Does the actual sysroot bootstrap (first use only) and package install. Separate from
/// `run_live` so a future test harness with a writable /data could call it directly; today
/// it is exercised end to end by `test/run.sh`, not by `cargo test`.
fn install(
    pkg: &str,
    json: bool,
    data_root: &Path,
    mirror: &str,
    branch: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let sysroot = data_root.join("apps/sysroot");
    let bootstrapped_now = !sysroot.join("etc/apk/world").exists();
    if bootstrapped_now {
        if let Err(e) = std::fs::create_dir_all(sysroot.join("etc/apk")) {
            let _ = writeln!(err, "ao --app: cannot create sysroot at {}: {e}", sysroot.display());
            return 1;
        }
        if let Err(e) = std::fs::write(sysroot.join("etc/apk/repositories"), repositories(mirror, branch)) {
            let _ = writeln!(err, "ao --app: cannot write repositories: {e}");
            return 1;
        }
        // D05.2: "apk --root ... --initdb add alpine-baselayout busybox", the minimum names.
        // --keys-dir reuses the host's trust store (alpine-keys is in the core): the sysroot
        // has none of its own until this first install.
        let st = Command::new("apk")
            .args(["--keys-dir", "/etc/apk/keys", "--root"])
            .arg(&sysroot)
            .args(["--initdb", "add", "alpine-baselayout", "busybox"])
            .status();
        match st {
            Ok(s) if s.success() => {}
            Ok(s) => {
                let _ = writeln!(err, "ao --app: sysroot bootstrap failed: {s}");
                return 1;
            }
            Err(e) => {
                let _ = writeln!(err, "ao --app: cannot run apk: {e}");
                return 1;
            }
        }
    }
    let st = Command::new("apk")
        .args(["--keys-dir", "/etc/apk/keys", "--root"])
        .arg(&sysroot)
        .args(["add", pkg])
        .status();
    match st {
        Ok(s) if s.success() => {}
        Ok(s) => {
            let _ = writeln!(err, "ao --app: install of {pkg} failed: {s}");
            return 1;
        }
        Err(e) => {
            let _ = writeln!(err, "ao --app: cannot run apk: {e}");
            return 1;
        }
    }
    if json {
        let _ = writeln!(
            out,
            "{{\"ok\":true,\"pkg\":\"{pkg}\",\"route\":\"app\",\"sysroot\":\"{}\",\"bootstrapped\":{bootstrapped_now}}}",
            sysroot.display()
        );
    } else {
        let _ = writeln!(out, "ao --app: {pkg} installed into {}", sysroot.display());
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_bare_package() {
        let a = parse_app_args(&args(&["jq"])).unwrap();
        assert_eq!(a.pkg.as_deref(), Some("jq"));
        assert!(!a.json);
    }

    #[test]
    fn parses_json_flag_either_order() {
        let a = parse_app_args(&args(&["jq", "--json"])).unwrap();
        assert_eq!(a.pkg.as_deref(), Some("jq"));
        assert!(a.json);
        let a = parse_app_args(&args(&["--json", "jq"])).unwrap();
        assert_eq!(a.pkg.as_deref(), Some("jq"));
        assert!(a.json);
    }

    #[test]
    fn unknown_flag_is_rejected() {
        assert!(parse_app_args(&args(&["jq", "--bogus"])).is_err());
    }

    #[test]
    fn second_bare_word_is_rejected() {
        assert!(parse_app_args(&args(&["jq", "htop"])).is_err());
    }

    #[test]
    fn missing_package_is_usage_error() {
        let parsed = parse_app_args(&args(&["--json"]));
        let r = check_preconditions(&parsed, true, true);
        assert_eq!(r.unwrap_err().0, 2);
    }

    #[test]
    fn no_data_disk_is_exit_1() {
        let parsed = parse_app_args(&args(&["jq"]));
        let (code, msg) = check_preconditions(&parsed, false, true).unwrap_err();
        assert_eq!(code, 1);
        assert!(msg.contains("no /data"));
    }

    #[test]
    fn outside_os_test_is_exit_3() {
        let parsed = parse_app_args(&args(&["jq"]));
        let (code, msg) = check_preconditions(&parsed, true, false).unwrap_err();
        assert_eq!(code, 3);
        assert!(msg.contains("rang priv"));
    }

    #[test]
    fn no_data_is_checked_before_root_handling() {
        // Both preconditions fail: the data-disk error must win (it is the actionable one).
        let parsed = parse_app_args(&args(&["jq"]));
        let (code, _) = check_preconditions(&parsed, false, false).unwrap_err();
        assert_eq!(code, 1);
    }

    #[test]
    fn happy_path_returns_pkg_and_json_flag() {
        let parsed = parse_app_args(&args(&["jq", "--json"]));
        let (pkg, json) = check_preconditions(&parsed, true, true).unwrap();
        assert_eq!(pkg, "jq");
        assert!(json);
    }

    #[test]
    fn repositories_lists_main_and_community() {
        let r = repositories("https://example/alpine", "v3.25");
        assert_eq!(r, "https://example/alpine/v3.25/main\nhttps://example/alpine/v3.25/community\n");
    }

    #[test]
    fn data_mounted_matches_exact_mountpoint() {
        let mounts = "/dev/vda /data ext4 rw,relatime 0 0\n/dev/vda1 /data/other ext4 rw 0 0\n";
        assert!(data_mounted(mounts));
        assert!(!data_mounted("/dev/vda /datax ext4 rw 0 0\n"));
        assert!(!data_mounted(""));
    }

    #[test]
    fn os_test_cmdline_matches_token() {
        assert!(os_test_cmdline("console=ttyS0 quiet os.test=1"));
        assert!(!os_test_cmdline("console=ttyS0 quiet"));
        assert!(!os_test_cmdline("os.test=10"));
    }

    #[test]
    fn mirror_and_branch_falls_back_when_conf_missing() {
        let (m, b) = mirror_and_branch("/nonexistent/apps-sysroot.conf");
        assert_eq!(m, "https://dl-cdn.alpinelinux.org/alpine");
        assert_eq!(b, "v3.25");
    }
}
