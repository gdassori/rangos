//! `rang priv` (T06.2, D06.8): hands a request to `os-privd` (`privd`) and shows what comes back.
//! It decides nothing: it is a program of the account like the one that calls it.
use crate::{agent::json_string, privd};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

pub const HELP: &str = "\
usage: rang priv [--json] [--reason <text>] <request>
  pkg-add <package>...                  install, and record it in /etc
  pkg-del <package>...                  remove, and record it in /etc
  service start|stop|restart <service>
  etc-commit <message>                  commit what was changed in /etc by hand
  exec -- <program> [<argument>...]     one program with these arguments, no shell
  forget <number>                       take back a rule
usage: rang priv [--json] rules|audit   the remembered rules; is the log whole?
--json: one JSON object at the end: verb, exit, message, output
A request is done as root after the person at the machine has said yes to it on
console 12 (Ctrl+Alt+F12), with the password. It waits for that, 120 seconds at most.
Exit status: that of what was run; 1 failed; 2 usage error; 3 denied or no answer.
";
pub const MAN: &str = "\
.SH PRIV
.B rang priv
[\\-\\-json] [\\-\\-reason \\fItext\\fR] \\fIrequest\\fR
.PP
Asks for one action as root. It is for the programs of the account, a coding agent for one:
the person at the machine is asked, on console 12, and says yes with the password of the
account, or no. No other key, and nothing the program can do, is a yes. A person who wants
something done as root types \\fBao\\fR or \\fBdoas\\fR.
.PP
.nf
pkg\\-add \\fIpackage\\fR...   pkg\\-del \\fIpackage\\fR...
service start|stop|restart \\fIservice\\fR
etc\\-commit \\fImessage\\fR
exec \\-\\- \\fIprogram\\fR [\\fIargument\\fR...]
forget \\fInumber\\fR
.fi
.PP
The program of \\fBexec\\fR has to be one that only root can change; it gets the arguments as they
are, a fixed environment, / as its directory and no input. The question names a file among the
arguments that the account can change until it is used, where it finds one: a yes to such a request is
a yes to whatever the file holds then. It does not find all, least of all in what is given to a shell.
.PP
The answers: \\fBa\\fR this once; \\fBA\\fR always, for this exact request (not offered for etc\\-commit, forget, a
package that brings the signing key of its vendor, and an exec with an argument that is more than a plain
word, a directory, a path to nothing, or may lead to something the account can change); \\fBd\\fR no; \\fBD\\fR no, and never ask
again. After a no, or none in 120 seconds, the account waits 5 seconds before anything is asked for it
again, twice as long each time, 10 minutes at most; a yes ends that.
.PP
\\fBrang priv rules\\fR lists what was answered for always, with the day of the last use; one that lets something
through ends when it was not used for 180 days. \\fBrang priv audit\\fR checks /var/log/priv.log,
where each line holds the hash of the line before: it finds a changed line, a missing one and a
missing end. It cannot find what root did with care: root can write the whole log anew. The hash of each line
is in the system log too.
.PP
What is asked without a rule, and the time for an answer, is in priv.policy in the directory of
the product in /etc: lines \\(lqallow|ask|deny \\fIrequest\\fR\\(rq and \\(lqtimeout \\fIseconds\\fR\\(rq. As shipped, everything is asked.
.PP
Exit status: that of what was run; 1 it failed; 2 usage error; 3 denied, or no answer.
.SH THE QUESTION ON CONSOLE 12, AND A FALSE ONE
A program of the account can draw anything on the terminal it has, a question that looks like
this one too, and read the password that is typed there. The real question shows \\fBthree words
of this machine\\fR, which the installer shows at its end and only root can read. Write them down then. A
question without these words is false: type no password, and look for the program that drew it.
.PP
Who has not noted the words can take them from a real question, but cannot be sure that the first one is
real. No command shows them, since the program would read them too. From the installation medium, with the disk
opened, they are in var/lib/\\fIproduct\\fR/priv/words.
.PP
This does not protect the password elsewhere: a program that reads what you type to
\\fBdoas\\fR in its terminal has it, and is root with it.
";

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut args = args.iter().map(String::as_str).peekable();
    let (mut json, mut reason) = (false, "");
    while let Some(flag) = args.next_if(|a| a.starts_with("--")) {
        match (flag, args.peek()) {
            ("--help", _) => {
                let _ = write!(out, "{HELP}");
                return 0;
            }
            ("--json", _) => json = true,
            ("--reason", Some(_)) => reason = args.next().unwrap_or(""),
            _ => {
                let _ = writeln!(err, "rang priv: unknown flag: {flag}");
                return 2;
            }
        }
    }
    let Some(verb) = args.next() else {
        let _ = write!(err, "{HELP}");
        return 2;
    };
    args.next_if_eq(&"--");
    let parts: Vec<&str> = [verb, reason].into_iter().chain(args).collect();
    let (mut told, mut output) = (String::new(), Vec::new());
    let code = talk(&parts, None, &mut |kind, bytes| {
        let _ = match kind {
            privd::OUT if json => output.write_all(bytes),
            privd::OUT => out.write_all(bytes).and_then(|()| out.flush()),
            privd::TOLD => {
                told = String::from_utf8_lossy(bytes).into_owned();
                writeln!(err, "rang priv: {told}")
            }
            _ => err.write_all(bytes),
        };
    });
    let code = code.unwrap_or_else(|e| {
        told = e;
        let _ = writeln!(err, "rang priv: {told}");
        1
    });
    if json {
        let _ = writeln!(out, "{{\"verb\":{},\"exit\":{code},\"message\":{},\"output\":{}}}", json_string(verb), json_string(&told), json_string(&String::from_utf8_lossy(&output)));
    }
    code
}

/// Sends the request, with the bytes that go with one of the vault, and hands on what comes back,
/// until the exit status does.
pub fn talk(parts: &[&str], data: Option<&[u8]>, heard: &mut dyn FnMut(u8, &[u8])) -> Result<u8, String> {
    let mut to = UnixStream::connect(privd::SOCKET).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "only an account of the group wheel can ask".to_string(),
        _ => format!("{} does not answer ({e}): rc-service {} status", privd::NAME, privd::NAME),
    })?;
    privd::send(&mut to, parts).map_err(|e| e.to_string())?;
    if let Some(data) = data {
        to.write_all(&[&(data.len() as u32).to_be_bytes(), data].concat()).map_err(|e| e.to_string())?;
    }
    let mut head = [0u8; 5];
    loop {
        to.read_exact(&mut head).map_err(|_| format!("{} has gone away before it was done", privd::NAME))?;
        let mut bytes = vec![0; u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize];
        to.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        match (head[0], bytes.first()) {
            (privd::EXIT, Some(code)) => return Ok(*code),
            (kind, _) => heard(kind, &bytes),
        }
    }
}
