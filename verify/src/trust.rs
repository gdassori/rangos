//! The trust bundle `trust.json` (D09.3): the list of release-signing keys in force, signed
//! by the root key. Read only after its signature has been checked.
//!
//! ```json
//! {
//!   "schema": 1,
//!   "product": "<PRODUCT_ID>",
//!   "epoch": 3,
//!   "valid_until": "2027-12-01T00:00:00Z",
//!   "keys": [
//!     { "id": "E7620F1842B4E81F", "public_key": "<minisign base64>", "not_after": "2027-03-01T00:00:00Z" }
//!   ],
//!   "revoked": [ "0123456789ABCDEF" ]
//! }
//! ```
//! `epoch` only grows: a client refuses a bundle below the highest epoch it has recorded.
//! `keys[].id` repeats the id inside `public_key` (the two must agree); it is there so that
//! a person can match the bundle against `revoked` and against what `minisign` prints.
//! A key id in `revoked` is refused even if `keys` still lists it. Unknown members are
//! ignored, so that a later bundle can add one without breaking this reader.

use crate::json::{self, Value};
use crate::minisig::{KeyId, PublicKey};
use crate::time;

/// Largest trust bundle read.
pub const MAX_BYTES: usize = 256 * 1024;
pub const SCHEMA: u64 = 1;
const MAX_KEYS: usize = 16;
const MAX_REVOKED: usize = 1024;

#[derive(Clone, Debug)]
pub struct SubKey {
    pub key: PublicKey,
    pub not_after: u64,
}

#[derive(Clone, Debug)]
pub struct TrustBundle {
    pub product: String,
    pub epoch: u64,
    pub valid_until: u64,
    pub keys: Vec<SubKey>,
    pub revoked: Vec<KeyId>,
}

impl TrustBundle {
    pub fn parse(bytes: &[u8]) -> Result<TrustBundle, String> {
        let doc = json::parse(bytes)?;
        let f = doc.fields("trust bundle")?;
        let schema = f.int("schema")?;
        if schema != SCHEMA {
            return Err(format!("trust bundle: schema {schema} is not supported (this reader knows {SCHEMA})"));
        }
        let product = crate::manifest::token(f.str("product")?, "trust bundle: product")?.to_string();
        let epoch = f.int("epoch")?;
        let valid_until = time::parse_utc(f.str("valid_until")?).map_err(|e| format!("trust bundle: valid_until: {e}"))?;
        let mut keys: Vec<SubKey> = Vec::new();
        for (i, k) in f.arr("keys", MAX_KEYS)?.iter().enumerate() {
            let kf = k.fields(&format!("trust bundle: keys[{i}]"))?;
            let key = PublicKey::from_base64(kf.str("public_key")?).map_err(|e| format!("{}: public_key: {e}", kf.what))?;
            if KeyId::parse(kf.str("id")?) != Some(key.id()) {
                return Err(format!("{}: id is not the id of public_key ({})", kf.what, key.id()));
            }
            if keys.iter().any(|o| o.key.id() == key.id()) {
                return Err(format!("{}: key id {} is listed twice", kf.what, key.id()));
            }
            let not_after = time::parse_utc(kf.str("not_after")?).map_err(|e| format!("{}: not_after: {e}", kf.what))?;
            keys.push(SubKey { key, not_after });
        }
        let mut revoked = Vec::new();
        for r in f.arr("revoked", MAX_REVOKED)? {
            match r {
                Value::Str(s) => revoked.push(KeyId::parse(s).ok_or("trust bundle: revoked: not a key id (16 upper-case hex digits)")?),
                _ => return Err("trust bundle: revoked: not a string".into()),
            }
        }
        Ok(TrustBundle { product, epoch, valid_until, keys, revoked })
    }
}
