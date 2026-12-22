#!/usr/bin/env bash
# The boot test: build the kernel and the test units, boot the kernel in QEMU with a unit as
# its first unit and `dromos.test` on its command line, and pass when the kernel reports that
# its self-checks passed, that the first unit ran to its end, that every page a unit held
# was free again when it had, and that the kernel's code and constants were unchanged; with
# the unit `smoke`, also when smoke says that every check of area 1.4's calls, of area
# 1.5's accounts, of area 1.6's stamps and of area 1.7's faults was as expected, when the
# serial port carries what the unit with the console wrote and nothing of the unit without
# it, and no panic of the kernel; and, under KVM, that every share of the processor was
# within 2 points: under emulation time is not the machine's, and is reported only.
#
#   test/boot.sh            run the test with the unit `smoke`
#   UNIT=name test/boot.sh  with another program of code/test-units as the first unit
#   IMAGE=file test/boot.sh a first unit built elsewhere: no test unit is built
#   test/boot.sh --run      boot without the test word and leave the machine running (Ctrl-A X)
#   SEAMS=1 test/boot.sh    a kernel with the system call `test-seam` (the feature `test-seams`),
#                           built apart, under code/target/seams, so that it never stands
#                           where the kernel without seams does; smoke must then say that
#                           the seam was armed, and that it asked the kernel for the pages
#                           no unit is charged for
#
#   PANIC=case test/boot.sh the cases that stop the kernel (FS-49), each a build of smoke of
#                           its own (under code/target/panic) in which a unit counts and
#                           smoke says the count every 20 ms; the test passes when the
#                           serial port then carries one line starting "dromos: panic",
#                           nothing after it, and QEMU exits with the kernel's failure code
#                           (35):
#                             seam    smoke asks the kernel to panic, through the test seam
#                             fault   the kernel faults in its own code, through the seam
#                             double  the kernel outgrows its stack: a double fault
#                             twice   as seam, and the kernel, told so on its command
#                                     line, panics again inside its panic: still one line
#                             nmi     this script raises a non-maskable interrupt from
#                                     QEMU's monitor while the units run, and half a second
#                                     later another, which must add nothing; with any
#                                     kernel, and without the device QEMU exits by, so that
#                                     the machine stays, halted: QEMU is then told to quit
#                             mce     as nmi, a machine check: an error the processor
#                                     could not correct, in its first bank
#                             jump    the kernel jumps to an address of smoke's (FS-53)
#                             read    the kernel reads smoke's memory directly (FS-53)
#                             overflow  the kernel adds 1 to the largest number (FS-59)
#                             index   the kernel indexes an array past its end (FS-59)
#                           All but nmi and mce take the kernel with seams, whatever SEAMS
#                           says.
#
# APPEND adds words to the command line (dromos.debug), TIMEOUT changes the 180 s limit.
#
# A run that fails says each thing that failed it: QEMU's exit code if it is not the kernel's
# pass, and every line it looked for and did not find. Its serial output is kept, in the
# file it names (under KEEP, or the temporary directory).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/code/target/x86_64-unknown-none/debug"
unit="${IMAGE:-$out/${UNIT:-smoke}}"
qemu="${QEMU:-qemu-system-x86_64}"
panic="${PANIC:-}"
case "$panic" in
    "" | nmi | mce) ;;
    seam | fault | double | jump | read | overflow | index) SEAMS=1 ;;
    twice) SEAMS=1 APPEND="${APPEND:-} dromos.panic-twice" ;;
    *) echo "boot test: PANIC is one of seam, fault, double, twice, jump, read, overflow, index, nmi, mce" >&2; exit 2 ;;
esac
if [ -n "$panic" ]; then
    unit="$root/code/target/panic/x86_64-unknown-none/debug/smoke"
fi
if [ -n "${SEAMS:-}" ]; then
    kernel="$root/code/target/seams/x86_64-unknown-none/debug/dromos-kernel"
    seams=(--features test-seams --target-dir "$root/code/target/seams")
else
    kernel="$out/dromos-kernel"
    seams=()
fi

# The kernel and the one unit: another test unit that does not build does not stop this test.
(cd "$root/code" && cargo build -p dromos-kernel "${seams[@]}" \
    && if [ -n "$panic" ]; then
        DROMOS_PANIC="$panic" cargo build -p dromos-test-units --bin smoke --target-dir "$root/code/target/panic"
    elif [ -z "${IMAGE:-}" ]; then
        cargo build -p dromos-test-units --bin "${UNIT:-smoke}"
    fi)

# The kernel refuses a processor without SMEP and SMAP: all of the host's under KVM, all that
# QEMU emulates without.
if [ -w /dev/kvm ]; then
    accel=(-enable-kvm -cpu host)
    timed=1
else
    accel=(-cpu max)
    timed=
fi

common=(-machine q35 -m 256M -display none -nic none -no-reboot
    -kernel "$kernel" -initrd "$unit" "${accel[@]}")

if [ "${1:-}" = "--run" ]; then
    exec "$qemu" "${common[@]}" -serial stdio -append "console=ttyS0"
fi

