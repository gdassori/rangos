//! Tests of the verifier as a whole. Every key is generated when the test runs; the time
//! and the stored state are passed in, so nothing depends on the clock or on the machine.

use crate::manifest::{Manifest, Role};
use crate::minisig::PublicKey;
use crate::sha256::{hex, Sha256};
use crate::testkit::TestKey;
use crate::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

const NOW: u64 = 1_798_156_800; // 2026-12-25T00:00:00Z
const PRODUCT: &str = "exampleos";
const ARTIFACT: &[u8] = b"not really an installer image\n";

fn sha(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex(&h.finish())
}

/// The fields of a manifest the tests vary.
struct M {
    rollback_index: u64,
    min_rollback_index: u64,
    valid_until: &'static str,
    trust_epoch: u64,
    version: &'static str,
    channel: &'static str,
    revoked: &'static str,
    extra: &'static str,
}

impl Default for M {
    fn default() -> M {
        M {
            rollback_index: 7,
            min_rollback_index: 5,
            valid_until: "2027-01-25T00:00:00Z",
            trust_epoch: 3,
            version: "0.1.0",
            channel: "stable",
            revoked: r#""0.0.8""#,
            extra: "",
        }
    }
}

impl M {
    fn json(&self) -> String {
        format!(
            r#"{{
  "schema": 1, "product": "{PRODUCT}", "channel": "{}", "version": "{}",
  "released": "2026-12-20T00:00:00Z", "rollback_index": {}, "min_rollback_index": {}, "min_from": "0.0.9",
  "valid_until": "{}", "trust_epoch": {},
  "variants": [ {{ "name": "base",
    "iso": {{ "name": "{PRODUCT}-base-0.1.0.iso", "size": {}, "sha256": "{}", "urls": ["https://example.org/a.iso", "https://mirror.example.org/a.iso"] }},
    "packs": [ {{ "name": "fw.sqfs", "size": 4096, "sha256": "{}", "verity_root_hash": "{}" }} ],
    "sbom": {{ "name": "sbom.json", "sha256": "{}" }} }} ],
  "revoked": [{}], "revoked_pe_hashes": ["{}"],
  "built_with": {{ "alpine_branch": "v3.25", "lockfile_sha256": "{}", "source_date_epoch": 1798156800 }},
  "notes_url": "https://example.org/notes"{}
}}
"#,
            self.channel,
            self.version,
            self.rollback_index,
            self.min_rollback_index,
            self.valid_until,
            self.trust_epoch,
            ARTIFACT.len(),
            sha(ARTIFACT),
            sha(b"pack"),
            sha(b"verity"),
            sha(b"sbom"),
            self.revoked,
            sha(b"pe"),
            sha(b"lock"),
            self.extra
        )
    }
}

fn bundle_json(keys: &[(&TestKey, &str)], epoch: u64, valid_until: &str, revoked: &[String]) -> String {
    let keys: Vec<String> = keys
        .iter()
        .map(|(k, not_after)| format!(r#"{{ "id": "{}", "public_key": "{}", "not_after": "{not_after}" }}"#, k.id_hex(), k.public_base64()))
        .collect();
    let revoked: Vec<String> = revoked.iter().map(|r| format!("\"{r}\"")).collect();
    format!(
        r#"{{ "schema": 1, "product": "{PRODUCT}", "epoch": {epoch}, "valid_until": "{valid_until}",
  "keys": [{}], "revoked": [{}] }}
"#,
        keys.join(", "),
        revoked.join(", ")
    )
}

/// A root key, one release key, a good bundle (epoch 3) and a good manifest, all signed.
struct Fixture {
    root: TestKey,
    sub: TestKey,
    bundle: String,
    bundle_sig: String,
    manifest: String,
    manifest_sig: String,
}

impl Fixture {
    fn new() -> Fixture {
        let (root, sub) = (TestKey::generate(), TestKey::generate());
        let bundle = bundle_json(&[(&sub, "2027-03-01T00:00:00Z")], 3, "2027-12-01T00:00:00Z", &[]);
        let manifest = M::default().json();
        Fixture {
            bundle_sig: root.sign(bundle.as_bytes(), "trust bundle"),
            manifest_sig: sub.sign(manifest.as_bytes(), "manifest"),
            root,
            sub,
            bundle,
            manifest,
        }
    }

    fn root_pk(&self) -> PublicKey {
        PublicKey::from_file_bytes(self.root.public_file().as_bytes()).unwrap()
    }

