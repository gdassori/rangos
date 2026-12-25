//! The plain mode (D08.10): a line prompt for a terminal that cannot address the cursor
//! (`TERM=dumb`, the serial console), for a braille display or a screen reader on the
//! console, and for input that is not a terminal at all. `> ` and the typed line; `Tab`
//! prints the matches as numbered lines; Enter runs the first, `Alt+1`..`9` the one of
//! that number. Nothing it writes is an escape sequence: every name goes through the
//! sanitiser, and the only control characters are the line break and, on a terminal, the
//! backspace that takes a typed character back.
//!
//! The input is read one byte at a time and never ahead: what follows a line belongs to
//! the program that line starts.
use crate::cli::{self, Loaded, Setup};
use crate::job::{self, Ended, Tty};
use crate::query;
use crate::resolve::{self, Action};
use crate::session::{self, Opts};
use crate::state::{self, Request, Verdict};
use std::io::{Read, Write};
use view_core::{runtime, sanitize};

const PROMPT: &str = "> ";
const MAX_TEXT: usize = 1024;

/// The standard input, read as it comes: no buffer of ours holds bytes back.
struct Unbuffered;

impl Read for Unbuffered {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            // SAFETY: read into the caller's buffer, at most its length.
            let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len().min(1)) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EINTR) {
                return Err(e);
            }
        }
    }
}

/// How a program is run for the prompt: the real thing, or a stand-in of a test.
pub trait Runner {
    /// Runs the argv in the foreground and gives its exit status, or why it did not start.
    fn run(&mut self, request: &Request) -> Result<Ended, String>;
    /// The terminal modes of the prompt, after a program or at the start.
    fn prompt_modes(&mut self) {}
}

struct Foreground<'a> {
    setup: &'a Setup,
    tty: Tty,
}

impl Runner for Foreground<'_> {
    fn run(&mut self, request: &Request) -> Result<Ended, String> {
        session::record(self.setup, request);
        let mut j = job::start(&request.argv, &self.tty).map_err(|e| e.to_string())?;
        let how = job::wait(&mut j, &self.tty);
        if how == Ended::Stopped {
            // The prompt keeps no suspended program: one at a time, and this one is over.
            job::end(j);
        }
        Ok(how)
    }

    fn prompt_modes(&mut self) {
        self.tty.keys_one_at_a_time();
    }
}

/// The plain mode on the standard input and output of this process.
pub fn run_on_stdio(opts: &Opts, setup: &Setup) -> u8 {
    let tty = Tty::here();
    // A signal that ends the prompt leaves the terminal in the modes it was found in.
    tty.end_on_signals(|| ());
    let echo = tty.is_terminal();
    let mut runner = Foreground { setup, tty };
    let out = std::io::stdout();
    let code = run(opts, &mut |s: &Setup| s.at_now().load(), setup, &mut Unbuffered, &mut out.lock(), echo, &mut runner);
    runner.tty.restore();
    code
}

fn listing(rows: &[(crate::rank::Hit, Result<Action, String>)]) -> String {
    let name_w = rows.iter().map(|(h, _)| sanitize::line(&h.row.name).chars().count()).max().unwrap_or(0).min(28);
    let mut out = String::new();
    for (i, (hit, action)) in rows.iter().enumerate() {
        // The kind in ASCII: `install, apk`, `program, user`.
        let (name, kind) = (sanitize::line(&hit.row.name), state::kind_text(&hit.row).replace(" \u{b7} ", ", "));
        out.push_str(&format!("{:>2}  {name:<name_w$}  {kind:<15}  {}\n", i + 1, state::will(&hit.row, action)));
    }
    out
}

