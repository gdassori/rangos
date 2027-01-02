#!/usr/bin/env python3
"""Check author-matching Git DCO trailers for the commits introduced by a PR."""
import argparse
import os
import subprocess
import sys


def git(*args):
    # Replacements must not change the identity or trailers being checked.
    env = dict(os.environ, GIT_NO_REPLACE_OBJECTS="1")
    return subprocess.run(
        ["git", *args], env=env, check=True, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    ).stdout


def revision(ref):
    return git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}").strip().decode("ascii")


def check(base, head, current_base):
    # The event base may predate a normal integration of the target branch.
    # Require the freshly fetched target to descend from the event's base.
    # If history was replaced, an exact new event is needed instead.
    git("merge-base", "--is-ancestor", base, current_base)
    # Integration merges are reviewed in the PR diff. DCO checks each
    # non-merge contribution, excluding commits already in the target.
    commits = git("rev-list", "--reverse", "--no-merges", head,
                  "--not", base, current_base).splitlines()
    bad = []
    for oid in commits:
        # Git parses the actual trailer block; similarly worded body text is
        # not a trailer. NUL separates every field without printing identity.
        fields = git(
            "-c", "trailer.separators=:", "show", "-s", "--no-show-signature",
            "--format=%an%x00%ae%x00%(trailers:key=Signed-off-by,valueonly,unfold,separator=%x00)",
            oid.decode("ascii"),
        ).rstrip(b"\n").split(b"\0")
        name, email, *signoffs = fields
        if not name or not email or name + b" <" + email + b">" not in signoffs:
            bad.append(oid.decode("ascii"))
    for oid in bad:
        print(f"FAIL - {oid[:12]}: missing author-matching Signed-off-by trailer")
    if bad:
        print(f"dco: {len(bad)} of {len(commits)} commits failed")
        return 1
    print(f"ok   - dco: {len(commits)} commits have author-matching sign-offs")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", help="base revision")
    parser.add_argument("head", help="head revision")
    parser.add_argument("--current-base", required=True,
                        help="fetched target branch revision")
    args = parser.parse_args()
    try:
        if git("rev-parse", "--is-shallow-repository").strip() != b"false":
            print("FAIL - dco: complete Git history is required", file=sys.stderr)
            return 2
        return check(revision(args.base), revision(args.head), revision(args.current_base))
    except (OSError, ValueError, UnicodeError, subprocess.CalledProcessError):
        # Git diagnostics may contain local paths or identity data.
        print("FAIL - dco: cannot inspect the exact commit range", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
