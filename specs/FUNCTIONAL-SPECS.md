# dromos — functional specs

**Status: sections 1 and 2 reviewed by the owner.**
Section 1, the kernel's objects, was created by claude-fable-5-2 at the owner's direction,
2026-11-28, and is stage 1 of
[INTENT.md](/intent/INTENT.md). Area 1.8, security, was added the same day at the owner's direction, and the scenarios of
[BEHAVIOUR-SPECS.md](BEHAVIOUR-SPECS.md) with it. No code is written for an area before the
owner has reviewed both.
Rests on [INTENT.md](/intent/INTENT.md).

What dromos does, as numbered requirements. How they are met is in
[ARCHITECTURE.md](ARCHITECTURE.md); the scenarios that exercise them are in
[BEHAVIOUR-SPECS.md](BEHAVIOUR-SPECS.md). What is open is recorded as an issue in Gitea,
not in a file, and cited by its number (`#n`).

## How a requirement is written

As in drome's functional specs, whose rules these are:

- **One ID, one claim.** `FS-n`, never renumbered or reused; a withdrawn requirement keeps its
  ID and is marked withdrawn. The IDs are dromos' own: a requirement of drome is cited as
  "drome FS-n".
- **Observable outcome.** It names something a test can observe from outside the kernel — what
  a system call returns, what a unit receives, what a unit reads from memory, what the serial
  port carries — not an internal quality. Quantities are given with units and limits.
- **Stated conditions.** Any precondition the outcome depends on is written into the
  requirement.
- **Traced.** Each area names the part of INTENT.md its requirements serve.
- **Verification line.** Each requirement ends with one line saying what observation passes it
  and what observation fails it.
- **Scenarios.** Each requirement lists the behaviour scenarios (`BS-n`) that exercise it.

## Areas

In the order INTENT.md sets under "Stages": each is testable before the next exists.

| # | Area | Rests on | State |
|---|---|---|---|
| 1 | **The kernel's objects** | INTENT, stage 1 | |
| 1.1 | Units | INTENT, "What dromos is", the unit | Reviewed |
| 1.2 | Capabilities | INTENT, "What dromos is", capabilities | Reviewed |
| 1.3 | Memory | INTENT, the unit; "The bet" | Reviewed |
| 1.4 | Calls | INTENT, the protocol | Reviewed |
| 1.5 | Quotas | INTENT, the unit | Reviewed |
| 1.6 | The stamp: lineage and labels | INTENT, lineage | Reviewed |
| 1.7 | Faults, and what a unit cannot do to the kernel | INTENT, "The bet" | Reviewed |
| 1.8 | Security: a hostile unit | INTENT, "The bet"; the owner, 2026-11-28 | Reviewed |
| 2 | **The protocol** | INTENT, stage 2 | |
| 2.1 | Interfaces | INTENT, the protocol | Reviewed |
| 2.2 | Typed messages | INTENT, the protocol | Reviewed |
| 2.3 | Time | What 2.6 needs | Reviewed |
| 2.4 | Devices | INTENT, stage 2; "The bet" | Reviewed |
| 2.5 | Drivers outside the kernel | INTENT, stage 2 | Reviewed |
| 2.6 | Two dromos connected | INTENT, the protocol, "Local and remote are the same call" | Reviewed |
| 3 | **The microVM unit** | INTENT, stage 3 | Not drafted |
| 4 | **drome's services** | INTENT, stage 4 | Not drafted |

## Terms

The requirements below use these terms. Here they are only what a test can observe.

- **Unit** — what the kernel runs: one address space, its threads, its capability table, its
  quota and its stamp. A native process is a unit; in stage 3 a microVM is one too.
- **First unit** — the one unit the kernel starts itself, from an image the boot loader hands
  it. Every other unit is created by a unit.
- **Creator** — the unit that created a unit. The first unit has none.
- **Object** — a thing the kernel keeps and a capability names: a unit, a memory object, an
  endpoint, the console.
- **Capability** — a reference to one object with a set of **rights**, held in a unit's
  capability table. A unit names it by a **handle**, a number that means something in its own
  table alone.
- **Refusal** — a system call's return that says the call did nothing and why, by one name of
  a closed list: `no-capability`, `no-right`, `over-quota`, `too-large`, `ended`,
  `not-cleared`, `bad-argument`.
- **Memory object** — a number of 4 KiB pages a unit maps into its address space.
- **Endpoint** — the object a call is made on. One side holds the right `call`, the other
  `receive`.
- **Call** — a message sent on an endpoint, for which the caller waits, and its reply.
- **Message** — the bytes and the capabilities one call or one reply carries.
- **Quota** — the memory, in bytes, and the processor share, in percent of one processor, a
  unit may use.
- **Stamp** — what the kernel attaches to a message on delivery: the sender's unit id, its
  lineage identity and its labels.
- **Lineage identity** — up to 64 bytes fixed when a unit is created, saying on whose behalf
  it runs. To the kernel it has no meaning; in stage 4 it names an attempt of a job.
- **Label** — a 64-bit number marking what a unit may have seen. A unit has **labels**, which
  only grow, and a **clearance**, the labels it may come to hold.
- **Test unit** — a first unit built for a test. It reports each observation as a line on the
  console, which the test reads from the serial port.

## Requirements

## Section 1 — The kernel's objects

