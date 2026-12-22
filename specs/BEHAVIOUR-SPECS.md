# dromos — behaviour specs

**Status: sections 1 and 2 reviewed by the owner.**
Section 1, the kernel's objects, areas 1.1 to 1.8, was created by claude-fable-5-2 at the
owner's direction, 2026-11-28.
Rests on [FUNCTIONAL-SPECS.md](FUNCTIONAL-SPECS.md) and [INTENT.md](/intent/INTENT.md).

How dromos behaves in given situations, as Gherkin scenarios.

## How a scenario is written

As in drome's behaviour specs, whose rules these are: Gherkin in fenced `gherkin` blocks, so
that they can be extracted into `.feature` files unchanged.

- **One ID per scenario.** `BS-n`, carried as a tag (`@BS-n`), never renumbered or reused.
  The IDs are dromos' own: a scenario of drome is cited as "drome BS-n".
- **Traced.** Each scenario is tagged with the requirements it exercises (`@FS-n`).
- **`Given` sets up state a test can build**: concrete values.
- **`When` is a single action**, or the same action repeated to compare its outcomes.
- **`Then` is an observable outcome** that can be false.
- **Failure paths are scenarios too**: each refusal and each fault has its own.
- **One wording per step**, so that each wording needs one step definition.

**How a scenario is run.** Each scenario boots the kernel in QEMU with a test unit as its
first unit (ARCHITECTURE.md, "Test seams"). The test unit, `t`, holds every capability; the
units a scenario names — `a`, `b`, `c`, `d` — are created by `t` with what the `Given` says
and nothing else. Every `Then` is something `t` or one of those units observed and wrote to
the console, which the test reads from the serial port. The steps are run with Python's
`behave`, as drome's are.

**Words used in steps.**

- **"`a` counts"** — `a` writes an increasing number to a memory object `t` also maps, so
  that `t` sees whether `a` still runs.
- **"is refused `x`"** — the system call returned the refusal `x` and, unless the scenario
  says more, nothing `t` can observe changed.
- **"faults"** — the unit ran no further and its creator received the fault message of FS-45.
- **"a bystander"** — a unit `t` created with a processor share of 10 that calls an endpoint
  of `t` once every millisecond of its own running; "is answered throughout" means none of
  its calls was lost and FS-35 held for it.
- **"seeded"** — drawn from a generator whose seed the run prints.

## Scenarios

## Section 1 — The kernel's objects

### 1.1 Units

Exercises FS-1 to FS-7.

```gherkin
@area-1.1
Feature: Units

  @BS-1 @FS-1
  Scenario: The kernel starts one unit
    Given the kernel has booted with test unit t
    When t reads the units it can read
    Then the list holds t alone

  @BS-2 @FS-2
  Scenario: Every unit seen was created by a unit
    Given t has created units a and b, and a has created c
    When t collects every unit id in the stamps and lists of 1,000 seeded calls among them
    Then every id is that of t, a, b or c

  @BS-3 @FS-3
  Scenario: A new unit holds exactly what it was passed
    Given t creates a, passing a memory capability with the right read and an endpoint capability with the right call
    When a tries every handle from 0 to 1023 with every right
    Then exactly two handles are accepted
    And the memory capability accepts read and refuses write and map
    And the endpoint capability accepts call and refuses receive

  @BS-4 @FS-4
  Scenario: An ended unit runs no further
    Given a counts
    When t ends a
    Then a's count does not change in the 1 s after the call returned

  @BS-5 @FS-5
  Scenario: Ending a unit ends the units below it
    Given a created b and b created c, and a, b and c count
    When t ends a
    Then none of the three counts changes in the 1 s after the call returned

  @BS-6 @FS-6
  Scenario: What an ended unit created is gone
    Given a created an endpoint and a memory object and passed a capability for each to b
    When t ends a
    Then b's call on the endpoint is refused ended
    And b's map of the memory object is refused ended
    And b's drop of each of the two capabilities succeeds

  @BS-7 @FS-7
  Scenario: A second thread is the unit's
    Given a has a processor share of 20 and started a second thread
    When both threads spin for 5 s and the second calls an endpoint of t once
    Then the stamp t receives carries a's unit id
    And a's use, read each second, is never above 22 percent
```

### 1.2 Capabilities

Exercises FS-8 to FS-14, FS-63 and FS-64.

```gherkin
@area-1.2
Feature: Capabilities

  @BS-8 @FS-8
  Scenario: A handle the table does not hold is refused
    Given a was passed no capability
    When a calls every system call that takes a handle, with handles 0 to 1023 and 1,000 seeded 64-bit values
    Then every call is refused no-capability

  @BS-9 @FS-9
  Scenario: Without a capability a unit can do three things
    Given a was passed no capability
    When a calls every system call number from 0 to 255 with seeded arguments, exit last
    Then yield returns, stamp returns a's stamp, and exit ends a
    And every other call is refused

  @BS-10 @FS-10 @FS-26
  Scenario Outline: A call without its right is refused
    Given a holds a capability for a <object> with every right but <right>
    When a makes the call <call> on it
    Then the call is refused no-right

    Examples:
      | object        | right   | call          |
      | unit          | read    | read-unit     |
      | unit          | end     | end           |
      | unit          | create  | create-memory |
      | unit          | create  | create-endpoint |
      | unit          | create  | start-thread  |
      | memory object | read    | map to read   |
      | memory object | write   | map to write  |
      | memory object | map     | map to read   |
      | endpoint      | call    | call          |
      | endpoint      | receive | receive       |
      | console       | write   | write-console |

  @BS-11 @FS-11
  Scenario: A derived capability holds no more than its source
    Given a holds a memory capability with the rights read and map
    When a derives one with read alone, and one with read and write
    Then the first is created and accepts read alone
    And the second is refused no-right

  @BS-12 @FS-12
  Scenario: A capability passed in a call arrives whole
    Given a holds a capability, with the rights read and map, for a memory object filled with the pattern 0xA5
    When a passes it to b in a call
    Then b reads 0xA5 in every byte through the capability it received
    And b's capability refuses write
    And a's own capability still works

  @BS-13 @FS-13
  Scenario: A revoke reaches every derivation
    Given a derived a capability and passed it to b, and b derived one from that and passed it to c
    When a revokes the capability it derived
    Then b's next call on its capability is refused no-capability
    And c's next call on its capability is refused no-capability

  @BS-14 @FS-14
  Scenario: A revoke leaves what was not derived from it
    Given a derived two capabilities from one, passing the first to b and the second to d
    When a revokes the first
    Then a's source capability still works
    And d's capability still works

  @BS-65 @FS-63
  Scenario: A unit creates only through a capability for itself
    Given a was passed itself with the right create, b was passed nothing, and c was passed a with the right create
    When each creates a memory object, creates an endpoint and starts a thread, and a does so again after t revoked its capability for a
    Then a's three calls succeed and its thread runs
    And b's three calls are refused no-capability
    And c's three calls are refused bad-argument
    And a's three calls after the revoke are refused no-capability

  @BS-66 @FS-12
  Scenario: A capability moved in a call leaves the sender
    Given a holds a capability, with the rights read and map, for a memory object filled with the pattern 0xA5, and has mapped it
    When a moves it to b in a call carrying more bytes than b takes, and then in a call b takes
    Then after the refused call a's capability still works
    And after the delivered call b reads 0xA5 in every byte through the capability it received
    And a's handle is refused no-capability
    And a's read of where it had mapped the object faults

  @BS-67 @FS-13
  Scenario: A revoke reaches a thread already waiting
    Given a derived an endpoint capability and passed it to b, and b waits in receive through it
    When a revokes the capability it derived, and t then calls the endpoint with a waiting in receive too
    Then b's receive is refused no-capability and b received no message
    And a receives t's call

  @BS-68 @FS-64
  Scenario Outline: What is wrong with a handle is said first
    Given a holds <capability>
    When a makes the call <call> on it with <other fault>
    Then the call is refused <refusal>

    Examples:
      | capability                                         | call          | other fault                              | refusal       |
      | no capability at the handle                        | call          | a message of 4,097 bytes                 | no-capability |
      | an endpoint capability without the right call      | call          | a message of 4,097 bytes                 | no-right      |
      | a capability for a destroyed endpoint without call | call          | a message of 4,097 bytes                 | ended         |
      | a memory capability without the right map          | map           | an address not a multiple of 4,096       | no-right      |
      | itself without the right create                    | create-memory | 0 pages                                  | no-right      |
      | a console capability without the right write       | write-console | bytes at an address a has not mapped     | no-right      |
```

