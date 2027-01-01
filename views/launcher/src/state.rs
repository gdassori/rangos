//! The box (D08.10, "Keys inside the launcher"): the typed line, the rows shown for it,
//! the selection, and what each key does. It draws nothing and runs nothing: `draw` shows
//! a `State`, and a key gives back a `Step` for whoever owns the terminal to take. A
//! function of its inputs, so it is tested without a terminal.
use crate::ao::Answer;
use crate::cli::{self, Loaded};
use crate::index::{Kind, Row, Target};
use crate::keys::KEYS;
use crate::query::{self, Query};
use crate::rank::Hit;
use crate::resolve::{self, Action};
use view_core::{runtime, sanitize};

/// The typed line is never longer than this many characters.
const MAX_TEXT: usize = 1024;

/// A character that can be in the line: it is on the screen what it is.
fn typable(c: char) -> bool {
    sanitize::line(&c.to_string()) == c.to_string()
}

/// A key, as the box understands it. The text skin maps the terminal's keys to these.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    Char(char),
    Backspace,
    Enter,
    /// `Alt+Enter`: the row in a terminal; in an empty box, a shell.
    AltEnter,
    /// `Alt+1`..`9`: the row at this place, counted from 0.
    Pick(usize),
    Tab,
    Up,
    Down,
    /// `Ctrl-u`: clear the box.
    Clear,
    /// `Ctrl-w`: delete a word.
    Word,
    /// `Esc` and `Ctrl-c`.
    Esc,
    /// `F1`.
    Help,
    /// `Ctrl-k`: end the suspended program.
    EndJob,
}

/// What is to be run: an argv, and how the launch is written to the history.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub argv: Vec<String>,
    pub kind: &'static str,
    pub key: String,
    /// The line as typed. Empty: the launch is not recorded.
    pub line: String,
    /// What is run after it, when it ends with status 0: the command an install was for.
    pub then: Option<Then>,
}

impl Request {
    /// The login shell by itself: `Alt+Enter` in an empty box, or the row `shell`.
    pub fn is_shell(&self) -> bool {
        self.kind == Kind::System.as_str() && self.key == "shell"
    }
}

/// A command that is not installed, as it was typed.
#[derive(Debug, Clone, PartialEq)]
pub struct Then {
    /// Its name and its arguments.
    pub words: Vec<String>,
    /// The line, for the history (empty: not recorded).
    pub line: String,
}

impl Then {
    /// The launch of the command, once `argv` says where its program is.
    pub fn request(&self, argv: Vec<String>) -> Request {
        Request { argv, kind: Kind::Program.as_str(), key: self.words[0].clone(), line: self.line.clone(), then: None }
    }

    /// The same, for a program found at `path`.
    pub fn request_at(&self, path: String) -> Request {
        self.request(std::iter::once(path).chain(self.words[1..].iter().cloned()).collect())
    }
}

/// A question in the footer: the next key answers it.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// `[a] install  [t] try  Esc`: the argv of `ao` for the two, each followed by the
    /// command that was typed.
    Install { install: Request, try_it: Option<Request> },
    /// `y/N` before a power action.
    Confirm(Request),
}

impl Choice {
    pub fn install(install: Vec<String>, try_it: Option<Vec<String>>, then: &Then) -> Choice {
        // `ao` itself is not a launch of the history: what it was run for is.
        let ao = |argv| Request { argv, kind: Kind::Install.as_str(), key: then.words[0].clone(), line: String::new(), then: Some(then.clone()) };
        Choice::Install { install: ao(install), try_it: try_it.map(ao) }
    }

    /// The question, as the footer says it.
    pub fn text(&self) -> String {
        match self {
            Choice::Install { try_it: Some(_), .. } => "[a] install  [t] try  Esc".to_string(),
            Choice::Install { try_it: None, .. } => "[a] install  Esc".to_string(),
            Choice::Confirm(r) => format!("run {}? [y/N]", sanitize::line(&runtime::display(&r.argv))),
        }
    }

    /// What a typed character chooses, if anything.
    pub fn takes(&self, c: char) -> Option<&Request> {
        match (self, c.to_ascii_lowercase()) {
            (Choice::Install { install, .. }, 'a') => Some(install),
            (Choice::Install { try_it, .. }, 't') => try_it.as_ref(),
            (Choice::Confirm(r), 'y') => Some(r),
            _ => None,
        }
    }
}

