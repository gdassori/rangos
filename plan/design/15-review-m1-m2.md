# 15. Independent review at the exit of M1 and M2 (T10.10)

A fresh reader, 2026-12-28, tree 1565ed4 (its code is that of 287e772, whose run 52341532657 on
`main` is green). Nothing was fixed here. N1 to N9 are the findings F152 to F160
of `plan/tasks.md`, in the same order. Class A: the owner decides. B: can be corrected without asking.

## Verdict

- **M2 holds in a virtual machine.** The installer makes the disk, the disk starts, `/etc` is in git,
  `ao`, `rang apply`, `rang diff`, backup and recovery do what their Done-checks say, and tests in CI
  fail if they stop doing it. The tests of this milestone are strong: whole-line tags, a control for
  every empty answer, planted failures.
- **M1 holds in a virtual machine with a virtio or e1000 card.** Four of its older tasks were shown
  by hand on 2026-12-24 and have no test since (N3, N4).
- **Neither milestone can be closed today**: T01.1, T11.8, T11.13 and this task are open in M1;
  T05.12, T06.1, T06.6, T07.5, T11.4 and T11.15 in M2.
- On a real laptop neither sentence holds yet, which the plan knows (F76, F136).
- No finding is a blocker. The one that contradicts a promise on security is N1.

## What was done

- Read: the tasks of M1 and M2 and their tests; the installer except parts of its wizard commands, the
  init scripts, `boot-image`, `esp-check`, `os-greetd`, `session-tty`, the root halves in
  `cli/src` (`privd`, `power`, `diskwatch`, the entry of `ao-priv`).
- Run, without a VM: `scripts/privacy-check` on the tree (exit 0); the key check of `build.sh` alone, with
  good keys and with a changed one; `test/ci-list.py` on a list of one line (N6); in containers, a login
  with the live image's own line for root (N1) and a restore of restic 0.20.0 over planted links.
- Looked at root filesystems that other builds of this week had left on the machine: accounts, modules,
  modes of files.
- Twelve CI runs named as evidence: status, commit, and the numbers in the downloaded logs.

## The tasks

"Guarded": a command of `test/ci.list` or `test/ci.d` fails if the Done-check breaks.

| Task | Verdict |
|---|---|
| T01.2 | Holds: `TRADEMARK.md` is there and linked. A document, no test needed |
| T01.3 | Guarded (`variants.sh`) |
| T01.4 | Guarded (`version.sh`); the dates in the document were read once, on 2026-12-25 |
| T01.6 | Guarded in effect: `version.sh` compares os-release with the recipe |
| T02.1 | Guarded (`variants.sh`, `version.sh`, `reproducible.sh`): refusal of unknown keys, and before a container starts |
| T02.12 | Guarded by effect: the installer mounts the ESP in `core-vm` without `iocharset` |
| T03.10 | Guarded by unit tests, which `build.sh` runs. The rendering of the man pages is not tested |
| T03.11, T05.10, T06.12 | Research on names, recorded; not repeated here |
| T03.12 | Guarded by effect: many tests need `NET=1` |
| T04.10 | True when done; **no test since** (N4). The mount itself has open findings (F120, F129) |
| T05.4, T07.1, T07.2 | Guarded (unit tests; `vw-f6.sh`) |
| T05.5 | Guarded (`gen-commands.sh`) |
| T05.9 | Guarded (`sandbox.sh`): home, sockets, network and processes are each compared with the outside |
| T07.3 | Guarded (`vw-run.sh`), with a control that the title can be changed at all |
| T07.4 | Guarded; `nmcli` is a stand-in and the token count is a bound, both said in the task |
| T08.8 | Superseded by T08.10: no tmux session at boot any more, by design |
| T09.2 | Holds (tried here); **the refusal of a changed key has no test** (N4) |
| T10.1 | Holds: `ci-kvm.sh` ends the job without `/dev/kvm`; that branch was never seen to run |
| T10.2 | True when done; **no listed test starts `test/vm` or `test/tui.py`** (N4) |
| T11.12 | Holds today; **CI never checks the tree** (N3) |
| T02.15, T04.12, T04.13, T11.1 | Guarded (`installer.sh`, `os-data-init.sh`), strong |
| T04.5, T10.11 | Guarded (`backup.sh`, `recovery.sh`): the second runs the commands of the page itself |
| T04.6 | Guarded (`disk-full.sh`) |
| T05.2, T05.11, T05.13 | Guarded (`ao.sh`, `apply.sh`, `diff.sh`), strong |
| T05.6, T06.8 | Guarded (`cnf.sh`, `cnf-installed.sh`, `agent-plugin.sh`) |
| T10.4 | Guarded for the pull-request tier; the other tiers are never run (N8) |
| T10.12 | Guarded, with a live control; it looks at owners only, on a disk without the desktop (N7) |
| T10.13 | The positive half runs in every CI run; its negative control does not (N4) |
| T10.14, T10.17, T10.18 | Guarded (`site/test.py`, `site/check.py`, `ci-parts-test.py`, the join job) |
| T11.3 | Guarded (`installer-views.sh`), with a decoy disk compared byte for byte |