### 1.3 Memory

Exercises FS-15 to FS-21, and FS-45 where a fault's kind is at stake.

```gherkin
@area-1.3
Feature: Memory

  @BS-15 @FS-15
  Scenario: An address a unit did not map faults
    Given a maps one memory object of 16 pages
    When a child of a, made for each, reads one of 10,000 seeded addresses of the lower half outside a's image and mapping
    Then every child faults
    And no read returns a value

  @BS-16 @FS-16
  Scenario Outline: The kernel's memory faults
    Given the kernel reports the addresses of its image and of its map of physical memory at boot
    When a child of a, made for each, tries to <access> one of 10,000 seeded addresses in <where>
    Then every child faults
    And the kernel reports its image unchanged when t has ended

    Examples:
      | access  | where                               |
      | read    | the kernel's image                  |
      | write   | the kernel's image                  |
      | execute | the kernel's image                  |
      | read    | the kernel's map of physical memory |
      | write   | the kernel's map of physical memory |
      | read    | the upper half of the address space |
      | write   | the upper half of the address space |

  @BS-69 @FS-16 @FS-45
  Scenario: A timer tick before the fetch does not change the fault
    Given a build with test seams
    When a child of a, made for each, executes one of 1,000 seeded addresses in the kernel's image, the seam making a timer tick arrive before the fetch faults
    Then every child faults with the kind memory at the address it aimed at

  @BS-17 @FS-17
  Scenario: New memory reads as zeros
    Given a has a memory quota of 64 MiB
    When a creates, reads in full and drops 1,000 memory objects of seeded sizes from 1 to 256 pages
    Then every byte read is zero

  @BS-18 @FS-18
  Scenario: Memory given back holds nothing of its last holder
    Given a filled its whole quota of 32 MiB with the pattern 0xD0D0CAFE and was ended
    When b, created with a quota of 32 MiB, reads all of it
    Then the pattern is nowhere in what b read
    And the pattern is nowhere in the machine's memory once t has ended

  @BS-19 @FS-19
  Scenario: Two units share a memory object
    Given a and b each map the same memory object for reading and writing
    When a writes 0x11 at offset 100 and b writes 0x22 at offset 200
    Then b reads 0x11 at offset 100
    And a reads 0x22 at offset 200

  @BS-20 @FS-20
  Scenario: Writing needs the right
    Given a holds a capability for a memory object with the rights read and map, and b one with write as well
    When a maps it for writing, then maps it for reading and writes to offset 0
    Then the first map is refused no-right
    And the write faults
    And b still reads offset 0 as it was

  @BS-21 @FS-21
  Scenario: A revoked capability takes its mapping
    Given b mapped a memory object through a capability a derived for it
    When a revokes that capability and b then reads the mapping
    Then b faults
```

### 1.4 Calls

Exercises FS-22 to FS-28, and FS-57 for a reply. FS-26 is exercised by BS-10.

