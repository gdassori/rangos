//! Verifier for the release manifest and the trust bundle (T09.1; D09.2, D09.3, D09.6).
//!
//! The chain of trust is: the pinned **root** public key signs the **trust bundle**
//! (`trust.json`), which lists the release-signing keys in force; one of those keys signs
//! the **manifest** (`<channel>.json`), which lists the release artifacts with their sizes
//! and SHA-256. Signatures are detached minisign signatures (Ed25519, pre-hashed).
//!
//! Order of work, the same for both files: the signature is checked over the exact bytes
//! of the file **before** the file is parsed. Until then the only parsing done is of the
//! signature file itself (four short lines, two fixed-size base64 fields, see `minisig`),
//! so the JSON reader and every field check below only ever see bytes that a trusted key
//! signed. Sizes are capped before anything is read into memory.
//!
//! The verifier has no clock and no disk of its own: the caller passes the time and the
//! stored anti-rollback state in a [`Policy`], which is what makes the tests deterministic.
//! [`State::load`] and [`State::record`] are the on-disk form of that state.
//!
//! What stands behind this crate: unit tests, an end-to-end test against the real
//! `minisign`, and a functional review. It has not had a cryptographic audit; the
//! signature arithmetic is `minisign-verify`'s, unchanged.

pub mod cli;
pub mod json;
pub mod manifest;
pub mod minisig;
pub mod sha256;
pub mod time;
pub mod trust;

#[cfg(test)]
mod testkit;

use manifest::Manifest;
use minisig::{KeyId, PublicKey, Signature};
use std::fmt;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use trust::TrustBundle;

/// Why a verification failed. `code()` is the stable word printed first on the failure
/// line, for scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A file is too large, is not what its format says, or lacks a required field.
    Malformed,
    /// The signature is from the right key but does not match the file.
    BadSignature,
    /// The file is signed by a key that is not the trusted one (root) or not listed (bundle).
    UntrustedKey,
    /// The signing key is in the trust bundle's `revoked` list.
    RevokedKey,
    /// `valid_until` (manifest or bundle) or the signing key's `not_after` is in the past.
    Expired,
    /// `rollback_index` is below the stored floor or the installed index.
    Rollback,
    /// The bundle's epoch is below the highest recorded, or below what the manifest needs.
    TrustEpoch,
    /// A file's size or SHA-256 is not what the manifest lists.
    HashMismatch,
    /// A file to check is not an artifact of the manifest.
    NotListed,
    /// The manifest's own `revoked` list names its version.
    RevokedVersion,
    WrongProduct,
    WrongChannel,
    /// A file to check could not be read to its end.
    Unreadable,
}

impl Reason {
    pub fn code(self) -> &'static str {
        match self {
            Reason::Malformed => "malformed",
            Reason::BadSignature => "bad-signature",
            Reason::UntrustedKey => "untrusted-key",
            Reason::RevokedKey => "revoked-key",
            Reason::Expired => "expired",
            Reason::Rollback => "rollback",
            Reason::TrustEpoch => "trust-epoch",
            Reason::HashMismatch => "hash-mismatch",
            Reason::NotListed => "not-listed",
            Reason::RevokedVersion => "revoked-version",
            Reason::WrongProduct => "wrong-product",
            Reason::WrongChannel => "wrong-channel",
            Reason::Unreadable => "unreadable",
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Failure {
    pub reason: Reason,
    pub detail: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.reason.code(), self.detail)
    }
}

fn fail<T>(reason: Reason, detail: String) -> Result<T, Failure> {
    Err(Failure { reason, detail })
}

/// The anti-rollback state a machine keeps between verifications. A fresh machine has
/// both at 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Lowest `rollback_index` still accepted (the `min_rollback_index` of the last
    /// release recorded).
    pub rollback_floor: u64,
    /// Highest trust bundle `epoch` recorded.
    pub trust_epoch: u64,
}

const STATE_FILES: [&str; 2] = ["rollback-floor", "trust-epoch"];
const LOCK_FILE: &str = "lock";

fn read_counter(path: &Path) -> Result<u64, String> {
    let mut buf = Vec::new();
    match std::fs::File::open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("{}: {e}", path.display())),
        Ok(f) => f.take(64).read_to_end(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?,
    };
    std::str::from_utf8(&buf)
        .ok()
        .and_then(|s| s.strip_suffix('\n'))
        .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("{}: not a decimal number on one line", path.display()))
}

impl State {
    /// Reads `<dir>/rollback-floor` and `<dir>/trust-epoch` (a decimal number and a new
    /// line each). A file that does not exist counts as 0; a file that exists but cannot
    /// be read or is not a number is an error, never 0.
    pub fn load(dir: &Path) -> Result<State, String> {
        Ok(State {
            rollback_floor: read_counter(&dir.join(STATE_FILES[0]))?,
            trust_epoch: read_counter(&dir.join(STATE_FILES[1]))?,
        })
    }