/// What a key asks of whoever owns the terminal.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Stay,
    /// A text program, in a terminal.
    Run(Request),
    /// A graphical program, which has its own window: started, and not waited for.
    Open(Request),
    /// Ask `ao` how this command gets here, and hand the answer to `State::answered`.
    Ask(Then),
    /// Bring the suspended program back to the foreground.
    Resume,
    /// End the suspended program.
    EndJob,
    Quit,
}

/// What Enter on a row comes to in this version.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Run(Vec<String>),
    /// Run this graphical program.
    Open(Vec<String>),
    /// Run this, once the answer to `y/N` is yes.
    Confirm(Vec<String>),
    /// The command (its name and its arguments) is not installed: ask `ao` for the choice.
    Ask(Vec<String>),
    /// The line becomes this (the real name of an alias, a directory to look into).
    Rewrite(String),
    /// Nothing runs: a sentence that says why, or the text of a note.
    No(String),
}

/// A word as the line's lexer reads it back whole: bare when it is plain, else in quotes.
/// `None` for a word that cannot be typed (a control character, a bidi override).
pub fn requote(word: &str) -> Option<String> {
    if word.chars().any(|c| sanitize::line(&c.to_string()) != c.to_string()) {
        return None;
    }
    let plain = |c: char| c.is_alphanumeric() || "_@%+=:,./-".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        Some(word.to_string())
    } else if !word.contains('\'') {
        Some(format!("'{word}'"))
    } else {
        Some(format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\"")))
    }
}

/// The marks at the start of a typed line (a blank: private; `?`: for the agent), kept
/// when the line is rewritten, and the line with its first word replaced by `word`.
fn replace_first(typed: &str, word: &str, takes_arguments: bool) -> String {
    let body = typed.trim_start();
    let (marks, body) = match body.strip_prefix('?') {
        Some(rest) => (format!("{}?", &typed[..typed.len() - body.len()]), rest.trim_start()),
        None => (typed[..typed.len() - body.len()].to_string(), body),
    };
    if !takes_arguments {
        return format!("{marks}{word}");
    }
    let rest = query::after_first_word(body);
    if rest.is_empty() {
        format!("{marks}{word} ")
    } else {
        format!("{marks}{word} {rest}")
    }
}

pub fn verdict(row: &Row, action: &Result<Action, String>, typed: &str) -> Verdict {
    match action {
        Ok(Action::Run { argv, confirm: true, .. }) => Verdict::Confirm(argv.clone()),
        Ok(Action::Run { argv, terminal: false, .. }) => Verdict::Open(argv.clone()),
        Ok(Action::Run { argv, .. }) => Verdict::Run(argv.clone()),
        Ok(not_built @ Action::NotBuilt { .. }) => Verdict::No(sanitize::line(&not_built.why_not().unwrap_or_default())),
        Ok(Action::Offer { then, .. }) => Verdict::Ask(then.clone()),
        Ok(Action::Alias { command }) => match requote(command) {
            Some(word) => Verdict::Rewrite(replace_first(typed, &word, true)),
            None => Verdict::No(format!("the same as {}", sanitize::line(command))),
        },
        Ok(Action::Note { text }) => Verdict::No(sanitize::line(text)),
        Err(_) if row.kind == Kind::Directory => match requote(&row.name) {
            Some(word) => Verdict::Rewrite(replace_first(typed, &word, false)),
            None => Verdict::No("a directory whose name cannot be typed".to_string()),
        },
        Err(why) => Verdict::No(sanitize::line(why)),
    }
}

/// Enter on this row leaves the launcher: `log out`, in the launcher a login started.
pub fn leaves(row: &Row, home: bool) -> bool {
    home && row.target == Target::LogOut
}

/// What Enter would do on a row, for the footer: the argv, quoted for display, or why
/// nothing runs. It is said before the key is pressed.
pub fn will(row: &Row, action: &Result<Action, String>) -> String {
    match action {
        Ok(Action::Alias { command }) => format!("use its real name, {}", sanitize::line(command)),
        Err(_) if row.kind == Kind::Directory => "look into this directory".to_string(),
        _ => cli::footer(action),
    }
}

