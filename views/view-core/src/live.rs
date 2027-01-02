// SPDX-License-Identifier: Apache-2.0
//! The file of a view that is open (D07.12): when it changes, the view on the screen changes with
//! it. Opening a view is the consent to the commands its file has at that moment. A program that may
//! write the file, but may not run commands, must not get them run through the open view: new ones
//! wait for a yes.
use crate::model::{Modal, Model};
use crate::{open, runtime, Command, Part, View};
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often the file is looked at.
const LOOK: Duration = Duration::from_millis(250);
/// The person has done nothing for that long before the view changes or asks by itself: nothing
/// moves from under a key or a click.
const CALM: Duration = Duration::from_secs(1);
/// A view is a page of text.
const MOST: u64 = 256 << 10;
/// So many looks without the file, and the person is told: a second.
const GONE: u32 = 4;
/// `open` does not wait for the other end of a pipe (Linux, both architectures of the product).
const O_NONBLOCK: i32 = 0o4000;
/// What the line of results calls it.
const LABEL: &str = "view file";

/// A file as it is without reading it.
type Stamp = (u64, u64, i64, i64);

pub struct Live {
    path: PathBuf,
    /// The text that was decided on last: shown, refused or found wrong.
    text: String,
    stamp: Option<Stamp>,
    next: Option<Instant>,
    /// The file is not as it was at the last look: it is read when it has stayed so for one more,
    /// so that half a file is never taken.
    changing: Option<Stamp>,
    /// Looks in a row that did not find it.
    missing: u32,
    /// The commands the person has accepted, by opening the view or with a yes.
    accepted: BTreeMap<String, String>,
    /// Those they have said no to: not asked about again while the view is open.
    refused: BTreeMap<String, String>,
    /// What the question on the screen is about.
    asked: Option<(String, View)>,
}

/// Every command of a view with all that decides what it does and when: for a source its widget and
/// its stages, for an action also the words a person presses, and whether it asks or is done as root;
/// for both the names of the fields of a form whose values they get. With each, how the file says it.
fn commands(view: &View) -> BTreeMap<String, String> {
    let key = |c: &Command| format!("{:?}", c.argv.iter().map(|w| &w.parts).collect::<Vec<_>>());
    // The names of the fields whose values it gets: what a person believes they type.
    let fields = |c: &Command| {
        let named = |w: &&crate::Widget| {
            let is = |p: &Part| matches!(p, Part::Ph(h) if w.id.as_ref() == Some(&h.id));
            w.form.is_some() && c.argv.iter().flat_map(|a| &a.parts).any(is)
        };
        view.widgets.iter().filter(named).map(|w| (&w.id, &w.label)).collect::<Vec<_>>()
    };
    let words = |c: &Command| c.argv.iter().map(|w| runtime::quote(&w.text)).collect::<Vec<_>>().join(" ");
    let mut all = BTreeMap::new();
    for w in &view.widgets {
        let (kind, id) = (w.kind.kw(), w.id.as_deref().unwrap_or(""));
        let label = w.label.as_ref().map(|l| format!(" \"{l}\"")).unwrap_or_default();
        let name = if id.is_empty() { format!("{kind}{label}") } else { format!("{kind} {id}{label}") };
        if let Some(s) = &w.source {
            all.insert(format!("{:?}", (kind, id, key(&s.cmd), &s.stages, fields(&s.cmd))), format!("{name} <- {}", words(&s.cmd)));
        }
        if let Some(a) = &w.action {
            let how = if a.root { "  (as root)" } else if a.confirm { "  (asks)" } else { "" };
            all.insert(
                format!("{:?}", (kind, id, &w.label, w.range, key(&a.cmd), a.root, a.confirm, fields(&a.cmd))),
                format!("{name} -> {}{how}", words(&a.cmd)),
            );
        }
    }
    all
}

fn stamp_of(m: &std::fs::Metadata) -> Stamp {
    (m.ino(), m.len(), m.mtime(), m.mtime_nsec())
}

fn stamp(path: &Path) -> std::io::Result<Stamp> {
    std::fs::metadata(path).map(|m| stamp_of(&m))
}

