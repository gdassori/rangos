//! What an installed disk knows of the commands of the product, which no apk package owns (F148):
//! the seed of the catalogue is there, and it still knows the very files the installer copied.
use crate::machine::Machine;
use crate::Report;

/// What the installer copies to the PATH.
const OURS: [&str; 3] = ["ao", "rang", "vw"];

/// The commands that the output of `vw catalog build` names as left without an entry.
fn without(said: &str) -> Vec<&str> {
    let all = said.lines().find_map(|l| l.strip_prefix("without an entry: ")).unwrap_or("");
    all.split(", ").filter_map(|c| c.split_once(" (")).map(|(name, _)| name).collect()
}

/// How many commands it says it has built an entry for.
fn built(said: &str) -> Option<usize> {
    let (before, _) = said.lines().find(|l| l.starts_with("catalog: "))?.split_once(" built, ")?;
    before.rsplit(' ').next()?.parse().ok()
}

pub fn disk(m: &Machine, report: &mut Report) -> Result<(), String> {
    let run = |command: &str, secs: f64| m.end(m.start(command)?, secs);
    for name in OURS {
        let seed = run(&format!("vw catalog show {name}"), 20.0)?;
        report.check(&format!("F148: the catalogue knows {name} on the installed disk, before anything is built"), seed.told().contains(&format!("{name} \"")), &seed.told());
    }
    let build = run("vw catalog build", 240.0)?.told();
    let left: Vec<&str> = without(&build).into_iter().filter(|c| OURS.contains(c)).collect();
    report.check("F148: vw catalog build leaves none of them without an entry", built(&build).is_some() && left.is_empty(), &build);
    let found = run("vw catalog find remove package", 20.0)?.told();
    report.check("F148: vw catalog find remove package: ao is among them", found.contains("ao \""), &found);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = "catalog: 411 commands on the PATH, 409 with an entry (99.5%), 2 without; 12 built, 399 unchanged\nwithout an entry: ao (no-package), mystery (no-description)\n";

    #[test]
    fn the_output_of_a_build_is_read() {
        assert_eq!(without(SAID), ["ao", "mystery"]);
        assert_eq!(built(SAID), Some(12));
        assert!(without("catalog: 1 commands on the PATH, 1 with an entry (100.0%), 0 without; 0 built, 1 unchanged\n").is_empty());
        assert_eq!(built("vw catalog build: no output directory"), None);
    }
}
