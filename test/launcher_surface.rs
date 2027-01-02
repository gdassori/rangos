//! T08.19 acceptance harness, in Rust: boots the desktop image under QEMU/KVM with headless
//! sway, drives greetd/login/QMP keys/grim, and makes every fixed-point decision itself
//! (test/launcher_surface_check.rs). No Python or shell test logic.
//!
//! Invoked by test/launcher-surface.sh under a bounded timeout; it boots the desktop variant's
//! kernel and initramfs (out/ when VARIANT=desktop, otherwise out/desktop/).
#[path = "launcher_surface_check.rs"]
mod check;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

struct Recipe {
    id: String,
    name: String,
    user: String,
    cmdline: String,
    variant: String,
}

fn recipe(root: &Path) -> Recipe {
    let text = fs::read_to_string(root.join("recipe.conf")).expect("recipe.conf");
    let field = |key: &str| -> String {
        text.lines()
            .find_map(|l| l.trim().strip_prefix(&format!("{key}=")))
            .map(|v| v.trim().trim_matches('"').to_string())
            .unwrap_or_default()
    };
    // Same precedence as build.sh: a VARIANT in the environment replaces the recipe's own.
    let variant = std::env::var("VARIANT").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| field("VARIANT"));
    Recipe {
        id: field("PRODUCT_ID"),
        name: field("PRODUCT_NAME"),
        user: field("DEFAULT_USER"),
        cmdline: format!("{} os.test=1", field("CMDLINE")),
        variant,
    }
}

/// Desktop variant's outputs: `out/` when the effective variant is desktop (build.sh's own
/// layout), else `out/desktop/` (what test/build-variants.sh leaves for every other variant).
fn desktop_artifacts(root: &Path, rec: &Recipe) -> PathBuf {
    if rec.variant == "desktop" { root.join("out") } else { root.join("out/desktop") }
}

fn ensure_desktop_image(root: &Path, rec: &Recipe, dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let kernel = dir.join("kernel/vmlinuz");
    let initrd = dir.join("initrd.img");
    if kernel.is_file() && initrd.is_file() {
        return Ok((kernel, initrd));
    }
    if rec.variant == "desktop" {
        return Err(format!("missing {} or {}; run VARIANT=desktop ./build.sh all", kernel.display(), initrd.display()));
    }
    eprintln!("desktop artifacts missing in {}; running VARIANT=desktop ./build.sh all", dir.display());
    let built = Command::new("./build.sh")
        .args(["all"])
        .current_dir(root)
        .env("VARIANT", "desktop")
        .status().map_err(|e| format!("cannot run VARIANT=desktop ./build.sh all: {e}"))?;
    if !built.success() {
        return Err(format!("VARIANT=desktop ./build.sh all failed with {built}"));
    }
    if !kernel.is_file() || !initrd.is_file() {
        return Err(format!("VARIANT=desktop ./build.sh all did not produce {} and {}", kernel.display(), initrd.display()));
    }
    Ok((kernel, initrd))
}

/// Shared serial output of the guest, read by a thread while the main thread sends commands.
struct Serial {
    bytes: Arc<Mutex<Vec<u8>>>,
    pos: usize,
    stdin: std::process::ChildStdin,
    seq: usize,
    t0: Instant,
}

impl Serial {
    fn mark(&self, what: &str) {
        eprintln!("[+{}s] {what}", self.t0.elapsed().as_secs());
    }

