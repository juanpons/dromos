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