## The evidence

All twelve runs exist, are green, and are of the branch the plan names, on the commit where it names one.

| Task | Run | The plan says | The log says |
|---|---|---|---|
| T01.2 | 52188403396 | 76 of 76, 7f4cfd9 | the same |
| T01.3 | 51786072571 | 9 of 9, variants 73, 22,790,144 B | the same; core-hw 25,529,856 B, desktop 103,806,976 B |
| T04.6 | 52016921315 | 51 of 51 | the same; disk-full 51 ok |
| T05.2 | 51800320611 | 10 of 10, ao 48 | the same, Done-check 1 to 9 |
| T05.5 | 51814107278 | 17 of 17, 54 ok, 2803 lines | the same |
| T05.9 | 52265139903 | 99 of 99 | the same; sandbox 29 ok |
| T05.11 | 51844406936 | 27 of 27, apply 43 | the same |
| T05.13 | 51989950498 | 50 of 50 | the same; diff 40 ok |
| T07.3 | 51809135659 | 12 of 12, vw-run 43 | the same |
| T07.4 | 51837226698 | 393 of 393, 63.7 bytes, 0.4 % | the same |
| T10.11 | 51831002268 | 25 of 25, recovery 45 | the same |
| T10.18 | 52163259899 | 67 of 67, 23.7 minutes | the same (19:57:53 to 20:21:36) |

The eleven commits on `main` looked up for these and other tasks are there, with the right subject.

## Findings, the worst for a user first

**N1 (B, medium, security): the release live image lets anybody on the serial line in as root, with no
password.** `build.sh:869` locks the account of the recipe and nobody else; the line of root in
`/etc/shadow` stays `root:::0:::::`, and `ttyS0` is in `/etc/securetty` (both seen in the built root filesystems).
The last line of `overlay/usr/libexec/os/autologin` starts a normal login there, so `root` and Enter
is a root shell. Seen: in a container with that line and that kind of terminal, getty and login gave
uid 0 without asking. The orchestrator tried it afterwards on the booted image (kernel and
initrd of a build of today, the release command line, under emulation): `root`, Enter, uid 0. T09.11 closed F4 with "release images ask for a login";
`test/release-serial.sh` (its last loop) waits for `login:` and never types a name, so it proves the
prompt and not the refusal. Three texts promise the contrary: `README.md` ("not a passwordless root shell"),
`docs/getting-started.md` ("the serial login cannot be used before installation"), the comment in
`autologin`. To a user: a machine or VM whose serial line others can reach is open while the medium runs,
with the disk it is installing. It is not worse because console 2 of the medium is an open root shell by
design, for whoever sits there. F39 fixed the same thing on the installed disk only.

**N2 (B, medium): the installed system is always on UTC, and nobody is told.** D03.6 says the time zone
is asked by the installer. No view asks for it (`user.view` has name and hostname); it can only come
from the answers file or `installer set`. And then `overlay/usr/sbin/installer:2056` uses it only if the target has
`/usr/share/zoneinfo`, which it has not: `tzdata` is in none of the package lists of the installer, and in twelve CI logs it is
installed only on the disks with the desktop or Chromium. Otherwise one line says "skipping". To a user: the clock of the login
screen and of the status line is wrong by the hours of their zone, and there is no word on how to
put it right. `test/services.sh:151` skips the point with "no task yet", and no finding has it.

**N3 (B, medium): nothing in CI looks for personal data in the tree.** The Done-check of T11.12 is
"`scripts/privacy-check` exits 0 on the tree". CI runs only `scripts/test-privacy-check`, on throwaway repositories
(`test/ci.list`); the tree is looked at by a local hook, in clones where somebody ran `scripts/install-hooks`.
A commit from a clone without it, or an edit made on the website, puts an address or a token into a
public repository with every check green. Today the tree is clean (run here). One line in `test/ci.d` closes it.

**N4 (B, low to medium): four Done-checks were true once and nothing would notice if they stopped being true.**
- T09.2: "`./build.sh rootfs` fails when a key file is replaced". The check works (tried here on the
  function alone), and no test has a changed key. It guards the packages of every image, so it is the one that matters.
- T04.10: a file in the home outlives a restart with a data disk. `test/mkdisk.sh`, which makes that disk,
  is called by nothing; no test has a disk with that label.