    fn wait_for(&self, needle: &str, timeout: Duration) -> Option<String> {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            let (found, text) = {
                let guard = self.bytes.lock().unwrap();
                let text = String::from_utf8_lossy(&guard[self.pos..]);
                (text.contains(needle), clean(&text))
            };
            if found {
                return Some(text);
            }
            thread::sleep(Duration::from_millis(20));
        }
        None
    }


    /// Same handshake as test/qemu.py: sync, silence local echo, sync again.
    fn prime(&mut self) -> Result<(), String> {
        let mut answered = false;
        for _ in 0..10 {
            let tag = "SYNC";
            let begin = { self.bytes.lock().unwrap().len() };
            self.stdin.write_all(format!("echo {tag}$((6*7))\n").as_bytes()).map_err(|e| e.to_string())?;
            self.stdin.flush().map_err(|e| e.to_string())?;
            if self.wait_from(begin, &format!("{tag}42"), Duration::from_secs(60)).is_some() {
                answered = true;
                break;
            }
        }
        if !answered {
            return Err("no shell answered SYNC on the serial line".to_string());
        }
        self.stdin.write_all(b"stty -echo\n").map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())?;
        let begin = { self.bytes.lock().unwrap().len() };
        self.stdin.write_all(b"echo QUIET$((6*7))\n").map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())?;
        if self.wait_from(begin, "QUIET42", Duration::from_secs(60)).is_none() {
            return Err("cannot silence serial echo".to_string());
        }
        Ok(())
    }

    fn wait_from(&self, pos: usize, needle: &str, timeout: Duration) -> Option<String> {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            let guard = self.bytes.lock().unwrap();
            let text = String::from_utf8_lossy(&guard[pos..]);
            if text.contains(needle) {
                return Some(clean(&text));
            }
            drop(guard);
            thread::sleep(Duration::from_millis(20));
        }
        None
    }

    /// Runs one shell script in the guest's root shell, using the one-line `. /tmp/cmd.sh`
    /// protocol of test/qemu.py (a second line in the same serial write can be lost, F123).
    fn run(&mut self, script: &str, timeout: Duration) -> Result<String, String> {
        self.seq += 1;
        let n = self.seq;
        self.mark(&format!("run {n} begins: {}", script.lines().next().unwrap_or("")));
        let end_marker = format!("@@E{n}@@");
        let body = format!("echo @@B42@@\n{script}\nprintf '\\n{end_marker}\\n' $?\n");
        self.write_file("/tmp/cmd.sh", body.as_bytes())?;
        thread::sleep(Duration::from_millis(100));
        let data = self.bytes.lock().unwrap();
        self.pos = data.len();
        drop(data);
        self.stdin.write_all(b". /tmp/cmd.sh\n").map_err(|e| format!("serial write: {e}"))?;
        self.stdin.flush().map_err(|e| format!("serial flush: {e}"))?;
        let text = self.wait_for(&end_marker, timeout.max(Duration::from_secs(240))).ok_or_else(|| {
            let guard = self.bytes.lock().unwrap();
            let seen = String::from_utf8_lossy(&guard);
            format!("no answer for {end_marker}: {script}; serial tail: {}", clean(&seen[seen.len().saturating_sub(500)..]))
        })?;
        self.mark(&format!("run {n} answered"));
        let after = text.find("@@B42@@").map(|i| i + "@@B42@@".len()).unwrap_or(0);
        let before = text.find(&end_marker).unwrap_or(text.len());
        Ok(text[after..before].trim().to_string())
    }

    /// Writes a file in the guest over the serial line, with the checksum/retry protocol of
    /// test/qemu.py (F123: the serial line can drop characters without any log).
    fn write_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let b64 = base64_encode(bytes);
        let want = cksum(bytes);
        for attempt in 1..=3 {
            let pos = { self.bytes.lock().unwrap().len() };
            let mut batch = String::from("rm -f /tmp/cmd.b64\n");
            for chunk in b64.as_bytes().chunks(2048) {
                batch.push_str(&format!("printf %s {} >> /tmp/cmd.b64\n", std::str::from_utf8(chunk).unwrap()));
            }
            self.stdin.write_all(batch.as_bytes()).map_err(|e| e.to_string())?;
            self.stdin.flush().map_err(|e| e.to_string())?;
            thread::sleep(Duration::from_millis(400));
            let line = format!("base64 -d /tmp/cmd.b64 > '{path}'; rm -f /tmp/cmd.b64; echo @@W42 {attempt} $(cksum < '{path}')@@\n");
            self.stdin.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
            self.stdin.flush().map_err(|e| e.to_string())?;
            let needle = format!("@@W42 {attempt} {want}@@");
            if self.wait_from(pos, &needle, Duration::from_secs(120)).is_some() {
                self.mark(&format!("delivered {} ({} bytes)", path, bytes.len()));
                return Ok(());
            }
            // A damaged line can leave the shell waiting for an unterminated quote.
            self.stdin.write_all(b"\x03").map_err(|e| e.to_string())?;
            self.stdin.flush().map_err(|e| e.to_string())?;
            thread::sleep(Duration::from_millis(300));
            let again = { self.bytes.lock().unwrap().len() };
            self.stdin.write_all(b"echo AGAIN$((6*7))\n").map_err(|e| e.to_string())?;
            self.stdin.flush().map_err(|e| e.to_string())?;
            let _ = self.wait_from(again, "AGAIN42", Duration::from_secs(30));
        }
        return Err(format!("could not deliver {} ({} bytes) over serial", path, bytes.len()));
    }

    /// Reads a file from the guest as base64 over the serial line, verifying POSIX cksum so a
    /// character lost on the serial line (F123) is retried instead of corrupting a screenshot.
    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String> {
        let script = format!("base64 '{path}' 2>/dev/null && echo __CKSUM__ $(cksum < '{path}') || echo __NOFILE__");
        let mut last = String::new();
        for _ in 0..3 {
            let out = self.run(&script, Duration::from_secs(90))?;
            if out.contains("__NOFILE__") {
                return Err(format!("guest has no file {path}"));
            }
            let ck = out.lines().find_map(|l| l.trim().strip_prefix("__CKSUM__ ")).unwrap_or("").trim();
            let lines: Vec<&str> = out.lines().take_while(|l| !l.trim().starts_with("__CKSUM__")).collect();
            let b64: String = lines.iter().flat_map(|l| l.bytes())
                .filter(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/' || *b == b'=')
                .map(char::from).collect();
            if b64.is_empty() {
                last = "empty base64".to_string();
                continue;
            }
            match base64_decode(&b64) {
                Ok(data) if ck == cksum(&data) => return Ok(data),
                Ok(data) => last = format!("checksum mismatch: guest {ck}, local {}", cksum(&data)),
                Err(e) => last = e,
            }
        }
        Err(format!("could not read {path} whole over serial: {last}"))
    }

    /// Reads a picture of the whole screen, a file of grim's `-t ppm`. It is packed in the guest:
    /// its 3 MB take more than a minute over the serial line, and do not arrive whole (F123).
    fn read_picture(&mut self, path: &str) -> Result<check::Picture, String> {
        let said = self.run(&format!("gzip -c '{path}' > '{path}.gz' && echo PACKED"), Duration::from_secs(30))?;
        if !said.contains("PACKED") {
            return Err(format!("{path} cannot be packed: {said}"));
        }
        check::Picture::read(&unpack(&self.read_file(&format!("{path}.gz"))?)?)
    }
}

