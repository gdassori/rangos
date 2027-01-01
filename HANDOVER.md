# T03.1, unpushed work (pull request 88)

Take the parent of this commit, e46bff8; this file does not belong in the pull request.

It is on top of 54363b0, with main of 2026-12-27. The red runs had one cause, F122: with iwd running while the two radios were loaded, the second could take the name of the first. The test loads the module and moves the second radio before it starts iwd (eaede15). A refused join deletes only the profile of its own attempt. `test/wifi.sh` passed whole under emulation. No run of CI has seen it.
