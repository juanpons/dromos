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
