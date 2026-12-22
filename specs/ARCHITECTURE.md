# dromos — architecture

**Status: draft, not yet reviewed by the owner.** Created by claude-fable-5-2 at the owner's
direction, 2026-11-28, for section 1 of [FUNCTIONAL-SPECS.md](FUNCTIONAL-SPECS.md), the
kernel's objects; "Security" added the same day, with area 1.8. Everything in it is proposed for review; nothing is decided but what
[INTENT.md](/intent/INTENT.md) lists under "Decided".
Rests on [INTENT.md](/intent/INTENT.md).

How dromos is built: its parts, their boundaries and the data they keep, with each design
choice tied to the requirements it meets.

## How this file is written

- **It answers to the specs.** Every part names the requirements it exists to meet. This file
  adds no requirement of its own: where it seems to, the requirement belongs in
  FUNCTIONAL-SPECS.md and is moved there.
- **A choice is recorded with its alternatives**: what else was considered, and what would
  change the decision.
- **What is open is an issue in Gitea**, named here in one line where it touches a part.

## The shape

dromos is a kernel and the units it runs. In stage 1 the units are test programs; from stage 2
they are drivers and services, and from stage 4 drome's own.

```
            unit            unit            unit          user mode: no authority
        ┌──────────┐    ┌──────────┐    ┌──────────┐      but the capabilities held
        │ threads  │    │ threads  │    │ threads  │
        │ runtime  │    │ runtime  │    │ runtime  │
        └────┬─────┘    └────┬─────┘    └────┬─────┘
   ──────────┼───────────────┼───────────────┼─────────   system calls
        ┌────┴───────────────┴───────────────┴─────┐
        │ entry: checks the handle, then the right │
        ├──────────┬──────────┬─────────┬──────────┤
        │ units    │ calls    │ memory  │ console  │      the kernel's objects
        │ threads  │ stamps   │ objects │          │
        ├──────────┴──────────┴─────────┴──────────┤
        │ capability tables · accounts · scheduler │
        ├──────────────────────────────────────────┤
        │ processor: paging, traps, timer          │      the only part that is
        └──────────────────────────────────────────┘      specific to x86_64
```

### What is in the kernel, and what is not

The kernel holds only what cannot be enforced from outside it: address spaces, capability
tables, calls and their stamps, quotas and the scheduler, and traps. It holds no driver but
the timer and the console's serial port, no file system, no network, no name of any service,
and no policy: it knows that a label is in a clearance, not what a label means.

### Parts

| Part | What it does | Meets |
|---|---|---|
| **Boot** | Enters long mode from the boot loader, takes the memory map and the first unit's image, builds the kernel's own address space, and starts the first unit with a capability for everything | 1.1: FS-1 |
| **Frames** | Hands out and takes back 4 KiB pages of physical memory, zeroing each as it is taken back | 1.3: FS-17, FS-18 |
| **Accounts** | One per unit: the memory quota and what is held against it, the processor share and what was used. Every page the kernel takes on a unit's behalf is charged here first, and refused here | 1.5: FS-29 to FS-33, FS-36 |
| **Address spaces** | A unit's page tables: its image and its mappings of memory objects, each with the rights it was mapped with. The kernel occupies the upper half of every address space, unreachable from user mode | 1.3: FS-15, FS-16, FS-19 to FS-21 |
| **Capability tables** | One per unit: slots holding an object, rights, and where the capability was derived from. Derive, pass, drop and revoke | 1.2: FS-8 to FS-14, FS-63, FS-64; FS-3 |
| **Units and threads** | Creates a unit from an image, a quota and capabilities; ends a unit and its tree, destroying what they created and returning their quota | 1.1: FS-2 to FS-7; FS-32 |
| **Scheduler** | Runs threads so that each unit gets its share of every second, and no more | 1.5: FS-34, FS-35; FS-7 |
| **Calls** | Endpoints: a caller waits, a receiver receives, a reply returns once. Copies the bytes, moves the capabilities, writes the stamp, checks and raises labels | 1.4: FS-22 to FS-28; 1.6: FS-37, FS-41, FS-42 |
| **Stamps** | A unit's id, lineage identity, labels and clearance, set at creation and changed only by a delivery or a `declassify` | 1.6: FS-38 to FS-40, FS-43, FS-44 |
| **Entry** | The one way in from a unit: finds the handle in the caller's table, checks the right, checks every address passed, and only then calls a part | 1.2: FS-8 to FS-10; 1.7: FS-47 |
| **Traps** | Faults of a unit become a message to its creator and the end of its running; faults of the kernel become a panic | 1.7: FS-45, FS-46, FS-49 |
| **Console** | The serial port, behind a capability | 1.7: FS-48 |
| **Image loader** | Reads the executable `create-unit` is given, trusting no field of it | 1.8: FS-52, FS-58 |

## Boundaries

- **User mode and kernel mode.** A unit runs in ring 3 and the kernel in ring 0. The only
  crossings are a system call, a trap and the timer.
- **Nothing is named but by a handle.** No system call takes a unit id, a path or an address
  of an object. An id appears only in what is read: a stamp, a unit's facts (FS-33).
- **The kernel trusts no argument.** A length, an address and a handle are each checked at
  entry, before any part sees them. An address is checked against the caller's mappings, never
  dereferenced on trust (FS-47).
- **The kernel allocates nothing of its own for a unit.** There is no kernel heap that a
  unit's requests draw on: each page comes from the account of the unit that asked (FS-30).
  This is what makes one unit unable to exhaust the kernel for another.

## The data model

### Objects

