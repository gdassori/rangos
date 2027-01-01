// SPDX-License-Identifier: Apache-2.0
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn list_matches_saved_views_without_running_sources() {
    let home = Home(std::env::temp_dir().join(format!("vw-list-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&home.0).unwrap();
    let id = view_core::open::product_id(Path::new("/")).expect("product id");
    let dir = home.0.join(".local/share").join(id).join("views");
    fs::create_dir_all(dir.join(".scratch")).unwrap();
    fs::write(dir.join("fixture-disk.view"),
        "view \"Fixture storage\"\ntext s \"Marker\" <- touch marker\n").unwrap();
    fs::write(dir.join(".scratch/draft.view"), "view \"Fixture draft\"\n").unwrap();
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_vw"))
        .env("HOME", &home.0).current_dir(&home.0).args(args).output().unwrap();
    let output = run(&["list", "--match", "FIXTURE", "storage"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "fixture-disk\tFixture storage\tsaved\n");
    assert!(!home.0.join("marker").exists());
    let output = run(&["list", "--match", "Fixture draft"]);
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(run(&["list", "--match"]).status.code(), Some(2));
}
