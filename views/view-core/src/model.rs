//! The running view (D07.1, D07.2): the state every renderer draws and the events it
//! sends back. The model owns source scheduling, the worker threads, the confirm policy
//! and the result of actions; a renderer only draws it and translates input.
//! Every command, source or action, is built by `runtime::argv` and run by `exec`.
use crate::ast::*;
use crate::{broker, exec, runtime, sanitize, stages};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

/// Lines a `log` keeps.
pub const LOG_LINES: usize = 2000;
/// Values a `chart` keeps.
pub const CHART_VALUES: usize = 60;
/// How long the result of an action stays in the status bar.
pub const STATUS_TIME: Duration = Duration::from_secs(10);
/// How long a question that came by itself takes no key.
pub const SETTLE: Duration = Duration::from_secs(1);
const ACTION_TIMEOUT: Duration = Duration::from_secs(60);
const ACTION_OUTPUT: usize = 64 << 10;
const SOURCE_STDOUT: usize = 1 << 20;
const SOURCE_STDERR: usize = 4 << 10;
/// Sources of one view running at the same time (D07.9); streams (`log`) are not counted.
const MAX_SOURCES: usize = 8;
/// `--once`: how long a `log` is read before the snapshot is taken.
const ONCE_LOG_TIME: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Tab,
    BackTab,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

/// What a renderer sends: a key, or a pointer action it has already mapped to a widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Key {
        key: Key,
        ctrl: bool,
        shift: bool,
    },
    /// A click on a widget; `row` is the position among the visible rows of a table/list.
    Click {
        widget: usize,
        row: Option<usize>,
    },
    /// The wheel over a widget.
    Wheel {
        widget: usize,
        down: bool,
    },
}

impl Event {
    pub fn key(key: Key) -> Event {
        Event::Key { key, ctrl: false, shift: false }
    }
    pub fn ch(c: char) -> Event {
        Event::key(Key::Char(c))
    }
    pub fn ctrl(c: char) -> Event {
        Event::Key { key: Key::Char(c), ctrl: true, shift: false }
    }
}

/// Rows of a table, list, text or image, with the selection and the filter.
#[derive(Debug, Clone, Default)]
pub struct Grid {
    pub cols: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Selected row (index into `rows`); always one of `vis` or `None`.
    pub sel: Option<usize>,
    pub filter: String,
    /// The filter is being typed (`/`).
    pub filtering: bool,
    /// Indexes of the rows that match the filter, in order.
    pub vis: Vec<usize>,
    /// First visible row drawn and rows per page: kept by the renderer.
    pub top: usize,
    pub page: usize,
}

impl Grid {
    fn refilter(&mut self) {
        let needle = self.filter.to_lowercase();
        self.vis = (0..self.rows.len())
            .filter(|&i| needle.is_empty() || self.rows[i].iter().any(|f| f.to_lowercase().contains(&needle)))
            .collect();
        if !self.sel.is_some_and(|s| self.vis.contains(&s)) {
            self.sel = self.vis.first().copied();
        }
    }

    /// New rows from a refresh: the selection follows its row key (first column). Of several rows
    /// with that key it takes the one that has most in common with the row it was on.
    fn set(&mut self, r: stages::Rows) {
        let old = self.sel;
        let was = old.and_then(|s| self.rows.get(s)).cloned().unwrap_or_default();
        self.cols = r.cols;
        self.rows = r.rows;
        let same = |i: usize| self.rows[i].iter().zip(&was).filter(|(a, b)| a == b).count();
        self.sel = (0..self.rows.len())
            .filter(|&i| !was.is_empty() && self.rows[i].first() == was.first())
            .min_by_key(|&i| (std::cmp::Reverse(same(i)), i.abs_diff(old.unwrap_or(0))))
            .or(old)
            .filter(|_| !self.rows.is_empty())
            .map(|i| i.min(self.rows.len() - 1));
        self.refilter();
    }

    /// Position of the selection among the visible rows.
    pub fn pos(&self) -> Option<usize> {
        self.sel.and_then(|s| self.vis.iter().position(|&v| v == s))
    }

    fn select_pos(&mut self, pos: isize) {
        if self.vis.is_empty() {
            self.sel = None;
        } else {
            self.sel = Some(self.vis[pos.clamp(0, self.vis.len() as isize - 1) as usize]);
        }
    }

    fn step(&mut self, delta: isize) {
        self.select_pos(self.pos().unwrap_or(0) as isize + delta);
    }
}

/// A `log`: the last lines of a stream. It follows the tail until the user scrolls up.
#[derive(Debug, Clone, Default)]
pub struct Log {
    pub lines: VecDeque<String>,
    pub follow: bool,
    /// First line drawn while not following, and lines per page (kept by the renderer).
    pub top: usize,
    pub page: usize,
    /// How many lines there have been since the stream began.
    pub all: u64,
}

impl Log {
    fn push(&mut self, line: String) {
        self.all += 1;
        if self.lines.len() == LOG_LINES {
            self.lines.pop_front();
            self.top = self.top.saturating_sub(1);
        }
        self.lines.push_back(line);
    }

    fn scroll(&mut self, delta: isize) {
        let last = self.lines.len().saturating_sub(self.page.max(1));
        if self.follow {
            self.top = last;
        }
        self.top = (self.top as isize + delta).clamp(0, last as isize) as usize;
        self.follow = self.top >= last && delta > 0;
    }
}

#[derive(Debug, Clone)]
pub enum State {
    /// Nothing to keep: a label, a button, a form.
    None,
    Grid(Grid),
    Chart(VecDeque<f64>),
    Log(Log),
    Field(String),
    /// `None` until the source has said `on` or `off`.
    Toggle(Option<bool>),
    Slider(i64),
}

#[derive(Debug)]
struct Waits {
    rows: stages::Rows,
    came: Instant,
    of: Option<Vec<String>>,
    first: Instant,
    count: usize,
}