    fn bundle(&self) -> trust::TrustBundle {
        verify_bundle(&self.root_pk(), self.bundle.as_bytes(), self.bundle_sig.as_bytes(), &policy()).unwrap()
    }

    /// Verifies `manifest` as signed by the fixture's release key.
    fn check(&self, manifest: &str, policy: &Policy) -> Result<Verified, Failure> {
        let sig = self.sub.sign(manifest.as_bytes(), "manifest");
        verify_manifest(&self.bundle(), manifest.as_bytes(), sig.as_bytes(), policy)
    }

    fn reason(&self, manifest: &str, policy: &Policy) -> Reason {
        self.check(manifest, policy).unwrap_err().reason
    }
}

fn policy() -> Policy {
    Policy {
        now: NOW,
        state: State { rollback_floor: 5, trust_epoch: 3 },
        product: PRODUCT.into(),
        channel: Some("stable".into()),
        installed_index: Some(6),
    }
}

#[test]
fn good_manifest_bundle_and_artifact() {
    let f = Fixture::new();
    let b = f.bundle();
    assert_eq!((b.epoch, b.keys.len(), b.revoked.len()), (3, 1, 0));
    let v = verify_manifest(&b, f.manifest.as_bytes(), f.manifest_sig.as_bytes(), &policy()).unwrap();
    assert_eq!(v.key_id.to_string(), f.sub.id_hex());
    let m = &v.manifest;
    assert_eq!((m.version.as_str(), m.rollback_index, m.min_rollback_index, m.trust_epoch), ("0.1.0", 7, 5, 3));
    assert_eq!(m.artifacts.iter().map(|a| a.role).collect::<Vec<_>>(), [Role::Iso, Role::Sbom, Role::Pack]);
    check_file(m, &format!("{PRODUCT}-base-0.1.0.iso"), &mut &ARTIFACT[..]).unwrap();
    // A fresh machine (no state, nothing installed, no channel followed) accepts it too.
    let fresh = Policy { state: State::default(), channel: None, installed_index: None, ..policy() };
    verify_manifest(&verify_bundle(&f.root_pk(), f.bundle.as_bytes(), f.bundle_sig.as_bytes(), &fresh).unwrap(), f.manifest.as_bytes(), f.manifest_sig.as_bytes(), &fresh).unwrap();
}

#[test]
fn wrong_key() {
    let f = Fixture::new();
    let stranger = TestKey::generate();
    // The bundle signed by a key that is not the root.
    let sig = stranger.sign(f.bundle.as_bytes(), "trust bundle");
    let e = verify_bundle(&f.root_pk(), f.bundle.as_bytes(), sig.as_bytes(), &policy()).unwrap_err();
    assert_eq!(e.reason, Reason::UntrustedKey, "{e}");
    // ... and by a key that only claims the root's id.
    let sig = TestKey::generate_with_id(f.root.id).sign(f.bundle.as_bytes(), "trust bundle");
    let e = verify_bundle(&f.root_pk(), f.bundle.as_bytes(), sig.as_bytes(), &policy()).unwrap_err();
    assert_eq!(e.reason, Reason::BadSignature, "{e}");
    // The manifest signed by a key the bundle does not list (the root itself included).
    for key in [&stranger, &f.root] {
        let sig = key.sign(f.manifest.as_bytes(), "manifest");
        let e = verify_manifest(&f.bundle(), f.manifest.as_bytes(), sig.as_bytes(), &policy()).unwrap_err();
        assert_eq!(e.reason, Reason::UntrustedKey, "{e}");
        assert!(e.detail.contains(&key.id_hex()), "{e}");
    }
    // ... and by a key that only claims a listed id.
    let sig = TestKey::generate_with_id(f.sub.id).sign(f.manifest.as_bytes(), "manifest");
    let e = verify_manifest(&f.bundle(), f.manifest.as_bytes(), sig.as_bytes(), &policy()).unwrap_err();
    assert_eq!(e.reason, Reason::BadSignature, "{e}");
}