/// The prompt, on any input and output. `echo`: the input is a terminal whose keys this
/// mode shows itself. `load` reads the sources (again after a program ran).
pub fn run(opts: &Opts, load: &mut dyn FnMut(&Setup) -> Loaded, setup: &Setup, input: &mut dyn Read, out: &mut dyn Write, echo: bool, runner: &mut dyn Runner) -> u8 {
    let mut loaded = load(setup);
    let mut text = String::new();
    // A byte sequence being read: the bytes of one character, or what follows ESC.
    let mut pending: Vec<u8> = vec![];
    let mut escape = false;
    runner.prompt_modes();
    macro_rules! say {
        ($($arg:tt)*) => {
            if write!(out, $($arg)*).and_then(|()| out.flush()).is_err() {
                return 3;
            }
        };
    }
    say!("{PROMPT}");
    let code = loop {
        let mut byte = [0u8; 1];
        let b = match input.read(&mut byte) {
            Ok(1) => byte[0],
            // The end of the input: the prompt is left, on a line of its own.
            Ok(_) => {
                say!("\n");
                break 0;
            }
            Err(_) => break 3,
        };
        // What a key is, once its bytes are all there.
        enum Got {
            Char(char),
            Enter,
            Pick(usize),
            Shell,
            List,
            Back,
            Clear,
            Word,
            Leave,
            End,
            Nothing,
        }
        let got = if escape {
            // After ESC: a digit picks a row, Enter is a shell, `[` or `O` starts the
            // sequence of a key this mode has no use for, which is read to its end.
            match (pending.as_slice(), b) {
                ([], b'1'..=b'9') => {
                    escape = false;
                    Got::Pick((b - b'1') as usize)
                }
                ([], b'\r' | b'\n') => {
                    escape = false;
                    Got::Shell
                }
                ([], b'[' | b'O') => {
                    pending.push(b);
                    Got::Nothing
                }
                ([], _) => {
                    escape = false;
                    Got::Clear
                }
                (_, 0x40..=0x7e) => {
                    escape = false;
                    pending.clear();
                    Got::Nothing
                }
                _ => Got::Nothing,
            }
        } else {
            match b {
                0x1b => {
                    escape = true;
                    pending.clear();
                    Got::Nothing
                }
                b'\r' | b'\n' => Got::Enter,
                b'\t' => Got::List,
                0x7f | 0x08 => Got::Back,
                0x15 => Got::Clear,
                0x17 => Got::Word,
                0x03 => Got::Leave,
                0x04 if text.is_empty() => Got::End,
                0x00..=0x1f => Got::Nothing,
                _ => {
                    pending.push(b);
                    match std::str::from_utf8(&pending) {
                        Ok(s) => {
                            let c = s.chars().next();
                            pending.clear();
                            c.map_or(Got::Nothing, Got::Char)
                        }
                        // Not a character yet, or never one.
                        Err(e) if e.error_len().is_none() && pending.len() < 4 => Got::Nothing,
                        Err(_) => {
                            pending.clear();
                            Got::Nothing
                        }
                    }
                }
            }
        };
        // The row a key runs: the first of the line's rows, or the one of a number.
        let mut pick: Option<usize> = None;
        match got {
            Got::Nothing => {}
            Got::Char(c) => {
                if sanitize::line(&c.to_string()) == c.to_string() && text.chars().count() < MAX_TEXT {
                    text.push(c);
                    if echo {
                        say!("{c}");
                    }
                }
            }
            Got::Back => {
                if text.pop().is_some() && echo {
                    say!("\x08 \x08");
                }
            }
            Got::Clear | Got::Word | Got::Leave => {
                if matches!(got, Got::Leave) && text.is_empty() && !opts.home {
                    say!("\n");
                    break 0;
                }
                if matches!(got, Got::Word) {
                    let kept = text.trim_end();
                    let cut = kept.rfind(char::is_whitespace).map_or(0, |i| i + 1);
                    text.truncate(cut);
                } else {
                    text.clear();
                }
                say!("\n{PROMPT}{text}");
            }
            Got::End => {
                say!("\n");
                break 0;
            }
            Got::List => {
                let rows = cli::answer(&loaded.index, &text);
                say!("\n{}{PROMPT}{text}", if rows.is_empty() { "no match\n".to_string() } else { listing(&rows) });
            }
            Got::Enter => pick = Some(0),
            Got::Pick(i) => pick = Some(i),
            Got::Shell => {
                say!("\n");
                if text.trim().is_empty() {
                    match resolve::shell(&loaded.index) {
                        Ok(Action::Run { argv, .. }) => {
                            let request = Request { argv, kind: "system", key: "shell".to_string(), line: String::new() };
                            if let Some(said) = launch(opts, &request, runner) {
                                say!("{said}\n");
                            }
                            loaded = load(setup);
                        }
                        Ok(_) => {}
                        Err(why) => say!("no shell: {}\n", sanitize::line(&why)),
                    }
                    runner.prompt_modes();
                    say!("{PROMPT}");
                } else {
                    pick = Some(0);
                }
            }
        }
        let Some(i) = pick else { continue };
        if !matches!(got, Got::Shell) {
            say!("\n");
        }
        let rows = cli::answer(&loaded.index, &text);
        match rows.get(i) {
            None if text.trim().is_empty() && i == 0 => {}
            None if rows.is_empty() => say!("no match\n"),
            None => say!("no row {}\n", i + 1),
            Some((hit, action)) => match state::verdict(&hit.row, action, &text) {
                Verdict::Run(argv) => {
                    let q = query::parse(&text);
                    let record = loaded.record && !q.private && !opts.dry_run;
                    let request = Request { argv, kind: hit.row.kind.as_str(), key: hit.row.key().to_string(), line: if record { q.line } else { String::new() } };
                    if let Some(said) = launch(opts, &request, runner) {
                        say!("{said}\n");
                    }
                    loaded = load(setup);
                    runner.prompt_modes();
                }
                Verdict::Rewrite(line) => {
                    // The line becomes the real name, for the next Enter.
                    text = line;
                    say!("{PROMPT}{text}");
                    continue;
                }
                Verdict::No(why) => say!("{why}\n"),
            },
        }
        text.clear();
        say!("{PROMPT}");
    };
    code
}

/// Run the request, or with `--dry-run` say what would run. Returns what to print after
/// it, if anything.
fn launch(opts: &Opts, request: &Request, runner: &mut dyn Runner) -> Option<String> {
    let shown = sanitize::line(&runtime::display(&request.argv));
    if opts.dry_run {
        return Some(format!("would run: {shown}"));
    }
    match runner.run(request) {
        Ok(Ended::Exited(0)) => None,
        Ok(Ended::Exited(code)) => Some(format!("[exit {code}]")),
        Ok(Ended::Stopped) => Some("[stopped] ended: one program at a time".to_string()),
        Err(e) => Some(format!("cannot run {shown}: {e}")),
    }
}
