use super::*;

const LAST: &str = "1111111111111111111111111111111111111111";
const BEFORE: &str = "2222222222222222222222222222222222222222";

/// A machine on which everything is as it should be, until a field says otherwise.
struct Fake {
    installed: Vec<String>,
    old: Vec<String>,
    new: Vec<String>,
    cache: Vec<String>,
    generations: String,
    generations_code: i32,
    /// The commit to which the rollback fails.
    refuses: Option<&'static str>,
    status: String,
    wget: Option<i32>,
    head: String,
    asked: Vec<String>,
}

fn owned(packages: &[&str]) -> Vec<String> {
    packages.iter().map(|p| p.to_string()).collect()
}

impl Fake {
    fn new() -> Fake {
        let cache = OLD.iter().chain(&NEW).map(|p| format!("{p}.0123abcd.apk")).chain(["APKINDEX.0123abcd.tar.gz".to_string()]).collect();
        Fake {
            installed: owned(&NEW),
            old: owned(&OLD),
            new: owned(&NEW),
            cache,
            generations: "* 1111111  2027-01-01 10:00  ~t-base  update: 2 upgraded\n  2222222  2027-01-01 09:00  +t-base  add\n".to_string(),
            generations_code: 0,
            refuses: None,
            status: String::new(),
            wget: Some(1),
            head: LAST.to_string(),
            asked: Vec::new(),
        }
    }

    fn run(&mut self, argv: &[&str]) -> Ran {
        self.asked.push(argv.join(" "));
        let (code, out) = match argv {
            ["apk", "--print-arch"] => (Some(0), "x86_64\n".to_string()),
            ["cat", "/etc/apk/repositories"] => (Some(0), "http://host/main\nhttp://host/stable\n".to_string()),
            ["wget", ..] => (self.wget, String::new()),
            ["doas", "git", "-C", "/etc", "rev-parse", "HEAD"] => (Some(0), format!("{}\n", self.head)),
            ["doas", "git", "-C", "/etc", "rev-parse", "HEAD^"] => (Some(0), format!("{BEFORE}\n")),
            ["doas", "git", "-C", "/etc", "status", "--porcelain"] => (Some(0), self.status.clone()),
            ["rang", "generations"] => (Some(self.generations_code), self.generations.clone()),
            ["ls", "/var/cache/apk"] => (Some(0), self.cache.join("\n")),
            ["rang", "rollback", to] if self.refuses == Some(*to) => (Some(1), "nothing was changed\n".to_string()),
            ["rang", "rollback", to] => {
                self.installed = if *to == BEFORE { self.old.clone() } else { self.new.clone() };
                (Some(0), String::new())
            }
            ["apk", "info", "-v"] => (Some(0), format!("busybox-1.37.0-r1\n{}\n", self.installed.join("\n"))),
            other => panic!("not expected: {other:?}"),
        };
        Ran { code, out, err: String::new() }
    }

    /// The numbers of the checks that fail, from 1.
    fn failing(&mut self) -> Vec<usize> {
        let (before, last) = sides(&mut |argv| self.run(argv));
        let results = checks(&mut |argv| self.run(argv), &before, &last);
        let failing: Vec<usize> = results.iter().enumerate().filter(|(_, (_, r))| r.is_err()).map(|(i, _)| i + 1).collect();
        let (text, passed) = report(&results);
        assert_eq!(passed, failing.is_empty());
        assert_eq!(text.lines().filter(|l| l.starts_with("FAIL - ")).count(), failing.len());
        assert_eq!(text.lines().last() == Some(END), passed, "{text}");
        failing
    }
}

#[test]
fn a_good_machine_passes_and_is_rolled_back_and_forth() {
    let mut m = Fake::new();
    assert!(m.failing().is_empty());
    let rollbacks: Vec<&String> = m.asked.iter().filter(|a| a.starts_with("rang rollback")).collect();
    assert_eq!(rollbacks, [&format!("rang rollback {BEFORE}"), &format!("rang rollback {LAST}")]);
    assert!(m.asked.iter().any(|a| a.ends_with(" http://host/stable/x86_64/APKINDEX.tar.gz")));
}

