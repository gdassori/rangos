//! The branch of `/etc` moves to a new commit, and what is made of git's locks when that
//! was stopped in the middle.
//!
//! To move a branch git makes `HEAD.lock`, which stays empty, and the lock of the branch.
//! Killed, or without power, it leaves them, never removes them, and nobody can commit any
//! more. Neither their content nor a look at what runs tells whose they are. So a lock is
//! ours if, and only if, it is the same file (device and inode) as a second name we gave it
//! while our git held it:
//!
//! 1. `branch.ao` is made, with a flock that the git inherits (it is its stderr): that lock
//!    is held as long as either of the two lives.
//! 2. `git update-ref --stdin` prepares the move, makes both locks, says so, and waits.
//! 3. The locks get their second names, `HEAD.lock.ao` and `branch.lock.ao`; they and the
//!    directory are synced. As long as a second name is there no other file can have that
//!    inode, across a power cut too.
//! 4. git is told to commit: it renames the one lock and removes the other. If this program
//!    ends before, git sees the end of its input, and takes its locks away itself.
//! 5. The second names go, `branch.ao` last.
//!
//! `settle` does 5 for a run that was stopped, once the flock is free, and removes a lock of
//! git's that has our second name. A lock without one stays, whoever left it, and the
//! person is told: also ours, if the power went between 2 and 3. (That it was made before
//! this start of the machine would prove as much, but its time does not tell: the clock may
//! have been wrong then, or may be now.)

use super::*;
use std::io::{BufRead, BufReader, Read, Seek};
use std::process::{Child, ChildStdin, ChildStdout};

/// How long a git that a stopped run left moving the branch is waited for.
pub(super) const WAIT: Duration = Duration::from_secs(10);

fn own(git_dir: &Path) -> PathBuf {
    git_dir.join("branch.ao")
}

/// What HEAD is: the full name of a branch, or `HEAD` itself when it names a commit.
pub(super) fn head_is() -> Result<String, String> {
    let o = git().args(["symbolic-ref", "-q", "HEAD"]).stdin(Stdio::null()).output().map_err(|e| format!("cannot run git: {e}"))?;
    match o.status.code() {
        Some(0) => String::from_utf8(o.stdout).map(|name| name.trim_end_matches('\n').to_string()).map_err(|_| format!("the name of the branch of {ETC} is not UTF-8")),
        Some(1) if o.stderr.is_empty() => Ok("HEAD".to_string()),
        _ => Err(format!("git symbolic-ref: {}", String::from_utf8_lossy(&o.stderr).split_whitespace().collect::<Vec<_>>().join(" "))),
    }
}

/// `head_is`, for a person.
pub(super) fn head_shown(head: &str) -> String {
    match head {
        "HEAD" => "no branch (a detached HEAD)".to_string(),
        name => format!("the branch {}", name.strip_prefix("refs/heads/").unwrap_or(name)),
    }
}

/// The locks git takes to move the branch HEAD names, each with our second name for it.
fn locks(git_dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut locks = vec![(git_dir.join("HEAD.lock"), git_dir.join("HEAD.lock.ao"))];
    if let Some(name) = head_is().ok().filter(|name| name != "HEAD") {
        locks.push((git_dir.join(format!("{name}.lock")), git_dir.join("branch.lock.ao")));
    }
    locks
}

/// The same locks, without our names.
pub(super) fn lock_paths(git_dir: &Path) -> Vec<PathBuf> {
    locks(git_dir).into_iter().map(|(lock, _)| lock).collect()
}

/// Whether both names are there and name one file.
pub(super) fn one_file(a: &Path, b: &Path) -> bool {
    match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

/// Removes a file that may be gone already.
pub(super) fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("cannot remove {}: {e}", path.display())),
        _ => Ok(()),
    }
}

/// Step 5. The flock on `branch.ao` is the caller's, and its git has ended.
fn clear(git_dir: &Path) -> Result<(), String> {
    for (lock, name) in locks(git_dir) {
        if one_file(&lock, &name) {
            remove(&lock)?;
        }
    }
    forget(git_dir)?;
    remove(&own(git_dir))
}

/// The second names go, and nothing else.
fn forget(git_dir: &Path) -> Result<(), String> {
    remove(&git_dir.join("HEAD.lock.ao"))?;
    remove(&git_dir.join("branch.lock.ao"))
}

