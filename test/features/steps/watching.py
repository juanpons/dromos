"""What the steps of areas 1.7 and 1.8 share for a machine that ends with the kernel stopped,
and for reading a run's lines. No step is defined here.

Such a machine is watched from outside (environment.py, `Watch`): the host finds the page a
unit counts in, by the mark the test unit wrote to the console, and reads the count in the
machine's memory before the panic line and for 1.5 s after it.
"""

PANIC = "dromos: panic"
# What a line of a test unit starts with.
OF_A_UNIT = ("faults:", "hostile:", "BS-", "~", "unit:")
# The least seconds the count is seen unchanged from the panic line on.
UNCHANGED_FOR = 1.0


def lines_of(run):
    return [line.strip() for line in run.log.splitlines()]


def arrival(run, wording):
    """When the one line with this wording arrived."""
    at = [when_ for when_, line in run.times if line.strip() == wording]
    assert len(at) == 1, f"the line `{wording}` is there {len(at)} times, not once\n    log: {run.log_path}"
    return at[0]


def watched(context):
    """The watch of a machine that was to end with the kernel stopped, and that the unit came
    as far as marking the page `a` counts in; a line the unit wrote for the scenario is a failure."""
    run = context.run
    assert not run.error, run.error
    watch = run.watch
    assert watch is not None, f"the boot {run.name} is not one the host watches"
    said = [line for (number, _), lines in run.lines.items() if number == context.scenario_number for line in lines]
    assert not said, f"BS-{context.scenario_number}: {said[0]}\n    log: {run.log_path}"
    assert watch.marked == context.scenario_number, (
        f"the test unit did not come to say which page a counts in; {run.how_it_ended()}\n{run.tail()}\n"
        f"    log: {run.log_path}"
    )
    assert watch.found == 1, (
        f"the mark of the page a counts in is {watch.found} times in the machine's memory, not once"
    )
    return watch


def asked_line(context):
    """The line a unit wrote just before the kernel was asked to stop, or before the host was
    to raise the interrupt."""
    run = context.run
    if context.scenario_number == 64:
        return "faults: BS-64 t asks the kernel to panic"
    if run.watch.nmi_after is not None:
        return run.watch.nmi_after
    start = f"hostile: BS-{context.scenario_number} "
    those = [line for line in lines_of(run) if line.startswith(start) and "asks the kernel" in line]
    assert len(those) == 1, (
        f"{len(those)} lines say that the kernel is asked, not one; {run.how_it_ended()}\n{run.tail()}\n    log: {run.log_path}"
    )
    return those[0]


def count_still(context):
    """BS-64, BS-77, and BS-53 and BS-60 of area 1.8: the count the host read in the machine's
    memory moved before the panic line and stood still for more than a second from it on, and
    no unit wrote a line after it."""
    watch = watched(context)
    run = context.run
    assert watch.panic_at is not None, f"no panic line came; {run.how_it_ended()}\n{run.tail()}\n    log: {run.log_path}"
    before, after = watch.before(), watch.afterwards()
    assert len(set(before)) >= 2, (
        f"the host did not see the count move before the panic line: it read {sorted(set(before))} in "
        f"{len(before)} readings"
    )
    assert after, "the host read the count at no time after the panic line"
    lasted = after[-1][0] - watch.panic_at
    counts = sorted({count for _, count in after})
    print(
        f"BS-{context.scenario_number}: the page found in {watch.find_seconds * 1000:.0f} ms; "
        f"the count read {len(before)} times before the panic line, from {min(before)} "
        f"to {max(before)}; {len(after)} times in the {lasted:.2f} s from the line on: {counts}"
    )
    assert len(counts) == 1, (
        f"the count changed after the panic line: read as {counts[0]} when the line arrived and as {counts[-1]} "
        f"within {lasted:.2f} s\n    log: {run.log_path}"
    )
    assert lasted >= UNCHANGED_FOR, f"the count was read for {lasted:.2f} s after the panic line, not {UNCHANGED_FOR:g} s"
    later = [line for _, line in watch.after if line.startswith(OF_A_UNIT)]
    assert not later, f"a unit wrote after the panic line: `{later[0]}`\n    log: {run.log_path}"
