//! Whose change is it? The rules that decide which paths of `/etc` the commit of a package
//! change holds (T05.11; decided 2026-12-25 from the review of that task, written down in
//! plan/design/05-software.md, D05.1a).
//!
//! While apk makes the installed packages match the world file, paths of `/etc` change:
//! apk writes the files of the packages, package scripts write a few more, and somebody
//! may be editing `/etc` at the same time. A path goes into the commit only when
//! something other than "it changed meanwhile" establishes that the transaction changed
//! it (`established`):
//! - apk's file list: the path is a file of a package the transaction installed, removed
//!   or replaced (or the `.apk-new` apk writes next to one);
//! - the content of the change, for the files package scripts edit with the system's
//!   tools: `shells` (`shells_change`), `passwd`, `group` and the backups the account
//!   tools leave (`accounts_change`, `accounts_backup`);
//! - a symbolic link, in a directory of a package of the transaction that has a script,
//!   that leads to a file of such a package (`link_to_owned`);
//! - the scripts: a file that came or went, whole, and that a script of a package of the
//!   transaction names with its full path (`named_by_script`);
//! - a short table of files a package script is known to write (`SCRIPT_WRITES`).
//!
//! The files no commit may hold (X22 of plan/design/00-cross-area.md, `diff::secret_kind`)
//! never get here, although package scripts write some of them: the line of a new account in
//! `shadow`, the machine id of dbus.
//!
//! Everything else is left out of the commit, exactly as it is on disk and in the index,
//! and named (`sort_out`). Nothing here reads a file or runs a program: the caller hands
//! in what apk's database, the package scripts and the files say. No function here puts a
//! line of an account file into a message.

use std::collections::{BTreeMap, BTreeSet};

/// The file that lists the login shells; `add-shell` and `remove-shell` edit it.
pub const SHELLS: &str = "shells";

/// Files that a package script is known to write and that the other rules cannot
/// establish, each with the package whose script writes it. Found by installing the
/// packages of the three variants, of the installer and of the test suite into an empty
/// root and listing what stood under `/etc` afterwards that no package lists, or differed
/// from what its package ships (2026-12-25): the account files and their backups and
/// `shells` (content rules), the links of the certificate store (link rule), the first one
/// here, and `machine-id` (dbus), which no commit holds. The others: by `ao add` and `ao rm`
/// of some ninety packages a person may ask for, one after the other (2027-01-02).
pub const SCRIPT_WRITES: [(&str, &str); 4] = [
    // update-ca-certificates, which the trigger of ca-certificates runs, writes the bundle
    // again; the file is in the file list of ca-certificates-bundle.
    ("ssl/certs/ca-certificates.crt", "ca-certificates"),
    // pg_versions, which the trigger and the removal script of postgresql-common run, makes
    // and removes this link to the directory of the version in use (2027-01-02).
    ("postgresql", "postgresql-common"),
    // The same certificates for Java: update-ca-certificates runs what java-cacerts adds to it.
    ("ssl/certs/java/cacerts", "java-cacerts"),
    ("ssl/certs/java/cacerts", "ca-certificates"),
];

/// What apk's database and the package scripts say about one transaction: the packages it
/// installed, removed or replaced.
#[derive(Debug, Default)]
pub struct Evidence {
    /// Their names.
    pub packages: BTreeSet<String>,
    /// Every file they own, as paths below `/` without the leading slash (`bin/bash`), by
    /// the database before the transaction and after it.
    pub files: BTreeSet<String>,
    /// The directories below `/etc`, as the repository names them (`ssl/certs`), of those
    /// of them that have a script.
    pub dirs: BTreeSet<String>,
    /// The words of their scripts (`words`).
    pub words: BTreeSet<String>,
    /// The paths below `/etc` their scripts name (`script_paths`), as the repository does.
    pub named: BTreeSet<String>,
}

/// The content of files of `/etc`, by the name the repository gives them. A file that is
/// not there is not in the map.
pub type Texts = BTreeMap<String, Vec<u8>>;

/// The account files package scripts edit with `adduser`, `addgroup` and their kin and that
/// a commit may hold: not `shadow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accounts {
    Passwd,
    Group,
}

impl Accounts {
    pub const ALL: [Accounts; 2] = [Accounts::Passwd, Accounts::Group];

    /// The file, as the repository names it.
    pub fn file(self) -> &'static str {
        match self {
            Accounts::Passwd => "passwd",
            Accounts::Group => "group",
        }
    }

    /// The copy of the file as it was before its last change, which the account tools
    /// leave next to it.
    pub fn backup(self) -> &'static str {
        match self {
            Accounts::Passwd => "passwd-",
            Accounts::Group => "group-",
        }
    }

    /// The kind of account file `path` is, and whether it is the backup.
    fn of(path: &str) -> Option<(Accounts, bool)> {
        Accounts::ALL.into_iter().find_map(|kind| match path {
            p if p == kind.file() => Some((kind, false)),
            p if p == kind.backup() => Some((kind, true)),
            _ => None,
        })
    }
}

