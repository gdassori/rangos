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