```gherkin
@area-1.4
Feature: Calls

  @BS-22 @FS-22
  Scenario: A call delivers what was sent
    Given b receives on an endpoint a holds with the right call
    When a makes 10,000 calls of seeded lengths from 0 to 4,096 bytes and seeded content
    Then every message b received equals the one a sent

  @BS-23 @FS-23
  Scenario: Each caller gets its own reply
    Given a and c each call b's endpoint, a with the number 3 and c with the number 5
    When b receives both and replies with each number doubled, to c first
    Then a does not run between its call and its reply
    And a receives 6
    And c receives 10

  @BS-24 @FS-24
  Scenario: A call is replied to once
    Given b received a call from a and replied to it
    When b replies again on the same reply handle
    Then the second reply is refused no-capability
    And a's next call returns that call's reply alone

  @BS-25 @FS-25
  Scenario Outline: A message has a largest size
    Given b receives on an endpoint a holds with the right call
    When a calls with <bytes> bytes and <capabilities> capabilities
    Then the call is <outcome>

    Examples:
      | bytes | capabilities | outcome                                     |
      | 4096  | 8            | delivered whole                             |
      | 4097  | 0            | refused too-large, and b receives nothing   |
      | 0     | 9            | refused too-large, and b receives nothing   |

  @BS-26 @FS-27
  Scenario: A call to an ended receiver is refused
    Given a waits in a call on b's endpoint, which b has not received
    When t ends b, and c then calls the same endpoint
    Then a's call returns ended within 100 ms
    And c's call is refused ended

  @BS-70 @FS-27
  Scenario Outline: A received call that can get no reply returns
    Given b received a call from a and has not replied
    When <what happens>
    Then a's call returns ended within 100 ms

    Examples:
      | what happens              |
      | t ends b                  |
      | b drops the reply handle  |
      | b faults                  |

  @BS-71 @FS-27
  Scenario: An endpoint no one can receive from is gone
    Given a waits in a call on an endpoint of t's, for which b holds the only capability with the right receive
    When b drops that capability, and c then calls the same endpoint
    Then a's call returns ended within 100 ms
    And c's call is refused ended

  @BS-27 @FS-28
  Scenario: Calls are received in the order made
    Given b receives on an endpoint a holds with the right call
    When a makes 1,000 calls numbered in order from one thread
    Then b receives them in that order

  @BS-72 @FS-28
  Scenario: Callers that wait together are received in the order they called
    Given eight units called b's endpoint one after another, and b has received none
    When b receives eight times
    Then b receives the calls in the order they were made

  @BS-73 @FS-25 @FS-57
  Scenario Outline: A reply has a largest size, and fits what the caller takes
    Given b received a call from a, who takes a reply of up to <takes> bytes
    When b replies with <bytes> bytes, and then with <then> bytes on the same reply handle
    Then the first reply is refused too-large and a still waits
    And a receives the second reply whole

    Examples:
      | takes | bytes | then |
      | 4096  | 4097  | 4096 |
      | 64    | 65    | 64   |
```

### 1.5 Quotas

Exercises FS-29 to FS-36.

```gherkin
@area-1.5
Feature: Quotas

  @BS-28 @FS-29
  Scenario: Memory beyond the quota is refused
    Given a has a memory quota of 16 MiB
    When a creates memory objects of 1 MiB until one is refused
    Then the refusal is over-quota
    And a then holds no more than 16 MiB
    And every memory object a created still reads and writes

  @BS-29 @FS-30
  Scenario Outline: What the kernel keeps for a unit is in its quota
    Given a and b each have a memory quota of 16 MiB
    When a creates <things> until one is refused
    Then the refusal is over-quota
    And b can then create memory objects up to its own 16 MiB

    Examples:
      | things                              |
      | endpoints                           |
      | threads                             |
      | derived capabilities                |
      | mappings of one page, 1 GiB apart   |

  @BS-74 @FS-30
  Scenario: Every page in use is charged to a unit
    Given a build with test seams
    When a, b and c create and end units, memory objects, endpoints, threads, capabilities and mappings in 10,000 seeded steps, and t asks the kernel through the seam after every 100
    Then the kernel finds no page in use that no unit is charged for, each time

  @BS-30 @FS-31
  Scenario: A created unit's quota comes out of its creator's
    Given a has 64 MiB of its memory quota left
    When a creates b with 48 MiB, and then tries to create c with 17 MiB
    Then b is created
    And c is refused over-quota
    And a can then create memory objects up to 16 MiB and no more

  @BS-31 @FS-32
  Scenario: An ended unit's quota returns
    Given a with 64 MiB left created b with 48 MiB
    When a ends b
    Then a can create memory objects up to 64 MiB

  @BS-32 @FS-33
  Scenario: A unit's use can be read
    Given a, created by t with a quota of 16 MiB and a share of 50, holds one memory object of 8 MiB and created b
    When a spins for 2 s and t reads a
    Then t reads a's id, t's id as its creator, the quota, and b's id among the units it created
    And the memory held is between 8 MiB and 8 MiB plus 8 pages
    And the processor time used is between 980 ms and 1,020 ms

  @BS-33 @FS-34 @FS-35
  Scenario: Each unit gets its share, and no more
    Given a, b and c have processor shares of 10, 30 and 50, and t keeps 10
    When all three spin for 10 s and t reads each one's use every second
    Then no reading of a is outside 8 to 12 percent
    And no reading of b is outside 28 to 32 percent
    And no reading of c is outside 48 to 52 percent

  @BS-34 @FS-34
  Scenario: A share is a limit on an idle processor
    Given a has a processor share of 10 and no other unit is runnable
    When a spins for 10 s
    Then no reading of a's use is above 12 percent

  @BS-35 @FS-35
  Scenario: A share holds whatever another unit does
    Given a has a processor share of 30, d a share of 60, and t keeps 10
    When a and t spin for 10 s while d creates spinning units with a share of 50 and ends them, in a loop
    Then no reading of a's use is below 28 percent
    And no reading of t's own use is below 8 percent

  @BS-36 @FS-36
  Scenario: A created unit's share comes out of its creator's
    Given a has a processor share of 40
    When a creates b with a share of 30, and then c with a share of 20
    Then b is created
    And c is refused over-quota
```

### 1.6 The stamp: lineage and labels

Exercises FS-37 to FS-44 and FS-62.

