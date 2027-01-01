//! `rang net login` (T08.5, D03.5): does a page stand between this machine and the network, as the
//! one of a hotel does, and where is it? It is asked with one plain HTTP request, to the host the
//! packages come from, which knows this machine already; and only when somebody runs this.
//!
//! The page is whatever the network says it is: its address is checked and shown, and a browser gets
//! it as one word. Nothing else of the answer is used.
use crate::json::quote as js;
use crate::{cnf, vendor};
use std::io::{IsTerminal, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HELP: &str = "\
usage: rang net login [--json]   is there a login page of this network? Opens it
It sends one HTTP request, without encryption, when it is run and at no other time, to
the first host in /etc/apk/repositories, which the packages come from: ";
const STATUS: &str = "
The page opens in chromium or firefox on the desktop, in links on a terminal, where one of
them is installed; the address is printed too.
--json: available, state (open, portal, offline or unclear), host, url, opened, reason
Exit status: 0 whatever the answer is; 2 usage error.
";
pub const MAN: &str = "\
.B rang net login
[\\-\\-json]
.PP
Says whether the network wants a login on a page of its own first, as in a hotel or a train, and opens
that page. It sends one HTTP request without encryption to the first host in /etc/apk/repositories, for the first
bytes of the package list, when it is run and at no other time; nothing in the system asks by itself. State is
\\fBopen\\fR when the list came, \\fBportal\\fR when the network answered with a page of its own, \\fBoffline\\fR when
nothing answered, and \\fBunclear\\fR when the answer was an error. The page opens in chromium or firefox on the
desktop, or in links on a terminal without \\-\\-json, where one is installed; url has its address (null when
there is none), opened says whether a browser was started, and reason why the state is offline or unclear.
.PP
The address comes from the network. A page there that asks for the password of this machine, or of anything
but the network, is a false one.
";
const TIME: Duration = Duration::from_secs(10);

/// The host and the path of the list of packages: of the first line that has a URL.
fn asked(repositories: &str) -> Option<(String, String)> {
    let line = repositories.lines().map(str::trim).find(|l| !l.starts_with('#') && l.contains("://"))?;
    let (host, path) = line.split_whitespace().last()?.split_once("://")?.1.split_once('/')?;
    let host = host.split(':').next()?;
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/~+".contains(&b));
    (!host.is_empty() && plain(host) && plain(path)).then(|| (host.to_string(), format!("/{}/{}/APKINDEX.tar.gz", path.trim_end_matches('/'), std::env::consts::ARCH)))
}

#[derive(Debug, PartialEq)]
enum State {
    Open,
    Portal(String),
    Offline(String),
    Unclear(String),
}

/// What an answer to the request says; `None`: it is none of HTTP.
fn state(answer: &[u8], host: &str, path: &str) -> Option<State> {
    let end = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&answer[..end]);
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next()?.strip_prefix("HTTP/1.")?.split(' ').nth(1)?.parse().ok()?;
    let here = || State::Portal(format!("http://{host}/"));
    Some(match status {
        // The list is a gzip file; a page is not.
        200 | 206 if answer[end + 4..].starts_with(&[0x1f, 0x8b]) => State::Open,
        200 | 206 | 511 => here(),
        300..=399 => {
            let to = lines.find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("location"))).map_or("", |(_, v)| v.trim());
            if to.strip_prefix("https://").and_then(|t| t.strip_prefix(host)) == Some(path) {
                return Some(State::Open);
            }
            let start = to.get(..8).unwrap_or(to).to_ascii_lowercase();
            let good = (start.starts_with("http://") || start == "https://") && to.len() < 2000 && to.bytes().all(|b| b.is_ascii_graphic());
            if good { State::Portal(to.into()) } else { here() }
        }
        _ => State::Unclear(format!("{host} answered with status {status}")),
    })
}

fn look(host: &str, port: u16, path: &str) -> State {
    let end = Instant::now() + TIME;
    let mut why = format!("the name {host} is not known");
    for to in (host, port).to_socket_addrs().into_iter().flatten() {
        let left = end.saturating_duration_since(Instant::now());
        let Some(left) = (!left.is_zero()).then_some(left) else { break };
        let talk = || -> std::io::Result<Vec<u8>> {
            let mut s = TcpStream::connect_timeout(&to, left.min(TIME / 2))?;
            s.set_write_timeout(Some(left))?;
            s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes=0-1\r\nConnection: close\r\n\r\n").as_bytes())?;
            let mut got = Vec::new();
            let mut buf = [0u8; 2048];
            // Of a page no more than its head is read.
            while got.len() < 16384 && got.windows(4).position(|w| w == b"\r\n\r\n").is_none_or(|at| got.len() < at + 6) {
                s.set_read_timeout(Some(end.saturating_duration_since(Instant::now()).max(Duration::from_millis(1))))?;
                match s.read(&mut buf)? {
                    0 => break,
                    n => got.extend_from_slice(&buf[..n]),
                }
            }
            Ok(got)
        };
        match talk() {
            Ok(got) => return state(&got, host, path).unwrap_or_else(|| State::Unclear(format!("the answer of {host} is none of HTTP"))),
            Err(e) => why = format!("{host}: {e}"),
        }
    }
    State::Offline(why)
}