/// The kind of a row as the list shows it: a word, never a colour or an icon.
pub fn kind_text(row: &Row) -> String {
    let kind = match &row.target {
        Target::Install(t @ (view_core::commands::Target::Alias { .. } | view_core::commands::Target::Note { .. })) => t.route().to_string(),
        Target::Install(t) => format!("install \u{b7} {}", t.route()),
        _ => row.kind.as_str().to_string(),
    };
    // What any process of the user could have put there is tagged (D08.10, "Security").
    if row.user && row.kind != Kind::Directory {
        format!("{kind} \u{b7} user")
    } else {
        kind
    }
}

/// What any other key that runs a row says on that of the agent.
pub const ENTER_ONLY: &str = "only Enter runs the row of the agent";

/// The keys, for `F1`. `esc`: what `Esc` does here in an empty box; `None` nothing, where the
/// launcher is the first screen.
pub fn help(esc: Option<&str>) -> Vec<(&'static str, String)> {
    let of = |key: &str, what: &str| match esc {
        _ if !key.starts_with("Esc") => what.to_string(),
        Some(does) => format!("clear the box; in an empty box: {does}"),
        None => "clear the box".to_string(),
    };
    KEYS.iter().map(|(key, what)| (*key, of(key, what))).collect()
}

#[derive(Debug, Clone, Default)]
pub struct State {
    /// The typed line.
    pub text: String,
    /// While `Tab` goes through the rows: the line the rows are shown for.
    shown_for: Option<String>,
    pub rows: Vec<(Hit, Result<Action, String>)>,
    pub selected: usize,
    /// One sentence in the footer, until the next key: why nothing ran.
    pub note: Option<String>,
    /// A question in the footer, until it is answered.
    pub choice: Option<Choice>,
    pub help: bool,
    /// The suspended program, as an argv quoted for display: a row of its own, first.
    pub job: Option<String>,
    /// The suspended program is the selected row.
    pub on_job: bool,
    /// While `Up` goes through earlier lines: which one.
    recall: Option<usize>,
    /// The launcher is the first screen: `Esc` in an empty box leaves nothing.
    pub home: bool,
    /// Say what would run; run nothing.
    pub dry_run: bool,
    /// What the system has to say to whoever logs in, shown above the box, a line each.
    pub notices: Vec<String>,
}

impl State {
    pub fn new(home: bool, dry_run: bool) -> State {
        State { home, dry_run, ..State::default() }
    }

    /// The line the rows are shown for.
    fn shown(&self) -> &str {
        self.shown_for.as_deref().unwrap_or(&self.text)
    }

    /// The typed line of the rows, as the core reads it.
    pub fn query(&self) -> Query {
        query::parse(self.shown())
    }

    /// The rows of the line, again: after an edit, when the index arrives, after a launch.
    /// They can be other rows than before: the selection stays on the agent's row when it was
    /// there, and never comes to it by itself while there is another one.
    pub fn refresh(&mut self, loaded: Option<&Loaded>) {
        let chosen = self.selected > 0 && self.on_agent();
        self.rows = loaded.map(|l| cli::answer(&l.index, self.shown())).unwrap_or_default();
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        if chosen || self.on_agent() {
            let place = self.rows.iter().position(|(h, _)| h.row.kind == Kind::Agent);
            self.selected = place.filter(|_| chosen).unwrap_or(0);
        }
        if self.job.is_none() {
            self.on_job = false;
        }
    }

    /// The box after a program came back, or was suspended: empty, on its first row.
    pub fn reset(&mut self, loaded: Option<&Loaded>) {
        self.choice = None;
        self.text.clear();
        self.edited(loaded);
        self.on_job = self.job.is_some();
    }

    /// The agent's row is the selected one.
    fn on_agent(&self) -> bool {
        self.rows.get(self.selected).is_some_and(|(h, _)| h.row.kind == Kind::Agent)
    }

    /// The selection goes to this row. The agent gets the line as it was typed: that is what
    /// the box shows then, not what `Tab` made of it.
    fn select(&mut self, i: usize) {
        self.selected = i;
        self.on_job = false;
        if let (true, Some(typed)) = (self.on_agent(), &self.shown_for) {
            self.text = typed.clone();
        }
    }

