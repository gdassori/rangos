//! The release manifest `<channel>.json` (D09.6). Read only after its signature has been
//! checked.
//!
//! ```json
//! {
//!   "schema": 1,
//!   "product": "<PRODUCT_ID>",
//!   "channel": "stable",
//!   "version": "0.1.0",
//!   "released": "2026-12-25T00:00:00Z",
//!   "rollback_index": 7,
//!   "min_rollback_index": 5,
//!   "min_from": "0.0.9",
//!   "valid_until": "2027-01-25T00:00:00Z",
//!   "trust_epoch": 3,
//!   "variants": [
//!     { "name": "base",
//!       "iso":   { "name": "...", "size": 1, "sha256": "<64 hex>", "urls": ["https://..."] },
//!       "uki":   { "name": "...", "size": 1, "sha256": "<64 hex>", "urls": ["https://..."] },
//!       "packs": [ { "name": "...", "size": 1, "sha256": "<64 hex>", "verity_root_hash": "<64 hex>", "urls": [] } ],
//!       "sbom":  { "name": "...", "sha256": "<64 hex>" } }
//!   ],
//!   "revoked": ["0.0.8"],
//!   "revoked_pe_hashes": ["<64 hex>"],
//!   "built_with": { "alpine_branch": "v3.25", "lockfile_sha256": "<64 hex>", "source_date_epoch": 1798156800 },
//!   "notes_url": "https://..."
//! }
//! ```
//! Required: `schema`, `product`, `channel`, `version`, `released`, `rollback_index`,
//! `min_rollback_index`, `valid_until`, `trust_epoch` and `variants` with at least one
//! artifact in each. The rest is optional. Unknown members are ignored, so that a later
//! manifest can add one without breaking this reader; a change of meaning needs a new
//! `schema`.
//!
//! Every name, version and hash is a short token of `A-Z a-z 0-9 . _ + -` that does not
//! start with `.` or `-`, and a URL is `https://` followed by printable ASCII. So a value
//! can be printed on a line, used as a file name or passed to a shell without quoting
//! surprises, and the line-oriented form (`lines`) cannot be forged from inside a value.

use crate::json::{Fields, Value};
use crate::time;

/// Largest manifest read.
pub const MAX_BYTES: usize = 1024 * 1024;
pub const SCHEMA: u64 = 1;
const MAX_VARIANTS: usize = 64;
const MAX_PACKS: usize = 64;
const MAX_URLS: usize = 16;
const MAX_REVOKED: usize = 4096;

/// What an artifact is to its variant. `Iso` is the installer image, the artifact a
/// release has since the manifest was narrowed to the ISO release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Iso,
    Uki,
    Pack,
    Sbom,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Iso => "iso",
            Role::Uki => "uki",
            Role::Pack => "pack",
            Role::Sbom => "sbom",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Artifact {
    pub variant: String,
    pub role: Role,
    pub name: String,
    /// Absent only for an SBOM.
    pub size: Option<u64>,
    pub sha256: String,
    pub verity_root_hash: Option<String>,
    pub urls: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub product: String,
    pub channel: String,
    pub version: String,
    pub released: u64,
    pub rollback_index: u64,
    pub min_rollback_index: u64,
    pub min_from: Option<String>,
    pub valid_until: u64,
    pub trust_epoch: u64,
    pub artifacts: Vec<Artifact>,
    pub revoked: Vec<String>,
    pub revoked_pe_hashes: Vec<String>,
    pub alpine_branch: Option<String>,
    pub lockfile_sha256: Option<String>,
    pub source_date_epoch: Option<u64>,
    pub notes_url: Option<String>,
}

/// A name, version or channel: 1 to 128 of `A-Z a-z 0-9 . _ + -`, not starting with `.` or `-`.
pub fn token<'a>(s: &'a str, what: &str) -> Result<&'a str, String> {
    let ok = !s.is_empty()
        && s.len() <= 128
        && !s.starts_with(['.', '-'])
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'));
    if ok { Ok(s) } else { Err(format!("{what}: not a plain name (A-Z a-z 0-9 . _ + -, at most 128, not starting with . or -)")) }
}

fn sha256_hex<'a>(s: &'a str, what: &str) -> Result<&'a str, String> {
    if s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
        Ok(s)
    } else {
        Err(format!("{what}: not 64 lower-case hex digits"))
    }
}

