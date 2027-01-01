# T02.17, unpushed work (pull request 54)

Take the parent of this commit, 525fa4b; this file does not belong in the pull request.

It is on top of 51796bf. Its red run had one cause: `test/net-pack-steps.sh` wrote under a `/sys` in a container, which Docker forbids on the runners. Here it writes nothing there (52595c5; 16 checks pass with a read-only `/sys`). Main of 2026-12-28 and the desktop are merged in, and the sizes in the plan are measured anew (e3bc7fa). `test/desktop.sh` passed on it under emulation. No run of CI has seen it.