    fn edited(&mut self, loaded: Option<&Loaded>) {
        self.rows.clear();
        self.shown_for = None;
        self.recall = None;
        self.selected = 0;
        self.on_job = false;
        self.refresh(loaded);
    }

    /// The row Enter acts on.
    pub fn current(&self) -> Option<&(Hit, Result<Action, String>)> {
        if self.on_job {
            None
        } else {
            self.rows.get(self.selected)
        }
    }

    /// The rest of the selected row's name, when the typed word starts it: shown dimmed
    /// after the cursor.
    pub fn ghost(&self) -> String {
        let Some((hit, _)) = self.current() else { return String::new() };
        let typed = &self.text;
        if typed.is_empty() || self.on_agent() || self.shown_for.is_some() || typed.contains(|c: char| c.is_whitespace() || "'\"?#".contains(c)) {
            return String::new();
        }
        let name = &hit.row.name;
        let n = typed.chars().count();
        let starts = name.chars().count() > n && name.chars().zip(typed.chars()).all(|(a, b)| a.to_lowercase().eq(b.to_lowercase()));
        // Only a rest that could be typed as it stands.
        let rest: String = name.chars().skip(n).collect();
        if starts && requote(&rest).is_some() && !(hit.row.kind.takes_arguments() && rest.contains(' ')) {
            rest
        } else {
            String::new()
        }
    }

    /// What the footer says: the note, or what Enter will do.
    pub fn footer(&self) -> String {
        if let Some(choice) = &self.choice {
            return choice.text();
        }
        if let Some(note) = &self.note {
            return note.clone();
        }
        if self.help {
            return "the keys of the launcher; any key goes back".to_string();
        }
        if self.on_job {
            return format!("Enter  resume {}", self.job.as_deref().unwrap_or(""));
        }
        match self.current() {
            Some((hit, _)) if leaves(&hit.row, self.home) => "Enter  end this session: the login screen comes back".to_string(),
            Some((hit, action)) => format!("Enter  {}", will(&hit.row, action)),
            None if self.text.trim().is_empty() => String::new(),
            None => "Enter  nothing: no row matches".to_string(),
        }
    }

    /// The line, as a launch of now writes it to the history: empty when it does not.
    fn recorded(&self, loaded: Option<&Loaded>) -> String {
        let q = query::parse(&self.text);
        if loaded.is_some_and(|l| l.record) && !q.private && !q.is_empty() {
            q.line
        } else {
            String::new()
        }
    }

    fn start(&mut self, request: Request) -> Step {
        if self.dry_run {
            self.note = Some(format!("would run {}", sanitize::line(&runtime::display(&request.argv))));
            return Step::Stay;
        }
        Step::Run(request)
    }

    /// What `ao` answered to a `Step::Ask`: the choice is offered; or the command is there
    /// after all, and runs; or the footer says why it cannot be installed.
    pub fn answered(&mut self, then: Then, answer: Answer) -> Step {
        match answer {
            Answer::Install { install, try_it } => {
                self.choice = Some(Choice::install(install, try_it, &then));
                Step::Stay
            }
            Answer::There(path) => self.start(then.request_at(path)),
            Answer::No(why) => {
                self.note = Some(sanitize::line(&why));
                Step::Stay
            }
        }
    }

    /// A key while a question is in the footer. The choice of an install takes its letters
    /// and `Esc`, and waits through any other key; a power action runs on `y` alone, and
    /// any other key is the `N`.
    fn choose(&mut self, choice: Choice, key: Key) -> Step {
        if let Key::Char(c) = key {
            if let Some(request) = choice.takes(c) {
                return self.start(request.clone());
            }
        }
        if key != Key::Esc && matches!(choice, Choice::Install { .. }) {
            self.choice = Some(choice);
        }
        Step::Stay
    }

