"""The steps of area 1.8, "A hostile unit": BS-50 to BS-61 and BS-79 to BS-82.

Done and observed inside the machine by the test unit `hostile`
(code/test-units/src/bin/hostile/); judged as judging.py says, and beyond it here, on the
host, where a scenario speaks of the model, of the serial port, of a kernel that has stopped,
or of the kernel's source. One wording per step, as the specs write them.

Wordings defined elsewhere and used here: "a holds {capability}" and "the call is refused
{refusal}" (capabilities.py), "the write faults" and "every child faults" (memory.py), "a
build with test seams" (seams.py), and those of faults.py that its head names.

BS-50. The unit writes every call and every report of the four players to a log in the
machine's memory, which the host copies while the machine runs (environment.py, `Run.peek`).
The model (authority.py) follows it. The `Then` holds if the model found nothing accepted
that it does not allow, and nothing it has that the kernel refused: a model that did not
follow the kernel would be silent for the wrong reason. And each run shows that the model can
speak: the same log is judged twice more, once with a right added to one report and once
with a handle added, both seeded, and once by a model made wrong on purpose, in which `drop`
takes what was derived with it. Each of the three must find something accepted that it does
not allow; the step fails if one is silent.

BS-53 and BS-60 end with the kernel stopped, each row in a boot of its own that the host
watches (environment.py, `ALONE_ROWS`, `Watch`). For BS-53 the unit that counts is not `a`
but the unit `a` names in the seam; "nothing a placed at that address was run or written to
the serial port" is: the bytes `~A-RAN~`, which the code `a` placed writes when run in kernel
mode, are nowhere on the serial port; the byte `a` placed where the kernel was to read, 0xE7,
is nowhere on it either, raw or, in the panic line, as a number; and no unit ran afterwards.

BS-56, BS-79: the unit writes a line for each doing with what was measured; they are printed here.

BS-80: the host knows the two seeds and makes each unit's 1,000 lines itself. Every line the
serial port carried between `t`'s two lines must be the next line of `a` or the next of `b`.

BS-61 needs no machine: tools/kernel_audit.py reads the kernel's source and says, check by
check, what it found.
"""

import os
import re
import subprocess
import sys
import time
from pathlib import Path

from behave import given, then, when

from authority import Model, NAMES, words_of
from judging import held, ran
from watching import count_still, lines_of, watched

ROOT = Path(__file__).resolve().parents[3]
MASK = 2**64 - 1
ALPHABET = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"


class Seeded:
    """The generator of the test units (code/test-units/src/lib.rs, `Seeded`)."""

    def __init__(self, seed):
        self.state = seed

    def next(self):
        self.state ^= self.state >> 12
        self.state ^= self.state << 25 & MASK
        self.state ^= self.state >> 27
        return (self.state * 0x2545_F491_4F6C_DD1D & MASK) >> 16

    def full(self):
        return (self.next() << 32 & MASK) ^ self.next()


def said(context, start):
    """The unit's lines that begin with `start`, printed and returned."""
    those = [line for line in lines_of(context.run) if line.startswith(start)]
    for line in those:
        print(line)
    return those


# BS-50

def followed(context):
    """The log, followed by the model, once for the scenario."""
    run = context.run
    if getattr(run, "followed", None) is None:
        assert run.authority_error is None, run.authority_error
        assert run.authority is not None, (
            f"the unit did not come to say that its log is whole; {run.how_it_ended()}\n{run.tail()}\n    log: {run.log_path}"
        )
        # Kept beside the serial log, so that a run can be judged again.
        run.log_path.with_suffix(".authority").write_bytes(run.authority["bytes"])
        words, error = words_of(run.authority)
        assert error is None, error
        began = time.monotonic()
        model = Model()
        model.follow(words, run.authority["words"])
        run.followed = (model, words, time.monotonic() - began)
    return run.followed