fn unpack(packed: &[u8]) -> Result<Vec<u8>, String> {
    let file = std::env::temp_dir().join(format!("launcher-surface-{}-{:?}.gz", std::process::id(), thread::current().id()));
    fs::write(&file, packed).map_err(|e| e.to_string())?;
    let out = Command::new("gzip").arg("-dc").arg(&file).output();
    let _ = fs::remove_file(&file);
    let out = out.map_err(|e| format!("gzip: {e}"))?;
    if !out.status.success() {
        return Err(format!("gzip: {}", String::from_utf8_lossy(&out.stderr)));
    }
    Ok(out.stdout)
}

fn clean(s: &str) -> String {
    let mut out = String::new();
    let mut esc = false;
    for c in s.chars() {
        if c == '\x1b' {
            esc = true;
            continue;
        }
        if esc {
            if c.is_ascii_alphabetic() || c == '~' {
                esc = false;
            }
            continue;
        }
        if c != '\r' && c != '\x08' {
            out.push(c);
        }
    }
    out
}

struct Qmp {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Qmp {
    fn connect(path: &Path) -> Result<Qmp, String> {
        for i in 0..100 {
            match UnixStream::connect(path) {
                Ok(stream) => {
                let mut q = Qmp { reader: BufReader::new(stream.try_clone().map_err(|e| e.to_string())?), writer: stream };
                let mut greeting = String::new();
                q.reader.read_line(&mut greeting).map_err(|e| e.to_string())?;
                if !greeting.contains("\"QMP\"") {
                    return Err(format!("no QMP greeting: {greeting}"));
                }
                q.command("{\"execute\":\"qmp_capabilities\"}")?;
                return Ok(q);
                }
                Err(e) if i == 99 => eprintln!("QMP connect: {e}"),
                Err(_) => {}
            }
            thread::sleep(Duration::from_millis(400));
        }
        Err(format!("no QMP socket at {}", path.display()))
    }

