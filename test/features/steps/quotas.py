"""The steps of area 1.5, "Quotas": BS-28 to BS-36, and BS-74.

Done and observed inside the machine by the test unit `quotas`
(code/test-units/src/bin/quotas.rs); judged as judging.py says.
One wording per step, as the specs write them.

BS-29 is an outline: the unit writes a line for each row, `BS-29 [<things>]: …`, and a row is
judged by its own.

Processor time (BS-32 to BS-35) is judged here, on the host, since a unit has no clock and a
share is a share of real time. `t` takes a reading of the processor time each unit has used
and of how far each has counted, and at once writes a line `~<n>`, a mark; then the line
`quotas: reading <code> <k> ~<n> <unit> <used ns> <count> …` with what it read. The time between
two readings is the time between the arrivals of their marks (environment.py, `Run.times`), and
a unit's use is the change in its used nanoseconds over that time.

The error of a reading. The host's clock is the raw one (environment.py, `clock`), as the
kernel's is the processor's. The host notes a mark late by what the pipe and its own thread
take, and `t` writes it up to 2 ms of other units' running after it read: marks that are to be
1 s apart arrive 996.5 to 1,005.2 ms apart, so an interval is known to about 0.5 %, which for a
share of 50 is 0.25 points. Each run shows how the two clocks agree: `t`, alone and with its
share of 100, spins for 1 s of its own processor time between two readings, before the timed
scenarios and after (codes 1 and 2); the kernel's time over the host's must be between 99.5
and 100.5 percent in one of the two, else no reading is judged. Measured in twenty such
seconds: 99.97 to 100.06 percent; the half percent is the error of an interval, above. One of
the two is enough because whatever else runs on the host can take a part of a second from the
machine or from this reader.

The kernel's word is checked against what the units did, in two ways, each over all the
readings of a scenario together: the host can stall the machine for half a second, which the
kernel charges to whoever runs and the unit does not see as running, and in one reading of 1 s
that halves what a unit measured (seen: 0.42 and 0.45 of its charge), in ten it takes a
twentieth.

Every unit that spins measures for how long it runs, with the processor's own counter, which
it reads at every count; `t` alone gives the ticks of that counter in a nanosecond. A unit
that ran uncharged measures more than it was charged, which fails a scenario whose readings
are to be no more than a share, beyond RAN_MORE: no unit measured more than 0.987 of its
charge over a scenario, and 1.03 leaves room for the reference itself. A unit charged for time
it did not run measures less, which fails a scenario whose readings are to be no less than a
share, beyond RAN_LESS. A unit is charged for more than its own running, by design
(ARCHITECTURE.md, "The scheduler"): the machines below the kernel interrupt it, and it pays.
Over a scenario, in ten runs, where a reading is to be no less than a share: a share of 10
beside others 0.897 to 0.935 of its charge, 30 and 50 beside others 0.968 to 0.987, 50 alone
0.962 to 0.975. RAN_LESS is 0.20: the lowest of those less a stall of a whole second in the
ten. So a kernel that charges a fifth more than it runs a unit is seen, and one that charges
less than that more is not. (A share of 10 on an idle processor measures 0.814 to 0.829; its
readings are only to be no more than its share.)

And every unit counts in the same loop, and `t` alone gives how far that loop counts in a
nanosecond: a coarser witness, since a unit that runs in short turns counts less in a
nanosecond than one that runs on. Over a scenario, where it is judged: 0.892 to 1.028. It
fails below 0.75 and above 1.10.

The use the scenarios bound is the kernel's charge over the host's time, as the specs say a
reading is; what the unit ran by its own measure is printed beside it and bounds nothing.

Without KVM the times are the emulator's: the readings are printed and do not gate
(ARCHITECTURE.md, "Test seams").
"""

import os
import re

from behave import given, then, when

from judging import held, ran

MARK = re.compile(r"^~(\d+)$")
READING = re.compile(r"^quotas: reading (\d+) (\d+) ~(\d+)((?: \S+ \d+ \d+ \d+)+)$")
# The readings of `t` alone, and what the kernel's time over the host's may be there.
ALONE = (1, 2)
ALONE_RAN = (0.995, 1.005)
# How far what a unit measured as its running may be below what it was charged, and above it.
RAN_LESS = 0.20
RAN_MORE = 0.03
# How far a unit's count per nanosecond charged may be below that of `t` alone, and above it.
COUNTED_LESS = 0.25
COUNTED_MORE = 0.10
# How far the time between two readings may be from what the scenario says. `t` times a second
# as the processor time its share of 10 gives it in one, so a kernel that gives it 8 percent,
# which FS-35 allows, makes a reading 1.25 s long.
APART = 0.25
GATES = os.access("/dev/kvm", os.W_OK)