/// The words of a script: what stands between characters that are not letters, digits,
/// `_`, `-` or `.`, without `-` and `.` at either end. `name=greetd` gives `name` and
/// `greetd`; `adduser -S klogd 2>/dev/null` gives `adduser`, `S`, `klogd`, `2`, `dev`,
/// `null`.
pub fn words(script: &str) -> impl Iterator<Item = &str> {
    script
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
        .map(|word| word.trim_matches(|c| matches!(c, '-' | '.')))
        .filter(|word| !word.is_empty())
}

/// The paths below `/etc` that a script names with all their letters, as the repository names
/// them: `install -m644 a /etc/nginx/http.d/default.conf` gives `nginx/http.d/default.conf`.
/// One that the script puts together (`/etc/$name.conf`) or that is a pattern is none.
pub fn script_paths(script: &str) -> impl Iterator<Item = &str> {
    script
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '=' | ';' | '(' | ')' | '<' | '>' | '|' | '&'))
        .filter_map(|word| word.strip_prefix("/etc/"))
        .map(|path| path.trim_end_matches(['/', '.', ',', ':']))
        .filter(|path| !path.is_empty() && path.chars().all(|c| c.is_ascii_alphanumeric() || "/_-.+@".contains(c)) && path.split('/').all(|part| !matches!(part, "" | "." | "..")))
}

/// True if a script of the transaction accounts for `path`, a file that came or went, whole,
/// while it ran: it names that file. Not for a file that was there before and is there still,
/// of which a name does not tell who changed it, nor for the files whose content does.
pub fn named_by_script(path: &str, ev: &Evidence) -> bool {
    path != SHELLS && Accounts::of(path).is_none() && ev.named.contains(path)
}

/// The lines that turn `before` into `after`: the ones taken out and the ones put in. A
/// line that was changed, or moved, is both. Lines are what stands between line feeds, so
/// that a last line that gained or lost its line feed counts as a change too.
fn line_delta<'a>(before: &'a str, after: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
    let (was, is): (Vec<&str>, Vec<&str>) = (before.split('\n').collect(), after.split('\n').collect());
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    while i < was.len() && j < is.len() {
        if was[i] == is[j] {
            i += 1;
            j += 1;
        } else if is[j..].contains(&was[i]) {
            added.push(is[j]);
            j += 1;
        } else {
            removed.push(was[i]);
            i += 1;
        }
    }
    removed.extend(&was[i..]);
    added.extend(&is[j..]);
    (removed, added)
}

/// True if what changed in `shells` is the transaction's: whole lines were added or
/// removed, and each of them is the path of a file a package of the transaction owns
/// (`files`), as `add-shell /bin/bash` and `remove-shell /bin/bash` leave it. A line
/// changed, a comment, a path of nothing or of another package: not established.
pub fn shells_change(before: &str, after: &str, files: &BTreeSet<String>) -> bool {
    let (removed, added) = line_delta(before, after);
    !(removed.is_empty() && added.is_empty()) && removed.iter().chain(&added).all(|line| line.strip_prefix('/').is_some_and(|path| files.contains(path)))
}

/// True if `line`, added to an account file or removed from it, is one a script of the
/// transaction accounts for: the account or group it names is a word of those scripts
/// (`words`), and it is not a line no package script writes - in `passwd` an account with
/// the user id of root or with a password of its own in that file, in `group` a member that
/// is not such a word.
fn account_line(kind: Accounts, line: &str, words: &BTreeSet<String>) -> bool {
    let fields: Vec<&str> = line.split(':').collect();
    let locked = |password: &str| password.starts_with('!') || password.starts_with('*');
    match kind {
        Accounts::Passwd => fields.len() == 7 && words.contains(fields[0]) && (fields[1] == "x" || locked(fields[1])) && fields[2] != "0",
        Accounts::Group => fields.len() == 4 && words.contains(fields[0]) && fields[3].split(',').filter(|m| !m.is_empty()).all(|m| words.contains(m)),
    }
}

