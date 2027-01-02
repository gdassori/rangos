//! Git's index after an operation that was stopped while it recorded its change (finding
//! F94). `publish` holds git's index lock, moves the branch, then renames the lock file over
//! the index. Killed in between, it left the lock, and an index without the last commit,
//! which reads as if somebody had staged the way back.
//!
//! The next operation puts that right before it does anything else, under the lock of the
//! package operations, so that no other one is at work. What it touches has to be its own:
//! - git's lock file is this program's exactly when it is the same file, by its inode, as
//!   `index.ao` next to it. `IndexLock` makes `index.ao` first and links the lock to it; as
//!   long as that link is there no other file can have its inode. A lock of any other git
//!   command, running or stopped, is a file of its own: it is never touched here;
//! - while that lock is there no git command writes the index, so the index is the one the
//!   operation found, with whatever somebody had staged in it, and that is in `index.ao` too;
//! - `index.ao.note` says which branch was to move, and between which two commits. It is
//!   written when `index.ao` is complete and on the disk, before the branch moves. When HEAD
//!   names another branch now, even one that ends at the same commit, nothing is completed;
//! - the git command that moves the branch may outlive this program for a moment. It is
//!   waited for, and what is left of its own locks goes, before all of this
//!   (`branch::settle`: the same rule, a lock is ours if it is the same file as our name).
//!   One that was preparing an index may outlive it too: it has a file with a name of its
//!   own (`one_time`), and does no harm.
//!
//! With the note there and the branch not moved yet, the branch is moved now: the change was
//! made, and only its record is missing.
//!
//! Where that does not tell, nothing is touched, and the message says what to type.
use super::branch::{move_branch, one_file, remove};
use super::*;

/// What `IndexLock` keeps next to git's index, by its git directory.
pub(super) fn own(git_dir: &Path) -> PathBuf {
    git_dir.join("index.ao")
}
pub(super) fn note(git_dir: &Path) -> PathBuf {
    git_dir.join("index.ao.note")
}

/// The note: what HEAD was (`branch::head_is`), the last commit before, and the one the
/// branch was to move to.
pub(super) fn encode(head: &str, old: &str, new: &str) -> String {
    format!("on {head}\nfrom {old}\nto {new}\n")
}

fn decode(note: &str) -> Option<(String, String, String)> {
    let id = |s: &str| s.len() >= 40 && s.bytes().all(|c| c.is_ascii_hexdigit());
    let (head, commits) = note.strip_prefix("on ")?.strip_suffix('\n')?.split_once("\nfrom ")?;
    let (old, new) = commits.split_once("\nto ")?;
    let named = head == "HEAD" || head.starts_with("refs/");
    (named && id(old) && id(new)).then(|| (head.to_string(), old.to_string(), new.to_string()))
}

/// Takes away what `IndexLock` keeps. git's lock, if it is ours, goes first and `index.ao`,
/// which tells that it is, last: stopped anywhere in between, this can be done again.
pub(super) fn clear(git_dir: &Path) -> Result<(), String> {
    let lock = git_dir.join("index.lock");
    if one_file(&lock, &own(git_dir)) {
        remove(&lock)?;
    }
    remove(&note(git_dir))?;
    remove(&git_dir.join(".index.ao.note.ao-tmp"))?; // `write_atomic`, stopped
    sweep(git_dir, PENDING);
    remove(&own(git_dir))
}

/// The paths the commit `new` changed whose index entry is still that of `old`.
fn behind(old: &str, new: &str) -> Result<Vec<Vec<u8>>, String> {
    let was = tree_entries(&git_out(&["ls-tree", "-r", "-z", old])?);
    let will = tree_entries(&git_out(&["ls-tree", "-r", "-z", new])?);
    let is = index_entries(&git_out(&["ls-files", "-s", "-z"])?);
    let paths: BTreeSet<&Vec<u8>> = was.keys().chain(will.keys()).collect();
    Ok(paths.into_iter().filter(|p| was.get(*p) != will.get(*p) && is.get(*p) == was.get(*p)).cloned().collect())
}

