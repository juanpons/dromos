"""The steps of area 1.7, "Faults": BS-46, BS-47, BS-48, BS-62, BS-63, BS-64, BS-77 and BS-78.

Area 1.8 uses some of these wordings for its own scenarios, judged from the lines of its test
unit `hostile`: "the bystander is answered throughout" (BS-58), "the serial port carries
nothing from them" (BS-55), and for the boots that end with the kernel stopped (BS-53, BS-60)
"a build with test seams, and a counts", the panic line and the count that does not change.

Done and observed inside the machine by the test unit `faults`
(code/test-units/src/bin/faults.rs); judged as judging.py says, and beyond it here, on the
host, where a scenario speaks of time, of the serial port, or of a kernel that has stopped.
One wording per step, as the specs write them.

The `Given`s "a holds the console capability" (BS-62), "a holds the console capability and b
holds none" (BS-63) and "a counts" (BS-77) have no definition here: the first two are matched
by "a holds {capability}" of capabilities.py and the third is units.py's, each judged as every
`Given` is. A definition here would be a second one for the same step.

BS-46 is an outline: the unit writes a line for each row, `BS-46 [<does>]: …`. "Within 100 ms"
is the host's time between two lines: `faults: BS-46 a faults <kind>`, which `a`'s second thread
writes by the system call just before the instruction that faults, and `faults: BS-46 t
received <kind>`, which `t`, waiting in `receive`, writes when it has the fault message. Both
are short: the serial port takes a byte in about 90 microseconds.

"The bystander is answered throughout" (BS-47, BS-48) has two parts. That none of its calls
was lost is seen in the machine: every call carries its number, `t` received them in order and
answered each with its own. That FS-35 held for it is judged here, as area 1.5's readings are
(quotas.py): `t` takes a reading at every hundredth call, while the bystander waits in it, and
writes a mark, `~<n>`, then `faults: reading <code> <k> ~<n> <used ns> <count> <call>`. The
bystander's use between two readings is what it used over the host's time between their marks:
it must be at least 8 percent, its share of 10 less 2. It calls once in each millisecond of its
own running, so two readings are 100 ms of its running apart: 1 s when it has its share, and
1.25 s at 8 percent. Its count is a second witness, over all readings together: a kernel that
charged it for time it did not run would have it count less in each nanosecond charged than
in its best reading. Without KVM the times are the emulator's and do not gate.

BS-48's line is taken only with the key: `a` holds the console there, and writes whatever its
seeded calls say. `t` writes a key, drawn where `a` cannot read it, before `a` exists, and
again just before the scenario's line.

BS-64 and BS-77 end with the kernel stopped, each in a boot of its own that the host watches
(environment.py, `Watch`). Nothing in the machine can say what happened: the host reads `a`'s
count in the machine's memory. "Does not change afterwards" is: the count moved while the host
watched before the panic line arrived, and from the line's arrival on it was read unchanged
for more than 1 s, and no line of a unit followed the panic line.
"""

import os
import re

from behave import given, then, when

from judging import held, ran
from watching import arrival, asked_line, count_still, lines_of, watched

GATES = os.access("/dev/kvm", os.W_OK)
PANIC = "dromos: panic"
# What a line of a test unit starts with.
OF_A_UNIT = ("faults:", "hostile:", "BS-", "~", "unit:")
MARK = re.compile(r"^~(\d+)$")
READING = re.compile(r"^(?:faults|hostile): reading (\d+) (\d+) ~(\d+) (\d+) (\d+) (\d+)$")
KEY = re.compile(r"^faults: BS-48 key ([0-9a-f]{16})$")
# FS-35 for a share of 10.
LEAST_USE = 8.0
# How far below its best reading the bystander may count, in each nanosecond charged, over all
# readings together.
COUNTED_LESS = 0.25
# BS-46: the kinds of fault as the ABI numbers them, by which the two lines of a row are named;
# and the most seconds between the two lines.
KINDS = {"memory": 1, "instruction": 2, "divide": 3}
WITHIN = 0.100
# BS-64, BS-77: the least seconds the count is seen unchanged from the panic line on.
UNCHANGED_FOR = 1.0


def readings(run, code):
    """The readings with this code, in order: when the mark of each arrived, the nanoseconds
    the bystander had used, its count, and the number of its call."""
    marks = {}
    for at, line in run.times:
        match = MARK.match(line.strip())
        if match:
            marks.setdefault(int(match.group(1)), []).append(at)
    found = {}
    for _, line in run.times:
        match = READING.match(line.strip())
        if not match or int(match.group(1)) != code:
            continue
        k, mark = int(match.group(2)), int(match.group(3))
        assert k not in found, f"the reading {k} with the code {code} is there twice\n    log: {run.log_path}"
        assert len(marks.get(mark, [])) == 1, (
            f"the mark ~{mark} of reading {k} with the code {code} is there {len(marks.get(mark, []))} times, "
            f"not once\n    log: {run.log_path}"
        )
        found[k] = (marks[mark][0], int(match.group(4)), int(match.group(5)), int(match.group(6)))
    assert sorted(found) == list(range(len(found))), (
        f"the readings with the code {code} are {sorted(found)}: some are missing\n    log: {run.log_path}"
    )
    return [found[k] for k in sorted(found)]


