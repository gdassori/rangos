//! The configured UI policy of D08.10. Ask the same command that owns the
//! atomic theme snapshot; do not make a second parser or a second set of defaults.
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// `--state` is a distinct, read-only JSON query. Quoted text after `--` remains
/// ordinary launcher input, just as it was before the state query existed.
pub fn requested(args: &[String]) -> Option<bool> {
    args.iter().take_while(|a| a.as_str() != "--").any(|a| a == "--state").then(|| {
        matches!(args, [a, b] if (a == "--json" && b == "--state") || (a == "--state" && b == "--json"))
    })
}

/// Report the configured policy, not a measurement of a rendered frame. The
/// existing foot-hosted skin consumes the generated palette; animation of the
/// layer surface is a separate task (T08.19).
pub fn read(rang: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match Command::new(rang).args(["theme", "--json"]).stdin(Stdio::null()).output() {
        Ok(result) if result.status.success() && !result.stdout.is_empty() => {
            match out.write_all(&result.stdout) {
                Ok(()) => 0,
                Err(e) => { let _ = writeln!(err, "rang launcher query: {e}"); 1 }
            }
        }
        Ok(result) => {
            let _ = err.write_all(&result.stderr);
            let _ = writeln!(err, "rang launcher query: cannot read configured UI state");
            1
        }
        Err(e) => { let _ = writeln!(err, "rang launcher query: cannot read configured UI state: {e}"); 1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn flags_do_not_change_row_queries() {
        let check = |args: &[&str]| requested(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for args in [&["--json", "--state"][..], &["--state", "--json"]] { assert_eq!(check(args), Some(true)); }
        for args in [&["--state"][..], &["--json", "--state", "hi"], &["--json", "--state", "--state"]] { assert_eq!(check(args), Some(false)); }
        for args in [&["--json", "hello"][..], &["--json", "--", "--state"], &[]] { assert_eq!(check(args), None); }
    }

    #[test]
    fn state_is_the_exact_policy_response_and_failure_has_no_state() {
        let dir = std::env::temp_dir().join(format!("look-state-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let fake = dir.join("rang");
        let expected = b"{\"motion_ms\":0,\"gradient\":false}\n";
        let mut out = Vec::new();
        let mut err = Vec::new();
        for (body, status) in [
            ("test \"$#\" = 2 && test \"$1\" = theme && test \"$2\" = --json || exit 3\nprintf '%s\\n' '{\"motion_ms\":0,\"gradient\":false}'", 0),
            ("printf '%s\\n' 'partial state'; echo 'bad configuration' >&2; exit 1", 1),
            ("exit 0", 1),
        ] {
            std::fs::write(&fake, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
            out.clear(); err.clear();
            assert_eq!(read(&fake, &mut out, &mut err), status);
            if status == 0 { assert_eq!(out, expected); assert!(err.is_empty()); }
            else { assert!(out.is_empty()); assert!(!err.is_empty()); }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
