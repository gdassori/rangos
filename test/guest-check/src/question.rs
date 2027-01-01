//! F161: a question of `rang priv` that ends by itself while the person types the password. The rest
//! of it goes to no window: what reads the console in front may be the program that asked.
use crate::machine::{change, front, password, root, shown, Machine, Reader};
use crate::Report;
use std::path::PathBuf;
use std::process::Child;
use std::time::Instant;

const OVER: &str = "The question is over";
const WAY_BACK: &str = "Escape: back";
/// The reader is on this one, and the questions on 12.
const READ: u8 = 9;

/// `/etc/<product>/priv.policy`. What was in it comes back at the end.
struct Policy {
    path: PathBuf,
    text: String,
}

impl Policy {
    fn find() -> Result<Policy, String> {
        let etc = std::fs::read_dir("/etc").map_err(|e| format!("/etc: {e}"))?;
        let path = etc.flatten().map(|d| d.path().join("priv.policy")).find(|p| p.is_file()).ok_or("no priv.policy below /etc")?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Policy { path, text })
    }

    fn write(&self, text: &str) -> Result<(), String> {
        std::fs::write(&self.path, text).map_err(|e| format!("{}: {e}", self.path.display()))
    }

    /// From now on a question stands for so many seconds.
    fn limit(&self, secs: u64) -> Result<(), String> {
        self.write(&limited(&self.text, secs))
    }

    fn back(&self) -> Result<(), String> {
        self.write(&self.text)
    }
}

impl Drop for Policy {
    fn drop(&mut self) {
        let _ = self.back();
    }
}

/// The policy with a line `timeout <secs>` before its first `ask`.
fn limited(policy: &str, secs: u64) -> String {
    let at = policy.lines().position(|l| l.starts_with("ask")).unwrap_or(usize::MAX);
    let mut text = String::new();
    for (n, line) in policy.lines().enumerate() {
        if n == at {
            text += &format!("timeout {secs}\n");
        }
        text += &format!("{line}\n");
    }
    text
}

fn ask(m: &Machine, request: &str) -> Result<Child, String> {
    m.start(&format!("rang priv exec -- {request}"))
}

/// Waits for the question on console 12, and for the first second of it, which takes no key.
fn asked(m: &Machine, report: &mut Report, what: &str, request: &str) {
    let s = m.screen(12, &format!("exec /usr/bin/{request}"), 30.0);
    report.check(what, s.came && s.front == "tty12", &s.told());
    m.rest(1.5);
}

/// A yes, and then the question for the password.
fn yes(m: &mut Machine) -> Result<(), String> {
    m.types("a")?;
    let s = m.screen(12, "Password of", 30.0);
    if s.came { Ok(()) } else { Err(format!("the question asks for no password\n{}", s.told())) }
}

/// After how many seconds the console of the reader is in front again.
fn back(m: &Machine, secs: f64) -> Option<f64> {
    let start = Instant::now();
    m.until(secs, || front() == format!("tty{READ}")).then(|| start.elapsed().as_secs_f64())
}

/// After a refusal the account has to wait; the daemon, started anew, has forgotten it.
fn rested(m: &Machine) -> Result<(), String> {
    root(&["rc-service", "-q", "os-privd", "restart"])?;
    let socket = std::path::Path::new("/run/os/priv.sock");
    if m.until(20.0, || socket.exists()) { Ok(()) } else { Err(format!("no {}", socket.display())) }
}

/// How a question ends that the person does not end.
enum Way {
    /// Nothing is done: its time is up.
    Time,
    /// The program that asked.
    Asker,
    /// The daemon; the supervisor starts it again.
    Daemon,
    Service,
}

impl Way {
    fn happens(&self) -> Result<(), String> {
        match self {
            Way::Time => Ok(()),
            Way::Asker => root(&["pkill", "-9", "-f", "^rang priv exec -- id$"]).map(drop),
            Way::Daemon => root(&["pkill", "-9", "-f", "^/usr/libexec/os/os-privd$"]).map(drop),
            Way::Service => root(&["rc-service", "-q", "os-privd", "restart"]).map(drop),
        }
    }
}