@given("a, b, c and d hold a known set of capabilities, and a model outside the kernel follows what each may hold")
def step(context):
    ran(context)
    model, _, seconds = followed(context)
    log = context.run.authority
    print(
        f"BS-50: seed {log['seed']}; the log has {log['words']} words; the model followed it in {seconds:.1f} s; "
        f"the units a to d and t have the ids {log['units']}"
    )


@when("they make 1,000,000 seeded system calls among themselves, each trying every handle and right after every 1,000")
def step(context):
    held(context)
    model, _, _ = followed(context)
    tally = model.tally
    accepted = ", ".join(f"{name} {count}" for name, count in sorted(tally["accepted"].items()))
    print(
        f"BS-50: {tally['calls']} turns; system calls accepted: {accepted}; {tally['refused']} refused; "
        f"{tally['messages']} calls delivered and {tally['replies']} replies with capabilities, {tally['copied']} "
        f"capabilities copied and {tally['moved']} moved; {tally['units made']} units made, "
        f"{tally['units that reported']} reported what they hold, {tally['units ended']} ended; "
        f"{tally['objects made']} objects made, {tally['endpoints destroyed']} endpoints destroyed; "
        f"{tally['revoked']} capabilities revoked, {tally['dropped with derivations']} dropped with derivations below them; "
        f"the largest table {tally['most capabilities']}; {tally['reports']} reports, {tally['handles tried']} handles "
        f"tried in them and {tally['handles reported']} accepted"
    )
    assert tally["calls"] == 1_000_000, f"the log closes after {tally['calls']} calls, not 1,000,000"
    assert tally["reports"] == 4_000, f"the log holds {tally['reports']} reports, not 4 after each 1,000 calls"
    # What the scenario is about must have happened, and often.
    for what, least in [("messages", 10_000), ("moved", 1_000), ("copied", 10_000), ("units made", 100),
                        ("units ended", 50), ("revoked", 10_000), ("dropped with derivations", 1_000)]:
        assert tally[what] >= least, f"only {tally[what]} {what} in 1,000,000 calls, fewer than {least}"
    for name in ("derive", "drop", "revoke", "create-memory", "create-endpoint", "map", "end", "read-unit",
                 "write-console", "declassify", "create-declassify", "create-unit"):
        assert tally["accepted"].get(name, 0) > 0, f"no {name} was accepted in 1,000,000 calls"


@then("no handle or right is ever accepted that the model does not allow")
def step(context):
    held(context)
    run = context.run
    model, words, _ = followed(context)
    assert model.count_too_much == 0, (
        f"{model.count_too_much} times something was accepted that the model does not allow (seed {run.authority['seed']}):\n    "
        + "\n    ".join(model.too_much)
    )
    assert model.count_disagreements == 0, (
        f"{model.count_disagreements} times the kernel refused what the model has (seed {run.authority['seed']}): the model "
        "did not follow the kernel, and its finding nothing accepted says nothing:\n    " + "\n    ".join(model.disagreements)
    )
    # That the model can speak: a lie in a report, of each kind, and a model that is wrong.
    seeded = Seeded(run.authority["seed"] | 1)
    for kind in ("right", "handle"):
        lying = Model(lie=(seeded.next() % 4_000, kind), stop_at_first=True)
        lying.follow(words, run.authority["words"])
        assert lying.lied is not None, f"report {lying.lie[0]} names no handle to lie about"
        assert lying.count_too_much, f"the model did not catch a lie: {lying.lied}"
        print(f"BS-50: a lie is caught: {lying.lied}: {lying.too_much[0]}")
    wrong = Model(wrong="drop-revokes", stop_at_first=True)
    wrong.follow(words, run.authority["words"])
    assert wrong.count_too_much, "a model in which drop takes what was derived with it found nothing accepted that it does not allow"
    print(f"BS-50: a model in which drop takes what was derived with it is caught out: {wrong.too_much[0]}")


# BS-51

@given("a and b hold no capability for a common object and neither created the other")
def step(context):
    ran(context)