    /// Enter on the selected row; with `in_terminal` (`Alt+Enter`) a graphical program too
    /// runs in a terminal, where what it says is seen.
    fn enter(&mut self, loaded: Option<&Loaded>, in_terminal: bool) -> Step {
        if self.on_job {
            return Step::Resume;
        }
        let Some((hit, action)) = self.current().cloned() else { return Step::Stay };
        if leaves(&hit.row, self.home) {
            return Step::Quit;
        }
        let verdict = verdict(&hit.row, &action, &self.text);
        let open = matches!(verdict, Verdict::Open(_)) && !in_terminal;
        match verdict {
            Verdict::Run(_) | Verdict::Open(_) | Verdict::Confirm(_) | Verdict::Ask(_) if self.job.is_some() && !open => {
                self.note = Some("one program at a time: resume the suspended one, or end it with Ctrl-k".to_string());
                Step::Stay
            }
            Verdict::Run(argv) | Verdict::Open(argv) => {
                let line = self.recorded(loaded);
                match self.start(Request { argv, kind: hit.row.kind.as_str(), key: hit.row.key().to_string(), line, then: None }) {
                    Step::Run(request) if open => Step::Open(request),
                    step => step,
                }
            }
            Verdict::Confirm(argv) => {
                let line = self.recorded(loaded);
                self.choice = Some(Choice::Confirm(Request { argv, kind: hit.row.kind.as_str(), key: hit.row.key().to_string(), line, then: None }));
                Step::Stay
            }
            Verdict::Ask(words) => Step::Ask(Then { words, line: self.recorded(loaded) }),
            Verdict::Rewrite(line) => {
                self.text = line;
                self.edited(loaded);
                Step::Stay
            }
            Verdict::No(why) => {
                self.note = Some(why);
                Step::Stay
            }
        }
    }

    /// A shell by itself: `Alt+Enter` in an empty box.
    fn shell(&mut self, loaded: Option<&Loaded>) -> Step {
        let Some(loaded) = loaded else { return Step::Stay };
        match resolve::shell(&loaded.index) {
            Ok(Action::Run { .. }) if self.job.is_some() => {
                self.note = Some("one program at a time: resume the suspended one, or end it with Ctrl-k".to_string());
                Step::Stay
            }
            Ok(Action::Run { argv, .. }) if self.dry_run => {
                self.note = Some(format!("would run {}", sanitize::line(&runtime::display(&argv))));
                Step::Stay
            }
            Ok(Action::Run { argv, .. }) => Step::Run(Request { argv, kind: Kind::System.as_str(), key: "shell".to_string(), line: String::new(), then: None }),
            Ok(_) => Step::Stay,
            Err(why) => {
                self.note = Some(format!("no shell: {}", sanitize::line(&why)));
                Step::Stay
            }
        }
    }

    /// `Tab`: the first word becomes the selected row's name; again: the next row, the
    /// rows staying those of the line as it was typed.
    fn complete(&mut self, loaded: Option<&Loaded>) {
        if self.rows.is_empty() {
            return;
        }
        self.on_job = false;
        let line_of = |st: &State, i: usize| {
            let row = &st.rows[i].0.row;
            match row.kind {
                Kind::Shell | Kind::Agent => None,
                // A directory is a word of the line, and nothing follows it yet.
                Kind::Directory => requote(&row.name).map(|w| replace_first(st.shown(), &w, false)),
                _ => requote(&row.name).map(|w| replace_first(st.shown(), if row.kind.takes_arguments() { &w } else { &row.name }, row.kind.takes_arguments())),
            }
        };
        if self.rows[self.selected].0.row.kind == Kind::Directory {
            // A directory is looked into at once: its own entries are the next rows.
            if let Some(line) = line_of(self, self.selected) {
                self.text = line;
                self.edited(loaded);
            }
            return;
        }
        let here = line_of(self, self.selected);
        let cycling = self.shown_for.is_some();
        // A name that cannot be typed (and the shell's row and the agent's, which have none):
        // Enter runs the row, Tab has nothing to write.
        let Some(here) = here.or(cycling.then(String::new)) else { return };
        if cycling || here.trim_end() == self.text.trim_end() {
            self.selected = (self.selected + 1) % self.rows.len();
            // The agent's row has no name to complete: Tab passes over it.
            if self.on_agent() {
                self.selected = (self.selected + 1) % self.rows.len();
            }
        }
        let typed = self.shown().to_string();
        // On a row whose name cannot be typed the line is what was typed.
        self.text = line_of(self, self.selected).unwrap_or_else(|| typed.clone());
        self.shown_for = Some(typed);
    }

