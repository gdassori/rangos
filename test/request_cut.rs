//! F55: a package request that is stopped half-way (cli/src/pkg/request.rs), with a real apk; and
//! F72: what a request that is not stopped takes of the changes made in /etc beside it.
//! test/request-cut.sh compiles it and runs its unit tests first.
//!
//! On the host it starts one container and itself in it. There the container's own `/etc` becomes
//! the repository, and apk installs packages made here: each has a file in `/etc` and scripts
//! that hold apk right after the files are there, before apk has written its database. At that
//! point a request is killed: `ao` alone, whose apk works on then, or `ao` and its apk.
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{parent_id, CommandExt};
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const INSIDE: &str = "inside";
const REPO: &str = "/repo";
const NAMES: [&str; 3] = ["t-one", "t-two", "t-three"];
/// The scripts of the packages wait for as long as this is there, and make the other one.
const HOLD: &str = "/run/t-hold";
const HELD: &str = "/run/t-held";
const WAITS: &str = "an apk is still at work";
/// Which word of git its stand-in looks for, and whether it kills before or after that.
const CUT: &str = "/run/t-cut";
const LIMIT: Duration = Duration::from_secs(60);

/// A command that ended: its exit status and all it printed.
#[derive(Debug)]
struct Ran {
    code: Option<i32>,
    text: String,
}

impl Ran {
    fn good(self) -> Result<String, String> {
        if self.code == Some(0) { Ok(self.text) } else { Err(format!("exit status {:?}\n{}", self.code, self.text)) }
    }
}

fn run(argv: &[&str]) -> Ran {
    match Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).output() {
        Ok(o) => Ran { code: o.status.code(), text: String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr) },
        Err(e) => Ran { code: None, text: format!("{}: {e}", argv[0]) },
    }
}

fn put(path: &str, text: &str, mode: u32) -> Result<(), String> {
    let p = Path::new(path);
    fs::create_dir_all(p.parent().unwrap_or(p))
        .and_then(|()| fs::write(p, text))
        .and_then(|()| fs::set_permissions(p, fs::Permissions::from_mode(mode)))
        .map_err(|e| format!("{path}: {e}"))
}

fn until(mut there: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + LIMIT;
    while !there() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// The pid, if the text of `/proc/<pid>/stat` is that of a live process called `name`.
fn is_called(stat: &str, name: &str) -> Option<u32> {
    let (head, rest) = stat.rsplit_once(") ")?;
    let (pid, comm) = head.split_once(" (")?;
    (comm == name && !rest.starts_with(['Z', 'X'])).then(|| pid.parse().ok())?
}

fn live(name: &str) -> Vec<u32> {
    let all = fs::read_dir("/proc").into_iter().flatten().flatten();
    all.filter_map(|p| is_called(&fs::read_to_string(p.path().join("stat")).ok()?, name)).collect()
}

/// A command that runs beside this program.
struct Beside {
    child: Child,
    log: &'static str,
}

impl Beside {
    fn start(argv: &[&str], log: &'static str) -> Result<Beside, String> {
        let failed = |e: std::io::Error| format!("{}: {e}", argv[0]);
        let file = fs::File::create(log).map_err(failed)?;
        let both = file.try_clone().map_err(failed)?;
        let child = Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(file).stderr(both).spawn().map_err(failed)?;
        Ok(Beside { child, log })
    }

    fn said(&self) -> String {
        fs::read_to_string(self.log).unwrap_or_default()
    }

    fn ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    fn end(mut self) -> Ran {
        if !until(|| self.ended()) {
            let _ = self.child.kill();
        }
        Ran { code: self.child.wait().ok().and_then(|s| s.code()), text: self.said() }
    }
}

fn git(args: &[&str]) -> Result<String, String> {
    run(&[&["git", "-C", "/etc"], args].concat()).good()
}

fn head() -> Result<String, String> {
    git(&["rev-parse", "HEAD"]).map(|s| s.trim().to_string())
}

/// The commits after `from`, the oldest first: the subject of each, and the files it changed.
fn since(from: &str) -> Result<Vec<(String, BTreeSet<String>)>, String> {
    Ok(commits(&git(&["log", "--reverse", "--name-only", "--format=%x01%s", &format!("{from}..HEAD")])?))
}

fn commits(log: &str) -> Vec<(String, BTreeSet<String>)> {
    log.split('\u{1}').skip(1).map(|c| {
        let mut lines = c.lines().filter(|l| !l.is_empty()).map(str::to_string);
        (lines.next().unwrap_or_default(), lines.collect())
    }).collect()
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, is: &T, want: &T) -> Result<(), String> {
    if is == want { Ok(()) } else { Err(format!("{what}: {is:?}\nexpected: {want:?}")) }
}

/// What a package has in /etc. The second one has a file there that only its script makes and
/// removes; the last one has a service too, and is all there is of the desktop.
fn of(name: &str) -> Vec<String> {
    let mut files = vec![format!("{name}.conf")];
    if name == NAMES[1] {
        files.push("t-made/by-script".to_string());
    }
    if name == NAMES[2] {
        files.extend([format!("init.d/{name}"), format!("runlevels/default/{name}")]);
    }
    files
}

/// The commits since `from` are these, each with the files of its packages and no other.
fn recorded(from: &str, want: &[(&str, &[&str])]) -> Result<(), String> {
    let files = |names: &[&str]| names.iter().flat_map(|n| of(n)).chain(["apk/world".into(), "apk/world.lock".into()]).collect::<BTreeSet<_>>();
    same("the commits", &since(from)?, &want.iter().map(|(subject, names)| (subject.to_string(), files(names))).collect())
}

fn installed() -> BTreeSet<&'static str> {
    NAMES.into_iter().filter(|n| run(&["apk", "info", "-e", n]).code == Some(0)).collect()
}