    fn command(&mut self, json: &str) -> Result<String, String> {
        self.writer.write_all(format!("{json}\n").as_bytes()).map_err(|e| e.to_string())?;
        self.writer.flush().map_err(|e| e.to_string())?;
        loop {
            let mut line = String::new();
            self.reader.read_line(&mut line).map_err(|e| e.to_string())?;
            if line.is_empty() {
                return Err("QMP closed".to_string());
            }
            if line.contains("\"return\"") || line.contains("\"error\"") {
                if line.contains("\"error\"") {
                    return Err(format!("QMP error for {json}: {}", line.trim()));
                }
                return Ok(line);
            }
        }
    }

    fn key(&mut self, name: &str) -> Result<(), String> {
        self.command(&format!("{{\"execute\":\"send-key\",\"arguments\":{{\"keys\":[{{\"type\":\"qcode\",\"data\":\"{name}\"}}],\"hold-time\":40}}}}"))?;
        // The same pause between keys as test/desktop.py's key().
        thread::sleep(Duration::from_millis(150));
        Ok(())
    }
}


/// POSIX cksum, as `cksum` in the guest prints it.
pub fn cksum(data: &[u8]) -> String {
    let mut crc = 0u32;
    let mut feed = |byte: u8| {
        crc ^= (byte as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04c1_1db7 } else { crc << 1 };
        }
    };
    for &b in data {
        feed(b);
    }
    let n = data.len();
    let width = (usize::BITS as usize - n.leading_zeros() as usize + 7) / 8;
    for i in 0..width {
        feed((n >> (8 * i)) as u8);
    }
    format!("{} {}", crc ^ 0xffff_ffff, n)
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (c.get(1).copied().unwrap_or(0) as u32) << 8 | c.get(2).copied().unwrap_or(0) as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if c.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if c.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let table = |c: u8| -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            b'=' => None,
            _ => None,
        }
    };
    let bytes: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        let mut count = 0;
        for &b in chunk {
            if let Some(v) = table(b) {
                n = (n << 6) | v as u32;
                count += 1;
            }
        }
        match count {
            4 => out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]),
            3 => out.extend_from_slice(&[(n >> 10) as u8, (n >> 2) as u8]),
            2 => out.push((n >> 4) as u8),
            _ => {}
        }
    }
    Ok(out)
}

fn fails_counter(fails: &mut usize, desc: &str, result: Result<String, String>) {
    match result {
        Ok(why) => println!("ok   - {desc}: {why}"),
        Err(why) => {
            *fails += 1;
            println!("FAIL - {desc}: {why}");
        }
    }
}


fn uid() -> u32 {
    String::from_utf8(Command::new("id").arg("-u").output().unwrap().stdout).unwrap().trim().parse().unwrap_or(1000)
}
fn kvm_gid() -> String {
    fs::read_to_string("/etc/group").unwrap_or_default().lines()
        .find_map(|l| l.strip_prefix("kvm:").and_then(|r| r.split(':').nth(1)))
        .unwrap_or("108").to_string()
}
fn gid() -> u32 {
    String::from_utf8(Command::new("id").arg("-g").output().unwrap().stdout).unwrap().trim().parse().unwrap_or(1000)
}