/// Ends what an operation that was stopped had begun with git's index: see above. The lock
/// of the package operations is held by the caller, and nothing was changed yet. What was
/// done is said, in the name of `who`; an error is one line that says what to type.
pub(super) fn settle(who: &str, io: &mut Io) -> Result<(), String> {
    if !repo_dir().join(".git").is_dir() {
        return Ok(());
    }
    // A repository that cannot be read is not this function's to report: each operation
    // looks at it next, and says what that means for it.
    let Ok(git_dir) = git_dir() else { return Ok(()) };
    sweep(&run_dir(), COMMIT_INDEX);
    let last = || git_out(&["rev-parse", "--verify", "HEAD"]).ok();
    let was = last();
    let done = settle_in(&git_dir, branch::WAIT);
    if let Some(done) = done.map_err(|e| format!("{who}: {e}; {}", if last() == was { "nothing was changed" } else { "the commit itself is made" }))? {
        io.say(&format!("{who}: {done}"));
    }
    Ok(())
}

/// For who only asks and does not hold the lock of the package operations (`to_commit`): an
/// operation is at work on git's index, or was stopped there. Nothing is touched, and what git
/// says of `/etc` until then is not what it will be.
pub(super) fn standing() -> Result<(), String> {
    match git_dir() {
        Ok(git_dir) if std::fs::symlink_metadata(own(&git_dir)).is_ok() => {
            Err(format!("an operation is recording its change in {ETC}, or was stopped while it did: when none is running, rang apply completes that record; then ask again"))
        }
        _ => Ok(()),
    }
}

fn settle_in(git_dir: &Path, wait: Duration) -> Result<Option<String>, String> {
    let (own, note, lock, index) = (own(git_dir), note(git_dir), git_dir.join("index.lock"), git_dir.join("index"));
    branch::settle(git_dir, wait)?;
    if std::fs::symlink_metadata(&own).is_err() {
        // The note goes before that file and comes after it: alone it says nothing.
        sweep(git_dir, PENDING);
        return remove(&note).map(|()| None);
    }
    let locked = one_file(&lock, &own);
    let text = match std::fs::read_to_string(&note) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Stopped before it was ready to move the branch: the index is as it was.
            clear(git_dir)?;
            return Ok(locked.then(|| format!("an operation was stopped before its change was recorded in {ETC}; its lock on git's index is taken away now (rang diff says whether anything differs)")));
        }
        Err(e) => return Err(format!("cannot read {}: {e}", note.display())),
    };
    let by_hand = format!("As root, look at git -C {ETC} log and git -C {ETC} status, then: rm -f {} {}", note.display(), if locked { lock.display().to_string() } else { String::new() });
    let by_hand = by_hand.trim_end();
    let (on, old, new) = decode(&text).ok_or_else(|| format!("{} is malformed. {by_hand}", note.display()))?;
    let Ok(head) = git_out(&["rev-parse", "--verify", "HEAD^{commit}"]) else { return Ok(None) };
    let head = String::from_utf8_lossy(&head).trim().to_string();
    let Ok(is) = branch::head_is() else { return Ok(None) };
    let commit = || git_out(&["log", "-1", "--format=%h (%s)", &new]).map_or_else(|_| new[..7].to_string(), |o| String::from_utf8_lossy(&o).trim().chars().filter(|c| !c.is_control()).collect());

    if locked {
        if is != on {
            // The index has been as it was then, so going back is safe.
            let back = if on == "HEAD" { format!("update-ref --no-deref HEAD {old}") } else { format!("symbolic-ref HEAD {}", word(&on)) };
            return Err(format!(
                "an operation was stopped while it recorded its change in {ETC} on {}, and {ETC} is on {} now: that record is not made there. To have it made where it belongs, as root: git -C {ETC} {back}, and run this again. Or do without it. {by_hand}",
                branch::head_shown(&on),
                branch::head_shown(&is)
            ));
        }
        if head != new && head != old {
            return Err(format!(
                "an operation was stopped while it recorded its change in {ETC}, and the last commit is neither the one before nor the one it made: whether git's index is right cannot be told. {by_hand}"
            ));
        }
        // It holds what the index held, and the commit: it has only to take its place.
        git_index_io(Some(&own), &["ls-files", "-s", "-z"], b"").map_err(|e| format!("the index that an operation prepared before it was stopped cannot be read ({e}). {by_hand}; then, to make the index what the last commit is: git -C {ETC} reset"))?;
        if head == old {
            // Everything was ready, and git's index lock has been ours since: the branch
            // goes where it was to go. Until then what was done would be left unrecorded.
            let subject = git_out(&["log", "-1", "--format=%s", &new])?;
            move_branch(git_dir, &format!("commit: {}", String::from_utf8_lossy(&subject).trim()), &on, &new, &old).map_err(|e| format!("cannot record in {ETC} what a stopped operation did: {e}"))?;
        }
        // That took a while: somebody may have removed our lock, and the one there be another's.
        if !one_file(&lock, &own) {
            return Err(format!("the lock of a stopped operation on git's index, {}, was removed while its record was being completed: run this again", lock.display()));
        }
        std::fs::rename(&lock, &index).map_err(|e| format!("cannot rename {} to {}: {e}", lock.display(), index.display()))?;
        let _ = std::fs::File::open(git_dir).and_then(|d| d.sync_all());
        clear(git_dir)?;
        return Ok(Some(format!("an operation was stopped while it recorded its change in {ETC} as {}; that record is complete now", commit())));
    }
    // The lock is gone: it became the index, or somebody removed it. In the second case git
    // commands have been free to change the index since, and whose entries these are cannot
    // be told any more. (With another last commit there is nothing to tell: the branch had
    // not moved, or somebody has committed since.)
    if head == new && !one_file(&index, &own) {
        let behind = behind(&old, &new)?;
        if !behind.is_empty() {
            let paths: Vec<String> = behind.iter().map(|p| shell_word(p)).collect();
            return Err(format!(
                "an operation was stopped while it recorded its change in {ETC} as {}, its lock on git's index was removed, and the index has the files of before: git shows that as staged changes. If nobody staged them, as root: git --literal-pathspecs -C {ETC} restore --staged -- {}",
                commit(),
                paths.join(" ")
            ));
        }
    }
    clear(git_dir).map(|()| None)
}