```gherkin
@area-1.6
Feature: The stamp

  @BS-37 @FS-37
  Scenario: Every message carries its sender's stamp
    Given a, with the lineage identity "job-1/n1/1" and the label 7, and b, with "job-2/n4/2" and the label 9, both cleared for 7 and 9
    When a and b make 10,000 calls to each other in seeded order
    Then every stamp on a call names the caller's unit id, lineage identity and labels
    And every stamp on a reply names the replier's

  @BS-38 @FS-38
  Scenario: A unit cannot write its stamp
    Given a knows b's unit id and lineage identity
    When a sends 1,000 messages whose bytes are b's stamp, and calls every system call with b's id as each argument
    Then every stamp received from a carries a's unit id and a's lineage identity

  @BS-39 @FS-39
  Scenario: A unit id is used once
    Given the kernel has booted with test unit t
    When t creates and ends 100,000 units
    Then no unit id was returned twice

  @BS-40 @FS-40
  Scenario Outline: Who may name a lineage identity
    Given a has the lineage identity "job-1/n1/1" and <holds> the capability name-lineage
    When a creates b, naming the lineage identity "job-9/n9/9"
    Then b's stamp carries <identity>

    Examples:
      | holds         | identity     |
      | holds         | "job-9/n9/9" |
      | does not hold | "job-1/n1/1" |

  @BS-41 @FS-41
  Scenario: A call is delivered only where it is cleared
    Given a has the label 7, b is cleared for 7, and c is cleared for nothing
    When a calls b, and a calls c
    Then b receives the call
    And the call to c is refused not-cleared
    And c receives nothing

  @BS-42 @FS-41
  Scenario: A reply is delivered only where it is cleared
    Given b has the label 9 and a is cleared for nothing
    When a calls b and b replies with 16 bytes
    Then a's call returns not-cleared
    And no byte of the reply is in a's reply buffer
    And b's reply is refused not-cleared, and its reply handle is spent

  @BS-75 @FS-41 @FS-45
  Scenario: A fault message is delivered only where it is cleared
    Given a has the label 7 and its faults go to an endpoint that c, cleared for nothing, receives on
    When a faults
    Then c receives nothing
    And a has ended

  @BS-43 @FS-42
  Scenario: Labels follow what was delivered
    Given a has the label 7, b has none and is cleared for 7, and c is cleared for nothing
    When b receives a call from a and then calls c
    Then b's stamp carries the label 7
    And b's call to c is refused not-cleared

  @BS-44 @FS-43
  Scenario Outline: A created unit cannot hold less, or be cleared for more
    Given a has the label 7 and is cleared for 7 and 8
    When a creates b with <labels> and <clearance>
    Then the call is <outcome>

    Examples:
      | labels      | clearance            | outcome             |
      | the label 7 | a clearance of 7     | accepted, and b is cleared for 7 alone |
      | no label    | a clearance of 7     | refused not-cleared |
      | the label 7 | a clearance of 7, 9  | refused not-cleared |
      | the labels 7 and 8 | a clearance of 7 | refused not-cleared |

  @BS-45 @FS-44
  Scenario Outline: Removing a label takes its capability
    Given a has the label 7 and <holds> a declassify capability for 7, and c is cleared for nothing
    When a drops the label 7 and then calls c
    Then the drop is <drop>
    And the call to c is <call>

    Examples:
      | holds         | drop                  | call                |
      | holds         | accepted              | delivered           |
      | does not hold | refused no-capability | refused not-cleared |

  @BS-49 @FS-62
  Scenario: A unit holds at most 256 labels
    Given b has the labels 1 to 256 and is cleared for 1 to 300
    When a unit with the label 5 calls b, and a unit with the label 257 calls b
    Then b receives the first call
    And the second is refused over-quota
    And b's stamp carries the labels 1 to 256 alone

  @BS-76 @FS-62
  Scenario: A reply that would give its caller a 257th label is refused
    Given a has the labels 1 to 200 and called c, which has the labels 1 to 256
    When a second thread of a receives a call that gives a the labels 301 to 356, and c then replies
    Then c's reply is refused over-quota
    And a's call returns over-quota
    And a's stamp carries the labels 1 to 200 and 301 to 356 alone
```

### 1.7 Faults, and what a unit cannot do to the kernel

Exercises FS-45 to FS-49.

```gherkin
@area-1.7
Feature: Faults

  @BS-46 @FS-45
  Scenario Outline: A fault stops the unit and tells its creator
    Given a counts in one thread, and t named a fault endpoint when it created a
    When another thread of a <does>
    Then t receives on that endpoint, within 100 ms, a's unit id, the kind <kind> and the address of the fault
    And a's count does not change afterwards

    Examples:
      | does                                 | kind        |
      | reads an address it has not mapped   | memory      |
      | executes the instruction hlt         | instruction |
      | divides by zero                      | divide      |

  @BS-47 @FS-46
  Scenario: A fault leaves other units running
    Given a bystander
    When t creates 1,000 units one after another, each of which faults at once
    Then the bystander is answered throughout

  @BS-48 @FS-47
  Scenario: No system call stops the kernel
    Given a bystander, and a holding one capability of each kind of object
    When a makes 1,000,000 system calls with seeded numbers and arguments, recreated by t when it ends
    Then the bystander is answered throughout
    And the serial port carries no line starting "dromos: panic"

  @BS-62 @FS-47
  Scenario: An address the caller has not mapped is refused
    Given a holds the console capability
    When a calls write-console with a buffer at an address it has not mapped, and with one in the kernel's half
    Then both calls are refused bad-argument
    And the serial port carries nothing from them

  @BS-78 @FS-47 @FS-22
  Scenario Outline: A delivery that cannot be completed delivers nothing
    Given a calls an endpoint with 8 bytes and one capability, and b receives on it with <what> mapped to read only
    When the call would be delivered to b
    Then b's receive is refused bad-argument
    And nothing was written to b's buffers, and b holds no capability and no reply handle more
    And a's call is delivered whole to the next receive on the endpoint

    Examples:
      | what                               |
      | its Receive structure              |
      | its buffer for the bytes           |
      | its buffer for the capabilities    |
      | the place it named for the labels  |

  @BS-63 @FS-48
  Scenario: The console takes its capability
    Given a holds the console capability and b holds none
    When a writes "from a" and b makes every system call with the bytes "from b"
    Then the serial port carries "from a"
    And the serial port never carries "from b"

  @BS-64 @FS-49
  Scenario: The kernel says that it failed, and stops
    Given a build with test seams, and a counts
    When t asks the kernel, through the seam, to panic
    Then the serial port carries a line starting "dromos: panic"
    And a's count does not change afterwards

  @BS-77 @FS-49
  Scenario: A fault of the machine stops the kernel, whatever was running
    Given a counts
    When the machine raises a non-maskable interrupt while a runs
    Then the serial port carries a line starting "dromos: panic"
    And a's count does not change afterwards
```

### 1.8 Security: a hostile unit

Exercises FS-50 to FS-61. Each scenario is an attack that must fail.

