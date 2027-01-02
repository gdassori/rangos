#!/usr/bin/env python3
"""Usage: test/sbom-check.py --bom <file> --apk-info <file> --lock <file> --own-lock <file>
           --product-id <id> --product-name <name> --product-version <version>
           --kernel-package <name> --kernel-release <release>
           [--cargo-lock <file>]... [--expect-package <name>]... [--timestamp <text>]

Content checks of a CycloneDX SBOM written by scripts/sbom (T09.3), against lists the
generator did not write: <apk-info> is the output of `apk info -v` in the image (one
"name-version" per line), the lock files are parsed here again ("name version sha256"), and
the Cargo lock files are read with the standard library's TOML parser (Python 3.11 or newer).
The schema is not this script's job (test/cdx-validate.py). Prints one "ok"/"FAIL" line per
check; exit status 1 if any failed.
"""

import argparse
import json
import re
import sys
import tomllib
from urllib.parse import quote

failed = 0


def check(condition, what, detail=""):
    global failed
    if condition:
        print(f"ok   - {what}")
    else:
        failed = 1
        print(f"FAIL - {what}{': ' + detail if detail else ''}")
    return condition


def read_lock(path):
    """{name: (version, sha256)} of a "name version sha256" file with # comments."""
    locked = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            if line.strip() and not line.startswith("#"):
                name, version, digest = line.split()
                locked[name] = (version, digest)
    return locked


def sha256_of(component):
    digests = [h["content"] for h in component.get("hashes", []) if h.get("alg") == "SHA-256"]
    return digests[0] if len(digests) == 1 else None


def short(items, limit=5):
    items = sorted(items)
    return ", ".join(items[:limit]) + (f" (+{len(items) - limit} more)" if len(items) > limit else "")


