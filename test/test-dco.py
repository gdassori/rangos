#!/usr/bin/env python3
"""DCO policy regression fixtures, using only disposable local repositories."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

CHECKER = Path(__file__).resolve().parents[1] / "scripts/check-dco.py"
AUTHOR = "Fixture Contributor"
EMAIL = "fixture@example.org"
ENV = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
ENV.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
           GIT_AUTHOR_NAME=AUTHOR, GIT_AUTHOR_EMAIL=EMAIL,
           GIT_COMMITTER_NAME=AUTHOR, GIT_COMMITTER_EMAIL=EMAIL)


class DcoTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.git("init", "-q", "-b", "main")
        self.base = self.commit("historical unsigned base")
        self.git("switch", "-q", "-c", "contribution")

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.root, env=ENV,
                              check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, message, signed=False):
        self.git("commit", "-q", "--allow-empty", *(["-s"] if signed else []), "-m", message)
        return self.git("rev-parse", "HEAD")

    def check(self, expected, base=None, head="HEAD", current_base="main"):
        result = subprocess.run(
            [sys.executable, str(CHECKER), self.base if base is None else base, head,
             "--current-base", current_base],
            cwd=self.root, env=ENV, capture_output=True, text=True,
        )
        self.assertEqual(expected, result.returncode, result.stdout + result.stderr)
        self.assertNotIn(EMAIL, result.stdout + result.stderr)
        return result.stdout + result.stderr

    def test_signed_and_old_unsigned(self):
        self.commit("signed", signed=True)
        self.assertIn("1 commits have", self.check(0))

    def test_unsigned(self):
        bad = self.commit("unsigned")
        self.assertIn(bad[:12], self.check(1))

    def test_signoff_must_match_author(self):
        self.commit("wrong\n\nSigned-off-by: Another Fixture <other@example.org>")
        self.check(1)

    def test_body_is_not_trailer(self):
        self.commit(f"body\n\nSigned-off-by: {AUTHOR} <{EMAIL}>\n\nMore prose.")
        self.check(1)

    def test_one_of_several_matches(self):
        self.commit("several\n\nSigned-off-by: Another Fixture <other@example.org>", signed=True)
        self.check(0)

    def test_checks_every_introduced_commit(self):
        bad = self.commit("unsigned")
        self.commit("signed", signed=True)
        self.assertIn(bad[:12], self.check(1))

    def integration(self, signed):
        introduced = self.commit("contribution", signed=signed)
        self.git("switch", "-q", "main")
        historical = self.commit("new target history")
        self.git("switch", "-q", "contribution")
        self.git("merge", "-q", "--no-ff", "main", "-m", "integrate target")
        return introduced, historical

    def test_merge_and_new_target_history_are_not_contributions(self):
        _, historical = self.integration(signed=True)
        output = self.check(0)
        self.assertIn("1 commits have", output)
        self.assertNotIn(historical[:12], output)

    def test_unsigned_contribution_still_fails_after_integration(self):
        introduced, historical = self.integration(signed=False)
        output = self.check(1)
        self.assertIn(introduced[:12], output)
        self.assertNotIn(historical[:12], output)
        self.assertIn("1 of 1 commits failed", output)

    def test_missing_current_target_is_not_success(self):
        self.commit("signed", signed=True)
        self.assertIn("cannot inspect", self.check(2, current_base="no-such-target"))

    def test_rewritten_target_is_not_success(self):
        signed = self.commit("signed", signed=True)
        self.git("switch", "-q", "main")
        historical = self.commit("event base")
        self.assertIn("cannot inspect", self.check(2, base=historical,
                                                  head=signed, current_base=self.base))

    def test_unknown_revision_is_not_success(self):
        self.assertIn("cannot inspect", self.check(2, base="no-such-ref"))

    def test_shallow_history_is_not_success(self):
        self.commit("signed", signed=True)
        clone = self.root / "shallow"
        self.git("clone", "-q", "--depth=1", self.root.as_uri(), str(clone))
        self.root = clone
        self.assertIn("complete Git history", self.check(2, base="HEAD"))


if __name__ == "__main__":
    unittest.main()