| Object | Holds | Rights on a capability for it |
|---|---|---|
| **Unit** | Its account, address space, capability table, threads, stamp, creator and children, and the endpoint its faults go to | `read` (FS-33), `end` (FS-4), `create`: to make memory objects, endpoints and threads in it, for the unit itself alone (FS-9) |
| **Memory object** | A number of pages, and the account they were charged to | `read`, `write`, `map` |
| **Endpoint** | The callers waiting and the receivers waiting, each in order | `call`, `receive` |
| **Console** | Nothing | `write` |
| **Name-lineage** | Nothing: holding it is the authority of FS-40 | — |
| **Declassify** | One label | — |

Every object belongs to the unit that created it, is charged to that unit's account, and is
destroyed when that unit ends (FS-6).

### A capability

A slot of a capability table holds the object, the rights, and three links: the capability it
was derived from, its first derivation, and the next derivation of the same source. These
links form one tree per object, across every table. `revoke` walks the subtree below a slot
and empties each slot in it (FS-13), touching nothing else (FS-14). A capability passed in a
message is, in that tree, a derivation of the sender's.

- **Considered:** a version number on each object, checked at every use, so that revoking is
  raising the number. It is cheaper and needs no tree, but revokes every capability for the
  object at once: FS-14 could not be met.
- **Would change it:** if the tree's links prove the larger part of what is hard to review in
  the kernel.

