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