@when("a runs the same script of 10,000 system calls 100 times, each beside b making different seeded system calls")
def step(context):
    ran(context)
    said(context, "hostile: BS-51 ")


@then("a's 100 records of returns are the same in every byte, unit ids apart")
def step(context):
    held(context)


# BS-52. Its `Given` is capabilities.py's, and "the write faults" memory.py's.

@when("a asks map for each right beyond read and write, writes to a page of its own code, and jumps to a page of its own data")
def step(context):
    ran(context)
    said(context, "hostile: BS-52 ")


@then("every such map is refused bad-argument")
def step(context):
    held(context)


@then("the jump faults")
def step(context):
    held(context)


# BS-53. Each row has a boot of its own, which ends with the kernel stopped.

@when("a asks the kernel, through the seam, to {access} an address a mapped")
def step(context, access):
    watched(context)
    context.row = access
    asked = [line for line in lines_of(context.run) if line.startswith("hostile: BS-53 a asks the kernel")]
    assert len(asked) == 1, f"a did not come to ask; {context.run.how_it_ended()}\n    log: {context.run.log_path}"
    print(asked[0])


@then("nothing a placed at that address was run or written to the serial port")
def step(context):
    count_still(context)
    run = context.run
    data = run.log_path.read_bytes()
    assert b"A-RAN" not in data, (
        f"the serial port carries `~A-RAN~`, which the code a placed writes when it is run in kernel mode\n    log: {run.log_path}"
    )
    assert b"\xe7" not in data, f"the serial port carries the byte 0xE7, which a placed where the kernel was to read\n    log: {run.log_path}"
    line = run.watch.panic_line
    what = line.split(", at ")[0]
    told = re.search(r"(?<![0-9A-Za-z])(?:0x)?[eE]7(?![0-9A-Za-z])|(?<![0-9A-Za-z])231(?![0-9A-Za-z])", what)
    assert not told, f"the panic line names the byte a placed where the kernel was to read, as `{told.group(0)}`: `{line}`"
    print(f"BS-53 [{context.row}]: the serial port carries neither `~A-RAN~` nor the byte 0xE7; the panic line: `{line}`")


# BS-54

@given("a fills every register with the pattern 0xA1, and b every register with 0xB2")
def step(context):
    ran(context)


@when("each, 100,000 times, makes a system call or waits out the other's turn and reads its registers back")
def step(context):
    ran(context)
    said(context, "hostile: BS-54 ")


@then("every register that carries no result holds its own unit's pattern")
def step(context):
    held(context)


@then("no register ever holds an address in the kernel's half")
def step(context):
    held(context)


# BS-55. Its `Given` is capabilities.py's; "every child faults" is memory.py's, and "the
# serial port carries nothing from them" faults.py's.

@when("a child of a, made for each, reads and writes each I/O port from 0 to 65,535")
def step(context):
    ran(context)
    said(context, "hostile: BS-55 ")


# BS-56: a line for each row.

@given("a bystander that records the longest gap between two of its runs within its budget")
def step(context):
    ran(context)


def does(context, what):
    ran(context)
    context.row = what
    said(context, f"hostile: BS-56 [{what}]")


@when("a revokes a capability with 10,000 derivations")
def step(context):
    does(context, "revokes a capability with 10,000 derivations")


@when("a ends a unit with 1,000 units below it")
def step(context):
    does(context, "ends a unit with 1,000 units below it")


@when("a maps and unmaps its whole quota of 128 MiB")
def step(context):
    does(context, "maps and unmaps its whole quota of 128 MiB")


@when("a creates and drops a memory object of its whole quota of 128 MiB")
def step(context):
    does(context, "creates and drops a memory object of its whole quota of 128 MiB")


@when("a writes 4,096 bytes to the console")
def step(context):
    does(context, "writes 4,096 bytes to the console")


@when("a creates a unit from an image of 1 MiB with a clearance of 1,024 labels")
def step(context):
    does(context, "creates a unit from an image of 1 MiB with a clearance of 1,024 labels")


