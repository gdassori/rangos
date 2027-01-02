//! `vw install`, `vw trust` and `vw lint --policy` from the outside (D07.11, D07.10).
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vw-install-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Waits for the child, writing its answer first. A child that refuses the input before asking
/// (a usage, fetch or check error) can close stdin first: that is a `BrokenPipe` of the write,
/// not a test failure, and the caller still asserts on the child's status and output.
fn finish(mut child: Child, answer: Option<&str>) -> Output {
    if let Some(a) = answer {
        let mut stdin = child.stdin.take().unwrap();
        if let Err(e) = stdin.write_all(a.as_bytes()) {
            drop(stdin);
            let out = child.wait_with_output().unwrap();
            assert_eq!(
                e.kind(),
                ErrorKind::BrokenPipe,
                "writing the answer failed ({e}); status {:?}, stdout: {}, stderr: {}",
                out.status.code(),
                text(&out.stdout),
                text(&out.stderr)
            );
            return out;
        }
    }
    child.wait_with_output().unwrap()
}

fn vw(home: &Path, args: &[&str], answer: Option<&str>) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_vw"));
    c.args(args).env("HOME", home).stdout(Stdio::piped()).stderr(Stdio::piped());
    c.stdin(if answer.is_some() { Stdio::piped() } else { Stdio::null() });
    finish(c.spawn().unwrap(), answer)
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn saved(home: &Path, name: &str) -> PathBuf {
    let id = view_core::open::product_id(Path::new("/")).expect("product id");
    home.join(".local/share").join(id).join("views").join(format!("{name}.view"))
}