fn there(want: &[&'static str]) -> Result<(), String> {
    same("installed", &installed(), &want.iter().copied().collect())
}

fn status(want: &str) -> Result<(), String> {
    same("git status", &git(&["status", "--porcelain", "--untracked-files=all"])?.trim_end().to_string(), &want.to_string())
}

/// The note of a request that is under way, of this system.
fn notes() -> usize {
    let dirs = fs::read_dir("/var/lib").into_iter().flatten().flatten();
    dirs.filter(|d| d.path().join("request.begun").exists()).count()
}

fn says(ran: &str, what: &str) -> Result<(), String> {
    if ran.contains(what) { Ok(()) } else { Err(format!("it does not say `{what}`\n{ran}")) }
}

/// Starts a request, and returns while a script of its package holds apk.
fn held(argv: &[&str]) -> Result<Beside, String> {
    let _ = fs::remove_file(HELD);
    put(HOLD, "", 0o644)?;
    let mut first = Beside::start(argv, "/tmp/first")?;
    if !until(|| Path::new(HELD).exists() || first.ended()) || first.ended() {
        return Err(format!("apk did not come to the script\n{}", first.said()));
    }
    Ok(first)
}

/// A request that ends well, while whose apk is at work somebody changes one file of `/etc`,
/// makes another and stages a third. It names the three, and they are as they were made.
fn beside(argv: &[&str]) -> Result<(), String> {
    let request = held(argv)?;
    let edits = put("/etc/motd", "by hand\n", 0o644)
        .and_then(|()| put("/etc/t-theirs", "by hand\n", 0o644))
        .and_then(|()| put("/etc/t-staged", "by hand\n", 0o644))
        .and_then(|()| git(&["add", "t-staged"]));
    release()?;
    let text = request.end().good()?;
    edits?;
    says(&text, "ao: left uncommitted, cannot tell whose change: motd, t-staged, t-theirs: ")?;
    for file in ["/etc/motd", "/etc/t-theirs", "/etc/t-staged"] {
        same(file, &fs::read_to_string(file).unwrap_or_default(), &"by hand\n".to_string())?;
    }
    Ok(())
}

/// What `beside` leaves, as git has it.
const BESIDE: &str = " M motd\nA  t-staged\n?? t-theirs";

/// Starts a request and kills it while a script of its package holds apk; `both`: apk too.
fn cut(argv: &[&str], both: bool) -> Result<(), String> {
    let mut first = held(argv)?;
    let apks = live("apk");
    if apks.is_empty() {
        return Err("no apk is at work".to_string());
    }
    first.child.kill().and_then(|()| first.child.wait()).map_err(|e| format!("it cannot be killed: {e}"))?;
    if both {
        for pid in apks {
            run(&["kill", "-9", &pid.to_string()]).good()?;
        }
        release()?;
        if !until(|| live("apk").is_empty()) {
            return Err("apk is still there".to_string());
        }
    }
    Ok(())
}

fn release() -> Result<(), String> {
    fs::remove_file(HOLD).map_err(|e| format!("{HOLD}: {e}"))
}

/// Everything as at the beginning.
fn fresh(start: &str) -> Result<(), String> {
    let _ = (fs::remove_file(HOLD), fs::remove_file(CUT));
    until(|| live("apk").is_empty());
    for name in installed() {
        run(&["apk", "del", "-q", name]).good()?;
    }
    for dir in fs::read_dir("/var/lib").into_iter().flatten().flatten() {
        let _ = fs::remove_file(dir.path().join("request.begun"));
        let _ = fs::remove_dir_all(dir.path().join("try"));
    }
    git(&["reset", "-q", "--hard", start])?;
    git(&["clean", "-qfd"])?;
    there(&[]).and_then(|()| status(""))
}

fn prepare() -> Result<String, String> {
    run(&["apk", "add", "-q", "git", "openssl"]).good()?;
    fs::create_dir_all("/usr/libexec/os").map_err(|e| e.to_string())?;
    for (from, to) in [("/bins/rang", "/usr/bin/rang"), ("/bins/ao", "/usr/bin/ao"), ("/bins/ao", "/usr/libexec/os/ao-priv")] {
        fs::copy(from, to).map_err(|e| format!("{from}: {e}"))?;
    }
    run(&["openssl", "genrsa", "-out", "/tmp/t.pem", "2048"]).good()?;
    run(&["openssl", "rsa", "-in", "/tmp/t.pem", "-pubout", "-out", "/etc/apk/keys/t.pub"]).good()?;
    let arch = run(&["apk", "--print-arch"]).good()?.trim().to_string();
    let hold = format!("#!/bin/sh\nwhile [ -e {HOLD} ]; do : > {HELD}; sleep 0.05; done\n");
    put("/tmp/hold.sh", &hold, 0o755)?;
    put("/tmp/makes.sh", &format!("{hold}mkdir -p /etc/t-made\necho made > /etc/t-made/by-script\n"), 0o755)?;
    put("/tmp/removes.sh", &format!("{hold}rm -f /etc/t-made/by-script\n"), 0o755)?;
    fs::create_dir_all(format!("{REPO}/{arch}")).map_err(|e| e.to_string())?;
    for name in NAMES {
        put(&format!("/tmp/{name}/etc/{name}.conf"), &format!("the file of {name}\n"), 0o644)?;
        put(&format!("/tmp/{name}/usr/share/{name}/data"), "data\n", 0o644)?;
        if name == NAMES[2] {
            put(&format!("/tmp/{name}/etc/init.d/{name}"), "#!/sbin/openrc-run\n", 0o755)?;
        }
        let (after, before) = if name == NAMES[1] { ("makes", "removes") } else { ("hold", "hold") };
        let (info, out) = (format!("name:{name}"), format!("{REPO}/{arch}/{name}-1.0-r0.apk"));
        run(&["apk", "mkpkg", "--info", &info, "--info", "version:1.0-r0", "--info", &format!("arch:{arch}"), "--info", "license:MIT", "--info", "description:a test",
            "--files", &format!("/tmp/{name}"), "--script", &format!("post-install:/tmp/{after}.sh"), "--script", &format!("post-deinstall:/tmp/{before}.sh"), "--sign-key", "/tmp/t.pem", "--output", &out]).good()?;
    }
    let id = std::env::var("PRODUCT_ID").map_err(|e| format!("PRODUCT_ID: {e}"))?;
    for list in ["packages", "services"] {
        put(&format!("/usr/share/{id}/desktop.{list}"), "t-three\n", 0o644)?;
    }
    fs::create_dir_all("/etc/runlevels/default").map_err(|e| e.to_string())?;
    // The program looks for git there first.
    fs::copy(std::env::current_exe().map_err(|e| e.to_string())?, "/usr/sbin/git").map_err(|e| e.to_string())?;
    let index = format!("apk mkndx --sign-key /tmp/t.pem --output {REPO}/{arch}/APKINDEX.tar.gz {REPO}/{arch}/*.apk");
    run(&["sh", "-c", &index]).good()?;
    put("/etc/apk/repositories", &format!("{REPO}\n"), 0o644)?;
    put("/etc/.gitignore", "/shadow\n/shadow-\n/machine-id\n/mtab\n/resolv.conf\n/hosts\n/hostname\n", 0o644)?;
    let lock = run(&["/usr/libexec/os/ao-priv", "world-lock"]).good()?;
    put("/etc/apk/world.lock", &lock, 0o644)?;
    for args in [&["init", "-q", "-b", "main"][..], &["config", "user.name", "test"], &["config", "user.email", "test.invalid"], &["add", "-A"], &["commit", "-q", "-m", "install"]] {
        git(args)?;
    }
    head()
}

type Check<'a> = (&'static str, Box<dyn Fn() -> Result<(), String> + 'a>);

fn checks(start: &str) -> Vec<Check<'_>> {
    let (one, two, three) = ("t-one", "t-two", "t-three");
    vec![
        ("ao is killed, its apk works on: the next request waits for that apk, and there are two commits, each with its own files", Box::new(move || {
            cut(&["ao", "--yes", one], false)?;
            let second = Beside::start(&["ao", "--yes", two], "/tmp/second")?;
            let waited = until(|| second.said().contains(WAITS));
            let meanwhile = same("the commits meanwhile", &head()?, &start.to_string());
            release()?;
            let text = second.end().good()?;
            meanwhile?;
            if !waited {
                return Err(format!("it did not wait\n{text}"));
            }
            says(&text, "`ao add t-one` was cut off")?;
            there(&[one, two])?;
            recorded(start, &[("add: t-one", &[one]), ("add: t-two", &[two])])
        })),
        ("ao and its apk are killed: the next request has apk do it again, and a file changed since then is named and not committed", Box::new(move || {
            cut(&["ao", "--yes", one], true)?;
            there(&[])?;
            put("/etc/motd", "by hand\n", 0o644)?;
            let text = run(&["ao", "--yes", two]).good()?;
            says(&text, "cannot tell whose change: motd")?;
            there(&[one, two])?;
            recorded(start, &[("add: t-one", &[one]), ("add: t-two", &[two])])?;
            git(&["checkout", "-q", "motd"]).map(drop)
        })),
        ("several packages at once, both killed, and a rang apply after it: one commit has them all", Box::new(move || {
            cut(&["ao", "--yes", one, three], true)?;
            run(&["rang", "apply"]).good()?;
            there(&[one, three])?;
            recorded(start, &[("add: t-one t-three", &[one, three])])
        })),
        ("the packages are out of reach when it is found: the install is taken back, and what it left is named", Box::new(move || {
            cut(&["ao", "--yes", one], true)?;
            fs::rename(REPO, "/away").map_err(|e| e.to_string())?;
            for f in fs::read_dir("/var/cache/apk").into_iter().flatten().flatten() {
                let _ = fs::remove_file(f.path());
            }
            let applied = Beside::start(&["rang", "apply"], "/tmp/second").map(Beside::end);
            fs::rename("/away", REPO).map_err(|e| e.to_string())?;
            let text = applied?.text;
            says(&text, "installing t-one failed")?;
            says(&text, "t-one.conf")?;
            there(&[])?;
            recorded(start, &[])?;
            status("?? t-one.conf")
        })),
        ("one of its packages is installed and committed by somebody else before the next request finds it, and that cannot finish it: what they committed stays", Box::new(move || {
            cut(&["ao", "--yes", one, two], true)?;
            run(&["apk", "add", "-q", one]).good()?;
            git(&["add", "-A"])?;
            git(&["commit", "-q", "-m", "theirs"])?;
            fs::rename(REPO, "/away").map_err(|e| e.to_string())?;
            for f in fs::read_dir("/var/cache/apk").into_iter().flatten().flatten() {
                let _ = fs::remove_file(f.path());
            }
            let applied = Beside::start(&["rang", "apply"], "/tmp/second").map(Beside::end);
            fs::rename("/away", REPO).map_err(|e| e.to_string())?;
            says(&applied?.text, "installing t-one t-two failed")?;
            there(&[one])?;
            says(&git(&["show", "HEAD:apk/world"])?, "t-one\n")?;
            says(&fs::read_to_string("/etc/apk/world").unwrap_or_default(), "t-one\n")
        })),
        ("ao rm is killed, its apk works on: the removal is recorded before the next request", Box::new(move || {
            run(&["ao", "--yes", one]).good()?;
            let from = head()?;
            cut(&["ao", "rm", "--yes", one], false)?;
            release()?;
            until(|| live("apk").is_empty());
            run(&["ao", "--yes", two]).good()?;
            there(&[two])?;
            recorded(&from, &[("rm: t-one", &[one]), ("add: t-two", &[two])])
        })),
        ("ao rm and its apk are killed: the next request removes it and records that", Box::new(move || {
            run(&["ao", "--yes", one]).good()?;
            let from = head()?;
            cut(&["ao", "rm", "--yes", one], true)?;
            run(&["ao", "--yes", two]).good()?;
            there(&[two])?;
            recorded(&from, &[("rm: t-one", &[one]), ("add: t-two", &[two])])
        })),
        ("ao try is killed, its apk works on: what it installed stays tried, and is in no commit", Box::new(move || {
            cut(&["ao", "try", "--yes", one], false)?;
            release()?;
            until(|| live("apk").is_empty());
            run(&["ao", "--yes", two]).good()?;
            there(&[one, two])?;
            recorded(start, &[("add: t-two", &[two])])?;
            run(&["/usr/libexec/os/ao-priv", "gc"]).good()?;
            there(&[two])
        })),
        ("the desktop comes, and ao is killed before or after the commit: the link of its service is in the commit, and there is only one", Box::new(move || {
            for when in ["before hash-object", "after update-ref"] {
                let told = |e: String| format!("{when}: {e}");
                fresh(start).map_err(told)?;
                put(CUT, when, 0o644)?;
                let first = run(&["ao", "--yes", three]);
                if first.code.is_some() || Path::new(CUT).exists() {
                    return Err(told(format!("it was not killed\n{}", first.text)));
                }
                fs::symlink_metadata("/etc/runlevels/default/t-three").map_err(|e| told(e.to_string()))?;
                run(&["ao", "--yes", two]).good().map_err(told)?;
                recorded(start, &[("add: t-three", &[three]), ("add: t-two", &[two])]).and_then(|()| status("")).map_err(told)?;
            }
            Ok(())
        })),
        ("the desktop goes, and ao is killed before or after the commit: the same", Box::new(move || {
            for when in ["before hash-object", "after update-ref"] {
                let told = |e: String| format!("{when}: {e}");
                fresh(start).map_err(told)?;
                run(&["ao", "--yes", three]).good().map_err(told)?;
                let from = head()?;
                put(CUT, when, 0o644)?;
                let first = run(&["ao", "rm", "--yes", three]);
                if first.code.is_some() || Path::new(CUT).exists() {
                    return Err(told(format!("it was not killed\n{}", first.text)));
                }
                run(&["ao", "--yes", two]).good().map_err(told)?;
                recorded(&from, &[("rm: t-three", &[three]), ("add: t-two", &[two])]).and_then(|()| status("")).map_err(told)?;
            }
            Ok(())
        })),
        ("killed at any moment, alone or with its apk: after the next request the package is installed and recorded, or neither", Box::new(move || {
            let mut whole = 0;
            for turn in 0..30 {
                let when = format!("{} ms after its start", turn * 12);
                let told = |e: String| format!("killed {when}: {e}");
                fresh(start).map_err(told)?;
                let mut first = Beside::start(&["ao", "--yes", one], "/tmp/first")?;
                std::thread::sleep(Duration::from_millis(turn * 12));
                let apks = live("apk");
                let _ = first.child.kill().and_then(|()| first.child.wait().map(drop));
                if turn % 2 == 0 {
                    apks.iter().for_each(|pid| drop(run(&["kill", "-9", &pid.to_string()])));
                }
                let text = run(&["ao", "--yes", two]).good().map_err(told)?;
                let want: &[(&str, &[&str])] = if installed().contains(one) { &[("add: t-one", &[one]), ("add: t-two", &[two])] } else { &[("add: t-two", &[two])] };
                recorded(start, want).and_then(|()| status("")).and_then(|()| same("notes of a request", &notes(), &0)).map_err(|e| told(format!("{e}\n{text}")))?;
                whole += usize::from(want.len() == 2);
            }
            // Some were killed before they began, some after: or this looked at one moment only.
            if (1..30).contains(&whole) { Ok(()) } else { Err(format!("{whole} of 30 were installed")) }
        })),
        ("ao try and its apk are killed: it is taken back", Box::new(move || {
            cut(&["ao", "try", "--yes", one], true)?;
            let text = run(&["ao", "--yes", two]).good()?;
            says(&text, "the try of t-one was cut off")?;
            there(&[two])?;
            recorded(start, &[("add: t-two", &[two])])
        })),
        ("files changed by hand while apk is at work for ao add: they are named, and the commit has the files of the package only", Box::new(move || {
            beside(&["ao", "--yes", one])?;
            recorded(start, &[("add: t-one", &[one])]).and_then(|()| status(BESIDE))
        })),
        ("the same for ao rm, of a package whose script made a file and removes it: that file is the package's", Box::new(move || {
            run(&["ao", "--yes", two]).good()?;
            let from = head()?;
            beside(&["ao", "rm", "--yes", two])?;
            there(&[])?;
            recorded(&from, &[("rm: t-two", &[two])]).and_then(|()| status(BESIDE))
        })),
        ("the same for ao try: they are not counted as the package's, neither when it is kept nor when it goes", Box::new(move || {
            beside(&["ao", "try", "--yes", one])?;
            recorded(start, &[])?;
            git(&["reset", "-q"])?;
            run(&["ao", "try", "--yes", "--promote", one]).good()?;
            recorded(start, &[("add: t-one", &[one])]).and_then(|()| status(" M motd\n?? t-staged\n?? t-theirs"))
        })),
        ("something is staged in /etc (F70): ao refuses, and the command it names unstages it, after which ao works and the file is as it was", Box::new(move || {
            put("/etc/motd", "by hand\n", 0o644)?;
            git(&["add", "motd"])?;
            let ran = run(&["ao", "--yes", one]);
            same("the status", &ran.code, &Some(1))?;
            there(&[])?;
            // As it stands in the message, without doas: this is root.
            let (_, rest) = ran.text.split_once("To unstage them: doas ").ok_or(ran.text.clone())?;
            let (command, _) = rest.split_once(" To record them: ").ok_or(rest.to_string())?;
            run(&command.split(' ').collect::<Vec<_>>()).good()?;
            run(&["ao", "--yes", one]).good()?;
            same("motd", &fs::read_to_string("/etc/motd").unwrap_or_default(), &"by hand\n".to_string())?;
            recorded(start, &[("add: t-one", &[one])]).and_then(|()| status(" M motd"))
        })),
        ("rang apply refuses a changed, a deleted and a new file of /etc (F70), and each command it names does what it says, for its own paths only", Box::new(move || {
            put("/etc/gone t", "committed\n", 0o644)?;
            git(&["add", "gone t"])?;
            git(&["commit", "-qm", "a file"])?;
            let motd = fs::read_to_string("/etc/motd").map_err(|e| e.to_string())?;
            let dirty = || -> Result<String, String> {
                put("/etc/motd", "by hand\n", 0o644)?;
                fs::remove_file("/etc/gone t").map_err(|e| e.to_string())?;
                put("/etc/new", "new\n", 0o644)?;
                let ran = run(&["rang", "apply"]);
                same("the status", &ran.code, &Some(1))?;
                status(" M motd\n D \"gone t\"\n?? new").or_else(|_| status(" D \"gone t\"\n M motd\n?? new"))?;
                Ok(ran.text)
            };
            // As they stand in the message, by a shell and without doas: this is root.
            let typed = |text: &str, from: &str, to: &str| -> Result<(), String> {
                let command = text.split_once(from).and_then(|(_, rest)| rest.split_once(to)).ok_or(text.to_string())?.0.replace("doas ", "");
                run(&["sh", "-c", &command]).good().map(drop)
            };
            let text = dirty()?;
            typed(&text, "To take back what was changed or deleted: ", ". New, so no commit has a copy: new. Nothing was changed")?;
            same("motd", &fs::read_to_string("/etc/motd").unwrap_or_default(), &motd)?;
            same("the deleted one", &fs::read_to_string("/etc/gone t").unwrap_or_default(), &"committed\n".to_string())?;
            status("?? new")?;
            let text = dirty()?;
            std::env::set_var("GIT_EDITOR", "echo by hand >");
            let recorded = typed(&text, "To record them: ", ". To take back");
            std::env::remove_var("GIT_EDITOR");
            recorded.and_then(|()| status(""))?;
            let held = git(&["ls-tree", "--name-only", "HEAD", "gone t", "new"])?;
            same("what the commit has of them", &held.trim().to_string(), &"new".to_string())
        })),
        ("a secret that is staged, and one that is committed (F70): the commands of rang diff and of the refusal take it out of both, and the file stays", Box::new(move || {
            let typed = |text: &str, from: &str, to: &str| -> Result<(), String> {
                let command = text.split_once(from).and_then(|(_, rest)| rest.split_once(to)).ok_or(text.to_string())?.0.replace("doas ", "");
                run(&["sh", "-c", &command]).good().map(drop)
            };
            let index = || git(&["ls-files", "--", "ssh"]).map(|l| l.trim().to_string());
            fs::create_dir_all("/etc/ssh").map_err(|e| e.to_string())?;
            put("/etc/ssh/ssh_host_t_key", "no key\n", 0o600)?;
            git(&["add", "-f", "ssh/ssh_host_t_key"])?;
            typed(&run(&["rang", "diff"]).text, "unstage it (", "), do not commit it")?;
            same("the index", &index()?, &String::new())?;
            git(&["add", "-f", "ssh/ssh_host_t_key"])?;
            git(&["commit", "-qm", "a mistake"])?;
            let refused = run(&["ao", "--yes", one]);
            same("the status", &refused.code, &Some(1))?;
            typed(&run(&["rang", "diff"]).text, "out of the repository (", "; it stays on the disk)")?;
            same("the index", &index()?, &String::new())?;
            git(&["reset", "-q"])?;
            typed(&refused.text, "take it out (", "; the file stays on the disk)")?;
            same("the index", &index()?, &String::new())?;
            let left = fs::read_to_string("/etc/ssh/ssh_host_t_key").unwrap_or_default();
            fs::remove_file("/etc/ssh/ssh_host_t_key").map_err(|e| e.to_string())?;
            same("the file", &left, &"no key\n".to_string())
        })),
        ("a name taken out of the world file by hand (F58): ao add, rm and try refuse and change nothing, until the edit is recorded or taken back", Box::new(move || {
            run(&["ao", "--yes", one, two]).good()?;
            let from = head()?;
            let world = fs::read_to_string("/etc/apk/world").map_err(|e| e.to_string())?;
            put("/etc/apk/world", &world.replace("t-one\n", ""), 0o644)?;
            for argv in [&["ao", "--yes", three][..], &["ao", "rm", "--yes", two], &["ao", "try", "--yes", three]] {
                let ran = run(argv);
                same(&format!("the status of {argv:?}"), &ran.code, &Some(1))?;
                says(&ran.text, "ao: t-one is no longer in /etc/apk/world")?;
            }
            there(&[one, two])?;
            recorded(&from, &[]).and_then(|()| status(" M apk/world"))?;
            // The name itself may be asked for again.
            run(&["ao", "--yes", one]).good()?;
            there(&[one, two])?;
            recorded(&from, &[]).and_then(|()| status(""))
        })),
    ]
}

