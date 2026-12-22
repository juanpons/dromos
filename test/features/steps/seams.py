"""The step every scenario that needs a test seam starts with, in whatever area.

A test seam is the system call `test-seam` (code/abi/src/lib.rs), which only a kernel built
with the feature `test-seams` has. A scenario with this `Given` is judged by a boot of its
area's test unit on that kernel (environment.py, `before_scenario`); the unit finds the seams
there, and says in the scenario's line if the kernel refused one.
"""

from behave import given

from judging import ran


@given("a build with test seams")
def step(context):
    ran(context)
    context.run.require_seams()
