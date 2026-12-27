#!/bin/sh
# Usage: test/ci-kvm.sh
# Makes /dev/kvm usable by an unprivileged container on a GitHub-hosted runner (the udev
# rule of plan/design/10-quality.md, D10.3) and refuses to go on without it: a runner
# without /dev/kvm must fail here, clearly, rather than silently fall back to a slow TCG
# boot later (T10.1). For the CI workflow only, once per job that boots something: it
# changes the udev rules of the machine it runs on.
set -eu
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "ci-kvm: this is for a runner of the CI workflow, not for this machine" >&2; exit 2; }
echo 'KERNEL=="kvm", GROUP="kvm", MODE="0666", OPTIONS+="static_node=kvm"' \
	| sudo tee /etc/udev/rules.d/99-kvm4all.rules
sudo udevadm control --reload-rules
sudo udevadm trigger --name-match=kvm
if [ ! -e /dev/kvm ]; then
	echo "::error::/dev/kvm is not present on this runner - no hardware acceleration available; refusing to fall back to a silently slow TCG boot" >&2
	exit 1
fi
ls -l /dev/kvm
