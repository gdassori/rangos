# Reviewed project APK packaging inputs (T11.18)

`stable/` and `beta/` are separate complete channel inventories. A directory
within either is one package, with a declarative `package.json` and a `payload/`
root. This initial data-only format accepts real regular files under `/usr/share/`,
no links, special files, commands, dependency hooks or install scripts. The
package version and build epoch are part of the reviewed recipe; bump the version
when the payload or metadata changes. Do not copy beta into stable automatically.

The first package is `@PRODUCT_ID@-repository-info`, a data-only channel marker (not a
system upgrade or a trust pin). The builder replaces the product token in
package names and payload path components from `recipe.conf`; it reads
no shell commands from the package manifest. It establishes the publishing path without
replacing the installer-managed files. Packaging the compiled tools, OS configs
and base/desktop meta-packages is separate work from the workflow acceptance
fixture. No private signing credentials or disposable fixture packages belong
in this tree. See `docs/apk-repository.md` for the protected release gate.
