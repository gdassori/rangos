use super::*;

const PALETTE: &str = include_str!("../../../../cli/data/theme.palette");

/// The launcher with its field and the status line, on a screen of 2560x1440 (scale 2):
/// x0, y0, x1, y1.
const LAUNCHER: [(i64, i64, i64, i64); 2] = [(580, 300, 1980, 1080), (840, 1330, 1720, 1410)];
/// The middle that stays the ground colour.
const MIDDLE: (i64, i64, i64, i64) = (640, 360, 1920, 1080);

fn reach(s: &Shape) -> (i64, i64, i64, i64) {
    let (x, y, r) = match *s {
        Shape::Disc { x, y, r, .. } => (x, y, r),
        Shape::Ring { x, y, r, width, .. } | Shape::Arc { x, y, r, width, .. } => (x, y, r + width / 2),
    };
    (x - r, y - r, x + r, y + r)
}

#[test]
fn the_raft_is_the_one_that_was_chosen() {
    // The picture the owner saw: fourteen discs, to a tenth of a pixel.
    let seen = [
        (1600, 1400, 2000), (4637, -215, 1360), (92, 4492, 1360), (2406, 4330, 880), (4195, 1765, 540),
        (7437, -215, 1360), (3934, 3242, 880), (4087, 5078, 880), (1761, 6103, 880), (5962, 1256, 540),
        (80, 6852, 880), (3638, 7467, 1360), (9405, 1014, 880), (1663, 7605, 540),
    ];
    let discs: Vec<_> = raft(SEED).iter().map(|d| (tenths(d.x), tenths(d.y), tenths(d.r))).collect();
    assert_eq!(discs, seen);
}

#[test]
fn fourteen_discs_with_ground_between_them() {
    let discs = raft(SEED);
    assert_eq!(discs.len(), 14);
    for (i, a) in discs.iter().enumerate() {
        for b in &discs[i + 1..] {
            assert!(far(a.x, a.y, b.x, b.y) >= a.r + b.r + GAP - 0.01, "{a:?} and {b:?} are too near");
        }
        assert!(a.x + a.r < LEFT || a.y + a.r < TOP, "{a:?} is in the middle");
    }
    // A raft, not scattered discs: every disc has a neighbour at the gap.
    for a in &discs {
        assert!(discs.iter().any(|b| a != b && far(a.x, a.y, b.x, b.y) <= a.r + b.r + GAP + 0.01));
    }
}

#[test]
fn six_eggs_in_their_pocket_that_point_nowhere() {
    let discs = raft(SEED);
    let eggs = eggs(&discs);
    assert_eq!(eggs.len(), 6);
    for &(x, y) in &eggs {
        for d in &discs {
            assert!(far(x, y, d.x, d.y) >= d.r + EGG + 4.0, "an egg touches {d:?}");
        }
        assert!(far(x, y, EGGS_NEAR.0, EGGS_NEAR.1) < 60.0);
    }
    for (i, a) in eggs.iter().enumerate() {
        for b in &eggs[i + 1..] {
            assert!(far(a.0, a.1, b.0, b.1) >= 2.0 * EGG + 1.0, "two eggs touch");
        }
    }
    // An arrow has a line through it that mirrors the group. This one has none: for every
    // direction some egg has no partner on the other side.
    let n = eggs.len() as f64;
    let (mx, my) = (eggs.iter().map(|p| p.0).sum::<f64>() / n, eggs.iter().map(|p| p.1).sum::<f64>() / n);
    for step in 0..180 {
        let a = step as f64 * PI / 180.0;
        let (c, s) = (cos(2.0 * a), sin(2.0 * a));
        let mirrored = eggs.iter().all(|p| {
            let (x, y) = (p.0 - mx, p.1 - my);
            let (rx, ry) = (x * c + y * s + mx, x * s - y * c + my);
            eggs.iter().any(|q| far(q.0, q.1, rx, ry) < EGG * 0.6)
        });
        assert!(!mirrored, "the eggs mirror about the direction of {step} degrees");
    }
}

#[test]
fn nothing_in_the_middle_or_in_the_launchers_place() {
    for theme in THEMES {
        let p = palette(PALETTE, theme).unwrap();
        let shapes = shapes(SEED, theme, &p);
        for s in &shapes {
            let (x0, y0, x1, y1) = reach(s);
            for (ax, ay, bx, by) in LAUNCHER.iter().chain([MIDDLE].iter()) {
                let apart = x1 < ax * 10 || x0 > bx * 10 || y1 < ay * 10 || y0 > by * 10;
                assert!(apart, "{theme}: {s:?} reaches into {ax},{ay} to {bx},{by}");
            }
        }
        let rgb = raster(p.background, &shapes);
        for y in MIDDLE.1..MIDDLE.3 {
            let row = &rgb[((y * WIDTH + MIDDLE.0) * 3) as usize..((y * WIDTH + MIDDLE.2) * 3) as usize];
            assert!(row.chunks(3).all(|c| c == p.background), "{theme}: row {y} of the middle is not the ground");
        }
        assert!(rgb.chunks(3).any(|c| c != p.background), "{theme}: an empty picture");
    }
}

