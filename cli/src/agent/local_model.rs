//! Local-model manifest and sizing policy (T06.3, D06.3).
//!
//! This module is pure: it consumes manifest text and actual MemTotal, not a
//! nominal VM size. It does not read files, verify a downloaded file, contact a
//! host or start a service. Arithmetic based on the design's KV-cache estimates
//! is not a measurement of llama-server's resident memory.

use std::collections::BTreeSet;

const GIB: u64 = 1024 * 1024 * 1024;

/// A row of the signed image's models.list. A syntactically valid digest is
/// not proof of the manifest's authenticity or of a matching model file.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Model<'a> {
    pub id: &'a str,
    pub repo: &'a str,
    pub file: &'a str,
    pub bytes: u64,
    pub sha256: &'a str,
    pub min_ram_gib: u64,
    pub license: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ManifestError {
    pub line: usize,
    pub reason: &'static str,
}

// Deliberately use simple ASCII components for names which will be displayed
// or used as path components. The manifest's file column names a local basename.
fn component(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        && !s.contains("..")
}

fn repository(s: &str) -> bool {
    s.split_once('/')
        .is_some_and(|(owner, name)| component(owner) && component(name))
}

fn positive_integer(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok().filter(|n| *n > 0)
}

/// Parse the seven fields specified by D06.3, with blank lines and whole-line
/// comments allowed. A repeated id or destination file cannot select two rows.
/// All errors refer to the first failing physical line; there is no partial result.
pub(super) fn parse_manifest(text: &str) -> Result<Vec<Model<'_>>, ManifestError> {
    let mut ids = BTreeSet::new();
    let mut files = BTreeSet::new();
    let mut models = Vec::new();

    for (index, line) in text.lines().enumerate() {
        let error = |reason| ManifestError {
            line: index + 1,
            reason,
        };
        if line.chars().any(|c| c.is_control() && c != '\t') {
            return Err(error("unexpected control character"));
        }
        let line = line.trim_matches(|c| matches!(c, ' ' | '\t'));
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_ascii_whitespace();
        let (
            Some(id),
            Some(repo),
            Some(file),
            Some(bytes),
            Some(sha256),
            Some(min_ram),
            Some(license),
            None,
        ) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        )
        else {
            return Err(error(
                "expected id repo file bytes sha256 min_ram_gib license",
            ));
        };

        if !component(id) {
            return Err(error("invalid model id"));
        }
        if !repository(repo) {
            return Err(error("expected repository owner/name"));
        }
        if !component(file) || !file.ends_with(".gguf") {
            return Err(error("expected GGUF basename"));
        }
        let bytes = positive_integer(bytes).ok_or_else(|| error("invalid model size in bytes"))?;
        if sha256.len() != 64 || !sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(error("expected 64 hexadecimal SHA-256 digits"));
        }
        let min_ram_gib = positive_integer(min_ram)
            .filter(|n| n.checked_mul(GIB).is_some())
            .ok_or_else(|| error("invalid minimum RAM in GiB"))?;
        if !component(license) {
            return Err(error("expected a license identifier"));
        }
        if !ids.insert(id) {
            return Err(error("duplicate model id"));
        }
        if !files.insert(file) {
            return Err(error("duplicate destination filename"));
        }
        models.push(Model {
            id,
            repo,
            file,
            bytes,
            sha256,
            min_ram_gib,
            license,
        });
    }
    Ok(models)
}

/// Read Linux's MemTotal in KiB from already-read meminfo text, converting
/// to bytes without rounding up to the nearest nominal GiB.
pub(super) fn memtotal_bytes(meminfo: &str) -> Result<u64, &'static str> {
    let mut total = None;
    for line in meminfo.lines() {
        let Some(value) = line.strip_prefix("MemTotal:") else {
            continue;
        };
        if total.is_some() {
            return Err("duplicate MemTotal");
        }
        if value.chars().any(|c| c.is_control() && c != '\t') {
            return Err("malformed MemTotal");
        }
        let mut fields = value.split_ascii_whitespace();
        total = match (fields.next(), fields.next(), fields.next()) {
            (Some(n), Some("kB"), None) => positive_integer(n).and_then(|n| n.checked_mul(1024)),
            _ => None,
        };
        if total.is_none() {
            return Err("malformed MemTotal");
        }
    }
    total.ok_or("missing MemTotal")
}