/// True if a line of `group` that stays was changed the way a script of the transaction
/// changes one (`adduser greetd video`): the group, its password field and its id are the
/// same, and the members that came or went are words of those scripts.
fn members_change(before: &str, after: &str, words: &BTreeSet<String>) -> bool {
    let (was, is): (Vec<&str>, Vec<&str>) = (before.split(':').collect(), after.split(':').collect());
    if was.len() != 4 || is.len() != 4 || was[..3] != is[..3] {
        return false;
    }
    let members = |field: &str| -> BTreeSet<String> { field.split(',').filter(|m| !m.is_empty()).map(str::to_string).collect() };
    let (was, is) = (members(was[3]), members(is[3]));
    was != is && was.symmetric_difference(&is).all(|m| words.contains(m))
}

/// True if what changed in an account file is the transaction's. Whole lines were added
/// or removed, each one a script of the transaction accounts for (`account_line`); in
/// `group`, a line that stays may have gained or lost members that are words of those
/// scripts (`members_change`). Any other change of a line that stays, a line for a name
/// the scripts do not have, two lines for one name: not established.
pub fn accounts_change(kind: Accounts, before: &str, after: &str, words: &BTreeSet<String>) -> bool {
    let (removed, added) = line_delta(before, after);
    if removed.is_empty() && added.is_empty() {
        return false;
    }
    if !names_once(&removed) || !names_once(&added) {
        return false;
    }
    added.iter().all(|line| match same_name(line, &removed) {
        Some(old) => kind == Accounts::Group && members_change(old, line, words),
        None => account_line(kind, line, words),
    }) && removed.iter().all(|line| same_name(line, &added).is_some() || account_line(kind, line, words))
}

/// The account or group a line of an account file is about.
fn account_name(line: &str) -> &str {
    line.split(':').next().unwrap_or("")
}

/// True if no two of `lines` are about the same account or group.
fn names_once(lines: &[&str]) -> bool {
    lines.iter().map(|line| account_name(line)).collect::<BTreeSet<&str>>().len() == lines.len()
}

/// The one of `others` that is about the account or group `line` is about.
fn same_name<'a>(line: &str, others: &[&'a str]) -> Option<&'a str> {
    others.iter().find(|other| account_name(other) == account_name(line)).copied()
}

/// True if the backup of an account file is what the account tools left while the scripts
/// of the transaction ran: the file as it was (`before`), or a state between that and now
/// that those scripts account for the same way.
pub fn accounts_backup(kind: Accounts, before: &str, backup: &str, words: &BTreeSet<String>) -> bool {
    backup == before || accounts_change(kind, before, backup, words)
}

/// Where the symbolic link `path` (as the repository names it) with the target `target`
/// leads, as a path below `/` without the leading slash; `None` when that is above `/` or
/// `/` itself. By the names alone: nothing is read.
pub fn link_target(path: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    if !target.starts_with('/') {
        parts.push("etc");
        parts.extend(path.split('/'));
        parts.pop();
    }
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(parts.join("/")).filter(|p| !p.is_empty())
}

/// True if `path` is a symbolic link that leads to a file a package of the transaction
/// owns (`files`), directly or through at most three more links in `/etc` (a certificate
/// store links a hash name to a link to the certificate). `link` gives the target of a
/// path of `/etc` that is a symbolic link now or, when nothing is there any more, was one
/// in the last commit.
pub fn link_to_owned(path: &str, files: &BTreeSet<String>, link: &dyn Fn(&str) -> Option<String>) -> bool {
    let mut at = path.to_string();
    for _ in 0..4 {
        let Some(to) = link(&at).and_then(|target| link_target(&at, &target)) else { return false };
        if files.contains(&to) {
            return true;
        }
        match to.strip_prefix("etc/") {
            Some(next) => at = next.to_string(),
            None => return false,
        }
    }
    false
}

/// True if the transaction changed `path`, by something other than "it changed while the
/// transaction ran" (the rules are at the top of this file). `before` holds `shells`,
/// `passwd` and `group` as the last commit had them when the transaction began (the path was
/// clean then), `now` those files and their backups as they are; `link` is the one of
/// `link_to_owned`.
pub fn established(path: &str, ev: &Evidence, before: &Texts, now: &Texts, link: &dyn Fn(&str) -> Option<String>) -> bool {
    fn text<'a>(texts: &'a Texts, path: &str) -> Option<&'a str> {
        texts.get(path).and_then(|bytes| std::str::from_utf8(bytes).ok())
    }
    // The files scripts edit come first: also when a package of the transaction lists
    // one, its content is what tells a script's change from somebody's.
    if path == SHELLS {
        return match (text(before, SHELLS), text(now, SHELLS)) {
            (Some(was), Some(is)) => shells_change(was, is, &ev.files),
            _ => false,
        };
    }
    if let Some((kind, is_backup)) = Accounts::of(path) {
        let (Some(was), Some(is)) = (text(before, kind.file()), text(now, kind.file())) else { return false };
        return accounts_change(kind, was, is, &ev.words) && (!is_backup || text(now, path).is_some_and(|backup| accounts_backup(kind, was, backup, &ev.words)));
    }
    if ev.files.contains(&format!("etc/{}", path.strip_suffix(".apk-new").unwrap_or(path))) {
        return true;
    }
    if SCRIPT_WRITES.iter().any(|(written, writer)| *written == path && ev.packages.contains(*writer)) {
        return true;
    }
    path.rsplit_once('/').is_some_and(|(dir, _)| ev.dirs.contains(dir)) && link_to_owned(path, &ev.files, link)
}

