# 01a - Product name

Status: proposal, awaiting the user's choice. Checks run on 2026-12-24 from one machine with a flaky resolver; every "no DNS records" below means exactly that, not "available". Trademark notes are not legal advice.

## The story

An agent-first Linux distribution for developers. The whole OS is one ~20 MB UEFI file that runs from RAM. The agent (Claude Code) is the shell. There are no GUI apps, only CLIs; the agent builds tiny UIs ("views") on the fly and saves them, so the OS grows with its user. Glibc-only or .deb software lives in disposable "boxes". Public on GitHub under an org named after the product, Apache-2.0.

The natural metaphor is the hermit crab: a soft animal that carries a borrowed shell, moves into a bigger one as it grows, and discards the old one. Here the agent is the shell, and the OS is what lives in it. The molting variant (ecdysis, exuvia) covers the "grows by shedding" side.

## Criteria

1. Short (4-8 letters), easy to say in English, Italian, Spanish, German, French.
2. Fits the story: agent, shell, one file, growth, small.
3. Works as a CLI command and as `ID=` in os-release (lowercase ASCII, no hyphen needed).
4. Distinct in software, searchable, free in Alpine/Debian and the main registries.
5. Domains plausibly obtainable (.dev, .sh, .org, .io).
6. No bad meaning in the five languages; low trademark risk.

## Brainstorm (about 25)