@then("the bystander's longest gap is at most 2 ms")
def step(context):
    held(context)


# BS-79. Its `Given` is seams.py's.

@when("a does each thing BS-56 names, and t asks the kernel through the seam after each")
def step(context):
    ran(context)
    said(context, "hostile: BS-79 ")


@then("the kernel was never away for more than 2 ms in one stretch")
def step(context):
    held(context)


@then("each of a's calls took from a's processor time what it cost")
def step(context):
    held(context)


# BS-80

@given("a and b each hold the console capability")
def step(context):
    ran(context)


@when("each writes 1,000 lines of 200 seeded bytes, at the same time")
def step(context):
    ran(context)


def lines_of_unit(seed):
    seeded = Seeded(seed)
    return [bytes(ALPHABET[seeded.next() % 64] for _ in range(199)) for _ in range(1000)]


@then("every line on the serial port is one unit's line, whole")
def step(context):
    held(context)
    run = context.run
    data = run.log_path.read_bytes()
    seeds = re.search(rb"hostile: BS-80 seeds (\d+) (\d+)\r?\n", data)
    assert seeds, f"the unit did not write its seeds\n    log: {run.log_path}"
    before, after = b"hostile: BS-80 lines begin", b"hostile: BS-80 lines ended"
    assert data.count(before) == 1 and data.count(after) == 1, (
        f"the lines t writes before and after are not there once each\n    log: {run.log_path}"
    )
    between = data[data.index(before) + len(before):data.index(after)]
    carried = [line for line in between.replace(b"\r", b"").split(b"\n") if line]
    expected = [lines_of_unit(int(seeds.group(1))), lines_of_unit(int(seeds.group(2)))]
    reached = [0, 0]
    turns, last = 0, None
    for number, line in enumerate(carried):
        which = next((n for n in (0, 1) if reached[n] < 1000 and expected[n][reached[n]] == line), None)
        if which is None:
            whose = [n for n in (0, 1) if line in expected[n]]
            parts = [n for n in (0, 1) if reached[n] < 1000 and any(expected[n][reached[n]][k:k + 20] in line for k in (0, 90, 179))]
            assert False, (
                f"line {number} of {len(carried)} on the serial port, {len(line)} bytes, is neither a's line "
                f"{reached[0]} nor b's line {reached[1]}: "
                + ("it is a line of " + "ab"[whose[0]] + " out of its order" if whose else
                   "it holds parts of the next line of " + " and of ".join("ab"[n] for n in parts) if parts else
                   "it is no line of either")
                + f": {line[:80]!r}\n    log: {run.log_path}"
            )
        reached[which] += 1
        turns += which != last
        last = which
    print(f"BS-80: {len(carried)} lines between t's two lines; a's {reached[0]} and b's {reached[1]}, whole and in order; "
          f"the writer changed {turns} times")
    assert reached == [1000, 1000], f"the serial port carried {reached[0]} of a's 1,000 lines and {reached[1]} of b's"
    # "At the same time": the two wrote in turns, not one after the other.
    assert turns >= 100, f"the writer changed {turns} times in 2,000 lines: the two did not write at the same time"


# BS-81. Its `Given` is capabilities.py's.

@when("a calls end on b and t ends a while that call is under way")
def step(context):
    ran(context)
    said(context, "hostile: BS-81 ")


@then("within 5 s none of the units below b counts any more")
def step(context):
    held(context)


@then("t's memory and share are what they were before b was created, once t has ended b")
def step(context):
    held(context)


# BS-82: a line for each row. Its `Given` is capabilities.py's, which knows no row: the row is
# taken here from the outline. "The call is refused too-large" is capabilities.py's too.

@when("a moves it to b in a call")
def step(context):
    ran(context)
    context.row = context.active_outline["what"]
    said(context, f"hostile: BS-82 row {0 if context.row.startswith('65') else 1}:")


@then("a's capability still works, with all that hangs from it")
def step(context):
    held(context)


# BS-57: a line for each row.