#[test]
fn edited_file() {
    let f = Fixture::new();
    let edited = f.manifest.replace("\"rollback_index\": 7", "\"rollback_index\": 9");
    assert_ne!(edited, f.manifest);
    for data in [edited.as_bytes(), &f.manifest.as_bytes()[..f.manifest.len() - 1], b"", &[f.manifest.as_bytes(), b" "].concat()] {
        let e = verify_manifest(&f.bundle(), data, f.manifest_sig.as_bytes(), &policy()).unwrap_err();
        assert_eq!(e.reason, Reason::BadSignature, "{e}");
    }
    let edited = f.bundle.replace("\"epoch\": 3", "\"epoch\": 4");
    assert_ne!(edited, f.bundle);
    let e = verify_bundle(&f.root_pk(), edited.as_bytes(), f.bundle_sig.as_bytes(), &policy()).unwrap_err();
    assert_eq!(e.reason, Reason::BadSignature, "{e}");
    // A manifest signature does not pass for the bundle, nor the other way round.
    let e = verify_manifest(&f.bundle(), f.manifest.as_bytes(), f.bundle_sig.as_bytes(), &policy()).unwrap_err();
    assert_eq!(e.reason, Reason::UntrustedKey, "{e}");
}

#[test]
fn expired_valid_until() {
    let f = Fixture::new();
    let m = M { valid_until: "2026-12-24T23:59:59Z", ..M::default() }.json();
    let e = f.check(&m, &policy()).unwrap_err();
    assert_eq!(e.reason, Reason::Expired, "{e}");
    assert!(e.detail.contains("valid_until 2026-12-24T23:59:59Z"), "{e}");
    // The last second of validity still passes; the same manifest fails a second later.
    let m = M { valid_until: "2026-12-25T00:00:00Z", ..M::default() }.json();
    f.check(&m, &policy()).unwrap();
    assert_eq!(f.reason(&m, &Policy { now: NOW + 1, ..policy() }), Reason::Expired);
    // The bundle and the signing key expire as well.
    let late = Policy { now: time::parse_utc("2027-12-01T00:00:01Z").unwrap(), ..policy() };
    let e = verify_bundle(&f.root_pk(), f.bundle.as_bytes(), f.bundle_sig.as_bytes(), &late).unwrap_err();
    assert_eq!(e.reason, Reason::Expired, "{e}");
    let after_key = Policy { now: time::parse_utc("2027-03-01T00:00:01Z").unwrap(), ..policy() };
    let m = M { valid_until: "2027-06-01T00:00:00Z", ..M::default() }.json();
    let e = f.check(&m, &after_key).unwrap_err();
    assert_eq!(e.reason, Reason::Expired, "{e}");
    assert!(e.detail.contains("not_after"), "{e}");
}

#[test]
fn lower_rollback_index() {
    let f = Fixture::new();
    let floor = |n| Policy { state: State { rollback_floor: n, trust_epoch: 3 }, installed_index: None, ..policy() };
    f.check(&f.manifest, &floor(7)).unwrap();
    let e = f.check(&f.manifest, &floor(8)).unwrap_err();
    assert_eq!(e.reason, Reason::Rollback, "{e}");
    assert!(e.detail.contains("rollback_index 7") && e.detail.contains('8'), "{e}");
    // Below what is installed, with a floor that would allow it.
    let installed = |n| Policy { installed_index: Some(n), ..policy() };
    f.check(&f.manifest, &installed(7)).unwrap();
    assert_eq!(f.reason(&f.manifest, &installed(8)), Reason::Rollback);
    // A manifest whose own floor is above its index is refused as malformed.
    let m = M { min_rollback_index: 8, ..M::default() }.json();
    assert_eq!(f.reason(&m, &policy()), Reason::Malformed);
}

#[test]
fn lower_trust_epoch() {
    let f = Fixture::new();
    // A bundle older than the newest one this machine has recorded (a replayed bundle, for
    // instance one from before a key was revoked).
    let seen = Policy { state: State { rollback_floor: 5, trust_epoch: 4 }, ..policy() };
    let e = verify_bundle(&f.root_pk(), f.bundle.as_bytes(), f.bundle_sig.as_bytes(), &seen).unwrap_err();
    assert_eq!(e.reason, Reason::TrustEpoch, "{e}");
    assert!(e.detail.contains("epoch 3") && e.detail.contains('4'), "{e}");
    // A manifest that needs a newer bundle than the one at hand.
    let m = M { trust_epoch: 4, ..M::default() }.json();
    let e = f.check(&m, &policy()).unwrap_err();
    assert_eq!(e.reason, Reason::TrustEpoch, "{e}");
    // A manifest that asks for less than the bundle's epoch is fine.
    f.check(&M { trust_epoch: 2, ..M::default() }.json(), &policy()).unwrap();
}

