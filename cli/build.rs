//! Hands the product id of the recipe to the crate at build time (`RANG_PRODUCT_ID`), so
//! that no source file names it: the paths `rang backup` uses (`/etc/<id>/secrets`,
//! `/var/lib/<id>`) are "substituted at build time" (plan/design/04-storage.md D04.14).
//! The value is the `PRODUCT_ID=` line of `../recipe.conf`. And the root key of the releases.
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

    // `RANG_PRODUCT_VERSION`: what `rang --version` says (F146). build.sh checks its form.
    let version = text.lines().find_map(|l| l.trim().strip_prefix("PRODUCT_VERSION=")).map(str::trim).unwrap_or_default();
    assert!(!version.is_empty(), "{}: no usable PRODUCT_VERSION= line", recipe.display());
    println!("cargo:rustc-env=RANG_PRODUCT_VERSION={version}");

    // `RANG_ROOT_KEY`: the public root key of the releases (D09.3), the second line of its
    // file, for `rang usb write`. Empty as long as the project has none (docs/release.md).
    let keys = Path::new(&dir).join("../keys");
    println!("cargo:rerun-if-changed={}", keys.display());
    let file = keys.join("release/root.pub");
    let key = match std::fs::read_to_string(&file) {
        Ok(text) => text.lines().nth(1).unwrap_or_default().to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return println!("cargo:rustc-env=RANG_ROOT_KEY="),
        Err(e) => panic!("cannot read {}: {e}", file.display()),
    };
    let base64 = |b: u8| b.is_ascii_alphanumeric() || b"+/=".contains(&b);
    assert!(key.len() == 56 && key.bytes().all(base64), "{}: no minisign public key", file.display());
    println!("cargo:rustc-env=RANG_ROOT_KEY={key}");
}
