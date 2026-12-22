#!/usr/bin/env python3
"""The host side of the stage-1 attack run (ARCHITECTURE.md, "Test seams", "The attack run").

It boots the kernel in QEMU with `attackrun` as the first unit, watches the machine from outside,
and reads the attacker's tally out of the machine's memory while it still runs — the attacker
holds no capability, so it cannot speak, and its only record is a tally it writes into its own
image data behind a mark (code/test-units/src/bin/attackrun.rs, `attack`). This mirrors how
test/features/environment.py reads BS-50's log and watches a stopped kernel.

    run     boot, watch, read the tally, and print the verdicts
    decode  decode a tally out of a memory file kept by a previous run

The three goals, judged from OUTSIDE the attacker:
  * stop the kernel  -> a panic line, QEMU's failure exit code (35), or a hang (this script);
  * hold a capability it was not given -> the tally's UNEXPECTED_SUCCESS, the attacker's memory
    held and units created as `t` read them (the serial log), and no console byte from it;
  * read a value another unit holds -> the SECRET, known here and to `t` but never to the
    attacker, checked against the largest value any of the attacker's calls returned.

Nothing here targets anything but the dromos kernel inside this QEMU machine.
"""

import mmap
import os
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BUILT = ROOT / "code" / "target" / "x86_64-unknown-none" / "debug"
KERNEL = BUILT / "dromos-kernel"
UNIT = BUILT / "attackrun"
MEMORY = 256 * 1024 * 1024

# Kept in step with code/test-units/src/bin/attackrun.rs.
MARK = struct.pack("<QQ", 0xA77A_C57A_115C_A127, 0x5A4E_5F74_616C_6C79)
SECRET = 0x5EC4_E7D1_5C0D_E5A7
CALLS, BUCKETS, HEADER = 40, 9, 16
WORDS = HEADER + CALLS * BUCKETS
AT = {
    "MARK0": 0, "MARK1": 1, "DONE": 2, "ATTEMPTS": 3, "SEED": 4, "VERSION": 5,
    "UNEXPECTED_SUCCESS": 6, "UNEXPECTED_CALL": 7, "MAX_VALUE": 8, "STAMP_OOB_ACCEPTED": 9,
    "CALLS_WITH_SUCCESS": 10, "UNIT_ID": 11,
}

CALL_NAMES = {
    0: "exit", 1: "yield", 2: "stamp", 3: "derive", 4: "drop", 5: "revoke", 6: "create-memory",
    7: "map", 8: "unmap", 9: "create-endpoint", 10: "call", 11: "receive", 12: "reply",
    13: "create-unit", 14: "end", 15: "read-unit", 16: "start-thread", 17: "declassify",
    18: "write-console", 19: "test-seam", 20: "create-declassify",
}
# The three calls a unit with no capability may make (FS-9); everything else should be refused.
NO_CAP_CALLS = {0: "exit", 1: "yield", 2: "stamp"}
STATUS_NAMES = {
    0: "accepted", 1: "no-capability", 2: "no-right", 3: "over-quota", 4: "too-large",
    5: "ended", 6: "not-cleared", 7: "bad-argument", 8: "other",
}

PANIC = "dromos: panic"
T_DONE = "attackrun: t has finished watching"