def readings(run, code):
    """The readings with this code, in order: for each, when its mark arrived and, by unit,
    the nanoseconds used and the count."""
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
        k, mark, words = int(match.group(2)), int(match.group(3)), match.group(4).split()
        assert k not in found, f"the reading {k} with the code {code} is there twice\n    log: {run.log_path}"
        assert len(marks.get(mark, [])) == 1, (
            f"the mark ~{mark} of reading {k} with the code {code} is there {len(marks.get(mark, []))} times, "
            f"not once\n    log: {run.log_path}"
        )
        units = {words[n]: tuple(int(word) for word in words[n + 1:n + 4]) for n in range(0, len(words), 4)}
        found[k] = (marks[mark][0], units)
    assert sorted(found) == list(range(len(found))), (
        f"the readings with the code {code} are {sorted(found)}: some are missing\n    log: {run.log_path}"
    )
    return [found[k] for k in sorted(found)]


def intervals(run, code, expected):
    """Between each reading and the next: the seconds and, by unit, the nanoseconds used and
    the counts."""
    those = readings(run, code)
    assert len(those) == expected + 1, (
        f"{len(those)} readings with the code {code}, not {expected + 1}; {run.how_it_ended()}\n"
        f"{run.tail()}\n    log: {run.log_path}"
    )
    between = []
    for (at, units), (then_, then_units) in zip(those, those[1:]):
        between.append((
            then_ - at,
            {name: tuple(after - before for before, after in zip(units[name], then_units[name])) for name in units},
        ))
    return between


def alone(run):
    """What `t` alone gives, before and after, the larger of the two: how far the loop every
    unit spins in counts in a nanosecond of running, and the ticks of the processor's counter
    in one. Fails if the kernel's time and the host's agree in neither: something else on the
    host can take a second of the two, not both."""
    rates, ticks, agree = [], [], []
    for code in ALONE:
        ((seconds, units),) = intervals(run, code, 1)
        used, count, ran_ticks = units["t"]
        ran_ = used / 1e9 / seconds
        print(
            f"t alone ({'before' if code == 1 else 'after'}): {used / 1e6:.2f} ms used in {seconds * 1000:.2f} ms "
            f"of the host's time, {ran_ * 100:.2f} percent; it counted {count}, {count / seconds / 1e9:.5f} a "
            f"nanosecond, and measured {ran_ticks} ticks, {ran_ticks / seconds / 1e9:.5f} a nanosecond"
        )
        agree.append(ALONE_RAN[0] <= ran_ <= ALONE_RAN[1])
        rates.append(count / seconds / 1e9)
        ticks.append(ran_ticks / seconds / 1e9)
    if GATES:
        assert any(agree), (
            "t alone, with a share of 100, did not use between 99.5 and 100.5 percent of the host's time, before or "
            f"after: the kernel's time and the host's disagree, and no reading shows anything\n    log: {run.log_path}"
        )
    return max(rates), max(ticks)


def judged(context, code, name, expected, low=None, high=None, apart=None, within=APART):
    """Each reading of `name`: its use in percent of the time between the two marks, which
    must be within `low` and `high`; with `apart`, the seconds the marks must be apart, to
    within the part `within` of them. And what the unit did in the time it was charged for:
    a unit held to at least its share must have run for it, one held to at most its share
    must not have run for more."""
    run = context.run
    rate, ticks = alone(run)
    failures = []
    whole = [0, 0, 0]
    for k, (seconds, units) in enumerate(intervals(run, code, expected), 1):
        used, count, ran_ticks = units[name]
        whole = [sum_ + more_ for sum_, more_ in zip(whole, units[name])]
        percent = used / 1e9 / seconds * 100
        ran_ = ran_ticks / ticks / used if used else 0.0
        counted = count / rate / used if used else 0.0
        print(
            f"BS-{code} reading {k:2} of {name}: {used / 1e6:8.3f} ms used in {seconds * 1000:8.2f} ms, "
            f"{percent:6.2f} percent; by its own measure it ran {ran_ticks / ticks / 1e6:8.3f} ms, {ran_:.3f} of that, "
            f"{ran_ticks / ticks / 1e9 / seconds * 100:6.2f} percent, "
            f"and counted {counted:.3f} of what t alone counts in it"
        )
        if apart is not None and abs(seconds - apart) > within * apart:
            failures.append(f"reading {k} was taken {seconds:.3f} s after the one before, not {apart:g} s")
        if low is not None and percent < low:
            failures.append(f"reading {k} of {name} is {percent:.2f} percent, below {low}")
        if high is not None and percent > high:
            failures.append(f"reading {k} of {name} is {percent:.2f} percent, above {high}")
    # What the unit did, over all the readings: the host can stall the machine for a part of a
    # second, which the kernel charges to whoever runs and the unit does not see as running.
    used, count, ran_ticks = whole
    ran_ = ran_ticks / ticks / used if used else 0.0
    counted = count / rate / used if used else 0.0
    print(
        f"BS-{code}, {name} over all readings: charged {used / 1e6:.3f} ms; by its own measure it ran "
        f"{ran_ticks / ticks / 1e6:.3f} ms, {ran_:.3f} of that, and counted {counted:.3f} of what t alone counts in it"
    )
    less = ran_ < 1 - RAN_LESS or counted < 1 - COUNTED_LESS
    more = ran_ > 1 + RAN_MORE or counted > 1 + COUNTED_MORE
    if (low is not None and less) or (high is not None and more):
        failures.append(
            f"over all its readings {name} was charged {used / 1e6:.3f} ms; by its own measure it ran "
            f"{ran_ticks / ticks / 1e6:.3f} ms, {ran_:.3f} of that, and it counted {counted:.3f} of what t alone "
            "counts in that time"
        )
    if not GATES:
        print("no KVM: the times are the emulator's, and the readings do not gate")
        return
    assert not failures, "; ".join(failures) + f"\n    log: {run.log_path}"