fn url<'a>(s: &'a str, what: &str) -> Result<&'a str, String> {
    let ok = s.len() <= 2048 && s.len() > 8 && s.starts_with("https://") && s.bytes().all(|c| (0x21..=0x7E).contains(&c));
    if ok { Ok(s) } else { Err(format!("{what}: not an https:// URL of printable ASCII")) }
}

fn strings<'a>(items: &'a [Value], what: &str) -> Result<Vec<&'a str>, String> {
    items
        .iter()
        .map(|v| match v {
            Value::Str(s) => Ok(s.as_str()),
            _ => Err(format!("{what}: not a string")),
        })
        .collect()
}

fn artifact(v: &Value, variant: &str, role: Role, what: &str) -> Result<Artifact, String> {
    let f = v.fields(what)?;
    let size = if role == Role::Sbom { f.opt_int("size")? } else { Some(f.int("size")?) };
    let verity_root_hash = match f.opt_str("verity_root_hash")? {
        Some(h) => Some(sha256_hex(h, &format!("{what}: verity_root_hash"))?.to_string()),
        None => None,
    };
    let mut urls = Vec::new();
    for u in strings(f.opt_arr("urls", MAX_URLS)?, &format!("{what}: urls"))? {
        urls.push(url(u, &format!("{what}: urls"))?.to_string());
    }
    Ok(Artifact {
        variant: variant.to_string(),
        role,
        name: token(f.str("name")?, &format!("{what}: name"))?.to_string(),
        size,
        sha256: sha256_hex(f.str("sha256")?, &format!("{what}: sha256"))?.to_string(),
        verity_root_hash,
        urls,
    })
}