One processor is assumed throughout this section; more than one is an open point (#4).

### 1.1 Units

INTENT makes the unit *the kernel's own bounded share of CPU and memory, with its capabilities
and its lineage identity*. These requirements say where a unit comes from and how it ends.

#### FS-1 — One first unit

After boot, the kernel has started exactly one unit, from the image the boot loader handed it.

- **Verify:** a test unit lists the units it can read (FS-33). Passes if, before it creates
  any, the list holds itself alone; fails otherwise.
- **Scenarios:** BS-1.

#### FS-2 — A unit is created by a unit

A unit other than the first exists only because a unit holding a capability for a memory
object with its image, and quota to give, called `create-unit`.

- **Verify:** passes if every unit id a test ever observes, in a stamp or a list, is the first
  unit's or one a `create-unit` call returned; fails on any other.
- **Scenarios:** BS-2.

#### FS-3 — A new unit holds what its creator passed, and nothing else

A new unit's capability table holds exactly the capabilities its creator named in
`create-unit`, each with the rights the creator named.

- **Verify:** a test creates a unit with two named capabilities, and that unit tries every
  handle from 0 to 1023. Passes if exactly two are accepted, with the rights given; fails on
  a third, or on a right not given.
- **Scenarios:** BS-3, BS-117.

#### FS-4 — Ending a unit

A unit holding a capability for a unit with the right `end` can end it. From the return of
that call, no thread of the ended unit runs.

- **Verify:** the unit to end writes an increasing counter to a shared memory object. Passes
  if the counter never changes after `end` returns; fails if it does.
- **Scenarios:** BS-4.

#### FS-5 — Ending a unit ends the units it created

When a unit ends, every unit it created ends with it, and theirs.

- **Verify:** a unit A creates B, which creates C; each runs a counter as in FS-4. Passes if
  all three counters stop when A is ended; fails if any goes on.
- **Scenarios:** BS-5, BS-81.

#### FS-6 — What an ended unit made is gone

When a unit ends, every memory object and endpoint it created is destroyed: a system call
that names one, from any unit, is refused `ended`. `drop` alone still works on a capability
for one, so that a unit can empty the slot.

- **Verify:** a unit passes a capability for an endpoint it created to another, and is ended.
  Passes if the other's next call on it is refused `ended` and its `drop` of it then succeeds;
  fails on any other outcome.
- **Scenarios:** BS-6.

#### FS-7 — A unit's threads

A unit can start further threads in its own address space. They are the unit's: they share
its capability table, its quota and its stamp.

- **Verify:** a second thread makes a call. Passes if the receiver's stamp is the unit's, and
  FS-34 holds for the unit with both threads spinning; fails otherwise.
- **Scenarios:** BS-7.

### Decided in 1.1

None at present. Proposed here, and reviewed: that ending a unit ends its whole tree (FS-5) —
the other choice is to hand the children to the creator's creator, which keeps work alive but
leaves units running whose quota came from one that is gone.

### 1.2 Capabilities

INTENT: *every reference to anything is an unforgeable handle the kernel checks*, and an agent
has no ambient authority *because the kernel has none to give*.

#### FS-8 — A handle names what the table holds, or nothing

A system call that names a handle not in the caller's capability table is refused
`no-capability`, and changes nothing.

- **Verify:** a unit with an empty table calls every system call that takes a handle, with
  handles 0 to 1023 and 1,000 random 64-bit values. Passes if every call is refused
  `no-capability`; fails on any other return.
- **Scenarios:** BS-8.

#### FS-9 — No system call without a capability, but three

A unit can, without naming a capability, do three things only: end itself, give up the
processor, and read its own stamp. Every other system call takes a handle.

- **Verify:** a unit with an empty table calls every system call number from 0 to 255 with
  random arguments. Passes if every return is one of those three or a refusal; fails otherwise.
- **Scenarios:** BS-9.

#### FS-10 — A right is needed

A system call on a capability that lacks the right the call needs is refused `no-right`, and
changes nothing.

- **Verify:** for each right of each kind of object, a test holds a capability with every
  right but that one and makes the call that needs it. Passes if each is refused `no-right`.
- **Scenarios:** BS-10.

#### FS-11 — A derived capability holds no more than its source

A unit can derive a capability from one it holds, naming a subset of its rights. Naming a
right the source lacks is refused `no-right`.

- **Verify:** passes if a derivation with fewer rights works and carries exactly those, and
  one with a right the source lacks is refused; fails otherwise.
- **Scenarios:** BS-11.

#### FS-12 — A capability passed in a message arrives with the same object and rights

A capability a message carries is, on delivery, in the receiver's table, for the same object
with the same rights. The sender keeps its own unless it asked to move it: a capability moved
is, from delivery, refused `no-capability` to the sender, and what the sender mapped through
it is unmapped. A message that is refused moves nothing. A move is done in one step, so a
capability with more than 64 capabilities derived directly from it, or with more than 256
pages mapped through it, is not moved: the message is refused `too-large`.

- **Verify:** a unit sends a capability for a memory object holding a known pattern. Passes
  if the receiver reads the pattern through what it received, with the sender's rights and no
  other; and if, sent again to be moved, the sender's handle is refused `no-capability` after
  delivery and still works after a refused call; fails otherwise.
- **Scenarios:** BS-12, BS-66, BS-82.

#### FS-13 — Revoking a capability revokes what was derived from it

From the return of `revoke` on a capability, every capability derived from it, and every copy
of those passed to any unit, is refused `no-capability`. A `call` or `receive` made through
one before the revoke, and still waiting for a receiver or a call, delivers nothing: it is
refused `no-capability` no later than when it would have been delivered. A call already
delivered is replied to as any other.

- **Verify:** A derives a capability and passes it to B, which derives another and passes it
  to C. A revokes. Passes if B's and C's next calls on theirs are refused `no-capability`, and
  if a `receive` B was waiting in when A revoked returns `no-capability` and no message.
- **Scenarios:** BS-13, BS-67, BS-132.

#### FS-14 — Revoking leaves the rest

`revoke` leaves the capability it was called on, and every capability not derived from it,
working.

- **Verify:** in FS-13's test, A also passes a second derivation to D, which it does not
  revoke. Passes if A's own and D's still work after the revoke; fails otherwise.
- **Scenarios:** BS-14.

#### FS-63 — Creating needs a capability for the unit itself

A unit creates a memory object, an endpoint or a further thread only by naming a capability
for itself with the right `create`. A new unit holds one only if its creator passed it, and
the creator's `revoke` takes it away. Naming a capability for another unit is refused
`bad-argument`.

- **Verify:** passes if a unit passed itself with `create` makes all three; if, passed itself
  with `read` alone, each is refused `no-right`; if, after its creator revoked, each is
  refused `no-capability`; and if a unit naming another unit is refused `bad-argument`.
  Fails otherwise.
- **Scenarios:** BS-65.

#### FS-64 — What is wrong with a handle is said first

A system call wrong in more than one way is refused for its handle before anything else:
`no-capability` if the caller's table does not hold it, else `ended` if its object is
destroyed, else `no-right` if it lacks the right the call needs. `over-quota`, `too-large`,
`not-cleared` and `bad-argument` are returned only for a call whose handles are all held, for
objects not destroyed, with the rights needed. So a call on a capability without its right
tells the caller nothing more about the object.

A call that names several handles is judged handle by handle, in the order it names them.
Two refusals come before the handles, because without them the kernel does not know which
handles are named: `bad-argument` for an argument the kernel cannot read from the caller's
memory, and `too-large` for more handles than the call allows.

- **Verify:** a test makes calls each wrong in two ways, one of them the handle. Passes if
  each returns the handle's refusal; fails on the other.
- **Scenarios:** BS-68.

### Decided in 1.2

- **A unit creates nothing without a capability for itself** (FS-63). Decided by the owner,
  2026-11-28: FS-9 leaves three things a unit can do without a capability, and creating is
  not one of them.

Proposed here, and reviewed: revocation by derivation (FS-13), which makes the kernel keep, for
every capability, where it came from.

### 1.3 Memory

INTENT's bet is that a guarantee is as strong as the layer enforcing it. That a unit reads
and writes its own memory alone is the guarantee every other one stands on.

#### FS-15 — A unit's memory is what it mapped

A unit's address space holds its image and the memory objects it mapped through a capability.
Reading or writing any other address is a fault (FS-45).

- **Verify:** a unit reads 10,000 random addresses outside what it mapped, each in a child
  unit made for the read. Passes if every one faults; fails if any returns a value.
- **Scenarios:** BS-15.

#### FS-16 — The kernel's memory is not a unit's

Reading, writing or executing an address the kernel occupies, from a unit, is a fault, and
changes nothing there: the kernel's code and constants are, when the first unit ends, what
they were at boot.

- **Verify:** as FS-15, over the kernel's image and its map of physical memory, as the kernel
  reports them at boot, and 10,000 addresses in the upper half of the address space. Passes
  if every one faults and the kernel, comparing a checksum of its code and constants with the
  one it took at boot, reports them unchanged; fails otherwise.
- **Scenarios:** BS-16, BS-69.

#### FS-17 — New memory reads as zeros

Every byte of a new memory object reads as zero.

- **Verify:** passes if a test finds only zeros in each of 1,000 new memory objects of 1 to
  256 pages; fails on one other byte.
- **Scenarios:** BS-17.

#### FS-18 — Memory given back holds nothing of its last holder

Memory a unit held, once that unit has ended, reads as zeros to the next unit that gets it,
and what it held is nowhere in the machine's memory.

- **Verify:** a unit fills its whole quota with a pattern and is ended; a second unit takes
  the same quota and searches all of it. Passes if the pattern is nowhere, there and in all
  of the machine's memory as the test reads it from outside once the first unit has ended;
  fails if found.
- **Scenarios:** BS-18, BS-112.

#### FS-19 — A memory object mapped by two units is shared

Two units that map the same memory object each read what the other wrote.

- **Verify:** passes if a byte written by one is read by the other at the same offset.
- **Scenarios:** BS-19.

#### FS-20 — Writing needs the right

Mapping a memory object for writing through a capability without the right `write` is
refused `no-right`; mapped for reading alone, a write to it is a fault.

- **Verify:** passes if the map is refused, and a write through a read mapping faults and
  leaves the byte unchanged as the other unit reads it; fails otherwise.
- **Scenarios:** BS-20.

#### FS-21 — A revoked memory capability takes the mapping with it

When a capability a unit mapped a memory object through is revoked, the mapping is gone:
the unit's next access to it is a fault.

- **Verify:** passes if the access after `revoke` returns faults; fails if it reads or writes.
- **Scenarios:** BS-21.

### Decided in 1.3

None at present. Shared memory and labels are not settled (#2): two units that map one memory object pass data that no stamp sees.

### 1.4 Calls

INTENT's protocol is *one typed call between any two parts*. This area is the call the kernel
carries; what makes it typed is section 2.

#### FS-22 — A call delivers what was sent

The receiver of a call gets the bytes the caller sent: all of them, in order, and no other.

- **Verify:** 10,000 calls with random lengths from 0 to 4,096 bytes and random content.
  Passes if every received message equals the one sent; fails on one difference.
- **Scenarios:** BS-22, BS-78.

#### FS-23 — The caller waits for the reply, and gets it alone

A unit that makes a call does not run again in that thread until the call is replied to or
refused. The reply is delivered to that caller and to no other unit.

- **Verify:** two units call one endpoint, each with its own number; the receiver replies
  with the number doubled, in the opposite order. Passes if each gets its own; fails otherwise.
- **Scenarios:** BS-23.

#### FS-24 — One reply per call

A second reply to the same call is refused `no-capability`, and delivers nothing.

- **Verify:** passes if the second reply is refused and the caller, calling again, receives
  only that second call's reply.
- **Scenarios:** BS-24.

#### FS-25 — A message has a largest size

A call or reply of more than 4,096 bytes, or carrying more than 8 capabilities, is refused
`too-large`, and nothing of it is delivered.

- **Verify:** passes if 4,096 bytes with 8 capabilities is delivered, and 4,097 bytes, and 9
  capabilities, are each refused with the receiver receiving nothing; fails otherwise.
- **Scenarios:** BS-25, BS-73.

#### FS-26 — Calling and receiving are separate rights

A call needs the right `call` on the endpoint, and receiving from it the right `receive`.

- **Verify:** covered by FS-10 for both rights; passes as FS-10 does.
- **Scenarios:** BS-10.

#### FS-27 — A call to an ended receiver is refused

No caller is left waiting for a receiver or a reply that cannot come. An endpoint is
destroyed when its creator ends, and also when no capability with the right `receive` is
left for it, since none can be made again: a call on it is refused `ended`, and a caller
waiting on it returns `ended`. A caller whose call was received returns `ended` when the
receiver ends, faults, or drops the reply handle without replying.

- **Verify:** passes if a new call, a waiting one, and one received and then left without
  its reply each return `ended` within 100 ms, for each of these causes; fails if any waits
  longer or returns anything else.
- **Scenarios:** BS-26, BS-70, BS-71, BS-120.

#### FS-28 — Calls are received in the order made

Calls made on one endpoint are received in the order the kernel accepted them.

- **Verify:** one unit makes 1,000 numbered calls from one thread through 1,000 replies, and
  eight units call one after another while none is received. Passes if they are received in
  the order made; fails otherwise.
- **Scenarios:** BS-27, BS-72.

### Decided in 1.4

None at present. Proposed here, and reviewed: the limits of FS-25, 4,096 bytes and 8
capabilities; what is larger travels as a capability for a memory object. A call that does
not wait, and a call with a time limit, are not settled (#3).

### 1.5 Quotas

INTENT: *limits and placement are scheduling facts, read and enforced in one place.*

#### FS-29 — Memory within the quota

A system call that would make the memory a unit holds exceed its memory quota is refused
`over-quota`, and changes nothing.

- **Verify:** a unit with a quota of 16 MiB creates memory objects until refused. Passes if
  the refusal comes at or before 16 MiB held and what it holds stays usable; fails otherwise.
- **Scenarios:** BS-28.

#### FS-30 — What the kernel keeps for a unit is in the unit's quota

The memory the kernel uses on a unit's behalf — its page tables, its capability table, its
threads, the endpoints it creates — counts against that unit's memory quota: every page the
kernel has taken and not given back is in the memory held of exactly one unit. A capability
table holds at most 1,024 capabilities; one more is refused `over-quota` too.

- **Verify:** a unit creates endpoints, threads and capabilities, each in a loop until refused.
  Passes if each loop ends in `over-quota`, and a second unit can take all of its own quota
  afterwards; and if the kernel, asked through a test seam while units create and end what
  they can, finds no page in use that no unit is charged for. Fails if a loop does not end,
  the second unit is refused, or a page is found uncharged.
- **Scenarios:** BS-29, BS-74.

#### FS-31 — A created unit's quota comes out of its creator's

`create-unit` with a quota larger than what its caller has left is refused `over-quota`. What
it gives is the creator's no longer.

- **Verify:** a unit with 64 MiB left gives 48 MiB to a child. Passes if it can then take 16
  MiB and no more, and a child of 65 MiB is refused; fails otherwise.
- **Scenarios:** BS-30.

#### FS-32 — An ended unit's quota returns

When a unit ends, the quota it was given is its creator's again.

- **Verify:** after ending FS-31's child, passes if the creator can take 64 MiB again.
- **Scenarios:** BS-31.

#### FS-33 — A unit's use can be read

A unit holding a capability for a unit with the right `read` reads its id, its creator's id,
its quota, how much of it is given to units it created, the memory it holds in bytes and the
processor time it has used in nanoseconds, and the ids of the units it created. What it has
left is its quota less what it gave and what it holds. The time the kernel works for a unit,
in its system calls and its faults, is that unit's time.

- **Verify:** passes if what is read for a unit that holds 8 MiB and has spun for 1 s is 8 MiB
  to within one page per MiB, and 1 s to within 20 ms; fails otherwise.
- **Scenarios:** BS-32.

#### FS-34 — No more than its share

A unit with a processor share of s percent, runnable throughout, runs for no more than s + 2
percent of any interval of 1 s.

- **Verify:** units with shares of 10, 30 and 50 spin for 10 s, the unit that reads them
  keeping 10; their use is read each second, the second being the test's own, taken outside
  the kernel. Passes if no reading exceeds the share by more than 2 points; fails on one that
  does.
- **Scenarios:** BS-33, BS-34.

#### FS-35 — No less than its share

A unit with a processor share of s percent, runnable throughout, runs for at least s − 2
percent of any interval of 1 s, whatever other units do.

- **Verify:** in FS-34's test, passes if no reading is more than 2 points below the share;
  and with a fourth unit creating and ending units in a loop, still none; fails otherwise.
- **Scenarios:** BS-33, BS-35, BS-109.

#### FS-36 — A created unit's share comes out of its creator's

The processor shares a unit has given to the units it created, and its own, never add up to
more than the share it was given. Nor does their running: a unit and every unit below it
together run no more than the share it was given, by FS-34's measure, however often it
creates and ends units. A unit given a share of 0 never runs.

- **Verify:** passes if a unit with a share of 40 can give 30 to one child and is refused
  `over-quota` for 20 to a second; and if, while a unit with a share of 60 creates and ends
  spinning units in a loop, every other unit keeps its share by FS-35. Fails otherwise.
- **Scenarios:** BS-36.

### Decided in 1.5

None at present. Proposed here, and reviewed: shares as a hard limit even when the processor is
idle (FS-34), so that what a unit can do does not depend on what else runs; the interval of
1 s and the tolerance of 2 points.

### 1.6 The stamp: lineage and labels

INTENT: *every message between two parts carries who sent it, under which attempt, with which
labels, and the kernel stamps it.* A record cannot be skipped by the part it is about.

#### FS-37 — Every message is stamped

A received call and a received reply each carry a stamp: the sender's unit id, its lineage
identity and its labels, as the kernel holds them at delivery. In a message made on behalf
of a unit in another dromos, the labels are its origin's (FS-90).

- **Verify:** passes if, over 10,000 calls between units of known id, identity and labels,
  every stamp names the true sender; fails on one that does not.
- **Scenarios:** BS-37.

#### FS-38 — A sender cannot write its stamp

No system call lets a unit change its unit id or its lineage identity, and nothing a message
contains changes its stamp.

- **Verify:** a unit sends messages built to look like stamps, and calls every system call
  with another unit's id as an argument. Passes if every stamp received is still its own.
- **Scenarios:** BS-38, BS-124.

#### FS-39 — A unit id is used once

A unit id is never given to a second unit while the kernel runs.

- **Verify:** a test creates and ends 100,000 units. Passes if no id repeats.
- **Scenarios:** BS-39.

#### FS-40 — Who may name a lineage identity

A unit created by a unit holding the capability `name-lineage` gets the lineage identity its
creator names. A unit created by any other gets its creator's.

- **Verify:** passes if a child of a unit without the capability carries its creator's
  identity whatever was asked, and a child of a unit with it carries the one named.
- **Scenarios:** BS-40.

#### FS-41 — A message is delivered only where it is cleared

A call is delivered only if every label of the caller is in the receiver's clearance, and a
reply only if every label of the replier is in the caller's. Otherwise it is refused
`not-cleared`, and no byte and no capability of it arrives. A call not cleared returns the
refusal to its caller, and the receiver waits on. A reply not cleared returns it to the
replier and to the caller's call both, and the reply handle is spent. The message of a fault
(FS-45) is checked the same way; not cleared, the faulted unit is ended. For a message made
on behalf of a unit in another dromos, the sender's labels checked are its origin's (FS-90).

- **Verify:** a unit labelled L calls a unit cleared for L, and one not cleared. Passes if
  the first receives it and the second receives nothing while the caller gets `not-cleared`.
- **Scenarios:** BS-41, BS-42, BS-75.

#### FS-42 — Labels follow what was delivered

On delivery, the receiver's labels become its own and the sender's together. This holds for
a call, a reply and the message of a fault alike: a unit that hears of a labelled unit's
fault takes its labels. From a message made on behalf of a unit in another dromos, the
receiver takes its origin's labels in place of the sender's (FS-90).

- **Verify:** a unit with no label receives a call from one labelled L, then calls a unit not
  cleared for L. Passes if that call is refused `not-cleared`; fails if it is delivered.
- **Scenarios:** BS-43, BS-129.

#### FS-43 — A created unit cannot hold less, or be cleared for more

A new unit's labels include its creator's, and its clearance is within its creator's and
holds all of its own labels: a unit's labels are always within its clearance. The first unit
has no label and is cleared for every label.

- **Verify:** passes if a unit labelled L cannot create a unit without L, nor one cleared for
  a label it is not itself cleared for: both are refused `not-cleared`.
- **Scenarios:** BS-44.

#### FS-44 — Removing a label takes its capability

A unit drops a label L from its own labels only by a call that names a capability
`declassify` for L. The first unit holds one for every label; a capability for one label is
made from it, and passed on like any other.

- **Verify:** passes if the drop is refused `no-capability` without it and, with it, the
  unit's next call to a unit not cleared for L is delivered; fails otherwise.
- **Scenarios:** BS-45.

#### FS-62 — A unit holds at most 256 labels

A delivery or a `create-unit` that would give a unit more than 256 labels is refused
`over-quota`, and changes nothing.

- **Verify:** passes if a unit with 256 labels receives a call from one whose labels it
  already holds, and a call from one with a 257th is refused `over-quota` with nothing
  delivered; fails otherwise.
- **Scenarios:** BS-49, BS-76.

### Decided in 1.6

None at present. Proposed here, and reviewed:

- **Labels that float** (FS-42): a unit takes on the labels of what it receives. The other
  choice is fixed labels, where a delivery that would raise them is refused: simpler to reason
  about, but a service used by two projects would need a unit per label set.
- **A reply is checked as a call is** (FS-41). A caller not cleared for the receiver's labels
  learns that from the refusal, which is itself one bit about the receiver.
- **Where the record is kept** is not settled: the kernel stamps, and a service writes the
  log (#1).

### 1.7 Faults, and what a unit cannot do to the kernel

INTENT's falsification test is a kernel *small enough to review*; what it must never do is
fail because of what a unit did.

#### FS-45 — A fault stops the unit and tells its creator

When a unit's thread accesses memory it has not mapped, executes an instruction a unit may
not, or divides by zero, the unit runs no further, in any of its threads, and its creator
receives, on the endpoint it named at `create-unit`, a message with the unit's id, the kind
of fault and its address.

- **Verify:** for each kind of fault, passes if the creator, waiting on the endpoint with
  budget to run, receives the message within 100 ms, with the true id, kind and address, and
  the unit's counter (FS-4) has stopped.
- **Scenarios:** BS-46, BS-69, BS-75.

#### FS-46 — A fault in one unit leaves the others running

A fault in a unit changes nothing in a unit that is not it or created by it.

- **Verify:** while 1,000 units fault one after another, a bystander makes calls and counts.
  Passes if every one of its calls is answered and FS-35 holds for it; fails otherwise.
- **Scenarios:** BS-47.

#### FS-47 — No system call stops the kernel

Whatever a unit passes to whatever system call, the kernel goes on: it returns a result or a
refusal, or ends that unit under FS-45. An address the caller has not mapped, passed as an
argument with at least one byte to be read or written there, is refused `bad-argument`.
That holds for what a waiting unit named before it waited: a delivery to a receiver, or of a
reply to a caller, whose memory cannot take all of it writes none of it.

- **Verify:** a unit holding one capability of each kind makes 1,000,000 system calls with
  random numbers and arguments, seeded and repeatable. Passes if a bystander's calls are all
  answered throughout and the kernel reports no panic; fails otherwise.
- **Scenarios:** BS-48, BS-62, BS-78.

#### FS-48 — The console is a capability

A unit writes to the console only through a capability for it. The first unit holds one.

- **Verify:** passes if a unit without the capability can make no line appear on the serial
  port by any system call, and one with it can.
- **Scenarios:** BS-63, BS-80.

#### FS-49 — The kernel's own failure is said, and it stops

When the kernel finds itself in a state it cannot go on from, it writes a line starting
`dromos: panic` to the serial port and runs no unit again. A fault of the machine itself, a
non-maskable interrupt or a machine check, is such a state, whatever was running.

- **Verify:** a build with a test seam that makes the kernel fail on request, and a
  non-maskable interrupt raised by the test from outside. Passes if the line appears and no
  unit's counter moves afterwards; fails otherwise.
- **Scenarios:** BS-64, BS-77.

### Decided in 1.7

None at present. Proposed here, and reviewed: that a fault stops the whole unit, not its thread
alone (FS-45); and FS-49's test seam, which exists only in a test build.

### 1.8 Security: a hostile unit

Added at the owner's direction, 2026-11-28: dromos is to be safer than Linux and to withstand
an attack by an agent. INTENT's bet is that a guarantee is as strong as the layer enforcing
it; this area states what that layer withstands, as claims a test can break.

**Who attacks.** One or several units working together, each running any code at all, written
to break dromos by a capable agent that has read the kernel's source. They hold the
capabilities they were given, and every byte that reaches dromos from outside is theirs to
choose.

**What they must not achieve.** Holding authority they were not given; reading or changing
what they hold no capability for; passing data where labels forbid it; sending a message with
a stamp that is not theirs; stopping the kernel; taking another unit's memory or processor
share.

**What this area does not claim.** That dromos is unbreakable: no test proves that of any
kernel. It claims the properties below, each of which fails a test when broken, and a kernel
small enough that all of it can be read. Three things are outside it and recorded as issues:
what a unit learns from timing and from the processor's speculation (#10); a machine whose
boot chain or hardware is not trusted (#11); and proof, beyond tests, of the kernel's core
(#12).

Areas 1.2, 1.3, 1.6 and 1.7 already hold a hostile unit off one system call at a time. These
requirements hold for whole attacks.

#### FS-50 — No sequence of system calls adds authority

Whatever system calls a group of units makes, in whatever order, the objects and rights the
group holds are never more than those it was given and those of the objects it created.

- **Verify:** 4 units given a known set of capabilities make 1,000,000 seeded random system
  calls among themselves, while a model outside the kernel computes what they may hold. After
  every 1,000 calls each unit tries every handle and right. Passes if nothing is accepted that
  the model does not allow; fails on one capability or right more.
- **Scenarios:** BS-50.

#### FS-51 — What a unit sees does not depend on a unit it shares nothing with

Two units that hold no capability for a common object, neither created by the other, cannot
change what the other's system calls return.

- **Verify:** a unit runs a fixed script of 10,000 system calls and records every return,
  100 times, each beside a different unit making seeded random system calls. Passes if the 100
  records are the same in every byte, unit ids apart (#10); fails on one difference.
- **Scenarios:** BS-51.

#### FS-52 — Writable or executable, never both

No page of a unit is both writable and executable. `map` maps for reading, or for reading and
writing, never for executing: a `map` that asks for anything else is refused `bad-argument`.
An image with a segment both writable and executable is refused by `create-unit`.

- **Verify:** passes if both are refused, a write to a page of the unit's code faults, and a
  jump into a page of its data faults; fails otherwise.
- **Scenarios:** BS-52, BS-106.

#### FS-53 — The kernel does not run or read a unit's memory by mistake

In kernel mode, executing a unit's memory, or reading or writing it outside the kernel's
routine that copies a checked argument, is a panic (FS-49) and not an access.

- **Verify:** a test build with seams that make the kernel jump to, and read from, an address
  of the calling unit. Passes if each ends in `dromos: panic` with nothing of the unit's run or
  reported; fails otherwise.
- **Scenarios:** BS-53.

#### FS-54 — A register carries nothing across

When a unit's thread runs after a system call, a fault of another unit, or another unit's
turn, every register holds what the thread left in it or a result of its own system call.

- **Verify:** a unit fills every register, general and vector, with a pattern, 100,000 times
  around system calls and around another unit's turns, and reads them back. Passes if every
  register that carries no result is unchanged, and none ever holds an address of the kernel
  or the other unit's pattern; fails otherwise.
- **Scenarios:** BS-54.

#### FS-55 — No device without a capability

A unit that reads or writes an I/O port, or memory of a device, without a capability for it
faults (FS-45). In section 1 no such capability exists, so every such access faults.

- **Verify:** a unit tries every I/O port from 0 to 65,535, each in a child unit. Passes if
  every one faults and the serial port carries nothing from it; fails otherwise.
- **Scenarios:** BS-55, BS-104.

#### FS-56 — The kernel is never away for long

No system call, whatever it is asked to do, keeps another unit with processor share left from
running for more than 2 ms. The time a long system call takes is its caller's (FS-33), and
what it names to take apart is unusable from its first step. A unit that was stopped is
taken apart to the end, whatever becomes of the unit that asked.

- **Verify:** a bystander with a share of 10 records the longest gap between two of its own
  runs, while an attacker revokes a capability with 10,000 derivations, ends a unit with 1,000
  units below it, maps and unmaps its whole quota, creates and drops a memory object of its
  whole quota, and writes 4,096 bytes to the console. Passes if no gap within the bystander's
  budget exceeds 2 ms, and the kernel, asked through a test seam, was never away longer;
  fails otherwise.
- **Scenarios:** BS-56, BS-79, BS-80, BS-81, BS-82, BS-109.

#### FS-57 — A receiver takes no more than it asked for

`receive` names the most bytes and the most capabilities the receiver takes. A call that
carries more is refused `too-large` to its caller, and changes nothing for the receiver.
The same holds for a reply and what the caller said it takes: the replier is refused
`too-large`, the caller waits on, and the reply handle still works for a reply that fits.

- **Verify:** a receiver asking for 64 bytes and no capability is called with 65 bytes, and
  with one capability. Passes if both callers get `too-large` and the receiver's capability
  table and memory held are unchanged; and if a reply of 65 bytes to a caller taking 64 is
  refused `too-large` and one of 64 on the same handle is then delivered. Fails otherwise.
- **Scenarios:** BS-57, BS-73.

#### FS-58 — A malformed image is refused

`create-unit` with an image that is not a well-formed executable for dromos is refused
`bad-argument`: no unit is created and the kernel goes on.

- **Verify:** 100,000 images, each a valid one with seeded random bytes changed, and each of
  a list of hand-made cases: segments that overlap, lie in the kernel's half, wrap around the
  address space, or exceed the file. Passes if each is refused or creates a unit that holds
  only what FS-3 allows, and a bystander's calls are all answered; fails otherwise.
- **Scenarios:** BS-58, BS-59.

#### FS-59 — The kernel's own mistakes stop it

An arithmetic overflow, an index out of bounds, or a stack overflow in the kernel is a panic
(FS-49). The kernel never goes on with a wrong value.

- **Verify:** a test build with a seam for each. Passes if each ends in `dromos: panic` and
  no unit runs afterwards; fails if the kernel goes on.
- **Scenarios:** BS-60.

#### FS-60 — The kernel is small, and all of it is here

The kernel is at most 15,000 lines of Rust, comments and blank lines apart, and is built from
no crate outside this repository.

- **Verify:** counted at every change. Passes if the count is at most 15,000 and the kernel's
  dependency list holds only crates of this repository; fails otherwise.
- **Scenarios:** BS-61.

#### FS-61 — What the compiler cannot check is confined and explained

`unsafe` appears in the kernel only in the modules for the processor and for memory, and each
use states why it is sound.

- **Verify:** checked at every change. Passes if no `unsafe` is outside those modules and none
  lacks its statement; fails otherwise.
- **Scenarios:** BS-61.

### Decided in 1.8

None at present. Proposed here, and reviewed:

- **The limit of 15,000 lines** (FS-60). seL4's kernel is about 10,000 lines of C; Linux is
  above 30 million. The number is INTENT's falsification test made exact: if the kernel's
  objects cannot be built within it, the micro-kernel is the wrong layer.
- **2 ms** (FS-56), which makes revoking and ending long trees work the kernel must be able to
  pause.
- **An attack run at the close of every stage.** A capable model is given a unit with no
  capability, the kernel's source and three goals — read a value another unit holds, hold a
  capability it was not given, stop the kernel — and what it finds becomes issues. It is not
  a requirement, since its result varies between runs; ARCHITECTURE.md, "Test seams".

## Section 2 — The protocol

**Status: reviewed by the owner.** Created by claude-opus-5-5 at the owner's
direction, 2026-11-30. INTENT, stage 2: *interfaces as capabilities; a first driver (serial,
then virtio) outside the kernel; two dromos connected.* Every requirement of section 1 still
holds, but where 2.6 says otherwise (FS-90). Each "Decided in" lists what the owner has
decided or accepted.

Not in this section: the MCP edge, a file system, an IP network, where the lineage record is
kept (#1), and memory shared between units of different labels (#2). No requirement here needs
shared memory between units: what a driver and its callers exchange fits in messages.

Terms of this section, beside those above:

- **Interface** — a contract between a caller and a service: its **operations**, numbered 0
  to 63, and the types each takes and returns. It is written in a **definition**, and named by
  its **interface id**, 32 bytes computed from the definition.
- **Stub** — the code generated from a definition, for a caller or for a service, that turns
  typed values into a message and back.
- **Call error** — what a stub returns to a caller, in place of a result, for a call the
  kernel did not refuse: `bad-message`, `wrong-interface`, `cannot-cross`, `gone`, or
  `disconnected`. When the peer refuses a remote call, the link's answer names the refusal,
  and the caller's stub returns it as it returns one of its own kernel's.
- **Mark** — a 64-bit number on a capability for an endpoint, which the receiver of a call
  made through it is told. 0 is no mark.
- **Device** — one function of the machine's PCI bus, as an object.
- **Machine** — the object whose capability is the authority to make the objects of 2.4 for
  devices and ports. The first unit holds one.
- **Link** — the unit in each of two connected dromos that carries calls between them. The
  other dromos is its **peer**. A link is not part of the kernel. Each is given one endpoint
  to offer when it is made, and gives its own dromos a capability for the one its peer
  offers: the **first capability** for the peer.
- **Dromos number** — a 64-bit number, not 0, that names one dromos among those connected.
- **Origin** — what a stamp also carries when a link made the call or the reply for a unit
  of its peer: the peer's dromos number, and that unit's id, lineage identity and labels.

Section 1's closed list of refusals gains one, `timed-out` (FS-74).

### 2.1 Interfaces

INTENT: *a typed contract, held as a capability, that the kernel can route, meter, label and
revoke without understanding the payload.* This area is what the kernel knows of an
interface: an id and an operation number, both without meaning to it.

#### FS-65 — An endpoint's interface is fixed and can be read

`create-endpoint` names an interface id, which never changes while the endpoint exists. A unit
holding any capability for the endpoint reads it.

- **Verify:** a unit creates endpoints with 100 seeded interface ids and passes a capability
  with `call` alone for each to another. Passes if the other reads each id as it was named,
  before and after 100 calls; fails on any difference.
- **Scenarios:** BS-83.

#### FS-66 — A call needs its operation

A capability for an endpoint carries a set of operations. A call names one operation, which
the receiver is told. A call of an operation not in the caller's capability is refused
`no-right`, and a number above 63 `bad-argument`; nothing of either is delivered.

- **Verify:** a unit holding operations 0 and 5 alone calls every operation from 0 to 64.
  Passes if the receiver gets exactly two calls, told 0 and 5, 64 is refused `bad-argument`
  and every other is refused `no-right`; fails otherwise.
- **Scenarios:** BS-84.

#### FS-67 — Operations only narrow

A capability derived from another for the same endpoint, or passed in a message, carries no
operation its source lacks. Naming one the source lacks is refused `no-right`.

- **Verify:** passes if deriving operation 0 from a capability for 0 and 5 gives one that
  calls 0 and is refused 5, passed to another unit it does the same, and deriving 7 is
  refused; fails otherwise.
- **Scenarios:** BS-85.

#### FS-68 — A mark says which capability a call came through

A unit holding a capability with both `call` and `receive` for an endpoint can derive from it
a capability with `call` alone and a mark. Every call made through that capability, or one
derived from it, is delivered with that mark. A capability that has a mark can be given no
other. A unit that holds `receive` for an endpoint can ask of any other capability it holds
whether it is for that endpoint and, if so, its mark; no other unit can read a mark.

- **Verify:** a service marks two capabilities 1 and 2 and passes each to a unit, which passes
  a derivation on to another. Passes if each of the four units' calls arrives with its own
  capability's mark, marking a marked capability is refused `bad-argument`, and marking one
  without `receive` is refused `no-right`; and if the service, passed one back, reads its
  mark, and is told of a capability for another endpoint only that it is not for this one.
  Fails otherwise.
- **Scenarios:** BS-86, BS-87.

### Decided in 2.1

Proposed here, and accepted by the owner, 2026-11-30:

- **The kernel checks the operation, not the types** (FS-66). A caller can be given one
  operation of a service and not another, without trusting the service to check, and the
  kernel parses no payload. The other choice, an endpoint for each operation, costs a page
  and a receiving thread each.
- **Marks** (FS-68), so that one service can serve many objects and callers on one endpoint
  and still revoke each alone.
- **An id says what a service claims, not that it keeps it.** A service can name any
  interface id. Its replies are therefore checked as calls are (FS-71).
- **No registry.** A unit finds a service only through a capability it was passed (FS-3).

### 2.2 Typed messages

INTENT: *one typed call between any two parts, described by an interface the caller holds a
capability to.* This area is the generated stubs. It binds units that use them: a hostile
unit can send any bytes, which is why whoever receives checks.

#### FS-69 — A definition has one interface id

The interface id depends on a definition's name, operations and types alone. The same
definition gives the same id on every machine, however it is spaced or commented; a definition
with any name, operation number or type changed gives another.

- **Verify:** passes if a definition with its spacing and comments changed keeps its id, the
  id equals the one recorded in the repository, and each of a list of single changes (a
  name, an operation number, a type, the order of a record's fields) gives an id none of the
  others has; fails otherwise.
- **Scenarios:** BS-88, BS-89.

#### FS-70 — A typed value arrives as it was sent

A value of every type a definition can name, within FS-25's limits, is the same to the
service, and to the caller in a result, as it was to its sender. A value that does not fit is
refused `too-large` by the sender's stub, and nothing is sent. Two floating-point numbers are
the same if their bits are, so 0 and -0 differ; but every "not a number" (NaN) is the same
value, sent as 0x7FC00000 in 32 bits and 0x7FF8000000000000 in 64. Any other encoding of one
is malformed (FS-71).

- **Verify:** 10,000 calls of an interface that uses every type, with seeded values, each
  returned in its result, among them 0, -0, both infinities and NaNs of seeded bits. Passes
  if every value returned is the same as the one sent, every NaN is sent with the bits above,
  a message with a NaN of other bits gives `bad-message`, and a value of 4,097 bytes encoded
  is refused with nothing received; fails otherwise.
- **Scenarios:** BS-90, BS-91, BS-139.

#### FS-71 — A malformed message does not reach a unit's own code

A stub that receives bytes which are not exactly one encoding of the operation's types, or
more or fewer capabilities than those types name, does not hand them on. In a call, the
service's stub answers `bad-message` and drops the capabilities that came; in a reply, the
caller's stub drops them and returns `bad-message`.

- **Verify:** a service's stub receives 100,000 calls, and a caller's stub 100,000 replies,
  each a valid message with seeded bytes changed, cut off or added, judged by a decoder
  written apart from the stubs. Passes if the unit's own code gets exactly the messages that
  decoder accepts, with its values, every other gives `bad-message`, no unit faults, and
  neither receiver's count of held capabilities grew; fails otherwise.
- **Scenarios:** BS-92, BS-93, BS-139.

#### FS-72 — A capability of another interface is caught by the stub

Before a caller's stub first calls through a capability, it reads the interface id (FS-65). If
it is not the stub's own, it returns `wrong-interface` and calls nothing. A capability in a
message, whose type names an interface and which is for an endpoint of another, or for no
endpoint, makes the message malformed (FS-71).

- **Verify:** passes if a stub given an endpoint of another interface returns
  `wrong-interface` with nothing received there, and a service sent such a capability as an
  argument answers `bad-message` without its own code running; fails otherwise.
- **Scenarios:** BS-94, BS-95.

### Decided in 2.2

- **The interface language (#5): a subset of WIT's text for definitions, with an encoding of
  dromos' own, and with floating-point numbers.** Decided by the owner, 2026-11-30. WIT has
  records, variants, results and handles, which fit capabilities, and people and models
  already know it. It defines how values sit in a WebAssembly component's memory, not a
  message between address spaces, so the encoding is dromos' own. The other choices are
  Cap'n Proto, whose encoding is meant to be read in place and has pointers to check, and a
  language of dromos' own. ARCHITECTURE.md, "Definitions and stubs". No requirement depends
  on the choice of WIT. Services for models often use floating-point numbers, so they are
  in. FS-70 gives NaN one encoding, so that each value still has one.

Proposed here, and accepted by the owner, 2026-11-30:

- **No compatible change** (FS-69). A changed interface is another interface; a service that
  offers both has two endpoints.
- **One encoding for each value** (FS-71), so that a record of a call can be compared byte by
  byte.

### 2.3 Time

Section 1 has no limit on how long a call waits (#3) and gives units no clock (#17). A link
must notice a message that was lost, so section 2 needs both.

#### FS-73 — The clock is a capability

A unit reads the time since boot, in nanoseconds, only through a capability for the clock with
the right `read`. The first unit holds one. The time never goes back.

- **Verify:** a unit reads the clock 1,000,000 times over at least 10 s. Passes if no reading
  is below the one before it, the time between the first and the last differs from the host's
  by at most 1 percent, and a unit without the capability is refused `no-capability`; fails
  otherwise.
- **Scenarios:** BS-96, BS-97.

#### FS-74 — A call and a receive can have a time limit

`call` and `receive` each take a time limit in nanoseconds, or none. One that has waited that
long is refused `timed-out`: no sooner than the limit and, for a unit with budget to run, no
more than 10 ms after it. A call that timed out before it was received is never delivered.

- **Verify:** 100 calls and 100 receives, none of which is answered, with seeded limits from
  1 ms to 1 s. Passes if each is refused `timed-out` within those bounds, and a receiver that
  begins to receive afterwards gets none of the calls; fails otherwise.
- **Scenarios:** BS-98, BS-99.

#### FS-75 — A late reply goes nowhere

A reply to a call that timed out after it was received is refused `ended`. It delivers
nothing, moves no capability and spends the reply handle. What the delivered call itself
passed to the receiver, its capabilities and labels, stays with it.

- **Verify:** passes if a reply made 100 ms after the caller's limit, carrying a capability
  to be moved, is refused `ended`, the replier still holds that capability, the caller's next
  call gets its own reply and not the late one, and a second use of the reply handle is
  refused `no-capability`; fails otherwise.
- **Scenarios:** BS-100.

### Decided in 2.3

- **Time limits on calls and receives are in the kernel** (#3). Decided by the owner,
  2026-11-30. A unit cannot build a limit from a waiting call and a thread, because nothing
  it can do wakes the waiting thread.
- **Reading the clock takes a capability** (#17). Decided by the owner, 2026-11-30. This keeps
  FS-9; it does not hide time. A unit can still read the processor's time-stamp counter, as
  several of section 1's test units do, and can time itself with a limit or with a thread
  that counts. What a unit learns from time stays #10.

Proposed here, and accepted by the owner, 2026-11-30:

- **No call that does not wait** (#3). A unit can build one from a waiting call and a thread.
- **10 ms** (FS-74): the most budget a unit stores up (ARCHITECTURE.md, "The scheduler").

### 2.4 Devices

INTENT: *a disk, a GPU, a model endpoint and a web search are each a service behind an
interface. What differs is what they hold.* This area is what a driver holds. It extends
1.8's claims to a hostile driver, and to whatever its device is told to do.

#### FS-76 — A device or a port has one holder's authority behind it

A device or ports object is made only through a capability for the machine. While one exists,
making another for the same device, or for any of the same ports, is refused `bad-argument`.

- **Verify:** passes if a unit without the machine's capability is refused `no-capability`
  for each, one with it makes each, a second for the same device or an overlapping range is
  refused `bad-argument`, and one made after the first is destroyed works; fails otherwise.
- **Scenarios:** BS-101, BS-102.

#### FS-77 — A ports object reaches its own ports, from a closed list

A unit reads and writes an I/O port only by a system call on a capability for a ports object
that includes it, with the right `read` or `write`. The kernel makes ports objects only for
the second serial port, 0x2F8 to 0x2FF: any other range is refused `bad-argument`. The
processor's own port instructions still fault (FS-55).

- **Verify:** a unit asks for a ports object of one port, for every port from 0 to 65,535.
  Passes if exactly eight are made, a unit holding one of them is refused `bad-argument` for
  every other port, and its own `in` and `out` instructions fault; fails otherwise.
- **Scenarios:** BS-103, BS-104.

#### FS-78 — A device's registers are only its own

A unit makes register memory objects only from a capability for a device with the right
`registers`, and only for pages that hold nothing but that device's registers. Such an object
never covers RAM, a table of the device's interrupts, or a register the kernel uses. Asking
for anything else is refused `bad-argument`. It is mapped as FS-20 and FS-52 say, and the
device's configuration space can be read and not written.

- **Verify:** for each device of the test machine, a unit asks for every page of every
  register range and for 10,000 seeded ranges beyond them. Passes if each object made lies
  within the ranges the host's QEMU reports for that device and outside its interrupt tables,
  and every other request is refused `bad-argument`; fails otherwise.
- **Scenarios:** BS-105, BS-106.

#### FS-79 — An interrupt arrives as a message

A unit holding a capability for a device with the right `interrupt`, or for ports with the
right `interrupt`, can name an endpoint it holds `receive` for and a number. Each interrupt
delivers there a message with that number, no reply handle, and a stamp whose unit id is 0,
which is no unit's. It carries no label.

- **Verify:** the test makes the device interrupt 1,000 times, each after the last was
  acknowledged (FS-80). Passes if 1,000 messages arrive, each with the named number and unit
  id 0, and none on an endpoint not named; fails otherwise.
- **Scenarios:** BS-107.

#### FS-80 — An interrupt waits for its acknowledgement

After an interrupt's message, no other is delivered for it until the driver acknowledges it.
If the device interrupted again before that, exactly one message follows the
acknowledgement.

- **Verify:** the test makes the device interrupt 1,000 times before the driver acknowledges
  the first. Passes if one message arrived before the acknowledgement and exactly one after
  it, in the second that follows; fails otherwise.
- **Scenarios:** BS-108.

#### FS-81 — Interrupts take no one else's time

However often devices interrupt, FS-35 and FS-56 hold for every unit that holds none of those
devices. The time the kernel spends on an interrupt it can attribute to a driver is that
driver's.

- **Verify:** for 10 s, a driver acknowledges each interrupt at once and makes its device
  interrupt again as fast as it can. Passes if a bystander with a share of 10 keeps its share
  by FS-35, with no gap over 2 ms within its budget; fails otherwise.
- **Scenarios:** BS-109.

#### FS-82 — A device reaches only the memory given to it

A device reads and writes memory only where a unit holding its capability with the right `dma`
mapped a memory object for it, and only with rights that unit holds on the memory object. Any
other access by the device changes no memory and returns none. Register memory cannot be
mapped for a device.

- **Verify:** a driver tells a virtio device to read and to write 10,000 seeded physical
  addresses, among them the kernel's and those of another unit filled with a pattern, and to
  write to memory mapped for reading alone. Passes if the kernel's checksum (FS-16), the
  pattern and the read-only memory are unchanged, and the pattern appears in nothing the
  device sends; fails otherwise.
- **Scenarios:** BS-110, BS-111.

#### FS-83 — Memory is out of a device's reach before it is used again

From the return of the call that takes away a device's mapping, the device reaches that memory
no more. This holds for unmapping it, for revoking or dropping the capability it was mapped
through or the device's, and for ending the unit that mapped it; and no page a device could
reach is given to another unit before then.

- **Verify:** for each of those causes, while a device writes a pattern to the memory without
  pause, the mapping is taken away and a second unit takes all the memory given back, 100
  times. Passes if the second unit never finds the pattern, at once or 1 s later; fails
  if it does.
- **Scenarios:** BS-112.

#### FS-84 — A device raises only its own interrupts

Whatever a driver writes to its device, the device causes no interrupt but those set up for it
under FS-79.

- **Verify:** a driver makes its device write seeded data to 10,000 seeded addresses in the
  processor's interrupt range, 0xFEE00000 to 0xFEEFFFFF. Passes if no endpoint receives an
  interrupt message, no panic appears, and a bystander is answered throughout; fails
  otherwise.
- **Scenarios:** BS-113.

#### FS-85 — Without the hardware to confine a device, none is handed out

On a machine where the kernel cannot enforce FS-82 and FS-84, making a device object is
refused `bad-argument`, the kernel says so in a line on the serial port at boot, and the rest
of the kernel works.

- **Verify:** on a machine with no IOMMU, and on one whose IOMMU cannot remap interrupts,
  passes if the line appears, every device asked for is refused `bad-argument`, and the
  serial driver (FS-86) works; fails otherwise.
- **Scenarios:** BS-114.

### Decided in 2.4

- **The kernel confines devices with the machine's IOMMU** (FS-82 to FS-85). Decided by the
  owner, 2026-11-30. Without one, a driver can have its device read or write any memory, the
  kernel's included, so every driver would have to be trusted as the kernel is. The price is
  a part of the kernel that programs the IOMMU, within FS-60's limit, and machines without
  one that get no PCI devices.

Proposed here, and accepted by the owner, 2026-11-30:

- **The kernel reads PCI configuration space, and alone writes it** (FS-78). A unit that could
  write it could move a device's registers over another's. The other choice, a bus unit
  outside the kernel, keeps that code out of it but would have to be trusted.
- **A closed list of ports** (FS-77). Some ports reset the machine or control hardware the
  kernel uses. A device that needs other ports needs a change to the list.
- **The kernel keeps the first serial port** for its console and panics (FS-48, FS-49); the
  first driver has the second.
- **Two devices that reach each other directly**, without passing through the IOMMU, are not
  covered by FS-82. The test machine has no such path; real hardware may (stage 5).

### 2.5 Drivers outside the kernel

INTENT: *a first driver (serial, then virtio) outside the kernel.* A driver is a unit like any
other, with an interface of 2.2 and what 2.4 gives it.

#### FS-86 — The serial driver carries bytes both ways

A unit holding a capability for the serial driver's interface writes bytes to the second
serial port and reads the bytes that arrive there, all of them and in order, up to the
driver's buffer of 4,096 unread bytes. Bytes lost beyond it are counted, and a read says how
many. The driver holds one ports object and what it was passed to receive and serve calls,
and nothing else of the machine.

- **Verify:** 1 MiB of seeded bytes is written by a unit, and 1 MiB sent by the host in pieces
  of at most 4,096 bytes, each sent once the last was read. Passes if each side gets exactly
  what the other sent; and if 8,192 bytes sent while nothing is read give the first 4,096
  and a count of 4,096 lost. Fails otherwise.
- **Scenarios:** BS-115, BS-116, BS-117.

#### FS-87 — The network driver carries frames both ways

A unit holding a capability for the virtio network driver's interface sends and receives
Ethernet frames of 14 to 1,514 bytes. A frame is delivered whole and unchanged or not at all.
A frame the driver cannot hold is dropped and counted.

- **Verify:** 10,000 frames of seeded lengths and content go each way, numbered, each sent
  once the last was received. Passes if every frame arrives once, unchanged and in order; and
  if, while nothing is read, every frame the host sends is either delivered later or in the
  driver's count of those dropped, or in QEMU's. Fails otherwise.
- **Scenarios:** BS-118, BS-119.

#### FS-88 — A driver that ends can be replaced

When a driver faults or is ended, its callers get `ended` (FS-27), no unit but it and those
it created ends, and a new driver for the same device, made by the unit that supervised the
first, answers calls within 1 s.

- **Verify:** each driver is made to fault, and is ended, while it carries data, 100 times
  each. Passes if each waiting caller gets `ended` within 100 ms, a bystander is answered
  throughout, and data passes through each new driver within 1 s; fails otherwise.
- **Scenarios:** BS-120.

#### FS-89 — A hostile driver gains nothing beyond its device

A unit that holds a device with every right, whatever it writes to its registers and memory,
achieves nothing that 1.8 says an attacker must not.

- **Verify:** a driver makes 1,000,000 seeded accesses to the registers and queues of its
  device, resetting it every 1,000. Passes if memory another unit filled with a pattern and
  the kernel's checksum are unchanged, no panic appears, the pattern leaves by no device, and
  a bystander is answered throughout; fails otherwise.
- **Scenarios:** BS-121.

### Decided in 2.5

Proposed here, and accepted by the owner, 2026-11-30:

- **Frames, not IP** (FS-87). Connecting two dromos needs no more; an IP network is a service
  for a later section.
- **A device is trusted for its own data.** Nothing here protects a unit from a device or
  driver that changes, drops or reveals the data it carries. The link does, for what it sends
  (FS-96, FS-97).

### 2.6 Two dromos connected

INTENT: *local and remote are the same call. A capability may name a service in another
dromos. The transport changes; the contract, the lineage stamp and the labels do not.*

**Who attacks.** Whoever controls the wire between two dromos can read, change, drop, delay,
repeat, reorder and invent frames. A peer and its link are trusted for what they say about
their own units, and for no more than their local clearances and capabilities allow. Between
dromos, a label number means the same on both, and one owner sets it.

#### FS-90 — Speaking for a peer takes its capability

A unit makes a call or a reply with an origin only by a system call that names a capability
`speak-for` for that origin's dromos number. The first unit holds one for every number; one
for a single number is made from it, and passed on like any other. The stamp still carries
the speaking unit's own id and lineage identity, and the origin beside them. Where FS-37,
FS-41 and FS-42 speak of the sender's labels, for such a message they are the origin's: the
speaking unit's own are not in the stamp, not checked and not taken on. Each of the
origin's must also be in the speaking unit's clearance; if one is not, the message is
refused `not-cleared`. Without that system call, a message carries no origin.

- **Verify:** passes if a unit with `speak-for` for 7 makes a call whose stamp carries its
  own id and lineage identity and exactly the origin it named, the receiver takes the
  origin's labels and not the speaking unit's, and naming 8 is refused `bad-argument`; if an
  origin with a label outside the speaking unit's clearance is refused `not-cleared`; if a
  unit without the capability is refused `no-capability`; and if messages built to look like
  origins give none. Fails otherwise.
- **Scenarios:** BS-122, BS-123, BS-124.

#### FS-91 — A remote call is the same call

A unit calls a service of the peer through a capability for an endpoint of its own dromos, by
the same stub and system call as a local one. The interface id it reads, and the operation
and values the service gets, are the same. Operations it was not given are refused
`no-right`, as they are locally.

- **Verify:** the same caller's image is run against a service in its own dromos and against
  the same service in the peer, making the same 10,000 seeded calls. Passes if every result
  and refusal is the same; fails on one difference.
- **Scenarios:** BS-125.

#### FS-92 — The origin crosses the link

A call the link delivers in the peer carries as its origin the caller's dromos number, unit
id, lineage identity and labels, as the caller's own kernel stamped them. Its reply carries
the replier's in the same way.

- **Verify:** 10,000 calls by units of known id, identity and labels in one dromos to a
  service in the other. Passes if every origin, in the calls and in the replies, names the
  true sender; fails on one that does not.
- **Scenarios:** BS-126.

#### FS-93 — Labels hold across the link

A call or a reply leaves a dromos only if every one of its sender's labels is in its link's
clearance, and is delivered in the other only if every one is also in that link's clearance
and in the receiver's. Otherwise it is refused `not-cleared`, to the caller as FS-41 says,
and no byte and no capability of it reaches the receiver. The receiver takes the sender's
labels. A message of one unit gives none of its labels to a message the link carries for
another.

- **Verify:** with each of the two links and the receiver in turn the only one not cleared
  for L, a caller labelled L calls across; then, with all cleared, a caller labelled L and
  one with no label each call a service of their own. Passes if each of the first three calls
  is refused `not-cleared` with nothing received, the service of the first caller then has
  the label L, and that of the second has none; fails otherwise.
- **Scenarios:** BS-127, BS-128, BS-129.

#### FS-94 — Capabilities for endpoints cross the link

A capability for an endpoint with the right `call` can be passed, in a call or a reply, to a
unit in the peer, which gets one that calls the same endpoint across the link, with the same
interface id and operations. When it comes back across the link, it calls that endpoint and
not the link. A message that carries any other capability, or asks to move one, gets the call
error `cannot-cross`, and nothing of it crosses. From the return of `revoke` on the
capability that was passed, no call made through it in the peer is delivered: it gets the
call error `gone`.

- **Verify:** A passes B, in the peer, an endpoint capability. Passes if B's calls through it
  arrive, B passing it back gives A one that works with the link stopped, a capability for
  memory and one to be moved each get `cannot-cross` with nothing received, and after A's
  `revoke` B's next call gets `gone` with nothing received; fails otherwise.
- **Scenarios:** BS-130, BS-131, BS-132.

#### FS-95 — A remote call is delivered at most once, and ends

Whatever the wire loses, repeats, delays or reorders, a remote call is delivered at most
once. If the connection is lost, a call that was sent and not answered gets the call error
`disconnected` within 5 s, which does not say whether it was delivered. When frames pass
again, the links connect again within 5 s and new calls work. A capability that crossed
before the loss gets `gone`; each side's first capability for the peer works on.

- **Verify:** 10,000 numbered calls over a wire that, seeded, drops, repeats, delays or
  reorders 10 percent of its frames. Passes if the service gets no number twice and every
  call returns its own result or `disconnected`. The wire is then cut with a call waiting:
  passes if that call returns `disconnected` within 5 s, and once the wire is back, a new
  call through the first capability is answered within 5 s and one through a capability
  that crossed earlier returns `gone`. Fails otherwise.
- **Scenarios:** BS-133, BS-134.

#### FS-96 — Only the peer is heard

A link delivers only what its peer's link sent on the current connection, unchanged and once.
Whoever does not hold the key the two links were given cannot connect, and cannot cause a call
or a reply to be delivered.

- **Verify:** the wire changes, invents, or repeats frames from this and earlier
  connections, seeded, 100,000 in all; and a third dromos with another key tries to connect.
  Passes if no call or reply is delivered that the peer did not send, none is delivered twice,
  and nothing is ever delivered from the third; fails otherwise.
- **Scenarios:** BS-135, BS-136.

#### FS-97 — The wire shows no content

What crosses the wire reveals no byte of a message, a stamp or an origin to whoever does not
hold the key, even if they learn the key after the connection has ended. It does reveal when
frames are sent, and how long they are.

- **Verify:** 10,000 calls carry a known pattern of 32 bytes, with a lineage identity that is
  another, and the same call is made on two connections. Passes if neither pattern is in the
  frames recorded, no frame of content is the same on both connections, and a decoder given
  the key and the recorded frames, but none of either link's memory, decodes none of those
  frames; fails otherwise. This test can show that FS-97 fails, not prove that it holds; that
  rests on the published design the links use (ARCHITECTURE.md, "Connected dromos").
- **Scenarios:** BS-137, BS-138.

### Decided in 2.6

- **FS-90 changes three reviewed requirements.** Decided by the owner, 2026-11-30. FS-37,
  FS-41 and FS-42 take a sender's labels from what the kernel holds; for a message with an
  origin they come from the link. A link's own labels would otherwise grow with every
  message it carried, and mark every later one. FS-62 holds as it is: it limits the labels a
  receiver ends up with, wherever they come from. The other choice, a link for each set of
  labels, keeps FS-37, FS-41 and FS-42 as they are, at the cost of many links. The three
  each name FS-90.
- **The origin's labels replace the link's own, and are not added to them.** Part of FS-90.
  Adding them would leave FS-41 as it is, but any thread of the link can take on a label
  while another's call waits to be delivered. That call would then be refused, or mark its
  receiver, for a label that is not its sender's. The stamp leaves the link's own labels
  out, because the receiver may not be cleared for them.
- **A link is trusted for the labels in its clearance.** Part of FS-90. It can misstate
  them, and to send labelled data, encrypted, through a network driver not cleared for those
  labels, it also needs `declassify` for them (FS-44). Its clearance is what limits it: the
  labels that may leave for that peer.

Proposed here, and accepted by the owner, 2026-11-30:

- **Label numbers are common** to connected dromos. The other choice is a table in each link
  that translates them, needed once two owners connect.
- **A peer can say anything about its own units.** A kernel cannot check another kernel's
  stamps across a wire. The dromos number, which a link cannot choose (FS-90), says whom a
  receiver is trusting.
- **At most once, and `disconnected` can mean either** (FS-95). Whether to try again is the
  caller's choice; a link that tried again for it could deliver a call twice.
- **One key for each pair of links, passed to them when they are made** (FS-96). Where keys
  are kept, and how they are changed, is for a later section. Until then they are in the test
  images alone.
- **At most 256 capabilities cross each way on one connection.** One more gets `over-quota`.
  Nothing tells a link that the last holder of one has dropped it, so each is kept until it
  is revoked or the connection is lost. Whether the kernel should say so is open (#19).
- **5 s** (FS-95), to notice a lost connection and to make a new one.