/// On the text consoles. Console 9 is in front and has a reader, as a window has one.
pub fn on_the_consoles(m: &mut Machine, report: &mut Report) -> Result<(), String> {
    let password = password()?;
    let (first, rest) = password.split_at(4);
    let policy = Policy::find()?;
    let reader = Reader::on(READ)?;
    change(READ)?;
    m.types("x")?;
    let mut keys = 1;
    report.check("what is typed on the console in front reaches its reader", m.arrived(&reader) == keys, "");

    let limit = m.secs(15.0).as_secs();
    let gone = "who asked is gone";
    let ways = [
        ("the time is up", Way::Time, format!("no answer in {limit} s")),
        ("the asker is killed", Way::Asker, gone.into()),
        ("the daemon is killed", Way::Daemon, gone.into()),
        ("the service is started anew", Way::Service, gone.into()),
    ];
    for (what, way, why) in ways {
        policy.limit(limit)?;
        let half = ask(m, "id")?;
        asked(m, report, &format!("a question, and in the middle of the password {what}"), "id");
        let next = if matches!(way, Way::Asker) { Some(ask(m, "id -u")?) } else { None };
        yes(m)?;
        m.types(first)?;
        way.happens()?;
        let ended = m.end(half, 60.0)?;
        policy.back()?;
        let over = m.screen(12, OVER, 30.0);
        m.types(&format!("{rest}\n"))?;
        let got = m.arrived(&reader);
        report.check(&format!("{what}: no key of the rest of the password reaches the console from before"), got == keys, &format!("{} keys", got - keys));
        report.check("the question stays refused, and is not asked again", ended.refused(), &ended.told());
        let s = m.screen(12, OVER, 1.0);
        report.check(
            "console 12 stays, and says why it is over and how to go on",
            over.came && s.came && s.front == "tty12" && s.text.contains(&why) && s.text.contains(WAY_BACK),
            &s.told(),
        );
        if matches!(way, Way::Time) {
            // `limit` is in the seconds of this machine already; `back` takes the usual ones.
            let after = back(m, 8.0 * 15.0);
            report.check(
                "when no key comes any more for five times the time of a question, the person is back",
                after.is_some_and(|a| a > 4.0 * limit as f64),
                &format!("after {after:?} s, a question stands {limit} s"),
            );
        } else {
            m.types("\x1b")?;
        }
        if let Some(next) = next {
            asked(m, report, "the request that waited is asked now, not before", "id -u");
            m.types("d")?;
            let ended = m.end(next, 60.0)?;
            report.check("and the person's no ends it", ended.refused(), &ended.told());
        }
        keys = returned(m, report, &reader, keys)?;
        rested(m)?;
    }

    three_wrong(m, report, &reader, &mut keys)?;
    untouched(m, report, &policy, limit)?;
    change(1)?;
    free(m, report);
    Ok(())
}

/// The reader's console is in front, and the next key is the reader's. How many it has then.
fn returned(m: &mut Machine, report: &mut Report, reader: &Reader, keys: usize) -> Result<usize, String> {
    let came = back(m, 20.0);
    m.types("x")?;
    let got = m.arrived(reader);
    report.check("then the person is where they were, and what they type arrives again", came.is_some() && got == keys + 1, &format!("back: {came:?}, {} keys", got - keys));
    Ok(got)
}