/// A path below `/etc` as a word to type in a shell; what cannot be printed is replaced.
fn shell_word(path: &[u8]) -> String {
    word(&format!("{ETC}/{}", String::from_utf8_lossy(path)))
}

fn word(word: &str) -> String {
    let word: String = word.chars().map(|c| if c.is_control() { '?' } else { c }).collect();
    if word.bytes().all(|c| c.is_ascii_alphanumeric() || b"/._-+@:,%=".contains(&c)) {
        word
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Repo;
    use super::*;

    // An operation that takes shells from the last commit to another one, with a change of
    // somebody's staged in motd; stopped where the test says. Returns the two commits.
    struct Stopped {
        repo: Repo,
        old: String,
        new: String,
        before: Vec<u8>,
    }
    #[derive(Clone, Copy, PartialEq)]
    enum At {
        Locked,
        Ready,
        Moved,
        Renamed,
    }
    fn stopped(test: &'static str, at: At) -> Option<Stopped> {
        Repo::new(test).map(|repo| stopped_in(repo, at))
    }
    fn stopped_in(repo: Repo, at: At) -> Stopped {
        repo.write("motd", b"theirs\n");
        git_out(&["add", "motd"]).unwrap();
        repo.write("shells", b"/bin/sh\n/bin/ksh\n");
        let (old, new, _) = repo.build(&repo.hold(&["shells"]), "busybox\n", "# world: busybox\n", "add: ksh");
        let before = repo.index();
        let git_dir = repo.at(".git");
        let mut lock = IndexLock::take(&git_dir).unwrap();
        if at != At::Locked {
            // What `publish` prepares: the index of before, with the commit's paths.
            let made = repo.at(".git/made");
            std::fs::write(&made, &before).unwrap();
            let changed = git_out(&["diff-tree", "-r", "--no-commit-id", "--name-only", &old, &new]).unwrap();
            for path in String::from_utf8(changed).unwrap().lines() {
                let entry = &tree_entries(&git_out(&["ls-tree", "-r", "-z", &new]).unwrap())[path.as_bytes()];
                git_index_io(Some(&made), &["update-index", "--add", "-z", "--index-info"], &index_record(&entry.0, &entry.1, path.as_bytes())).unwrap();
            }
            lock.fill(&std::fs::read(&made).unwrap(), None, &branch::head_is().unwrap(), &old, &new).unwrap();
            std::fs::remove_file(&made).unwrap();
        }
        if matches!(at, At::Moved | At::Renamed) {
            move_branch(&git_dir, "commit: add: ksh", &branch::head_is().unwrap(), &new, &old).unwrap();
        }
        if at == At::Renamed {
            lock.becomes(&git_dir.join("index")).unwrap();
        }
        // Killed: nothing is cleaned up.
        std::mem::forget(lock);
        Stopped { repo, old, new, before }
    }
    impl Stopped {
        // It waits: a test next to this one that starts a program has, for a moment, a copy
        // of every open file of this process.
        fn settle(&self) -> Result<Option<String>, String> {
            settle_in(&self.repo.at(".git"), Duration::from_secs(5))
        }
        fn status(&self) -> String {
            self.repo.text(&["--no-optional-locks", "status", "--porcelain", "--untracked-files=all"])
        }
        // Of the commit nothing is staged, and what somebody had staged still is.
        fn complete(self) {
            assert_eq!(self.repo.head(), self.new);
            assert_eq!(self.repo.text(&["diff", "--cached", "--name-only"]), "motd\n");
            self.repo.nothing_left();
            assert_eq!(self.settle(), Ok(None));
            self.repo.ran();
        }
        // Refused, with these words to type, and nothing is touched.
        fn elsewhere(&self, end: &str, words: &str) {
            let state = || (self.repo.text(&["show-ref", "--head"]), self.repo.text(&["rev-parse", "--symbolic-full-name", "HEAD"]), self.repo.index(), self.repo.index_files());
            let was = state();
            let e = self.settle().unwrap_err();
            assert!(e.contains(words) && e.contains("rm -f ") && e.ends_with("index.lock"), "{e}");
            assert_eq!(state(), was);
            assert_eq!(self.repo.head(), end);
        }
        fn untouched(self) {
            assert_eq!(self.repo.head(), self.old);
            assert_eq!(self.repo.index(), self.before);
            self.repo.nothing_left();
            self.repo.ran();
        }
    }

    #[test]
    fn stopped_before_the_record_was_ready_the_lock_goes_and_the_index_is_untouched() {
        let Some(s) = stopped("stopped_before_the_record_was_ready", At::Locked) else { return };
        assert!(s.repo.at(".git/index.lock").exists());
        let said = s.settle().unwrap().unwrap();
        assert!(said.contains("stopped before its change was recorded"), "{said}");
        s.untouched();
    }

    #[test]
    fn stopped_when_the_record_was_ready_the_branch_moves_and_the_index_follows() {
        let Some(s) = stopped("stopped_when_the_record_was_ready", At::Ready) else { return };
        let said = s.settle().unwrap().unwrap();
        assert!(said.contains("(add: ksh); that record is complete now"), "{said}");
        assert_eq!(s.repo.text(&["log", "-1", "-g", "--format=%gs"]), "commit: add: ksh\n");
        s.complete();
    }

    #[test]
    fn a_lock_somebody_removed_before_the_branch_moved_is_no_trouble() {
        let Some(s) = stopped("a_lock_somebody_removed", At::Ready) else { return };
        std::fs::remove_file(s.repo.at(".git/index.lock")).unwrap();
        assert_eq!(s.settle(), Ok(None));
        s.untouched();
    }

    #[test]
    fn stopped_after_the_branch_moved_the_index_follows() {
        let Some(s) = stopped("stopped_after_the_branch_moved", At::Moved) else { return };
        // F94: this is what the next operation found.
        assert!(s.status().contains("MM shells\n"), "{}", s.status());
        let said = s.settle().unwrap().unwrap();
        assert!(said.contains("(add: ksh); that record is complete now"), "{said}");
        s.complete();
    }

    #[test]
    fn who_only_asks_is_told_and_touches_nothing() {
        for at in [At::Locked, At::Ready, At::Moved] {
            let Some(s) = stopped("who_only_asks", at) else { return };
            let state = || (s.repo.head(), s.repo.index(), s.repo.index_files());
            let was = state();
            assert!(to_commit().unwrap_err().contains("rang apply completes that record"));
            assert_eq!(state(), was);
            s.settle().unwrap();
            assert_eq!(standing(), Ok(()));
            s.repo.ran();
        }
    }

    #[test]
    fn stopped_after_the_rename_nothing_is_said() {
        let Some(s) = stopped("stopped_after_the_rename", At::Renamed) else { return };
        assert_eq!(s.settle(), Ok(None));
        s.complete();
    }

    #[test]
    fn a_git_that_still_moves_the_branch_is_waited_for() {
        let Some(s) = stopped("a_git_that_still_moves_the_branch", At::Ready) else { return };
        // (What it holds, and what it is told: the tests of `branch`.)
        let file = std::fs::File::create(s.repo.at(".git/branch.ao")).unwrap();
        file.try_lock().unwrap();
        let e = settle_in(&s.repo.at(".git"), Duration::ZERO).unwrap_err();
        assert!(e.contains("was left running"), "{e}");
        assert!(s.repo.at(".git/index.lock").exists());
        drop(file);
        s.settle().unwrap().unwrap();
        s.complete();
    }

    #[test]
    fn the_lock_of_another_git_is_never_touched() {
        for at in [At::Locked, At::Ready, At::Moved, At::Renamed] {
            let Some(s) = stopped("the_lock_of_another_git", at) else { return };
            let lock = s.repo.at(".git/index.lock");
            // Somebody removed ours, and a git command of theirs is at work. Even with the
            // very bytes of ours it is not ours.
            let ours = std::fs::read(s.repo.at(".git/index.ao")).unwrap();
            let _ = std::fs::remove_file(&lock);
            std::fs::write(&lock, &ours).unwrap();
            let index = s.repo.index();
            let settled = s.settle();
            assert_eq!(settled.is_err(), at == At::Moved, "{settled:?}");
            assert_eq!(std::fs::read(&lock).unwrap(), ours);
            assert_eq!(s.repo.index(), index);
        }
        // Without anything of ours it is not even looked at.
        let Some(repo) = Repo::new("the_lock_of_another_git_alone") else { return };
        repo.write(".git/index.lock", b"");
        assert_eq!(settle_in(&repo.at(".git"), Duration::ZERO), Ok(None));
        assert!(repo.at(".git/index.lock").exists());
        repo.ran();
    }

    #[test]
    fn staged_work_after_our_lock_was_removed_is_left_and_the_way_out_is_said() {
        let Some(s) = stopped("staged_work_after_our_lock_was_removed", At::Moved) else { return };
        std::fs::remove_file(s.repo.at(".git/index.lock")).unwrap();
        s.repo.write("old.conf", b"staged meanwhile\n");
        git_out(&["add", "old.conf"]).unwrap();
        let index = s.repo.index();
        for _ in 0..2 {
            let e = s.settle().unwrap_err();
            assert!(e.ends_with("If nobody staged them, as root: git --literal-pathspecs -C /etc restore --staged -- /etc/apk/world.lock /etc/shells"), "{e}");
            assert_eq!(s.repo.index(), index);
        }
        // What the message says to type.
        git_out(&["restore", "--staged", "--", "apk/world.lock", "shells"]).unwrap();
        assert_eq!(s.settle(), Ok(None));
        assert_eq!(s.repo.text(&["diff", "--cached", "--name-only"]), "motd\nold.conf\n");
        s.repo.nothing_left();
        s.repo.ran();
    }

    #[test]
    fn a_branch_that_went_elsewhere_is_not_guessed_about() {
        let Some(s) = stopped("a_branch_that_went_elsewhere", At::Moved) else { return };
        let tree = format!("{}^{{tree}}", s.old);
        let other = s.repo.text(&["commit-tree", &tree, "-p", &s.new, "-m", "by hand"]);
        git_out(&["update-ref", "HEAD", other.trim()]).unwrap();
        let e = s.settle().unwrap_err();
        assert!(e.contains("cannot be told") && e.contains("rm -f ") && e.contains("index.ao.note") && e.ends_with("index.lock"), "{e}");
        assert_eq!(s.repo.index(), s.before);
        // What the message says to type.
        std::fs::remove_file(s.repo.at(".git/index.ao.note")).unwrap();
        std::fs::remove_file(s.repo.at(".git/index.lock")).unwrap();
        assert_eq!(s.settle(), Ok(None));
        s.repo.nothing_left();
        s.repo.ran();
    }

    // HEAD names another branch than the operation was to move, or none, at the very commit
    // it was to move from or to.
    #[test]
    fn another_branch_at_the_same_commit_is_not_the_one_that_was_to_move() {
        for at in [At::Ready, At::Moved] {
            for detached in [false, true] {
                let Some(s) = stopped("another_branch_at_the_same_commit", at) else { return };
                let end = s.repo.head();
                if detached {
                    git_out(&["update-ref", "--no-deref", "HEAD", &end]).unwrap();
                } else {
                    git_out(&["update-ref", "refs/heads/it's", &end]).unwrap();
                    // git does this while its index lock is there.
                    git_out(&["symbolic-ref", "HEAD", "refs/heads/it's"]).unwrap();
                }
                s.elsewhere(&end, "git -C /etc symbolic-ref HEAD refs/heads/main, and run this again.");
                git_out(&["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
                assert!(s.settle().unwrap().unwrap().contains("that record is complete now"));
                assert_eq!(s.repo.text(&["symbolic-ref", "HEAD"]), "refs/heads/main\n");
                s.complete();
            }
        }
    }

    #[test]
    fn a_branch_at_the_commit_a_detached_head_was_at_does_not_move() {
        let Some(repo) = Repo::new("a_branch_at_the_commit_a_detached_head_was_at") else { return };
        let old = repo.head();
        git_out(&["checkout", "-q", "--detach"]).unwrap();
        let s = stopped_in(repo, At::Ready);
        git_out(&["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
        s.elsewhere(&old, &format!("git -C /etc update-ref --no-deref HEAD {old}, and run this again."));
        git_out(&["update-ref", "--no-deref", "HEAD", &old]).unwrap();
        assert!(s.settle().unwrap().unwrap().contains("that record is complete now"));
        assert_eq!(s.repo.text(&["rev-parse", "refs/heads/main"]).trim(), old);
        s.complete();
    }

    // A git that prepares an index holds its lock and waits for its input when we are killed.
    // It goes on when the next operation is at the same step.
    #[test]
    fn a_git_that_goes_on_late_does_not_write_the_file_of_the_next_operation() {
        let Some(s) = stopped("a_git_that_goes_on_late", At::Locked) else { return };
        let git_dir = s.repo.at(".git");
        let prepares = || {
            let pending = Pending::new(&git_dir).unwrap();
            std::fs::copy(git_dir.join("index"), &pending.0).unwrap();
            let child = git().env("GIT_INDEX_FILE", &pending.0).args(["update-index", "--add", "-z", "--index-info"]).stdin(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
            let lock = PathBuf::from(format!("{}.lock", pending.0.display()));
            for _ in 0..500 {
                if lock.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(lock.exists());
            (pending, child, lock)
        };
        let ends = |mut child: std::process::Child, path: &str| {
            let oid = s.repo.text(&["rev-parse", ":motd"]);
            child.stdin.take().unwrap().write_all(&index_record("100644", oid.trim(), path.as_bytes())).unwrap();
            child.wait().unwrap().success()
        };
        let (killed, late, _) = prepares();
        std::mem::forget(killed);
        s.settle().unwrap().unwrap();
        assert_eq!(s.repo.index_files(), ["index"]);

        let next = IndexLock::take(&git_dir).unwrap();
        let (pending, child, lock) = prepares();
        let (before, inode) = (std::fs::read(&pending.0).unwrap(), std::fs::metadata(&lock).unwrap().ino());
        let _ = ends(late, "late.conf");
        assert_eq!(std::fs::metadata(&lock).unwrap().ino(), inode);
        assert_eq!(std::fs::read(&pending.0).unwrap(), before);
        assert!(ends(child, "next.conf"));
        let has = index_entries(&git_index_io(Some(&pending.0), &["ls-files", "-s", "-z"], b"").unwrap());
        assert!(has.contains_key(b"next.conf".as_slice()) && !has.contains_key(b"late.conf".as_slice()) && has.contains_key(b"shells".as_slice()));
        drop((pending, next));
        s.untouched();
    }

    #[test]
    fn the_names_for_one_time_and_their_end() {
        let Some(repo) = Repo::new("the_names_for_one_time") else { return };
        let (a, b) = (one_time(PENDING).unwrap(), one_time(PENDING).unwrap());
        assert_ne!(a, b);
        // Those, git's locks on them, and the name this program gave before.
        for name in [&a, &format!("{b}.lock"), "index.pending", "index.pending.lock", "index.pendingx", "index.theirs"] {
            repo.write(&format!(".git/{name}"), b"");
        }
        assert_eq!(settle_in(&repo.at(".git"), Duration::ZERO), Ok(None));
        assert_eq!(repo.index_files(), ["index", "index.pendingx", "index.theirs"]);
        repo.ran();
    }

    #[test]
    fn the_note_and_the_words_to_type() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        for head in ["HEAD", "refs/heads/main", "refs/heads/a'b$(x)"] {
            assert_eq!(decode(&encode(head, &a, &b)), Some((head.to_string(), a.clone(), b.clone())));
        }
        for bad in ["", "on HEAD\nfrom a\nto b\n", &encode("main", &a, &b), &encode("HEAD", &a, &b)[8..], &encode("HEAD", &a, &b)[..90]] {
            assert_eq!(decode(bad), None, "{bad}");
        }
        assert_eq!(shell_word(b"apk/world"), "/etc/apk/world");
        assert_eq!(shell_word(b"it's a\n$(x)"), "'/etc/it'\\''s a?$(x)'");
    }
}
