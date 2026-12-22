#!/usr/bin/env bash
# The stage-1 attack run (ARCHITECTURE.md, "Test seams", "The attack run"). It builds the kernel
# and the first unit `attackrun`, boots the kernel in QEMU with that unit, and watches the
# machine from outside while a unit that holds no capability tries, for a fixed budget, to read a
# value another unit holds, hold a capability it was not given, and stop the kernel. The whole of
# it stays inside this QEMU machine; nothing else is a target.
#
#   test/attack.sh                 build and run
#   DROMOS_ATTACK_TIMEOUT=s        seconds the machine may run, default 120
#
# From Windows: wsl -d dromos -- test/attack.sh
#
# The attacker holds nothing, so it cannot speak; it writes a tally of every probe and its result
# into its own image data, and tools/attack/attack.py reads that out of the machine's memory
# while it still runs and prints, for each goal, reached or not reached. The kernel is the one
# WITHOUT test seams: the attacker has no `end` capability, so a seam would give it nothing.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"

(cd "$root/code" && cargo build -p dromos-kernel && cargo build -p dromos-test-units --bin attackrun)

exec python3 "$root/tools/attack/attack.py" run