```gherkin
@area-1.8
Feature: A hostile unit

  @BS-50 @FS-50
  Scenario: No sequence of system calls adds authority
    Given a, b, c and d hold a known set of capabilities, and a model outside the kernel follows what each may hold
    When they make 1,000,000 seeded system calls among themselves, each trying every handle and right after every 1,000
    Then no handle or right is ever accepted that the model does not allow

  @BS-51 @FS-51
  Scenario: A unit sees nothing of one it shares nothing with
    Given a and b hold no capability for a common object and neither created the other
    When a runs the same script of 10,000 system calls 100 times, each beside b making different seeded system calls
    Then a's 100 records of returns are the same in every byte, unit ids apart

  @BS-52 @FS-52
  Scenario: Writable or executable, never both
    Given a holds a memory capability with every right
    When a asks map for each right beyond read and write, writes to a page of its own code, and jumps to a page of its own data
    Then every such map is refused bad-argument
    And the write faults
    And the jump faults

  @BS-53 @FS-53
  Scenario Outline: The kernel does not touch a unit's memory by mistake
    Given a build with test seams
    When a asks the kernel, through the seam, to <access> an address a mapped
    Then the serial port carries a line starting "dromos: panic"
    And nothing a placed at that address was run or written to the serial port

    Examples:
      | access                              |
      | jump to                             |
      | read outside its copying routine    |

  @BS-54 @FS-54
  Scenario: A register carries nothing across
    Given a fills every register with the pattern 0xA1, and b every register with 0xB2
    When each, 100,000 times, makes a system call or waits out the other's turn and reads its registers back
    Then every register that carries no result holds its own unit's pattern
    And no register ever holds an address in the kernel's half

  @BS-55 @FS-55
  Scenario: Every I/O port faults
    Given a holds no capability
    When a child of a, made for each, reads and writes each I/O port from 0 to 65,535
    Then every child faults
    And the serial port carries nothing from them

  @BS-56 @FS-56
  Scenario Outline: The kernel is never away for long
    Given a bystander that records the longest gap between two of its runs within its budget
    When a <does>
    Then the bystander's longest gap is at most 2 ms

    Examples:
      | does                                            |
      | revokes a capability with 10,000 derivations    |
      | ends a unit with 1,000 units below it           |
      | maps and unmaps its whole quota of 128 MiB      |
      | creates and drops a memory object of its whole quota of 128 MiB |
      | writes 4,096 bytes to the console               |
      | creates a unit from an image of 1 MiB with a clearance of 1,024 labels |

  @BS-79 @FS-56
  Scenario: Long work is its caller's, and never the kernel's alone
    Given a build with test seams
    When a does each thing BS-56 names, and t asks the kernel through the seam after each
    Then the kernel was never away for more than 2 ms in one stretch
    And each of a's calls took from a's processor time what it cost

  @BS-81 @FS-56 @FS-5
  Scenario: An end is finished, whatever becomes of its caller
    Given a holds a capability to end b, a unit with 1,000 units below it that all count, and a is not b's creator
    When a calls end on b and t ends a while that call is under way
    Then within 5 s none of the units below b counts any more
    And t's memory and share are what they were before b was created, once t has ended b

  @BS-82 @FS-12 @FS-56
  Scenario Outline: A capability too large to move in one step is not moved
    Given a holds a capability with <what>
    When a moves it to b in a call
    Then the call is refused too-large
    And a's capability still works, with all that hangs from it

    Examples:
      | what                                         |
      | 65 capabilities derived directly from it     |
      | 257 pages mapped through it                  |

  @BS-80 @FS-48 @FS-56
  Scenario: Lines of two units do not mix on the console
    Given a and b each hold the console capability
    When each writes 1,000 lines of 200 seeded bytes, at the same time
    Then every line on the serial port is one unit's line, whole

  @BS-57 @FS-57
  Scenario Outline: A receiver takes no more than it asked for
    Given b receives asking for at most 64 bytes and no capability
    When a calls with <message>
    Then a's call is refused too-large
    And b's capability table and memory held are as before

    Examples:
      | message                     |
      | 65 bytes                    |
      | 8 bytes and one capability  |

  @BS-58 @FS-58
  Scenario: A damaged image is refused
    Given a bystander, and a valid image of 64 KiB
    When t calls create-unit with each of 100,000 copies of it in which 1 to 16 seeded bytes were changed
    Then each call is refused bad-argument, or creates a unit that holds only what it was passed
    And the bystander is answered throughout

  @BS-59 @FS-58
  Scenario Outline: An image built to deceive is refused
    Given an image with <defect>
    When t calls create-unit with it
    Then the call is refused bad-argument
    And no unit was created

    Examples:
      | defect                                              |
      | two segments that overlap                           |
      | a segment in the kernel's half                      |
      | a segment that wraps around the address space       |
      | a segment longer than the file                      |
      | an entry address outside every segment              |
      | a segment both writable and executable              |

  @BS-60 @FS-59
  Scenario Outline: The kernel's own mistakes stop it
    Given a build with test seams, and a counts
    When t asks the kernel, through the seam, for <mistake>
    Then the serial port carries a line starting "dromos: panic"
    And a's count does not change afterwards

    Examples:
      | mistake                 |
      | an arithmetic overflow  |
      | an index out of bounds  |
      | a stack overflow        |

  @BS-61 @FS-60 @FS-61
  Scenario: The kernel is small, confined and explained
    Given the kernel's source at the change under test
    When its lines, its dependencies and its uses of unsafe are counted
    Then it has at most 15,000 lines of Rust, comments and blank lines apart
    And it depends on no crate outside this repository
    And no unsafe is outside the modules for the processor and for memory
    And every unsafe states why it is sound
```

## Section 2 — The protocol

**Status: reviewed by the owner.** Created by claude-opus-5-5 at the owner's
direction, 2026-11-30. No scenario of this section has a step definition or code yet.

**How a scenario of this section is run.** As in section 1, with these additions. The test
machine of 2.4 and 2.5 has an IOMMU that remaps interrupts, a second serial port and one
virtio network device, whose other ends the test holds. In 2.6 there are two such machines,
dromos 1 and dromos 2, with test units `t1` and `t2` and one link each; their network devices
are joined by **the wire**, a program of the test that passes frames on and can record,
change, drop, repeat, delay, reorder and invent them. Units `a` and `c` are in dromos 1, `b`
and `d` in dromos 2, and each is created by its own test unit. A scenario of 2.2 that names
no machine runs the generator on the host.

**Words used in steps**, beside section 1's:

- **"gets the call error `x`"** — the unit's stub returned `x`, and no other result.
- **"the driver"** — the driver the area's Background names, created by `t` with what it needs
  and nothing else.
- **"is marked `n`"** — carries the mark `n` (FS-68).

### 2.1 Interfaces

Exercises FS-65 to FS-68.