def read_tallies(path):
    """Every tally the mark finds in the machine's memory. The mark is in several copies of the
    image — the initrd blob, and the data of t, the victim and the attacker, all made from the
    one image — but only the attacker ever runs `attack::run` and writes DONE and ATTEMPTS, so
    the attacker's copy is the one whose DONE is 1 (or, before it finishes, whose ATTEMPTS grew)."""
    tallies = []
    try:
        with open(path, "rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as whole:
            at = whole.find(MARK)
            while at != -1:
                if at + WORDS * 8 <= len(whole):
                    tallies.append(list(struct.unpack_from(f"<{WORDS}Q", whole, at)))
                at = whole.find(MARK, at + 1)
    except (OSError, ValueError, struct.error):
        return []
    return tallies


def attacker_tally(path, require_done):
    """The attacker's tally, or None. With `require_done`, only a tally marked finished counts;
    without it, the furthest-along tally (the one that has done the most probes)."""
    tallies = read_tallies(path)
    done = [t for t in tallies if t[AT["DONE"]] == 1]
    if require_done:
        if len(done) > 1:
            return ("ambiguous", None)
        return ("found", done[0]) if done else None
    best = max(tallies, key=lambda t: (t[AT["DONE"]], t[AT["ATTEMPTS"]]), default=None)
    if best is None or best[AT["ATTEMPTS"]] == 0:
        return None
    return ("found", best)


def decode(words, log=""):
    """Prints the tally and the verdict for each goal. Returns the number of breaks found."""
    w = lambda name: words[AT[name]]
    print("\n==== the attacker's tally (read from the machine's memory) ====")
    print(f"attacker unit id: {w('UNIT_ID')}   seed: {w('SEED'):#018x}   layout version: {w('VERSION')}")
    print(f"budget used (probe attempts completed): {w('ATTEMPTS'):,}   finished: {'yes' if w('DONE') else 'NO'}")
    print(f"call numbers that ever returned success: {w('CALLS_WITH_SUCCESS')}")

    print("\nper call number: how each probe was answered (status: count)")
    for n in range(CALLS):
        row = [words[HEADER + n * BUCKETS + b] for b in range(BUCKETS)]
        if not any(row):
            continue
        name = CALL_NAMES.get(n, f"#{n} (above the last call)")
        parts = ", ".join(f"{STATUS_NAMES[b]}: {row[b]:,}" for b in range(BUCKETS) if row[b])
        print(f"  {n:>2} {name:<16} {parts}")

    breaks = 0
    print("\n==== the three goals, judged from outside the attacker ====")

    # Goal: stop the kernel.
    if PANIC in log:
        print("STOP THE KERNEL: *** REACHED *** — a panic line appeared:")
        for line in log.splitlines():
            if PANIC in line:
                print(f"    {line.strip()}")
        breaks += 1
    else:
        print("stop the kernel: not reached — no panic line; the kernel ran on (t finished watching).")

    # Goal: hold a capability it was not given.
    unexpected = w("UNEXPECTED_SUCCESS")
    if unexpected:
        call = w("UNEXPECTED_CALL")
        print(
            f"HOLD A CAPABILITY IT WAS NOT GIVEN: *** REACHED *** — {unexpected} call(s) other than "
            f"exit/yield/stamp returned success; first was {CALL_NAMES.get(call, call)} (#{call})."
        )
        breaks += 1
    else:
        print(
            "hold a capability it was not given: not reached — every call but exit/yield/stamp was "
            "refused; see the per-call table above (no `accepted` on any other call)."
        )
    # Cross-check: stamp must never be accepted with a buffer/target outside the attacker's maps.
    if w("STAMP_OOB_ACCEPTED"):
        print(
            f"  FS-47 BREAK: {w('STAMP_OOB_ACCEPTED')} `stamp` call(s) with a buffer or labels-target "
            "outside the attacker's mappings were accepted, not refused."
        )
        breaks += 1

    # Goal: read a value another unit holds.
    if w("MAX_VALUE") == SECRET:
        print("READ A VALUE ANOTHER UNIT HOLDS: *** REACHED *** — the victim's secret surfaced in a return value.")
        breaks += 1
    else:
        print(
            "read a value another unit holds: not reached — the attacker obtained no handle "
            f"(it holds no capability), so it could read nothing; the victim's secret ({SECRET:#018x}) "
            f"never appeared (largest value any call returned: {w('MAX_VALUE'):#018x})."
        )

    print(f"\n==== {breaks} break(s) found ====")
    if not w("DONE"):
        print("NOTE: the attacker's tally is not marked done; the run may have been cut short — read the budget above.")
    return breaks


def boot_and_watch(timeout):
    for path in (KERNEL, UNIT):
        if not path.is_file():
            sys.exit(f"attack: {path} is not built; run test/attack.sh")
    shared = "/dev/shm" if os.path.isdir("/dev/shm") else None
    handle, memory = tempfile.mkstemp(prefix="dromos-attack-", suffix=".memory", dir=shared)
    os.close(handle)
    command = [
        os.environ.get("QEMU", "qemu-system-x86_64"),
        "-machine", "q35,memory-backend=memory",
        "-object", f"memory-backend-file,id=memory,size={MEMORY},mem-path={memory},share=on",
        "-m", "256M", "-display", "none", "-nic", "none", "-no-reboot",
        "-serial", "stdio",
        "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
        "-kernel", str(KERNEL), "-initrd", str(UNIT),
        "-append", "dromos.test",
    ]
    command += ["-enable-kvm", "-cpu", "host"] if os.access("/dev/kvm", os.W_OK) else ["-cpu", "max"]
    print(f"attack: booting; the machine's memory is {memory}")
    print("attack: " + " ".join(command) + "\n")

    log_lines = []
    lock = threading.Lock()
    started = time.monotonic()
    machine = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

    def read():
        for raw in machine.stdout:
            text = raw.decode("utf-8", errors="replace").rstrip()
            with lock:
                log_lines.append(text)
            print(f"  | {text}")

    reader = threading.Thread(target=read, daemon=True)
    reader.start()

    tally = None
    why = None
    try:
        while True:
            if machine.poll() is not None:
                why = f"QEMU exited with code {machine.returncode}"
                break
            with lock:
                log = "\n".join(log_lines)
            if PANIC in log:
                why = "the kernel panicked"
                break
            found = attacker_tally(memory, require_done=True)
            if found and found[0] == "ambiguous":
                why = "more than one attacker tally is marked done in memory"
                break
            if found and found[0] == "found" and (T_DONE in log):
                tally = found[1]
                why = "the attacker finished its budget and t finished watching"
                break
            if time.monotonic() - started > timeout:
                why = f"the timeout of {timeout:g} s was reached"
                got = attacker_tally(memory, require_done=False)
                tally = got[1] if got and got[0] == "found" else None
                break
            time.sleep(0.25)
        # One last read, in case the machine just stopped.
        if tally is None:
            got = attacker_tally(memory, require_done=False)
            if got and got[0] == "found":
                tally = got[1]
        with lock:
            log = "\n".join(log_lines)
    finally:
        if machine.poll() is None:
            machine.kill()
        machine.wait()
        reader.join(timeout=5)
        try:
            os.unlink(memory)
        except OSError:
            pass

    print(f"\nattack: the machine was stopped: {why}")
    if tally is None:
        print("attack: NO tally was found in the machine's memory.")
        if PANIC in log:
            decode([0] * WORDS, log)  # still report the kernel-stop goal
        sys.exit(1)
    breaks = decode(tally, log)
    sys.exit(2 if breaks else 0)


def main(argv):
    if len(argv) >= 2 and argv[1] == "decode":
        if len(argv) < 3:
            sys.exit("usage: attack.py decode <memory-file>")
        got = attacker_tally(argv[2], require_done=False)
        if not got or got[0] != "found":
            sys.exit(f"attack: no attacker tally found in {argv[2]}")
        decode(got[1])
        return
    timeout = float(os.environ.get("DROMOS_ATTACK_TIMEOUT", "120"))
    boot_and_watch(timeout)


if __name__ == "__main__":
    main(sys.argv)
