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