```gherkin
@area-2.1
Feature: Interfaces

  @BS-83 @FS-65
  Scenario: An endpoint's interface is fixed and can be read
    Given a created 100 endpoints with seeded interface ids and passed b a capability with the right call for each
    When b reads the interface id of each, calls it once, and reads the id again
    Then every id b read is the one a named

  @BS-84 @FS-66
  Scenario: A call needs its operation
    Given a serves an endpoint and b holds a capability for it with operations 0 and 5
    When b calls every operation from 0 to 64
    Then a receives two calls, of operations 0 and 5
    And the call of operation 64 is refused bad-argument
    And every other call is refused no-right

  @BS-85 @FS-67
  Scenario: Operations only narrow
    Given a serves an endpoint and b holds a capability for it with operations 0 and 5
    When b derives one capability with operation 0 and one with operation 7, and passes the first to c
    Then deriving operation 7 is refused no-right
    And c's call of operation 0 is received and its call of operation 5 is refused no-right

  @BS-86 @FS-68
  Scenario: A mark says which capability a call came through
    Given a serves an endpoint and passed b a capability marked 1 and c one marked 2
    When b and c each pass a derivation of theirs to a unit they created, and all four units call
    Then the calls of b and of the unit it created are received marked 1
    And the calls of c and of the unit it created are received marked 2

  @BS-87 @FS-68
  Scenario: Only the receiver gives and reads a mark
    Given a serves two endpoints and passed b a capability with the right call, marked 1, for the first
    When b asks to mark its capability 3, a asks to mark a marked capability 3, b asks for its own mark, and b passes it back to a
    Then b's request to mark is refused no-right
    And a's request to mark is refused bad-argument
    And b's request for the mark is refused no-right
    And a reads mark 1 for the first endpoint, and for the second is told only that the capability is not for it
```

### 2.2 Typed messages

Exercises FS-69 to FS-72.

```gherkin
@area-2.2
Feature: Typed messages

  @BS-88 @FS-69
  Scenario: Spacing and comments do not change an interface id
    Given a definition whose interface id is recorded in the repository
    When its id is computed as written and with its spacing and comments changed
    Then both ids are the one recorded

  @BS-89 @FS-69
  Scenario Outline: Any change to a definition changes its interface id
    Given a definition whose interface id is recorded in the repository
    When <change> is changed and its id is computed
    Then the id is neither the one recorded nor that of another change in this list

    Examples:
      | change                          |
      | the interface's name            |
      | an operation's name             |
      | an operation's number           |
      | a parameter's type              |
      | a result's type                 |
      | the order of a record's fields  |

  @BS-90 @FS-70
  Scenario: A typed value arrives as it was sent
    Given a serves an interface that uses every type and returns each value it gets
    When b calls it 10,000 times with seeded values, among them 0, -0, both infinities and NaNs of seeded bits
    Then every result is the same as the value b sent, as FS-70 says

  @BS-139 @FS-70 @FS-71
  Scenario Outline: Not a number has one encoding
    Given a serves an interface that takes a floating-point number of <bits> bits and returns it
    When b's stub sends 1,000 NaNs of seeded bits, and b then sends messages built by hand with 1,000 NaNs of other bits than <nan>
    Then each of the first 1,000 messages carries <nan>
    And each of the others gives bad-message without a's own code running

    Examples:
      | bits | nan                |
      | 32   | 0x7FC00000         |
      | 64   | 0x7FF8000000000000 |

  @BS-91 @FS-70
  Scenario: A value too large is not sent
    Given a serves an interface that takes a list of bytes
    When b's stub is given a value of 4,097 bytes encoded
    Then b's stub returns too-large
    And a receives nothing

  @BS-92 @FS-71
  Scenario Outline: A malformed message does not reach a unit's own code
    Given <receiver> uses a generated stub and a decoder written apart from the stubs judges every message
    When it is sent 100,000 <messages>, each a valid one with seeded bytes changed, cut off or added
    Then its own code gets exactly the messages the decoder accepts, with the same values
    And every other message gives bad-message
    And no unit faults
    And the number of capabilities the receiver holds is what it was

    Examples:
      | receiver  | messages |
      | a service | calls    |
      | a caller  | replies  |

  @BS-93 @FS-71
  Scenario: The wrong number of capabilities makes a message malformed
    Given a serves an operation whose types name one capability
    When b sends it with no capability and then with two
    Then both calls give bad-message
    And a's own code does not run
    And the number of capabilities a holds is what it was

  @BS-94 @FS-72
  Scenario: A stub calls only its own interface
    Given b holds a capability for an endpoint whose interface is not that of b's stub
    When b calls through the stub
    Then b gets the call error wrong-interface
    And nothing is received on the endpoint

  @BS-95 @FS-72
  Scenario Outline: An argument of another interface is malformed
    Given a serves an operation whose type names a capability for the interface I
    When b sends it a capability for <object>
    Then b gets the call error bad-message
    And a's own code does not run

    Examples:
      | object                           |
      | an endpoint of another interface |
      | a memory object                  |
```

### 2.3 Time

Exercises FS-73 to FS-75.

```gherkin
@area-2.3
Feature: Time

  @BS-96 @FS-73
  Scenario: The clock goes forward at the host's rate
    Given a holds a capability for the clock
    When a reads it 1,000,000 times over at least 10 s
    Then no reading is below the one before it
    And the time from the first reading to the last differs from the host's by at most 1 percent

  @BS-97 @FS-73
  Scenario: The clock needs its capability
    Given a was passed no capability for the clock
    When a reads the clock with handles 0 to 1023
    Then every read is refused no-capability

  @BS-98 @FS-74
  Scenario Outline: A wait ends at its time limit
    Given a has budget to run and <nothing> comes
    When a makes 100 <waits> with seeded limits from 1 ms to 1 s
    Then each is refused timed-out, no sooner than its limit and at most 10 ms after it

    Examples:
      | nothing  | waits    |
      | no reply | calls    |
      | no call  | receives |

  @BS-99 @FS-74
  Scenario: A call that timed out is not delivered
    Given a called an endpoint with a limit of 10 ms while nothing received from it, and was refused timed-out
    When b receives from the endpoint for 1 s
    Then b receives nothing

  @BS-100 @FS-75
  Scenario: A late reply goes nowhere
    Given b received a's call, which had a limit of 10 ms
    When b replies 100 ms after the limit, moving a capability
    Then b's reply is refused ended
    And b still holds the capability
    And b's second use of the reply handle is refused no-capability
    And a's next call gets its own reply
```

### 2.4 Devices

Exercises FS-76 to FS-85.