Hermit crab and shells: pagurus, paguro, coenobita, bernhard, hermit, hermes, carapace, shellfish, whelk, conch, limpet, cowrie, nacre, periwinkle, scallop, abalone, cockle, nautilus, ammonite, winkle.
Molting and armor: ecdys, exuvia, molt, lorica, testa.
Rejected early because the one-word checks showed busy namespaces (DNS and registries all taken): molt, conch, periwinkle, scallop, abalone, nautilus (first-pass log, same commands as below). Also dropped: hermit/hermes (huge collisions), carapace (a known shell-completion project), cockle (dull), bernhard (a person's name), testa (means "head" in Italian).

Shortlist of 10: pagurus, paguro, ecdys, coenobita, exuvia, lorica, cowrie, whelk, nacre, limpet.

## Check method (evidence)

- GitHub: `curl https://api.github.com/users/<n>` (200 = a user or org exists) and `https://api.github.com/search/repositories?q=<n>+in:name` (total_count).
- Search: web search for "<n> linux" / "<n> linux os" / "<n> os".
- Alpine: `docker run --rm alpine:3.25 sh -c 'apk update; apk search -e <n>; apk search -e cmd:<n>'`. Sanity: the same container returned `curl-8.24.0-r0` and `iproute2-minimal` for known names, 28650 packages indexed. Result: none of the 10 names matches a package or a `cmd:`.
- Debian: `https://packages.debian.org/search?keywords=<n>&searchon=names&suite=all&section=all` returned "Sorry, your search gave no results" for all 10.
- npm `https://registry.npmjs.org/<n>`, crates `https://crates.io/api/v1/crates/<n>`, PyPI `https://pypi.org/pypi/<n>/json` (HTTP 200 = taken, 404 = free).
- Domains: `dig +short <n>.{dev,sh,org,io}` for A and NS.

## Results

Legend: P = pass, W = warn, F = fail. In the Names column, "reg" is npm/crates/pypi (T = taken, f = free).

| Name | 1 Distinct | 2 Searchable | 3 Command and package names | 4 Domains | 5 Pronounce / meaning |
|---|---|---|---|---|---|
| pagurus | W: GitHub user `pagurus` (personal, 6 repos), 26 repo-name hits; Go Incus failover tool [pkg.go.dev/github.com/alien43/pagurus](https://pkg.go.dev/github.com/alien43/pagurus); npm game lib by another author | P: "pagurus linux" gives hermit-crab pages, a Go package, a test Docker image `paguos/linux`; nothing dominant | W: Alpine P, Debian P; npm T (0.7.3), crates T, PyPI T (science tool) | P: no DNS records on .dev, .sh, .org, .io | P: "pa-GOO-rus"; genus name, no bad meaning found (EN/IT/ES/DE/FR unverified by native speakers) |
| paguro | W: Java collections lib [GlenKPeterson/Paguro](https://github.com/GlenKPeterson/Paguro); 64 repo-name hits | P: "paguro linux os" gives nothing relevant, only a forum user page | W: Alpine P, Debian P; npm T; crates/PyPI/GitHub user not checked (timeouts) | W: .sh no records; .dev, .org, .io resolve (taken) | P: Italian for hermit crab, "pa-GOO-ro"; Spanish "pago" is nearby but harmless |
| ecdys | P: GitHub user `ecdys` (personal), 59 repo-name hits, no notable project; PyPI `ecdysys` is a different name | P: "ecdys linux os" shows no Linux project; closest is `ecdysys` update CLI | P: Alpine P, Debian P, npm f, crates f, PyPI f | P: no DNS records on all four TLDs | W: "EK-dis" (Greek "ekdysis", molting); readers may not know it; "ecdysone" is a hormone |
| coenobita | W: GitHub user exists, 4 repo hits; crates T | P: no hits seen (not searched on the web, only registries) | W: Alpine P, Debian P; npm f, crates T, PyPI f | W: .org taken (registrar-servers), .dev, .sh, .io no records | W: 9 letters, "ko-eh-NO-bi-ta", hard to type; land hermit-crab genus |
| exuvia | W: GitHub user, 63 repo hits; npm and PyPI taken | P: no OS result in "exuvia software github OS linux" | W: Alpine P, Debian P; npm T, crates f, PyPI T | W: .io resolves (taken), .org no records, .dev/.sh timeouts (unverified) | W: "ex-OO-vee-a"; the cast-off skin of an arthropod, fits "shed the old shell", slightly morbid |
| lorica | W: GitHub user, 149 repo hits; crates and PyPI taken | W: not run on the web beyond one "lorica linux os github" search (no OS found; unrelated results) | W: Alpine P, Debian P; npm f, crates T, PyPI T | F: .dev, .org, .io resolve (taken); .sh no records | P: Latin for armor ("lo-REE-ka"); fine in all five languages |
| cowrie | F: SSH honeypot [github.com/cowrie/cowrie](https://github.com/cowrie/cowrie), docs at docs.cowrie.org | F: "cowrie linux" is entirely the honeypot | W: Alpine P, Debian P; npm T | F: all four TLDs resolve | P: "KOW-ree"; also a shell currency |
| whelk | W: GitHub user and 71 repo hits; npm/crates/PyPI all taken | W: not verified on the web in depth (generic results) | W: Alpine P, Debian P; npm T, crates T, PyPI T | F: .sh, .org, .io resolve; .dev no records | W: "welk"; in British slang a "whelk" is also an insult or a pimple |
| nacre | F: GitHub user, 354 repo hits; npm, crates, PyPI taken | W: "nacre linux os" returned no distro, but the name is a common word | W: Alpine P, Debian P; npm T, crates T, PyPI T | F: .dev, .org, .io resolve; .sh no records | P: "NAY-ker"; mother-of-pearl; French "nacre" is the same word |
| limpet | W: GitHub user, hits; npm and crates taken | W: generic results, "limpet mine" meaning will compete | W: Alpine P, Debian P; npm T, crates T, PyPI f | F: .dev, .org, .io resolve; .sh no records | W: "LIM-pit"; limpet = clinger, also a limpet mine (military) |

Trademark note (not legal advice): no obviously registered software mark was found for pagurus, ecdys or coenobita in the web searches run; cowrie and nacre are established project or common-word names; paguro and lorica are used by software projects (a Java library; unrelated products). A proper clearance search (USPTO, EUIPO, WIPO) has not been done for any name.

## Per-name notes

**Pagurus** - The genus of the hermit crab, which is exactly the story: it moves into a bigger shell as it grows, and the shell is the agent. All four domain TLDs have no DNS records, and no Alpine/Debian package or command uses it. The registries (npm, crates, PyPI) are held by small unrelated projects, which does not block an OS but means `pagurus` as a package there is unavailable. Seven letters, a little long as a command.

**Paguro** - The Italian word for hermit crab; easier to say and friendly for Italian speakers. Weaker on namespaces: three of four domains resolve, npm is taken, and a Java library carries the name. The checks of crates, PyPI and the GitHub user timed out and were not repeated.

**Ecdys** - Greek-derived "molting", the shedding of the old shell. Cleanest result of all: no DNS records on four TLDs, no registry entry, no distro package, no OS in web search. The cost is meaning: few developers know the word, and the pronunciation is not obvious. Short enough (5 letters) to type as a command.

**Coenobita** - A land hermit-crab genus. Free in most places but nine letters and awkward to read; a poor fit for a command.

**Exuvia** - The molted skin. Poetic, but morbid (an empty husk) and half the namespaces are taken.

**Lorica** - Latin for body armor, also a shell-like term. Pleasant to say, but three domains and two registries are taken.

**Cowrie** - A well-known SSH honeypot owns the search results; fails the searchable test outright.

**Whelk** - A short, nice shell name, but taken almost everywhere and with an unfortunate British slang sense.

**Nacre** - Mother-of-pearl, pretty and short, but a common word with many projects.

**Limpet** - Sticks to a rock; wrong metaphor (the product moves and grows), and "limpet mine" is a military term.

## Ranked top 3

1. **pagurus** - The best fit for the story, genuinely distinctive in Linux context, no DNS records on any of the four TLDs, no Alpine or Debian clash. Weaknesses: registry names are taken (irrelevant for an OS), the word is seven letters, and a small Incus tool and a game library use it.
2. **ecdys** - The cleanest namespaces and short, with the "grows by shedding" story. Weaker on immediate meaning and pronunciation, and it can read as medical (ecdysone).
3. **paguro** - The same crab in friendlier Italian form, but domains and npm are mostly taken, so it ranks below the other two.

## Binary-name implications

- Main CLI: `<name>` (for pagurus: `pagurus`, 7 letters; for ecdys: `ecdys`, 5 letters). A short alias is probably wanted for pagurus; `pg` collides with the pg pager and PostgreSQL tooling, so a different alias (for example `pag`) would need its own check (not done).
- `os-release`: `ID=pagurus` or `ID=ecdys` (lowercase ASCII, valid as is); `NAME`/`PRETTY_NAME` may use the capitalized form.
- Views binary: `<name>-view` (for example `pagurus-view`) is safe. A bare `view` collides with vim (`view` is vim in read-only mode on most systems), so do not use it. Short aliases such as `pv` collide with pipe viewer; check before choosing any alias.
- GitHub org: `pagurus` and `ecdys` exist as personal users on GitHub, so the org name will need a suffix or variant (for example `pagurus-os`, `ecdys-os`); name collisions on GitHub users also block an org of that exact name, because users and orgs share one namespace.

## Checks not run or uncertain

- Native-speaker meaning checks for the five languages.
- Real trademark searches.
- Several DNS lookups and registry checks timed out (paguro crates/PyPI/GitHub user, exuvia .dev/.sh and registries partly, most second-pass rows); the first-pass log is the source for pagurus, whelk, nacre, limpet and cowrie registry results.
- Domain availability: only DNS was checked; a registrar lookup (WHOIS) is needed before relying on any of them.
- Web searchability was spot-checked with a single query per name, not a full audit.

## Open question for the user

Pick one of the top 3 (pagurus, ecdys, paguro), or ask for another round of names with different constraints (for example a name not tied to the hermit-crab metaphor)?

## Addendum 2026-12-24: RangOS (chosen by the user)

The first shortlist was rejected. "Hive OS" was rejected because Hive OS / Hiveon is an
existing Linux OS for mining rigs (https://hiveos.farm/guides-what_is_hive). The user
then chose a Thai word: **Rang** (รัง), meaning nest or hive. Checks run 2026-12-24:

| Check | Result |
|---|---|
| Distinct in software | No software called "RangOS" found by web search. Similar-sounding: RengeOS, an Arch-based distro registered 2026 (https://sourceforge.net/projects/rengeos/); RancherOS (retired). GitHub user `rangos` exists (api.github.com/users/rangos -> 200); `rang-os` and `rangos-dev` are free (404). |
| Searchable | "rangos" is also the Spanish plural of *rango* (rank), so expect some noise; "rangos linux" returns nothing competing. |
| Command / package names | Alpine 3.25: no `rang`/`rangos` package and no `cmd:rang`. Debian has a source package `rang` (a terminal-colour C++ library); check that it ships no `/usr/bin/rang`. npm, crates.io and PyPI: `rangos` free (404), `rang` taken (200) on all three. |
| Domains | rangos.dev, .org, .io, .sh: no DNS records (not proof that they are free). rangos.com is parked at Afternic (for sale). |
| Pronunciation | One syllable, easy. German/French *Rang* means rank or row (neutral); Hindi/Persian *rang* means colour (positive). Tones and connotation need a Thai native-speaker check. |

Not done: trademark search (USPTO/EUIPO). Final spelling per the user: "Rang OS". Proposal: os-release `NAME="Rang OS"`,
`ID=rangos`; main CLI `rang`; GitHub org `rang-os`.

## Closed

The user chose Rang OS (ruling 1.17, 2026-12-24; codename Betta, ruling 1.19). The open question above is closed; see the addendum. The package manager is `ao` (ruling 1.20, X16); its collision check is T05.10.

## Command-name collision checks (T03.11, T05.10, T06.12), run 2026-12-25

All lookups ran on 2026-12-25 in one cloud development session. A first run the same day could
not reach the package-index hosts (the session's network allowlist did not include them); the
hosts were then allowed and every lookup was repeated. The results below are from the repeat.

Alpine: `docker run --rm --network host alpine:3.25` (image digest
`sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e`, `/etc/alpine-release`
3.25.1) with its default `/etc/apk/repositories`, `https://cdn.alpinelinux.org/v3.25/main` and
`https://cdn.alpinelinux.org/v3.25/community`. `apk update` printed
`v3.25.1-124-gbda7dadb872 [.../v3.25/main]`, `v3.25.1-128-gc279bda24d8 [.../v3.25/community]`,
`OK: 28650 distinct packages available`, exit code 0. Positive control in the same container:
`apk search -e cmd:curl` printed `curl-8.24.0-r0`, exit code 0, so an empty answer means "no
package provides that command". The edge/testing rows add
`-X https://dl-cdn.alpinelinux.org/alpine/edge/testing` to the same two repositories and are
information only; their control `apk search -X ... -e cmd:curl` printed `curl-8.24.0-r0`, exit
code 0.

Package-contents index of the box image's archive, release trixie, component main:
`curl -sS -o Contents-amd64.gz https://deb.debian.org/debian/dists/trixie/main/Contents-amd64.gz`,
HTTP 200, 12,699,567 bytes, exit code 0, sha256
`3fb7f46705dee87d0721df64b7bc461a862edb4933c358973d55954e1fb0db48`, 1,853,345 lines. Positive
control: `zgrep -E '(^|/)s?bin/ls[[:space:]]' Contents-amd64.gz` printed three lines
(`usr/bin/ls utils/coreutils`, `usr/lib/klibc/bin/ls libs/klibc-utils`,
`usr/lib/plan9/bin/ls utils/9base`), exit code 0. The components contrib, non-free and
non-free-firmware were not looked at.

### `rang` (T03.11)

| Lookup | Command | Output | Exit code | Verdict |
|---|---|---|---|---|
| Alpine 3.25 main + community | `apk search -e cmd:rang` | prints nothing | 1 | no package provides the command |
| Alpine edge/testing (information) | `apk search -X https://dl-cdn.alpinelinux.org/alpine/edge/testing -e cmd:rang` | prints nothing | 1 | no package provides the command |
| trixie contents index | `zgrep -E '(^\|/)s?bin/rang[[:space:]]' Contents-amd64.gz` | prints nothing | 1 | no `bin/rang` or `sbin/rang` in any package |

Resolution of the known match (the source package `rang`, a terminal-colour C++ library): its
only binary package in the index is `librang-dev`.
`zgrep -E '[[:space:]]([a-z]+/)?(librang-dev|rang)(,|$)' Contents-amd64.gz` printed seven paths,
exit code 0, all owned by `libs/librang-dev`:

```
usr/include/rang.hpp
usr/lib/x86_64-linux-gnu/cmake/rang/rang-config-version.cmake
usr/lib/x86_64-linux-gnu/cmake/rang/rang-config.cmake
usr/lib/x86_64-linux-gnu/pkgconfig/rang.pc
usr/share/doc/librang-dev/changelog.Debian.amd64.gz
usr/share/doc/librang-dev/changelog.Debian.gz
usr/share/doc/librang-dev/copyright
```

It is a header-only development package and ships no `/usr/bin/rang` or any other executable.
The command name `rang` is therefore unused in both indexes; the question left open in the
addendum above ("check that it ships no `/usr/bin/rang`") is closed. Installing `librang-dev` in
a box puts no command on the path.

### `ao` (T05.10)

| Lookup | Command | Output | Exit code | Verdict |
|---|---|---|---|---|
| Alpine 3.25 main + community | `apk search -e cmd:ao` | prints nothing | 1 | no package provides the command |
| Alpine edge/testing (information) | `apk search -X https://dl-cdn.alpinelinux.org/alpine/edge/testing -e cmd:ao` | prints nothing | 1 | no package provides the command |
| trixie contents index | `zgrep -E '(^\|/)s?bin/ao[[:space:]]' Contents-amd64.gz` | prints nothing | 1 | no `bin/ao` or `sbin/ao` in any package |

No match, nothing to resolve.

### `smith` (T06.12)

| Lookup | Command | Output | Exit code | Verdict |
|---|---|---|---|---|
| Alpine 3.25 main + community | `apk search -e cmd:smith` | prints nothing | 1 | no package provides the command |
| Alpine edge/testing (information) | `apk search -X https://dl-cdn.alpinelinux.org/alpine/edge/testing -e cmd:smith` | prints nothing | 1 | no package provides the command |
| trixie contents index | `zgrep -E '(^\|/)s?bin/smith[[:space:]]' Contents-amd64.gz` | prints nothing | 1 | no `bin/smith` or `sbin/smith` in any package |
| crates.io, crate `rangos-smith` | `curl -s -A 'crate-name-check/1.0' -o /dev/null -w '%{http_code}' https://crates.io/api/v1/crates/rangos-smith` | `404` | 0 | free on 2026-12-25 |

No match, nothing to resolve. Notes on the crates.io lookup: the same command with
`-A 'curl/8'` printed `403` (an empty response from the site's edge), so that user agent gives
no answer; with the user agent above, the control `.../crates/serde` printed `200`. The sparse
index agrees: `curl -s -A 'curl/8' -o /dev/null -w '%{http_code}' https://index.crates.io/ra/ng/rangos-smith`
printed `404` (exit code 0), and the control `https://index.crates.io/se/rd/serde` printed `200`.
A free name is not a reserved name: it stays free only until someone publishes it.

Also in the same container, as information: `apk search -e rang rangos ao smith` (package names,
not commands) printed nothing, exit code 4.