fn inside() -> bool {
    std::env::set_var("LC_ALL", "C");
    std::env::set_var("HOME", "/root");
    let start = match prepare() {
        Ok(start) => start,
        Err(e) => {
            println!("FAIL - the container is ready\n  | {}", e.replace('\n', "\n  | "));
            return false;
        }
    };
    let mut good = true;
    for (what, check) in checks(&start) {
        let result = fresh(&start).and_then(|()| check()).and_then(|()| same("notes of a request", &notes(), &0));
        match result {
            Ok(()) => println!("ok   - {what}"),
            Err(why) => {
                good = false;
                let more = fs::read_to_string("/tmp/second").unwrap_or_default();
                println!("FAIL - {what}\n  | {}", format!("{why}\nthe last one beside it said:\n{more}").replace('\n', "\n  | "));
            }
        }
    }
    good
}

fn recipe(text: &str, key: &str) -> Option<String> {
    let value = text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='))?;
    Some(value.split(" #").next()?.trim().trim_matches('"').to_string())
}

fn outside(root: &str) -> Result<bool, String> {
    let text = fs::read_to_string(format!("{root}/recipe.conf")).map_err(|e| format!("recipe.conf: {e}"))?;
    let branch = recipe(&text, "ALPINE_BRANCH").ok_or("recipe.conf has no ALPINE_BRANCH")?;
    let id = recipe(&text, "PRODUCT_ID").ok_or("recipe.conf has no PRODUCT_ID")?;
    let bins = std::env::var("BIN").unwrap_or(format!("{root}/out/bin"));
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    // DOCKER_ARGS: more words for docker, for a run by hand.
    let more = std::env::var("DOCKER_ARGS").unwrap_or_default();
    let status = Command::new("docker")
        .args(["run", "--rm", "-e", &format!("PRODUCT_ID={id}"), "-v", &format!("{bins}:/bins:ro"), "-v", &format!("{}:/request_cut:ro", me.display())])
        .args(more.split_whitespace())
        .args([&format!("alpine:{}", branch.trim_start_matches('v')), "/request_cut", INSIDE])
        .status();
    status.map(|s| s.success()).map_err(|e| format!("docker: {e}"))
}