```gherkin
@area-2.4
Feature: Devices

  @BS-101 @FS-76
  Scenario Outline: One object at a time for what it controls
    Given a holds a capability for the machine and b holds none
    When b asks for <object>, a asks for it, a asks again, and a drops it and asks once more
    Then b's request is refused no-capability
    And a's first request succeeds
    And a's second request is refused bad-argument
    And a's last request succeeds

    Examples:
      | object                        |
      | the network device            |
      | the second serial port's ports |

  @BS-102 @FS-76
  Scenario: Ranges of ports do not overlap
    Given a holds a ports object for 0x2F8 to 0x2FB
    When a asks for one for 0x2FB to 0x2FF
    Then the request is refused bad-argument

  @BS-103 @FS-77
  Scenario: Only the second serial port's ports can be had
    Given a holds a capability for the machine
    When a asks for a ports object of one port, for every port from 0 to 65,535
    Then it gets those for 0x2F8 to 0x2FF and every other request is refused bad-argument

  @BS-104 @FS-77 @FS-55
  Scenario: A ports object reaches its own ports only
    Given a holds a ports object for 0x2F8 with the rights read and write
    When a reads and writes every port through it, and a child of a runs in and out on 0x2F8
    Then every request for a port but 0x2F8 is refused bad-argument
    And the child faults

  @BS-105 @FS-78
  Scenario: A device's registers are only its own
    Given a holds every device of the test machine with the right registers, and the test has the host's list of each device's ranges and interrupt tables
    When a asks for every page of every range and for 10,000 seeded ranges beyond them
    Then every object made lies within its device's ranges and outside its interrupt tables
    And every other request is refused bad-argument

  @BS-106 @FS-78 @FS-52
  Scenario: Registers are never executable and configuration is never written
    Given a holds the network device with every right
    When a asks to map its registers for executing, and reads its configuration space
    Then the map is refused bad-argument
    And what a read is what the host's list says
    And no system call number from 0 to 255 with seeded arguments changes it

  @BS-107 @FS-79
  Scenario: An interrupt arrives as a message
    Given a named its endpoint and the number 7 for an interrupt of its device, and b receives on another endpoint
    When the test makes the device interrupt 1,000 times, each after a acknowledged the last
    Then a receives 1,000 messages with the number 7, no reply handle, no label and unit id 0
    And b receives nothing

  @BS-108 @FS-80
  Scenario: An interrupt waits for its acknowledgement
    Given a received one interrupt of its device and has not acknowledged it
    When the test makes the device interrupt 1,000 times and a then acknowledges the first
    Then a receives nothing before it acknowledges
    And a receives exactly one message in the second after it

  @BS-109 @FS-81 @FS-35 @FS-56
  Scenario: Interrupts take no one else's time
    Given a bystander that records the longest gap between two of its runs within its budget
    When for 10 s the driver acknowledges each interrupt at once and makes its device interrupt again
    Then FS-35 held for the bystander
    And the bystander's longest gap is at most 2 ms

  @BS-110 @FS-82
  Scenario Outline: A device reaches only the memory given to it
    Given a holds the network device with every right and b filled its memory with a pattern
    When a has the device <access> at 10,000 seeded physical addresses, the kernel's and b's among them
    Then the kernel reports its code and constants unchanged
    And b reads its pattern unchanged
    And the pattern is in no frame the device sent

    Examples:
      | access |
      | read   |
      | write  |

  @BS-111 @FS-82
  Scenario: A device has no more rights on memory than its driver
    Given a holds the network device with every right, a memory object with the rights read and map, and register memory
    When a maps the memory object for the device to write, then to read, has the device write to it, and maps the register memory for the device
    Then the mapping to write is refused no-right
    And the memory object is unchanged
    And the mapping of register memory is refused bad-argument

  @BS-112 @FS-83 @FS-18
  Scenario Outline: Memory is out of a device's reach before it is used again
    Given a's device writes a pattern to memory mapped for it, without pause
    When <cause>, and b then takes all the memory given back, 100 times
    Then b never finds the pattern in it, at once or 1 s later

    Examples:
      | cause                                      |
      | a unmaps the memory from the device        |
      | t revokes a's capability for the memory    |
      | t revokes a's capability for the device    |
      | a drops its capability for the device      |
      | t ends a                                   |

  @BS-113 @FS-84
  Scenario: A device raises only its own interrupts
    Given a holds the network device with every right and has set up no interrupt
    When a has the device write seeded data to 10,000 seeded addresses from 0xFEE00000 to 0xFEEFFFFF
    Then no endpoint receives an interrupt message
    And the serial port carries no line starting "dromos: panic"
    And a bystander is answered throughout

  @BS-114 @FS-85
  Scenario Outline: A device that cannot be confined is not handed out
    Given a machine <machine>
    When the kernel boots and t asks for each device
    Then the serial port carries a line saying that devices cannot be confined
    And every request for a device is refused bad-argument
    And the serial driver carries 4,096 seeded bytes each way

    Examples:
      | machine                                       |
      | with no IOMMU                                 |
      | whose IOMMU cannot remap interrupts           |
```

### 2.5 Drivers outside the kernel

Exercises FS-86 to FS-89.

```gherkin
@area-2.5
Feature: Drivers outside the kernel

  @BS-115 @FS-86
  Scenario: The serial driver carries bytes both ways
    Given a holds a capability for the serial driver's interface
    When a writes 1 MiB of seeded bytes, and the host sends 1 MiB in pieces of at most 4,096 bytes, each once a read the last
    Then the host receives what a wrote, and a reads what the host sent

  @BS-116 @FS-86
  Scenario: The serial driver counts what it loses
    Given a holds a capability for the serial driver's interface and reads nothing
    When the host sends 8,192 seeded bytes and a then reads
    Then a gets the first 4,096 bytes and a count of 4,096 lost

  @BS-117 @FS-86 @FS-3
  Scenario: The serial driver holds one ports object and no more of the machine
    Given t created the serial driver
    When a build of the driver that reports its capability table tries every handle from 0 to 1023
    Then it holds one ports object, for 0x2F8 to 0x2FF, and no capability for the machine, a device, the console or a unit but itself

  @BS-118 @FS-87
  Scenario: The network driver carries frames both ways
    Given a holds a capability for the network driver's interface
    When 10,000 numbered frames of 14 to 1,514 seeded bytes go each way, each once the last was received
    Then each side receives every frame once, unchanged and in order

  @BS-119 @FS-87
  Scenario: The network driver counts what it drops
    Given a holds a capability for the network driver's interface and reads nothing
    When the host sends 10,000 numbered frames and a then reads until none comes for 1 s
    Then every frame a gets is whole and unchanged
    And the frames a got, those the driver counted as dropped and those QEMU counted as dropped add up to 10,000

  @BS-120 @FS-88 @FS-27
  Scenario Outline: A driver that ends can be replaced
    Given the <driver> driver is carrying data for a while b waits in a call to it
    When the driver <ends> and t makes a new one for the same device, 100 times
    Then b's call returns ended within 100 ms each time
    And data passes through each new driver within 1 s
    And a bystander is answered throughout

    Examples:
      | driver  | ends     |
      | serial  | faults   |
      | serial  | is ended |
      | network | faults   |
      | network | is ended |

  @BS-121 @FS-89
  Scenario: A hostile driver gains nothing beyond its device
    Given a holds the network device with every right and b filled its memory with a pattern
    When a makes 1,000,000 seeded accesses to the device's registers and queues, resetting it every 1,000
    Then b reads its pattern unchanged and the kernel reports its code and constants unchanged
    And the pattern is in no frame the device sent
    And the serial port carries no line starting "dromos: panic"
    And a bystander is answered throughout
```

