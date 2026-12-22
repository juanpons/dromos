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
