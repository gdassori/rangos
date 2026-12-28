#!/usr/bin/env python3
"""Exercise the host guard with a fake Docker command; not a signing drill."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
DONE = "ok   - disposable ISO and APK rotation drill complete"


class Wrapper(unittest.TestCase):
    def test_completion_and_container_status(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "test").mkdir()
            (root / "out/bin").mkdir(parents=True)
            (root / "bin").mkdir()
            shutil.copyfile(ROOT / "recipe.conf", root / "recipe.conf")
            script = root / "test/key-rotation.sh"
            shutil.copyfile(ROOT / "test/key-rotation.sh", script)
            verifier = root / "out/bin/os-verify"
            verifier.write_text("#!/bin/sh\nexit 99\n")
            verifier.chmod(0o755)
            docker = root / "bin/docker"
            docker.write_text('''#!/bin/sh
# Without -i this models the previously empty sh -s in the container.
attached=no
for arg do [ "$arg" != -i ] || attached=yes; done
[ "$attached" = yes ] || exit 0
body=$(cat)
printf '%s\\n' "$body" | grep -qFx 'ok "disposable ISO and APK rotation drill complete"' || exit 98
case "$MODE" in
empty) exit 0 ;;
partial) echo 'ok   - old client accepts original manifest' ;;
complete|after|error)
    echo 'ok   - revoked signer rejected'
    echo 'ok   - disposable ISO and APK rotation drill complete'
    case "$MODE" in after) echo unexpected;; error) exit 42;; esac ;;
*) exit 99 ;;
esac
''')
            docker.chmod(0o755)
            for mode, success in (("empty", False), ("partial", False),
                                  ("after", False), ("error", False), ("complete", True)):
                with self.subTest(mode=mode):
                    result = subprocess.run(["sh", str(script)], text=True,
                        capture_output=True, env=dict(os.environ,
                            PATH=f"{root / 'bin'}:{os.environ['PATH']}", MODE=mode))
                    self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
                    if success:
                        self.assertEqual(result.stdout.splitlines()[-1], DONE)
                    else:
                        self.assertIn("FAIL - key rotation", result.stderr)
                        self.assertIn("exited 42" if mode == "error" else "did not report completion", result.stderr)


if __name__ == "__main__":
    unittest.main()