/// In the place of git: it is git, but for the one call at which `CUT` says to kill who made it.
fn stand_in(args: &[String]) -> ExitCode {
    let real = || {
        let mut c = Command::new("/usr/bin/git");
        c.args(args);
        c
    };
    let cut = fs::read_to_string(CUT).unwrap_or_default();
    match cut.split_once(' ').filter(|(_, word)| args.iter().any(|a| a == word)) {
        None => eprintln!("git: {}", real().exec()),
        Some((when, _)) => {
            if when == "after" {
                let _ = real().status();
            }
            let _ = fs::remove_file(CUT);
            run(&["kill", "-9", &parent_id().to_string()]);
        }
    }
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let mut args = std::env::args();
    let name = args.next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    if name.rsplit('/').next() == Some("git") {
        return stand_in(&args);
    }
    let good = match args.as_slice() {
        [word] if word == INSIDE && Path::new("/.dockerenv").exists() => Ok(inside()),
        [root] if word_is_a_checkout(root) => outside(root),
        _ => {
            eprintln!("usage: request_cut <checkout>");
            return ExitCode::from(2);
        }
    };
    match good {
        Ok(good) => ExitCode::from(u8::from(!good)),
        Err(e) => {
            println!("FAIL - {e}");
            ExitCode::from(1)
        }
    }
}

fn word_is_a_checkout(root: &str) -> bool {
    Path::new(root).join("recipe.conf").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_is_read_into_commits() {
        let log = "\u{1}add: t-one\n\napk/world\nt-one.conf\n\u{1}rm: a\n";
        let files = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
        assert_eq!(commits(log), [("add: t-one".to_string(), files(&["apk/world", "t-one.conf"])), ("rm: a".to_string(), files(&[]))]);
        assert_eq!(commits(""), []);
    }

    #[test]
    fn a_process_is_known_by_its_name_while_it_lives() {
        assert_eq!(is_called("12 (apk) S 1 1", "apk"), Some(12));
        assert_eq!(is_called("12 (apk) Z 1 1", "apk"), None);
        assert_eq!(is_called("12 (a) b) S 1", "apk"), None);
    }

    #[test]
    fn a_value_of_the_recipe_has_no_comment_and_no_quotes() {
        assert_eq!(recipe("X=1\nALPINE_BRANCH=\"v3\" # why\n", "ALPINE_BRANCH").as_deref(), Some("v3"));
    }
}
