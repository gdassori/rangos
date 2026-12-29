#!/usr/bin/env python3
"""Exercise vw save against the built CLI and a disposable local Git repository."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent
VW = ROOT / "out/bin/vw"
PRODUCT_ID = subprocess.check_output(
    ["sh", "-c", '. ./recipe.conf; printf "%s" "$PRODUCT_ID"'],
    cwd=ROOT, text=True,
)


class SaveTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="vw-save-")
        self.addCleanup(self.temp.cleanup)
        self.home = Path(self.temp.name).resolve()
        self.views = self.home / ".local/share" / PRODUCT_ID / "views"
        (self.views / ".scratch").mkdir(parents=True)
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.env["HOME"] = str(self.home)
        self.git("init", "--quiet")
        self.git("config", "user.name", "Fixture")
        self.git("config", "user.email", "fixture@example.invalid")

    def git(self, *args):
        return subprocess.check_output(
            ["git", "-C", str(self.views), *args], env=self.env, text=True,
        ).strip()

    def draft(self, name):
        return self.views / ".scratch" / (name + ".view")

    def save(self, name):
        return subprocess.run(
            [str(VW), "save", name], cwd=self.home, env=self.env,
            capture_output=True, text=True, timeout=30,
        )

    def test_save_commits_only_the_view(self):
        source = 'view "Disk"\ntext t "Marker" <- touch marker\n'
        self.draft("disk").write_text(source)
        (self.views / "unrelated").write_text("keep staged")
        self.git("add", "--", "unrelated")
        result = self.save("disk")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.views / "disk.view").read_text(), source)
        self.assertFalse(self.draft("disk").exists())
        self.assertFalse((self.home / "marker").exists())
        self.assertEqual(self.git("show", "--format=", "--name-only", "HEAD"), "disk.view")
        self.assertEqual(self.git("log", "-1", "--format=%s"), "view: add disk")
        self.assertEqual(self.git("diff", "--cached", "--name-only"), "unrelated")

    def test_git_failure_preserves_draft_and_reports_partial_save(self):
        source = 'view "Disk"\ntext "Disk usage"\n'
        self.draft("disk").write_text(source)
        # Simulate an unavailable Git index using only this disposable repository.
        (self.views / ".git/index.lock").touch()
        result = self.save("disk")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("view saved but commit failed", result.stderr)
        self.assertEqual(self.draft("disk").read_text(), source)
        self.assertEqual((self.views / "disk.view").read_text(), source)


if __name__ == "__main__":
    unittest.main(verbosity=2)