- T10.2: `test/vm` and `test/tui.py` are started by no listed test. The head of `tui.py` still says that `vw` has no `run`.
- T10.13: `test/smoke-desktop.sh --no-net`, the control that shows the smoke test can fail, is not in the workflow.

**N5 (B, low to medium): the README leads to a prompt nobody can use.** "Build and run" says `./build.sh all`,
then `./vm`. The default image is a release image, `./vm` is `-nographic` and gives no disk: the reader
sees `login:` with no account named, while the installer waits on a screen that is not there. The
section "Install" does not say how to start the medium in a VM with a screen and a disk, and the
repository has no command for it. `docs/getting-started.md` says all this right, and that the card must be virtio-net or e1000:
`core-vm` has no driver for e1000e or vmxnet3 (seen in the built image), which some hypervisors give
by default, and the README does not say so. "The system architecture is being re-designed" is out of date
too. T11.13 (open) is the natural owner.

**N6 (B, low): a test that prints `FAIL` and ends with 0 passes.** `test/ci-list.py`, `run_one`, last
line: the result is `rc == 0 and ok > 0`; the counted `FAIL` lines do not enter. Tried with a list of one
command that prints one `ok` and one `FAIL`: "1 of 1 test(s) passed", exit 0. No listed shell test was
found that ends so today (their last lines were read), so this is a missing net, not a hidden failure.

**N7 (B, low): the ownership audit sees owners, not modes, and no desktop.** T10.12 is there so that no
file of root can be changed by the account (F15). `test/ownership.sh:133` asks for `! -user 0`. A file of
root with mode 666, or a directory with 777, passes. The disk is the one without the desktop, which
brings many more packages. On the live root filesystem looked at (core-vm) there is none the account can write; the installed disk was not looked at.

**N8 (B, low): two tiers of the test matrix are never run, and the file gives reasons that are no longer true.**
`README.md` and D10.2 speak of nightly and weekly cells; no workflow has a schedule, and nothing else calls
`test/matrix run --nightly`. Five cells wait for T09.12 because "the installed system has no rang, ao or vw":
`installer.sh` and `ao.sh` use them there today. A reader of the matrix believes in runs that do not happen.
Part of it is covered by other tests (`installer.sh`, `hw-boot.sh`, `desktop.sh`).

**N9 (B, low): the roadmap was not brought up to the code.** `12-roadmap.md:17` and `:19` say that Alpine's
`secureboot-hook` is installed and signs the boot image. The code has a program of its own,
`/usr/libexec/os/boot-image`, run by `kernel-hooks`; D02.9 and D09.15 carry a note that says so, the
roadmap and `11-distribution.md:194` do not. The table "Milestone task mapping" marks 12 of the 28 tasks of M1 as done
and none of M2. Whoever judges a milestone by its sentence, as this review had to, reads the wrong one.

## Security, read with one question: what can a program of the account do without being asked?

- `doas` without a password runs one program, `power-priv`: sleep, off, restart, a power profile, the
  brightness. So any program can turn the machine off, and it is not logged (`nolog`). Said in the installer
  and in D03.7; a decision, not a finding.
- `10-wheel.conf` and `ao.conf` ask for the password and keep it five minutes for that terminal (F105).
- `os-privd`: the socket is for the group `wheel`, the caller is known by the kernel's credentials, the shipped
  policy asks for everything, and only programs in directories of root alone are run. No way round it was found.
- NetworkManager without polkit: any program changes the network (meant, R03.7) and reads its passphrases (F99).
- `/run/os/agent.state` is the account's file in a directory of root: it can lie about the agent, nothing else.
- What root does by itself with files of the account: `os-diskwatch` empties the cache of mise as the
  account and follows no link. A restore of restic replaces links planted in the home and writes nothing
  through them (tried).
- Temporary files of root are made with `mktemp`. No script of root was found that takes `PATH` or
  configuration from the account.

## Suspicions that did not hold

- `su` from the account of the live medium to the root without a password (N1): no program there is setuid.
- An installer test that passes on an empty answer: none found; the tests ask for a control each time.
- `nls_ascii` untested on `core-vm`: the installer's own mount fails without it.

## Not checked

- No VM was started. N5 is from the code and the image.
- The unit tests of `cli/` and `views/` were read in part and not run; CI runs them in the build.
- `cli/src/pkg.rs` beyond its entry, `remote.rs`, `vault*.rs`, `netstate.rs` and the views: not read for security.
- The tests `apply.sh`, `diff.sh`, `boxes.sh`, `gen-commands.sh`, `reproducible.sh`, `showcase.sh`: only the checks they print or parts.
- The evidence of the other tasks; the published pages; the name searches of T03.11, T05.10, T06.12.
- Real hardware, and a serial line of a real machine.