/// The source of a widget: what the scheduler and the widget header need.
#[derive(Debug)]
pub struct Src {
    pub running: bool,
    /// At least one refresh succeeded.
    pub loaded: bool,
    pub last_ok: Option<Instant>,
    /// The last refresh failed: why and when. The old rows stay.
    pub stale: Option<(String, Instant)>,
    /// First line of what the command wrote to stderr on its last run.
    pub note: Option<String>,
    /// A `log` whose process ended: its status.
    pub ended: Option<String>,
    /// The command whose rows are shown.
    of: Option<Vec<String>>,
    /// Rows that came and are not shown yet (`Model::held`): the last ones, when they came and of
    /// which command, when the first ones did, and how many there have been.
    waits: Option<Waits>,
    /// A person asked for these rows: they do not wait.
    owed: bool,
    next_due: Option<Instant>,
    rerun: bool,
    tried: bool,
    has_ph: bool,
    /// The argv of the last run, or why it was refused: a change means a new run.
    last_key: Option<Result<Vec<String>, String>>,
    jobs: Option<SyncSender<Job>>,
}

#[derive(Debug)]
pub struct WidgetState {
    pub state: State,
    pub src: Option<Src>,
}

/// How far the command of a confirmation has been read. The renderer keeps it: only a
/// renderer knows how the command wraps and how much of it a frame showed. The command
/// can be confirmed once `complete` is set, never before.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reading {
    /// First line (of the wrapped command) to draw.
    pub top: usize,
    /// Lines of the command one frame shows.
    pub page: usize,
    /// Lines shown so far, counted from the first, without a gap.
    pub shown: usize,
    /// The width the command was wrapped to: a new width starts the reading again.
    pub width: u16,
    /// Every line has been on screen.
    pub complete: bool,
}

impl Reading {
    /// Scroll by `delta` lines, never past what has been shown: no line is skipped.
    fn scroll(&mut self, delta: isize) {
        self.top = self.top.saturating_add_signed(delta).min(self.shown);
    }
}

/// What a confirmation is about.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Before an action runs: its exact argv.
    Action { widget: usize, argv: Vec<String> },
    /// Before a changed file takes the place of the one that was opened: the commands it has that
    /// were not in that one, as the file says them (D07.12, `live`).
    File(Vec<String>),
}

