// SPDX-License-Identifier: Apache-2.0
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct Fixture {
    home: PathBuf,
    views: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let home = std::env::temp_dir().join(format!("vw-save-{}-{}", std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&home).unwrap();
        let home = fs::canonicalize(home).unwrap();
        let id = view_core::open::product_id(Path::new("/")).expect("product id");
        let views = home.join(".local/share").join(id).join("views");
        fs::create_dir_all(views.join(".scratch")).unwrap();
        let fixture = Self { home, views };
        fixture.git(&["init", "--quiet"]);
        fixture.git(&["config", "user.name", "Fixture"]);
        fixture.git(&["config", "user.email", "fixture@example.invalid"]);
        fixture
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git").env("HOME", &self.home).arg("-C").arg(&self.views).args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn save(&self, name: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vw")).env("HOME", &self.home)
            .current_dir(&self.home).args(["save", name]).output().unwrap()
    }

    fn draft(&self, name: &str) -> PathBuf {
        self.views.join(".scratch").join(format!("{name}.view"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn save_validates_and_commits_only_the_requested_view_without_running_sources() {
    let f = Fixture::new();
    let src = "view \"Disk\"\ntext t \"Marker\" <- touch marker\n";
    fs::write(f.draft("disk"), src).unwrap();
    fs::write(f.views.join("unrelated"), "keep staged").unwrap();
    f.git(&["add", "--", "unrelated"]);
    let out = f.save("disk");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(fs::read_to_string(f.views.join("disk.view")).unwrap(), src);
    assert!(!f.draft("disk").exists());
    assert!(!f.home.join("marker").exists());
    assert_eq!(f.git(&["show", "--format=", "--name-only", "HEAD"]).trim(), "disk.view");
    assert_eq!(f.git(&["log", "-1", "--format=%s"]).trim(), "view: add disk");
    assert_eq!(f.git(&["diff", "--cached", "--name-only"]).trim(), "unrelated");
}

#[test]
fn invalid_or_existing_view_never_replaces_user_data() {
    let f = Fixture::new();
    fs::write(f.draft("broken"), "not a view\n").unwrap();
    assert!(!f.save("broken").status.success());
    assert!(f.draft("broken").exists());
    assert!(!f.views.join("broken.view").exists());
    fs::write(f.views.join("disk.view"), "view \"Old\"\n").unwrap();
    fs::write(f.draft("disk"), "view \"New\"\ntext \"New view\"\n").unwrap();
    assert!(!f.save("disk").status.success());
    assert_eq!(fs::read_to_string(f.views.join("disk.view")).unwrap(), "view \"Old\"\n");
    assert!(f.draft("disk").exists());
    assert!(!f.save("../disk").status.success());
}

#[test]
fn save_does_not_follow_a_draft_symlink() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    fs::write(f.home.join("outside.view"), "view \"Outside\"\n").unwrap();
    symlink(f.home.join("outside.view"), f.draft("link")).unwrap();
    assert!(!f.save("link").status.success());
    assert!(!f.views.join("link.view").exists());
    assert!(f.home.join("outside.view").exists());
}