    /// Raises the stored values to those of `self` where `self` is higher; never lowers
    /// one, also when several processes record at once.
    ///
    /// The whole of it (read the stored values, compare, replace) runs under an exclusive
    /// lock on `<dir>/lock`, which every writer takes and which the kernel drops if the
    /// holder dies. Each counter is written to a temporary file of this writer's own, synced
    /// and renamed over the old one, and the directory is synced after the renames: a reader
    /// (readers take no lock) sees the old or the new number, never a partial one. A failure
    /// leaves a counter at its old value; the two counters are separate files, so a failure
    /// on the second does not undo the first, which is already safe to keep since it only
    /// went up.
    pub fn record(&self, dir: &Path) -> Result<(), String> {
        let at = |what: &Path, e: std::io::Error| format!("{}: {e}", what.display());
        std::fs::create_dir_all(dir).map_err(|e| at(dir, e))?;
        let lock_path = dir.join(LOCK_FILE);
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path).map_err(|e| at(&lock_path, e))?;
        lock.lock().map_err(|e| at(&lock_path, e))?;
        // Read under the lock: what another writer recorded before us is in `old`.
        let old = State::load(dir)?;
        let mut renamed = false;
        for (name, new, was) in [
            (STATE_FILES[0], self.rollback_floor, old.rollback_floor),
            (STATE_FILES[1], self.trust_epoch, old.trust_epoch),
        ] {
            if new <= was {
                continue;
            }
            static SERIAL: AtomicU64 = AtomicU64::new(0);
            let tmp = dir.join(format!("{name}.{}.{}.tmp", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
            let dst = dir.join(name);
            let write = || -> std::io::Result<()> {
                use std::io::Write;
                // A file of that name can only be left over from a dead process with our id.
                let _ = std::fs::remove_file(&tmp);
                let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
                f.write_all(format!("{new}\n").as_bytes())?;
                f.sync_all()?;
                std::fs::rename(&tmp, &dst)
            };
            if let Err(e) = write() {
                let _ = std::fs::remove_file(&tmp);
                return Err(at(&dst, e));
            }
            renamed = true;
        }
        if renamed {
            std::fs::File::open(dir).and_then(|d| d.sync_all()).map_err(|e| at(dir, e))?;
        }
        Ok(())
        // `lock` is closed here, which releases it.
    }
}

/// Everything a verification depends on besides the files themselves.
#[derive(Clone, Debug)]
pub struct Policy {
    /// The current time, seconds since 1970 UTC.
    pub now: u64,
    pub state: State,
    /// The product the files must be for (PRODUCT_ID).
    pub product: String,
    /// The channel the manifest must be for, if the caller follows one.
    pub channel: Option<String>,
    /// The `rollback_index` of what is installed, if anything is.
    pub installed_index: Option<u64>,
}

/// Verifies the trust bundle `bundle` with its detached signature `sig` against the root
/// key, the recorded trust epoch and the clock.
pub fn verify_bundle(root: &PublicKey, bundle: &[u8], sig: &[u8], policy: &Policy) -> Result<TrustBundle, Failure> {
    if bundle.len() > trust::MAX_BYTES {
        return fail(Reason::Malformed, format!("trust bundle is larger than {} bytes", trust::MAX_BYTES));
    }
    let sig = Signature::parse(sig).map_err(|e| Failure { reason: Reason::Malformed, detail: format!("trust bundle signature: {e}") })?;
    if sig.key_id() != root.id() {
        return fail(
            Reason::UntrustedKey,
            format!("trust bundle is signed by key {}, not by the root key {}", sig.key_id(), root.id()),
        );
    }
    if !sig.verifies(root, bundle) {
        return fail(
            Reason::BadSignature,
            format!("trust bundle: the signature of root key {} does not match the file (edited, truncated or another key)", root.id()),
        );
    }
    // Signed by the root from here on.
    let b = TrustBundle::parse(bundle).map_err(|detail| Failure { reason: Reason::Malformed, detail })?;
    if b.product != policy.product {
        return fail(Reason::WrongProduct, format!("trust bundle is for product \"{}\", not \"{}\"", b.product, policy.product));
    }
    if b.epoch < policy.state.trust_epoch {
        return fail(
            Reason::TrustEpoch,
            format!("trust bundle epoch {} is below the highest epoch recorded here, {}", b.epoch, policy.state.trust_epoch),
        );
    }
    if b.valid_until < policy.now {
        return fail(
            Reason::Expired,
            format!("trust bundle valid_until {} is past (now {})", time::format_utc(b.valid_until), time::format_utc(policy.now)),
        );
    }
    Ok(b)
}

/// A manifest that passed every check, and the key that signed it.
#[derive(Debug)]
pub struct Verified {
    pub manifest: Manifest,
    pub key_id: KeyId,
}

/// Verifies the manifest `data` with its detached signature `sig` against a verified
/// trust bundle, the stored anti-rollback state and the clock.
pub fn verify_manifest(bundle: &TrustBundle, data: &[u8], sig: &[u8], policy: &Policy) -> Result<Verified, Failure> {
    if data.len() > manifest::MAX_BYTES {
        return fail(Reason::Malformed, format!("manifest is larger than {} bytes", manifest::MAX_BYTES));
    }
    let sig = Signature::parse(sig).map_err(|e| Failure { reason: Reason::Malformed, detail: format!("manifest signature: {e}") })?;
    let id = sig.key_id();
    if bundle.revoked.contains(&id) {
        return fail(Reason::RevokedKey, format!("manifest is signed by key {id}, which trust bundle epoch {} revokes", bundle.epoch));
    }
    let Some(sub) = bundle.keys.iter().find(|k| k.key.id() == id) else {
        return fail(Reason::UntrustedKey, format!("manifest is signed by key {id}, which trust bundle epoch {} does not list", bundle.epoch));
    };
    if !sig.verifies(&sub.key, data) {
        return fail(
            Reason::BadSignature,
            format!("manifest: the signature of key {id} does not match the file (edited, truncated or another key)"),
        );
    }
    // Signed by a listed key from here on.
    if sub.not_after < policy.now {
        return fail(
            Reason::Expired,
            format!("signing key {id} not_after {} is past (now {})", time::format_utc(sub.not_after), time::format_utc(policy.now)),
        );
    }
    let m = Manifest::parse(data).map_err(|detail| Failure { reason: Reason::Malformed, detail })?;
    if m.product != policy.product {
        return fail(Reason::WrongProduct, format!("manifest is for product \"{}\", not \"{}\"", m.product, policy.product));
    }
    if let Some(want) = &policy.channel {
        if &m.channel != want {
            return fail(Reason::WrongChannel, format!("manifest is for channel \"{}\", not \"{want}\"", m.channel));
        }
    }
    if m.valid_until < policy.now {
        return fail(
            Reason::Expired,
            format!("manifest valid_until {} is past (now {})", time::format_utc(m.valid_until), time::format_utc(policy.now)),
        );
    }
    if m.trust_epoch > bundle.epoch {
        return fail(
            Reason::TrustEpoch,
            format!("manifest needs trust_epoch {} or later, the trust bundle is epoch {}: a newer bundle is needed", m.trust_epoch, bundle.epoch),
        );
    }
    if m.rollback_index < policy.state.rollback_floor {
        return fail(
            Reason::Rollback,
            format!("manifest rollback_index {} is below the floor recorded here, {}", m.rollback_index, policy.state.rollback_floor),
        );
    }
    if let Some(installed) = policy.installed_index.filter(|&i| m.rollback_index < i) {
        return fail(Reason::Rollback, format!("manifest rollback_index {} is below the installed index {installed}", m.rollback_index));
    }
    if m.revoked.contains(&m.version) {
        return fail(Reason::RevokedVersion, format!("manifest revokes its own version {}", m.version));
    }
    Ok(Verified { manifest: m, key_id: id })
}

/// Checks the content read from `reader` against the manifest's artifact called `name`:
/// its size, then its SHA-256. Reads at most one byte more than the listed size.
pub fn check_file(m: &Manifest, name: &str, reader: &mut dyn Read) -> Result<(), Failure> {
    let Some(a) = m.artifacts.iter().find(|a| a.name == name) else {
        return fail(Reason::NotListed, format!("\"{}\" is not an artifact of the manifest", name.escape_default()));
    };
    let limit = a.size.map_or(u64::MAX, |s| s.saturating_add(1));
    let mut reader = reader.take(limit);
    let mut hash = sha256::Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hash.update(&buf[..n]);
                size += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return fail(Reason::Unreadable, format!("{name}: {e}")),
        }
    }
    if let Some(want) = a.size.filter(|&want| want != size) {
        let got = if size > want { format!("more than {want}") } else { size.to_string() };
        return fail(Reason::HashMismatch, format!("{name}: size is {got} bytes, the manifest says {want}"));
    }
    let got = sha256::hex(&hash.finish());
    if got != a.sha256 {
        return fail(Reason::HashMismatch, format!("{name}: sha256 is {got}, the manifest says {}", a.sha256));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