/// True if `path` is a place the transaction may have written to: a file of its packages,
/// a file its scripts may edit or write, something in a directory of a package of its
/// that has a script. Not a proof of anything; it tells a conflict (`sort_out`) from an
/// edit that has nothing to do with the packages.
pub fn may_write(path: &str, ev: &Evidence) -> bool {
    let scripts = !ev.words.is_empty();
    ev.files.contains(&format!("etc/{}", path.strip_suffix(".apk-new").unwrap_or(path)))
        || ev.named.contains(path)
        || (scripts && (path == SHELLS || Accounts::of(path).is_some()))
        || SCRIPT_WRITES.iter().any(|(written, writer)| *written == path && ev.packages.contains(*writer))
        || path.rsplit_once('/').is_some_and(|(dir, _)| ev.dirs.contains(dir))
}

/// What becomes of the paths that changed while a transaction ran.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sorted {
    /// The transaction's: they go into its commit.
    pub ours: BTreeSet<Vec<u8>>,
    /// Somebody staged changes to them meanwhile, the file was changed again after that,
    /// and it is a place the transaction may have written to. Not committed, left as
    /// they are.
    pub conflicts: Vec<Vec<u8>>,
    /// Nothing establishes whose change it is. Not committed, left as they are.
    pub left: Vec<Vec<u8>>,
}

