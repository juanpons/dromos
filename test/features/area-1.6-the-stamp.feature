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