#[test]
fn hash_mismatch() {
    let f = Fixture::new();
    let m = f.check(&f.manifest, &policy()).unwrap().manifest;
    let name = format!("{PRODUCT}-base-0.1.0.iso");
    let mut flipped = ARTIFACT.to_vec();
    flipped[3] ^= 1;
    let e = check_file(&m, &name, &mut &flipped[..]).unwrap_err();
    assert_eq!(e.reason, Reason::HashMismatch, "{e}");
    assert!(e.detail.contains(&sha(&flipped)) && e.detail.contains(&sha(ARTIFACT)), "{e}");
    for wrong_size in [&ARTIFACT[..ARTIFACT.len() - 1], &[ARTIFACT, b"x"].concat(), b""] {
        let e = check_file(&m, &name, &mut &wrong_size[..]).unwrap_err();
        assert_eq!(e.reason, Reason::HashMismatch, "{e}");
        assert!(e.detail.contains("size"), "{e}");
    }
    // An SBOM has no size in the manifest: only its hash decides.
    check_file(&m, "sbom.json", &mut &b"sbom"[..]).unwrap();
    assert_eq!(check_file(&m, "sbom.json", &mut &b"sbon"[..]).unwrap_err().reason, Reason::HashMismatch);
    assert_eq!(check_file(&m, "other.iso", &mut &ARTIFACT[..]).unwrap_err().reason, Reason::NotListed);
}