/// The D06.3 default model family (not an id or a verified download pin). The
/// design gives f16 per-token KV sizes for the first four rows and uses half
/// those values for its q8_0 estimate. The 64 GiB row lacks a precise per-token
/// value; do not convert the rounded estimate to seemingly exact metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tier {
    pub min_ram_gib: u64,
    pub family: &'static str,
    pub context_tokens: u64,
    pub q8_kv_bytes_per_token: Option<u64>,
}

const TIERS: [Tier; 5] = [
    Tier {
        min_ram_gib: 4,
        family: "Qwen3-1.7B",
        context_tokens: 8192,
        q8_kv_bytes_per_token: Some(114_688 / 2),
    },
    Tier {
        min_ram_gib: 8,
        family: "Qwen3-4B",
        context_tokens: 8192,
        q8_kv_bytes_per_token: Some(147_456 / 2),
    },
    Tier {
        min_ram_gib: 16,
        family: "Qwen3-8B",
        context_tokens: 16384,
        q8_kv_bytes_per_token: Some(147_456 / 2),
    },
    Tier {
        min_ram_gib: 32,
        family: "Qwen3-14B",
        context_tokens: 16384,
        q8_kv_bytes_per_token: Some(163_840 / 2),
    },
    Tier {
        min_ram_gib: 64,
        family: "Qwen3-32B",
        context_tokens: 16384,
        q8_kv_bytes_per_token: None,
    },
];

/// The largest eligible design row, independent of manifest availability.
pub(super) fn tier_for_memtotal(total: u64) -> Option<Tier> {
    TIERS
        .iter()
        .rev()
        .copied()
        .find(|row| row.min_ram_gib * GIB <= total)
}