#[test]
fn a_package_missing_from_the_cache_is_refused() {
    for package in OLD.iter().chain(&NEW) {
        let mut m = Fake::new();
        m.cache.retain(|f| !f.starts_with(package));
        assert_eq!(m.failing(), [3], "{package}");
    }
}

#[test]
fn a_package_missing_after_a_rollback_is_refused() {
    let mut m = Fake::new();
    m.old.pop();
    assert_eq!(m.failing(), [4]);
    let mut m = Fake::new();
    m.new.pop();
    assert_eq!(m.failing(), [5]);
}

#[test]
fn a_package_too_many_or_of_another_version_is_refused() {
    let mut m = Fake::new();
    m.old.push("t-new-1.0-r0".to_string());
    assert_eq!(m.failing(), [4]);
    let mut m = Fake::new();
    m.new.push("t-old-1.0-r0".to_string());
    assert_eq!(m.failing(), [5]);
    let mut m = Fake::new();
    m.old[0] = "t-base-1.1-r0".to_string();
    assert_eq!(m.failing(), [4]);
}

#[test]
fn a_generation_that_needs_the_network_is_refused() {
    let mut m = Fake::new();
    m.generations += "  3333333  2027-01-01 08:00  100 packages  install  (needs the network: 1 package is not on this disk)\n";
    assert_eq!(m.failing(), [2]);
}

#[test]
fn no_list_of_generations_is_refused() {
    let mut m = Fake::new();
    m.generations.clear();
    assert_eq!(m.failing(), [2]);
    let mut m = Fake::new();
    m.generations_code = 1;
    assert_eq!(m.failing(), [2]);
}

#[test]
fn a_rollback_that_fails_is_refused_even_if_the_packages_are_right() {
    let mut m = Fake::new();
    m.refuses = Some(BEFORE);
    m.installed = owned(&OLD);
    assert_eq!(m.failing(), [4]);
    let mut m = Fake::new();
    m.refuses = Some(LAST);
    m.old = owned(&OLD);
    assert_eq!(m.failing(), [5]);
}

#[test]
fn a_dirty_etc_is_refused() {
    let mut m = Fake::new();
    m.status = " M motd\n".to_string();
    assert_eq!(m.failing(), [6]);
    m.status = "?? t-new.conf\n".to_string();
    assert_eq!(m.failing(), [6]);
}

#[test]
fn a_repository_that_answers_or_a_wget_that_does_not_run_is_refused() {
    for code in [Some(0), Some(127), None] {
        let mut m = Fake::new();
        m.wget = code;
        assert_eq!(m.failing(), [1], "{code:?}");
    }
}

#[test]
fn without_a_commit_to_go_to_nothing_is_rolled_back() {
    let mut m = Fake::new();
    m.head = "HEAD".to_string();
    assert_eq!(m.failing(), [5]);
    assert!(!m.asked.contains(&"rang rollback HEAD".to_string()));
}

#[test]
fn a_command_that_cannot_be_run_has_no_exit_status() {
    let ran = real(&["/nonexistent/rang"]);
    assert!(ran.code.is_none() && ran.good().is_err());
    assert_eq!(real(&["sh", "-c", "exit 5"]).code, Some(5));
}

#[test]
fn no_check_at_all_is_no_success() {
    assert_eq!(report(&[]), (String::new(), false));
}

#[test]
fn names_of_files_in_the_cache() {
    assert_eq!(cached("t-base-1.0-r0.0123abcd.apk"), Some("t-base-1.0-r0"));
    for other in ["t-base-1.0-r0.apk", "t-base-1.0-r0.0123abcd.apk.tmp", "t-base-1.0-r0.0123abc.apk", "APKINDEX.0123abcd.tar.gz"] {
        assert_eq!(cached(other), None, "{other}");
    }
}

#[test]
fn urls_of_repositories() {
    assert_eq!(repositories("# a comment\n\nhttp://a/main\n@edge http://b/edge\n"), ["http://a/main", "http://b/edge"]);
}
