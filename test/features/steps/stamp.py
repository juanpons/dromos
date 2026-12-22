"""The steps of area 1.6, "The stamp: lineage and labels": BS-37 to BS-45, BS-49, BS-75 and BS-76.

Done and observed inside the machine by the test unit `stamp`
(code/test-units/src/bin/stamp.rs); judged as judging.py says.
One wording per step, as the specs write them.

BS-40, BS-44 and BS-45 are outlines: the unit writes a line for each row, `BS-40 [<holds>]: …`,
`BS-44 [<labels>, <clearance>]: …` with the clearance as the numbers alone, and
`BS-45 [<holds>]: …`, and a row is judged by its own.

The rows of BS-44 that are refused have no `Then` here: "the call is refused not-cleared" is
matched by "the call is refused {refusal}" of capabilities.py, which judges it by the row's
line as every `Then` is judged. A definition here would be a second one for the step.
BS-39's `Given` is BS-1's, in units.py.
"""

from behave import given, then, when

from judging import held, ran


# BS-37

@given('a, with the lineage identity "job-1/n1/1" and the label 7, and b, with "job-2/n4/2" and the label 9, both cleared for 7 and 9')
def step(context):
    ran(context)


@when("a and b make 10,000 calls to each other in seeded order")
def step(context):
    ran(context)


@then("every stamp on a call names the caller's unit id, lineage identity and labels")
def step(context):
    held(context)


@then("every stamp on a reply names the replier's")
def step(context):
    held(context)


# BS-38

@given("a knows b's unit id and lineage identity")
def step(context):
    ran(context)


@when("a sends 1,000 messages whose bytes are b's stamp, and calls every system call with b's id as each argument")
def step(context):
    ran(context)


@then("every stamp received from a carries a's unit id and a's lineage identity")
def step(context):
    held(context)


# BS-39

@when("t creates and ends 100,000 units")
def step(context):
    ran(context)


@then("no unit id was returned twice")
def step(context):
    held(context)


# BS-40

@given('a has the lineage identity "job-1/n1/1" and {holds} the capability name-lineage')
def step(context, holds):
    ran(context)
    context.row = holds


@when('a creates b, naming the lineage identity "job-9/n9/9"')
def step(context):
    ran(context)


# BS-40, BS-43, BS-49: what b's stamp carries is in the line of the scenario, or of its row.

@then("b's stamp carries {what}")
def step(context, what):
    held(context)


# BS-41

@given("a has the label 7, b is cleared for 7, and c is cleared for nothing")
def step(context):
    ran(context)


@when("a calls b, and a calls c")
def step(context):
    ran(context)


@then("b receives the call")
def step(context):
    held(context)


# BS-41, BS-45

@then("the call to c is {outcome}")
def step(context, outcome):
    held(context)


# BS-41, BS-75

@then("c receives nothing")
def step(context):
    held(context)


# BS-42

@given("b has the label 9 and a is cleared for nothing")
def step(context):
    ran(context)


@when("a calls b and b replies with 16 bytes")
def step(context):
    ran(context)


@then("a's call returns not-cleared")
def step(context):
    held(context)


@then("no byte of the reply is in a's reply buffer")
def step(context):
    held(context)


@then("b's reply is refused not-cleared, and its reply handle is spent")
def step(context):
    held(context)


# BS-75

@given("a has the label 7 and its faults go to an endpoint that c, cleared for nothing, receives on")
def step(context):
    ran(context)


@when("a faults")
def step(context):
    ran(context)


@then("a has ended")
def step(context):
    held(context)


# BS-43

@given("a has the label 7, b has none and is cleared for 7, and c is cleared for nothing")
def step(context):
    ran(context)


@when("b receives a call from a and then calls c")
def step(context):
    ran(context)


@then("b's call to c is refused not-cleared")
def step(context):
    held(context)


# BS-44. The `Then` of its refused rows: see the head of this file.

@given("a has the label 7 and is cleared for 7 and 8")
def step(context):
    ran(context)


@when("a creates b with {labels} and a clearance of {clearance}")
def step(context, labels, clearance):
    ran(context)
    context.row = f"{labels}, {clearance}"


@then("the call is accepted, and b is cleared for 7 alone")
def step(context):
    held(context)


# BS-45

@given("a has the label 7 and {holds} a declassify capability for 7, and c is cleared for nothing")
def step(context, holds):
    ran(context)
    context.row = holds


@when("a drops the label 7 and then calls c")
def step(context):
    ran(context)


@then("the drop is {drop}")
def step(context, drop):
    held(context)


# BS-49

@given("b has the labels 1 to 256 and is cleared for 1 to 300")
def step(context):
    ran(context)


@when("a unit with the label 5 calls b, and a unit with the label 257 calls b")
def step(context):
    ran(context)


@then("b receives the first call")
def step(context):
    held(context)


@then("the second is refused over-quota")
def step(context):
    held(context)


# BS-76

@given("a has the labels 1 to 200 and called c, which has the labels 1 to 256")
def step(context):
    ran(context)


@when("a second thread of a receives a call that gives a the labels 301 to 356, and c then replies")
def step(context):
    ran(context)


@then("c's reply is refused over-quota")
def step(context):
    held(context)


@then("a's call returns over-quota")
def step(context):
    held(context)


@then("a's stamp carries the labels 1 to 200 and 301 to 356 alone")
def step(context):
    held(context)
