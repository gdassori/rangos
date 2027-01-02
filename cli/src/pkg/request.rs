//! A package request (`ao add`, `ao rm`, `ao try`) that is stopped half-way, by a kill or a loss
//! of power (finding F55). apk may then be at work still, or have ended with nobody there to
//! record what it did, or be gone in the middle of it.
//!
//! Before its first change a request writes down what it is to do and what it found (`Begun`),
//! and takes that away when its change is recorded or taken back. So a note that is there,
//! under the lock of the package operations, is one of a request that was stopped. The next
//! operation finishes that request before its own (`finish`): it waits for an apk that is still
//! at work, has apk do again what is not done, and records it in the commit the request would
//! have made. An install that cannot be finished, for want of a network perhaps, is taken back
//! the way a failed one is.
//!
//! Nobody knows how long ago it was stopped. So its commit gets only what belongs to its
//! packages (`transaction_paths`), and anything else that has changed in `/etc` is named and
//! stays as it is.
use super::*;

/// There from before a request changes anything until its change is recorded or taken back.
fn note() -> PathBuf {
    update::state("request.begun")
}

/// What a request is to do, and how things were before it.
pub(super) struct Begun {
    verb: Verb,
    pub(super) names: Vec<String>,
    /// The last commit then; empty without a repository, where nothing is written down.
    head: String,
    pub(super) b: Before,
    /// The links of the desktop's services, and which of them the packages asked for.
    services: DesktopServices,
    wanted: Vec<String>,
    /// What an install from a vendor's repository adds to, as it was.
    vendors: AddedVendors,
    db: String,
    scripts: Vec<(String, String)>,
    /// It is not the request itself that goes on with this, but one after it.
    pub(super) late: bool,
}

impl DesktopServices {
    /// The services whose link is not what it was, and is `now` what it is with the services
    /// `wanted` enabled and no others.
    fn moved(&self, now: &DesktopServices, wanted: &[String]) -> Vec<String> {
        let goal = |s: &String| if wanted.contains(s) { ServiceLink::Link(DesktopServices::target(s)) } else { ServiceLink::Missing };
        now.links.iter().filter(|link| !self.links.contains(link) && link.1 == goal(&link.0)).map(|(s, _)| s.clone()).collect()
    }
}

fn head() -> Result<String, String> {
    git_out(&["rev-parse", "--verify", "HEAD^{commit}"]).map(|o| String::from_utf8_lossy(&o).trim().to_string())
}

impl Begun {
    /// How things are now, for a request of `names`.
    pub(super) fn now(verb: Verb, names: &[String], b: Before) -> Result<Begun, String> {
        let id = product_id();
        let mut vendors = AddedVendors { keys: Vec::new(), repositories: None };
        if verb == Verb::Add {
            let of = vendor::of_packages(names);
            vendors.keys = of.iter().map(|v| v.key_path()).filter(|p| matches!(keep(p), Ok(Kept::Absent))).collect();
            if !of.is_empty() {
                vendors.repositories = Some(keep(Path::new(vendor::REPOSITORIES))?);
            }
        }
        let (services, wanted) = (DesktopServices::snapshot(&id)?, wanted_desktop_services(&id)?);
        let (head, db, scripts) = if b.repo { (head()?, installed_db()?, script_store()) } else { Default::default() };
        Ok(Begun { verb, names: names.to_vec(), head, b, services, wanted, vendors, db, scripts, late: false })
    }

    /// Writes it down, before the first change.
    pub(super) fn write(&self) -> Result<(), String> {
        if self.b.repo { update::write_durable(&note(), &self.encode(), 0o600) } else { Ok(()) }
    }

    /// The request is over: its change is recorded or taken back. What it did goes to the disk
    /// first: after a loss of power there is either all of it, or the note.
    pub(super) fn over(&self, io: &mut Io) {
        if !self.b.repo {
            return;
        }
        let _ = Command::new("sync").status();
        if let Err(e) = forget() {
            io.fail(&format!("ao: note: {e}: the next operation finds this one unfinished, and will look at it again"));
        }
    }

    /// What was typed.
    fn asked(&self) -> String {
        format!("ao {} {}", self.verb.word(), self.names.join(" "))
    }

    /// Whether the last commit, `head` with the world file `world`, already has the change.
    fn recorded(&self, head: &str, world: &str) -> bool {
        let listed = names_in(world);
        head != self.head && self.verb != Verb::Try && self.names.iter().all(|n| listed.contains(&n.as_str()) == (self.verb == Verb::Add))
    }

    /// Whether the repositories file is as it was, or as this request makes it: not when
    /// somebody has changed it since.
    fn repositories_are_ours(&self, was: &Kept) -> Result<bool, String> {
        let of = |k: &Kept| match k {
            Kept::File { bytes, .. } => bytes.clone(),
            Kept::Absent => Vec::new(),
        };
        let (was, now) = (of(was), of(&keep(Path::new(vendor::REPOSITORIES))?));
        Ok(now == was || now == with_vendors(&was, &vendor::of_packages(&self.names)))
    }

