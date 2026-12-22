#!/usr/bin/env bash
# Runs the scenarios of one area of specs/BEHAVIOUR-SPECS.md: builds the workspace, extracts the
# scenarios from the specs, and runs them with behave, which boots the kernel in QEMU with the
# area's test unit as its first unit (test/features/environment.py). The kernel is built
# twice: as it is, and with the system call `test-seam` (the feature `test-seams`) apart, under
# code/target/seams, for the scenarios that ask for a build with test seams.
#
#   test/run.sh                 area 1.1
#   test/run.sh 1.2             the area named: 1.1 to 1.8
#   test/run.sh 1.1 --no-capture   further arguments go to behave
#
# From Windows: wsl -d dromos -- test/run.sh
set -euo pipefail

area="${1:-1.1}"
shift || true

root="$(cd "$(dirname "$0")/.." && pwd)"

(cd "$root/code" && cargo build \
    && cargo build -p dromos-kernel --features test-seams --target-dir "$root/code/target/seams")
python3 "$root/tools/specs/extract_features.py"

cd "$root/test"
exec python3 -W ignore::SyntaxWarning -m behave --tags="@area-$area" "$@" features
