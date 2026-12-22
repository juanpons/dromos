"""How a step is judged, for the steps of every area. No step is defined here.

What a step says is done and observed inside the machine by the area's test unit
(code/test-units/src/bin/), which writes one line for each scenario. So the steps are thin:
a `Given` or `When` holds if the test unit ran, a `Then` if the scenario's line says
`passed`; otherwise the step fails with what the unit observed.

An outline whose rows have a line each names its row in a step, as `context.row`; the `Then`
is then judged by that row's line.
"""


def ran(context):
    assert context.run is not None, "no test unit is named for this feature's area"
    assert context.scenario_number is not None, "the scenario has not exactly one tag @BS-n"
    context.run.require_booted()


def held(context):
    ran(context)
    context.run.require_passed(context.scenario_number, getattr(context, "row", None))
