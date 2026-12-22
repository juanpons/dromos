"""The steps of area 1.2, "Capabilities": BS-8 to BS-14 and BS-65 to BS-68.

Done and observed inside the machine by the test unit `capabilities`
(code/test-units/src/bin/capabilities.rs); judged as judging.py says.
One wording per step, as the specs write them. BS-10 and BS-68 are outlines: the unit runs
every row and writes one line for them all, which names the rows that were not as said.

BS-68's steps take any capability, call and refusal, so they are defined last: a step is
matched to the first wording defined that fits it, and the wordings of the other scenarios
that begin the same way must be found before these.
"""

from behave import given, then, when

from judging import held, ran


# BS-8, BS-9

@given("a was passed no capability")
def step(context):
    ran(context)


@when("a calls every system call that takes a handle, with handles 0 to 1023 and 1,000 seeded 64-bit values")
def step(context):
    ran(context)


@then("every call is refused no-capability")
def step(context):
    held(context)


@when("a calls every system call number from 0 to 255 with seeded arguments, exit last")
def step(context):
    ran(context)


@then("yield returns, stamp returns a's stamp, and exit ends a")
def step(context):
    held(context)


@then("every other call is refused")
def step(context):
    held(context)


# BS-10

@given("a holds a capability for a {kind} with every right but {right}")
def step(context, kind, right):
    ran(context)


@when("a makes the call {call} on it")
def step(context, call):
    ran(context)


@then("the call is refused no-right")
def step(context):
    held(context)


# BS-11

@given("a holds a memory capability with the rights read and map")
def step(context):
    ran(context)


@when("a derives one with read alone, and one with read and write")
def step(context):
    ran(context)


@then("the first is created and accepts read alone")
def step(context):
    held(context)


@then("the second is refused no-right")
def step(context):
    held(context)


# BS-12

@given("a holds a capability, with the rights read and map, for a memory object filled with the pattern 0xA5")
def step(context):
    ran(context)


@when("a passes it to b in a call")
def step(context):
    ran(context)


@then("b reads 0xA5 in every byte through the capability it received")
def step(context):
    held(context)


@then("b's capability refuses write")
def step(context):
    held(context)


@then("a's own capability still works")
def step(context):
    held(context)


# BS-13

@given("a derived a capability and passed it to b, and b derived one from that and passed it to c")
def step(context):
    ran(context)


@when("a revokes the capability it derived")
def step(context):
    ran(context)


@then("b's next call on its capability is refused no-capability")
def step(context):
    held(context)


@then("c's next call on its capability is refused no-capability")
def step(context):
    held(context)


# BS-14

@given("a derived two capabilities from one, passing the first to b and the second to d")
def step(context):
    ran(context)


@when("a revokes the first")
def step(context):
    ran(context)


@then("a's source capability still works")
def step(context):
    held(context)


@then("d's capability still works")
def step(context):
    held(context)


# BS-65

@given("a was passed itself with the right create, b was passed nothing, and c was passed a with the right create")
def step(context):
    ran(context)


@when("each creates a memory object, creates an endpoint and starts a thread, and a does so again after t revoked its capability for a")
def step(context):
    ran(context)


@then("a's three calls succeed and its thread runs")
def step(context):
    held(context)


@then("b's three calls are refused no-capability")
def step(context):
    held(context)


@then("c's three calls are refused bad-argument")
def step(context):
    held(context)


@then("a's three calls after the revoke are refused no-capability")
def step(context):
    held(context)


# BS-66

@given("a holds a capability, with the rights read and map, for a memory object filled with the pattern 0xA5, and has mapped it")
def step(context):
    ran(context)


@when("a moves it to b in a call carrying more bytes than b takes, and then in a call b takes")
def step(context):
    ran(context)


@then("after the refused call a's capability still works")
def step(context):
    held(context)


@then("after the delivered call b reads 0xA5 in every byte through the capability it received")
def step(context):
    held(context)


@then("a's handle is refused no-capability")
def step(context):
    held(context)


@then("a's read of where it had mapped the object faults")
def step(context):
    held(context)


# BS-67

@given("a derived an endpoint capability and passed it to b, and b waits in receive through it")
def step(context):
    ran(context)


@when("a revokes the capability it derived, and t then calls the endpoint with a waiting in receive too")
def step(context):
    ran(context)


@then("b's receive is refused no-capability and b received no message")
def step(context):
    held(context)


@then("a receives t's call")
def step(context):
    held(context)


# BS-68, last: see the head of this file.

@given("a holds {capability}")
def step(context, capability):
    ran(context)


@when("a makes the call {call} on it with {other}")
def step(context, call, other):
    ran(context)


@then("the call is refused {refusal}")
def step(context, refusal):
    held(context)