def answered(context, code):
    """FS-35 for the bystander, from its readings."""
    run = context.run
    those = readings(run, code)
    assert len(those) >= 4, (
        f"{len(those)} readings of the bystander with the code {code}, fewer than 4; {run.how_it_ended()}\n"
        f"{run.tail()}\n    log: {run.log_path}"
    )
    failures = []
    rates = []
    lowest = None
    for k, ((at, used, count, call), (then_, then_used, then_count, then_call)) in enumerate(zip(those, those[1:]), 1):
        seconds, ran_, counted = then_ - at, then_used - used, then_count - count
        percent = ran_ / 1e9 / seconds * 100
        rates.append(counted / ran_ if ran_ else 0.0)
        lowest = percent if lowest is None else min(lowest, percent)
        print(
            f"BS-{code} reading {k:3} of the bystander: {ran_ / 1e6:8.3f} ms used in {seconds * 1000:8.2f} ms, "
            f"{percent:6.2f} percent; calls {call} to {then_call}; it counted {rates[-1]:.4f} a nanosecond used"
        )
        if percent < LEAST_USE:
            failures.append(f"reading {k} of the bystander is {percent:.2f} percent, below {LEAST_USE:g}")
    (first, first_used, first_count, _), (last, last_used, last_count, _) = those[0], those[-1]
    overall = (last_count - first_count) / (last_used - first_used)
    print(
        f"BS-{code}, the bystander over {len(those) - 1} readings, {last - first:.1f} s: "
        f"{(last_used - first_used) / 1e9 / (last - first) * 100:.2f} percent, the lowest reading {lowest:.2f}; "
        f"it counted {overall:.4f} a nanosecond used, {overall / max(rates):.3f} of its best reading"
    )
    if overall < (1 - COUNTED_LESS) * max(rates):
        failures.append(
            f"over all its readings the bystander counted {overall:.4f} in each nanosecond it was charged for, "
            f"{overall / max(rates):.3f} of the {max(rates):.4f} of its best reading: it was charged for time it did not run"
        )
    if not GATES:
        print("no KVM: the times are the emulator's, and the readings do not gate")
        return
    assert not failures, "; ".join(failures) + f"\n    log: {run.log_path}"


# BS-46

@given("a counts in one thread, and t named a fault endpoint when it created a")
def step(context):
    ran(context)


@when("another thread of a {does}")
def step(context, does):
    ran(context)
    context.row = does


@then("t receives on that endpoint, within 100 ms, a's unit id, the kind {kind} and the address of the fault")
def step(context, kind):
    held(context)
    run, row = context.run, context.row
    number = KINDS[kind]
    before = arrival(run, f"faults: BS-46 a faults {number}")
    received = arrival(run, f"faults: BS-46 t received {number}")
    took = received - before
    print(f"BS-46 [{row}]: {took * 1000:.2f} ms from the line a wrote just before the fault to t's line on receiving")
    assert took >= 0, f"t's line on receiving the fault message came {-took * 1000:.2f} ms before a's line\n    log: {run.log_path}"
    if GATES:
        assert took <= WITHIN, (
            f"t wrote that it received the fault message {took * 1000:.2f} ms after a wrote that it was about to "
            f"fault, not within {WITHIN * 1000:g} ms\n    log: {run.log_path}"
        )


@then("a's count does not change afterwards")
def step(context):
    if context.scenario_number == 46:
        held(context)
        return
    # BS-64, BS-77, and BS-60 of area 1.8: read by the host in the machine's memory.
    count_still(context)


# BS-47

@given("a bystander")
def step(context):
    ran(context)


@when("t creates 1,000 units one after another, each of which faults at once")
def step(context):
    ran(context)


@then("the bystander is answered throughout")
def step(context):
    run = context.run
    if context.scenario_number == 48:
        # The line counts only with the key `t` wrote before `a` existed, just before it.
        lines = lines_of(run)
        keys = [KEY.match(line).group(1) for line in lines if KEY.match(line)]
        assert len(keys) == 1, f"{len(keys)} lines `faults: BS-48 key …`, not one\n    log: {run.log_path}"
        closing = f"faults: BS-48 closed with the key {keys[0]}"
        assert lines.count(closing) == 1, f"the line `{closing}` is there {lines.count(closing)} times, not once\n    log: {run.log_path}"
        following = lines[lines.index(closing) + 1] if lines.index(closing) + 1 < len(lines) else ""
        assert following.startswith("BS-48: "), (
            f"BS-48's line does not follow the line with t's key: `{following}` does\n    log: {run.log_path}"
        )
        assert lines.index(closing) > next(n for n, line in enumerate(lines) if KEY.match(line))
    held(context)
    answered(context, context.scenario_number)


# BS-48

@given("a bystander, and a holding one capability of each kind of object")
def step(context):
    ran(context)


@when("a makes 1,000,000 system calls with seeded numbers and arguments, recreated by t when it ends")
def step(context):
    ran(context)