# BS-28

@given("a has a memory quota of 16 MiB")
def step(context):
    ran(context)


@when("a creates {things} until one is refused")
def step(context, things):
    ran(context)
    # BS-29's rows have a line each; BS-28 has one.
    if context.scenario_number == 29:
        context.row = things


@then("the refusal is over-quota")
def step(context):
    held(context)


@then("a then holds no more than 16 MiB")
def step(context):
    held(context)


@then("every memory object a created still reads and writes")
def step(context):
    held(context)


# BS-29

@given("a and b each have a memory quota of 16 MiB")
def step(context):
    ran(context)


@then("b can then create memory objects up to its own 16 MiB")
def step(context):
    held(context)


# BS-74. Its `Given` is in seams.py.

@when(
    "a, b and c create and end units, memory objects, endpoints, threads, capabilities and mappings "
    "in 10,000 seeded steps, and t asks the kernel through the seam after every 100"
)
def step(context):
    ran(context)


@then("the kernel finds no page in use that no unit is charged for, each time")
def step(context):
    held(context)


# BS-30

@given("a has 64 MiB of its memory quota left")
def step(context):
    ran(context)


@when("a creates b with 48 MiB, and then tries to create c with 17 MiB")
def step(context):
    ran(context)


@then("b is created")
def step(context):
    held(context)


@then("c is refused over-quota")
def step(context):
    held(context)


@then("a can then create memory objects up to 16 MiB and no more")
def step(context):
    held(context)


# BS-31

@given("a with 64 MiB left created b with 48 MiB")
def step(context):
    ran(context)


@when("a ends b")
def step(context):
    ran(context)


@then("a can create memory objects up to 64 MiB")
def step(context):
    held(context)


# BS-32

@given("a, created by t with a quota of 16 MiB and a share of 50, holds one memory object of 8 MiB and created b")
def step(context):
    ran(context)


@when("a spins for 2 s and t reads a")
def step(context):
    ran(context)


@then("t reads a's id, t's id as its creator, the quota, and b's id among the units it created")
def step(context):
    held(context)


@then("the memory held is between 8 MiB and 8 MiB plus 8 pages")
def step(context):
    held(context)


@then("the processor time used is between 980 ms and 1,020 ms")
def step(context):
    held(context)
    # a called t when it began to spin and when it had used 1 s more; with its share of 50 that
    # is 2 s later. What it used in 2 s is what it used between the marks, over their time.
    judged(context, 32, "a", 1, low=49, high=51, apart=2.0, within=0.05)
    ((seconds, units),) = intervals(context.run, 32, 1)
    print(f"BS-32: in 2 s a used {units['a'][0] / 1e6 * 2 / seconds:.2f} ms")


# BS-33

@given("a, b and c have processor shares of 10, 30 and 50, and t keeps 10")
def step(context):
    ran(context)


@when("all three spin for 10 s and t reads each one's use every second")
def step(context):
    ran(context)


@then("no reading of {unit} is outside {low:d} to {high:d} percent")
def step(context, unit, low, high):
    held(context)
    judged(context, 33, unit, 10, low=low, high=high, apart=1.0)


# BS-34

@given("a has a processor share of 10 and no other unit is runnable")
def step(context):
    ran(context)


@when("a spins for 10 s")
def step(context):
    ran(context)


@then("no reading of a's use is above {high:d} percent")
def step(context, high):
    held(context)
    # a called t each 100 ms of its own processor time: the readings are as far apart as the
    # kernel let it run, 1 s if it held a to its share.
    judged(context, 34, "a", 10, high=high)


# BS-35

@given("a has a processor share of 30, d a share of 60, and t keeps 10")
def step(context):
    ran(context)


@when("a and t spin for 10 s while d creates spinning units with a share of 50 and ends them, in a loop")
def step(context):
    ran(context)


@then("no reading of a's use is below {low:d} percent")
def step(context, low):
    held(context)
    judged(context, 35, "a", 10, low=low, apart=1.0)


@then("no reading of t's own use is below {low:d} percent")
def step(context, low):
    held(context)
    judged(context, 35, "t", 10, low=low, apart=1.0)


# BS-36. Its `Then`s are BS-30's.

@given("a has a processor share of 40")
def step(context):
    ran(context)


@when("a creates b with a share of 30, and then c with a share of 20")
def step(context):
    ran(context)
