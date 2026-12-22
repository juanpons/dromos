"""The steps of area 1.1, "Units": BS-1 to BS-7.

Done and observed inside the machine by the test unit `units`
(code/test-units/src/bin/units.rs); judged as judging.py says.
One wording per step, as the specs write them.
"""

from behave import given, then, when

from judging import held, ran


# BS-1

@given("the kernel has booted with test unit t")
def step(context):
    ran(context)


@when("t reads the units it can read")
def step(context):
    ran(context)


@then("the list holds t alone")
def step(context):
    held(context)


# BS-2

@given("t has created units a and b, and a has created c")
def step(context):
    ran(context)


@when("t collects every unit id in the stamps and lists of 1,000 seeded calls among them")
def step(context):
    ran(context)


@then("every id is that of t, a, b or c")
def step(context):
    held(context)


# BS-3

@given("t creates a, passing a memory capability with the right read and an endpoint capability with the right call")
def step(context):
    ran(context)


@when("a tries every handle from 0 to 1023 with every right")
def step(context):
    ran(context)


@then("exactly two handles are accepted")
def step(context):
    held(context)


@then("the memory capability accepts read and refuses write and map")
def step(context):
    held(context)


@then("the endpoint capability accepts call and refuses receive")
def step(context):
    held(context)


# BS-4

@given("a counts")
def step(context):
    ran(context)


@when("t ends a")
def step(context):
    ran(context)


@then("a's count does not change in the 1 s after the call returned")
def step(context):
    held(context)


# BS-5

@given("a created b and b created c, and a, b and c count")
def step(context):
    ran(context)


@then("none of the three counts changes in the 1 s after the call returned")
def step(context):
    held(context)


# BS-6

@given("a created an endpoint and a memory object and passed a capability for each to b")
def step(context):
    ran(context)


@then("b's call on the endpoint is refused ended")
def step(context):
    held(context)


@then("b's map of the memory object is refused ended")
def step(context):
    held(context)


@then("b's drop of each of the two capabilities succeeds")
def step(context):
    held(context)


# BS-7

@given("a has a processor share of 20 and started a second thread")
def step(context):
    ran(context)


@when("both threads spin for 5 s and the second calls an endpoint of t once")
def step(context):
    ran(context)


@then("the stamp t receives carries a's unit id")
def step(context):
    held(context)


@then("a's use, read each second, is never above 22 percent")
def step(context):
    held(context)