/// Ends what a run that was stopped left of a move of the branch. The lock of the package
/// operations is held by the caller.
pub(super) fn settle(git_dir: &Path, wait: Duration) -> Result<(), String> {
    let own = own(git_dir);
    if std::fs::symlink_metadata(&own).is_err() {
        // It comes first and goes last: without it the others say nothing.
        return forget(git_dir);
    }
    let _ended = Lock::take(&own, wait, &mut || {}).map_err(|e| match e {
        LockError::Busy => format!("a git command that moves the branch of {ETC} was left running by an operation that was stopped, and does not end: run this again when it has"),
        LockError::Failed(e) => format!("cannot look at what a stopped operation left in {}: {e}", git_dir.display()),
    })?;
    clear(git_dir)
}

/// A move under way.
struct Moving {
    git_dir: PathBuf,
    own: std::fs::File,
    git: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
}

impl Moving {
    /// Steps 1 and 2, up to git's first word.
    fn start(git_dir: &Path, message: &str) -> Result<Moving, String> {
        let path = own(git_dir);
        let failed = |e: std::io::Error| format!("cannot create {}: {e}", path.display());
        let own = std::fs::OpenOptions::new().read(true).append(true).create_new(true).mode(0o600).open(&path).map_err(failed)?;
        own.try_lock().map_err(|e| format!("cannot lock {}: {e}", path.display()))?;
        let git = own.try_clone().and_then(|says| {
            // git would sync each lock when it writes it, and bring it to the disk before it
            // has its second name. `prepare` syncs them, with their names.
            git().args(["-c", "core.fsync=none", "update-ref", "-m", message, "--stdin"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(says).spawn()
        });
        let mut git = git.map_err(|e| {
            let _ = remove(&path);
            format!("cannot run git: {e}")
        })?;
        let (to, from) = (git.stdin.take(), BufReader::new(git.stdout.take().expect("piped")));
        Ok(Moving { git_dir: git_dir.to_path_buf(), own, git, to, from })
    }

    /// Tells git `words`; true when it answers `answer`. An exit status would not do: git
    /// ends with 0 as well when its input ends and it gives up the move.
    fn tell(&mut self, words: &str, answer: &str) -> bool {
        let told = self.to.as_mut().is_some_and(|to| to.write_all(words.as_bytes()).and_then(|()| to.flush()).is_ok());
        told && self.from.by_ref().lines().map_while(Result::ok).any(|line| line == answer)
    }

    /// Steps 2 and 3. `head`: what HEAD has to be (`head_is`).
    fn prepare(&mut self, head: &str, new: &str, old: &str) -> Result<(), String> {
        if !self.tell(&format!("start\nupdate HEAD {new} {old}\nprepare\n"), "prepare: ok") {
            return Err("git did not take the locks of the branch".to_string());
        }
        // The move is that of the branch HEAD named when git took the lock of HEAD, and HEAD
        // cannot change any more while git has that. So what it is now holds up to the move.
        let is = head_is()?;
        if is != head {
            return Err(format!("somebody switched {ETC} from {} to {} while this ran, and this change is not put there", head_shown(head), head_shown(&is)));
        }
        let mut named = vec![self.git_dir.clone()];
        for (lock, name) in locks(&self.git_dir) {
            match std::fs::hard_link(&lock, &name) {
                Ok(()) => named.insert(0, name),
                // Another way of git's to lock: then nothing can be proved ours.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("cannot create {}: {e}", name.display())),
            }
        }
        named.iter().try_for_each(|path| std::fs::File::open(path).and_then(|f| f.sync_all()).map_err(|e| format!("cannot write {}: {e}", path.display())))
    }

    /// Step 4.
    fn commit(&mut self) -> Result<(), String> {
        if self.tell("commit\n", "commit: ok") { Ok(()) } else { Err("git did not move the branch".to_string()) }
    }

    /// Git ends, and gives up a move that was not committed; then step 5. What git said.
    fn end(mut self) -> String {
        drop(self.to.take());
        let _ = self.git.wait();
        let mut said = String::new();
        let _ = self.own.rewind().and_then(|()| self.own.read_to_string(&mut said));
        // What does not go now goes the next time (`settle`).
        let _ = clear(&self.git_dir);
        said.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// Moves the branch `head` (`head_is`) from the commit `old` to `new`, if it still is the
/// one HEAD names, and still ends at `old`: git checks that.
pub(super) fn move_branch(git_dir: &Path, message: &str, head: &str, new: &str, old: &str) -> Result<(), String> {
    settle(git_dir, WAIT)?;
    let mut moving = Moving::start(git_dir, message)?;
    let done = moving.prepare(head, new, old).and_then(|()| moving.commit());
    let said = moving.end();
    done.or_else(|why| {
        // Git may have ended after it moved the branch and before it said so.
        let moved = git_out(&["rev-parse", "--verify", &format!("{head}^{{commit}}")]).is_ok_and(|id| String::from_utf8_lossy(&id).trim() == new);
        if let Some(held) = lock_paths(git_dir).iter().find(|l| !moved && std::fs::symlink_metadata(l).is_ok()) {
            return Err(git_lock_held(held));
        }
        if moved { Ok(()) } else { Err(if said.is_empty() { why } else { format!("git update-ref: {said}") }) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // They wait for the flock: a test next to these that starts a program has, for a moment,
    // a copy of every open file of this process.
    /// A repository with two commits, its branch at the first.
    struct Repo {
        _dir: Dir,
        git: PathBuf,
        old: String,
        new: String,
    }

    fn head() -> String {
        String::from_utf8(git_out(&["rev-parse", "HEAD"]).unwrap()).unwrap().trim().to_string()
    }

    impl Repo {
        fn make(test: &'static str) -> Option<Repo> {
            let dir = Dir(std::env::temp_dir().join(format!("rang-{test}-{}", std::process::id())));
            let etc = dir.0.join("etc");
            std::fs::create_dir_all(&etc).unwrap();
            TEST_REPO.with(|r| *r.borrow_mut() = Some(etc.clone()));
            if git_out(&["init", "-q", "-b", "main"]).is_err() {
                let _ = writeln!(std::io::stderr(), "branch test {test}: SKIPPED, no git to make a scratch repository with");
                return None;
            }
            let commit = |message: &str| {
                git_out(&["-c", "user.name=test", "-c", "user.email=test.invalid", "commit", "-q", "--allow-empty", "-m", message]).unwrap();
                head()
            };
            let (old, new) = (commit("one"), commit("two"));
            git_out(&["update-ref", "HEAD", &old]).unwrap();
            Some(Repo { _dir: dir, git: etc.join(".git"), old, new })
        }
        fn head_lock(&self) -> PathBuf {
            self.git.join("HEAD.lock")
        }
        fn branch_lock(&self) -> PathBuf {
            self.git.join("refs/heads/main.lock")
        }
        fn moves(&self) -> Result<(), String> {
            move_branch(&self.git, "commit: two", &head_is().unwrap(), &self.new, &self.old)
        }
        /// Nothing of ours or of git's is left, and the branch moves.
        fn free(&self) {
            assert_eq!(head(), self.old);
            self.moves().unwrap();
            assert_eq!(head(), self.new);
            let left: Vec<String> = std::fs::read_dir(&self.git).unwrap().flatten().map(|f| f.file_name().into_string().unwrap()).filter(|n| n.ends_with(".ao") || n.ends_with(".lock")).collect();
            assert!(left.is_empty() && !self.branch_lock().exists(), "{left:?}");
        }
        /// Our git is killed with both locks in its hands, and so are we.
        fn killed(&self, named: bool) {
            let mut m = Moving::start(&self.git, "commit: two").unwrap();
            if named {
                m.prepare("refs/heads/main", &self.new, &self.old).unwrap();
            } else {
                assert!(m.tell(&format!("start\nupdate HEAD {} {}\nprepare\n", self.new, self.old), "prepare: ok"));
            }
            m.git.kill().unwrap();
            m.git.wait().unwrap();
            assert!(self.head_lock().exists() && self.branch_lock().exists());
        }
    }

    #[test]
    fn the_branch_moves_and_nothing_is_left() {
        let Some(r) = Repo::make("branch-moves") else { return };
        r.free();
        let log = String::from_utf8(git_out(&["reflog", "-1", "--format=%gs"]).unwrap()).unwrap();
        assert_eq!(log.trim(), "commit: two");
        // with its name in packed-refs only
        git_out(&["update-ref", "HEAD", &r.old]).unwrap();
        git_out(&["pack-refs", "--all"]).unwrap();
        r.free();
        // somebody else committed: git says no, and nothing of ours stays
        git_out(&["-c", "user.name=test", "-c", "user.email=test.invalid", "commit", "-q", "--allow-empty", "-m", "theirs"]).unwrap();
        assert!(r.moves().unwrap_err().starts_with("git update-ref: "));
        assert!(!r.head_lock().exists() && !r.branch_lock().exists() && !own(&r.git).exists());
        // no branch at all
        git_out(&["update-ref", "--no-deref", "HEAD", &r.old]).unwrap();
        git_out(&["checkout", "-q", "--detach", &r.old]).unwrap();
        r.free();
    }

    // Another branch at the very same commit, or none: git's own check of the commit passes.
    #[test]
    fn only_the_branch_that_was_meant_moves() {
        let Some(r) = Repo::make("branch-meant") else { return };
        git_out(&["branch", "other"]).unwrap();
        let end = |name: &str| String::from_utf8(git_out(&["rev-parse", name]).unwrap()).unwrap().trim().to_string();
        let to = |head: &str| match head {
            "HEAD" => git_out(&["update-ref", "--no-deref", "HEAD", &r.old]).unwrap(),
            name => git_out(&["symbolic-ref", "HEAD", name]).unwrap(),
        };
        let (main, other, none) = ("refs/heads/main", "refs/heads/other", "HEAD");
        for (meant, is, said) in [
            (main, other, "from the branch main to the branch other"),
            (main, none, "from the branch main to no branch (a detached HEAD)"),
            (none, main, "from no branch (a detached HEAD) to the branch main"),
        ] {
            to(is);
            let e = move_branch(&r.git, "commit: two", meant, &r.new, &r.old).unwrap_err();
            assert!(e.contains(said), "{e}");
            assert_eq!([end(main), end(other), head(), head_is().unwrap()], [&r.old, &r.old, &r.old, is]);
            // nobody's locks are left, and there it moves when it is meant
            r.free();
            to(is);
            git_out(&["update-ref", "HEAD", &r.old]).unwrap();
        }
        // switched when git has its locks: it cannot be
        to(main);
        let mut m = Moving::start(&r.git, "commit: two").unwrap();
        m.prepare(main, &r.new, &r.old).unwrap();
        assert!(git_out(&["symbolic-ref", "HEAD", other]).unwrap_err().contains("HEAD.lock"));
        m.commit().unwrap();
        m.end();
        assert_eq!([end(main), end(other)], [r.new.clone(), r.old.clone()]);
    }

    #[test]
    fn the_locks_of_a_killed_git_of_ours_go() {
        let Some(r) = Repo::make("branch-killed") else { return };
        r.killed(true);
        settle(&r.git, WAIT).unwrap();
        r.free();
    }

    #[test]
    fn a_git_of_ours_that_still_runs_is_waited_for() {
        let Some(r) = Repo::make("branch-runs") else { return };
        let mut m = Moving::start(&r.git, "commit: two").unwrap();
        m.prepare("refs/heads/main", &r.new, &r.old).unwrap();
        // this program is gone, and its git has not seen that yet
        let Moving { own, mut git, to, .. } = m;
        drop(own);
        assert!(settle(&r.git, Duration::from_millis(150)).unwrap_err().contains("left running"));
        assert!(r.head_lock().exists() && r.branch_lock().exists());
        drop(to);
        settle(&r.git, WAIT).unwrap();
        git.wait().unwrap();
        r.free();
    }

    // Empty or with our own commit in it, of a program with whatever name, that lives or not:
    // what has not our second name is not ours, also when a move of ours was stopped.
    #[test]
    fn a_lock_that_is_not_proved_ours_stays() {
        let Some(r) = Repo::make("branch-others") else { return };
        let ours = format!("{}\n", r.new);
        let (head_lock, branch_lock) = (r.head_lock(), r.branch_lock());
        for (stopped, theirs) in [(false, vec![(&head_lock, ""), (&branch_lock, "")]), (true, vec![(&head_lock, ""), (&branch_lock, "")]), (true, vec![(&head_lock, "")]), (true, vec![(&branch_lock, "")]), (true, vec![(&head_lock, ""), (&branch_lock, ours.as_str())])] {
            if stopped {
                // ours are taken away by hand, and somebody takes locks
                r.killed(true);
                std::fs::remove_file(&head_lock).unwrap();
                std::fs::remove_file(&branch_lock).unwrap();
            }
            for (lock, text) in &theirs {
                std::fs::write(lock, text).unwrap();
            }
            settle(&r.git, WAIT).unwrap();
            assert_eq!(r.moves().unwrap_err(), git_lock_held(theirs[0].0));
            assert_eq!(git_lock_in_the_way(), Some(git_lock_held(theirs[0].0)));
            for (lock, text) in &theirs {
                assert_eq!(&std::fs::read_to_string(lock).unwrap(), text);
            }
            // their owner ends as it wanted to
            for (lock, _) in &theirs {
                std::fs::rename(lock, r.git.join("theirs")).unwrap();
            }
            assert_eq!(head(), r.old);
        }
        // ours too, when it was stopped before they had their second names
        r.killed(false);
        settle(&r.git, WAIT).unwrap();
        assert!(head_lock.exists() && branch_lock.exists());
        std::fs::remove_file(&head_lock).unwrap();
        std::fs::remove_file(&branch_lock).unwrap();
        r.free();
    }
}