    /// Takes the vendors' files out again. What somebody has changed since is not touched.
    pub(super) fn undo_vendors(&self) -> Result<(), String> {
        if let (true, Some(was)) = (self.late, &self.vendors.repositories) {
            if !self.repositories_are_ours(was)? {
                return Err(format!("{} was changed since, and stays as it is", vendor::REPOSITORIES));
            }
        }
        self.vendors.undo()
    }

    /// Makes the links of the desktop's services follow the packages. Returns the paths this
    /// request changed, a part of it that was done before it was stopped too, and what to say.
    pub(super) fn serve(&self) -> Result<(BTreeSet<Vec<u8>>, Vec<String>), String> {
        let id = product_id();
        let wanted = wanted_desktop_services(&id)?;
        if !self.late {
            return self.services.apply(&self.wanted, &wanted);
        }
        let (mut changed, said) = DesktopServices::snapshot(&id)?.apply(&self.wanted, &wanted)?;
        if self.wanted != wanted {
            changed.extend(self.services.moved(&DesktopServices::snapshot(&id)?, &wanted).into_iter().map(|s| DesktopServices::rel(&s)));
        }
        Ok((changed, said))
    }

    /// The links go back to what they were; of a late request, those that an install makes.
    pub(super) fn undo_services(&self) -> Result<(), String> {
        if !self.late {
            return self.services.restore();
        }
        let all: Vec<String> = self.services.links.iter().map(|(s, _)| s.clone()).collect();
        let moved = self.services.moved(&DesktopServices::snapshot(&product_id())?, &all);
        let links = self.services.links.iter().filter(|(s, _)| moved.contains(s)).cloned().collect();
        DesktopServices { root: self.services.root.clone(), links }.restore()
    }

    /// What has changed in `/etc` since it began, sorted (`transaction_paths`), and what is this
    /// request's, as it is read now. `serviced`: the links of the desktop's services it changed.
    pub(super) fn paths(&self, mut serviced: BTreeSet<Vec<u8>>) -> Result<(etcown::Sorted, BTreeMap<Vec<u8>, Held>), String> {
        serviced.extend(self.vendors.keys.iter().map(|k| etc_rel(k).into_bytes()));
        if let Some(was) = &self.vendors.repositories {
            if self.repositories_are_ours(was)? {
                serviced.insert(etc_rel(Path::new(vendor::REPOSITORIES)).into_bytes());
            }
        }
        let taken = Taken { texts: head_texts()?, scripts: self.scripts.clone(), db: self.db.clone(), pkgs: pkgs_of(&self.db)? };
        transaction_paths(&self.b, &taken, &serviced)
    }

    fn encode(&self) -> Vec<u8> {
        let text = |s: &str| s.as_bytes().to_vec();
        let mut parts = vec![("verb", text(self.verb.word())), ("names", text(&self.names.join(" "))), ("head", text(&self.head))];
        parts.push(("dirty", self.b.dirty.iter().flat_map(|p| [p, &b"\0"[..]].concat()).collect()));
        parts.push(("world", text(&self.b.world)));
        parts.extend(self.b.lock.iter().map(|(bytes, _)| ("lock", bytes.clone())));
        parts.push(("wanted", text(&self.wanted.join(" "))));
        parts.extend(self.services.links.iter().map(|(s, l)| ("service", match l {
            ServiceLink::Missing => format!("{s}\0missing").into_bytes(),
            ServiceLink::Other => format!("{s}\0other").into_bytes(),
            ServiceLink::Link(to) => [format!("{s}\0to ").as_bytes(), to.as_os_str().as_encoded_bytes()].concat(),
        })));
        parts.extend(self.vendors.keys.iter().map(|k| ("key", text(&k.to_string_lossy()))));
        parts.extend(self.vendors.repositories.iter().map(|k| ("repositories", match k {
            Kept::Absent => Vec::new(),
            Kept::File { bytes, mode, uid, gid } => [format!("{mode} {uid} {gid}\n").as_bytes(), bytes].concat(),
        })));
        parts.push(("db", text(&self.db)));
        parts.extend(self.scripts.iter().map(|(entry, script)| ("script", format!("{entry}\0{script}").into_bytes())));
        update::joined(&parts)
    }

