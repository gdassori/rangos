// SPDX-License-Identifier: Apache-2.0
//! `vw catalog` from the outside (D07.5), on a small root made here: which commands get an
//! entry and from which source, the incremental build, the seed and the user's layer,
//! `find` and `show`. No program of the fixture is ever run: it is another root. The build
//! on the running system, with `--help` in the sandbox, is test/vw-catalog.sh (in the VM).
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

struct Fixture {
    dir: PathBuf,
}

const APK_DB: &str = "P:busybox\nV:1.37.0-r20\nT:Size optimized toolbox of many common UNIX utilities\nF:bin\nR:busybox\n\n\
P:networkmanager-cli\nV:1.54.0-r1\nT:NetworkManager command-line client\nF:usr/bin\nR:nmcli\n\n\
P:htop\nV:3.4.1-r0\nT:Interactive process viewer\nF:usr/bin\nR:htop\n\n\
P:silent\nV:1-r0\nT:\nF:usr/bin\nR:mystery\n\n\
P:tool\nV:2.0_rc1-r3\nT:A tool with a very long description that goes on and on and on, well past the twelve words of a summary\nF:usr/bin\nR:tool\n\n";

const REVIEWED: &str = "#! catalog 1\n\
nmcli \"NetworkManager client: devices, Wi-Fi networks, connections\" root=no\n  tsv -t -f <fields>\n  sub dev wifi con radio\n  try nmcli -t -f ssid,signal dev wifi list\n\
ip@iproute2 \"Show and change network interfaces\"\n  json -j\n\
ip \"Show and change network interfaces (busybox applet)\"\n\
mine \"Something that came with the image\"\n";

const COMMANDS: &str = "ls apk coreutils \"List directory contents\"\nhtop apk htop \"Display dynamic real-time information about running processes\"\nfdfind alias fd\n";