    /// A pasted text goes into the line as text and runs nothing: a line end or a tab is a
    /// blank, the line ends after the last word and what cannot be typed are left out. Only
    /// a key answers a question.
    pub fn paste(&mut self, pasted: &str, loaded: Option<&Loaded>) {
        if self.choice.is_some() {
            return;
        }
        (self.help, self.note) = (false, None);
        let line = pasted.trim_end_matches(['\r', '\n']).replace("\r\n", " ");
        let mut chars = line.chars().map(|c| if matches!(c, '\r' | '\n' | '\t') { ' ' } else { c }).filter(|c| typable(*c));
        let before = self.text.len();
        let room = MAX_TEXT.saturating_sub(self.text.chars().count());
        self.text.extend(chars.by_ref().take(room));
        if self.text.len() > before {
            self.edited(loaded);
        }
        if chars.next().is_some() {
            self.note = Some(format!("the pasted text was cut: a line has {MAX_TEXT} characters at most"));
        }
    }

    /// One key. `loaded` is `None` until the index has been read: typing is taken from
    /// the first frame on, the rows come when it has.
    pub fn key(&mut self, key: Key, loaded: Option<&Loaded>) -> Step {
        self.note = None;
        if let Some(choice) = self.choice.take() {
            return self.choose(choice, key);
        }
        if self.help {
            self.help = false;
            if matches!(key, Key::Help | Key::Esc | Key::Enter) {
                return Step::Stay;
            }
        }
        match key {
            Key::Char(c) => {
                if typable(c) && self.text.chars().count() < MAX_TEXT {
                    self.text.push(c);
                    self.edited(loaded);
                }
            }
            Key::Backspace => {
                if self.text.pop().is_some() {
                    self.edited(loaded);
                }
            }
            Key::Clear => {
                self.text.clear();
                self.edited(loaded);
            }
            Key::Word => {
                let kept = self.text.trim_end();
                let cut = kept.rfind(char::is_whitespace).map_or(0, |i| i + 1);
                self.text.truncate(cut);
                self.edited(loaded);
            }
            Key::Esc => {
                if !self.text.is_empty() {
                    self.text.clear();
                    self.edited(loaded);
                } else if !self.home {
                    return Step::Quit;
                }
            }
            Key::Help => self.help = true,
            Key::Tab => self.complete(loaded),
            Key::Up => {
                let lines = loaded.map_or(&[][..], |l| &l.lines[..]);
                if self.text.is_empty() || self.recall.is_some() {
                    // Earlier lines, the latest first.
                    let next = self.recall.map_or(0, |i| i + 1);
                    if let Some(line) = lines.get(next) {
                        self.text = line.clone();
                        self.edited(loaded);
                        self.recall = Some(next);
                    }
                } else if self.selected > 0 && !self.on_job {
                    self.select(self.selected - 1);
                } else if self.job.is_some() {
                    self.on_job = true;
                }
            }
            Key::Down => {
                let lines = loaded.map_or(&[][..], |l| &l.lines[..]);
                if let Some(i) = self.recall {
                    let back = i.checked_sub(1);
                    self.text = back.and_then(|i| lines.get(i)).cloned().unwrap_or_default();
                    self.edited(loaded);
                    self.recall = back;
                } else if self.on_job {
                    self.on_job = self.rows.is_empty();
                } else if self.selected + 1 < self.rows.len() {
                    self.select(self.selected + 1);
                }
            }
            Key::Pick(i) => {
                if i < self.rows.len() {
                    self.select(i);
                    // What is typed goes to the agent on Enter alone.
                    if !self.on_agent() {
                        return self.enter(loaded, false);
                    }
                }
            }
            Key::Enter => return self.enter(loaded, false),
            Key::AltEnter if self.on_job => return Step::Resume,
            Key::AltEnter if self.text.trim().is_empty() => return self.shell(loaded),
            Key::AltEnter if self.on_agent() => self.note = Some(ENTER_ONLY.to_string()),
            Key::AltEnter => return self.enter(loaded, true),
            Key::EndJob => {
                if self.job.is_some() {
                    return Step::EndJob;
                }
            }
        }
        Step::Stay
    }
}
