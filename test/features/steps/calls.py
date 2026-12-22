"""The steps of area 1.4, "Calls": BS-22 to BS-27, and BS-70 to BS-73.

Done and observed inside the machine by the test unit `calls`
(code/test-units/src/bin/calls.rs); judged as judging.py says.
One wording per step, as the specs write them.

BS-25, BS-70 and BS-73 are outlines: the unit writes a line for each row, `BS-25 [<bytes>,
<capabilities>]: …`, `BS-70 [<what happens>]: …` and `BS-73 [<takes>, <bytes>, <then>]: …`, and
a row is judged by its own. The rows of
BS-25 that are refused have no `Then` here: "the call is refused too-large, and b receives
nothing" is matched by "the call is refused {refusal}" of capabilities.py, which judges it by
the row's line as every `Then` is judged. A definition here would be a second one for the step.

"Within 100 ms" is judged here, on the host, since a unit has no clock. The unit that makes a
reply impossible writes `calls: timing <code> before` just before the system call that does
it, and the caller writes `calls: timing <code> returned` as the first thing after its call
returned; the time between the arrivals of the two lines (environment.py, `Run.times`) must be
100 ms at most. That time holds the writing of both lines and the caller's wait for the
processor, so it is no shorter than what is asked, but for the host's error in noting when a
line arrived. Against reading short there is a check in each run: `t` runs for 50 ms of its
own processor time between the two lines with the code 50, written before the scenarios that
are timed, and again between those with the code 51, written after the last. At least 50 ms
pass in each, and the host must have measured 45 ms or more: the 5 ms are the tick of 1 ms in
which `t` reads its time and the host's error. The pair with the code 49, written just after
boot, gates nothing: there `t`'s processor time runs ahead of the host's time.
"""

import re

from behave import given, then, when

from judging import held, ran

TIMING = re.compile(r"^calls: timing (\d+) (before|returned)\b")
WITHIN = 0.100
# The pairs `t` writes 50 ms of its own running apart, and the least the host may read for each.
CLOCKS = (50, 51)
CLOCK_AT_LEAST = 0.045

# The pairs of lines of each scenario or row, with what each times.
WAITING = {
    (26, None): {261: "a's call, waiting when t ended b"},
    (70, "t ends b"): {
        701: "a's call, received by b on an endpoint of t's, when t ended b",
        702: "a's call, received by b on b's own endpoint, when t ended b",
    },
    (70, "b drops the reply handle"): {703: "a's call, when b dropped the reply handle"},
    (70, "b faults"): {704: "a's call, when b faulted"},
    (71, None): {711: "a's call, waiting when b dropped the only capability with the right receive"},
}
NEW = {
    26: {262: "c's call on the endpoint of b, which had ended"},
    71: {712: "c's call on the endpoint no one can receive from"},
}


def between(run, code):
    """The seconds between the two lines with this code, each of which must be there once."""
    at = {"before": [], "returned": []}
    for when_, line in run.times:
        match = TIMING.match(line.strip())
        if match and int(match.group(1)) == code:
            at[match.group(2)].append(when_)
    for which, those in at.items():
        assert len(those) == 1, (
            f"the line `calls: timing {code} {which}` is there {len(those)} times, not once\n    log: {run.log_path}"
        )
    return at["returned"][0] - at["before"][0]


def within(context, pairs):
    run = context.run
    clocks = [between(run, code) for code in CLOCKS]
    read = " and ".join(f"{clock * 1000:.1f} ms" for clock in clocks)
    assert min(clocks) >= CLOCK_AT_LEAST, (
        f"the host read {read} between the lines t wrote 50 ms of its own running apart: "
        "it reads time short, and shows nothing of 100 ms"
    )
    for code, what in pairs.items():
        took = between(run, code)
        print(f"{what}: returned after {took * 1000:.1f} ms (t's 50 ms of running read {read})")
        assert 0 <= took <= WITHIN, f"{what}: returned after {took * 1000:.1f} ms, not within {WITHIN * 1000:.0f} ms"


# BS-22, BS-25, BS-27

@given("b receives on an endpoint a holds with the right call")
def step(context):
    ran(context)


@when("a makes 10,000 calls of seeded lengths from 0 to 4,096 bytes and seeded content")
def step(context):
    ran(context)


@then("every message b received equals the one a sent")
def step(context):
    held(context)


# BS-23

@given("a and c each call b's endpoint, a with the number 3 and c with the number 5")
def step(context):
    ran(context)


@when("b receives both and replies with each number doubled, to c first")
def step(context):
    ran(context)


@then("a does not run between its call and its reply")
def step(context):
    held(context)


@then("a receives 6")
def step(context):
    held(context)


@then("c receives 10")
def step(context):
    held(context)


# BS-24

@given("b received a call from a and replied to it")
def step(context):
    ran(context)


@when("b replies again on the same reply handle")
def step(context):
    ran(context)


@then("the second reply is refused no-capability")
def step(context):
    held(context)


@then("a's next call returns that call's reply alone")
def step(context):
    held(context)


# BS-25. The `Then` of its refused rows: see the head of this file.

@when("a calls with {bytes} bytes and {capabilities} capabilities")
def step(context, bytes, capabilities):
    ran(context)
    context.row = f"{bytes}, {capabilities}"


@then("the call is delivered whole")
def step(context):
    held(context)


# BS-26

@given("a waits in a call on b's endpoint, which b has not received")
def step(context):
    ran(context)


@when("t ends b, and c then calls the same endpoint")
def step(context):
    ran(context)


@then("a's call returns ended within 100 ms")
def step(context):
    held(context)
    within(context, WAITING[context.scenario_number, getattr(context, "row", None)])


@then("c's call is refused ended")
def step(context):
    held(context)
    # FS-27 asks 100 ms of the new call too.
    within(context, NEW[context.scenario_number])


# BS-70

@given("b received a call from a and has not replied")
def step(context):
    ran(context)


@when("t ends b")
def step(context):
    ran(context)
    context.row = "t ends b"


@when("b drops the reply handle")
def step(context):
    ran(context)
    context.row = "b drops the reply handle"


@when("b faults")
def step(context):
    ran(context)
    context.row = "b faults"


# BS-71. Its `Then`s are BS-26's.

@given("a waits in a call on an endpoint of t's, for which b holds the only capability with the right receive")
def step(context):
    ran(context)


@when("b drops that capability, and c then calls the same endpoint")
def step(context):
    ran(context)


# BS-72

@given("eight units called b's endpoint one after another, and b has received none")
def step(context):
    ran(context)


@when("b receives eight times")
def step(context):
    ran(context)


@then("b receives the calls in the order they were made")
def step(context):
    held(context)


# BS-73

@given("b received a call from a, who takes a reply of up to {takes} bytes")
def step(context, takes):
    ran(context)
    context.takes = takes


@when("b replies with {bytes} bytes, and then with {then} bytes on the same reply handle")
def step(context, bytes, then):
    ran(context)
    context.row = f"{context.takes}, {bytes}, {then}"


@then("the first reply is refused too-large and a still waits")
def step(context):
    held(context)


@then("a receives the second reply whole")
def step(context):
    held(context)


# BS-27

@when("a makes 1,000 calls numbered in order from one thread")
def step(context):
    ran(context)


@then("b receives them in that order")
def step(context):
    held(context)