/// The text of a view, never more than `MOST` of it in memory, and what the file was that it came
/// from. What is opened is looked at, not what had the name a moment ago; a pipe with that name does
/// not hold the view.
fn read(path: &Path) -> Result<(Stamp, String), String> {
    let say = |e: std::io::Error| e.to_string();
    let file = std::fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(path).map_err(say)?;
    let meta = file.metadata().map_err(say)?;
    if !meta.is_file() {
        return Err("it is not a file any more".into());
    }
    let mut text = vec![];
    file.take(MOST + 1).read_to_end(&mut text).map_err(say)?;
    if text.len() as u64 > MOST {
        return Err("it is too long for a view".into());
    }
    let text = String::from_utf8(text).map_err(|_| "it is not text".to_string())?;
    Ok((stamp_of(&meta), text))
}

impl Live {
    pub(crate) fn new(path: &Path, text: String, view: &View) -> Live {
        // By its name in the directory, not by what a link leads to: a new link is a new file.
        Live {
            path: path.to_path_buf(),
            text,
            stamp: stamp(path).ok(),
            next: None,
            changing: None,
            missing: 0,
            accepted: commands(view),
            refused: BTreeMap::new(),
            asked: None,
        }
    }

    /// The model of `view`, which is what `self.text` says.
    pub(crate) fn model(&self, view: View) -> Model {
        let mut model = Model::new(view);
        model.confirm_all = crate::imported(&self.text);
        let file = std::fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        model.origin = open::origin(&self.text, &file);
        model
    }

    /// Call it with every turn of the loop, after `Model::tick`. Whether the view is another one now.
    pub fn look(&mut self, model: &mut Model, now: Instant) -> bool {
        if let Some(yes) = model.answer.take() {
            let Some((text, view)) = self.asked.take() else { return false };
            if yes {
                return self.take(model, text, view, now);
            }
            let new = commands(&view).into_iter().filter(|(k, _)| !self.accepted.contains_key(k));
            self.refused.extend(new);
            self.text = text;
            model.say(LABEL, "not taken: the view stays as it was".into(), now);
            return false;
        }
        // While something is asked, read, typed, pressed or done the view is what it is.
        let waits = model.modal != Modal::None || model.busy() || model.typing() || !model.untouched(now, CALM);
        if waits || self.next.is_some_and(|t| now < t) {
            return false;
        }
        self.next = Some(now + LOOK);
        let is = match stamp(&self.path) {
            Ok(is) => is,
            // Between two names of an editor it is gone for a moment. Said once, when it stays so.
            Err(e) => {
                self.missing = self.missing.saturating_add(1);
                if self.missing == GONE {
                    model.say(LABEL, format!("the view stays as it was: {e}"), now);
                }
                return false;
            }
        };
        self.missing = 0;
        if self.stamp == Some(is) {
            self.changing = None;
            return false;
        }
        if self.changing.replace(is) != Some(is) {
            return false;
        }
        let text = match read(&self.path) {
            // Changed once more since the look: then the next one decides.
            Ok((was, _)) if was != is => return false,
            Ok((_, t)) if t == self.text => {
                self.stamp = Some(is);
                return false;
            }
            Ok((_, t)) => t,
            Err(why) => {
                self.stamp = Some(is);
                model.say(LABEL, format!("not taken: {why}"), now);
                return false;
            }
        };
        let (view, diags) = crate::load(&text);
        if let Some(d) = diags.iter().find(|d| !d.warn) {
            (self.stamp, self.text) = (Some(is), text);
            model.say(LABEL, format!("not taken: line {}: {}", d.line, d.msg), now);
            return false;
        }
        let new: Vec<(String, String)> = commands(&view).into_iter().filter(|(k, _)| !self.accepted.contains_key(k)).collect();
        if new.is_empty() {
            self.stamp = Some(is);
            return self.take(model, text, view, now);
        }
        if new.iter().all(|(k, _)| self.refused.contains_key(k)) {
            (self.stamp, self.text) = (Some(is), text);
            model.say(LABEL, "not taken: it has the commands you said no to; open the view again to take them".into(), now);
            return false;
        }
        // It is asked at a later look, when somebody can see it.
        if model.obscured {
            return false;
        }
        self.stamp = Some(is);
        self.asked = Some((text, view));
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        model.ask_file(new.into_iter().map(|(_, shown)| shown).collect(), crate::sanitize::line(&name), now);
        false
    }