impl Fixture {
    fn new(name: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!("vw-catalog-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = Fixture { dir };
        for d in ["root/bin", "root/usr/bin/a-directory", "root/usr/local/bin", "root/lib/apk/db", "root/etc", "commands", "reviewed"] {
            std::fs::create_dir_all(f.dir.join(d)).unwrap();
        }
        f.exe("root/bin/busybox", "busybox");
        // Applets are links to busybox; one absolute (it must be followed inside the root),
        // the others relative.
        symlink("/bin/busybox", f.dir.join("root/bin/udhcpc")).unwrap();
        for applet in ["ls", "ip"] {
            symlink("busybox", f.dir.join("root/bin").join(applet)).unwrap();
        }
        // /sbin is /bin: one directory under two names.
        symlink("bin", f.dir.join("root/sbin")).unwrap();
        for name in ["nmcli", "htop", "mystery", "tool"] {
            f.exe(&format!("root/usr/bin/{name}"), name);
        }
        f.exe("root/usr/local/bin/mine", "mine");
        f.exe("root/usr/local/bin/b@d", "a name an entry cannot carry");
        // Not commands: a file that is not executable, a directory, a dangling link.
        std::fs::write(f.dir.join("root/usr/bin/readme"), "text").unwrap();
        symlink("/nowhere", f.dir.join("root/usr/bin/dangling")).unwrap();
        std::fs::write(f.dir.join("root/lib/apk/db/installed"), APK_DB).unwrap();
        std::fs::write(f.dir.join("reviewed/core.cat"), REVIEWED).unwrap();
        std::fs::write(f.dir.join("commands/apk.cmd"), COMMANDS).unwrap();
        f
    }

    fn exe(&self, rel: &str, content: &str) {
        let p = self.dir.join(rel);
        std::fs::write(&p, content).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn path(&self, rel: &str) -> String {
        self.dir.join(rel).to_str().unwrap().to_string()
    }

    /// `vw catalog build` on the fixture root, with its sources, into `out`.
    fn build(&self, out: &str, more: &[&str]) -> (Option<i32>, String) {
        let (root, commands, reviewed, out) = (self.path("root"), self.path("commands"), self.path("reviewed"), self.path(out));
        let mut args = vec!["catalog", "build", "--root", &root, "--commands", &commands, "--reviewed", &reviewed, "--out", &out];
        args.extend(more);
        let o = vw(&args, None);
        assert!(o.stderr.is_empty(), "{}", text(&o.stderr));
        (o.status.code(), text(&o.stdout))
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    /// The entries of a built file, without the header comment.
    fn entries(&self, rel: &str) -> String {
        self.read(rel).lines().filter(|l| !l.starts_with('#')).map(|l| format!("{l}\n")).collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn vw(args: &[&str], path: Option<&str>) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_vw"));
    c.args(args).stdin(Stdio::null());
    if let Some(p) = path {
        c.env("PATH", p);
    }
    c.output().unwrap()
}

const BUILT: &str = "busybox \"Size optimized toolbox of many common UNIX utilities\" v1.37.0\n\
htop \"Display dynamic real-time information about running processes\" v3.4.1\n\
ip \"Show and change network interfaces (busybox applet)\" v1.37.0\n\
ls \"List directory contents\" v1.37.0\n\
nmcli \"NetworkManager client: devices, Wi-Fi networks, connections\" v1.54.0 root=no\n  tsv -t -f <fields>\n  sub dev wifi con radio\n  try nmcli -t -f ssid,signal dev wifi list\n\
tool \"A tool with a very long description that goes on and on\" v2.0_rc1\n\
udhcpc \"Size optimized toolbox of many common UNIX utilities\" v1.37.0\n";

#[test]
fn build_takes_each_entry_from_the_most_trusted_source() {
    let f = Fixture::new("sources");
    let (code, out) = f.build("out", &[]);
    assert_eq!(code, Some(0), "{out}");
    // Reviewed first (nmcli, and the ip that is not iproute2's), then the commands
    // database (htop, ls), then the package (tool, udhcpc). No description at all, not
    // owned by a package, a name that cannot be written: no entry, and the reason is said.
    assert_eq!(f.entries("out/built.cat"), BUILT);
    assert!(f.read("out/built.cat").starts_with("#! catalog 1\n# "));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "catalog: 10 commands on the PATH, 7 with an entry (70.0%), 3 without; 9 built, 0 unchanged");
    assert_eq!(lines[1], "without an entry: b@d (name-not-usable), mine (not-owned), mystery (no-description)");
    assert_eq!(lines[2], "help: no program was run: the programs of another root are not run");
    assert!(lines[3].starts_with(&format!("wrote {} (", f.path("out/built.cat"))), "{out}");
    // One stamp line per command that can carry an entry, with the reason where there is none.
    let stamps = f.read("out/built.stamps");
    let names: Vec<&str> = stamps.lines().map(|l| l.split('\t').next().unwrap()).collect();
    assert_eq!(names, ["busybox", "htop", "ip", "ls", "mine", "mystery", "nmcli", "tool", "udhcpc"]);
    assert!(stamps.contains("\tnot-owned\n") && stamps.contains("\tno-description\n"), "{stamps}");
    // The applets are one file: one stamp. Another file: another stamp.
    let stamp = |name: &str| stamps.lines().find(|l| l.starts_with(&format!("{name}\t"))).unwrap().split('\t').nth(1).unwrap().to_string();
    assert_eq!((stamp("ls"), stamp("ls").len()), (stamp("udhcpc"), 8));
    assert_ne!(stamp("ls"), stamp("htop"));
    // What it wrote is a catalogue this vw reads back without a diagnostic.
    let (entries, diags) = view_core::catalog::parse(&f.read("out/built.cat"));
    assert!(diags.is_empty() && entries.len() == 7, "{diags:?}");

    // With --image everything on the PATH came with the image: `mine` is ours.
    let (code, out) = f.build("image", &["--image"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("catalog: 10 commands on the PATH, 8 with an entry (80.0%), 2 without; 9 built, 0 unchanged\nwithout an entry: b@d (name-not-usable), mystery (no-description)\n"), "{out}");
    assert!(f.entries("image/built.cat").contains("mine \"Something that came with the image\"\n"));
    // Only the directories of --path are searched.
    let (_, out) = f.build("narrow", &["--path", "/usr/local/bin:/nonexistent:relative"]);
    assert!(out.starts_with("catalog: 2 commands on the PATH, 0 with an entry (0.0%), 2 without; 1 built"), "{out}");
}

#[test]
fn a_second_build_skips_what_is_unchanged() {
    let f = Fixture::new("incremental");
    assert_eq!(f.build("out", &[]).0, Some(0));
    let written = |f: &Fixture| std::fs::metadata(f.dir.join("out/built.cat")).unwrap().modified().unwrap();
    let first = written(&f);
    // Nothing changed: nothing is built, and the files are not written again.
    let (code, out) = f.build("out", &[]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("catalog: 10 commands on the PATH, 7 with an entry (70.0%), 3 without; 0 built, 9 unchanged\nwithout an entry: b@d (name-not-usable), mine (not-owned), mystery (no-description)\nnothing to write, "), "{out}");
    assert_eq!(written(&f), first);
    assert_eq!(f.entries("out/built.cat"), BUILT);
    // Unchanged entries are not made again: with the sources gone they are still there.
    std::fs::remove_file(f.dir.join("commands/apk.cmd")).unwrap();
    std::fs::remove_file(f.dir.join("reviewed/core.cat")).unwrap();
    // busybox is replaced (another size): it and its three applets are built again, from what
    // is left (the package description); a new command is built; a removed one goes.
    f.exe("root/bin/busybox", "a newer busybox");
    f.exe("root/usr/bin/fresh", "fresh");
    std::fs::write(f.dir.join("root/lib/apk/db/installed"), format!("{APK_DB}P:fresh\nV:0.1-r0\nT:A fresh command\nF:usr/bin\nR:fresh\n\n")).unwrap();
    std::fs::remove_file(f.dir.join("root/usr/bin/tool")).unwrap();
    let (code, out) = f.build("out", &[]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("catalog: 10 commands on the PATH, 7 with an entry (70.0%), 3 without; 5 built, 4 unchanged\n"), "{out}");
    let toolbox = "\"Size optimized toolbox of many common UNIX utilities\" v1.37.0\n";
    assert_eq!(
        f.entries("out/built.cat"),
        format!(
            "busybox {toolbox}fresh \"A fresh command\" v0.1\nhtop \"Display dynamic real-time information about running processes\" v3.4.1\nip {toolbox}ls {toolbox}{}udhcpc {toolbox}",
            &BUILT[BUILT.find("nmcli ").unwrap()..BUILT.find("tool ").unwrap()]
        )
    );
    // --full builds every entry again, whatever the stamps say.
    let (_, out) = f.build("out", &["--full"]);
    assert!(out.contains("; 9 built, 0 unchanged\n"), "{out}");
    assert!(!f.entries("out/built.cat").contains("NetworkManager client:"), "nmcli is rebuilt without its reviewed entry");
}

#[test]
fn the_seed_of_the_image_and_the_layer_of_the_user() {
    let f = Fixture::new("layers");
    assert_eq!(f.build("seed", &["--image"]).0, Some(0));
    let seed = f.path("seed");
    // On the image as it was built there is nothing to add: no file is made.
    let (code, out) = f.build("user", &["--seed", &seed]);
    assert_eq!(code, Some(0));
    assert!(out.contains("; 0 built, 9 unchanged\n") && out.contains("nothing to write"), "{out}");
    assert!(!f.dir.join("user").exists());
    // A package is installed later: its command goes to the user's layer, alone.
    f.exe("root/usr/bin/fresh", "fresh");
    std::fs::write(f.dir.join("root/lib/apk/db/installed"), format!("{APK_DB}P:fresh\nV:0.1-r0\nT:A fresh command\nF:usr/bin\nR:fresh\n\n")).unwrap();
    // And a file nobody owns appears on the PATH: it gets no entry.
    f.exe("root/usr/local/bin/stray", "stray");
    let (_, out) = f.build("user", &["--seed", &seed]);
    assert!(out.starts_with("catalog: 12 commands on the PATH, 9 with an entry (75.0%), 3 without; 2 built, 9 unchanged\nwithout an entry: b@d (name-not-usable), mystery (no-description), stray (not-owned)\n"), "{out}");
    assert_eq!(f.entries("user/built.cat"), "fresh \"A fresh command\" v0.1\n");
    // The running system has no commands database: what it says is in the seed, and a
    // build without it keeps those words (ls) where the package would say less.
    let (root, reviewed, bare) = (f.path("root"), f.path("reviewed"), f.path("bare"));
    let o = vw(&["catalog", "build", "--root", &root, "--reviewed", &reviewed, "--seed", &seed, "--out", &bare, "--full"], None);
    assert_eq!((o.status.code(), text(&o.stderr)), (Some(0), String::new()));
    assert!(f.entries("bare/built.cat").contains("ls \"List directory contents\" v1.37.0\n"), "{}", f.entries("bare/built.cat"));
    // `mine` is in no package, but it is the file the image came with (the seed's stamp):
    // a full build keeps its entry. Changed after the image was built, it is nobody's.
    let (_, out) = f.build("full", &["--seed", &seed, "--full"]);
    assert!(out.contains("; 11 built, 0 unchanged\n"), "{out}");
    assert!(f.entries("full/built.cat").contains("mine \"Something that came with the image\"\n"));
    f.exe("root/usr/local/bin/mine", "replaced after the image was built");
    let (_, out) = f.build("full", &["--seed", &seed, "--full"]);
    assert!(out.contains("mine (not-owned)") && !f.entries("full/built.cat").contains("mine "), "{out}");

    // find and show read the user's layer, then the seed; the first definition wins.
    std::fs::write(f.dir.join("user/own.cat"), "ls \"My own list of files\"\nip@iproute2 \"A builder source, not an entry\"\n").unwrap();
    let (user, bin) = (f.path("user"), format!("{}:{}", f.path("root/usr/bin"), f.path("root/bin")));
    let find = |words: &[&str]| {
        let mut args = vec!["catalog", "find", "--dir", &user, "--dir", &seed];
        args.extend(words);
        let o = vw(&args, Some(&bin));
        (o.status.code(), text(&o.stdout))
    };
    let (code, out) = find(&["wifi", "list"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("nmcli \"NetworkManager client: devices, Wi-Fi networks, connections\" v1.54.0 root=no\n  tsv -t -f <fields>\n"), "{out}");
    assert!(out.contains("ls \"My own list of files\"\n") && !out.contains("List directory contents"), "{out}");
    assert_eq!(find(&["fresh"]), (Some(0), "fresh \"A fresh command\" v0.1\n".to_string()));
    // Nothing matches: no output, exit 1. An entry whose command has left the PATH is
    // passed over (`mine` is in /usr/local/bin, which is not on this PATH).
    assert_eq!(find(&["zzz-nothing"]), (Some(1), String::new()));
    assert_eq!(find(&["image"]), (Some(1), String::new()));
    let show = |name: &str| {
        let o = vw(&["catalog", "show", "--dir", &user, "--dir", &seed, name], Some(&bin));
        (o.status.code(), text(&o.stdout), text(&o.stderr))
    };
    assert_eq!(show("ip"), (Some(0), "ip \"Show and change network interfaces (busybox applet)\" v1.37.0\n".into(), String::new()));
    assert_eq!(show("nope"), (Some(1), String::new(), "vw catalog show: no entry for 'nope'\n".into()));
}

#[test]
fn at_most_five_entries_are_found() {
    let dir = std::env::temp_dir().join(format!("vw-catalog-{}-five", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let many: String = (0..9).map(|i| format!("cmd{i} \"Number {i} of the same kind\"\n")).collect();
    std::fs::write(dir.join("many.cat"), many).unwrap();
    // No PATH at all: there is nothing to check the commands against.
    let o = Command::new(env!("CARGO_BIN_EXE_vw")).args(["catalog", "find", "--dir", dir.to_str().unwrap(), "kind"]).env_remove("PATH").output().unwrap();
    assert_eq!(text(&o.stdout).lines().map(|l| l.split(' ').next().unwrap()).collect::<Vec<_>>(), ["cmd0", "cmd1", "cmd2", "cmd3", "cmd4"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn usage_errors_exit_2() {
    for args in [
        &["catalog"][..],
        &["catalog", "find"],
        &["catalog", "find", "--bogus", "x"],
        &["catalog", "find", "--dir"],
        &["catalog", "show"],
        &["catalog", "show", "a", "b"],
        &["catalog", "build", "--bogus"],
        &["catalog", "build", "extra"],
        &["catalog", "sandbox", "extra"],
        &["catalog", "nope"],
    ] {
        let o = vw(args, None);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(text(&o.stderr).contains("vw catalog build [--root <dir>]"), "{args:?}: {}", text(&o.stderr));
    }
    // Another root and no --out: there is no directory to write to.
    let o = vw(&["catalog", "build", "--root", "/nonexistent-root"], None);
    assert_eq!((o.status.code(), text(&o.stderr).as_str()), (Some(2), "vw catalog build: no output directory: give --out <dir>\n"));
}

/// The sandbox `--help` is run in: where the kernel lets this process build it, the
/// check from the inside passes; where it does not, the reason is said and nothing would
/// be run. Both are right answers here (a build container may not create namespaces).
#[test]
fn the_sandbox_holds_or_says_why_not() {
    let o = vw(&["catalog", "sandbox"], None);
    let out = text(&o.stdout);
    match o.status.code() {
        Some(0) => assert_eq!(out, "sandbox: ok\n"),
        Some(1) => {
            assert!(out.starts_with("sandbox: cannot "), "{out}");
            eprintln!("the sandbox cannot be built here, --help would not be run: {out}");
        }
        other => panic!("exit {other:?}: {out}"),
    }
    // The check from the inside, run outside the sandbox, must not pass.
    let o = vw(&["catalog", "sandbox-probe"], None);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stdout));
    assert_ne!(text(&o.stdout), "ok\n");
}
