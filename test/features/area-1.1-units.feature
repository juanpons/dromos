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