/// Starts a browser with the page: on the desktop, or on this terminal, where it is waited for.
fn open(url: &str, terminal: bool) -> bool {
    let there = |name: &&&str| cnf::path_dirs(&std::env::var_os("PATH").unwrap_or_default()).iter().any(|d| cnf::command_in(d, name).is_some());
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Some(browser) = ["chromium", "firefox"].iter().find(|n| there(n)) {
            return Command::new(browser).arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok();
        }
    }
    terminal && ["links"].iter().any(|n| there(&n)) && Command::new("links").arg(url).status().is_ok()
}

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let found = asked(&String::from_utf8_lossy(&vendor::repositories().unwrap_or_default()));
    let json = match args.as_slice() {
        ["login"] => false,
        ["login", "--json"] | ["--json", "login"] => true,
        _ => {
            let help = args.contains(&"--help");
            let to: &mut dyn Write = if help { out } else { err };
            let _ = write!(to, "{HELP}{}.{STATUS}", found.map_or("none here".into(), |f| f.0));
            return if help { 0 } else { 2 };
        }
    };
    let (host, state) = match found {
        Some((host, path)) => (js(&host), look(&host, 80, &path)),
        None => ("null".into(), State::Unclear(format!("{} names no host to ask", vendor::REPOSITORIES))),
    };
    let _ = write!(out, "{}", tell(&host, &state, json, &mut |url| open(url, !json && std::io::stdin().is_terminal())));
    0
}

fn tell(host: &str, state: &State, json: bool, open: &mut dyn FnMut(&str) -> bool) -> String {
    let (word, url, opened, reason) = match state {
        State::Open => ("open", None, false, None),
        State::Portal(url) => ("portal", Some(url), open(url), None),
        State::Offline(why) => ("offline", None, false, Some(why)),
        State::Unclear(why) => ("unclear", None, false, Some(why)),
    };
    let text = |s: Option<&String>| s.map_or("null".into(), |s| js(s));
    if json {
        return format!("{{\"available\":true,\"state\":\"{word}\",\"host\":{host},\"url\":{},\"opened\":{opened},\"reason\":{}}}\n", text(url), text(reason));
    }
    match state {
        State::Open => "The network is open: no login page.\n".into(),
        State::Portal(url) => format!("This network has a login page{}: {url}\n", if opened { ", it opens in the browser" } else { "" }),
        State::Offline(why) => format!("Nothing answers: {why}.\n"),
        State::Unclear(why) => format!("Not clear: {why}.\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_is_that_of_the_first_repository() {
        let path = |p: &str| format!("{p}/{}/APKINDEX.tar.gz", std::env::consts::ARCH);
        assert_eq!(asked("# https://no.example/x\n/media/apks\nhttps://a.example/alpine/v3/main\nhttps://b.example/x\n"), Some(("a.example".into(), path("/alpine/v3/main"))));
        assert_eq!(asked("@edge http://a.example:8080/m/\n"), Some(("a.example".into(), path("/m"))));
        for none in ["", "/media/apks\n", "http://a.example\n", "http://a b/x y\n", "http://a.example/x\"y\n"] {
            assert_eq!(asked(none), None, "{none}");
        }
    }

    #[test]
    fn what_the_answers_mean() {
        let is = |answer: &str| state(answer.as_bytes(), "a.example", "/x/list");
        let portal = |url: &str| Some(State::Portal(url.into()));
        assert_eq!(state(b"HTTP/1.1 206 Partial Content\r\nA: b\r\n\r\n\x1f\x8b", "a.example", "/x/list"), Some(State::Open));
        assert_eq!(is("HTTP/1.1 301 Moved\r\nlocation: https://a.example/x/list\r\n\r\n"), Some(State::Open));
        assert_eq!(is("HTTP/1.1 302 Found\r\nLocation: http://192.0.2.1/login?x=1\r\n\r\n"), portal("http://192.0.2.1/login?x=1"));
        for page in ["200 OK\r\n\r\n<html>", "511 Login\r\n\r\n", "302 Found\r\n\r\n", "302 Found\r\nLocation: file:///etc/passwd\r\n\r\n", "302 Found\r\nLocation: http://a/\u{1b}[2J\r\n\r\n", "302 Found\r\nLocation: --version\r\n\r\n", "302 Found\r\nLocation: http://a/ b\r\n\r\n"] {
            assert_eq!(is(&format!("HTTP/1.0 {page}")), portal("http://a.example/"), "{page:?}");
        }
        assert!(matches!(is("HTTP/1.1 404 Not Found\r\n\r\n"), Some(State::Unclear(_))));
        for none in ["", "SSH-2.0\r\n\r\n", "HTTP/1.1 200 OK\r\n", "HTTP/1.1 x\r\n\r\n"] {
            assert_eq!(is(none), None, "{none:?}");
        }
    }

    #[test]
    fn one_request_and_what_is_told_of_it() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = std::net::TcpListener::local_addr(&listener).unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut got = [0u8; 4096];
            let n = s.read(&mut got).unwrap();
            s.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://192.0.2.1/in\r\n\r\n").unwrap();
            String::from_utf8_lossy(&got[..n]).into_owned()
        });
        let state = look("127.0.0.1", port, "/x/list");
        let request = server.join().unwrap();
        assert!(request.starts_with("GET /x/list HTTP/1.1\r\nHost: 127.0.0.1\r\n"), "{request}");
        let mut opened = Vec::new();
        assert_eq!(tell("\"h\"", &state, true, &mut |u| { opened.push(u.to_string()); true }), "{\"available\":true,\"state\":\"portal\",\"host\":\"h\",\"url\":\"http://192.0.2.1/in\",\"opened\":true,\"reason\":null}\n");
        assert_eq!(opened, ["http://192.0.2.1/in"]);
        // Nobody listens there any more.
        assert!(matches!(look("127.0.0.1", port, "/x/list"), State::Offline(_)));
    }
}
