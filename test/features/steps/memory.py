"""The steps of area 1.3, "Memory": BS-15 to BS-21, and BS-69.

Done and observed inside the machine by the test unit `memory`
(code/test-units/src/bin/memory.rs); judged as judging.py says.
One wording per step, as the specs write them.

BS-16 is an outline whose rows each make 10,000 units: the unit writes a line for each row,
`BS-16 [<access>, <where>]: passed`, and a row is judged by its own. Its `Given` is judged
here on the host: the kernel wrote the addresses of its image and of its map of physical
memory at boot, they are what the unit was told, and the image's hold the segments of the
kernel's executable (environment.py). Its last step is judged on the host too: the line the
kernel writes of its image when the first unit ends.

BS-18's last step is judged on the host: the whole of the machine's memory, as it was when the
first unit had ended, is searched for the pattern (environment.py, `Run.search`).

BS-20's `Given`, "a holds a capability for a memory object with the rights read and map, and
b one with write as well", has no definition here: it is matched by "a holds {capability}" of
capabilities.py, which judges it as every `Given` is judged. A definition here would be a
second one for the same step.
"""

from behave import given, then, when

from judging import held, ran


# BS-15

@given("a maps one memory object of 16 pages")
def step(context):
    ran(context)


@when("a child of a, made for each, reads one of 10,000 seeded addresses of the lower half outside a's image and mapping")
def step(context):
    ran(context)


@then("every child faults")
def step(context):
    held(context)


@then("no read returns a value")
def step(context):
    held(context)


# BS-16

@given("the kernel reports the addresses of its image and of its map of physical memory at boot")
def step(context):
    ran(context)
    context.run.require_image_reported()


@when("a child of a, made for each, tries to {access} one of 10,000 seeded addresses in {where}")
def step(context, access, where):
    ran(context)
    context.row = f"{access}, {where}"


@then("the kernel reports its image unchanged when t has ended")
def step(context):
    held(context)
    context.run.require_image_unchanged()


# BS-69. Its `Given`, "a build with test seams", is in seams.py.

@when("a child of a, made for each, executes one of 1,000 seeded addresses in the kernel's image, the seam making a timer tick arrive before the fetch faults")
def step(context):
    ran(context)


@then("every child faults with the kind memory at the address it aimed at")
def step(context):
    held(context)


# BS-17

@given("a has a memory quota of 64 MiB")
def step(context):
    ran(context)


@when("a creates, reads in full and drops 1,000 memory objects of seeded sizes from 1 to 256 pages")
def step(context):
    ran(context)


@then("every byte read is zero")
def step(context):
    held(context)


# BS-18

@given("a filled its whole quota of 32 MiB with the pattern 0xD0D0CAFE and was ended")
def step(context):
    ran(context)


@when("b, created with a quota of 32 MiB, reads all of it")
def step(context):
    ran(context)


@then("the pattern is nowhere in what b read")
def step(context):
    held(context)


@then("the pattern is nowhere in the machine's memory once t has ended")
def step(context):
    held(context)
    context.run.require_pattern_nowhere()


# BS-19

@given("a and b each map the same memory object for reading and writing")
def step(context):
    ran(context)


@when("a writes 0x11 at offset 100 and b writes 0x22 at offset 200")
def step(context):
    ran(context)


@then("b reads 0x11 at offset 100")
def step(context):
    held(context)


@then("a reads 0x22 at offset 200")
def step(context):
    held(context)


# BS-20. Its `Given`: see the head of this file.

@when("a maps it for writing, then maps it for reading and writes to offset 0")
def step(context):
    ran(context)


@then("the first map is refused no-right")
def step(context):
    held(context)


@then("the write faults")
def step(context):
    held(context)


@then("b still reads offset 0 as it was")
def step(context):
    held(context)


# BS-21

@given("b mapped a memory object through a capability a derived for it")
def step(context):
    ran(context)


@when("a revokes that capability and b then reads the mapping")
def step(context):
    ran(context)


@then("b faults")
def step(context):
    held(context)