impl Ask {
    /// The line over the text.
    pub fn question(&self, view: &View) -> &'static str {
        match self {
            Ask::Action { widget, .. } if view.widgets[*widget].action.as_ref().is_some_and(|a| a.root) => {
                "Run this command as root?"
            }
            Ask::Action { .. } => "Run this command?",
            Ask::File(_) => "Take the new commands of this file?",
        }
    }

    /// What is asked about, fit to be shown: a line for an action, one for each command of a file.
    pub fn text(&self) -> String {
        match self {
            Ask::Action { argv, .. } => sanitize::line(&runtime::display(argv)),
            Ask::File(new) => new.iter().map(|c| sanitize::line(c)).collect::<Vec<_>>().join("\n"),
        }
    }

    /// What `y` does, for the line of keys.
    pub fn yes(&self) -> &'static str {
        match self {
            Ask::Action { .. } => "run",
            Ask::File(_) => "take them",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Modal {
    None,
    /// Ask before running: focus on "No" until the user moves it.
    Confirm {
        ask: Ask,
        label: String,
        yes: bool,
        read: Reading,
    },
    Help,
    /// The captured output of the last action; `top` is the first line drawn.
    Output {
        top: usize,
    },
}

/// The result of the last action, for the status bar.
#[derive(Debug, Clone)]
pub struct StatusLine {
    pub label: String,
    pub text: String,
    pub at: Instant,
    pub running: bool,
    /// The command ran: `text` is its result and `Model::output` what it printed.
    pub ran: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quit {
    Normal,
    /// `Ctrl-c`: the renderer exits 130.
    Interrupted,
}

struct Job {
    argv: Vec<String>,
    timeout: Duration,
}

enum Msg {
    Rows { w: usize, status: exec::Status, rows: Result<stages::Rows, String>, stderr: Vec<u8> },
    LogLine { w: usize, line: String },
    LogEnd { w: usize, status: exec::Status, stderr: Vec<u8> },
    /// How far the broker is with a `root` action.
    Said { w: usize, text: String },
    Action { w: usize, out: exec::Output },
}

pub struct Model {
    pub view: View,
    /// One entry per widget of `view`, same order.
    pub w: Vec<WidgetState>,
    /// The focused widget (index into `view.widgets`).
    pub focus: Option<usize>,
    pub modal: Modal,
    /// Counts new confirmations, so a renderer can arm its click guard anew even when one
    /// confirmation replaces another without a frame in between.
    pub modal_gen: u64,
    pub status: Option<StatusLine>,
    /// Captured output of the last action (stdout then stderr), as the command wrote it.
    pub output: Option<String>,
    pub quit: Option<Quit>,
    /// The view is not on screen as it is now (no frame was drawn yet, the terminal is
    /// too small, or it changed size and no frame was drawn since). Set by the renderer. While it is set nothing
    /// is answered and nothing runs: the only input taken is quitting.
    pub obscured: bool,
    /// Widgets whose new rows wait, because a person is at the ones that are shown (D07.12). Set by
    /// a renderer; what the person asked for, and the rows of another command, do not wait.
    pub held: Vec<usize>,
    /// While a question is open nothing that is shown changes. Set by a renderer.
    pub stands: bool,
    /// Ask before every action, whatever the file says: an imported view (D07.11).
    pub confirm_all: bool,
    /// What the broker is told of where a `root` action comes from: the view and its hash.
    pub origin: String,
    /// The socket of the broker.
    pub broker: PathBuf,
    /// What the person said to `Ask::File`; `live` takes it.
    pub(crate) answer: Option<bool>,
    /// When `Ask::File` was put on the screen: it comes by itself, so what was typed for something
    /// else is no answer to it.
    asked: Option<Instant>,
    /// The last key, click or turn of the wheel.
    touched: Option<Instant>,
    busy: bool,
    pending_slider: Option<usize>,
    /// Views that this one took the place of, whose commands are being ended.
    leaving: Vec<std::thread::JoinHandle<()>>,
    tx: SyncSender<Msg>,
    rx: Receiver<Msg>,
    procs: exec::Procs,
    started: bool,
    stopping: bool,
}

fn focusable(k: Kind) -> bool {
    matches!(
        k,
        Kind::Table | Kind::List | Kind::Field | Kind::Toggle | Kind::Slider | Kind::Button | Kind::Log
    )
}

fn first_line(bytes: &[u8]) -> Option<String> {
    let s = sanitize::decode(bytes);
    s.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from)
}

fn parse_on_off(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => Some(true),
        "off" | "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// `3s`, `2m`, `1h`: how long ago.
pub fn age(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..=119 => format!("{s}s"),
        s @ 120..=7199 => format!("{}m", s / 60),
        s => format!("{}h", s / 3600),
    }
}

impl Model {
    pub fn new(view: View) -> Model {
        let w = view
            .widgets
            .iter()
            .map(|wd| {
                let state = match wd.kind {
                    Kind::Table | Kind::List | Kind::Image => State::Grid(Grid::default()),
                    Kind::Text if wd.source.is_some() => State::Grid(Grid::default()),
                    Kind::Chart => State::Chart(VecDeque::new()),
                    Kind::Log => State::Log(Log { follow: true, ..Log::default() }),
                    Kind::Field => State::Field(String::new()),
                    Kind::Toggle => State::Toggle(None),
                    Kind::Slider => State::Slider(wd.range.map(|r| r.0).unwrap_or(0)),
                    Kind::Text | Kind::Button | Kind::Form => State::None,
                };
                let src = wd.source.as_ref().map(|s| Src {
                    running: false,
                    loaded: false,
                    last_ok: None,
                    stale: None,
                    note: None,
                    ended: None,
                    of: None,
                    waits: None,
                    owed: false,
                    next_due: None,
                    rerun: false,
                    tried: false,
                    has_ph: s.cmd.argv.iter().any(|w| w.placeholders().next().is_some()),
                    last_key: None,
                    jobs: None,
                });
                WidgetState { state, src }
            })
            .collect();
        let focus = view.widgets.iter().position(|w| focusable(w.kind));
        let (tx, rx) = sync_channel(1024);
        Model {
            view,
            w,
            focus,
            modal: Modal::None,
            modal_gen: 0,
            status: None,
            output: None,
            quit: None,
            obscured: true, // until the first frame
            held: vec![],
            stands: false,
            confirm_all: false,
            origin: String::new(),
            broker: broker::SOCKET.into(),
            answer: None,
            asked: None,
            touched: None,
            busy: false,
            pending_slider: None,
            leaving: vec![],
            tx,
            rx,
            procs: exec::Procs::new(),
            started: false,
            stopping: false,
        }
    }

    /// Start one worker thread per source and make every source due now.
    pub fn start(&mut self, now: Instant) {
        if self.started {
            return;
        }
        self.started = true;
        for (i, wd) in self.view.widgets.iter().enumerate() {
            let (Some(source), Some(src)) = (&wd.source, &mut self.w[i].src) else {
                continue;
            };
            let (jtx, jrx) = sync_channel::<Job>(1);
            let (tx, stages, is_log) = (self.tx.clone(), source.stages.clone(), wd.kind == Kind::Log);
            let procs = self.procs.clone();
            std::thread::spawn(move || {
                for job in jrx {
                    let msg = if is_log {
                        let (status, stderr) = procs.stream(&job.argv, SOURCE_STDERR, &mut |line| {
                            let _ = tx.send(Msg::LogLine { w: i, line });
                        });
                        Msg::LogEnd { w: i, status, stderr }
                    } else {
                        let lim = exec::Limits {
                            timeout: job.timeout,
                            stdout: SOURCE_STDOUT,
                            stderr: SOURCE_STDERR,
                        };
                        let out = procs.run(&job.argv, &lim);
                        let rows = stages::apply(&stages, &sanitize::decode(&out.stdout));
                        Msg::Rows { w: i, status: out.status, rows, stderr: out.stderr }
                    };
                    if tx.send(msg).is_err() {
                        break;
                    }
                }
            });
            src.jobs = Some(jtx);
            src.next_due = Some(now);
        }
    }

    /// Current value of `{id}` / `{id.field}`, as data (never sanitised).
    pub fn value(&self, id: &str, field: Option<&str>) -> Option<String> {
        let i = self.view.widgets.iter().position(|w| w.id.as_deref() == Some(id))?;
        match &self.w[i].state {
            State::Grid(g) => {
                let row = g.rows.get(g.sel?)?;
                let col = match field {
                    Some(f) => g.cols.iter().position(|c| c == f)?,
                    None => 0,
                };
                row.get(col).cloned()
            }
            State::Field(v) => Some(v.clone()),
            State::Slider(v) => Some(v.to_string()),
            State::Toggle(t) => t.map(|on| if on { "on" } else { "off" }.to_string()),
            _ => None,
        }
    }

    /// Build the argv of a command through the runtime rule (D07.3). `over` replaces the
    /// value of one id: the state a toggle is being switched to.
    fn argv(&self, cmd: &Command, over: Option<(&str, &str)>) -> Result<Vec<String>, runtime::Refused> {
        runtime::argv(cmd, &|id| self.view.kind_of(id), &|id, f| match over {
            Some((oid, v)) if oid == id && f.is_none() => Some(v.to_string()),
            _ => self.value(id, f),
        })
    }

    /// Name of a widget for the status bar and headers: its label, else its id.
    pub fn label(&self, w: usize) -> String {
        let wd = &self.view.widgets[w];
        wd.label.clone().or_else(|| wd.id.clone()).unwrap_or_else(|| wd.kind.kw().to_string())
    }

    /// The widget whose action a widget triggers: itself, or the form of a field.
    fn action_owner(&self, w: usize) -> usize {
        let wd = &self.view.widgets[w];
        match (&wd.kind, &wd.form) {
            (Kind::Field, Some(f)) => {
                self.view.widgets.iter().position(|x| x.id.as_ref() == Some(f)).unwrap_or(w)
            }
            _ => w,
        }
    }

    fn set_status(&mut self, w: usize, text: String, running: bool) {
        self.status =
            Some(StatusLine { label: self.label(w), text, at: Instant::now(), running, ran: false });
    }

    /// Enter on a button, a submitted form, a flipped toggle, a moved slider.
    fn activate(&mut self, w: usize, over: Option<(&str, &str)>) {
        let w = self.action_owner(w);
        let Some(action) = self.view.widgets[w].action.clone() else {
            return;
        };
        match self.argv(&action.cmd, over) {
            Err(r) => self.set_status(w, format!("not run: {r}"), false),
            // D07.11: not before the person has taken the header out of the file.
            Ok(_) if action.root && self.confirm_all => {
                self.set_status(w, "not run: an imported view gets nothing as root".into(), false)
            }
            Ok(argv) if action.confirm || self.confirm_all => {
                let read = Reading::default();
                self.modal_gen += 1;
                self.modal = Modal::Confirm { ask: Ask::Action { widget: w, argv }, label: self.label(w), yes: false, read };
            }
            Ok(argv) => self.run_action(w, argv),
        }
    }

    fn run_action(&mut self, w: usize, argv: Vec<String>) {
        if self.busy {
            self.set_status(w, "not run: another action is running".into(), false);
            return;
        }
        self.busy = true;
        self.set_status(w, "running".into(), true);
        let (tx, procs) = (self.tx.clone(), self.procs.clone());
        let root = self.view.widgets[w].action.as_ref().is_some_and(|a| a.root);
        let (broker, origin) = (self.broker.clone(), self.origin.clone());
        std::thread::spawn(move || {
            let lim = exec::Limits { timeout: ACTION_TIMEOUT, stdout: ACTION_OUTPUT, stderr: ACTION_OUTPUT };
            let out = if root {
                broker::run(&broker, &origin, &argv, ACTION_OUTPUT, &mut |text| {
                    let _ = tx.send(Msg::Said { w, text });
                })
            } else {
                procs.run(&argv, &lim)
            };
            let _ = tx.send(Msg::Action { w, out });
        });
    }

    /// Every source runs once more, now (`r`, and after a successful action).
    pub fn refresh_all(&mut self, now: Instant) {
        for ws in &mut self.w {
            if let Some(src) = &mut ws.src {
                src.owed = true;
                if src.running {
                    // A stream is its own refresh; a run in flight started before this
                    // request, so it runs once more when it ends.
                    src.rerun = !matches!(ws.state, State::Log(_));
                } else {
                    src.next_due = Some(now);
                }
            }
        }
    }

    /// Take what the workers posted, then start the sources that are due. Call it often.
    pub fn tick(&mut self, now: Instant) {
        if self.stands && matches!(self.modal, Modal::Confirm { .. }) {
            return;
        }
        self.pump(now);
        self.release();
        self.dispatch(now, false);
    }

    fn pump(&mut self, now: Instant) {
        // Bounded: a stream that floods cannot starve the keyboard.
        for _ in 0..20_000 {
            match self.rx.try_recv() {
                Ok(m) => self.on_msg(m, now),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
    }

    /// Shows the rows that nobody is in the way of any more.
    fn release(&mut self) {
        for (w, ws) in self.w.iter_mut().enumerate() {
            if self.held.contains(&w) {
                continue;
            }
            let (Some(src), State::Grid(g)) = (&mut ws.src, &mut ws.state) else { continue };
            if let Some(waits) = src.waits.take() {
                g.set(waits.rows);
                (src.last_ok, src.of) = (Some(waits.came), waits.of);
            }
        }
    }

    /// How many times rows came that are not shown yet, and since when that is so.
    pub fn waiting(&self, w: usize) -> Option<(usize, Instant)> {
        self.w[w].src.as_ref()?.waits.as_ref().map(|w| (w.count, w.first))
    }

    /// Which rows a widget shows: when they came, and of which command.
    pub fn came(&self, w: usize) -> Option<(Instant, Vec<String>)> {
        let src = self.w[w].src.as_ref()?;
        Some((src.last_ok?, src.of.clone()?))
    }

    fn on_msg(&mut self, m: Msg, now: Instant) {
        match m {
            Msg::LogLine { w, line } => {
                if let State::Log(l) = &mut self.w[w].state {
                    l.push(line);
                }
            }
            Msg::LogEnd { w, status, stderr } => {
                let stopping = self.stopping;
                if let Some(src) = &mut self.w[w].src {
                    src.running = false;
                    src.note = first_line(&stderr);
                    // A stream stopped by the view itself did not end: nothing to report.
                    src.ended = (!stopping).then(|| status.to_string());
                    if status.ok() {
                        src.loaded = true;
                        src.last_ok = Some(now);
                        src.stale = None;
                    } else if !stopping {
                        src.stale = Some((status.to_string(), now));
                    }
                }
            }
            Msg::Rows { w, status, rows, stderr } => {
                let range = self.view.widgets[w].range;
                let ws = &mut self.w[w];
                let Some(src) = &mut ws.src else { return };
                src.running = false;
                src.note = first_line(&stderr);
                let rows = if status.ok() { rows } else { Err(status.to_string()) };
                let rows = match rows {
                    Ok(r) => r,
                    Err(e) => {
                        src.stale = Some((e, now));
                        return;
                    }
                };
                src.stale = None;
                src.loaded = true;
                let of = src.last_key.clone().and_then(Result::ok);
                let owed = src.owed;
                src.owed &= src.rerun;
                if let State::Grid(g) = &ws.state {
                    let other = g.rows != rows.rows || g.cols != rows.cols;
                    if other && !owed && src.of.is_some() && src.of == of && self.held.contains(&w) {
                        let (first, count) = src.waits.as_ref().map_or((now, 0), |w| (w.first, w.count));
                        src.waits = Some(Waits { rows, came: now, of, first, count: count + 1 });
                        return;
                    }
                }
                src.waits = None;
                (src.last_ok, src.of) = (Some(now), of);
                let first = rows.rows.first().and_then(|r| r.first()).cloned();
                match &mut ws.state {
                    State::Grid(g) => g.set(rows),
                    State::Chart(c) => {
                        let vals: Vec<f64> = rows
                            .rows
                            .iter()
                            .filter_map(|r| r.first()?.trim().parse::<f64>().ok())
                            .filter(|v| v.is_finite())
                            .collect();
                        // One row per refresh accumulates; a whole series replaces.
                        if rows.rows.len() > 1 {
                            c.clear();
                        }
                        c.extend(vals);
                        while c.len() > CHART_VALUES {
                            c.pop_front();
                        }
                    }
                    State::Toggle(t) => *t = first.as_deref().and_then(parse_on_off),
                    State::Slider(v) => {
                        if let (Some(n), Some((lo, hi))) =
                            (first.and_then(|f| f.trim().parse::<f64>().ok()), range)
                        {
                            if n.is_finite() {
                                *v = (n.round() as i64).clamp(lo, hi);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Msg::Said { w, text } => self.set_status(w, sanitize::line(&text), true),
            Msg::Action { w, out } => {
                self.busy = false;
                let mut text = sanitize::decode(&out.stdout);
                if !out.stderr.is_empty() {
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push('\n');
                    }
                    text.push_str(&sanitize::decode(&out.stderr));
                }
                if text.len() > ACTION_OUTPUT {
                    let mut cut = ACTION_OUTPUT;
                    while !text.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    text.truncate(cut);
                }
                let ran = !matches!(out.status, exec::Status::Refused(_) | exec::Status::Unknown);
                if ran {
                    self.output = Some(text);
                }
                self.set_status(w, sanitize::line(&out.status.to_string()), false);
                if let Some(s) = &mut self.status {
                    s.ran = ran;
                }
                if out.status.ok() {
                    // A submitted form starts empty again; the sources show the effect.
                    let form =
                        self.view.widgets[w].id.clone().filter(|_| self.view.widgets[w].kind == Kind::Form);
                    for (i, wd) in self.view.widgets.iter().enumerate() {
                        if wd.kind == Kind::Field && wd.form.is_some() && wd.form == form {
                            self.w[i].state = State::Field(String::new());
                        }
                    }
                    self.refresh_all(now);
                }
                if let Some(s) = self.pending_slider.take() {
                    self.slider_apply(s);
                }
            }
        }
    }

    fn dispatch(&mut self, now: Instant, once: bool) {
        if !self.started || self.stopping {
            return;
        }
        let is_log = |i: usize| self.view.widgets[i].kind == Kind::Log;
        let mut running = self
            .w
            .iter()
            .enumerate()
            .filter(|(i, ws)| !is_log(*i) && ws.src.as_ref().is_some_and(|s| s.running))
            .count();
        for i in 0..self.w.len() {
            let (Some(src), Some(source)) = (&self.w[i].src, &self.view.widgets[i].source) else {
                continue;
            };
            // Snapshot mode may retry unresolved arguments, but never enqueue a source
            // again after its first successful dispatch.
            if src.running || (once && !src.rerun && src.last_key.as_ref().is_some_and(|key| key.is_ok())) {
                continue;
            }
            let timer = src.rerun || src.next_due.is_some_and(|t| now >= t);
            if !timer && !src.has_ph {
                continue;
            }
            // A source with placeholders also runs when its argv changes (another
            // widget's selection moved).
            let key = self.argv(&source.cmd, None).map_err(|r| r.to_string());
            if !timer && src.last_key.as_ref() == Some(&key) {
                continue;
            }
            let log = self.view.widgets[i].kind == Kind::Log;
            if key.is_ok() && !log && running >= MAX_SOURCES {
                continue; // stays due: runs when a slot frees
            }
            let every = source.every.map(Duration::from_secs);
            // D07.2: wait at most min(max(every, 2s), 30s); a run-once source gets the cap.
            let timeout = every.map_or(Duration::from_secs(30), |e| {
                e.clamp(Duration::from_secs(2), Duration::from_secs(30))
            });
            let Some(src) = &mut self.w[i].src else {
                continue;
            };
            src.rerun = false;
            src.tried = true;
            src.next_due = every.map(|e| now + e);
            src.last_key = Some(key.clone());
            match key {
                Err(r) => src.stale = Some((format!("not run: {r}"), now)),
                Ok(argv) => {
                    let sent = src.jobs.as_ref().is_some_and(|j| j.try_send(Job { argv, timeout }).is_ok());
                    if sent {
                        src.running = true;
                        src.ended = None;
                        running += usize::from(!log);
                        // A stream that is started again shows its new output only.
                        if let State::Log(l) = &mut self.w[i].state {
                            l.lines.clear();
                            (l.top, l.all) = (0, 0);
                        }
                    } else {
                        src.rerun = true;
                    }
                }
            }
        }
    }

    fn cycle(&mut self, back: bool) {
        let order: Vec<usize> = (0..self.w.len()).filter(|&i| focusable(self.view.widgets[i].kind)).collect();
        if order.is_empty() {
            return;
        }
        if let Some(State::Grid(g)) = self.focus.map(|f| &mut self.w[f].state) {
            g.filtering = false;
        }
        let n = order.len();
        let pos = self.focus.and_then(|f| order.iter().position(|&i| i == f));
        self.focus = Some(match (pos, back) {
            (None, _) => order[0],
            (Some(p), false) => order[(p + 1) % n],
            (Some(p), true) => order[(p + n - 1) % n],
        });
    }

    fn toggle_flip(&mut self, w: usize) {
        let State::Toggle(t) = self.w[w].state else {
            return;
        };
        let Some(id) = self.view.widgets[w].id.clone() else {
            return;
        };
        match t {
            None => self.set_status(w, "not run: its state is not known yet".into(), false),
            Some(on) => self.activate(w, Some((&id, if on { "off" } else { "on" }))),
        }
    }

    fn slider_move(&mut self, w: usize, delta: i64) {
        let (State::Slider(v), Some((lo, hi))) = (&mut self.w[w].state, self.view.widgets[w].range) else {
            return;
        };
        let new = v.saturating_add(delta).clamp(lo, hi);
        if new != *v {
            *v = new;
            self.slider_apply(w);
        }
    }

    /// Run the action of a slider with its value; while another action runs, only the
    /// last position is kept and applied when that one ends.
    fn slider_apply(&mut self, w: usize) {
        if self.busy {
            self.pending_slider = Some(w);
        } else {
            self.activate(w, None);
        }
    }

    pub fn handle(&mut self, ev: Event, now: Instant) {
        self.touched = Some(now);
        if self.obscured {
            // What a key would answer or press is not visible. Quitting stays possible:
            // Ctrl-c anywhere, q and Esc where they mean quit (no modal, no text entry).
            if let Event::Key { key, ctrl, .. } = ev {
                let plain_quit = !ctrl && matches!(key, Key::Char('q') | Key::Esc);
                if ctrl && key == Key::Char('c') {
                    self.quit = Some(Quit::Interrupted);
                } else if plain_quit && self.modal == Modal::None && !self.typing() {
                    self.quit = Some(Quit::Normal);
                }
            }
            return;
        }
        match ev {
            Event::Key { key, ctrl, shift } => self.on_key(key, ctrl, shift, now),
            Event::Click { widget, row } => {
                if self.modal != Modal::None || widget >= self.w.len() {
                    return;
                }
                let kind = self.view.widgets[widget].kind;
                if focusable(kind) {
                    self.focus = Some(widget);
                }
                match (&mut self.w[widget].state, kind) {
                    (State::Grid(g), _) => {
                        if let Some(r) = row {
                            g.select_pos(r as isize);
                        }
                    }
                    (_, Kind::Button) => self.activate(widget, None),
                    (_, Kind::Toggle) => self.toggle_flip(widget),
                    _ => {}
                }
            }
            Event::Wheel { widget, down } => {
                if self.modal != Modal::None || widget >= self.w.len() {
                    return;
                }
                let d = if down { 3 } else { -3 };
                match &mut self.w[widget].state {
                    State::Grid(g) => g.step(d),
                    State::Log(l) => l.scroll(d),
                    _ => {}
                }
            }
        }
    }

    fn on_key(&mut self, key: Key, ctrl: bool, shift: bool, now: Instant) {
        use Key::*;
        if ctrl && key == Char('c') {
            self.quit = Some(Quit::Interrupted);
            return;
        }
        // A modal takes every key.
        match self.modal.clone() {
            Modal::None => {}
            Modal::Confirm { ask: Ask::File(_), .. }
                if self.asked.is_some_and(|t| now.saturating_duration_since(t) < SETTLE) => return,
            Modal::Confirm { ask, yes, label, mut read } => {
                let page = read.page.max(1) as isize;
                let run = match key {
                    Char('y' | 'Y') if !ctrl => Some(true),
                    Char('n' | 'N') if !ctrl => Some(false),
                    Esc => Some(false),
                    Enter => Some(yes),
                    Tab | BackTab | Left | Right | Char('h' | 'l') => {
                        self.modal = Modal::Confirm { ask, label, yes: !yes, read };
                        return;
                    }
                    // A command longer than the modal is read by scrolling.
                    Up | Down | PageUp | PageDown | Char('k' | 'j') => {
                        read.scroll(match key {
                            Up | Char('k') => -1,
                            Down | Char('j') => 1,
                            PageUp => -page,
                            _ => page,
                        });
                        self.modal = Modal::Confirm { ask, label, yes, read };
                        return;
                    }
                    _ => return,
                };
                // Yes only counts once the whole command has been on screen.
                if run == Some(true) && !read.complete {
                    return;
                }
                self.modal = Modal::None;
                match (ask, run) {
                    (Ask::Action { widget, argv }, Some(true)) => self.run_action(widget, argv),
                    (Ask::Action { widget, .. }, _) => self.set_status(widget, "not run: cancelled".into(), false),
                    (Ask::File(_), run) => self.answer = Some(run == Some(true)),
                }
                return;
            }
            Modal::Help => {
                self.modal = Modal::None;
                return;
            }
            Modal::Output { top } => {
                let lines = self.output.as_deref().map_or(0, |o| o.lines().count());
                let top = match key {
                    Up | Char('k') => top.saturating_sub(1),
                    Down | Char('j') => top + 1,
                    PageUp => top.saturating_sub(10),
                    PageDown => top + 10,
                    Home | Char('g') => 0,
                    End | Char('G') => lines,
                    _ => {
                        self.modal = Modal::None;
                        return;
                    }
                };
                self.modal = Modal::Output { top: top.min(lines.saturating_sub(1)) };
                return;
            }
        }
        // Focus moves the same way everywhere, text entry included.
        match (key, ctrl) {
            (Tab, _) | (Char('n'), true) => return self.cycle(false),
            (BackTab, _) | (Char('p'), true) => return self.cycle(true),
            _ => {}
        }
        let Some(f) = self.focus else {
            return self.global_key(key, ctrl, now);
        };
        let kind = self.view.widgets[f].kind;
        match &mut self.w[f].state {
            // A form field receives text: no global key applies while it has the focus.
            State::Field(v) => match key {
                Char('u') if ctrl => v.clear(),
                Char(c) if !ctrl => v.push(c),
                Backspace => {
                    v.pop();
                }
                Enter => self.activate(f, None),
                Up => self.cycle(true),
                Down => self.cycle(false),
                _ => {}
            },
            State::Grid(g) if g.filtering => {
                match key {
                    Char('u') if ctrl => g.filter.clear(),
                    Char(c) if !ctrl => g.filter.push(c),
                    Backspace => {
                        g.filter.pop();
                    }
                    Enter => g.filtering = false,
                    Esc => {
                        g.filter.clear();
                        g.filtering = false;
                    }
                    Up => g.step(-1),
                    Down => g.step(1),
                    _ => {}
                }
                g.refilter();
            }
            State::Grid(g) => {
                let page = g.page.max(1) as isize;
                match key {
                    Up | Char('k') => g.step(-1),
                    Down | Char('j') => g.step(1),
                    PageUp => g.step(-page),
                    PageDown => g.step(page),
                    Home | Char('g') => g.select_pos(0),
                    End | Char('G') => g.select_pos(isize::MAX),
                    Char('/') => g.filtering = true,
                    Esc if !g.filter.is_empty() => {
                        g.filter.clear();
                        g.refilter();
                    }
                    _ => self.global_key(key, ctrl, now),
                }
            }
            State::Log(l) => {
                let page = l.page.max(1) as isize;
                match key {
                    Up | Char('k') => l.scroll(-1),
                    Down | Char('j') => l.scroll(1),
                    PageUp => l.scroll(-page),
                    PageDown => l.scroll(page),
                    Home | Char('g') => l.scroll(isize::MIN / 2),
                    End | Char('G') => l.follow = true,
                    _ => self.global_key(key, ctrl, now),
                }
            }
            State::Toggle(_) if key == Char(' ') => self.toggle_flip(f),
            State::Slider(_) => match key {
                Left | Char('h') => self.slider_move(f, if shift { -10 } else { -1 }),
                Right | Char('l') => self.slider_move(f, if shift { 10 } else { 1 }),
                Char('H') => self.slider_move(f, -10),
                Char('L') => self.slider_move(f, 10),
                _ => self.global_key(key, ctrl, now),
            },
            _ if kind == Kind::Button => match key {
                Enter => self.activate(f, None),
                Left => self.cycle(true),
                Right => self.cycle(false),
                _ => self.global_key(key, ctrl, now),
            },
            _ => self.global_key(key, ctrl, now),
        }
    }

    fn global_key(&mut self, key: Key, ctrl: bool, now: Instant) {
        if ctrl {
            return;
        }
        match key {
            Key::Char('r') => self.refresh_all(now),
            Key::Char('?') => self.modal = Modal::Help,
            Key::Char('o') if self.output.is_some() => self.modal = Modal::Output { top: 0 },
            Key::Char('q') | Key::Esc => self.quit = Some(Quit::Normal),
            _ => {}
        }
    }

    /// Text is being typed: a renderer shows a cursor and no single-key hints.
    pub fn typing(&self) -> bool {
        self.focus.is_some_and(|f| match &self.w[f].state {
            State::Field(_) => true,
            State::Grid(g) => g.filtering,
            _ => false,
        })
    }

    /// What the header of a widget with a source says about it, if anything:
    /// `stale (exit 3, 12s ago)`, `loading`, `ended (ok)`.
    pub fn source_note(&self, w: usize, now: Instant) -> Option<String> {
        let src = self.w[w].src.as_ref()?;
        if let Some((why, at)) = &src.stale {
            let mut s = format!("stale ({why}, {} ago)", age(now.saturating_duration_since(*at)));
            if let Some(n) = &src.note {
                s.push_str(": ");
                s.push_str(n);
            }
            return Some(s);
        }
        if let Some(e) = &src.ended {
            return Some(format!("ended ({e})"));
        }
        (!src.loaded && !matches!(self.w[w].state, State::Log(_))).then(|| "loading".to_string())
    }

    /// Time since the last good refresh of a widget with a source: `3s ago`, `live`, `no data yet`.
    pub fn age_of(&self, w: usize, now: Instant) -> Option<String> {
        let src = self.w[w].src.as_ref()?;
        Some(match src.last_ok {
            Some(t) => format!("{} ago", age(now.saturating_duration_since(t))),
            None if matches!(self.w[w].state, State::Log(_)) && src.running => "live".to_string(),
            None => "no data yet".to_string(),
        })
    }

    /// The same of the focused widget, with its name, for the title bar.
    pub fn focus_age(&self, now: Instant) -> Option<String> {
        let f = self.focus?;
        let name = self.view.widgets[f].id.clone().unwrap_or_default();
        Some(format!("{name}: {}", self.age_of(f, now)?))
    }

    /// The status bar text while it applies: `Sync: ok`, `Unmount: not run: ...`.
    pub fn status_text(&self, now: Instant) -> Option<String> {
        let s = self.status.as_ref()?;
        (s.running || now.saturating_duration_since(s.at) < STATUS_TIME)
            .then(|| format!("{}: {}", s.label, s.text))
    }

    /// Every source except streams has had its first run (or refusal) and none is running.
    pub fn settled(&self) -> bool {
        self.w.iter().enumerate().all(|(i, ws)| {
            ws.src
                .as_ref()
                .is_none_or(|s| self.view.widgets[i].kind == Kind::Log || (s.tried && !s.running && !s.rerun))
        })
    }

    /// Nobody has pressed, clicked or turned anything for that long: what moves by itself may move.
    pub fn untouched(&self, now: Instant, long: Duration) -> bool {
        self.touched.is_none_or(|t| now.saturating_duration_since(t) >= long)
    }

    /// Put the question on the screen that `live` needs an answer to.
    pub(crate) fn ask_file(&mut self, new: Vec<String>, label: String, now: Instant) {
        self.modal_gen += 1;
        (self.asked, self.answer) = (Some(now), None);
        self.modal = Modal::Confirm { ask: Ask::File(new), label, yes: false, read: Reading::default() };
    }

    /// Something about the view as a whole, in the line of results.
    pub(crate) fn say(&mut self, label: &str, text: String, now: Instant) {
        self.status = Some(StatusLine { label: label.into(), text: sanitize::line(&text), at: now, running: false, ran: false });
    }

    /// Another version of the same view takes the place of this one (D07.12). What is the same
    /// widget keeps what it shows and where the person was in it; every source runs again at once. Not
    /// while an action runs or something is asked.
    pub(crate) fn replace(&mut self, mut new: Model, now: Instant) {
        debug_assert!(!self.busy && self.modal == Modal::None);
        let same = |a: &Widget, b: &Widget| {
            let name = |w: &Widget| w.id.clone().or_else(|| w.label.clone());
            a.kind == b.kind && name(a) == name(b) && a.range == b.range && a.form == b.form
        };
        let mut free: Vec<usize> = (0..self.w.len()).collect();
        let mut focus = None;
        for (i, wd) in new.view.widgets.iter().enumerate() {
            let Some(at) = free.iter().position(|&o| same(&self.view.widgets[o], wd)) else { continue };
            let o = free.remove(at);
            if self.focus == Some(o) {
                focus = Some(i);
            }
            // Rows of another command, or with other columns, are not those of this one.
            let was = &self.view.widgets[o].source;
            let kept = match (was, &wd.source) {
                (Some(a), Some(b)) => a.cmd.same(&b.cmd) && a.stages == b.stages,
                (None, None) => true,
                _ => false,
            };
            if !kept {
                continue;
            }
            new.w[i].state = std::mem::replace(&mut self.w[o].state, State::None);
            if let (Some(n), Some(o)) = (&mut new.w[i].src, &mut self.w[o].src) {
                (n.loaded, n.last_ok, n.stale, n.note) = (o.loaded, o.last_ok, o.stale.take(), o.note.take());
                n.of = o.of.take();
            }
        }
        new.focus = focus.or(new.focus);
        // An imported view stays one while it is open, whatever its file says now (D07.11).
        new.confirm_all |= self.confirm_all;
        (new.obscured, new.stands, new.modal_gen, new.touched) = (self.obscured, self.stands, self.modal_gen, self.touched);
        (new.status, new.output) = (self.status.take(), self.output.take());
        new.broker = std::mem::take(&mut self.broker);
        new.leaving = std::mem::take(&mut self.leaving);
        new.leaving.retain(|t| !t.is_finished());
        let started = self.started;
        let mut old = std::mem::replace(self, new);
        self.leaving.push(std::thread::spawn(move || old.end_commands()));
        if started {
            self.start(now);
        }
    }

    /// An action is running.
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// A source failed on its last run.
    pub fn any_failed(&self) -> bool {
        self.w.iter().any(|ws| ws.src.as_ref().is_some_and(|s| s.stale.is_some()))
    }

    /// Stop every command that is still running (the view exits): SIGTERM, then SIGKILL
    /// after 2 s (D07.2). Returns when they are gone.
    pub fn stop(&mut self) {
        self.end_commands();
        for t in self.leaving.drain(..) {
            let _ = t.join();
        }
    }

    fn end_commands(&mut self) {
        self.stopping = true;
        let procs = self.procs.clone();
        let t = std::thread::spawn(move || procs.kill_all());
        // Keep taking messages: a worker blocked on a full channel could not reap its child.
        while !t.is_finished() {
            self.pump(Instant::now());
            std::thread::sleep(Duration::from_millis(2));
        }
        self.pump(Instant::now());
    }

    /// `vw run --once`: one pass of every source, no actions, no terminal. A `log` is read
    /// for a moment and then stopped. Returns the snapshot and whether every source worked.
    pub fn run_once(&mut self) -> (String, bool) {
        let t0 = Instant::now();
        self.start(t0);
        loop {
            let now = Instant::now();
            self.pump(now);
            self.dispatch(now, true);
            let logs_done = self
                .w
                .iter()
                .all(|ws| !matches!(ws.state, State::Log(_)) || ws.src.as_ref().is_none_or(|s| !s.running));
            let waited = now.duration_since(t0);
            if self.settled() && (logs_done || waited >= ONCE_LOG_TIME) || waited >= Duration::from_secs(45) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.stop();
        (self.snapshot(Instant::now()), !self.any_failed())
    }

    /// The view as plain text, one block per widget; every value is sanitised.
    pub fn snapshot(&self, now: Instant) -> String {
        let clean = sanitize::line;
        let mut out = format!("view {}\n", clean(&self.view.title));
        for (i, wd) in self.view.widgets.iter().enumerate() {
            let mut head = format!("{} {}", wd.kind.kw(), clean(&self.label(i)));
            if let Some(n) = self.source_note(i, now) {
                head.push_str(&format!(" [{}]", clean(&n)));
            }
            match &self.w[i].state {
                State::None => {}
                State::Field(v) => head.push_str(&format!(" = {}", clean(v))),
                State::Slider(v) => head.push_str(&format!(" = {v}")),
                State::Toggle(t) => head.push_str(match t {
                    Some(true) => " = on",
                    Some(false) => " = off",
                    None => " = ?",
                }),
                State::Chart(c) => {
                    let v: Vec<String> = c.iter().map(|x| x.to_string()).collect();
                    head.push_str(&format!(" = {}", v.join(" ")));
                }
                State::Grid(_) | State::Log(_) => {}
            }
            out.push_str(&head);
            out.push('\n');
            match &self.w[i].state {
                State::Grid(g) => {
                    if wd.kind == Kind::Table {
                        out.push_str(&format!("  {}\n", g.cols.join("\t")));
                    }
                    for r in &g.rows {
                        let f: Vec<String> = r.iter().map(|x| clean(x)).collect();
                        out.push_str(&format!("  {}\n", f.join("\t")));
                    }
                }
                State::Log(l) => {
                    for line in &l.lines {
                        out.push_str(&format!("  {}\n", clean(line)));
                    }
                }
                _ => {}
            }
        }
        out
    }
}
