//! A program on a terminal of its own, for the tests that need a real one.
use std::ffi::{CStr, CString};
use std::time::{Duration, Instant};

pub struct Terminal {
    pid: libc::pid_t,
    fd: libc::c_int,
    /// What the program wrote and nobody took yet.
    said: String,
}

impl Terminal {
    pub fn start(argv: &[&str], cols: u16, rows: u16) -> Terminal {
        let words: Vec<CString> = argv.iter().map(|w| CString::new(*w).unwrap()).collect();
        let mut argv: Vec<*const libc::c_char> = words.iter().map(|w| w.as_ptr()).collect();
        argv.push(std::ptr::null());
        let size = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        const TERM: (&CStr, &CStr) = (c"TERM", c"linux");
        let mut fd = 0;
        // SAFETY: the child does nothing but become the program; the arguments outlive the call.
        let pid = unsafe {
            let pid = libc::forkpty(&mut fd, std::ptr::null_mut(), std::ptr::null(), &size);
            if pid == 0 {
                libc::setenv(TERM.0.as_ptr(), TERM.1.as_ptr(), 1);
                libc::execv(argv[0], argv.as_ptr());
                libc::_exit(127);
            }
            pid
        };
        assert!(pid > 0, "no terminal: {}", std::io::Error::last_os_error());
        Terminal { pid, fd, said: String::new() }
    }

    pub fn signal(&self, signal: libc::c_int) {
        // SAFETY: a signal to the process started here.
        unsafe { libc::kill(self.pid, signal) };
    }

    /// The window is closed, the connection is lost: the kernel hangs the terminal up.
    #[allow(dead_code)]
    pub fn close(&mut self) {
        // SAFETY: the descriptor is this one's, and is not used again.
        unsafe { libc::close(self.fd) };
        self.fd = -1;
    }

    /// How the program ended, as `waitpid` says it; `None` when it does not end.
    #[allow(dead_code)]
    pub fn ended(&self, within: Duration) -> Option<libc::c_int> {
        let (end, mut status) = (Instant::now() + within, 0);
        // SAFETY: the process is this one's child, and the status an integer of this frame.
        while unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) } != self.pid {
            if Instant::now() > end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Some(status)
    }

    #[allow(dead_code)]
    pub fn resize(&self, cols: u16, rows: u16) {
        let size = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        // SAFETY: the request reads the struct it is given.
        assert_eq!(unsafe { libc::ioctl(self.fd, libc::TIOCSWINSZ, &size) }, 0);
    }

    pub fn write(&self, keys: &str) {
        // SAFETY: the bytes of a string to a descriptor of this process.
        assert_eq!(unsafe { libc::write(self.fd, keys.as_ptr().cast(), keys.len()) }, keys.len() as isize);
    }

    /// What it writes up to these words, which are taken with it; `None` when they do not come.
    pub fn until(&mut self, words: &str, within: Duration) -> Option<String> {
        let end = Instant::now() + within;
        loop {
            if let Some((said, rest)) = self.said.split_once(words) {
                let (said, rest) = (said.to_string(), rest.to_string());
                self.said = rest;
                return Some(said);
            }
            let left = end.saturating_duration_since(Instant::now()).as_millis() as libc::c_int;
            let mut p = libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 };
            let mut buf = [0u8; 4096];
            // SAFETY: one descriptor, and a buffer of the size that is said.
            let n = unsafe {
                if libc::poll(&mut p, 1, left) <= 0 {
                    return None;
                }
                libc::read(self.fd, buf.as_mut_ptr().cast(), buf.len())
            };
            if n <= 0 {
                return None;
            }
            let said = String::from_utf8_lossy(&buf[..n as usize]);
            // Where is the cursor? A terminal answers, and the program waits for it.
            if said.contains("\x1b[6n") {
                self.write("\x1b[1;1R");
            }
            self.said.push_str(&said);
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.signal(libc::SIGKILL);
        // SAFETY: the process and the descriptor are this one's.
        unsafe {
            libc::waitpid(self.pid, std::ptr::null_mut(), 0);
            if self.fd >= 0 {
                libc::close(self.fd);
            }
        }
    }
}