#[test]
fn revoked_key_and_revoked_version() {
    let f = Fixture::new();
    // A later bundle revokes the release key (still listed: the revocation wins) and lists a new one.
    let next = TestKey::generate();
    let bundle = bundle_json(&[(&f.sub, "2027-03-01T00:00:00Z"), (&next, "2027-06-01T00:00:00Z")], 4, "2027-12-01T00:00:00Z", &[f.sub.id_hex()]);
    let sig = f.root.sign(bundle.as_bytes(), "trust bundle");
    let b = verify_bundle(&f.root_pk(), bundle.as_bytes(), sig.as_bytes(), &policy()).unwrap();
    let e = verify_manifest(&b, f.manifest.as_bytes(), f.manifest_sig.as_bytes(), &policy()).unwrap_err();
    assert_eq!(e.reason, Reason::RevokedKey, "{e}");
    let sig = next.sign(f.manifest.as_bytes(), "manifest");
    verify_manifest(&b, f.manifest.as_bytes(), sig.as_bytes(), &policy()).unwrap();
    // A manifest that lists its own version as revoked.
    let m = M { revoked: r#""0.0.8", "0.1.0""#, ..M::default() }.json();
    assert_eq!(f.reason(&m, &policy()), Reason::RevokedVersion);
}

#[test]
fn wrong_product_and_channel() {
    let f = Fixture::new();
    let other = Policy { product: "otheros".into(), ..policy() };
    assert_eq!(verify_bundle(&f.root_pk(), f.bundle.as_bytes(), f.bundle_sig.as_bytes(), &other).unwrap_err().reason, Reason::WrongProduct);
    assert_eq!(f.reason(&f.manifest, &other), Reason::WrongProduct);
    assert_eq!(f.reason(&M { channel: "beta", ..M::default() }.json(), &policy()), Reason::WrongChannel);
}

/// A signed file is still read with suspicion: a release key in the wrong hands must not
/// get further than "malformed", and a value must never be able to carry a path, a new
/// line or a second meaning.
#[test]
fn signed_but_malformed_manifests() {
    let f = Fixture::new();
    let good = M::default().json();
    f.check(&good, &policy()).unwrap();
    let iso = format!("{PRODUCT}-base-0.1.0.iso");
    let cases: Vec<(String, &str)> = vec![
        (good.replace("\"schema\": 1", "\"schema\": 2"), "schema 2"),
        (good.replace("\"schema\": 1,", ""), "no \"schema\""),
        (good.replace("\"rollback_index\": 7", "\"rollback_index\": \"7\""), "not a non-negative integer"),
        (good.replace("\"rollback_index\": 7", "\"rollback_index\": 7.0"), "fractions"),
        (good.replace("\"rollback_index\": 7", "\"rollback_index\": -7"), "negative"),
        (good.replace("\"rollback_index\": 7", "\"rollback_index\": 99999999999999999999"), "too large"),
        (good.replace("\"trust_epoch\": 3", "\"trust_epoch\": 3, \"trust_epoch\": 0"), "duplicate key"),
        (good.replace("2027-01-25T00:00:00Z", "2027-01-25"), "not a UTC time"),
        (good.replace("2027-01-25T00:00:00Z", "2026-12-19T00:00:00Z"), "before released"),
        (good.replace(&iso, "../../etc/passwd"), "not a plain name"),
        (good.replace(&iso, "a\\nb"), "not a plain name"),
        (good.replace(&iso, "-rf"), "not a plain name"),
        (good.replace(&iso, ""), "not a plain name"),
        (good.replace("\"0.1.0\"", "\"0.1.0 x\""), "not a plain name"),
        (good.replace(&sha(ARTIFACT), &sha(ARTIFACT).to_uppercase()), "lower-case hex"),
        (good.replace(&sha(ARTIFACT), "abc"), "lower-case hex"),
        (good.replace("https://example.org/a.iso", "http://example.org/a.iso"), "https://"),
        (good.replace("https://example.org/a.iso", "https://example.org/a b"), "https://"),
        (good.replace("\"sbom.json\"", "\"fw.sqfs\""), "two different contents"),
        (good.replace("\"variants\": [", &format!("\"variants\": [ {{ \"name\": \"base\", \"sbom\": {{ \"name\": \"s\", \"sha256\": \"{}\" }} }},", sha(b"s"))), "listed twice"),
        (good.replace("\"variants\": [", "\"variants\": [ { \"name\": \"empty\" },"), "no artifact"),
        (good.replace("\"name\": \"base\",", "\"name\": \"base\", \"name\": \"base\","), "duplicate key"),
        ("[]".into(), "not an object"),
        ("{}".into(), "no \"schema\""),
        ("".into(), "unexpected end"),
        (format!("{good}{good}"), "after the document"),
        ("{\"schema\": 1, \"variants\": []}".into(), "variants is empty"),
    ];
    for (doc, why) in &cases {
        assert_ne!(doc, &good, "{why}");
        let e = f.check(doc, &policy()).expect_err(why);
        assert_eq!(e.reason, Reason::Malformed, "{why}: {e}");
        assert!(e.detail.contains(why), "{why}: {e}");
    }
    // Not UTF-8, and larger than the cap (the cap is checked before the signature).
    let bytes = [good.as_bytes(), b"\xff"].concat();
    let sig = f.sub.sign(&bytes, "manifest");
    let e = verify_manifest(&f.bundle(), &bytes, sig.as_bytes(), &policy()).unwrap_err();
    assert_eq!(e.reason, Reason::Malformed, "{e}");
    let big = vec![b' '; manifest::MAX_BYTES + 1];
    let e = verify_manifest(&f.bundle(), &big, f.manifest_sig.as_bytes(), &policy()).unwrap_err();
    assert!(e.reason == Reason::Malformed && e.detail.contains("larger"), "{e}");
    // An unknown member is ignored.
    let m = M { extra: ", \"future\": {\"x\": [1, 2]}", ..M::default() }.json();
    f.check(&m, &policy()).unwrap();
}

#[test]
fn signed_but_malformed_bundles() {
    let f = Fixture::new();
    let k = (&f.sub, "2027-03-01T00:00:00Z");
    let good = bundle_json(&[k], 3, "2027-12-01T00:00:00Z", &[]);
    let other = TestKey::generate();
    let cases: Vec<(String, &str)> = vec![
        (good.replace("\"schema\": 1", "\"schema\": 9"), "schema 9"),
        (good.replace(&f.sub.id_hex(), &other.id_hex()), "id is not the id of public_key"),
        (good.replace(&f.sub.public_base64(), "AAAA"), "not a minisign public key"),
        (bundle_json(&[k, k], 3, "2027-12-01T00:00:00Z", &[]), "listed twice"),
        (good.replace("\"revoked\": []", "\"revoked\": [\"xyz\"]"), "not a key id"),
        (good.replace(", \"revoked\": []", ""), "no \"revoked\""),
        (good.replace("\"epoch\": 3", "\"epoch\": \"3\""), "not a non-negative integer"),
        (good.replace("2027-03-01T00:00:00Z", "soon"), "not a UTC time"),
    ];
    for (doc, why) in &cases {
        assert_ne!(doc, &good, "{why}");
        let sig = f.root.sign(doc.as_bytes(), "trust bundle");
        let e = verify_bundle(&f.root_pk(), doc.as_bytes(), sig.as_bytes(), &policy()).expect_err(why);
        assert_eq!(e.reason, Reason::Malformed, "{why}: {e}");
        assert!(e.detail.contains(why), "{why}: {e}");
    }
}

/// Small deterministic generator for the mutation test (xorshift64).
struct Rng(u64);

impl Rng {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

/// Unsigned garbage: thousands of damaged copies of a good manifest and of a good
/// signature. None may panic, and no damaged manifest may verify.
#[test]
fn damaged_input_never_panics_and_never_verifies() {
    let f = Fixture::new();
    let bundle = f.bundle();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let damage = |rng: &mut Rng, data: &[u8]| -> Vec<u8> {
        let mut d = data.to_vec();
        match rng.next(4) {
            0 => d.truncate(rng.next(d.len())),
            1 => {
                let at = rng.next(d.len());
                d[at] ^= 1 << rng.next(8);
            }
            2 => {
                let at = rng.next(d.len());
                d.insert(at, rng.next(256) as u8);
            }
            _ => {
                let at = rng.next(d.len());
                d.remove(at);
            }
        }
        d
    };
    for _ in 0..3000 {
        let m = damage(&mut rng, f.manifest.as_bytes());
        assert!(verify_manifest(&bundle, &m, f.manifest_sig.as_bytes(), &policy()).is_err());
        let _ = Manifest::parse(&m);
        let _ = trust::TrustBundle::parse(&damage(&mut rng, f.bundle.as_bytes()));
        // A damaged signature either still is the same signature (the untrusted comment is
        // not signed, and base64 padding has spare bits minisign itself ignores) or fails.
        let s = damage(&mut rng, f.manifest_sig.as_bytes());
        let _ = verify_manifest(&bundle, f.manifest.as_bytes(), &s, &policy());
    }
    // Arbitrary bytes as every input at once.
    for len in [0usize, 1, 7, 64, 300, 5000] {
        let junk: Vec<u8> = (0..len).map(|_| rng.next(256) as u8).collect();
        assert!(verify_manifest(&bundle, &junk, &junk, &policy()).is_err());
        assert!(verify_bundle(&f.root_pk(), &junk, &junk, &policy()).is_err());
        assert!(PublicKey::from_file_bytes(&junk).is_err());
    }
}

#[test]
fn line_form_of_the_manifest() {
    let f = Fixture::new();
    let lines = f.check(&f.manifest, &policy()).unwrap().manifest.lines();
    let want = format!(
        "schema=1\nproduct={PRODUCT}\nchannel=stable\nversion=0.1.0\nreleased=2026-12-20T00:00:00Z\nrollback_index=7\n\
         min_rollback_index=5\nvalid_until=2027-01-25T00:00:00Z\ntrust_epoch=3\nmin_from=0.0.9\nalpine_branch=v3.25\n\
         lockfile_sha256={}\nsource_date_epoch=1798156800\nnotes_url=https://example.org/notes\n\
         artifact=base iso {PRODUCT}-base-0.1.0.iso {} {} -\nurl={PRODUCT}-base-0.1.0.iso https://example.org/a.iso\n\
         url={PRODUCT}-base-0.1.0.iso https://mirror.example.org/a.iso\nartifact=base sbom sbom.json - {} -\n\
         artifact=base pack fw.sqfs 4096 {} {}\nrevoked=0.0.8\nrevoked_pe_hash={}\n",
        sha(b"lock"),
        ARTIFACT.len(),
        sha(ARTIFACT),
        sha(b"sbom"),
        sha(b"pack"),
        sha(b"verity"),
        sha(b"pe")
    );
    assert_eq!(lines, want);
    // Every line is key=value with no control character and no empty field.
    for l in lines.lines() {
        let (k, v) = l.split_once('=').unwrap();
        assert!(!k.is_empty() && !v.is_empty() && !v.contains("  ") && l.bytes().all(|c| (0x20..0x7F).contains(&c)), "{l}");
    }
}

/// A directory under the system temporary directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("os-verify-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    fn file(&self, name: &str, content: &[u8]) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, content).unwrap();
        p.to_str().unwrap().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stored_state() {
    let t = TempDir::new();
    let dir = t.0.join("state");
    assert_eq!(State::load(&dir), Ok(State::default()));
    State { rollback_floor: 5, trust_epoch: 3 }.record(&dir).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("rollback-floor")).unwrap(), "5\n");
    assert_eq!(State::load(&dir), Ok(State { rollback_floor: 5, trust_epoch: 3 }));
    // Never lowered; each value moves on its own.
    State { rollback_floor: 4, trust_epoch: 9 }.record(&dir).unwrap();
    assert_eq!(State::load(&dir), Ok(State { rollback_floor: 5, trust_epoch: 9 }));
    assert!(!dir.join("trust-epoch.tmp").exists());
    // A damaged file is an error, not a fresh start.
    for bad in ["", "5", "five\n", "-1\n", "5\n5\n", " 5\n", "99999999999999999999999\n"] {
        std::fs::write(dir.join("trust-epoch"), bad).unwrap();
        assert!(State::load(&dir).is_err(), "{bad:?}");
        assert!(State { rollback_floor: 6, trust_epoch: 10 }.record(&dir).is_err());
    }
}