#[test]
fn every_colour_comes_from_the_palette() {
    // High contrast: the tokens themselves, nothing mixed.
    let p = palette(PALETTE, "high-contrast").unwrap();
    let text = svg(p.background, &shapes(SEED, "high-contrast", &p));
    let allowed = [name(p.background), name(p.foreground), name(p.accent)];
    for part in text.split('"').filter(|v| v.starts_with('#')) {
        assert!(allowed.iter().any(|a| a == part), "high-contrast: {part} is no token");
    }
    // The others: mixed from tokens. A token that is used changes the picture, one that is
    // not used does not, and a palette without a token is refused.
    for theme in ["os-dark", "os-light"] {
        let was = files(SEED, theme, PALETTE).unwrap().0;
        for token in ["background", "accent", "fin_middle", if theme == "os-light" { "card" } else { "foreground" }] {
            let other = change(PALETTE, theme, token, "#808080");
            assert_ne!(files(SEED, theme, &other).unwrap().0, was, "{theme}: {token} is not used");
        }
        for token in ["warning", "fin_end", "selected"] {
            let other = change(PALETTE, theme, token, "#808080");
            assert_eq!(files(SEED, theme, &other).unwrap().0, was, "{theme}: {token} is used");
        }
        let without: String = PALETTE.lines().filter(|l| !l.starts_with("accent=")).map(|l| format!("{l}\n")).collect();
        assert!(files(SEED, theme, &without).is_err());
    }
    assert!(palette("[os-dark]\nbackground=#12345\n", "os-dark").is_err());
}

/// The palette with one token of one theme set to another colour.
fn change(text: &str, theme: &str, token: &str, colour: &str) -> String {
    let mut inside = false;
    let mut out = String::new();
    let mut changed = 0;
    for line in text.lines() {
        if line.starts_with('[') {
            inside = line == format!("[{theme}]");
        }
        if inside && line.starts_with(&format!("{token}=")) {
            out += &format!("{token}={colour}\n");
            changed += 1;
        } else {
            out += &format!("{line}\n");
        }
    }
    assert_eq!(changed, 1, "{theme} has no {token}");
    out
}

#[test]
fn the_same_seed_gives_the_same_bytes_and_another_seed_does_not() {
    for theme in THEMES {
        let (svg, png) = files(SEED, theme, PALETTE).unwrap();
        assert_eq!(files(SEED, theme, PALETTE).unwrap(), (svg.clone(), png.clone()));
        let (other_svg, other_png) = files("another-nest", theme, PALETTE).unwrap();
        assert_ne!(other_svg, svg);
        assert_ne!(other_png, png);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[16..26], [0, 0, 10, 0, 0, 0, 5, 160, 8, 2], "{theme}: 2560x1440, 8 bits, RGB");
    }
    let (mut a, mut b) = (Rng::new("a"), Rng::new("a"));
    assert!((0..100).all(|_| a.draw() == b.draw()));
    assert_eq!(raft("another-nest").len(), 14);
}

#[test]
fn the_sine_is_right() {
    for (x, want) in [(0.0, 0.0), (PI / 6.0, 0.5), (PI / 2.0, 1.0), (PI, 0.0), (-PI / 2.0, -1.0), (7.0 * PI / 6.0, -0.5), (10.0 * PI, 0.0)] {
        assert!((sin(x) - want).abs() < 1e-12, "sin {x}");
        assert!((cos(x) - (x + PI / 2.0).sin()).abs() < 1e-12, "cos {x}");
    }
}

#[test]
fn a_disc_covers_what_it_should() {
    // A disc of radius 10 about (20, 20): its area, within a hundredth, and hard inside.
    let disc = Shape::Disc { x: 200, y: 200, r: 100, fill: [255, 255, 255] };
    let rgb = raster([0, 0, 0], &[disc]);
    let sum: u64 = (0..40).flat_map(|y| (0..40).map(move |x| (x, y))).map(|(x, y)| rgb[((y * WIDTH + x) * 3) as usize] as u64).sum();
    let area = sum as f64 / 255.0;
    assert!((area - PI * 100.0).abs() < PI, "area {area}");
    assert_eq!(rgb[((20 * WIDTH + 20) * 3) as usize], 255);
    assert_eq!(rgb[((20 * WIDTH + 31) * 3) as usize], 0);
    // A ring is empty inside; an arc ends where it is told.
    let ring = Shape::Ring { x: 200, y: 200, r: 100, width: 40, stroke: [255, 255, 255] };
    assert!(!ring.holds(1600, 1600) && ring.holds(1600 + 800, 1600) && !ring.holds(1600 + 1000, 1600));
    let arc = Shape::Arc { x: 200, y: 200, r: 100, x0: 300, y0: 200, x1: 200, y1: 300, width: 40, stroke: [9, 9, 9] };
    assert!(arc.holds(1600 + 566, 1600 + 566) && !arc.holds(1600 - 566, 1600 - 566) && !arc.holds(1600 - 800, 1600));
    assert!(arc.holds(1600 + 800, 1600 - 100), "the round end");
}