log="$(mktemp)"
status=0
tested=("${common[@]}" -append "dromos.test ${APPEND:-}")
# The device a kernel in a test exits QEMU by. The case `nmi` goes without it: the kernel
# must stay halted, saying nothing more, with the timer running and at a second interrupt.
[ "$panic" = nmi ] || tested+=(-device isa-debug-exit,iobase=0xf4,iosize=0x04)
if [ "$panic" = nmi ] || [ "$panic" = mce ]; then
    # The serial port to the file and QEMU's monitor on a pipe: when smoke says that it
    # waits, the monitor is told to raise a non-maskable interrupt, or a machine check on
    # processor 0, bank 0: valid, uncorrected, enabled, the processor's state lost.
    [ "$panic" = nmi ] && fails="nmi" || fails="mce 0 0 0xb200000000000000 0x5 0x0 0x0"
    pipe="$(mktemp -u)"
    mkfifo "$pipe"
    timeout "${TIMEOUT:-180}" "$qemu" "${tested[@]}" -serial "file:$log" -monitor stdio <"$pipe" >/dev/null &
    exec 3>"$pipe"
    for _ in $(seq 300); do
        grep -q "waiting for the machine to fail" "$log" && break
        sleep 0.1
    done
    sleep 0.2
    echo "$fails" >&3
    if [ "$panic" = nmi ]; then
        sleep 0.5
        echo nmi >&3
        sleep 0.5
        echo quit >&3
    fi
    wait $! || status=$?
    exec 3>&-
    rm -f "$pipe"
    cat "$log"
else
    timeout "${TIMEOUT:-180}" "$qemu" "${tested[@]}" -serial stdio | tee "$log" || status=$?
fi

# isa-debug-exit: the kernel writes 0x10 for a pass and 0x11 for a failure, and QEMU exits
# with (0x10 << 1) | 1 or (0x11 << 1) | 1.
failed=()
expected=33
[ -z "$panic" ] || expected=35
[ "$panic" != nmi ] || expected=0
case "$status" in
    "$expected") ;;
    124) failed+=("QEMU did not exit within ${TIMEOUT:-180} s") ;;
    *) failed+=("QEMU exited with code $status, not with $expected") ;;
esac
# A line the serial output must carry, as a pattern of grep, and one it must not.
need() {
    grep -q "$1" "$log" || failed+=("no line: $1")
}
never() {
    ! grep -q "$1" "$log" || failed+=("a line that must not be: $1")
}
if [ -n "$panic" ]; then
    need "smoke: panic case $panic: a counts: [1-9]"
    need "^dromos: panic"
    [ "$(grep -c "^dromos: panic" "$log")" = 1 ] || failed+=("more than one panic line")
    never "THE KERNEL WENT ON"
    # Nor did it run or read what is a unit's (FS-53).
    never "THE KERNEL RAN"
    never "THE KERNEL READ"
    # Nothing after the panic: no unit ran again to say anything.
    last="$(tr -d '\r' <"$log" | grep -v '^$' | tail -n 1)"
    case "$last" in
        "dromos: panic"*) ;;
        *) failed+=("the last line is not the kernel's panic: $last") ;;
    esac
    if [ "${#failed[@]}" -eq 0 ]; then
        rm -f "$log"
        echo "boot test: passed (panic case $panic)"
        exit 0
    fi
else
need "dromos: self-checks passed"
need "dromos: all memory given back"
need "dromos: kernel image unchanged"
need "dromos: the first unit ended"
if [ -z "${IMAGE:-}${UNIT:-}" ]; then
    need "smoke: area 1.4: every check as expected: true"
    need "smoke: area 1.5: accounts: every check as expected: true"
    need "smoke: area 1.5: accounts while units come and go: as expected: true"
    need "smoke: area 1.6: every check as expected: true"
    need "smoke: area 1.7: every check as expected: true"
    # The console takes its capability (FS-48): what the unit holding it wrote, nothing of
    # the unit that does not, and nothing of a buffer that was not all the caller's (FS-47).
    need "smoke: area 1.7: from a"
    need "smoke: area 1.8: every check as expected: true"
    never "as expected: false"
    # Two units wrote 40 lines each at the same time (FS-48, FS-56): each line is one
    # unit's, whole.
    lines="$(tr -d '\r' <"$log" | grep -a "console [ab]: " || true)"
    whole="$(printf '%s\n' "$lines" | grep -c -E '^smoke: area 1\.8: console (a: a{171}|b: b{171})$' || true)"
    [ "$whole" = 80 ] && [ "$(printf '%s\n' "$lines" | wc -l)" = 80 ] \
        || failed+=("the console's lines of two units are not 80 whole lines: $whole whole")
    never "from b"
    never "UNSEEN"
    [ -z "$timed" ] || need "smoke: area 1.5: time: every share within 2 points: true"
    if [ -n "${SEAMS:-}" ]; then
        need "the kernel was asked [1-9][0-9]* time(s) for pages no unit is charged for"
        need "after test-seam Ok(()): .* as expected: true"
        # No call kept the kernel away for 2 ms (FS-56): by the least of each case's
        # makings under KVM; under emulation time is not the machine's.
        [ -z "$timed" ] || need "smoke: area 1.8: the kernel was never away for 2 ms: true"
    fi
fi
never "^dromos: panic"
fi

if [ "${#failed[@]}" -eq 0 ]; then
    rm -f "$log"
    echo "boot test: passed"
else
    kept="${KEEP:-${TMPDIR:-/tmp}}/dromos-boot-failed-$(date +%Y%m%d-%H%M%S)-$$.log"
    mkdir -p "$(dirname "$kept")" && mv "$log" "$kept"
    echo "boot test: FAILED (qemu exit code $status)"
    printf 'boot test:   %s\n' "${failed[@]}"
    echo "boot test: serial output kept in $kept"
    exit 1
fi
