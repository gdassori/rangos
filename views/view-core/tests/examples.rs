// SPDX-License-Identifier: Apache-2.0
use std::fs;
use std::path::Path;

// Shared example files live in views/examples, one level above this crate (view-core),
// alongside vw: both crates' tests read from the same fixtures.
fn files(dir: &str) -> Vec<std::path::PathBuf> {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(dir);
    let mut v: Vec<_> = fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "view"))
        .collect();
    v.sort();
    v
}

#[test]
fn examples_are_clean() {
    let f = files("examples");
    assert_eq!(f.len(), 5);
    for p in f {
        let (_, d) = view_core::load(&fs::read_to_string(&p).unwrap());
        // wifi.view keeps one F6 warning: its command gives `--` no end-of-options
        // meaning, so the SSID stays a plain placeholder and the runtime rule guards it.
        if p.file_name().is_some_and(|n| n == "wifi.view") {
            assert_eq!(d.len(), 1, "{}: {:?}", p.display(), d);
            assert!(d[0].warn && d[0].msg.starts_with("F6: {networks.ssid}"), "{:?}", d);
            continue;
        }
        assert!(d.is_empty(), "{}: {:?}", p.display(), d);
    }
}

#[test]
fn broken_examples_have_errors() {
    let f = files("examples/broken");
    assert_eq!(f.len(), 5);
    for p in f {
        let (_, d) = view_core::load(&fs::read_to_string(&p).unwrap());
        assert_eq!(d.iter().filter(|x| !x.warn).count(), 1, "{}: {:?}", p.display(), d);
    }
}

#[test]
fn warnings() {
    let src = "view \"t\"\nbutton \"a\" -> rm -rf /x\nbutton \"b\" -> sh -c 'ls | wc'\nbutton \"c\" -> nmcli radio wifi off\nform f -> true\n field v\nbutton \"d\" -> sh -c 'echo {v}'\n";
    let (_, d) = view_core::load(src);
    let m: Vec<_> = d.iter().map(|x| (x.line, x.warn, x.msg.as_str())).collect();
    assert!(m.iter().all(|x| x.1), "{m:?}");
    assert_eq!(d.len(), 5, "{m:?}");
}
