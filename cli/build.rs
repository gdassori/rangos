//! Hands the product id of the recipe to the crate at build time (`RANG_PRODUCT_ID`), so
//! that no source file names it: the paths `rang backup` uses (`/etc/<id>/secrets`,
//! `/var/lib/<id>`) are "substituted at build time" (plan/design/04-storage.md D04.14).
//! The value is the `PRODUCT_ID=` line of `../recipe.conf`.
use std::path::Path;

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let recipe = Path::new(&dir).join("../recipe.conf");
    println!("cargo:rerun-if-changed={}", recipe.display());
    let text = std::fs::read_to_string(&recipe)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", recipe.display()));
    let id = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("PRODUCT_ID="))
        .map(|v| v.trim().trim_matches('"').to_string())
        .unwrap_or_default();
    let valid = !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    assert!(valid, "{}: no usable PRODUCT_ID= line", recipe.display());
    println!("cargo:rustc-env=RANG_PRODUCT_ID={id}");
}