    fn take(&mut self, model: &mut Model, text: String, view: View, now: Instant) -> bool {
        self.accepted.extend(commands(&view));
        self.text = text;
        model.replace(self.model(view), now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Ask, Event, Key, State, SETTLE};

    /// An open view, its file, and a clock that only goes when it is told to.
    struct T {
        dir: PathBuf,
        file: PathBuf,
        m: Model,
        live: Live,
        now: Instant,
    }

    const A: &str = "view \"V\"\ntable t \"Rows\" <- cat @D/rows | cols n\ntext x \"X\" <- cat @D/x\nbutton \"Mark\" -> touch @D/marked\n";

    impl T {
        fn new(name: &str, src: &str) -> T {
            let dir = std::env::temp_dir().join(format!("vw-live-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("rows"), "a\nb\nc\n").unwrap();
            std::fs::write(dir.join("x"), "1\n").unwrap();
            let file = dir.join("v.view");
            std::fs::write(&file, src.replace("@D", &dir.display().to_string())).unwrap();
            let (m, live) = open::open_live("test", file.to_str().unwrap()).unwrap();
            let mut t = T { dir, file, m, live, now: Instant::now() };
            t.m.obscured = false;
            t.m.start(t.now);
            t.settle();
            t
        }
        fn settle(&mut self) {
            for _ in 0..2000 {
                self.m.tick(self.now);
                if self.m.settled() && !self.m.busy() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            panic!("a source did not end");
        }
        /// Another text, as an editor writes it: a new file with the old name.
        fn write(&mut self, src: &str) {
            let new = self.dir.join("new");
            std::fs::write(&new, src.replace("@D", &self.dir.display().to_string())).unwrap();
            std::fs::rename(&new, &self.file).unwrap();
        }
        /// Two seconds go by. Whether the view was exchanged.
        fn wait(&mut self) -> bool {
            let mut did = false;
            for _ in 0..8 {
                self.now += LOOK;
                did |= self.live.look(&mut self.m, self.now);
                self.settle();
            }
            did
        }
        fn key(&mut self, k: Key) {
            self.m.handle(Event::key(k), self.now);
            self.settle();
        }
        fn asks(&self) -> Option<Vec<String>> {
            match &self.m.modal {
                Modal::Confirm { ask: Ask::File(new), .. } => Some(new.clone()),
                _ => None,
            }
        }
        /// The renderer has shown all of the question.
        fn read(&mut self) {
            if let Modal::Confirm { read, .. } = &mut self.m.modal {
                read.complete = true;
            }
        }
        fn said(&self) -> String {
            self.m.status_text(self.now).unwrap_or_default()
        }
        fn sel(&self) -> Option<String> {
            self.m.value("t", None)
        }
    }

    impl Drop for T {
        fn drop(&mut self) {
            self.m.stop();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_new_order_comes_at_once_and_the_person_stays_where_they_were() {
        let mut t = T::new("order", A);
        assert!(!t.wait(), "a file that stays as it is changes nothing");
        t.key(Key::Down);
        assert_eq!(t.sel().as_deref(), Some("b"));
        t.now += CALM;
        // Another order, title and label; one widget is gone, one that runs nothing is new.
        t.write("view \"W\"\ntext \"Hello\"\nbutton \"Mark\" -> touch @D/marked\ntable t \"All rows\" <- cat @D/rows | cols n\n");
        // With its rows from the first moment, before any source has run again.
        t.now += LOOK;
        assert!(!t.live.look(&mut t.m, t.now), "not before it has stayed so for a second look");
        t.now += LOOK;
        assert!(t.live.look(&mut t.m, t.now));
        assert!(matches!(&t.m.w[2].state, State::Grid(g) if g.rows.len() == 3));
        assert_eq!((t.m.view.title.as_str(), t.m.focus, t.sel().as_deref()), ("W", Some(2), Some("b")));
        t.settle();
        assert_eq!(t.sel().as_deref(), Some("b"));
        assert!(t.asks().is_none() && !t.wait());
    }

    #[test]
    fn a_new_command_runs_only_after_a_yes() {
        let mut t = T::new("yes", A);
        let b = format!("{A}text n \"New\" <- touch @D/ran\n");
        t.write(&b);
        assert!(!t.wait());
        let asked = t.asks().expect("a question");
        assert_eq!(asked, [format!("text n \"New\" <- touch {}/ran", t.dir.display())]);
        assert!(!t.dir.join("ran").exists() && t.m.view.widgets.len() == 3);
        // Not read to its end: yes is none.
        t.key(Key::Char('y'));
        assert!(t.asks().is_some());
        t.read();
        t.key(Key::Char('y'));
        assert!(t.m.modal == Modal::None && !t.dir.join("ran").exists());
        assert!(t.wait());
        assert!(t.dir.join("ran").exists() && t.m.view.widgets.len() == 4);
        // Back, and there again: both are known.
        t.write(A);
        assert!(t.wait() && t.asks().is_none());
        t.write(&b);
        assert!(t.wait() && t.asks().is_none());
    }

    #[test]
    fn after_a_no_the_view_stays_and_nobody_is_asked_again() {
        let mut t = T::new("no", A);
        t.write(&format!("{A}text n <- touch @D/ran\n"));
        t.wait();
        // What was typed for something else when the question came is no answer, a yes as little as a no.
        let mut early = T::new("early", A);
        early.write(&format!("{A}text n <- touch @D/ran\n"));
        while early.asks().is_none() {
            early.now += LOOK;
            early.live.look(&mut early.m, early.now);
        }
        early.read();
        for k in ['y', 'n'] {
            early.key(Key::Char(k));
        }
        early.key(Key::Esc);
        assert!(early.asks().is_some());
        early.now += SETTLE;
        early.key(Key::Enter);
        assert!(early.m.modal == Modal::None && !early.wait(), "Enter is the No that has the keyboard");

        t.key(Key::Char('n'));
        assert!(!t.wait() && t.said().contains("not taken"), "{}", t.said());
        t.write(&format!("view \"Z\"\n{}text n <- touch @D/ran\n", A.split_once('\n').unwrap().1));
        assert!(!t.wait() && t.asks().is_none() && t.m.view.title == "V");
        assert!(t.said().contains("said no"), "{}", t.said());
        // Without that command it is taken.
        t.write(&A.replace("\"V\"", "\"Z\""));
        assert!(t.wait() && t.m.view.title == "Z" && !t.dir.join("ran").exists());
    }

    #[test]
    fn what_a_button_does_and_what_it_is_called_go_together() {
        let with = |line: &str| A.replace("button \"Mark\" -> touch @D/marked", line);
        for (n, line) in [
            "button \"Look\" -> touch @D/marked",
            "button \"Mark\" -> touch @D/other",
            "button \"Mark\" -> touch {t.n}",
        ]
        .iter()
        .enumerate()
        {
            let mut t = T::new(&format!("button{n}"), A);
            t.write(&with(line));
            assert!(!t.wait() && t.asks().is_some_and(|a| a.len() == 1), "{line}");
        }
        // One that asked and does not any more, and the same as root.
        let asks = with("button \"Mark\" -> touch @D/marked  confirm");
        let mut t = T::new("asks", &asks);
        t.write(A);
        assert!(!t.wait() && t.asks().is_some());
        let mut t = T::new("root", &asks);
        t.write(&with("button \"Mark\" -> touch @D/marked  root"));
        assert!(!t.wait() && t.asks().is_some_and(|a| a[0].ends_with("(as root)")), "{:?}", t.asks());
        // What a person is asked for, and the limits of a value.
        let form = with("form f \"Mark\" -> touch @D/{name}\n  field name \"Name\"");
        let mut t = T::new("field", &form);
        t.write(&form.replace("\"Name\"", "\"Other\""));
        assert!(!t.wait() && t.asks().is_some());
        let slider = with("slider n \"N\" 1 5 -> touch @D/{n}\nbutton \"Mark\" -> touch @D/{n}");
        let mut t = T::new("slider", &slider);
        t.write(&slider.replace("1 5", "3 5"));
        assert!(!t.wait() && t.asks().is_some());
        // The columns of a source decide what `{t.n}` is.
        let mut t = T::new("cols", &A.replace("cols n", "cols n,m"));
        t.write(&A.replace("cols n", "cols m,n"));
        assert!(!t.wait() && t.asks().is_some());
    }

    #[test]
    fn a_file_that_is_wrong_or_gone_leaves_the_view() {
        let mut t = T::new("wrong", A);
        t.write("view \"V\"\ntable t <- cat @D/rows | cols n\nbutton \"B\" -> true {nobody}\n");
        assert!(!t.wait() && t.said().contains("not taken: line 3"), "{}", t.said());
        std::fs::remove_file(&t.file).unwrap();
        t.live.look(&mut t.m, t.now + LOOK);
        assert!(!t.said().contains("stays as it was"), "one look without it is an editor at work");
        assert!(!t.wait() && t.sel().as_deref() == Some("a"));
        assert!(t.said().contains("the view stays as it was: No such file"), "{}", t.said());
        t.write(&A.replace("\"V\"", "\"W\""));
        assert!(t.wait() && t.m.view.title == "W");
        std::fs::write(&t.file, format!("view \"L\"\n{}", "# \n".repeat(100_000))).unwrap();
        assert!(!t.wait() && t.said().contains("too long"), "{}", t.said());
        // A pipe with the name: nobody writes into it, and nobody waits for that.
        std::fs::remove_file(&t.file).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&t.file).status().unwrap().success());
        assert!(!t.wait() && t.said().contains("not a file any more") && t.m.view.title == "W", "{}", t.said());
    }

    #[test]
    fn no_more_is_read_than_a_view_can_be() {
        let dir = std::env::temp_dir().join(format!("vw-live-{}-read", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("v");
        std::fs::write(&f, vec![b'#'; MOST as usize]).unwrap();
        assert_eq!(read(&f).map(|(s, t)| (s.1, t.len() as u64)), Ok((MOST, MOST)));
        // 1 TiB with no block on the disk: reading all of it would end this test.
        std::fs::File::create(&f).unwrap().set_len(1 << 40).unwrap();
        assert_eq!(read(&f), Err("it is too long for a view".into()));
        // A file that says it is empty and is not, as those of the kernel are: the length it has is not asked.
        assert!(read(Path::new("/proc/self/status")).is_ok_and(|(s, t)| s.1 == 0 && !t.is_empty()));
        std::fs::write(&f, [0xff, 0xfe]).unwrap();
        assert_eq!(read(&f), Err("it is not text".into()));
        assert_eq!(read(&dir), Err("it is not a file any more".into()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nobody_is_asked_in_the_middle_of_something() {
        let mut t = T::new("busy", A);
        t.write(&format!("{A}text n <- touch @D/ran\n"));
        for _ in 0..12 {
            t.now += LOOK;
            t.key(Key::Down);
            t.live.look(&mut t.m, t.now);
        }
        assert!(t.asks().is_none(), "the keys have just been used");
        t.key(Key::Char('/'));
        assert!(!t.wait() && t.asks().is_none(), "a filter is being typed");
        t.key(Key::Esc);
        t.key(Key::Char('?'));
        assert!(!t.wait() && t.m.modal == Modal::Help);
        t.key(Key::Esc);
        t.wait();
        assert!(t.asks().is_some());
    }

    #[test]
    fn an_imported_view_stays_one_and_the_broker_gets_the_new_hash() {
        let from = format!("#! from https://example.invalid/v sha256=00\n{A}");
        let mut t = T::new("import", &from);
        let was = t.m.origin.clone();
        assert!(t.m.confirm_all && was.starts_with("view sha256="));
        t.write(A);
        assert!(t.wait() && t.m.confirm_all && t.m.origin != was);
    }

    #[test]
    fn the_commands_of_the_old_view_end() {
        let src = "view \"V\"\nlog l \"L\" <- sh -c 'echo $$ >> @D/pids; echo hi; exec sleep 300'\n";
        let mut t = T::new("end", src);
        let pids = |t: &T| -> Vec<String> { std::fs::read_to_string(t.dir.join("pids")).unwrap_or_default().lines().map(String::from).collect() };
        let until = |t: &mut T, what: &dyn Fn(&T) -> bool| (0..1500).any(|_| { std::thread::sleep(Duration::from_millis(2)); t.m.tick(t.now); what(t) });
        let alive = |p: &str| std::fs::read_to_string(format!("/proc/{p}/stat")).is_ok_and(|s| !s.contains(") Z "));
        assert!(until(&mut t, &|t| pids(t).len() == 1));
        t.write(&src.replace("\"V\"", "\"W\""));
        assert!(t.wait());
        assert!(until(&mut t, &|t| pids(t).len() == 2 && !alive(&pids(t)[0])), "{:?}", pids(&t));
        let last = pids(&t)[1].clone();
        assert!(alive(&last));
        t.m.stop();
        assert!(!alive(&last));
    }
}
