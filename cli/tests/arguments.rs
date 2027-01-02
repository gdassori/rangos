//! The programs as they are started: under each of their names, with an argument that is no text.
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::process::Command;

fn said(program: &str, name: &str, args: &[&[u8]]) -> (Option<i32>, String) {
    let out = Command::new(program).arg0(format!("/usr/libexec/os/{name}")).args(args.iter().map(|a| OsStr::from_bytes(a))).output().unwrap();
    assert!(out.stdout.is_empty(), "{name}");
    (out.status.code(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn an_argument_that_is_not_text_is_an_error_in_words() {
    let (rang, ao) = (env!("CARGO_BIN_EXE_rang"), env!("CARGO_BIN_EXE_ao"));
    for (program, name) in [(rang, "rang"), (rang, "os-netstate"), (rang, "os-diskwatch"), (rang, "iwd-wait"), (rang, "power-priv"), (rang, "os-privd"), (rang, "os-priv-prompt"), (ao, "ao"), (ao, "ao-priv")] {
        assert_eq!(said(program, name, &[b"theme", b"caf\xe9"]), (Some(2), format!("{name}: an argument is not UTF-8 text\n")));
    }
    // The name of a network may be any bytes, so this one says what that means.
    assert_eq!(said(rang, "installer-wifi", &[b"join", b"caf\xe9"]), (Some(3), "installer-wifi: no network with such a name can be joined here\n".into()));
}