    fn decode(note: &[u8]) -> Option<Begun> {
        let words = |s: String| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let b = Before { repo: true, dirty: BTreeSet::new(), world: String::new(), head: String::new(), lock: None };
        let services = DesktopServices { root: PathBuf::from(ETC), links: Vec::new() };
        let vendors = AddedVendors { keys: Vec::new(), repositories: None };
        let mut is = Begun { verb: Verb::Add, names: vec![], head: String::new(), b, services, wanted: vec![], vendors, db: String::new(), scripts: vec![], late: true };
        for (name, bytes) in update::parted(note)? {
            let text = || String::from_utf8(bytes.to_vec()).ok();
            match name {
                "verb" => is.verb = [Verb::Add, Verb::Rm, Verb::Try].into_iter().find(|v| v.word().as_bytes() == bytes)?,
                "names" => is.names = words(text()?),
                "head" => is.head = text()?,
                "dirty" => is.b.dirty = nul_paths(bytes),
                "world" => is.b.world = text()?,
                "lock" => is.b.lock = Some((bytes.to_vec(), worldlock::parse(&text()?).ok()?)),
                "wanted" => is.wanted = words(text()?),
                "service" => {
                    let text = text()?;
                    let (service, link) = text.split_once('\0')?;
                    let link = match link {
                        "missing" => ServiceLink::Missing,
                        "other" => ServiceLink::Other,
                        to => ServiceLink::Link(to.strip_prefix("to ")?.into()),
                    };
                    is.services.links.push((service.to_string(), link));
                }
                "key" => is.vendors.keys.push(text()?.into()),
                "repositories" => is.vendors.repositories = Some(if bytes.is_empty() { Kept::Absent } else {
                    let end = bytes.iter().position(|c| *c == b'\n')?;
                    let meta: Vec<u32> = std::str::from_utf8(&bytes[..end]).ok()?.split(' ').map(|n| n.parse().ok()).collect::<Option<_>>()?;
                    let [mode, uid, gid] = meta[..] else { return None };
                    Kept::File { bytes: bytes[end + 1..].to_vec(), mode, uid, gid }
                }),
                "db" => is.db = text()?,
                "script" => is.scripts.push(text()?.split_once('\0').map(|(entry, script)| (entry.into(), script.into()))?),
                _ => return None,
            }
        }
        (!is.names.is_empty() && is.names.iter().all(|n| valid_name(n)) && pkgs_of(&is.db).is_ok()).then_some(is)
    }
}

/// The note goes, if there is one.
fn forget() -> Result<(), String> {
    let note = note();
    match std::fs::remove_file(&note) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{} could not be removed ({e})", note.display())),
        _ => note.parent().filter(|d| d.is_dir()).map_or(Ok(()), update::sync_dir),
    }
}

/// The note there is, if there is one.
fn there() -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(note()) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("whether a request was cut off is not known: {}: {e}", note().display())),
    }
}

/// For who only asks and does not hold the lock: a request may be at work right now.
pub(super) fn under_way() -> Result<(), String> {
    there()?.map_or(Ok(()), |bytes| {
        let what = Begun::decode(&bytes).map_or("a package request".to_string(), |r| r.asked());
        Err(format!("{what} is at work, or was cut off: then the next ao or rang apply finishes and records it"))
    })
}