/// Sorts the paths that changed while a transaction ran (`changed`: clean when it began,
/// dirty now). A path somebody staged meanwhile (`staged`; neither apk nor a package
/// script stages anything) is never the transaction's: it is a conflict when the file
/// differs from what was staged (`unstaged`) and the transaction may have written there
/// (`may_write`), and left otherwise. Of the others, the transaction's are the ones
/// `ours` establishes; the rest is left. A path that is not text is nobody's package's.
pub fn sort_out(changed: &BTreeSet<Vec<u8>>, staged: &BTreeSet<Vec<u8>>, unstaged: &BTreeSet<Vec<u8>>, ours: &dyn Fn(&str) -> bool, may_write: &dyn Fn(&str) -> bool) -> Sorted {
    let mut sorted = Sorted::default();
    for path in changed {
        let name = std::str::from_utf8(path).ok();
        if staged.contains(path) {
            if unstaged.contains(path) && name.is_some_and(may_write) {
                sorted.conflicts.push(path.clone());
            } else {
                sorted.left.push(path.clone());
            }
        } else if name.is_some_and(ours) {
            sorted.ours.insert(path.clone());
        } else {
            sorted.left.push(path.clone());
        }
    }
    sorted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    fn paths(names: &[&str]) -> BTreeSet<Vec<u8>> {
        names.iter().map(|n| n.as_bytes().to_vec()).collect()
    }

    fn texts(files: &[(&str, &str)]) -> Texts {
        files.iter().map(|(name, content)| (name.to_string(), content.as_bytes().to_vec())).collect()
    }

    // The real scripts of the packages the variants install (2026-12-25), in short.
    const GREETD: &str = "#!/bin/sh\n\nname=greetd\n\naddgroup -S $name 2>/dev/null\nadduser -S -D -H -h /var/lib/greetd -s /sbin/nologin -G $name -g $name $name 2>/dev/null\nadduser $name video\n\nexit 0\n";
    const DBUS: &str = "#!/bin/sh\n\naddgroup -S messagebus 2>/dev/null\nadduser -S -D -H -h /dev/null -s /sbin/nologin -G messagebus -g messagebus messagebus 2>/dev/null\n\nexit 0\n";

    fn script_words(scripts: &[&str]) -> BTreeSet<String> {
        scripts.iter().flat_map(|s| words(s)).map(str::to_string).collect()
    }

    #[test]
    fn the_words_of_a_script() {
        let have = script_words(&[GREETD]);
        for word in ["name", "greetd", "video", "addgroup", "S", "2", "dev", "null", "var", "lib", "sbin", "nologin", "exit", "0"] {
            assert!(have.contains(word), "{word}");
        }
        for not in ["", "-S", "$name", "/var/lib/greetd", "name=greetd"] {
            assert!(!have.contains(not), "{not}");
        }
        assert_eq!(words("a-b_c.d, -x. (y) 'z'").collect::<Vec<_>>(), ["a-b_c.d", "x", "y", "z"]);
    }

    #[test]
    fn a_script_accounts_for_a_file_that_it_names() {
        // nginx's, in short.
        let script = "if ! [ -e /etc/nginx/http.d/default.conf ]; then\n\tinstall -m644 /usr/share/nginx/x.conf /etc/nginx/http.d/default.conf\nfi\n# see /etc/nginx/conf.d/*.conf and '/etc/a+b'.\nrm -f \"/etc/$name.conf\" x=/etc/c.d/ /etc/../usr/a /etc/ /usr/etc/b /etc/passwd\n";
        let named: BTreeSet<String> = script_paths(script).map(str::to_string).collect();
        assert_eq!(named, set(&["nginx/http.d/default.conf", "a+b", "c.d", "passwd"]));
        let ev = Evidence { named, ..Evidence::default() };
        assert!(named_by_script("nginx/http.d/default.conf", &ev) && may_write("nginx/http.d/default.conf", &ev));
        assert!(!named_by_script("nginx/http.d/mine.conf", &ev) && !named_by_script("c.d/x", &ev));
        // Its lines tell, not its name.
        assert!(!named_by_script("passwd", &ev));
    }

    #[test]
    fn a_change_of_shells_is_established_by_the_paths_it_adds_or_removes() {
        let files = set(&["bin/bash", "etc/bash/bashrc", "usr/bin/zsh"]);
        let was = "# valid login shells\n/bin/sh\n/bin/ash\n";
        // add-shell, remove-shell
        assert!(shells_change(was, "# valid login shells\n/bin/sh\n/bin/ash\n/bin/bash\n", &files));
        assert!(shells_change("/bin/sh\n/bin/bash\n/bin/ash\n", "/bin/sh\n/bin/ash\n", &files));
        assert!(shells_change(was, "# valid login shells\n/bin/sh\n/bin/ash\n/bin/bash\n/usr/bin/zsh\n", &files));
        // a hand edit, alone or with the script's line
        assert!(!shells_change(was, "# valid login shells\n/bin/sh\n/bin/ash\n# mine\n", &files));
        assert!(!shells_change(was, "# valid login shells\n/bin/sh\n/bin/ash\n# mine\n/bin/bash\n", &files));
        assert!(!shells_change(was, "# valid login shells\n/bin/sh\n/bin/ash\n/bin/bash\n/usr/local/bin/mine\n", &files));
        // a line that stays is changed; a shell of another package is taken out
        assert!(!shells_change(was, "# login shells\n/bin/sh\n/bin/ash\n/bin/bash\n", &files));
        assert!(!shells_change(was, "# valid login shells\n/bin/ash\n/bin/bash\n", &files));
        // not a path of the file list; nothing changed; only the last line feed
        assert!(!shells_change(was, "# valid login shells\n/bin/sh\n/bin/ash\nbin/bash\n", &files));
        assert!(!shells_change(was, was, &files));
        assert!(!shells_change(was, "# valid login shells\n/bin/sh\n/bin/ash", &files));
        // no package of the transaction owns a shell
        assert!(!shells_change(was, "# valid login shells\n/bin/sh\n/bin/ash\n/bin/bash\n", &BTreeSet::new()));
    }

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/sh\nnobody:x:65534:65534:nobody:/:/sbin/nologin\nuser:x:1000:1000::/home/user:/bin/sh\n";
    const GROUP: &str = "root:x:0:root\nvideo:x:27:root\nwheel:x:10:root,user\nnobody:x:65534:\n";

    #[test]
    fn an_account_a_script_adds_is_established_by_its_name() {
        let w = script_words(&[GREETD, DBUS]);
        let passwd = format!("{PASSWD}messagebus:x:100:101:messagebus:/dev/null:/sbin/nologin\ngreetd:x:101:102:greetd:/var/lib/greetd:/sbin/nologin\n");
        let group = format!("{}messagebus:x:101:messagebus\ngreetd:x:102:greetd\n", GROUP.replace("video:x:27:root\n", "video:x:27:root,greetd\n"));
        assert!(accounts_change(Accounts::Passwd, PASSWD, &passwd, &w));
        // the group file: two lines added, and greetd made a member of video
        assert!(accounts_change(Accounts::Group, GROUP, &group, &w));
        // and taken out again
        assert!(accounts_change(Accounts::Passwd, &passwd, PASSWD, &w));
        assert!(accounts_change(Accounts::Group, &group, GROUP, &w));
        // a group with no member (pipewire's)
        assert!(accounts_change(Accounts::Group, GROUP, &format!("{GROUP}pipewire:x:104:\n"), &script_words(&["addgroup -S pipewire 2>/dev/null\n"])));
        // nothing changed
        assert!(!accounts_change(Accounts::Passwd, PASSWD, PASSWD, &w));
        // no script of the transaction has the name
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &passwd, &script_words(&[DBUS])));
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &passwd, &BTreeSet::new()));
    }

    #[test]
    fn a_hand_edit_of_an_account_file_is_not_established() {
        let w = script_words(&[GREETD, DBUS]);
        let added = "messagebus:x:100:101:messagebus:/dev/null:/sbin/nologin\n";
        // an existing line edited, alone and next to a script's line
        let edited = PASSWD.replace("user:x:1000:1000::/home/user:/bin/sh", "user:x:1000:1000:edited by hand:/home/user:/bin/sh");
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &edited, &w));
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &format!("{edited}{added}"), &w));
        // an account the scripts do not name, next to one they do
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &format!("{PASSWD}{added}stranger:x:1001:1001::/home/stranger:/bin/sh\n"), &w));
        // a line under a script's name that no script writes: root's id, a password in
        // the file itself, a wrong number of fields
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &format!("{PASSWD}greetd:x:0:0:greetd:/root:/bin/sh\n"), &w));
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &format!("{PASSWD}greetd::101:102:greetd:/var/lib/greetd:/bin/sh\n"), &w));
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &format!("{PASSWD}greetd:x:101:102:greetd\n"), &w));
        // an existing account taken out; a line moved; a name twice
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &PASSWD.replace("nobody:x:65534:65534:nobody:/:/sbin/nologin\n", ""), &w));
        assert!(!accounts_change(Accounts::Passwd, PASSWD, "nobody:x:65534:65534:nobody:/:/sbin/nologin\nroot:x:0:0:root:/root:/bin/sh\nuser:x:1000:1000::/home/user:/bin/sh\n", &w));
        assert!(!accounts_change(Accounts::Passwd, PASSWD, &format!("{PASSWD}{added}{added}"), &w));
        // the last line feed
        assert!(!accounts_change(Accounts::Passwd, PASSWD, PASSWD.trim_end(), &w));
        // group: a member the scripts do not name; the id of a group changed; a member
        // the scripts do name, but with the group's id changed too
        assert!(!accounts_change(Accounts::Group, GROUP, &GROUP.replace("wheel:x:10:root,user", "wheel:x:10:root,user,stranger"), &w));
        assert!(!accounts_change(Accounts::Group, GROUP, &GROUP.replace("video:x:27:root", "video:x:28:root"), &w));
        assert!(!accounts_change(Accounts::Group, GROUP, &GROUP.replace("video:x:27:root", "video:x:28:root,greetd"), &w));
        assert!(!accounts_change(Accounts::Group, GROUP, &format!("{GROUP}greetd:x:102:stranger\n"), &w));
        // only the group file may have a line that stays changed
        assert!(!accounts_change(Accounts::Passwd, "greetd:x:101:102:a:/:/sbin/nologin\n", "greetd:x:101:102:b:/:/sbin/nologin\n", &w));
    }

    #[test]
    fn the_backup_of_an_account_file() {
        let w = script_words(&[GREETD]);
        // as the file was; with one of the two lines the scripts added
        assert!(accounts_backup(Accounts::Group, GROUP, GROUP, &w));
        assert!(accounts_backup(Accounts::Group, GROUP, &format!("{GROUP}greetd:x:102:greetd\n"), &w));
        // with a line of somebody else
        assert!(!accounts_backup(Accounts::Group, GROUP, &format!("{GROUP}stranger:x:1001:\n"), &w));
        assert!(!accounts_backup(Accounts::Passwd, PASSWD, "", &w));
    }

    #[test]
    fn where_a_link_leads() {
        assert_eq!(link_target("ssl/certs/ca-cert-X.pem", "/usr/share/ca-certificates/mozilla/X.crt").as_deref(), Some("usr/share/ca-certificates/mozilla/X.crt"));
        assert_eq!(link_target("ssl/certs/002c0b4f.0", "ca-cert-X.pem").as_deref(), Some("etc/ssl/certs/ca-cert-X.pem"));
        assert_eq!(link_target("runlevels/boot/hostname", "/etc/init.d/hostname").as_deref(), Some("etc/init.d/hostname"));
        assert_eq!(link_target("a/b", "../../usr/./bin//x").as_deref(), Some("usr/bin/x"));
        assert_eq!(link_target("top", "other").as_deref(), Some("etc/other"));
        assert_eq!(link_target("a/b", "../../../x"), None);
        assert_eq!(link_target("a", "/"), None);
        assert_eq!(link_target("a", ".."), None);

        let files = set(&["usr/share/ca-certificates/mozilla/X.crt"]);
        let links: BTreeMap<&str, &str> = [
            ("ssl/certs/ca-cert-X.pem", "/usr/share/ca-certificates/mozilla/X.crt"),
            ("ssl/certs/002c0b4f.0", "ca-cert-X.pem"),
            ("ssl/certs/mine.pem", "/usr/local/share/ca-certificates/mine.crt"),
            ("ssl/certs/away.0", "mine.pem"),
            ("ssl/certs/loop", "loop"),
            ("ssl/certs/l1", "l2"),
            ("ssl/certs/l2", "l3"),
            ("ssl/certs/l3", "l4"),
            ("ssl/certs/l4", "ca-cert-X.pem"),
        ]
        .into_iter()
        .collect();
        let link = |path: &str| links.get(path).map(|t| t.to_string());
        assert!(link_to_owned("ssl/certs/ca-cert-X.pem", &files, &link));
        assert!(link_to_owned("ssl/certs/002c0b4f.0", &files, &link));
        // a link to a file of nobody, a link to that, a plain file, a loop, too many steps
        assert!(!link_to_owned("ssl/certs/mine.pem", &files, &link));
        assert!(!link_to_owned("ssl/certs/away.0", &files, &link));
        assert!(!link_to_owned("ssl/certs/plain-file", &files, &link));
        assert!(!link_to_owned("ssl/certs/loop", &files, &link));
        assert!(link_to_owned("ssl/certs/l2", &files, &link));
        assert!(!link_to_owned("ssl/certs/l1", &files, &link));
    }

    // A transaction that installed bash, greetd, dbus and a certificate package.
    fn evidence() -> Evidence {
        Evidence {
            packages: set(&["bash", "greetd", "dbus", "ca-certificates"]),
            files: set(&["bin/bash", "etc/bash/bashrc", "etc/profile.d/00-bashrc.sh", "etc/ca-certificates.conf", "usr/share/ca-certificates/mozilla/X.crt"]),
            dirs: set(&["bash", "profile.d", "ssl", "ssl/certs"]),
            words: script_words(&[GREETD, DBUS, "add-shell '/bin/bash'\n"]),
            named: BTreeSet::new(),
        }
    }

    #[test]
    fn what_the_transaction_changed_and_what_it_cannot_be_shown_to_have() {
        let ev = evidence();
        let before = texts(&[("shells", "/bin/sh\n"), ("passwd", PASSWD), ("group", GROUP)]);
        let passwd = format!("{PASSWD}greetd:x:101:102:greetd:/var/lib/greetd:/sbin/nologin\n");
        let group = format!("{GROUP}greetd:x:102:greetd\n");
        let now = texts(&[
            ("shells", "/bin/sh\n/bin/bash\n"),
            ("passwd", &passwd),
            ("passwd-", PASSWD),
            ("group", &group),
            ("group-", GROUP),
        ]);
        let link = |path: &str| match path {
            "ssl/certs/ca-cert-X.pem" => Some("/usr/share/ca-certificates/mozilla/X.crt".to_string()),
            "ssl/certs/002c0b4f.0" => Some("ca-cert-X.pem".to_string()),
            "profile.d/link.sh" => Some("/usr/local/mine.sh".to_string()),
            "elsewhere/link" => Some("/bin/bash".to_string()),
            _ => None,
        };
        let ours = |path: &str| established(path, &ev, &before, &now, &link);
        for path in [
            "bash/bashrc",
            "profile.d/00-bashrc.sh",
            "ca-certificates.conf.apk-new",
            "shells",
            "passwd",
            "passwd-",
            "group",
            "group-",
            "ssl/certs/ca-certificates.crt",
            "ssl/certs/ca-cert-X.pem",
            "ssl/certs/002c0b4f.0",
        ] {
            assert!(ours(path), "{path}");
        }
        // Not established: a file made by hand in a directory of bash, a link there that
        // leads elsewhere, a link to a file of bash in a directory of no such package, a
        // plain file in the certificate store, an edit of a file of nobody, an .apk-new of
        // nothing owned, a file below a directory of theirs but not in it.
        for path in ["profile.d/theirs.sh", "profile.d/link.sh", "elsewhere/link", "ssl/certs/mine.crt", "motd", "notes.apk-new", "ssl/certs/deeper/new", "hostname"] {
            assert!(!ours(path), "{path}");
        }

        // The script of bash added its line and somebody added one by hand: not shells.
        let hand = texts(&[("shells", "/bin/sh\n# mine\n/bin/bash\n"), ("passwd", &passwd.replace("user:x:1000:1000::", "user:x:1000:1000:edited by hand:")), ("passwd-", PASSWD)]);
        let ours = |path: &str| established(path, &ev, &before, &hand, &link);
        assert!(!ours("shells"));
        // An existing line of passwd edited while a script added an account: neither the
        // file nor its backup.
        assert!(!ours("passwd") && !ours("passwd-"));
        // A file that is gone, or was not there in the last commit, or is not text.
        assert!(!established("shells", &ev, &before, &Texts::new(), &link));
        assert!(!established("shells", &ev, &Texts::new(), &now, &link));
        let mut odd = now.clone();
        odd.insert("group".to_string(), vec![0xff, b'\n']);
        assert!(!established("group", &ev, &before, &odd, &link));
        // The backup alone changed; a backup with a line of somebody else.
        let alone = texts(&[("group", GROUP), ("group-", "root:x:0:root\n")]);
        assert!(!established("group-", &ev, &before, &alone, &link));
        let other = texts(&[("group", &group), ("group-", &format!("{GROUP}stranger:x:1001:\n"))]);
        assert!(established("group", &ev, &before, &other, &link) && !established("group-", &ev, &before, &other, &link));

        // The table counts only when the package that writes the file is in the
        // transaction; shells, even when a package of the transaction lists it, by its
        // content only.
        let mut plain = Evidence { packages: set(&["pv"]), files: set(&["usr/bin/pv", "etc/shells"]), ..Evidence::default() };
        let ours = |path: &str| established(path, &plain, &before, &hand, &link);
        assert!(!ours("ssl/certs/ca-certificates.crt") && !ours("shells") && !ours("passwd") && !ours("ssl/certs/002c0b4f.0"));
        plain.files.insert("etc/pv.conf".to_string());
        assert!(established("pv.conf", &plain, &before, &hand, &link));
        // Nothing installed, removed or replaced: nothing is the transaction's.
        let none = Evidence::default();
        for path in ["shells", "passwd", "group-", "bash/bashrc", "ssl/certs/002c0b4f.0", "motd"] {
            assert!(!established(path, &none, &before, &now, &link), "{path}");
        }
    }

    #[test]
    fn the_paths_that_changed_are_sorted() {
        let ev = evidence();
        let changed = paths(&["bash/bashrc", "motd", "passwd", "profile.d/theirs.sh", "shells", "ssl/certs/mine.crt", "staged-new"]);
        let mut with_odd = changed.clone();
        with_odd.insert(vec![0xff, b'/', b'x']);
        let ours = |path: &str| matches!(path, "bash/bashrc" | "passwd" | "shells");
        let may = |path: &str| may_write(path, &ev);
        // nothing staged: what is established is the transaction's, the rest is left
        let sorted = sort_out(&with_odd, &BTreeSet::new(), &BTreeSet::new(), &ours, &may);
        assert_eq!(sorted.ours, paths(&["bash/bashrc", "passwd", "shells"]));
        assert!(sorted.conflicts.is_empty());
        assert_eq!(sorted.left, [b"motd".to_vec(), b"profile.d/theirs.sh".to_vec(), b"ssl/certs/mine.crt".to_vec(), b"staged-new".to_vec(), vec![0xff, b'/', b'x']]);
        // somebody staged shells, a file in a directory of bash, motd and a new file; shells
        // and motd were changed again after that
        let staged = paths(&["motd", "profile.d/theirs.sh", "shells", "staged-new", "unrelated"]);
        let sorted = sort_out(&changed, &staged, &paths(&["motd", "shells", "bash/bashrc"]), &ours, &may);
        assert_eq!(sorted.ours, paths(&["bash/bashrc", "passwd"]));
        assert_eq!(sorted.conflicts, [b"shells".to_vec()]);
        assert_eq!(sorted.left, [b"motd".to_vec(), b"profile.d/theirs.sh".to_vec(), b"ssl/certs/mine.crt".to_vec(), b"staged-new".to_vec()]);
        // places the transaction may write to
        for path in ["bash/bashrc", "shells", "passwd", "group-", "ssl/certs/ca-certificates.crt", "profile.d/theirs.sh", "ssl/certs/anything"] {
            assert!(may(path), "{path}");
        }
        for path in ["motd", "hostname", "ssl/certs/deeper/new"] {
            assert!(!may(path), "{path}");
        }
        let plain = Evidence { packages: set(&["pv"]), files: set(&["usr/bin/pv"]), ..Evidence::default() };
        assert!(!may_write("shells", &plain) && !may_write("passwd", &plain));
    }
}