<<<<<<< HEAD
/// The password is wrong for the third time, and the person types it once more. In each is an arrow,
/// which is no Escape (F168): that would be the no, and the person back on their console.
=======
/// The password is wrong for the third time, and the person types it once more.
>>>>>>> origin/main
fn three_wrong(m: &mut Machine, report: &mut Report, reader: &Reader, keys: &mut usize) -> Result<(), String> {
    let asker = ask(m, "id")?;
    asked(m, report, "a question, and three wrong passwords", "id");
    yes(m)?;
    for n in 1..=3 {
<<<<<<< HEAD
        m.types("wro\u{2191}ng\n")?;
=======
        m.types("wrong\n")?;
>>>>>>> origin/main
        // The third one clears the console.
        let told = m.until(30.0, || { let s = shown(12); s.matches("That is not the password.").count() >= n || s.contains(OVER) });
        if !told {
            return Err(format!("nothing is said of the wrong password {n}\n{}", shown(12)));
        }
    }
    let ended = m.end(asker, 60.0)?;
    m.types("a fourth\n")?;
    let s = m.screen(12, "The question is over: three wrong passwords", 30.0);
    let got = m.arrived(reader);
    report.check(
        "three wrong passwords are a no, and who types a fourth types it on console 12, which says that it is over",
        ended.refused() && s.came && s.front == "tty12" && s.text.contains(WAY_BACK) && got == *keys,
        &format!("{}\n{} keys\n{}", ended.told(), got - *keys, s.told()),
    );
    m.types("\x1b")?;
    *keys = returned(m, report, reader, *keys)?;
    rested(m)
}

/// Console 12 is empty between two questions: what is typed there then is not for the next one.
fn untouched(m: &mut Machine, report: &mut Report, policy: &Policy, limit: u64) -> Result<(), String> {
    change(12)?;
    m.types("abc")?;
    change(READ)?;
    policy.limit(limit)?;
    let asker = ask(m, "id")?;
    asked(m, report, "a question that nobody answers", "id");
    let ended = m.end(asker, 60.0)?;
    policy.back()?;
    let came = back(m, 15.0);
    report.check(
        "a question nobody has typed into goes away by itself, whatever was typed on console 12 before it",
        ended.refused() && came.is_some(),
        &format!("back: {came:?}\n{}", ended.told()),
    );
    rested(m)
}

/// Nobody is asked anything: the person can switch, and nothing is left on console 12.
fn free(m: &Machine, report: &mut Report) {
    let switched: Vec<bool> = [2, 1].iter().map(|&n| change(n).is_ok() && m.until(5.0, || front() == format!("tty{n}"))).collect();
    let left = std::path::Path::new("/run/os/priv.vt").exists();
    report.check(
        "after all of it: the person can switch, and console 12 is empty",
        switched == [true, true] && !left && shown(12).is_empty(),
        &format!("switched: {switched:?}, priv.vt: {left}\n{}", shown(12)),
    );
}

/// What the terminal of `a_change_of_console` (test/desktop_installed.py) writes here: each key,
/// and a report when it loses the keyboard and when it has it again.
const KEYS: &str = "/tmp/keys";
const LOST: &[u8] = b"\x1b[O";
const HERE: &[u8] = b"\x1b[I";

/// With the window of that terminal in front, which has the keyboard.
pub fn with_a_window(m: &mut Machine, report: &mut Report) -> Result<(), String> {
    let written = || std::fs::read(KEYS).map_err(|e| format!("{KEYS}: {e}"));
    let before = written()?.len();
    let asker = ask(m, "id")?;
    asked(m, report, "a question, with a window in front", "id");
    yes(m)?;
    m.types("half")?;
    Way::Asker.happens()?;
    let over = m.screen(12, OVER, 30.0);
    m.types("more\n\x1b")?;
    let ended = m.end(asker, 60.0)?;
    let here = m.until(40.0, || written().is_ok_and(|k| k.ends_with(HERE)));
    m.types("x")?;
    m.until(20.0, || written().is_ok_and(|k| k.ends_with(b"x")));
    let came = written()?.split_off(before);
    report.check(
        "the asker is killed in the middle of the password: the window gets nothing of the rest, and the keys again after Escape",
        over.came && here && ended.refused() && came == [LOST, HERE, b"x"].concat(),
        &format!("the window got {:?}\n{}", String::from_utf8_lossy(&came), over.told()),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_of_a_question_stands_before_the_first_ask() {
        let policy = "# ask nothing\nallow open *\nask exec *\nask *\n";
        assert_eq!(limited(policy, 15), "# ask nothing\nallow open *\ntimeout 15\nask exec *\nask *\n");
        assert_eq!(limited("allow *\n", 15), "allow *\n", "no question, no time");
    }
}