fn container_ids(filter: &str) -> Vec<String> {
    Command::new("docker").args(["ps", "-aq", "--filter", filter]).output()
        .map(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

fn remove_container(name: &str) {
    let _ = Command::new("docker").args(["kill", name]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = Command::new("docker").args(["rm", "-f", "--volumes", name])
        .stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// Owns the docker container + qemu child and guarantees it is gone on every exit path
/// (normal return, early Err, panic, or the harness being killed by `timeout`). Killing the
/// `docker run` client does NOT stop the container, so cleanup must remove the container itself
/// by name. A detached watchdog in its own session holds the read end of a pipe whose write end
/// lives in this struct: when the process dies without running Drop, the pipe closes and the
/// watchdog removes the container anyway.
struct Qemu {
    name: String,
    child: Child,
    watchdog: Option<(Child, std::process::ChildStdin)>,
}

impl Qemu {
    fn stop(&mut self) {
        let start = Instant::now();
        let _ = self.child.kill();
        let _ = self.child.wait();
        eprintln!("[cleanup +{}s] qemu client reaped", start.elapsed().as_secs());
        for _ in 0..3 {
            remove_container(&self.name);
            if container_ids(&format!("name={}", self.name)).is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(300));
        }
        // Verify the container is gone; never leave a background guest behind.
        for id in container_ids(&format!("name={}", self.name)) {
            let _ = Command::new("docker").args(["rm", "-f", &id])
                .stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
        if let Some((_, pipe)) = self.watchdog.take() {
            drop(pipe); // wake the watchdog; its removal is idempotent
        }
        eprintln!("[cleanup +{}s] container {} removed", start.elapsed().as_secs(), self.name);
    }
}

impl Drop for Qemu {
    fn drop(&mut self) {
        self.stop();
    }
}

fn main() {
    let root = std::env::current_dir().expect("current directory");
    let rec = recipe(&root);
    let test_dir = root.join("out/test");
    fs::create_dir_all(&test_dir).expect("out/test");
    // Stale screenshots/trees of an earlier harness may be root-owned (qemu.py wrote them as
    // container root): unlink before writing so the desktop user's harness can replace them.
    for name in ["launcher-surface-dark", "launcher-surface-light", "launcher-surface-typed"] {
        for ext in ["png", "ppm", "tree"] {
            let _ = fs::remove_file(test_dir.join(format!("{name}.{ext}")));
        }
    }
    let _ = fs::remove_file(test_dir.join("launcher-surface.bench"));
    let qmp_path = test_dir.join("launcher-surface-qmp.sock");
    let artifacts = desktop_artifacts(&root, &rec);
    let (kernel, initrd) = match ensure_desktop_image(&root, &rec, &artifacts) {
        Ok(pair) => pair,
        Err(why) => {
            println!("FAIL - desktop image: {why}");
            std::process::exit(1);
        }
    };
    println!("ok   - desktop variant artifacts: {} (VARIANT={})", artifacts.display(), rec.variant);
    let guest = |p: &Path| format!("/work/{}", p.strip_prefix(&root).unwrap_or(p).display());
    let kernel_arg = guest(&kernel);
    let initrd_arg = guest(&initrd);

    // Thin invocation of the established QEMU container (test/Dockerfile, test/common.sh):
    // all test logic, measurements and assertions are in this Rust program.
    let hash = String::from_utf8(Command::new("sha256sum").arg(root.join("test/Dockerfile")).output().expect("sha256sum").stdout).unwrap();
    let image = format!("{}-qemu:{}", rec.id, hash.split_whitespace().next().unwrap_or_default().chars().take(12).collect::<String>());
    if !Command::new("docker").args(["image", "inspect", &image]).stdout(Stdio::null()).stderr(Stdio::null()).status().expect("docker").success() {
        let built = Command::new("docker")
            .args(["build", "-q", "-t", &image])
            .arg(root.join("test"))
            .output().expect("docker build");
        assert!(built.status.success(), "cannot build QEMU image: {}", String::from_utf8_lossy(&built.stderr));
    }
    let prefix = format!("{}-qemu-surface-", rec.id);
    // Never leave a stale container from a previous crash behind.
    for id in container_ids(&format!("name={prefix}")) {
        remove_container(&id);
    }
    let container = format!("{}{}", prefix, std::process::id());
    let watchdog_script = "while IFS= read -r _; do :; done; docker kill \"$1\" >/dev/null 2>&1; docker rm -f --volumes \"$1\" >/dev/null 2>&1";
    let watchdog = Command::new("setsid")
        .args(["sh", "-c", watchdog_script, "sh", &container])
        .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().ok().and_then(|mut w| w.stdin.take().map(|pipe| (w, pipe)));
    let mut qemu = Command::new("docker");
    qemu.args(["run", "--rm", "-i", "--name", &container,
        "--device", "/dev/kvm", "--user", &format!("{}:{}", uid(), gid()), "--group-add", &kvm_gid(),
        "-e", &format!("HOST_UID={}", uid()),
        "-e", &format!("HOST_GID={}", gid()),
        "-v", &format!("{}:/work", root.display()), &image, "qemu-system-x86_64",
        "-machine", "q35", "-m", "3G", "-enable-kvm", "-cpu", "host", "-smp", "2",
        "-display", "none", "-monitor", "none", "-serial", "stdio", "-no-reboot",
        "-device", "virtio-rng-pci", "-device", "virtio-gpu-pci", "-nic", "none",
        "-kernel", kernel_arg.as_str(), "-initrd", initrd_arg.as_str(),
        "-append", &rec.cmdline, "-vga", "none",
        "-qmp", "unix:/work/out/test/launcher-surface-qmp.sock,server=on,wait=off"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::from(fs::File::create(test_dir.join("qemu-stderr.log")).unwrap()));
    let _ = fs::remove_file(&qmp_path);
    let child: Child = qemu.spawn().expect("qemu-system-x86_64 with KVM");
    let mut qemu = Qemu { name: container, child, watchdog };
    let stdout = qemu.child.stdout.take().unwrap();
    let bytes = Arc::new(Mutex::new(Vec::<u8>::new()));
    let shared = bytes.clone();
    let mut serial_log = fs::File::create(test_dir.join("harness-serial.log")).unwrap();
    let mut ci_log = fs::File::create(test_dir.join("serial.log")).unwrap();
    thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut reader = stdout;
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let _ = serial_log.write_all(&buf[..n]);
                    let _ = ci_log.write_all(&buf[..n]);
                    shared.lock().unwrap().extend_from_slice(&buf[..n]);
                }
            }
        }
    });
    let mut serial = Serial { bytes: bytes.clone(), pos: 0, stdin: qemu.child.stdin.take().unwrap(), seq: 0, t0: Instant::now() };
    let mut fails = 0;
    let outcome = run(&mut serial, &qmp_path, &rec, &root, &test_dir, &mut fails);
    drop(serial);
    qemu.stop();
    let _ = fs::remove_file(&qmp_path);
    if let Err(why) = outcome {
        fails += 1;
        println!("FAIL - harness: {why}");
    }
    println!("launcher_surface.rs: the end");
    std::process::exit(if fails == 0 { 0 } else { 1 });
}