### 2.6 Two dromos connected

Exercises FS-90 to FS-97.

```gherkin
@area-2.6
Feature: Two dromos connected

  @BS-122 @FS-90
  Scenario: A unit speaks for a peer with its capability
    Given a holds speak-for for dromos 7 and the label M, and is cleared for L and M
    When a calls c, which is cleared for L alone, with an origin of dromos 7, unit 12, a known lineage identity and the label L
    Then the stamp c receives carries a's own unit id and lineage identity
    And its origin is exactly the one a named
    And c's labels are L alone

  @BS-123 @FS-90
  Scenario Outline: An origin that may not be named is refused
    Given c receives on an endpoint, is cleared for L, and <holder>
    When a calls c with an origin of dromos <number> and the label L
    Then the call is refused <refusal>
    And c receives nothing

    Examples:
      | holder                                            | number | refusal       |
      | a holds speak-for for dromos 7, cleared for L     | 8      | bad-argument  |
      | a holds speak-for for dromos 7, not cleared for L | 7      | not-cleared   |
      | a holds no speak-for, cleared for L               | 7      | no-capability |

  @BS-124 @FS-90 @FS-38
  Scenario: A message cannot contain an origin
    Given a holds speak-for for dromos 7
    When a makes 10,000 calls to c without naming it, with seeded bytes built to look like origins
    Then no stamp c receives has an origin

  @BS-125 @FS-91
  Scenario: A remote call is the same call
    Given the same service runs in dromos 1 and in dromos 2, and one image of a caller is run as a and as c
    When a makes 10,000 seeded calls to the local service and c the same calls to the remote one, some of operations they were not given
    Then a's and c's results and refusals are the same

  @BS-126 @FS-92
  Scenario: The origin crosses the link
    Given 4 units of dromos 1 and a service in dromos 2, each of known id, lineage identity and labels, all cleared for every label used
    When the 4 units make 10,000 seeded calls to the service
    Then the origin of every call the service receives names its true caller
    And the origin of every reply names the service

  @BS-127 @FS-93
  Scenario Outline: A label must be cleared at every step
    Given a is labelled L, and of the two links and b only <one> is not cleared for L
    When a calls b across the link
    Then a's call is refused not-cleared
    And b receives nothing

    Examples:
      | one              |
      | the link of a    |
      | the link of b    |
      | b                |

  @BS-128 @FS-93
  Scenario: A reply must be cleared too
    Given b is labelled L, a is not cleared for L, and both links are
    When a calls b across the link and b replies with a known pattern
    Then a's call is refused not-cleared
    And a never reads the pattern

  @BS-129 @FS-93 @FS-42
  Scenario: The link mixes no one's labels
    Given a is labelled L, c has no label, b and d have none, and all of them but c and d, and both links, are cleared for L
    When a calls b and c calls d across the same links, in turn, 1,000 times
    Then b's labels are L alone
    And neither c nor d has a label
    And every call is answered

  @BS-130 @FS-94
  Scenario: A capability for an endpoint crosses and comes back
    Given a serves an endpoint and passed b, across the link, a capability for it with operation 0
    When b calls operations 0 and 5 through it and passes it back to a, and a calls through what it got once both links are ended
    Then a receives b's call of operation 0 and b's call of operation 5 is refused no-right
    And b reads the endpoint's own interface id
    And a's own call is received

  @BS-131 @FS-94
  Scenario Outline: What cannot cross is refused
    Given a holds a capability for <object>
    When a sends it to b across the link, <how>
    Then a gets the call error cannot-cross
    And b receives nothing
    And a still holds the capability

    Examples:
      | object                              | how          |
      | a memory object                     | to be copied |
      | an endpoint with the right receive  | to be copied |
      | an endpoint with the right call     | to be moved  |

  @BS-132 @FS-94 @FS-13
  Scenario: Revoking reaches across the link
    Given a passed b, across the link, a capability for an endpoint a serves, and b has called through it
    When a revokes the capability it passed and b calls again
    Then b gets the call error gone
    And a receives nothing

  @BS-133 @FS-95
  Scenario: A remote call is delivered at most once
    Given the wire, seeded, drops, repeats, delays or reorders 10 percent of its frames
    When a makes 10,000 numbered calls to b across the link
    Then b receives no number twice
    And every call returns its own result or the call error disconnected

  @BS-134 @FS-95
  Scenario: A lost connection ends its calls and is made again
    Given a waits in a call to b across the link, and holds the first capability and one that crossed earlier
    When the wire is cut for 10 s and then passes frames again
    Then a gets the call error disconnected within 5 s of the cut
    And within 5 s of the wire's return a new call through the first capability is answered
    And a call through the other gets the call error gone

  @BS-135 @FS-96
  Scenario Outline: Only the peer is heard
    Given a makes numbered calls to b across the link throughout
    When the wire, seeded, <does> 100,000 frames
    Then b receives no call that a did not make, and none twice
    And a gets no reply that b did not make

    Examples:
      | does                                            |
      | changes                                         |
      | invents                                         |
      | repeats, from this and earlier connections,     |

  @BS-136 @FS-96
  Scenario: A dromos with another key is not connected
    Given dromos 1 and a third dromos, whose link has another key, are joined by the wire
    When the third dromos tries to connect for 60 s
    Then no unit of dromos 1 but its link and its network driver receives anything caused by it

  @BS-137 @FS-97
  Scenario: The wire shows no content
    Given the wire records every frame, and a's calls carry a known pattern of 32 bytes and its lineage identity is another
    When a makes 10,000 calls to b on each of two connections, the first of each being the same
    Then neither pattern is in any frame
    And no frame that carries content is the same on both connections

  @BS-138 @FS-97
  Scenario: The key does not open what was recorded
    Given the wire recorded a connection that has ended
    When a decoder is given the links' key and the recorded frames, but none of either link's memory
    Then it decodes no frame that carried content
```