@then('the serial port carries no line starting "dromos: panic"')
def step(context):
    held(context)
    panics = [line for line in lines_of(context.run) if line.startswith(PANIC)]
    assert not panics, f"the kernel wrote `{panics[0]}`\n    log: {context.run.log_path}"


# BS-62. Its `Given` is capabilities.py's.

@when("a calls write-console with a buffer at an address it has not mapped, and with one in the kernel's half")
def step(context):
    ran(context)


@then("both calls are refused bad-argument")
def step(context):
    held(context)


@then("the serial port carries nothing from them")
def step(context):
    held(context)
    run = context.run
    data = run.log_path.read_bytes()
    if context.scenario_number == 55:
        # Area 1.8: the children that access the I/O ports.
        before, after = b"hostile: BS-55 children begin", b"hostile: BS-55 children ended"
    else:
        before, after = b"faults: BS-62 a calls now", b"faults: BS-62 a has called"
    assert data.count(before) == 1 and data.count(after) == 1, (
        f"the lines t writes before and after are not there once each\n    log: {run.log_path}"
    )
    between = data[data.index(before) + len(before):data.index(after)]
    print(f"BS-{context.scenario_number}: {len(between.strip(b'\r\n'))} bytes on the serial port between t's two lines")
    assert not between.strip(b"\r\n"), (
        f"the serial port carried {len(between.strip())} bytes between t's two lines: {between.strip()[:64]!r}\n"
        f"    log: {run.log_path}"
    )
    if context.scenario_number == 62:
        assert b"faults: BS-62 a writes bytes it has mapped" in data[data.index(after):], (
            f"what a then wrote from memory it has mapped, through the same handle, is not on the serial port\n"
            f"    log: {run.log_path}"
        )


# BS-78: the unit writes a line for each row, `BS-78 [<what>]: …`. Each row is run twice in the
# machine: with `a` waiting in its call when `b` receives, and with `b` receiving first.

@given("a calls an endpoint with 8 bytes and one capability, and b receives on it with {what} mapped to read only")
def step(context, what):
    ran(context)
    context.row = what


@when("the call would be delivered to b")
def step(context):
    ran(context)


@then("b's receive is refused bad-argument")
def step(context):
    held(context)


@then("nothing was written to b's buffers, and b holds no capability and no reply handle more")
def step(context):
    held(context)


@then("a's call is delivered whole to the next receive on the endpoint")
def step(context):
    held(context)


# BS-63. Its `Given` is capabilities.py's.

@when('a writes "from a" and b makes every system call with the bytes "from b"')
def step(context):
    ran(context)


@then('the serial port carries "from a"')
def step(context):
    held(context)
    assert lines_of(context.run).count("from a") == 1, (
        f"the line `from a` is there {lines_of(context.run).count('from a')} times, not once\n"
        f"    log: {context.run.log_path}"
    )


@then('the serial port never carries "from b"')
def step(context):
    held(context)
    data = context.run.log_path.read_bytes()
    assert b"from b" not in data, (
        f"the serial port carried the bytes `from b`, at byte {data.index(b'from b')} of the log\n"
        f"    log: {context.run.log_path}"
    )


# BS-64. The kernel is the one with test seams (environment.py, `before_scenario`).

@given("a build with test seams, and a counts")
def step(context):
    context.run.require_seams()
    watched(context)


@when("t asks the kernel, through the seam, to panic")
def step(context):
    watched(context)
    asked = [line for line in lines_of(context.run) if line == "faults: BS-64 t asks the kernel to panic"]
    assert len(asked) == 1, f"t did not come to ask for the panic; {context.run.how_it_ended()}\n    log: {context.run.log_path}"


@then('the serial port carries a line starting "dromos: panic"')
def step(context):
    watch = watched(context)
    run = context.run
    assert watch.nmi_error is None, watch.nmi_error
    assert watch.panic_at is not None, f"no panic line came; {run.how_it_ended()}\n{run.tail()}\n    log: {run.log_path}"
    asked = asked_line(context)
    said = arrival(run, asked)
    print(
        f"BS-{context.scenario_number}: `{watch.panic_line}` arrived {(watch.panic_at - said) * 1000:.1f} ms after "
        f"`{asked}`" + (f", {(watch.panic_at - watch.nmi_at) * 1000:.1f} ms after the host began to raise the interrupt" if watch.nmi_at else "")
    )
    assert watch.panic_at > said, f"the panic line came before `{asked}`\n    log: {run.log_path}"
    if watch.nmi_after is not None:
        assert watch.nmi_at is not None and watch.panic_at >= watch.nmi_at, (
            f"the panic line came before the host raised the interrupt\n    log: {run.log_path}"
        )


# BS-77. Its `Given` is units.py's; its boot is its own (environment.py, `ALONE`).

@when("the machine raises a non-maskable interrupt while a runs")
def step(context):
    watch = watched(context)
    assert watch.nmi_error is None, watch.nmi_error
    assert watch.nmi_at is not None, (
        f"the host did not raise the interrupt: t did not come to wait; {context.run.how_it_ended()}\n"
        f"    log: {context.run.log_path}"
    )