fn run(serial: &mut Serial, qmp_path: &Path, rec: &Recipe, root: &Path, out: &Path, fails: &mut usize) -> Result<(), String> {
    let boot = serial.wait_for("OS-READY", Duration::from_secs(360));
    fails_counter(fails, "the desktop image boots under QEMU/KVM", boot.map(|_| "OS-READY".to_string()).ok_or_else(|| {
        let guard = serial.bytes.lock().unwrap();
        let seen = String::from_utf8_lossy(&guard);
        let stderr = fs::read_to_string(std::env::current_dir().unwrap().join("out/test/qemu-stderr.log")).unwrap_or_default();
        format!("no OS-READY; serial tail: {}; stderr: {}", &seen[seen.len().saturating_sub(1000)..], &stderr[stderr.len().saturating_sub(1000)..])
    }));
    if *fails > 0 {
        return Err("boot failed".to_string());
    }
    serial.prime()?;
    let mut qmp = Qmp::connect(qmp_path)?;

    // Login to sway on console 7 as the account of the recipe. Files are written through QMP
    // (reliable binary guest-file-write), commands run over the serial line.
    let toml = format!("[terminal]\nvt = 7\n[default_session]\ncommand = \"/bin/cat\"\nuser = \"greetd\"\n[initial_session]\ncommand = \"/usr/libexec/os/session-sway\"\nuser = \"{}\"\n", rec.user);
    serial.write_file("/tmp/greetd.toml", toml.as_bytes())?;
    serial.run(&format!("install -d -o {0} -g {0} -m 700 /home/{0}; rm -f /run/greetd.run; greetd --config /tmp/greetd.toml > /tmp/greetd.log 2>&1 &", rec.user), Duration::from_secs(30))?;
    let diag = serial.run("cat /tmp/greetd.log 2>/dev/null; pgrep -a sway || true", Duration::from_secs(20))?;
    serial.mark(&format!("greetd state: {}", diag.replace('\n', " | ")));

    let in_session = |serial: &mut Serial, script: &str| -> Result<String, String> {
        let body = format!("export HOME=/home/{0} XDG_RUNTIME_DIR=/run/user/$(id -u) XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland\nsockets() {{ export SWAYSOCK=$(ls -t $XDG_RUNTIME_DIR/sway-ipc.*.sock 2>/dev/null | head -n 1) WAYLAND_DISPLAY=$(cd $XDG_RUNTIME_DIR 2>/dev/null && ls wayland-? 2>/dev/null); }}\nsockets\ncd\n{script}\n", rec.user);
        serial.write_file("/tmp/in-session", body.as_bytes())?;
        serial.run(&format!("su {} -s /bin/sh -c 'sh /tmp/in-session' 2>&1", rec.user), Duration::from_secs(90))
    };
    let login = in_session(serial, "i=0; until swaymsg -t get_version >/dev/null 2>&1; do i=$((i+1)); [ $i -lt 120 ] || break; sleep 1; done; swaymsg -t get_version")?;
    fails_counter(fails, "a login of the account reaches sway", if login.contains("sway") { Ok(login.trim().to_string()) } else { Err(login) });
    // `swaymsg -t get_tree` can give up after three seconds on a busy runner; ask again up to
    // five times when the answer is not JSON (F170 aside: this is the command, not a helper pipe).
    let sway_tree = |serial: &mut Serial| -> Result<String, String> {
        let mut last = String::new();
        for attempt in 1..=5 {
            last = in_session(serial, "swaymsg -r -t get_tree")?;
            if check::parse_json(&last).is_ok() {
                return Ok(last);
            }
            if attempt < 5 {
                thread::sleep(Duration::from_secs(2));
            }
        }
        Ok(last)
    };

    // End the foot-hosted resident of T08.18 and start the measured layer-surface resident.
    serial.run("pkill -x os-launcher || true", Duration::from_secs(20))?;
    thread::sleep(Duration::from_secs(2));
    let started = in_session(serial, "(RANG_SURFACE=1 /usr/libexec/os/os-launcher --resident --show > /tmp/surface-resident.log 2>&1 &); sleep 3; pgrep -f 'os-launcher --resident'; cat /tmp/surface-resident.log")?;
    let pid = started.lines().find_map(|l| l.trim().parse::<u64>().ok());
    let Some(pid) = pid else { return Err(format!("surface resident did not start: {started}")) };
    fails_counter(fails, "the layer-surface resident is running", Ok(format!("pid {pid}")));

    // A fullscreen foot, so the card must be an overlay layer surface above it.
    in_session(serial, "(setsid foot --app-id=fullscreen.foot -f </dev/null >/dev/null 2>&1 -- sleep 3600 &); sleep 2; swaymsg '[app_id=\"^fullscreen\\.foot$\"] fullscreen'")?;
    let tree = sway_tree(serial)?;
    fails_counter(fails, "a fullscreen foot is open", if tree.contains("fullscreen.foot") && tree.contains("\"fullscreen_mode\": 1") {
        Ok("fullscreen.foot".to_string())
    } else {
        Err("no fullscreen foot in sway tree".to_string())
    });

    let measure = |serial: &mut Serial, name: &str, shot: &str, out: &Path, fails: &mut usize| -> Result<(), String> {
        let json = in_session(serial, "rang theme --json")?;
        let see = |serial: &mut Serial| -> Result<check::Picture, String> {
            in_session(serial, "grim -t ppm /tmp/launcher-surface.ppm")?;
            serial.read_picture("/tmp/launcher-surface.ppm")
        };
        in_session(serial, "rang launcher hide")?;
        thread::sleep(Duration::from_millis(500));
        let behind = see(serial)?.at(640, 400).ok_or("an empty picture")?;
        in_session(serial, "rang launcher show")?;
        thread::sleep(Duration::from_millis(1500));
        fails_counter(fails, &format!("T08.24: {name}: the field and the body are round, and what is behind them shows around them"),
            check::launcher_shapes(&see(serial)?, &json, behind));

        let tree_text = sway_tree(serial)?;
        fs::write(out.join(format!("{name}.tree")), &tree_text).map_err(|e| e.to_string())?;
        fails_counter(fails, &format!("no new launcher window node ({name})"), check::tree_ok(&tree_text, &rec.id));

        let png_path = format!("/tmp/{shot}.png");
        in_session(serial, &format!("grim {png_path}"))?;
        let png = serial.read_file(&png_path)?;
        if !png.starts_with(b"\x89PNG") {
            return Err(format!("{shot}: grim did not write a PNG"));
        }
        fs::write(out.join(format!("{shot}.png")), &png).map_err(|e| e.to_string())?;

        let stat = serial.run(&format!("stat -c %s /usr/libexec/os/os-launcher; ps -o pid,rss,args | awk -v p={pid} '$1==p {{v=$2; if (v ~ /m$/) {{sub(/m$/, \"\", v); print v*1024}} else print v+0}}'; awk '{{print $2 * 4}}' /proc/{pid}/statm"), Duration::from_secs(20))?;
        let lines: Vec<&str> = stat.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if lines.len() < 2 {
            return Err(format!("no size/RSS measurement: {stat}"));
        }
        let size = lines[0].parse::<u64>().map_err(|e| e.to_string())?;
        let rss = lines[1].parse::<u64>().map_err(|e| e.to_string())?;
        fails_counter(fails, &format!("binary size and RSS ({name})"), check::budgets_ok(size, rss));
        if lines.len() >= 3 {
            let statm = lines[2].parse::<u64>().unwrap_or(0);
            fails_counter(fails, &format!("RSS by statm ({name})"), check::budgets_ok(size, statm));
        }
        println!("{name} screenshot: {} bytes", png.len());
        Ok(())
    };

    measure(serial, "launcher-surface-dark", "launcher-surface-dark", out, fails)?;

    // Keys go to the layer surface, not to the fullscreen foot beneath it.
    for key in ["d", "i"] {
        qmp.key(key)?;
    }
    thread::sleep(Duration::from_millis(1000));
    in_session(serial, "grim -t ppm /tmp/launcher-surface-typed.ppm")?;
    let typed = serial.read_picture("/tmp/launcher-surface-typed.ppm")?;
    let hits = typed.count((464, 182, 40, 24), [216, 222, 233]);
    let said = format!("{hits} pixels of the typed line in the field");
    fails_counter(fails, "typing reaches the surface over fullscreen foot", if hits >= 12 { Ok(said) } else { Err(said) });
    let json = in_session(serial, "rang theme --json")?;
    fails_counter(fails, "T08.24: the selected row is a pill with a dot", check::selected_row(&typed, &json));
    in_session(serial, "grim /tmp/launcher-surface-typed.png")?;
    fs::write(out.join("launcher-surface-typed.png"), serial.read_file("/tmp/launcher-surface-typed.png")?).map_err(|e| e.to_string())?;
    qmp.key("esc")?;
    qmp.key("esc")?;
    thread::sleep(Duration::from_millis(500));

    in_session(serial, "rang theme os-light")?;
    thread::sleep(Duration::from_millis(1000));
    measure(serial, "launcher-surface-light", "launcher-surface-light", out, fails)?;

    // A notification has the same round shape. mako read its settings when the session began. It is
    // not seen over a fullscreen window: on another workspace, before a ground of one colour.
    in_session(serial, "rang launcher hide; swaymsg -q 'workspace number 9, output * bg #305070 solid_color'; sleep 1; export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus; makoctl reload; notify-send 'A notification' 'with two lines'")?;
    thread::sleep(Duration::from_millis(1500));
    in_session(serial, "grim -t ppm /tmp/note.ppm; grim /tmp/note.png; export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus; makoctl dismiss -a; swaymsg -q 'workspace number 1'")?;
    let json = in_session(serial, "rang theme --json")?;
    let note = serial.read_picture("/tmp/note.ppm")?;
    fs::write(out.join("notification-light.png"), serial.read_file("/tmp/note.png")?).map_err(|e| e.to_string())?;
    let behind = note.at(640, 400).ok_or("an empty picture")?;
    fails_counter(fails, "T08.24: a notification is round, with the accent as its edge", check::note_shapes(&note, &json, behind));

    in_session(serial, "rang theme contrast")?;
    thread::sleep(Duration::from_millis(1000));
    measure(serial, "launcher-surface-contrast", "launcher-surface-contrast", out, fails)?;

    let bench = in_session(serial, "rang launcher bench --show")?;
    fails_counter(fails, "Done-check: rang launcher bench --show", check::bench_ok(&bench));
    in_session(serial, "rang launcher hide")?;

    let reports = [("launcher-surface-dark", "The launcher layer surface: in os-dark"),
                   ("launcher-surface-light", "The launcher layer surface: in os-light")];
    let ids = ["launcher-surface-dark", "launcher-surface-light"];
    let published = check::publish_showcase(root, &rec.name, &reports)
        .and_then(|_| check::validate_showcase_file(&root.join("out/ci/showcase/index.json"), &ids));
    fails_counter(fails, "Done-check: the two screenshots are added to the published report", published);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_was_packed_is_the_same_again() {
        let plain: Vec<u8> = b"P6\n2 1\n255\n".iter().chain(&[1, 2, 3, 250, 251, 252]).copied().collect();
        let mut gzip = Command::new("gzip").arg("-c").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        gzip.stdin.take().unwrap().write_all(&plain).unwrap();
        let packed = gzip.wait_with_output().unwrap().stdout;
        assert_eq!(unpack(&packed).unwrap(), plain);
        assert!(check::Picture::read(&unpack(&packed).unwrap()).is_ok());
        assert!(unpack(&packed[..12]).is_err());
    }
}
