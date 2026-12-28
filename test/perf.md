# Performance gate (T10.7, D10.8)

From a checkout with the current core-vm build, run `test/perf.sh` (the
usual KVM/Docker test container, no network in the guest, 2 GiB RAM). If an
artifact or its runlevels are missing, the script builds the default image.
In CI the images come from the build job. Rebuild before measuring a changed
local checkout: the script does not identify a stale but complete local build.

The seven gated rows are the live UKI/ISO byte lengths, T03.2 kernel-start
clock to OS-READY, RAM used as reported by `free -m`, snapshot of the shipped
installer user view (read-only sources, no actions), lookup for the known
offline command `htop`, and agent-less check of the shipped installer view
files. The command measurements are on the serial root shell of the live
medium; no installed-user performance is inferred from them. The 10 ms
guest clock is amortized across 40 invocations in each batch, including
shell overhead; for check, divide also by the actual number of input files.
A discarded first boot precedes each set of three measured live boots;
the command batch is warmed once and five batch means are collected and their median used for each
CLI measurement. RAM is collected before running those commands.

The report gives limits both before and after the documented tolerance:
+5% for the estimated ISO size, +15% for timings, no extra UKI or RAM allowance.
The UKI uses the hard 25,000,000-byte bound in ruling 1.43. The T03.2
boot limit is read from the existing `[boot]` table, not copied. The other
variants and the installed login have their budgets in the same file and are
judged by `test/boot-times.sh` and `test/installed-network.sh`; disk usage has none yet.
No release-gate or nightly scheduling change is made here; the normal CI
drop-in measures the nightly run too when that workflow runs its full suite.

Every complete measurement (also a budget failure) appends its seven rows
to the local ignored `perf/history.tsv`, with commit, variant, metric, unit,
median, budget, effective limit and verdict. The part hands over only this
run's rows, table and raw samples to the CI collector/report; the docs-site
trend can aggregate those per-run artifacts (D11.6). No previous commits'
results are claimed to have been measured by this test.

Replay the gate without a VM:

```sh
test/perf.sh --check out/ci/perf.json
# A copy of budgets.toml with any effective limit lowered below the median:
test/perf.sh --check out/ci/perf.json --budgets /tmp/lower-budgets.toml
# exits 1 on an exceeded limit, or on missing/malformed samples.
```

Replay is for diagnosis and never appends history. `test/perf-test.py`
exercises this exact CLI with synthetic samples, tolerance boundaries,
invalid/missing samples, warmup/batch parsing, the actual guest shell loop
with isolated command/clock stand-ins, the F121 CI runner and per-run history.