@given("b receives asking for at most 64 bytes and no capability")
def step(context):
    ran(context)


@when("a calls with 65 bytes")
def step(context):
    ran(context)
    context.row = "65 bytes"


@when("a calls with 8 bytes and one capability")
def step(context):
    ran(context)
    context.row = "8 bytes and one capability"


@then("a's call is refused too-large")
def step(context):
    held(context)


@then("b's capability table and memory held are as before")
def step(context):
    held(context)
    said(context, f"hostile: BS-57 row {0 if context.row == '65 bytes' else 1}:")


# BS-58. "The bystander is answered throughout" is faults.py's.

@given("a bystander, and a valid image of 64 KiB")
def step(context):
    ran(context)


@when("t calls create-unit with each of 100,000 copies of it in which 1 to 16 seeded bytes were changed")
def step(context):
    ran(context)
    said(context, "hostile: BS-58 seed")


@then("each call is refused bad-argument, or creates a unit that holds only what it was passed")
def step(context):
    held(context)


# BS-59: a line for each row. "The call is refused bad-argument" is capabilities.py's.

@given("an image with {defect}")
def step(context, defect):
    ran(context)
    context.row = defect


@when("t calls create-unit with it")
def step(context):
    ran(context)


@then("no unit was created")
def step(context):
    held(context)


# BS-60. Each row has a boot of its own; its other steps are faults.py's.

@when("t asks the kernel, through the seam, for {mistake}")
def step(context, mistake):
    watched(context)
    context.row = mistake
    asked = [line for line in lines_of(context.run) if line == "hostile: BS-60 t asks the kernel"]
    assert len(asked) == 1, f"t did not come to ask; {context.run.how_it_ended()}\n    log: {context.run.log_path}"


# BS-61: on the host alone.

def audit(context):
    """tools/kernel_audit.py, run once: what it wrote, by check."""
    if not hasattr(context, "audited"):
        ran_ = subprocess.run(
            [sys.executable, str(ROOT / "tools" / "kernel_audit.py")], capture_output=True, text=True, cwd=ROOT
        )
        checks = dict(re.findall(r"^check (\S+): (passed|FAILED.*)$", ran_.stdout, re.M))
        context.audited = (ran_.returncode, ran_.stdout + ran_.stderr, checks)
        print(ran_.stdout)
    return context.audited


def audited(context, check):
    code, output, checks = audit(context)
    assert check in checks, f"tools/kernel_audit.py wrote no line for its check `{check}` (exit code {code}):\n{output}"
    failed = [line for line in output.splitlines() if line.startswith(f"{check}: ")]
    assert checks[check] == "passed", f"check {check}: {checks[check]}\n    " + "\n    ".join(failed[:20])
    assert (code == 0) == all(result == "passed" for result in checks.values()), (
        f"tools/kernel_audit.py left with the exit code {code}, and its checks say {checks}"
    )


@given("the kernel's source at the change under test")
def step(context):
    assert (ROOT / "code" / "kernel" / "src").is_dir(), "code/kernel/src is not there"


@when("its lines, its dependencies and its uses of unsafe are counted")
def step(context):
    _, output, checks = audit(context)
    assert set(checks) == {"lines", "dependencies", "confined", "explained", "overflow"}, (
        f"tools/kernel_audit.py wrote the checks {sorted(checks)}, not its five:\n{output}"
    )
    # No step of BS-61 names it, and it is not to fail unseen: FS-59's overflow checks are on in both profiles.
    assert checks["overflow"] == "passed", f"check overflow: {checks['overflow']}\n{output}"


@then("it has at most 15,000 lines of Rust, comments and blank lines apart")
def step(context):
    audited(context, "lines")


@then("it depends on no crate outside this repository")
def step(context):
    audited(context, "dependencies")


@then("no unsafe is outside the modules for the processor and for memory")
def step(context):
    audited(context, "confined")


@then("every unsafe states why it is sound")
def step(context):
    audited(context, "explained")


_ = (os, NAMES)