/// Maximum whole-byte footprint strictly below 40% of actual MemTotal,
/// matching the D06.3 wording "under 40%". If the percentage is an integer,
/// equality is excluded; otherwise the floor is still strictly under it.
/// Widen before multiplication so even an extreme input cannot wrap.
pub(super) fn budget_bytes(total: u64) -> u64 {
    ((u128::from(total) * 2).saturating_sub(1) / 5) as u64
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Sizing {
    pub tier: Tier,
    pub budget: u64,
    pub estimated_kv_bytes: u64,
    pub estimated_total_bytes: u64,
}

impl Sizing {
    pub(super) fn fits_budget(&self) -> bool {
        self.estimated_total_bytes <= self.budget
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SizingError {
    BelowMinimumRam,
    MissingKvMetadata,
    MissingWeightSize,
    SizeOverflow,
}

/// Estimate the chosen *default family's* footprint using its weight size
/// from an independently established manifest pin. The caller must establish
/// that the pin describes that family and quantization; neither the model's id
/// nor the minimum RAM field alone identifies that architecture. Alternatives
/// need their own KV metadata. This returns neither a verified pin nor an RSS.
pub(super) fn estimate_default_sizing(
    total: u64,
    pinned_weight_bytes: u64,
) -> Result<Sizing, SizingError> {
    let tier = tier_for_memtotal(total).ok_or(SizingError::BelowMinimumRam)?;
    if pinned_weight_bytes == 0 {
        return Err(SizingError::MissingWeightSize);
    }
    let kv_per_token = tier
        .q8_kv_bytes_per_token
        .ok_or(SizingError::MissingKvMetadata)?;
    let estimated_kv_bytes = kv_per_token
        .checked_mul(tier.context_tokens)
        .ok_or(SizingError::SizeOverflow)?;
    let estimated_total_bytes = pinned_weight_bytes
        .checked_add(estimated_kv_bytes)
        .ok_or(SizingError::SizeOverflow)?;
    Ok(Sizing {
        tier,
        budget: budget_bytes(total),
        estimated_kv_bytes,
        estimated_total_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic parser fixtures, not a claim about a real model or its checksum.
    const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn row(id: &str, file: &str) -> String {
        format!("{id} example/model {file} 128 {DIGEST} 4 apache-2.0")
    }

    #[test]
    fn manifest_preserves_all_fields_and_ignores_blank_lines() {
        let one = row("example-1", "example-1.gguf");
        let two = row("example-2", "Example-2_Q4_K_M.gguf");
        let text = format!("# Models\r\n\t{one}\r\n\r\n{two}\n");
        let models = parse_manifest(&text).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(
            models[0],
            Model {
                id: "example-1",
                repo: "example/model",
                file: "example-1.gguf",
                bytes: 128,
                sha256: DIGEST,
                min_ram_gib: 4,
                license: "apache-2.0"
            }
        );
        assert_eq!(models[1].file, "Example-2_Q4_K_M.gguf");
        assert!(parse_manifest("# No pins yet\n\t\n").unwrap().is_empty());
    }

    #[test]
    fn rejects_wrong_fields_bad_components_and_controls() {
        let good = row("sample", "sample.gguf");
        for bad in [
            good.replace("sample example", "../sample example"),
            good.replace("sample example", "-sample example"),
            good.replace("example/model", "https://example/model"),
            good.replace("example/model", "example/model/path"),
            good.replace("example/model", "example/../model"),
            good.replace("sample.gguf", "../sample.gguf"),
            good.replace("sample.gguf", "path/sample.gguf"),
            good.replace("sample.gguf", "sample.gguf.tmp"),
            good.replace("sample.gguf", "sample\0.gguf"),
            good.replace("sample.gguf", "sample%2Fmodel.gguf"),
            good.replace("sample.gguf", "sample.gguf\u{000c}"),
            good.replace("apache-2.0", "two fields"),
            good.replace(" apache-2.0", ""),
        ] {
            let text = format!("# first line\n{bad}");
            assert_eq!(parse_manifest(&text).unwrap_err().line, 2, "{bad:?}");
        }
    }

    #[test]
    fn rejects_bad_numbers_and_digests_without_wrapping() {
        let good = row("sample", "sample.gguf");
        for size in ["0", "-1", "+128", "1.28", "18446744073709551616"] {
            let bad = good.replace(" 128 ", &format!(" {size} "));
            assert_eq!(
                parse_manifest(&bad).unwrap_err().reason,
                "invalid model size in bytes"
            );
        }
        for ram in ["0", "-1", "+4", "4.0", "18446744073709551615"] {
            let bad = good.replace(" 4 ", &format!(" {ram} "));
            assert_eq!(
                parse_manifest(&bad).unwrap_err().reason,
                "invalid minimum RAM in GiB"
            );
        }
        let nonhex = "g".repeat(64);
        for digest in ["sha256", &DIGEST[..63], nonhex.as_str()] {
            let bad = good.replace(DIGEST, digest);
            assert_eq!(
                parse_manifest(&bad).unwrap_err().reason,
                "expected 64 hexadecimal SHA-256 digits"
            );
        }
    }

    #[test]
    fn duplicate_rows_or_destination_files_cannot_be_ambiguous() {
        let first = row("same", "one.gguf");
        let both = format!("{first}\n{}", row("same", "two.gguf"));
        assert_eq!(
            parse_manifest(&both).unwrap_err(),
            ManifestError {
                line: 2,
                reason: "duplicate model id"
            }
        );
        let both = format!("{first}\n{}", row("different", "one.gguf"));
        assert_eq!(
            parse_manifest(&both).unwrap_err(),
            ManifestError {
                line: 2,
                reason: "duplicate destination filename"
            }
        );
    }

    #[test]
    fn actual_memtotal_not_nominal_hypervisor_ram() {
        const KIB_PER_GIB: u64 = GIB / 1024;
        assert_eq!(
            memtotal_bytes("MemTotal: 4194304 kB\nMemFree: 1 kB\n"),
            Ok(4 * GIB)
        );
        assert_eq!(memtotal_bytes("MemTotal: 8388608 kB"), Ok(8 * GIB));
        let below_4 = memtotal_bytes(&format!("MemTotal: {} kB\n", 4 * KIB_PER_GIB - 1)).unwrap();
        assert_eq!(tier_for_memtotal(below_4), None);
        for malformed in [
            "MemFree: 1 kB",
            "MemTotal: 0 kB",
            "MemTotal: -1 kB",
            "MemTotal: +1 kB",
            "MemTotal: 1024 MB",
            "MemTotal: 1024",
            "MemTotal: 1024 kB extra",
            "MemTotal: 18446744073709551615 kB",
            "MemTotal: 1 kB\nMemTotal: 1 kB",
        ] {
            assert!(memtotal_bytes(malformed).is_err(), "{malformed}");
        }
    }

    #[test]
    fn table_boundaries_choose_only_eligible_rows() {
        assert_eq!(tier_for_memtotal(0), None);
        assert_eq!(tier_for_memtotal(4 * GIB - 1), None);
        for (i, tier) in TIERS.iter().enumerate() {
            assert_eq!(tier_for_memtotal(tier.min_ram_gib * GIB), Some(*tier));
            assert_eq!(tier_for_memtotal(tier.min_ram_gib * GIB + 1), Some(*tier));
            if i > 0 {
                assert_eq!(
                    tier_for_memtotal(tier.min_ram_gib * GIB - 1),
                    Some(TIERS[i - 1])
                );
            }
        }
        assert_eq!(tier_for_memtotal(u64::MAX), Some(TIERS[4]));
    }

    #[test]
    fn exact_integer_budget_boundary_at_four_and_eight_gib() {
        for (ram, expected_kv) in [(4 * GIB, 469_762_048), (8 * GIB, 603_979_776)] {
            let cap = budget_bytes(ram);
            let max_weights = cap - expected_kv;
            let at = estimate_default_sizing(ram, max_weights).unwrap();
            assert_eq!(at.estimated_kv_bytes, expected_kv);
            assert_eq!(at.estimated_total_bytes, cap);
            assert!(at.fits_budget());
            assert!(estimate_default_sizing(ram, max_weights - 1)
                .unwrap()
                .fits_budget());
            assert!(!estimate_default_sizing(ram, max_weights + 1)
                .unwrap()
                .fits_budget());
        }
        assert_eq!(budget_bytes(4 * GIB), 1_717_986_918);
        assert_eq!(budget_bytes(8 * GIB), 3_435_973_836);
        assert_eq!(budget_bytes(u64::MAX), 7_378_697_629_483_820_645);
        // A byte-exact 40% is not "under" 40%. Isolate this case from
        // the fractional boundaries of 4 and 8 binary GiB.
        let ram = 4 * GIB + 4;
        let forty_percent = ram * 2 / 5;
        assert_eq!(ram * 2 % 5, 0);
        assert_eq!(budget_bytes(ram), forty_percent - 1);
        let weights_at_exactly_forty = forty_percent - 469_762_048;
        assert!(!estimate_default_sizing(ram, weights_at_exactly_forty)
            .unwrap()
            .fits_budget());
        assert!(estimate_default_sizing(ram, weights_at_exactly_forty - 1)
            .unwrap()
            .fits_budget());
        // A 1.8 billion-byte Q8 pin would not fit this default 4 GiB row even
        // with the design's optimistic cache estimate; no silent substitution.
        assert!(!estimate_default_sizing(4 * GIB, 1_800_000_000)
            .unwrap()
            .fits_budget());
    }

    #[test]
    fn larger_rows_and_unresolved_metadata_are_not_claimed_as_measurements() {
        assert_eq!(
            estimate_default_sizing(16 * GIB, 1)
                .unwrap()
                .estimated_kv_bytes,
            1_207_959_552
        );
        assert_eq!(
            estimate_default_sizing(32 * GIB, 1)
                .unwrap()
                .estimated_kv_bytes,
            1_342_177_280
        );
        assert_eq!(
            estimate_default_sizing(64 * GIB, 1),
            Err(SizingError::MissingKvMetadata)
        );
        assert_eq!(
            estimate_default_sizing(4 * GIB, 0),
            Err(SizingError::MissingWeightSize)
        );
        assert_eq!(
            estimate_default_sizing(4 * GIB - 1, 1),
            Err(SizingError::BelowMinimumRam)
        );
        assert_eq!(
            estimate_default_sizing(8 * GIB, u64::MAX),
            Err(SizingError::SizeOverflow)
        );
    }
}
