// SPDX-License-Identifier: Apache-2.0
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("vw-preview-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, file: &str, contents: &str) {
        fs::write(self.0.join(file), contents).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vw"))
            .current_dir(&self.0)
            // Sources and actions run from HOME, not from the caller's directory.
            .env("HOME", &self.0)
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn preview_is_a_snapshot_without_actions_or_terminal() {
    let fixture = Fixture::new();
    fixture.write(
        "sample.view",
        "view \"Sample\"\ntable t <- echo datum | cols value\nbutton \"Action\" -> touch marker\n",
    );
    let preview = fixture.run(&["preview", "sample.view"]);
    let once = fixture.run(&["run", "--once", "sample.view"]);
    assert!(preview.status.success(), "{:?}", preview);
    assert!(once.status.success(), "{:?}", once);
    assert_eq!(preview.stdout, once.stdout);
    assert!(String::from_utf8_lossy(&preview.stdout).contains("datum"));
    assert!(!fixture.0.join("marker").exists());

    fixture.write("-named.view", "view \"Named\"\ntext t \"Line\" <- echo present\n");
    assert!(fixture.run(&["preview", "--", "-named.view"]).status.success());
}

#[test]
fn preview_keeps_validation_and_source_failure_exit_codes() {
    let fixture = Fixture::new();
    fixture.write("broken.view", "not a view\n");
    fixture.write("failed.view", "view \"Failure\"\ntext t \"Line\" <- false\n");
    for (args, code) in [
        (vec!["preview", "broken.view"], 1),
        (vec!["preview", "failed.view"], 5),
        (vec!["preview", "missing.view"], 2),
        (vec!["preview"], 2),
        (vec!["preview", "--until", "sample.view"], 2),
        (vec!["preview", "a.view", "b.view"], 2),
    ] {
        let output = fixture.run(&args);
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
    }
}

#[test]
fn catalogue_help_lists_the_commands_the_skill_uses() {
    let fixture = Fixture::new();
    let output = fixture.run(&["catalog", "--help"]);
    assert!(output.status.success(), "{output:?}");
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("vw catalog find "));
    assert!(help.contains("vw catalog show "));
}

#[test]
fn preview_does_not_repeat_fast_sources_while_waiting_for_slow_ones() {
    let fixture = Fixture::new();
    fixture.write(
        "timed.view",
        "view \"Timed\"\nchart fast \"Load\" <- echo 3 every 1s\ntext slow \"Slow\" <- sleep 2\n",
    );
    let output = fixture.run(&["preview", "timed.view"]);
    assert!(output.status.success(), "{output:?}");
    let snapshot = String::from_utf8(output.stdout).unwrap();
    assert!(
        snapshot.lines().any(|line| line == "chart Load = 3"),
        "{snapshot}"
    );
}