#[test]
fn install_prints_checks_asks_and_stores_the_provenance_header() {
    let dir = scratch("install");
    let home = dir.join("home");
    let src = "view \"Hello\"\ntable t <- printf 'a\\n' | cols x\nbutton \"Run\" -> touch /nonexistent/never\n";
    let file = dir.join("hello.view");
    std::fs::write(&file, src).unwrap();
    let path = saved(&home, "hello");
    let digest = view_core::provenance::sha256_hex(src.as_bytes());
    let abs = std::fs::canonicalize(&file).unwrap();
    let target = file.to_str().unwrap();

    // No terminal, no answer: the whole source is printed, check runs, and nothing is stored.
    let o = vw(&home, &["install", target], Some(""));
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stderr));
    assert!(text(&o.stdout).contains(src), "{}", text(&o.stdout));
    assert!(text(&o.stderr).contains("install 'hello'"), "{}", text(&o.stderr));
    assert!(!path.exists());

    // "n" changes nothing either.
    let o = vw(&home, &["install", target], Some("n\n"));
    assert_eq!(o.status.code(), Some(1));
    assert!(!path.exists());

    // "y": stored with the header first, source unchanged after it.
    let o = vw(&home, &["install", target], Some("y\n"));
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(text(&o.stdout).contains("installed 'hello'"), "{}", text(&o.stdout));
    let stored = std::fs::read_to_string(&path).unwrap();
    let header = format!("#! from file://{} sha256={digest}\n", abs.display());
    assert!(stored.starts_with(&header), "stored: {stored}");
    assert_eq!(&stored[header.len()..], src);
    assert!(view_core::imported(&stored), "an installed view is untrusted");
    assert_eq!(view_core::provenance::sha256_hex(stored[header.len()..].as_bytes()), digest);
    let model = view_core::open::open("vw", path.to_str().unwrap()).unwrap();
    assert!(model.confirm_all, "opening the installed file forces confirm on every action");

    // The saved name is what `vw run` opens; its sources run in the one-shot snapshot.
    let o = vw(&home, &["run", "--once", "hello"], None);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(text(&o.stdout).starts_with("view Hello\n"), "{}", text(&o.stdout));

    // After reading, `vw trust` removes the header; the source is as it was.
    let o = vw(&home, &["trust", "hello"], None);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(text(&o.stdout).contains("'hello' is trusted"), "{}", text(&o.stdout));
    let trusted = std::fs::read_to_string(&path).unwrap();
    assert_eq!(trusted, src);
    assert!(!view_core::imported(&trusted));
    let model = view_core::open::open("vw", path.to_str().unwrap()).unwrap();
    assert!(!model.confirm_all, "after vw trust the view is no longer forced to confirm");
    // A second trust is harmless and says there was no header.
    let o = vw(&home, &["trust", "hello"], None);
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), src);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_existing_saved_view_is_never_replaced() {
    let dir = scratch("existing");
    let home = dir.join("home");
    let path = saved(&home, "same");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let old = "view \"Old\"\ntext \"keep\"\n";
    std::fs::write(&path, old).unwrap();
    let src = dir.join("same.view");
    std::fs::write(&src, "view \"New\"\ntext \"new\"\n").unwrap();

    // Refused before the question: no prompt and the existing bytes stay intact.
    let o = vw(&home, &["install", src.to_str().unwrap()], None);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stderr));
    let err = text(&o.stderr);
    assert!(err.contains("already exists") && err.contains("not installed"), "{err}");
    assert!(!err.contains("[y/N]") && !err.contains("install 'same' as"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), old);

    // Even an answer offered in advance cannot overwrite it.
    let o = vw(&home, &["install", src.to_str().unwrap()], Some("y\n"));
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stderr));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_check_error_refuses_install_and_a_warning_does_not() {
    let dir = scratch("check");
    let home = dir.join("home");
    let bad = dir.join("bad.view");
    std::fs::write(&bad, "view \"Bad\"\nbutton \"B\" -> rm {nope}\n").unwrap();
    // Check runs before the question, so this child never reads an answer.
    let o = vw(&home, &["install", bad.to_str().unwrap()], None);
    assert_eq!(o.status.code(), Some(1));
    let out = text(&o.stdout);
    assert!(out.contains("view \"Bad\"") && out.contains("error:"), "{out}");
    assert!(text(&o.stderr).contains("check failed"), "{}", text(&o.stderr));
    assert!(!saved(&home, "bad").exists());

    // A warning (F6) is printed and the person is still asked.
    let warn = dir.join("warn.view");
    std::fs::write(&warn, "view \"Warn\"\ntable t <- printf 'a\\n' | cols x\nbutton \"L\" -> ls {t.x}\n").unwrap();
    let o = vw(&home, &["install", warn.to_str().unwrap()], Some("y\n"));
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(text(&o.stdout).contains("warning:"), "{}", text(&o.stdout));
    assert!(saved(&home, "warn").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_name_fetches_from_the_gallery_and_an_https_url_uses_its_last_segment() {
    let dir = scratch("url");
    let home = dir.join("home");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let source = "view \"Shared\"\ntext \"Hi\"\n";
    let src_file = dir.join("source");
    std::fs::write(&src_file, source).unwrap();
    let log = dir.join("wget.log");
    let wget = bin.join("wget");
    std::fs::write(
        &wget,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$WGET_LOG\"\nfor last; do :; done\ncase \"$last\" in\n  https://raw.githubusercontent.com/gdassori/views-gallery/main/demo.view|https://example.org/views/custom.view) cat \"$WGET_SRC\" ;;\n  https://example.org/missing.view) echo 'wget: 404' >&2; exit 1 ;;\n  *) echo \"unexpected URL: $last\" >&2; exit 1 ;;\nesac\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wget, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let run = |args: &[&str], answer: Option<&str>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_vw"));
        c.args(args)
            .env("HOME", &home)
            .env("PATH", &path)
            .env("WGET_LOG", &log)
            .env("WGET_SRC", &src_file)
            .stdin(if answer.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        finish(c.spawn().unwrap(), answer)
    };

    let o = run(&["install", "demo"], Some("y\n"));
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let called = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        called.lines().collect::<Vec<_>>(),
        ["-q", "-T", "20", "-O", "-", "https://raw.githubusercontent.com/gdassori/views-gallery/main/demo.view"]
    );
    let digest = view_core::provenance::sha256_hex(source.as_bytes());
    let stored = std::fs::read_to_string(saved(&home, "demo")).unwrap();
    assert_eq!(
        stored,
        format!("#! from https://raw.githubusercontent.com/gdassori/views-gallery/main/demo.view sha256={digest}\n{source}")
    );

    let o = run(&["install", "https://example.org/views/custom.view"], Some("y\n"));
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert_eq!(
        std::fs::read_to_string(&log).unwrap().lines().last(),
        Some("https://example.org/views/custom.view")
    );
    let stored = std::fs::read_to_string(saved(&home, "custom")).unwrap();
    assert!(stored.starts_with("#! from https://example.org/views/custom.view sha256="), "{stored}");

    // Only https, a valid view name, and a successful non-empty answer. Each of these
    // refuses before the question, so it reads no answer.
    for (target, code) in [
        ("http://example.org/x.view", 2),
        ("https://example.org/", 2),
        ("https://example.org/no-name.csv", 2),
        ("no-such-file-zz.view", 2),
        ("https://example.org/missing.view", 1),
    ] {
        let o = run(&["install", target], None);
        assert_eq!(o.status.code(), Some(code), "{target}: {}", text(&o.stderr));
    }
    assert!(!saved(&home, "missing").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn trust_needs_a_saved_name() {
    let dir = scratch("trust");
    let home = dir.join("home");
    let o = vw(&home, &["trust", "no-such-zz"], None);
    assert_eq!((o.status.code(), text(&o.stderr).as_str()), (Some(4), "vw trust: no view named 'no-such-zz'\n"));
    let o = vw(&home, &["trust", "Bad_Name"], None);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("usage: vw install"), "{}", text(&o.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lint_policy_fails_on_shell_c_and_passes_a_clean_view() {
    let dir = scratch("lint");
    let bad = dir.join("bad.view");
    std::fs::write(&bad, "view \"Bad\"\ntable t <- sh -c 'echo x' | cols line\n").unwrap();
    let o = vw(&dir, &["lint", "--policy", bad.to_str().unwrap()], None);
    assert_eq!(o.status.code(), Some(1));
    let out = text(&o.stdout);
    assert!(out.contains("error: policy:") && out.contains("-c"), "{out}");

    // The rest of the policy clauses fail too; `check` runs first.
    let bad2 = dir.join("bad2.view");
    std::fs::write(
        &bad2,
        "view \"Bad2\"\ntable t <- date | cols line every 1s\nbutton \"Go\" -> wget https://example.org/x\nbutton \"Root\" -> true root\nbutton \"Sudo\" -> sudo id\n",
    )
    .unwrap();
    let o = vw(&dir, &["lint", "--policy", bad2.to_str().unwrap()], None);
    assert_eq!(o.status.code(), Some(1));
    let out = text(&o.stdout);
    for needle in ["2s minimum", "not allowed in an action", "literal `sudo`", "#! vw 1"] {
        assert!(out.contains(needle), "missing {needle} in {out}");
    }

    let good = dir.join("good.view");
    std::fs::write(
        &good,
        "#! vw 1\nview \"Good\"\ntable t <- printf 'a\\n' | cols line every 2s\nbutton \"Go\" -> printf ok\n",
    )
    .unwrap();
    let o = vw(&dir, &["lint", "--policy", good.to_str().unwrap()], None);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
    assert!(o.stdout.is_empty());

    // Usage without --policy or files is exit 2.
    for args in [&["lint"][..], &["lint", "--policy"], &["lint", good.to_str().unwrap()]] {
        let o = vw(&dir, args, None);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
