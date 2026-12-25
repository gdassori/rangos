//! Timestamps of the signed files: UTC, to the second, written `YYYY-MM-DDTHH:MM:SSZ` (the
//! one form of RFC 3339 that needs no time zone table and compares as text). Internally a
//! count of seconds since 1970-01-01T00:00:00Z.

fn digits(b: &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for &c in b {
        if !c.is_ascii_digit() {
            return None;
        }
        n = n * 10 + u64::from(c - b'0');
    }
    Some(n)
}

fn is_leap(y: u64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: u64, m: u64) -> u64 {
    match m {
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 31,
    }
}

/// Parses `YYYY-MM-DDTHH:MM:SSZ` (years 1970 to 9999, no leap second) to seconds since 1970.
pub fn parse_utc(s: &str) -> Result<u64, String> {
    let bad = || format!("\"{}\" is not a UTC time like 2027-01-31T00:00:00Z", s.escape_default());
    let b = s.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' || b[19] != b'Z' {
        return Err(bad());
    }
    let f = |r: std::ops::Range<usize>| digits(&b[r]);
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(sec)) =
        (f(0..4), f(5..7), f(8..10), f(11..13), f(14..16), f(17..19))
    else {
        return Err(bad());
    };
    if y < 1970 || !(1..=12).contains(&mo) || d < 1 || d > days_in_month(y, mo) || h > 23 || mi > 59 || sec > 59 {
        return Err(bad());
    }
    // Days from 1970-01-01 to y-mo-d: the days-from-civil algorithm, with the year starting
    // in March so that the leap day is the last day of the year.
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = yy / 400;
    let yoe = yy - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Ok(days * 86_400 + h * 3600 + mi * 60 + sec)
}

/// The inverse of [`parse_utc`]. A time after the year 9999 is written `@<seconds>`.
pub fn format_utc(t: u64) -> String {
    let days = t / 86_400;
    let rem = t % 86_400;
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    if y > 9999 {
        return format!("@{t}");
    }
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_times() {
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Ok(0));
        assert_eq!(parse_utc("2000-02-29T12:00:00Z"), Ok(951_825_600));
        assert_eq!(parse_utc("2026-12-25T00:00:00Z"), Ok(1_798_156_800));
        assert_eq!(parse_utc("9999-12-31T23:59:59Z"), Ok(253_402_300_799));
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(u64::MAX), format!("@{}", u64::MAX));
    }

    #[test]
    fn round_trip() {
        // Every 100,003 seconds over about 250 years: all months, leap years, 2100.
        let mut t = 0u64;
        while t < 8_000_000_000 {
            assert_eq!(parse_utc(&format_utc(t)), Ok(t));
            t += 100_003;
        }
    }

    #[test]
    fn refuses_other_forms() {
        for bad in [
            "", "2027-01-31", "2027-01-31T00:00:00", "2027-01-31T00:00:00+00:00", "2027-01-31t00:00:00Z",
            "2027-02-29T00:00:00Z", "2027-13-01T00:00:00Z", "2027-00-10T00:00:00Z", "2027-01-00T00:00:00Z",
            "2027-01-31T24:00:00Z", "2027-01-31T00:60:00Z", "2027-01-31T23:59:60Z", "1969-12-31T23:59:59Z",
            "2027-01-31T00:00:0+Z", "+027-01-31T00:00:00Z", "2027-01-31T00:00:00Z ", "２027-01-31T00:00:00Z",
        ] {
            assert!(parse_utc(bad).is_err(), "{bad}");
        }
    }
}