def main():
    ap = argparse.ArgumentParser()
    for opt in ("bom", "apk-info", "lock", "own-lock", "product-id", "product-name",
                "product-version", "kernel-package", "kernel-release"):
        ap.add_argument(f"--{opt}", required=True)
    ap.add_argument("--pack-lock", default=None)
    ap.add_argument("--cargo-lock", action="append", default=[])
    ap.add_argument("--expect-package", action="append", default=[])
    ap.add_argument("--timestamp", default=None)
    a = ap.parse_args()

    try:
        with open(a.bom, encoding="utf-8") as f:
            bom = json.load(f)
    except (OSError, ValueError) as e:
        check(False, f"{a.bom} exists and parses as JSON", str(e))
        return 1
    check(True, f"{a.bom} exists and parses as JSON")

    check(bom.get("bomFormat") == "CycloneDX", "bomFormat is CycloneDX", repr(bom.get("bomFormat")))
    check(bom.get("specVersion") == "1.5", "specVersion is 1.5", repr(bom.get("specVersion")))
    check(bom.get("version") == 1, "version is 1", repr(bom.get("version")))
    serial = bom.get("serialNumber", "")
    check(re.fullmatch(r"urn:uuid:[0-9a-f]{8}-[0-9a-f]{4}-8[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}", serial)
          is not None, "serialNumber is a version 8 UUID URN", serial)

    meta = bom.get("metadata", {})
    product = meta.get("component", {})
    check(product.get("name") == a.product_name and product.get("version") == a.product_version,
          f"metadata.component is the recipe's product ({a.product_name} {a.product_version})",
          f"{product.get('name')!r} {product.get('version')!r}")
    check(product.get("type") == "operating-system", "metadata.component is an operating-system")
    check(meta.get("timestamp") == a.timestamp,
          f"metadata.timestamp is {a.timestamp or 'absent (no SOURCE_DATE_EPOCH)'}", repr(meta.get("timestamp")))
    meta_props = {p["name"]: p["value"] for p in meta.get("properties", [])}
    check(all(n.startswith(a.product_id + ":") for n in meta_props) and len(meta_props) > 0,
          f"metadata properties are in the {a.product_id}: namespace", short(meta_props))
    check(meta_props.get(f"{a.product_id}:kernel-release") == a.kernel_release,
          f"metadata names the kernel release {a.kernel_release}")

    components = bom.get("components", [])
    refs = [c.get("bom-ref") for c in components]
    check(len(set(refs)) == len(refs) and None not in refs, "every component has its own bom-ref")
    check(refs == sorted(refs), "components are sorted by bom-ref")
    check(all(c.get("purl") == c.get("bom-ref") for c in components), "every component has a purl (its bom-ref)")
    apk = [c for c in components if c.get("purl", "").startswith("pkg:apk/")]
    cargo = [c for c in components if c.get("purl", "").startswith("pkg:cargo/")]
    # Those of the network pack (F89) are on the medium, not installed: looked at by themselves.
    of_pack = [c for c in apk if {"name": f"{a.product_id}:part", "value": "network-pack"} in c.get("properties", [])]
    apk = [c for c in apk if c not in of_pack]
    pack = read_lock(a.pack_lock) if a.pack_lock else {}
    check(len(of_pack) == len(pack) and {c["name"]: (c["version"], sha256_of(c)) for c in of_pack} == pack,
          f"the {len(pack)} packages of the network pack are those of {a.pack_lock or 'no lock file'}",
          short(set(pack) ^ {c["name"] for c in of_pack}))
    check(all(c.get("licenses") and c.get("purl", "").startswith("pkg:apk/alpine/") for c in of_pack),
          "each of them carries a licence, and is Alpine's")
    check(len(apk) + len(of_pack) + len(cargo) == len(components), "every component is an apk package or a crate",
          short(c.get("purl", "?") for c in components if c not in apk + of_pack + cargo))

    # The image's own list: `apk info -v`.
    with open(a.apk_info, encoding="utf-8") as f:
        installed = [line.strip() for line in f if line.strip()]
    check(len(installed) > 0 and len(set(installed)) == len(installed), f"`apk info -v` lists {len(installed)} packages")
    in_bom = {f"{c['name']}-{c['version']}": c for c in apk}
    missing = set(installed) - set(in_bom)
    extra = set(in_bom) - set(installed)
    check(not missing, "every package of `apk info -v` is a component", short(missing))
    check(not extra, "no apk component that `apk info -v` does not list", short(extra))
    no_hash = [k for k, c in in_bom.items() if not re.fullmatch(r"[0-9a-f]{64}", sha256_of(c) or "")]
    check(not no_hash, f"every apk component has one SHA-256 ({len(in_bom) - len(no_hash)} of {len(in_bom)})", short(no_hash))

    # The hashes are the lock files' ones, and the purl says where the package came from.
    locked = read_lock(a.lock)
    local = read_lock(a.own_lock)
    wrong = []
    for c in apk:
        source, namespace = (locked, "alpine") if c["name"] in locked else (local, a.product_id)
        want = source.get(c["name"])
        if want != (c["version"], sha256_of(c)) or not c["purl"].startswith(f"pkg:apk/{namespace}/"):
            wrong.append(c["name"])
    check(not wrong, f"apk hashes and versions are those of {a.lock} and {a.own_lock}", short(wrong))
    check(len(locked) + len(local) == len(apk) and len(local) >= 1,
          f"lock files ({len(locked)} + {len(local)}) and apk components ({len(apk)}) agree in number")
    unlicensed = [c["name"] for c in apk if not c.get("licenses") or not c["licenses"][0].get("expression")]
    check(not unlicensed, "every apk component carries the licence of the package index", short(unlicensed))

    # Crates: every [[package]] of the Cargo lock files, each one once.
    crates = {}
    for path in a.cargo_lock:
        with open(path, "rb") as f:
            for pkg in tomllib.load(f).get("package", []):
                crates[(pkg["name"], pkg["version"])] = pkg
    check(len(a.cargo_lock) > 0 and len(crates) > 0, f"Cargo lock files list {len(crates)} crates")
    crate_bom = {(c["name"], c["version"]): c for c in cargo}
    check(set(crate_bom) == set(crates), "the crate components are exactly those of the Cargo lock files",
          short(f"{n}-{v}" for n, v in set(crate_bom) ^ set(crates)))
    bad = [n for (n, v), pkg in crates.items()
           if (n, v) in crate_bom and (crate_bom[(n, v)]["purl"] != f"pkg:cargo/{quote(n, safe='')}@{quote(v, safe='')}"
                                       or sha256_of(crate_bom[(n, v)]) != pkg.get("checksum"))]
    check(not bad, "every crate has a pkg:cargo purl and the lock file's checksum where there is one", short(bad))
    own = [c for c in cargo if not crates.get((c["name"], c["version"]), {}).get("source")]
    check(all(c.get("licenses") for c in own) and len(own) > 0,
          f"the {len(own)} crates of the workspaces carry the licence of their Cargo.toml")

    check(len(components) == len(installed) + len(pack) + len(crates),
          f"component count {len(components)} = {len(installed)} installed apk packages + {len(pack)} of the network pack + {len(crates)} crates")

    # Known components, by name.
    by_name = {c["name"]: c for c in apk}
    absent = [n for n in a.expect_package if not by_name.get(n, {}).get("purl", "").startswith("pkg:apk/")]
    check(not absent and len(a.expect_package) > 0,
          f"the {len(a.expect_package)} packages the recipe asks for are components with a purl", short(absent))
    kernel = by_name.get(a.kernel_package, {})
    kernel_props = {p["name"]: p["value"] for p in kernel.get("properties", [])}
    check(kernel_props.get(f"{a.product_id}:kernel-release") == a.kernel_release,
          f"the kernel is the component {a.kernel_package}, marked with release {a.kernel_release}",
          kernel.get("purl", "no such component"))
    return failed


if __name__ == "__main__":
    sys.exit(main())