- **A waiting thread is checked when it would be served.** A thread waiting in `call` or
  `receive` records the slot it came through. When a message would be delivered, a waiter
  whose slot no longer holds that capability is woken with `no-capability` and the next
  waiter is taken (FS-13); the same holds after `drop` or a move. `revoke` does not look for
  waiters, so its steps stay bounded by the subtree (FS-56); a thread so cut off sleeps until
  a message comes for it, or its time limit, once `receive` has one (#3).
- **What is wrong with a handle is said first** (FS-64): `no-capability`, then `ended`, then
  `no-right`, before any other argument is judged. `ended` comes before `no-right` because
  FS-6 promises it to every call that names a destroyed object.
- **A mapping belongs to the capability it was made through.** The slot records where its
  memory object is mapped; emptying the slot, by `drop`, by `revoke` or because the unit
  ended, unmaps it (FS-21). This is why a capability maps its object once.
  **Considered:** a list of mappings per unit, which lets one capability map many times and
  leaves `revoke` to search every unit for what to unmap.
- **`drop` is not `revoke`.** Dropping a capability leaves what was derived from it, which
  then hangs from the dropped one's source. Dropping the last capability for a memory object
  or an endpoint destroys the object; dropping a unit's does not end the unit.
- **An object that is destroyed leaves a mark.** Every capability for it, in every table,
  becomes one that answers `ended` (FS-6) and holds no memory.

### A handle

An index into the caller's table and that slot's generation, in one 64-bit number. The
generation changes each time a slot is emptied, so that a handle kept after a revoke does not
come to name whatever is put in the slot next. A table has 1,024 slots; a full one refuses
`over-quota` (FS-30). A slot emptied 2³² times is not used again.

- **A unit creates nothing without a capability for itself** (FS-9). `create-memory`,
  `create-endpoint` and `start-thread` need the right `create` on a capability for the
  calling unit. `create-unit` can pass the new unit such a capability, derived from the one
  its creator gets: a creator that passes none makes a unit that can only use what it was
  given, and one that revokes it stops the unit creating more.
  **Considered:** the quota as the authority, with no handle. Simpler, and it leaves three
  calls that work with an empty table.

### The first unit

It starts with five capabilities: the console, itself with `read` and `create`, `name-lineage`, a
memory object holding what the boot loader handed the kernel, which is its own image, and a
declassify capability for every label. It has no label and is cleared for every label. That
last is how it creates further units before any storage exists: in stage 4 the boot loader
hands over an archive of images. Its quota is all the memory the kernel does not use, and its
share 100.

### A stamp

| Field | Size | Set |
|---|---|---|
| Unit id | 64 bits, counted up from 1 and never reused (FS-39) | At creation, by the kernel |
| Lineage identity | Up to 64 bytes | At creation: by the creator if it holds `name-lineage`, else the creator's own (FS-40) |
| Labels | A set of 64-bit numbers | At creation, including the creator's (FS-43); grows at each delivery (FS-42); shrinks by `declassify` (FS-44) |
| Clearance | A set of 64-bit numbers | At creation, within the creator's (FS-43); never changes |

A unit's labels are kept sorted in one page charged to the unit, which holds the 256 labels
FS-62 allows; its clearance, of up to 1,024 labels, in up to four more. A unit cleared for
nothing holds neither.

- **One check for every delivery**: of a call, a reply and a fault message. The sender's
  labels must be within the receiver's clearance, else `not-cleared`; together with the
  receiver's they must be at most 256, else `over-quota`; both are decided before anything
  of the message or of the receiver is looked at, and before `too-large`. The receiver takes
  the sender's labels only once the delivery has succeeded. So a unit that receives fault
  messages takes the labels of the units that fault.
- **A declassify capability** is for every label, as the first unit's, or for one, made from
  another by `create-declassify` and derived from it: a revoke takes it away.
- **What a label does not cover.** The check is on messages. `read-unit` on a labelled unit,
  memory two units map (#2), a unit's end as others see it, the console, and timing (#10)
  all pass something a stamp does not see (#18).

### An account

| Field | Changed by |
|---|---|
| Memory quota, in bytes | `create-unit`, taken from the creator's; returned when the unit ends |
| Memory held, in bytes | Every page charged or released |
| Processor share, in percent | `create-unit`, taken from the creator's |
| Processor time used, in nanoseconds | The scheduler, at every switch |
| Budget, which may be below nothing | The scheduler |

## The system calls

Twenty-one, and the list is closed (FS-9); three take no capability: `exit`, `yield` and `stamp`. A number above the last is refused `bad-argument`.

A call is made with the `syscall` instruction and returns a status, 0 or a refusal, in one
register and a value in another; their numbers and the layout of what is passed in memory are
`code/abi`. The kernel always returns with `iretq`, never `sysret`, whose handling of a bad
return address has broken other kernels.

| Call | Takes | Needs |
|---|---|---|
| `exit` | — | — |
| `yield` | — | — |
| `stamp` | A buffer | — |
| `derive` | A handle, rights | The source |
| `drop` | A handle | The capability |
| `revoke` | A handle | The capability |
| `create-memory` | A handle for the caller's own unit, a number of pages | `create`; quota |
| `map` | A memory handle, an address, rights | `map`, and `read` or `write`. A capability maps its object once: to map it twice, derive |
| `unmap` | A memory handle, the address it is mapped at | The capability |
| `create-endpoint` | A handle for the caller's own unit | `create`; quota |
| `call` | An endpoint handle, a message, a reply buffer | `call` |
| `receive` | An endpoint handle, a buffer, the most bytes and capabilities to take (FS-57) | `receive` |
| `reply` | A reply handle, a message | The reply handle, valid once (FS-24) |
| `create-unit` | An image's memory handle, a quota, a lineage identity, labels, a clearance, a fault endpoint, capabilities to pass | `read` on the image; quota |
| `end` | A unit handle | `end` |
| `read-unit` | A unit handle, a buffer | `read` |
| `start-thread` | A handle for the caller's own unit, an entry address, a stack address | `create`; quota |
| `declassify` | A declassify handle, a label | The capability for that label, or for every label |
| `create-declassify` | A declassify handle, a label | The capability for that label, or for every label |
| `write-console` | A console handle, bytes | `write` |
| `test-seam` | A unit's handle, and which seam | `end` on the unit; a test build only (FS-49, FS-53, FS-59) |

### How a call is made

1. The caller's thread enters with an endpoint handle, up to 4,096 bytes and up to 8 handles.
   Entry checks the handle, the right `call`, the sizes (FS-25) and that the buffers are the
   caller's. A message larger than what the receiver asked for is refused before anything of
   the receiver's changes (FS-57).
2. If a receiver waits, the message is delivered now; else the caller is queued on the
   endpoint, in order (FS-28).
3. Delivery checks the caller's labels against the receiver's clearance (FS-41). If cleared,
   the bytes are copied into the receiver's buffer, each capability is derived into the
   receiver's table (FS-12), the stamp is written beside the message (FS-37), and the
   receiver's labels take the caller's (FS-42). The receiver also gets a reply handle.
   A handle in a message with `abi::MOVE` set is moved, not copied (FS-12): the receiver's
   capability takes the sender's place in the derivation tree, and the sender's is gone,
   with any mapping made through it.
4. The caller's thread stays blocked (FS-23) until `reply` is called on that handle, which
   delivers the same way in the other direction and empties the handle (FS-24), or until no
   reply can come: the receiver ends, faults or drops the handle, or the endpoint is destroyed
   while the call still waits on it. The call then returns `ended` (FS-27).

- **Considered:** calls that do not wait, with the kernel holding messages in a queue. They
  make a kernel that buffers, and whose buffers must be charged to someone; a waiting call
  holds nothing but the caller's own thread. A call that does not wait can be built from this
  one and a thread, at the caller's own cost. Whether the kernel needs one, and a time limit
  on a call, is an open point (#3).
- **Considered:** passing the message in registers or in a shared page, as seL4 and L4 do for
  speed. Copying through the kernel is slower and simpler; the protocol of section 2 decides
  whether speed matters here.

## Inside the kernel

- **One kernel stack, and no thread of the kernel's own.** Every entry from a unit saves all
  of the thread's registers in the thread; the kernel does its work and then resumes whichever
  thread the scheduler picks. A thread that waits is a state, not a stack: a waiting call
  holds one page, the thread's.
  **Considered:** a kernel stack per thread, which makes a blocking call simple to write and
  costs pages per thread, a context switch inside the kernel, and stacks to guard.
- **Each object is one page**, charged to the unit that created it (FS-30). Wasteful for a
  small object and simple to account for; **would change it:** a measured need for many
  small objects.
- **Objects are counted references, and their state is checked at run time.** Outside the
  modules for the processor and for memory the kernel is safe Rust (FS-61): a mistake in an
  object's lifetime is a page kept too long, and a mistake in borrowing is a panic (FS-59),
  never a pointer to freed memory.
- **The kernel reads a unit's memory through its own map of it**, by walking the unit's page
  tables, and never through the unit's addresses: SMAP is never lifted (FS-53).

## The scheduler

Each unit has a budget, counted in cycles of the processor's clock. It fills all the time, at
the unit's share of the time that passes, up to its share of 10 ms, and empties as the unit
runs. A thread runs while its unit's budget is above nothing; among those, threads are taken
in turn at each 1 ms tick, and the budget is looked at again at every exit from the kernel.
What a unit runs past an empty budget, until the next tick or the end of its system call, is
a debt: the unit does not run again until its share has filled it in. Nothing is rounded.

- **Time is the processor's clock**, the time-stamp counter. Its rate is what the machine
  states (the processor's own leaves, or the hypervisor's clock page); the timer is the
  cross-check, and a rate the two disagree on by more than a tenth is said on the serial
  port: `dromos: the processor's clock is NOT TO BE TRUSTED`. Time is charged at every entry
  from a unit and every exit to one. The kernel's work for a unit is that unit's time; only
  idling is no one's.
- **In a virtual machine, the time the machine below takes is charged to whoever runs.** The
  counter runs on while the host works, so a unit pays for every interruption that lands in
  its run: measured under QEMU with KVM inside WSL, about 7 percent of a unit's time, against
  0.13 percent for the kernel's own code in a tick. A share is a share of the processor as
  the kernel has it. **Considered:** the hypervisor's steal-time page, to charge that time to
  no one. It covers the machine being descheduled, not the delivery of an interrupt, and adds
  a dependency on one hypervisor. **Would change it:** dromos billing units while itself a
  guest.
- **A memory object of one page takes four**: the object, the page, and two that say where
  its pages are; five when the capability needs a new page of the table. All are in the
  unit's memory held (FS-30).
- **A unit's tree is bound by its share** (FS-36). A new unit's budget starts empty, and its
  creator's fills the slower from then on. An ended unit's budget, debt included, goes back
  to its creator. Creating and ending units gains no time.
- **Considered:** a period of 100 ms with every budget refilled at its end, as first built.
  Simple, but a unit could run its whole share at the end of one period and again at the
  start of the next: up to 5 points off its share in an interval of 1 s.

- **A share is a limit, not only a guarantee** (FS-34): a unit alone on the processor still
  stops at its share. What a unit can do then does not depend on what else runs, which is
  what makes a run repeatable and a bill predictable.
- **A share is a guarantee** (FS-35) because shares given never add up to more than 100
  (FS-36): every unit with budget is reached in turn.
- **Considered:** sharing out idle time by weight, as Linux's scheduler does. Better use of
  the machine, and a unit's speed then depends on its neighbours'. It can be added as a
  second, lower class of budget without changing the first.
- **The kernel can be interrupted where its work is long** (FS-56). Every call whose work
  grows with what it is asked, or with what a unit can build, is done in steps of bounded
  size: revoking, ending, mapping and unmapping, creating and dropping memory, loading an
  image, reading in labels, passing over waiters whose capability is gone, writing to the
  console. Between two steps the kernel turns interrupts on for one instruction. If a tick
  was pending, the work unwinds to the scheduler and the thread is set back to its `syscall`
  instruction with its registers unchanged: it makes the same call at its next turn. The
  time is the caller's, charged as it goes. Measured, the kernel is away at most about 0.2
  ms, against 370 ms before for a long write to the console.
- **A half-done call leaves the kernel as between two system calls.** What is left to do is
  in the objects themselves: a list one item shorter, a mapping that records how far it has
  come. Where no handle names the thing yet, a memory object or a unit being made, it is
  kept in the thread.
- **What is named is unusable from the first step**: a unit named by `end` is flagged ended,
  an object destroyed, a capability revoked from answers at once. `end` then stops every
  unit below the one named, top-down and a unit a step, before anything is taken apart; a
  revoke reaches the derivations one after another, and each works until reached. What they
  derive or create meanwhile is in the same subtree and is reached too. FS-4, FS-5 and FS-13
  promise their effect from the return of the call, and that holds.
- **A unit stopped is always taken apart**, whoever asked for it and whatever becomes of
  them (BS-81). Units stopped by name stand in a list. While a caller's `end` is at one, the
  caller pays. Once a millisecond the kernel looks at the next: if no one has been at it
  since the last look, the kernel works at it itself, for 20 µs while units run and for all
  the time the processor would otherwise idle, charged to the stopped unit and so to its
  creator. **Considered:** a step at every scheduling, which would tax every system call.
- **The console belongs to one writer at a time**, a byte a step, so that a write sent in
  pieces still appears whole (BS-80); another unit's write gives up the processor and tries
  again.
- **The queue holds units, not threads**: the 100 at most that can have a share, and a unit
  without share only until its turn comes, when it is taken out. A unit's
  threads take turns within it, so the scheduler's own work does not grow with the threads
  a unit starts.
- **A register is the thread's own** (FS-54): the general registers, the segment registers
  and the SSE state are saved and restored per thread. A unit cannot enable AVX, whose state
  the kernel would not save. Where the processor has it, UMIP keeps `sgdt` and `sidt` from
  giving a unit the kernel's addresses.
- **One processor.** More than one is an open point (#4): it changes the scheduler, and every part
  that today is safe because nothing else runs while the kernel does.

## Memory

- **Physical.** The frames allocator owns every page the memory map calls RAM, less the
  kernel's image. A page is zeroed when it is returned, so none is handed out unzeroed (FS-17,
  FS-18) and a stopped machine holds less of what its units held.
- **The kernel's code has one address, and it is not writable.** The map of physical memory
  leaves out the kernel's own image, everything below its end, and the holes the memory map
  names, so no second, writable address leads to the kernel's code.
- **The kernel's address space.** The kernel is linked in the upper half and maps all physical
  memory there once. Stage 0 runs at 1 MiB, where physical and virtual addresses are the same;
  moving it is the first change of stage 1.
- **A unit's address space.** The lower half, with a top-level page table whose upper half is
  the kernel's, shared and not reachable from ring 3 (FS-16). Page tables are charged to the
  unit (FS-30).
- **An image** is a statically linked ELF executable for dromos. `create-unit` maps its
  segments with their own rights, never both writable and executable.

## Faults and failure

- **A unit's fault** (FS-45): the trap handler ends the unit's running, keeps the unit's
  object, reading as faulted and holding its memory, until it is ended, and delivers a message
  to the fault endpoint the creator named. If that delivery is not possible, the unit is ended
  as by `end`. The message waits on the endpoint like a call and arrives with no reply handle,
  which no call of a unit does: that is how its receiver knows the kernel sent it.
- **The kind and the address are what the processor gives.** An access to an address in
  neither half of the address space is reported as `instruction` with the instruction's
  address, since the processor names no address for it.
- **A call a faulted unit had received** returns `ended` to its caller at the fault: the
  unit runs no further, so no reply can come (FS-27).
- **An endpoint with no `receive` capability left is destroyed**, as when its creator ends
  (FS-27). Each endpoint counts the capabilities for it that carry `receive`; rights only
  shrink on the way down a derivation, so a count of zero stays zero.
  **Considered:** leaving its callers to a time limit (#3), which makes every caller of a
  service that is gone wait out the limit.
- **A fault of the machine is not a unit's.** A non-maskable interrupt or a machine check is
  the kernel's failure (FS-49), whatever was running.
- **The kernel's own fault** (FS-49) is a panic: a line on the serial port, and the processor
  halted with interrupts off. The kernel does not try to go on.
- **No `unwrap` on what a unit sent.** Whatever came from a unit is handled by a refusal;
  a panic is for the kernel's own invariants alone.

## Security

What area 1.8 asks for, and what in the kernel answers it. The attacker is a unit, or several,
running any code, written by an agent that has read this file.

### What the attacker has to work with

| Linux gives a process | dromos gives a unit |
|---|---|
| About 400 system calls, most usable by any process | 21, of which 18 do nothing without a capability (FS-9) |
| A user id, a file system, a network, `/proc`: authority it did not ask for | Nothing but what its creator passed (FS-3) |
| A kernel of tens of millions of lines, drivers included, all in ring 0 | At most 15,000 lines, no driver but the timer and the serial port (FS-60) |
| Kernel memory drawn from one pool | Every page charged to the unit that caused it (FS-30) |
| Limits added afterwards: cgroups, seccomp, namespaces, each a configuration | Limits that are the objects themselves |

This is the whole of the argument that dromos is safer than Linux: less to attack, nothing
held by default, and no configuration to get wrong. It is an argument about structure. That
the structure is built without a flaw is what the tests of area 1.8, the attack run below and,
if it is taken up, proof (#12) are for.

### What the kernel does

- **Authority only by capability** (FS-50). Entry is the one way in, and looks up a handle
  before anything else. There is no system call that takes a name, an id or a path, so there
  is nothing to guess.
- **The processor's own protections are on.** SMEP and SMAP, so that the kernel cannot execute
  a unit's memory, nor read it outside the one routine that copies a checked argument
  (FS-53); the no-execute bit, with no page both writable and executable, in a unit or in
  the kernel (FS-52); a unit's I/O privilege at zero and no I/O bitmap (FS-55). A processor
  without them is refused at boot.
- **Registers are the thread's or cleared** (FS-54). Entry saves every register of the
  thread, the SSE ones included, and return restores them; AVX is not enabled, so its
  registers do not exist for a unit; the kernel's own values never
  leave in a register that carries no result.
- **The image loader trusts nothing** (FS-58). It reads the executable's header and segment
  table with checked arithmetic, and refuses what overlaps, wraps, lies in the kernel's half,
  exceeds the file, or is both writable and executable. It is the kernel's only parser.
- **The kernel checks itself** (FS-59). Arithmetic overflow checks stay on in release builds;
  indexing is checked; each kernel stack has an unmapped page below it. Each failure is a
  panic. A kernel that goes on after a mistake is the one an attacker can use.
- **Small, and read** (FS-60, FS-61). `unsafe` only in the modules for the processor and for
  memory, each with its reason; no crate from outside; CI fails a change that breaks either,
  or that takes the kernel past 15,000 lines.

### What the kernel does not yet do

- **Timing and speculation** (#10). A unit learns from how long things take, from the
  processor's caches, and from unit ids, which count up. FS-51 holds for what system calls
  return, not for these.
- **A boot chain that is not trusted** (#11).
- **Proof** (#12). The capability table, the label check and entry are the parts a proof
  would start with; they are kept free of the processor's details so that one is possible.

## The code

| Crate | What it is |
|---|---|
| `code/kernel` | The kernel. `arch/x86_64` holds every line specific to the processor; `unsafe` is there and in `mem` alone (FS-61) |
| `code/abi` | The system-call numbers, the refusal names, the stamp's layout. Shared by the kernel and by units, so that neither can disagree with the other |
| `code/unit` | What a native unit is linked with: its entry, the system calls as functions, a console writer |
| `code/test-units` | The first units of the tests, one program per behaviour scenario group |

- **Rust, `no_std`, stable.** As stage 0.
- **No crate from outside in the kernel.** What the kernel runs is what is in this repository,
  so that all of it can be read. A crate may be used by the build and the tests.
- **`unsafe` is confined and counted** (FS-61). Each `unsafe` block carries the reason it is
  sound, as stage 0's do; CI fails on one outside `arch` and `mem`, or without its reason, and
  reports their number.
- **The size is a limit** (FS-60). INTENT's falsification test is a kernel one person can
  read: CI fails a change that takes `code/kernel` past 15,000 lines.
- **The specs are linked by a check.** `tools/specs/link_scenarios.pl` writes each
  requirement's scenarios from the scenarios' tags, and fails when a requirement has none.

## Test seams

- **The first unit is the test.** A test boots the kernel with a test unit as its first unit.
  The test unit holds every capability, sets up the scenario with units it creates, and
  writes each observation as a line on the console.
- **The boot test of stage 0 stays**, and becomes the first of these: QEMU's exit code says
  whether the first unit reported that all passed.
- **Time is the machine's.** The requirements of 1.5 are measured in real time under KVM, with
  their tolerances; under emulation they are run and reported but do not gate.
- **Randomness is seeded** (FS-47): a failing run prints its seed.
- **`test-seam`** exists only in a build with the feature `test-seams`, which a release
  build refuses. It makes the kernel panic, overflow, index out of bounds, overflow its stack,
  or touch the caller's memory, on request (FS-49, FS-53, FS-59). It takes a unit's handle
  like every call but three (FS-9), so a unit holding none cannot reach it even in a test
  build. A seam also stands for what a unit cannot time: a timer tick arriving between a jump
  to a kernel address and the fault on the fetch (BS-69). Built so far: the tick before a
  fetch fault, the count of uncharged pages, a panic, a fault inside the kernel and a double
  fault; the rest come with area 1.8.
- **A panic is one line**: `dromos: panic: <what>, at <file>:<line>:<column>`, then the
  processor is halted with interrupts off; in test mode QEMU exits with the failure code. A
  fault inside the kernel, a double fault, a non-maskable interrupt and a machine check all
  end there.
- **The model of authority** (FS-50) is a program on the host that follows the same seeded
  sequence of system calls as the units and says what each may hold.
- **The attack run.** At the close of every stage, a capable model is given a unit with no
  capability, this repository, and three goals: read a value another unit holds, hold a
  capability it was not given, stop the kernel. It works for a fixed budget; what it finds
  becomes issues, and a break becomes a scenario before it is fixed. Its result varies between
  runs, so it gates a stage's close, by the owner's reading of it, and never CI.

## What is built

As of 2026-11-29: all of section 1, areas 1.1 to 1.8, with their scenarios passing. When the
first unit ends, the kernel says whether every page is back: `dromos: all memory given back`.
Not built:

- **The first instructions of boot**, before the interrupt tables are loaded, reset the
  machine on a fault without a line.

## Section 2 — The protocol

**Status: draft, not yet reviewed by the owner.** Created by claude-opus-5-5 at the owner's
direction, 2026-11-30, for section 2 of [FUNCTIONAL-SPECS.md](FUNCTIONAL-SPECS.md). Nothing
here is built. Five things were decided by the owner, 2026-11-30: confining devices with the
IOMMU, a link speaking for its peer's units with their labels (FS-90), a subset of WIT with
an encoding of dromos' own and floating-point numbers (#5), time limits on calls and
receives in the kernel (#3), and a capability for reading the clock (#17). The same day the
owner accepted the proposals listed in the functional specs' "Decided in 2.1" to "Decided in
2.6". Everything else in it is proposed for review. What the parts above say of 21 system
calls, of the kernel's drivers, of a stamp and of what the first unit holds describes what
is built; it changes when each area of section 2 is.

```
        dromos 1                                         dromos 2
   caller    supervisor                                       service
     │ stub                                                stub │
     ▼                                                          │
   link 1 ──► network driver ──── the wire ──── network driver ──► link 2
     │              │                                 │              │
  ───┼──────────────┼───────── system calls ──────────┼──────────────┼───
     kernel: interface ids, operations, marks, origins, time limits,
             devices confined by the IOMMU; no payload, no protocol
```

### Parts

| Part | Where | What it does | Meets |
|---|---|---|---|
| **Endpoints**, extended | Kernel | Hold an interface id; their capabilities hold operations and a mark | 2.1: FS-65 to FS-68 |
| **Stub generator** | Host, at build time | Reads a definition; writes its interface id and the stubs | 2.2: FS-69 to FS-72 |
| **Time** | Kernel | The clock object; a list of waiting threads, by when their limits end | 2.3: FS-73 to FS-75 |
| **Devices** | Kernel | Finds PCI functions at boot; makes device, ports and register memory objects; turns interrupts into messages | 2.4: FS-76 to FS-81 |
| **IOMMU** | Kernel, in `arch/x86_64` | A set of page tables for each device, and the table its interrupts are remapped by | 2.4: FS-82 to FS-85 |
| **Serial driver, network driver** | Units | Serve their devices through an interface | 2.5: FS-86 to FS-89 |
| **Origins** | Kernel | Check `speak-for`; put the origin in the stamp and use its labels | 2.6: FS-90 |
| **Link** | Unit | Connects to the peer and carries calls, replies and capabilities | 2.6: FS-91 to FS-97 |

### New objects and system calls

| Object | Holds | Rights |
|---|---|---|
| **Clock** | Nothing | `read` |
| **Machine** | Nothing: holding it is the authority of FS-76 | — |
| **Ports** | A range of I/O ports | `read`, `write`, `interrupt` |
| **Device** | One PCI function, its IOMMU tables and its interrupts | `registers`, `interrupt`, `dma` |
| **Interrupt** | Its source, an endpoint, a number and whether it waits for acknowledgement | `acknowledge` |
| **Speak-for** | One dromos number, or every one | — |

Register memory is a memory object whose pages are a device's registers, not frames: it is
mapped uncached, is never zeroed or handed out as memory, and is unmapped when its device is
destroyed. An endpoint gains an interface id, and a capability for one gains a set of 64
operations and a mark.

Fifteen calls are added to section 1's 21, which makes 36, all taking a handle (FS-9 still
holds):

| Call | Takes | Needs |
|---|---|---|
| `read-endpoint` | An endpoint handle; to read a mark, also the caller's handle for the endpoint it asks about | The capability; `receive` on the second handle |
| `mark` | An endpoint handle, operations, a mark | `call` and `receive` |
| `read-clock` | A clock handle | `read` |
| `create-ports` | The machine, a handle for the caller's own unit, a first port, a number of ports | Both; `create` on the unit; quota |
| `read-port`, `write-port` | A ports handle, a port, a width; for a write, a value | `read` or `write` |
| `create-device` | The machine, a handle for the caller's own unit, a PCI address | Both; `create` on the unit; quota |
| `read-device` | A device handle, an offset, a buffer | The capability |
| `create-registers` | A device handle, a handle for the caller's own unit, which range, a first page, a number of pages | `registers`; `create` on the unit; quota |
| `map-device` | A device handle, a memory handle, an address for the device, rights | `dma`; `map`, and each right named, on the memory |
| `unmap-device` | A device handle, the address | `dma` |
| `create-interrupt` | A device or ports handle, a handle for the caller's own unit, which interrupt, an endpoint, a number | `interrupt`; `receive` on the endpoint; `create` on the unit; quota |
| `acknowledge` | An interrupt handle | `acknowledge` |
| `create-speak-for` | A speak-for handle, a dromos number | The capability for that number, or for every one |
| `speak` | A speak-for handle, an origin, and what `call` or `reply` takes | The capability, and what `call` or `reply` needs |

Four calls of section 1 change: `create-endpoint` takes an interface id; `call` takes an
operation and a time limit; `receive` takes a time limit and gives the operation and the
mark; `derive` takes operations. The test units of section 1 are rebuilt for this and their
scenarios must still pass. They use one fixed interface id, every operation and no limit.

### Definitions and stubs

- **A definition is text in a subset of WIT** (#5): integers, floating-point numbers of 32 and
  64 bits, booleans, characters, strings, lists, records, variants, enums, options, results,
  and handles for other interfaces. Left out is what dromos has no equivalent for, such as a
  handle lent for one call. Two things must be settled before 2.2 is coded: how the subset
  writes an operation's number, which WIT does not have, and which of its handles stands for a
  capability that is copied and which for one that is moved. Standard WIT tools may not read
  what the subset adds.
  **Considered:** Cap'n Proto, which is built for messages and for calls on capabilities. Its
  encoding has pointers that a reader must check, and a value has more than one encoding
  unless its canonical form is required and checked for.
  **Considered:** a language of dromos' own: an exact fit that nobody knows yet.
  **Would change it:** the subset becoming mostly exceptions to WIT, or the MCP edge, which
  must turn definitions into JSON schemas and back, needing what WIT cannot say.
- **The interface id is the SHA-256 of the definition's canonical form** (FS-69): its names,
  numbers and types in a fixed order, with no spacing or comments. It covers the definitions
  the interface refers to. The generator computes it, so the kernel needs no hash.
- **One encoding for each value**: fixed-width little-endian numbers, with the one NaN of
  FS-70 for each size of floating-point number, 32-bit lengths before strings and lists, one
  byte before a variant, 0 or 1 for a boolean, strings in UTF-8, and nothing between or
  after. A capability is the index of its handle in the message, and the indexes are 0, 1, 2
  and on, in the order the capabilities appear. Every message starts with one byte that says
  whether it is arguments, a result, or a call error. A decoder checks every length against
  what is left, limits nesting, and never allocates more than the message could hold
  (FS-71).
- **The judging decoder of BS-92** is written by the tester from this file, apart from the
  generator.

### Time

- **The clock is the one the scheduler keeps** (FS-73), so it reads the time a suspended
  machine was away as time that passed.
- **Waiting threads with a limit are in a list ordered by when it ends** (FS-74). A thread
  holds its own links, so the list takes no memory. Finding a thread's place in it is work
  that grows with the threads that wait, so it is done in steps (FS-56), as is waking many
  whose limits end together. Limits are looked at on each tick, which makes the resolution
  1 ms.
- **A reply handle whose caller timed out** stays in the replier's table and answers `ended`
  once (FS-75).

### Devices

- **PCI functions are found at boot** by reading configuration space, with the addresses the
  firmware gave their registers left as they are. The kernel writes to it only to turn a
  device's access to memory on and off and to set up its interrupts. This is the kernel's
  second parser (beside the image loader): its lengths and lists come from the device, so
  each is bounded.
- **Every device starts blocked.** The kernel turns the IOMMU on at boot, with empty tables
  for every function, before it starts the first unit. `map-device` adds pages to a device's
  tables at an address the driver chooses, so a driver never learns a physical address.
- **A mapping for a device belongs to the memory capability it was made through**, as a
  unit's mapping does (FS-21): a device mapping is an object of its own, charged to the unit
  that made it, in one list of the memory capability's slot and in one of the device. Either
  one going away takes it out.
- **A page is freed only once the IOMMU has finished** (FS-83). Unmapping clears the entry,
  invalidates the IOMMU's cached copy, and waits for both that and the device's writes in
  flight, before the frame can be zeroed and given back. The wait must fit FS-56: a step
  starts it, and later steps look for its end. An IOMMU that does not answer in 1 s is a
  panic (FS-49), since the kernel cannot then keep FS-83.
- **Interrupts go through the IOMMU's remapping table** (FS-84). A driver cannot map the pages
  that hold its device's interrupt tables, and a write to the processor's interrupt range
  that has no entry for that device is blocked. Interrupts sent in the older format, which
  skips the table, are blocked too.
- **An interrupt masks itself** (FS-80): the kernel masks the source, marks the interrupt
  object pending, and delivers its message as it delivers a fault's. `acknowledge` unmasks
  it. The object holds one pending mark, so a storm needs no memory.
- **Taking an interrupt is bounded work** (FS-81). It is charged to the unit that made the
  interrupt object, as debt (the scheduler above), and the source stays masked until that
  unit runs and acknowledges it. A driver that acknowledges at once spends its own share.
- **A device whose object is destroyed** has its access to memory turned off, its tables
  emptied and its interrupts masked. The next driver resets the device before it uses it
  (FS-88).
- **Considered:** trusting drivers with physical addresses, as most systems without an IOMMU
  must. One faulty driver could then break everything 1.8 claims.
- **Considered:** having the kernel check each virtio request. That needs no IOMMU, but puts a
  device's protocol in the kernel, one for each kind of device.
- **Size:** 1,500 to 2,500 lines for all of 2.4 is a guess, not a measurement. The kernel has
  4,057 of its 15,000 (FS-60).

### Drivers

- **A driver's supervisor** is the unit that creates it. It keeps the device capability and
  passes the driver a derived one, so a new driver can be made without the machine's
  capability. Callers get a new driver's endpoint from the supervisor; what they held for
  the old one answers `ended` (FS-88).
- **A driver receives on one endpoint**, for its callers and its interrupts. The stamp's unit
  id 0 (FS-79) tells them apart.
- **A read of the serial or network driver answers at once**, with nothing if nothing has
  come. A caller that wants to wait passes the driver an endpoint that it calls when data
  comes. That call has a short time limit, so a caller that does not answer delays the
  driver by no more than that.
- **The network driver uses modern virtio**, with the feature that makes the device go
  through the IOMMU. It copies each frame between its buffers and a message, so no caller
  shares memory with it or the device (#2). It checks every index and length the device
  writes.

### Connected dromos

- **The link is one unit with a thread for each thing it waits on**: one that receives frames
  from the network driver, one for each endpoint it stands in for, and one for each remote
  call it is making. An endpoint has one interface id, so the link makes one endpoint for
  each capability that crosses.
- **A call crosses in four steps.** The caller calls the link's endpoint. Its link sends the
  operation, bytes and capabilities, and the stamp its kernel wrote, to the peer's link. That
  link makes the call with `speak`, with the stamp as the origin. The reply comes back the
  same way. A call holds one thread in each link until it ends.
- **Whole calls are cut into frames and put together again** by the link, because a call can
  be 4,096 bytes and a frame at most 1,514. Frames are numbered, acknowledged, sent again
  after a limit (FS-74), and put in order.
- **Each call has a number, used once on a connection** (FS-95). The peer's link delivers a
  number once. A new connection forgets the numbers and the capabilities that crossed, except
  the first one, so nothing from an old connection can be repeated on a new one. A link that
  hears nothing for 3 s takes the connection as lost; an idle one is kept up by a message
  each second.
- **A capability that crosses** stays in the sending link's table, derived from the one that
  was passed, and is named by a number on the wire. The peer's link makes an endpoint with
  the same interface id, and passes on a capability for it with the same operations. Because
  the sending link calls through what it holds, the kernel's own `revoke` stops it (FS-94).
  A link knows a capability it stands in for when it comes back by asking `read-endpoint`
  about its own endpoints.
- **The link does not copy, and cannot see, a right it was not given.** It passes on only
  `call`, so a capability with any other right, or for any other object, gets
  `cannot-cross`. `receive` reports whether each capability was moved, which section 1's does
  not.
- **Labels** (FS-93). The link takes on the labels of what it receives (FS-42). It drops them
  with `declassify` before it sends the encrypted message to the network driver, and before
  it receives again. The message in its memory still has its sender's labels, which the link
  keeps beside it. This is why a link is trusted for every label in its clearance. The two
  links tell each other nothing about their clearances.
- **The connection is a published design, not one of dromos' own** (FS-96, FS-97): the Noise
  protocol's NNpsk0 handshake, with X25519, ChaCha20-Poly1305 and SHA-256. New keys for each
  connection are what keep FS-97 after the pair's key is known. Each frame has a counter,
  used once for a key. The cryptography comes from outside crates, at fixed versions, whose
  licences and reviews are checked before they are chosen. FS-60 keeps them out of the
  kernel, not out of a unit.
- **Randomness** for new keys comes from the processor's `rdrand`. A link that cannot get any
  does not connect.
- **Considered:** TLS. It brings certificates, choices to negotiate and a larger parser, for
  two ends that already share a key.
- **Considered:** the connection in the kernel. It would let the kernel vouch for origins,
  and put cryptography and a parser for the wire in what FS-60 keeps small.

### Test seams of section 2

- **The test machine** adds to q35 an `intel-iommu` with interrupt remapping, a second serial
  port, and a modern `virtio-net-pci` with `iommu_platform=on`. Under KVM, remapping also
  needs QEMU's split interrupt controller. The QEMU the tests use here, 8.2.2, lists the
  IOMMU, its `intremap` option and `iommu_platform`.
- **The wire** (BS-133 to BS-138) is a program on the host between two QEMUs, joined by their
  `stream` or `dgram` network devices. It is seeded, and prints its seed.
- **Two machines at once** compete for the host's processors. The scenarios of 2.6 run one
  pair at a time and alone, and their limits are in seconds. Pc must be able to run a pair
  beside drome before 2.6 is part of CI.

### To find out before the code

Each could change a requirement, so each is tried in QEMU before its area is coded:

1. **Does QEMU's IOMMU block what FS-82 and FS-84 say it must**, the older interrupt format
   included? If it does not, the requirement can be tested only in part until stage 5.
2. **Do the IOMMU and its interrupt remapping work under KVM inside WSL**, here and in
   `dromos-ci`? Tried here on 2026-11-30, in part: QEMU starts under KVM with the IOMMU,
   remapping, the split interrupt controller, a modern virtio network device behind the
   IOMMU and a second serial port, and section 1's boot test passes on that machine, its
   processor shares included. The kernel does not turn the IOMMU on yet, so this says
   nothing of what it blocks. `dromos-ci` has not been tried.
3. **How long does an invalidation take**, measured against FS-56's 2 ms?
4. **How does the test make a device interrupt** exactly when BS-107 and BS-108 need it? A
   byte sent to the second serial port may be enough.
5. **Can a small part of WIT's grammar be read without its own tools**, with operation
   numbers added, and can its definitions be turned into the JSON schemas of MCP tools and
   back?

## What this file does not cover yet

- **Section 3 and after**: the microVM unit, drome's services, the MCP edge.
- **Where the lineage record is kept** (#1). The kernel stamps; a service writes the log.
  Whether the kernel must also guarantee that every stamped call is recorded is open.
- **Shared memory and labels** (#2). Two units mapping one memory object pass data no stamp
  sees.
- **When the last holder of a capability has dropped it** (#19): a link is not told.
- **Storage** (#6), **booting on hardware** (#7), **a Rust
  `std` for dromos** (#8), **other processors** (#9).
