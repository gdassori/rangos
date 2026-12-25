//! The views the image ships for the installer (D11.1, T11.3): the seven files of
//! overlay/usr/share/@PRODUCT_ID@/installer. They must be clean - no error and no warning -
//! and hold no logic: every source and every action is one call of the installer CLI, the
//! step that erases a disk and the two that end the session ask first, and no placeholder
//! starts a word (F6), so that a value can never be read as an option.
use std::fs;
use std::path::{Path, PathBuf};

use view_core::ast::{Part, View};

const STEPS: [&str; 7] = ["network", "disk", "luks", "user", "agent", "model", "install"];

fn path(step: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../overlay/usr/share/@PRODUCT_ID@/installer")
        .join(format!("{step}.view"))
}

fn view(step: &str) -> View {
    let p = path(step);
    let (v, d) = view_core::load(&fs::read_to_string(&p).unwrap());
    assert!(d.is_empty(), "{}: {:?}", p.display(), d);
    v
}

#[test]
fn the_seven_views_and_no_other_file() {
    let dir = path("x").parent().unwrap().to_path_buf();
    let mut names: Vec<String> =
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    let mut want: Vec<String> = STEPS.iter().map(|s| format!("{s}.view")).collect();
    want.sort();
    assert_eq!(names, want);
}

#[test]
fn the_views_are_clean_and_numbered() {
    for (i, step) in STEPS.iter().enumerate() {
        let v = view(step);
        assert!(v.title.starts_with(&format!("Install {}/7: ", i + 1)), "{step}: {}", v.title);
    }
}

#[test]
fn every_command_is_the_installer_cli() {
    for step in STEPS {
        let v = view(step);
        let mut commands = 0;
        for w in &v.widgets {
            let cmds = w.source.iter().map(|s| &s.cmd).chain(w.action.iter().map(|a| &a.cmd));
            for c in cmds {
                commands += 1;
                assert_eq!(c.argv[0].literal().as_deref(), Some("installer"), "{step}:{}", w.line);
                // A value never starts a word: it follows `/dev/`, `--name=` or stands as
                // the one argument of a toggle's `set`.
                for word in &c.argv[1..] {
                    let first = matches!(word.parts.first(), Some(Part::Ph(_)));
                    assert!(!first || w.kind == view_core::ast::Kind::Toggle, "{step}:{}", w.line);
                }
            }
        }
        // Each view can at least say what the installer answered and go on or back.
        assert!(commands >= 3, "{step}: {commands} commands");
    }
}

#[test]
fn what_cannot_be_undone_asks_first() {
    let v = view("install");
    let confirmed: Vec<String> = v
        .widgets
        .iter()
        .filter_map(|w| w.action.as_ref())
        .filter(|a| a.confirm)
        .map(|a| a.cmd.argv[1].literal().unwrap())
        .collect();
    assert_eq!(confirmed, ["run", "reboot", "poweroff"]);
    // The install names the disk and the name typed for it on its own command line.
    let run = v.widgets.iter().filter_map(|w| w.action.as_ref()).find(|a| a.confirm).unwrap();
    let holes: Vec<String> =
        run.cmd.argv.iter().flat_map(|w| w.placeholders()).map(|p| p.name()).collect();
    assert_eq!(holes, ["answers.disk", "answers.typed"]);
}