/// The command as a user runs it: the files on disk, the options, the exit status and the
/// one-line reason. (`test/os-verify.sh` does the same with the built binary and with the
/// real `minisign` as the signer.)
#[test]
fn command_line() {
    let f = Fixture::new();
    let t = TempDir::new();
    let iso = format!("{PRODUCT}-base-0.1.0.iso");
    let root = t.file("root.pub", f.root.public_file().as_bytes());
    let trust = t.file("trust.json", f.bundle.as_bytes());
    t.file("trust.json.minisig", f.bundle_sig.as_bytes());
    let manifest = t.file("stable.json", f.manifest.as_bytes());
    let sig = t.file("stable.json.minisig", f.manifest_sig.as_bytes());
    let artifact = t.file(&iso, ARTIFACT);
    let state = t.0.join("state").to_str().unwrap().to_string();
    // The fixture's options, each left out when the case gives its own.
    let run = |extra: &[&str], files: &[&str]| -> (u8, String, String) {
        let defaults = [("--root-key", root.as_str()), ("--trust", trust.as_str()), ("--state-dir", state.as_str()), ("--product", PRODUCT), ("--now", "2026-12-25T00:00:00Z")];
        let mut args: Vec<String> = Vec::new();
        for (flag, value) in defaults {
            if !extra.contains(&flag) {
                args.extend([flag.to_string(), value.to_string()]);
            }
        }
        args.extend(extra.iter().chain(files).map(|s| s.to_string()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = cli::run(&args, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let pair = [manifest.as_str(), sig.as_str()];

    let (code, out, err) = run(&["--file", &artifact, "--channel", "stable"], &pair);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert_eq!(
        out,
        format!("ok: {PRODUCT} stable 0.1.0: rollback_index 7, signed by key {}, trust bundle epoch 3, valid until 2027-01-25T00:00:00Z, 1 file(s) match\n", f.sub.id_hex())
    );
    let (code, out, _) = run(&["--print"], &pair);
    assert!(code == 0 && out.starts_with("schema=1\n") && out.contains("\nartifact=base iso "), "{out}");
    let (code, out, _) = run(&["--bundle-only"], &[]);
    assert_eq!((code, out.as_str()), (0, &*format!("ok: trust bundle of {PRODUCT}: epoch 3, 1 key(s), valid until 2027-12-01T00:00:00Z\n")));

    // Each failure: exit 1, nothing on stdout, one line that starts with the reason.
    let fails = |extra: &[&str], files: &[&str], reason: &str| {
        let (code, out, err) = run(extra, files);
        assert_eq!((code, out.as_str()), (1, ""), "{reason}: {err}");
        assert!(err.starts_with(&format!("os-verify: FAIL: {reason}: ")) && err.lines().count() == 1, "{reason}: {err}");
    };
    let other_root = t.file("other.pub", TestKey::generate().public_file().as_bytes());
    fails(&["--root-key", &other_root], &pair, "untrusted-key");
    let edited = t.file("edited.json", f.manifest.replace("0.1.0", "0.1.1").as_bytes());
    fails(&[], &[edited.as_str(), sig.as_str()], "bad-signature");
    fails(&["--now", "2027-01-25T00:00:01Z"], &pair, "expired");
    fails(&["--installed-index", "8"], &pair, "rollback");
    let mut flipped = ARTIFACT.to_vec();
    flipped[0] ^= 0x20;
    std::fs::create_dir(t.0.join("bad")).unwrap();
    let bad_artifact = t.file(&format!("bad/{iso}"), &flipped);
    fails(&["--file", &bad_artifact], &pair, "hash-mismatch");
    fails(&["--file", &manifest], &pair, "not-listed");
    fails(&["--channel", "beta"], &pair, "wrong-channel");
    fails(&["--product", "otheros"], &pair, "wrong-product");
    fails(&[], &[sig.as_str(), sig.as_str()], "bad-signature");
    fails(&[], &[manifest.as_str(), manifest.as_str()], "malformed");

    // --record raises the stored state; after it the same files still verify, an older
    // bundle and a manifest below the floor do not.
    assert_eq!(State::load(state.as_ref()), Ok(State::default()));
    assert_eq!(run(&["--record"], &pair).0, 0);
    assert_eq!(State::load(state.as_ref()), Ok(State { rollback_floor: 5, trust_epoch: 3 }));
    assert_eq!(run(&[], &pair).0, 0);
    std::fs::write(t.0.join("state/trust-epoch"), "4\n").unwrap();
    fails(&[], &pair, "trust-epoch");
    fails(&["--bundle-only"], &[], "trust-epoch");
    std::fs::write(t.0.join("state/trust-epoch"), "3\n").unwrap();
    std::fs::write(t.0.join("state/rollback-floor"), "8\n").unwrap();
    fails(&[], &pair, "rollback");

    // Usage and unreadable files: exit 2, never 0 or 1.
    std::fs::write(t.0.join("state/rollback-floor"), "junk").unwrap();
    for (extra, files) in [
        (&[][..], &pair[..]),                                  // damaged state file
        (&["--state-dir", "/nonexistent/x", "--frobnicate"], &pair[..]),
        (&["--now", "yesterday"], &pair[..]),
        (&["--now", "1", "--now", "2"], &pair[..]),
        (&["--installed-index", "x"], &pair[..]),
        (&["--channel"], &[][..]),
        (&[], &pair[..1]),
        (&["--bundle-only"], &pair[..]),
        (&["--bundle-only", "--print", "--state-dir", "/nonexistent/x"], &[][..]),
        (&["--state-dir", "/nonexistent/x"], &["/nonexistent/m.json", sig.as_str()][..]),
        (&["--state-dir", "/nonexistent/x", "--root-key", "/nonexistent/root.pub"], &pair[..]),
        (&["--state-dir", "/nonexistent/x", "--root-key", &manifest], &pair[..]),
        (&["--state-dir", "/nonexistent/x", "--file", "/nonexistent/a.iso"], &pair[..]),
    ] {
        let (code, out, err) = run(extra, files);
        assert_eq!((code, out.as_str()), (2, ""), "{extra:?}: {err}");
        assert!(err.starts_with("os-verify: ") && !err.contains("FAIL"), "{extra:?}: {err}");
    }
}

#[test]
fn help_man_page_and_product_id() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(cli::run(&["--help".to_string()], &mut out, &mut err), 0);
    let help = String::from_utf8(out).unwrap();
    assert_eq!(help, cli::help_text());
    assert!(help.lines().count() <= 25 && help.lines().all(|l| l.len() <= 120), "{help}");
    // The committed man page is the generated one.
    assert_eq!(cli::man_page(), include_str!("../../docs/man/os-verify.1"));
    for flag in ["--root-key", "--trust", "--trust-sig", "--state-dir", "--now", "--product", "--channel", "--installed-index", "--file", "--print", "--record", "--bundle-only"] {
        assert!(help.contains(flag), "{flag}");
        assert!(cli::man_page().contains(&flag.replace('-', "\\-")), "{flag}");
    }
    // Every reason the library can give is in the man page.
    for r in [
        Reason::Malformed, Reason::BadSignature, Reason::UntrustedKey, Reason::RevokedKey, Reason::Expired, Reason::Rollback, Reason::TrustEpoch,
        Reason::HashMismatch, Reason::NotListed, Reason::RevokedVersion, Reason::WrongProduct, Reason::WrongChannel, Reason::Unreadable,
    ] {
        assert!(cli::man_page().contains(&r.code().replace('-', "\\-")), "{}", r.code());
    }
    // The product id comes from os-release, never from this crate.
    assert_eq!(cli::os_release_id("NAME=\"X\"\nID=exampleos\nID_LIKE=alpine\n").as_deref(), Some("exampleos"));
    assert_eq!(cli::os_release_id("ID=\"exampleos\"\n").as_deref(), Some("exampleos"));
    assert_eq!(cli::os_release_id("NAME=x\nVERSION_ID=1\n"), None);
    assert_eq!(cli::os_release_id("ID=../etc\n"), None);
    assert_eq!(cli::os_release_id("ID=\n"), None);
}
