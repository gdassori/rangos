# CycloneDX 1.5 JSON schema (vendored)

Used by `test/sbom.sh` (T09.3) to validate the SBOM the build writes, with
`test/cdx-validate.py`. The files are in the repository so the test makes no network request.

| File | Bytes | SHA-256 |
|---|---|---|
| `bom-1.5.schema.json` | 164769 | `067f7824b08653839ea050ae9e09ca48375eadc2652b0e2a299476e7db90335b` |
| `spdx.schema.json` | 12322 | `4f6e2b05c05d26a4f2dc5879fbc2fca94b0a28db46289d0c51345621b71cfbfc` |

`test/sbom.sh` checks both against these SHA-256 before it uses them.

## Source

Repository: https://github.com/CycloneDX/specification, tag `1.5`, commit
`c320fc0f0b46873864927d9d5684eea7ba439728`, directory `schema/`:

- https://raw.githubusercontent.com/CycloneDX/specification/c320fc0f0b46873864927d9d5684eea7ba439728/schema/bom-1.5.schema.json
- https://raw.githubusercontent.com/CycloneDX/specification/c320fc0f0b46873864927d9d5684eea7ba439728/schema/spdx.schema.json

Fetched 2026-12-25. Both files are byte-for-byte copies; nothing was changed. To update, fetch
the files of another tag, replace the table above and the SHA-256 in `test/sbom.sh`.

## Licence

Apache License 2.0. That repository's `LICENSE` file is the Apache License 2.0 (its notice
reads "Copyright OWASP Foundation"), its `README.md` says "Permission to modify and
redistribute is granted under the terms of the Apache License 2.0", and
`bom-1.5.schema.json` says the same of itself in its `$comment`. `spdx.schema.json` (the
list of SPDX licence identifiers the schema accepts) carries no statement of its own and
falls under the repository's licence. That repository has no `NOTICE` file. The text of the
licence is the same as this repository's own: `LICENSE` at the root.

## What is not here

The schema refers to a third file of the same directory, `jsf-0.82.schema.json`, for the
`signature` property (JSON Signature Format). It is not vendored: its `$comment` carries a
personal name and e-mail address, which this repository keeps out of its files
(`scripts/privacy-check`), and the SBOM carries no signature (signing the release is another
task's). A document with a `signature` is therefore not validated by `test/cdx-validate.py`
but refused with exit status 2; `test/sbom.sh` checks that it is not passed.
