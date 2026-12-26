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
//! - `index.ao.note` says between which two commits the branch was to move. It is written
//!   when `index.ao` is complete and on the disk, before the branch moves;
//! - the git command that moves the branch may outlive this program for a moment. It holds
//!   `index.ao` open, with the flock on it, and is waited for.
//!
//! With the note there and the branch not moved yet, the branch is moved now: the change was
//! made, and only its record is missing.
//!
//! Where that does not tell, nothing is touched, and the message says what to type.
use super::*;

/// What `IndexLock` keeps next to git's index, by its git directory.
pub(super) fn own(git_dir: &Path) -> PathBuf {
    git_dir.join("index.ao")
}
pub(super) fn note(git_dir: &Path) -> PathBuf {
    git_dir.join("index.ao.note")
}

/// Whether two paths are one file. False when either is missing.
fn one_file(a: &Path, b: &Path) -> bool {
    match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

/// The note: the last commit before, and the one the branch was to move to.
pub(super) fn encode(old: &str, new: &str) -> String {
    format!("from {old}\nto {new}\n")
}

fn decode(note: &str) -> Option<(String, String)> {
    let id = |s: &str| s.len() >= 40 && s.bytes().all(|c| c.is_ascii_hexdigit());
    let (old, new) = note.strip_prefix("from ")?.strip_suffix('\n')?.split_once("\nto ")?;
    (id(old) && id(new)).then(|| (old.to_string(), new.to_string()))
}

/// Removes a file that may be gone already.
pub(super) fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("cannot remove {}: {e}", path.display())),
        _ => Ok(()),
    }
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
    Pending(git_dir.join("index.pending")).clear();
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
/// done is said; an error is one line that says what to type.
pub(super) fn settle(io: &mut Io) -> Result<(), String> {
    if !repo_dir().join(".git").is_dir() {
        return Ok(());
    }
    // A repository that cannot be read is not this function's to report: each operation
    // looks at it next, and says what that means for it.
    let Ok(git_dir) = git_dir() else { return Ok(()) };
    if let Some(done) = settle_in(&git_dir, Duration::from_secs(10)).map_err(|e| format!("ao: {e}; nothing was changed"))? {
        io.say(&format!("ao: {done}"));
    }
    Ok(())
}

fn settle_in(git_dir: &Path, wait: Duration) -> Result<Option<String>, String> {
    let (own, note, lock, index) = (own(git_dir), note(git_dir), git_dir.join("index.lock"), git_dir.join("index"));
    if std::fs::symlink_metadata(&own).is_err() {
        // The note goes before that file and comes after it: alone it says nothing.
        return remove(&note).map(|()| None);
    }
    // Free once the git command that moves the branch has ended, if it was left running.
    let ended = Lock::take(&own, wait, &mut || {}).map_err(|e| match e {
        LockError::Busy => format!("a git command that moves the branch of {ETC} was left running by an operation that was stopped, and does not end: run this again when it has"),
        LockError::Failed(e) => format!("cannot look at what a stopped operation left in {}: {e}", git_dir.display()),
    })?;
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
    let (old, new) = decode(&text).ok_or_else(|| format!("{} is malformed. {by_hand}", note.display()))?;
    let Ok(head) = git_out(&["rev-parse", "--verify", "HEAD^{commit}"]) else { return Ok(None) };
    let head = String::from_utf8_lossy(&head).trim().to_string();
    free_the_branch(git_dir, &new)?;
    let commit = || git_out(&["log", "-1", "--format=%h (%s)", &new]).map_or_else(|_| new[..7].to_string(), |o| String::from_utf8_lossy(&o).trim().chars().filter(|c| !c.is_control()).collect());

    if locked {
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
            move_branch(&ended._file, &format!("commit: {}", String::from_utf8_lossy(&subject).trim()), &new, &old).map_err(|e| format!("cannot record in {ETC} what a stopped operation did: {e}"))?;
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
                "an operation was stopped while it recorded its change in {ETC} as {}, its lock on git's index was removed, and the index has the files of before: git shows that as staged changes. If nobody staged them, as root: git -C {ETC} restore --staged -- {}",
                commit(),
                paths.join(" ")
            ));
        }
    }
    clear(git_dir).map(|()| None)
}

/// A path below `/etc` as a word to type in a shell; what cannot be printed is replaced.
fn shell_word(path: &[u8]) -> String {
    let word: String = String::from_utf8_lossy(path).chars().map(|c| if c.is_control() { '?' } else { c }).collect();
    let word = format!("{ETC}/{word}");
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
        let repo = Repo::new(test)?;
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
            lock.fill(&std::fs::read(&made).unwrap(), None, &old, &new).unwrap();
            std::fs::remove_file(&made).unwrap();
        }
        if matches!(at, At::Moved | At::Renamed) {
            lock.move_branch("commit: add: ksh", &new, &old).unwrap();
        }
        if at == At::Renamed {
            lock.becomes(&git_dir.join("index")).unwrap();
        }
        // Killed: nothing is cleaned up, and the kernel drops the flock.
        lock.file.unlock().unwrap();
        std::mem::forget(lock);
        Some(Stopped { repo, old, new, before })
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
    fn stopped_after_the_rename_nothing_is_said() {
        let Some(s) = stopped("stopped_after_the_rename", At::Renamed) else { return };
        assert_eq!(s.settle(), Ok(None));
        s.complete();
    }

    #[test]
    fn a_git_that_still_moves_the_branch_is_waited_for() {
        let Some(s) = stopped("a_git_that_still_moves_the_branch", At::Ready) else { return };
        let file = std::fs::File::open(s.repo.at(".git/index.ao")).unwrap();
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
            assert!(e.ends_with("If nobody staged them, as root: git -C /etc restore --staged -- /etc/apk/world.lock /etc/shells"), "{e}");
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

    #[test]
    fn the_note_and_the_words_to_type() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        assert_eq!(decode(&encode(&a, &b)), Some((a.clone(), b.clone())));
        for bad in ["", "from a\nto b\n", &encode(&a, &b)[..80]] {
            assert_eq!(decode(bad), None, "{bad}");
        }
        assert_eq!(shell_word(b"apk/world"), "/etc/apk/world");
        assert_eq!(shell_word(b"it's a\n$(x)"), "'/etc/it'\\''s a?$(x)'");
    }
}