fn timestamp(f: &Fields<'_>, key: &str) -> Result<u64, String> {
    time::parse_utc(f.str(key)?).map_err(|e| format!("manifest: {key}: {e}"))
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Manifest, String> {
        let doc = crate::json::parse(bytes)?;
        let f = doc.fields("manifest")?;
        let schema = f.int("schema")?;
        if schema != SCHEMA {
            return Err(format!("manifest: schema {schema} is not supported (this reader knows {SCHEMA})"));
        }
        let mut artifacts: Vec<Artifact> = Vec::new();
        let mut variant_names: Vec<&str> = Vec::new();
        let variants = f.arr("variants", MAX_VARIANTS)?;
        if variants.is_empty() {
            return Err("manifest: variants is empty".into());
        }
        for (i, v) in variants.iter().enumerate() {
            let what = format!("manifest: variants[{i}]");
            let vf = v.fields(&what)?;
            let name = token(vf.str("name")?, &format!("{what}: name"))?;
            if variant_names.contains(&name) {
                return Err(format!("{what}: variant \"{name}\" is listed twice"));
            }
            variant_names.push(name);
            let before = artifacts.len();
            for (key, role) in [("iso", Role::Iso), ("uki", Role::Uki), ("sbom", Role::Sbom)] {
                if let Some(a) = vf.get(key) {
                    artifacts.push(artifact(a, name, role, &format!("{what}: {key}"))?);
                }
            }
            for (j, p) in vf.opt_arr("packs", MAX_PACKS)?.iter().enumerate() {
                artifacts.push(artifact(p, name, Role::Pack, &format!("{what}: packs[{j}]"))?);
            }
            if artifacts.len() == before {
                return Err(format!("{what}: no artifact (iso, uki, packs or sbom)"));
            }
        }
        // One name, one content: a file is checked by its name, so two entries with the same
        // name must not disagree (the same SBOM or pack may be listed by several variants).
        for (i, a) in artifacts.iter().enumerate() {
            if let Some(b) = artifacts[..i].iter().find(|b| b.name == a.name && (b.sha256 != a.sha256 || b.size != a.size)) {
                return Err(format!("manifest: \"{}\" is listed with two different contents ({} and {})", a.name, b.variant, a.variant));
            }
        }
        let mut revoked = Vec::new();
        for r in strings(f.opt_arr("revoked", MAX_REVOKED)?, "manifest: revoked")? {
            revoked.push(token(r, "manifest: revoked")?.to_string());
        }
        let mut revoked_pe_hashes = Vec::new();
        for r in strings(f.opt_arr("revoked_pe_hashes", MAX_REVOKED)?, "manifest: revoked_pe_hashes")? {
            revoked_pe_hashes.push(sha256_hex(r, "manifest: revoked_pe_hashes")?.to_string());
        }
        let (mut alpine_branch, mut lockfile_sha256, mut source_date_epoch) = (None, None, None);
        if let Some(b) = f.get("built_with") {
            let bf = b.fields("manifest: built_with")?;
            if let Some(s) = bf.opt_str("alpine_branch")? {
                alpine_branch = Some(token(s, "manifest: built_with: alpine_branch")?.to_string());
            }
            if let Some(s) = bf.opt_str("lockfile_sha256")? {
                lockfile_sha256 = Some(sha256_hex(s, "manifest: built_with: lockfile_sha256")?.to_string());
            }
            source_date_epoch = bf.opt_int("source_date_epoch")?;
        }
        let m = Manifest {
            product: token(f.str("product")?, "manifest: product")?.to_string(),
            channel: token(f.str("channel")?, "manifest: channel")?.to_string(),
            version: token(f.str("version")?, "manifest: version")?.to_string(),
            released: timestamp(&f, "released")?,
            rollback_index: f.int("rollback_index")?,
            min_rollback_index: f.int("min_rollback_index")?,
            min_from: match f.opt_str("min_from")? {
                Some(s) => Some(token(s, "manifest: min_from")?.to_string()),
                None => None,
            },
            valid_until: timestamp(&f, "valid_until")?,
            trust_epoch: f.int("trust_epoch")?,
            artifacts,
            revoked,
            revoked_pe_hashes,
            alpine_branch,
            lockfile_sha256,
            source_date_epoch,
            notes_url: match f.opt_str("notes_url")? {
                Some(s) => Some(url(s, "manifest: notes_url")?.to_string()),
                None => None,
            },
        };
        if m.min_rollback_index > m.rollback_index {
            return Err(format!(
                "manifest: min_rollback_index {} is above its own rollback_index {}",
                m.min_rollback_index, m.rollback_index
            ));
        }
        if m.valid_until < m.released {
            return Err("manifest: valid_until is before released".into());
        }
        Ok(m)
    }

    /// The line-oriented form of D09.6 for shell consumers: one `key=value` per line, no
    /// quoting, every value free of white space (see the module text). Derived from the
    /// verified JSON, never a format of its own. An artifact line is
    /// `artifact=<variant> <role> <name> <size or -> <sha256> <verity root hash or ->`;
    /// a URL line is `url=<artifact name> <url>`, in the manifest's order of preference.
    pub fn lines(&self) -> String {
        let mut s = format!(
            "schema={SCHEMA}\nproduct={}\nchannel={}\nversion={}\nreleased={}\nrollback_index={}\nmin_rollback_index={}\nvalid_until={}\ntrust_epoch={}\n",
            self.product,
            self.channel,
            self.version,
            time::format_utc(self.released),
            self.rollback_index,
            self.min_rollback_index,
            time::format_utc(self.valid_until),
            self.trust_epoch
        );
        let mut opt = |key: &str, v: Option<String>| {
            if let Some(v) = v {
                s += &format!("{key}={v}\n");
            }
        };
        opt("min_from", self.min_from.clone());
        opt("alpine_branch", self.alpine_branch.clone());
        opt("lockfile_sha256", self.lockfile_sha256.clone());
        opt("source_date_epoch", self.source_date_epoch.map(|n| n.to_string()));
        opt("notes_url", self.notes_url.clone());
        for a in &self.artifacts {
            s += &format!(
                "artifact={} {} {} {} {} {}\n",
                a.variant,
                a.role.name(),
                a.name,
                a.size.map_or("-".to_string(), |n| n.to_string()),
                a.sha256,
                a.verity_root_hash.as_deref().unwrap_or("-")
            );
            for u in &a.urls {
                s += &format!("url={} {}\n", a.name, u);
            }
        }
        for r in &self.revoked {
            s += &format!("revoked={r}\n");
        }
        for r in &self.revoked_pe_hashes {
            s += &format!("revoked_pe_hash={r}\n");
        }
        s
    }
}