#[test]
fn the_check_tells_a_stale_file() {
    let root = std::env::temp_dir().join(format!("wallpaper-test-{}", std::process::id()));
    std::fs::create_dir_all(root.join("cli/data")).unwrap();
    std::fs::create_dir_all(root.join("assets/wallpaper")).unwrap();
    std::fs::create_dir_all(root.join("docs/assets")).unwrap();
    std::fs::write(root.join("cli/data/theme.palette"), PALETTE).unwrap();
    let at = root.to_str().unwrap().to_string();
    assert!(run(&["--check".into(), at.clone()]).is_err(), "no files yet");
    run(std::slice::from_ref(&at)).unwrap();
    run(&["--check".into(), at.clone()]).unwrap();
    std::fs::write(root.join("assets/wallpaper/os-light.svg"), "<svg/>").unwrap();
    let said = run(&["--check".into(), at.clone()]).unwrap_err();
    assert!(said.contains("os-light.svg") && !said.contains("os-dark") && !said.contains("raft-"), "{said}");
    std::fs::remove_file(root.join("docs/assets/raft-dark.svg")).unwrap();
    let said = run(&["--check".into(), at.clone()]).unwrap_err();
    assert!(said.contains("docs/assets/raft-dark.svg") && !said.contains("raft-light"), "{said}");
    assert!(run(&["--what".into()]).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_hero_is_the_raft_in_small_in_its_corner() {
    let (discs, eggs) = hero_layout(SEED);
    assert!((6..=8).contains(&discs.len()), "{} discs", discs.len());
    assert_eq!(eggs.len(), 6);
    let (w, h) = (HERO_WIDTH as f64, HERO_HEIGHT as f64);
    for (i, a) in discs.iter().enumerate() {
        for b in &discs[i + 1..] {
            assert!(far(a.x, a.y, b.x, b.y) >= a.r + b.r + HERO_GAP - 0.01, "{a:?} and {b:?} are too near");
        }
        // It grows from the upper right corner and stays off the left edge, where the text is.
        assert!(a.x - a.r >= 8.0 && a.y + a.r <= h * 0.74 + 0.01 && a.x < w + a.r, "{a:?} is out of its place");
        assert!(discs.iter().any(|b| a != b && far(a.x, a.y, b.x, b.y) <= a.r + b.r + HERO_GAP + 0.01));
    }
    for &(x, y) in &eggs {
        assert!(x > HERO_EGG && x < w - HERO_EGG && y < h - HERO_EGG, "an egg is cut off");
        assert!(discs.iter().all(|d| far(x, y, d.x, d.y) >= d.r + HERO_EGG + 2.0), "an egg touches a disc");
    }
}

#[test]
fn the_hero_has_no_ground_and_only_colours_of_the_palette() {
    for (_, theme) in HERO {
        let was = hero(SEED, theme, PALETTE).unwrap();
        assert_eq!(hero(SEED, theme, PALETTE).unwrap(), was);
        assert_ne!(hero("another-nest", theme, PALETTE).unwrap(), was);
        assert!(!was.contains("<rect") && !was.contains("opacity") && !was.contains("Gradient"), "{theme}");
        assert!(was.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"360\" height=\"400\" viewBox=\"0 0 360 400\">"));
        let accent = name(palette(PALETTE, theme).unwrap().accent);
        assert_eq!(was.matches(&format!("fill=\"{accent}\"")).count(), 6, "{theme}: six eggs in the accent");
        for token in ["card", "accent", "fin_middle"] {
            assert_ne!(hero(SEED, theme, &change(PALETTE, theme, token, "#808080")).unwrap(), was, "{theme}: {token} is not used");
        }
        for token in ["background", "warning", "fin_end"] {
            assert_eq!(hero(SEED, theme, &change(PALETTE, theme, token, "#808080")).unwrap(), was, "{theme}: {token} is used");
        }
    }
    assert_ne!(hero(SEED, "os-dark", PALETTE).unwrap(), hero(SEED, "os-light", PALETTE).unwrap());
}
