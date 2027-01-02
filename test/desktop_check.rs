//! What test/desktop.sh has Rust decide about a run of test/desktop.py (the machine is driven
//! there, and what was seen in it is printed as one `OBSERVED` line): that the scale of the
//! interface makes the text of a terminal grow once, and not twice (F133).
//!
//! Usage: desktop_check <log of test/desktop.py>
use std::process::ExitCode;

/// `OBSERVED foot: <rows> <columns> in <width of its window>`, at a scale of 1.25.
const MARK: &str = "OBSERVED foot: ";
/// The space sway.conf and foot.ini leave at both sides of the text together.
const BESIDE: f64 = 20.0;
/// Of a column of 12 points of the terminal's font, in the measure of the windows, whatever the
/// scale of the output: 9.6. With a font that grows with the scale as well it is more than 11.
const COLUMN: std::ops::Range<f64> = 9.0..10.5;

/// How wide a column is, of the one observation in the log.
fn column(log: &str) -> Result<f64, String> {
    let mut seen = log.lines().filter_map(|l| l.trim_end().strip_prefix(MARK));
    let one = seen.next().ok_or("the log has no line about foot")?;
    if seen.next().is_some() {
        return Err("the log has more than one line about foot".into());
    }
    let bad = || format!("not understood: {one:?}");
    let (size, width) = one.split_once(" in ").ok_or_else(bad)?;
    let (rows, columns) = size.split_once(' ').ok_or_else(bad)?;
    let (rows, columns): (u32, u32) = (rows.parse().map_err(|_| bad())?, columns.parse().map_err(|_| bad())?);
    let width: u32 = width.parse().map_err(|_| bad())?;
    if rows == 0 || columns == 0 || f64::from(width) <= BESIDE {
        return Err(bad());
    }
    Ok((f64::from(width) - BESIDE) / f64::from(columns))
}

fn judge(log: &str) -> Result<String, String> {
    let wide = column(log)?;
    if !COLUMN.contains(&wide) {
        return Err(format!("a column of the terminal is {wide:.2} wide, not {} to {}", COLUMN.start, COLUMN.end));
    }
    Ok(format!("a column of the terminal is {wide:.2} wide"))
}

fn main() -> ExitCode {
    let what = "its text grows with the scale once, and not twice";
    let said = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [path] => std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}")).and_then(|log| judge(&log)),
        _ => Err("usage: desktop_check <log of test/desktop.py>".into()),
    };
    match &said {
        Ok(why) => println!("ok   - {what}: {why}"),
        Err(why) => println!("FAIL - {what}: {why}"),
    }
    ExitCode::from(u8::from(said.is_err()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_font_of_the_generated_file_passes_and_one_scaled_twice_does_not() {
        // Both seen on the desktop at a scale of 1.25: 12 points, and 15 as it was before F133.
        assert!(judge("ok   - before\nOBSERVED foot: 51 104 in 1016\r\nok   - after\n").is_ok());
        assert!(judge("OBSERVED foot: 25 27 in 330\n").unwrap_err().contains("11.48"));
        assert!(judge("OBSERVED foot: 51 140 in 1016\n").is_err(), "a font that is too small");
    }

    #[test]
    fn a_log_without_one_clear_observation_fails() {
        for log in [
            "",
            "foot: 51 104 in 1016\n",
            "OBSERVED foot:  in 0\n",
            "OBSERVED foot: 51 in 1016\n",
            "OBSERVED foot: 51 0 in 1016\n",
            "OBSERVED foot: 0 104 in 1016\n",
            "OBSERVED foot: 51 104 in 20\n",
            "OBSERVED foot: 51 -104 in 1016\n",
            "OBSERVED foot: stty: cannot open in 1016\n",
            "OBSERVED foot: 51 104 in 1016\nOBSERVED foot: 51 104 in 1016\n",
        ] {
            assert!(judge(log).is_err(), "{log:?}");
        }
    }
}
