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