/// Under the lock, before an operation of `who`: a request that was cut off is finished, or taken
/// back. An error when that cannot be tried now: then nothing was changed, and the note stays.
pub(super) fn finish(who: &str, io: &mut Io) -> Result<(), String> {
    let unchanged = |e: String| format!("{who}: {e}; nothing was changed");
    let Some(bytes) = there().map_err(unchanged)?.filter(|_| has_repo()) else { return Ok(()) };
    rollback::apk_ended(who, io).map_err(unchanged)?;
    let Some(mut r) = Begun::decode(&bytes) else {
        // It was written in one step, so this is no half of one. What it was about nobody can say.
        io.fail(&format!("{who}: a package request was cut off, and its note cannot be read: rang diff shows what it did and no commit has"));
        return forget().map_err(unchanged);
    };
    let asked = r.asked();
    let (now, last) = look_commit().and_then(|b| head().map(|h| (b, h)).map_err(unchanged)).map_err(|e| format!("{e}. `{asked}` was cut off before, and is finished after that"))?;
    if r.recorded(&last, &now.head) {
        return forget().map_err(unchanged);
    }
    let listed = names_in(&now.world);
    if r.verb == Verb::Try && !r.names.iter().any(|n| listed.contains(&n.as_str()) || try_names().contains(n)) {
        // Nothing came of it, or the start of the machine has removed it (`gc`).
        return forget().map_err(unchanged);
    }
    if r.verb == Verb::Rm {
        let there: Vec<String> = r.names.iter().filter(|n| listed.contains(&n.as_str())).cloned().collect();
        desktop_free(&there, Path::new("/proc")).map_err(|e| format!("{e}. `{asked}` was cut off before, and is finished after that"))?;
    }
    io.say(&format!("{who}: `{asked}` was cut off: it is finished first"));
    // What apk was writing when it was stopped has a name of its own, beside the file it was for.
    for path in changed_since(&r.b).map_err(unchanged)?.iter().filter(|p| rollback::half_written(p)) {
        let _ = std::fs::remove_file(etc_file(path));
    }
    if last != r.head {
        // Somebody has made a commit since. A name it has is not this request's to take back.
        r.b.lock = now.lock;
        r.b.world.push_str(&format!("\n{}", now.head));
    }
    r.b.head = now.head;
    let (image, was) = (boot::before(), pkgs_of(&r.db).map_err(unchanged)?);
    let done = match r.verb {
        Verb::Add => add(&r, io),
        Verb::Rm => rm(&r, io),
        Verb::Try => tried(&r, io),
    };
    boot_follows(who, &image, done.is_ok(), false, io);
    match done {
        Ok(_) => cache::keep(who, &was, io),
        Err(msg) => {
            io.fail(&msg);
            // Of an install that was stopped in the middle there can be files no package owns now.
            if let Ok((sorted, _)) = r.paths(BTreeSet::new()) {
                say_left("ao", &sorted, io);
            }
        }
    }
    r.over(io);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn begun(verb: Verb) -> Begun {
        let db = "C:Q1aaaaaaaaaaaaaaaaaaaaaaaaaaa=\nP:tree\nV:2.1-r0\nF:etc\nR:tree.conf\n\n";
        Begun {
            verb,
            names: vec!["tree".into(), "jq".into()],
            head: "a".repeat(40),
            b: Before { repo: true, dirty: BTreeSet::from([b"motd".to_vec(), b"a b\n\xff".to_vec()]), world: "git\n".into(), head: String::new(), lock: None },
            services: DesktopServices { root: PathBuf::from(ETC), links: vec![("bluetooth".into(), ServiceLink::Link("/etc/init.d/bluetooth".into())), ("a".into(), ServiceLink::Missing), ("b".into(), ServiceLink::Other)] },
            wanted: vec!["bluetooth".into()],
            vendors: AddedVendors { keys: vec!["/etc/apk/keys/x.pub".into()], repositories: Some(Kept::File { bytes: b"http://x\n\n".to_vec(), mode: 0o644, uid: 0, gid: 7 }) },
            db: db.into(),
            scripts: vec![("tree-2.1-r0.Q1a.post-install".into(), "#!/bin/sh\0\nend 0\n".into())],
            late: false,
        }
    }

    #[test]
    fn a_note_is_read_as_it_was_written_or_not_at_all() {
        let mut r = begun(Verb::Rm);
        let note = r.encode();
        let back = Begun::decode(&note).unwrap();
        assert_eq!(back.encode(), note);
        assert!(back.late && back.b.repo && back.verb == Verb::Rm && back.names == r.names && back.b.dirty == r.b.dirty && back.services.links == r.services.links);
        assert_eq!(back.vendors.repositories, r.vendors.repositories);
        for end in 0..note.len() {
            assert!(Begun::decode(&note[..end]).is_none(), "{end}");
        }
        r.vendors.repositories = Some(Kept::Absent);
        assert_eq!(Begun::decode(&r.encode()).unwrap().vendors.repositories, Some(Kept::Absent));
        r.names = vec!["--root=/x".into()];
        assert!(Begun::decode(&r.encode()).is_none());
    }

    #[test]
    fn the_links_a_request_moved_are_told_from_those_of_somebody_else() {
        let services = |links: &[(&str, ServiceLink)]| DesktopServices { root: PathBuf::from(ETC), links: links.iter().map(|(s, l)| (s.to_string(), l.clone())).collect() };
        let made = |s: &str| ServiceLink::Link(DesktopServices::target(s));
        let was = services(&[("a", ServiceLink::Missing), ("b", ServiceLink::Missing), ("c", made("c")), ("d", made("d"))]);
        let now = services(&[("a", made("a")), ("b", ServiceLink::Link("/elsewhere".into())), ("c", made("c")), ("d", ServiceLink::Missing)]);
        let all: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(was.moved(&now, &all), ["a"]);
        assert_eq!(was.moved(&now, &[]), ["d"]);
    }

    #[test]
    fn a_request_is_recorded_when_a_commit_after_it_has_its_change() {
        let (then, later) = ("a".repeat(40), "b".repeat(40));
        let (add, rm) = (begun(Verb::Add), begun(Verb::Rm));
        assert!(add.recorded(&later, "git\njq\ntree\n") && !add.recorded(&then, "git\njq\ntree\n") && !add.recorded(&later, "git\ntree\n"));
        assert!(rm.recorded(&later, "git\n") && !rm.recorded(&then, "git\n") && !rm.recorded(&later, "git\ntree\n"));
        // A try is in no commit.
        assert!(!begun(Verb::Try).recorded(&later, "git\n"));
    }
}
