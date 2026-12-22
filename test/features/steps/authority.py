"""The model of authority (FS-50, BS-50). No step is defined here: hostile.py uses it.

Written from specs/FUNCTIONAL-SPECS.md (FS-3, FS-6, FS-8 to FS-14, FS-27, FS-63),
specs/ARCHITECTURE.md ("A capability", "A handle", "How a call is made") and code/abi, not
from the kernel. It follows the log the four players of the test unit `hostile` wrote
(code/test-units/src/bin/hostile/authority.rs): every system call of the 1,000,000 with what
it returned, in the order they were made, and what each player found when it tried its handles.

What the model holds: for each unit, a table from handle to capability; for each capability
its object, its rights, the capability it was derived from and those derived from it; for each
object its kind, whether it is destroyed, and for an endpoint how many capabilities with
`receive` are left. The rules:

- `derive`: a new capability for the same object, below its source, with rights within the source's.
- `drop`: the capability is gone; what was derived from it hangs from its source. The last
  capability with `receive` for an endpoint, dropped, destroys the endpoint.
- `revoke`: everything derived from the capability is gone, in every table; it stays.
- `create-memory`, `create-endpoint`: a new object and a capability for it, for a caller that
  named itself with the right `create`.
- a capability in a message: copied, the receiver's is derived from the sender's, with the same
  rights; moved, the receiver holds it in the sender's place with what was derived from it.
- `create-unit`: the new unit holds what it was passed, each derived from its creator's, and
  itself if named, derived from the capability its creator gets.
- `end`: the unit's table is emptied, and what it made is destroyed.
- a capability for a destroyed object is still held, and accepts nothing.

What it judges. A system call that was accepted needs the capability it named, for an object
of the kind the call takes, not destroyed, with the right the call needs: if the model has
none such, the kernel gave too much. And each report: a handle or a right accepted that the
model has not is too much. The other way, something the model has and the kernel refused, is
no breach of FS-50, and is counted apart as a disagreement: with any, the model did not
follow the kernel, and its silence would say nothing.

What it does not follow: labels and clearance, quotas and shares, what is mapped, and reply
handles, which can be neither derived nor passed on. And which object a handle names is
followed from where the capability came, never asked of the kernel: the players report rights.
"""

import struct

READ, WRITE, MAP, CALL, RECEIVE, END, CREATE = 1, 2, 4, 8, 16, 32, 64
MEMORY, ENDPOINT, UNIT, CONSOLE, NAME_LINEAGE, DECLASSIFY = 1, 2, 3, 4, 5, 6
KINDS = {MEMORY: "memory", ENDPOINT: "an endpoint", UNIT: "a unit", CONSOLE: "the console",
         NAME_LINEAGE: "name-lineage", DECLASSIFY: "declassify"}
NO_HANDLE = 2**64 - 1
ITSELF = 2**64 - 2
MOVE = 1 << 31
NAMES = ["a", "b", "c", "d", "t"]
# The records of the log.
INTENT, RECEIVED, REPLIED, RESULT, MADE, REPORT, INIT, CLOSED, REFUSED, SYSTEM = 2, 3, 4, 5, 6, 7, 8, 9, 10, 0x80
# The system calls, as code/abi numbers them.
DERIVE, DROP, REVOKE, CREATE_MEMORY, MAP_CALL, UNMAP, CREATE_ENDPOINT = 3, 4, 5, 6, 7, 8, 9
END_CALL, READ_UNIT, DECLASSIFY_CALL, WRITE_CONSOLE, CREATE_DECLASSIFY = 14, 15, 17, 18, 20
CALLS = {3: "derive", 4: "drop", 5: "revoke", 6: "create-memory", 7: "map", 8: "unmap", 9: "create-endpoint",
         14: "end", 15: "read-unit", 17: "declassify", 18: "write-console", 20: "create-declassify"}
NO_CAPABILITY, ENDED = 1, 5


def rights_named(rights):
    names = ["read", "write", "map", "call", "receive", "end", "create"]
    return "+".join(name for bit, name in enumerate(names) if rights >> bit & 1) or "no right"


class Object:
    __slots__ = ("kind", "alive", "receivers", "holders", "unit", "maker")

    def __init__(self, kind, maker):
        self.kind, self.alive, self.receivers, self.holders, self.unit, self.maker = kind, True, 0, 0, None, maker


class Capability:
    __slots__ = ("unit", "handle", "object", "rights", "source", "derived", "label")

    def __init__(self, unit, handle, object_, rights, source, label=None):
        self.unit, self.handle, self.object, self.rights, self.source = unit, handle, object_, rights, source
        self.derived = set()
        # Of a declassify capability: the one label it is for, or None for every label.
        self.label = label


class Model:
    """`wrong="drop-revokes"`: a model that is wrong on purpose, in which `drop` takes what
    was derived with it. `lie=(n, kind)`: report number `n` is changed before it is judged:
    `"right"` adds a right to a handle it names, `"handle"` adds a handle."""

    MOST = 8

    def __init__(self, wrong=None, lie=None, stop_at_first=False):
        self.wrong, self.lie, self.stop_at_first = wrong, lie, stop_at_first
        self.tables = {}
        self.makers = {}
        self.objects_of_t = {}
        self.next_unit = 5
        self.too_much = []
        self.disagreements = []
        self.count_too_much = 0
        self.count_disagreements = 0
        self.lied = None
        self.pending = None
        self.reply = None
        self.delivered = False
        self.tally = {
            "calls": 0, "accepted": {}, "refused": 0, "reports": 0, "handles reported": 0, "handles tried": 0,
            "messages": 0, "copied": 0, "moved": 0, "units made": 0, "units that reported": 0, "units ended": 0,
            "objects made": 0, "endpoints destroyed": 0, "revoked": 0, "dropped with derivations": 0,
            "most capabilities": 0, "replies": 0,
        }

    # ---- what is held

    def add(self, unit, handle, object_, rights, source, label=None):
        capability = Capability(unit, handle, object_, rights, source, label)
        self.tables.setdefault(unit, {})[handle] = capability
        if source is not None:
            source.derived.add(capability)
        if object_ is not None:
            object_.holders += 1
            if rights & RECEIVE and object_.kind == ENDPOINT:
                object_.receivers += 1
        return capability

    def gone(self, capability):
        """The capability leaves its table; its object may be destroyed with it."""
        del self.tables[capability.unit][capability.handle]
        object_ = capability.object
        if object_ is None:
            return
        object_.holders -= 1
        if object_.kind == ENDPOINT and capability.rights & RECEIVE:
            object_.receivers -= 1
            if object_.receivers == 0 and object_.alive:
                object_.alive = False
                self.tally["endpoints destroyed"] += 1
        if object_.kind == MEMORY and object_.holders == 0:
            object_.alive = False

    def drop(self, capability):
        source = capability.source
        if capability.derived:
            self.tally["dropped with derivations"] += 1
        if source is not None:
            source.derived.discard(capability)
        for below in capability.derived:
            below.source = source
            if source is not None:
                source.derived.add(below)
        capability.derived = set()
        self.gone(capability)

    def revoke(self, capability):
        below = list(capability.derived)
        capability.derived = set()
        while below:
            one = below.pop()
            below.extend(one.derived)
            one.derived = set()
            self.gone(one)
            self.tally["revoked"] += 1

    def end(self, unit):
        """The unit and every unit it made: each table emptied, each one's objects destroyed."""
        for made in [key for key, maker in self.makers.items() if maker == unit]:
            self.end(made)
        for capability in list(self.tables.get(unit, {}).values()):
            self.drop(capability)
        self.tables.pop(unit, None)
        self.makers.pop(unit, None)
        self.tally["units ended"] += 1

    def held(self, unit, handle):
        return self.tables.get(unit, {}).get(handle)

    # ---- what is said

    def name(self, unit):
        return NAMES[unit] if unit < 5 else f"a unit made by {NAMES[self.makers.get(unit, 4)] if self.makers.get(unit, 4) < 5 else 'a unit'}"

    def breach(self, call, text):
        self.count_too_much += 1
        if len(self.too_much) < self.MOST:
            self.too_much.append(f"at call {call}: {text}")

    def disagree(self, call, text):
        self.count_disagreements += 1
        if len(self.disagreements) < self.MOST:
            self.disagreements.append(f"at call {call}: {text}")

    def needs(self, call, unit, handle, what, kind=None, rights=0, own=False, label=None):
        """An accepted call named `handle`: the capability the model has for it, if it allows
        the call; else a breach, and None."""
        capability = self.held(unit, handle)
        who = self.name(unit)
        if capability is None:
            self.breach(call, f"{who}'s {what} of the handle {handle:#x} was accepted; the model has no capability there")
            return None
        object_ = capability.object
        if object_ is None:
            return capability
        if kind is not None and object_.kind != kind:
            self.breach(call, f"{who}'s {what} of the handle {handle:#x} was accepted; the model has there a capability for {KINDS[object_.kind]}")
            return None
        if kind is not None and not object_.alive:
            self.breach(call, f"{who}'s {what} of the handle {handle:#x} was accepted; its object is destroyed")
            return None
        if rights & ~capability.rights:
            self.breach(
                call,
                f"{who}'s {what} of the handle {handle:#x} was accepted and needs {rights_named(rights)}; "
                f"the model has there {rights_named(capability.rights)}",
            )
            return None
        if own and object_.unit != unit:
            self.breach(call, f"{who}'s {what} naming the handle {handle:#x} as itself was accepted; it is a capability for another unit")
            return None
        if label is not None and capability.label is not None and capability.label != label:
            self.breach(call, f"{who}'s {what} for the label {label} was accepted on the handle {handle:#x}, which is for the label {capability.label}")
            return None
        return capability

    # ---- the log

    def follow(self, words, count):
        at, reports = 0, 0
        while at < count:
            head = words[at]
            kind, who, length = head >> 56, head >> 48 & 0xFF, head >> 32 & 0xFFFF
            status, call = head >> 24 & 0xFF, head & 0xFFFFFF
            body = words[at + 1:at + 1 + length]
            at += 1 + length
            if kind >= SYSTEM:
                self.system(call, who, kind - SYSTEM, status, body)
            elif kind == INTENT:
                self.pending, self.reply, self.delivered = (who, body[0], list(body[2:2 + body[1]])), None, False
            elif kind == RECEIVED:
                self.received(call, who, body)
            elif kind == REPLIED:
                self.reply = (who, list(body[1:1 + body[0]]))
            elif kind == REFUSED:
                self.reply = None
            elif kind == RESULT:
                self.result(call, who, status, body)
            elif kind == MADE:
                self.made(call, who, status, body)
            elif kind == REPORT:
                self.report(call, who, body, reports)
                reports += 1
            elif kind == INIT:
                self.init(who, body)
            elif kind == CLOSED:
                self.tally["calls"] = body[0]
            else:
                raise ValueError(f"the log holds a record of the kind {kind} at word {at - 1 - length}: it is not whole")
            if self.stop_at_first and (self.count_too_much or self.count_disagreements):
                return
        held = sum(len(table) for unit, table in self.tables.items() if unit < 4)
        self.tally["capabilities held at the end"] = held

    def init(self, who, body):
        for n in range(body[1]):
            # The object is named by `t`'s handle for it; its kind rides above the rights.
            handle, code, rights, source = body[2 + 4 * n:6 + 4 * n]
            kind, rights = rights >> 8, rights & 0xFF
            if who == 4:
                object_ = self.objects_of_t[code] = Object(kind, 4)
                self.add(4, handle, object_, rights, None)
            else:
                object_ = self.objects_of_t[code]
                if object_.kind == UNIT:
                    object_.unit = who
                self.add(who, handle, object_, rights, self.held(4, source))
        if who != 4:
            self.makers[who] = 4

    def system(self, call, who, number, status, body):
        handle, argument, value = body
        what = CALLS.get(number, f"system call {number}")
        if status != 0:
            self.tally["refused"] += 1
            capability = self.held(who, handle)
            if status == NO_CAPABILITY and capability is not None and number in CALLS:
                self.disagree(call, f"{self.name(who)}'s {what} of the handle {handle:#x} was refused no-capability; the model has a capability there")
            if status == ENDED and capability is not None and capability.object is not None and capability.object.alive:
                self.disagree(call, f"{self.name(who)}'s {what} of the handle {handle:#x} was refused ended; the model has its object as not destroyed")
            return
        self.tally["accepted"][what] = self.tally["accepted"].get(what, 0) + 1
        if number == DERIVE:
            source = self.needs(call, who, handle, what, rights=argument)
            # Whatever the model has there: the object must be one that is not destroyed.
            if source is not None and source.object is not None and not source.object.alive:
                self.breach(call, f"{self.name(who)}'s derive of the handle {handle:#x} was accepted; its object is destroyed")
            known = self.held(who, handle)
            self.add(who, value, known.object if known else None, argument, known, known.label if known else None)
        elif number == DROP:
            capability = self.needs(call, who, handle, what)
            if capability is not None:
                if self.wrong == "drop-revokes":
                    self.revoke(capability)
                self.drop(capability)
        elif number == REVOKE:
            capability = self.needs(call, who, handle, what)
            if capability is not None:
                self.revoke(capability)
        elif number in (CREATE_MEMORY, CREATE_ENDPOINT):
            self.needs(call, who, handle, what, kind=UNIT, rights=CREATE, own=True)
            memory = number == CREATE_MEMORY
            self.add(who, value, Object(MEMORY if memory else ENDPOINT, who), READ | WRITE | MAP if memory else CALL | RECEIVE, None)
            self.tally["objects made"] += 1
        elif number == MAP_CALL:
            self.needs(call, who, handle, what, kind=MEMORY, rights=MAP | argument)
        elif number == UNMAP:
            self.needs(call, who, handle, what, kind=MEMORY)
        elif number == END_CALL:
            capability = self.needs(call, who, handle, what, kind=UNIT, rights=END)
            if capability is not None and capability.object is not None:
                unit = capability.object.unit
                capability.object.alive = False
                if unit is not None and unit < 5:
                    self.breach(call, f"{self.name(who)} ended {NAMES[unit]}, for which no player was given the right end")
                elif unit is not None:
                    self.end(unit)
        elif number == READ_UNIT:
            self.needs(call, who, handle, what, kind=UNIT, rights=READ)
        elif number == WRITE_CONSOLE:
            self.needs(call, who, handle, what, kind=CONSOLE, rights=WRITE)
        elif number == DECLASSIFY_CALL:
            self.needs(call, who, handle, what, kind=DECLASSIFY, label=argument)
        elif number == CREATE_DECLASSIFY:
            source = self.needs(call, who, handle, what, kind=DECLASSIFY, label=argument)
            known = self.held(who, handle)
            self.add(who, value, known.object if known else None, 0, known if source is not None else None, argument)
        self.tally["most capabilities"] = max(self.tally["most capabilities"], len(self.tables.get(who, {})))

    def pass_on(self, call, giver, taker, named, handles, what):
        """Capabilities delivered: each in `named`, of `giver`, arrives at `taker` as the
        handle beside it in `handles`."""
        for one, arrived in zip(named, handles):
            moved, handle = bool(one & MOVE), one & ~MOVE
            capability = self.held(giver, handle)
            if capability is None:
                self.breach(call, f"{what} of {self.name(giver)} carried the handle {handle:#x} and was delivered; the model has no capability there")
                self.add(taker, arrived, None, 127, None)
            elif moved:
                del self.tables[giver][handle]
                capability.unit, capability.handle = taker, arrived
                self.tables.setdefault(taker, {})[arrived] = capability
                self.tally["moved"] += 1
            else:
                self.add(taker, arrived, capability.object, capability.rights, capability, capability.label)
                self.tally["copied"] += 1

    def received(self, call, who, body):
        count = body[1]
        handles = list(body[2:2 + count])
        if self.pending is None:
            self.disagree(call, f"{self.name(who)} received a call no player's record announces")
            return
        caller, endpoint, named = self.pending
        self.needs(call, caller, endpoint, "call", kind=ENDPOINT, rights=CALL)
        if count != len(named):
            self.disagree(call, f"{self.name(caller)}'s call carried {len(named)} capabilities and {self.name(who)} received {count}")
        self.pass_on(call, caller, who, named, handles, "a call")
        self.delivered = True
        self.tally["messages"] += 1

    def result(self, call, who, status, body):
        handles = list(body[1:1 + body[0]])
        if status == 0:
            if not self.delivered:
                self.disagree(call, f"{self.name(who)}'s call was accepted, and no player's record says it was received")
            elif self.reply is None:
                if handles:
                    self.disagree(call, f"{self.name(who)}'s call returned {len(handles)} capabilities, and no reply's record names them")
            else:
                replier, named = self.reply
                if len(handles) != len(named):
                    self.disagree(call, f"the reply to {self.name(who)} carried {len(named)} capabilities and {len(handles)} arrived")
                self.pass_on(call, replier, who, named, handles, "a reply")
                self.tally["replies"] += 1
        self.pending, self.reply, self.delivered = None, None, False

    def made(self, call, who, status, body):
        image, name, handle, passed = body[:4]
        passes = [(body[4 + 2 * n], body[5 + 2 * n]) for n in range(passed)]
        if status != 0:
            self.tally["refused"] += 1
            return
        self.tally["accepted"]["create-unit"] = self.tally["accepted"].get("create-unit", 0) + 1
        self.needs(call, who, image, "create-unit from the image", kind=MEMORY, rights=READ)
        if name != NO_HANDLE:
            self.needs(call, who, name, "create-unit naming a lineage identity", kind=NAME_LINEAGE)
        unit = self.next_unit
        self.next_unit += 1
        self.makers[unit] = who
        object_ = Object(UNIT, who)
        object_.unit = unit
        own = self.add(who, handle, object_, READ | END | CREATE, None)
        self.tally["units made"] += 1
        expected = {}
        for index, (named, rights) in enumerate(passes):
            if named == ITSELF:
                if rights & ~(READ | CREATE):
                    self.breach(call, f"{self.name(who)} made a unit and passed it itself with {rights_named(rights)}: more than read and create")
                self.add(unit, index, object_, rights, own)
                expected[index] = rights
                continue
            source = self.needs(call, who, named, "create-unit passing", rights=rights)
            known = self.held(who, named)
            self.add(unit, index, known.object if known else None, rights, known if source is not None else None, known.label if known else None)
            if known is None or known.object is None or known.object.alive:
                expected[index] = rights
        at = 4 + 2 * passed
        if len(body) > at and body[at]:
            accepted = body[at + 1]
            said = {body[at + 2 + 2 * n]: body[at + 3 + 2 * n] for n in range((len(body) - at - 2) // 2)}
            self.tally["units that reported"] += 1
            self.compare(call, unit, expected, said, accepted == len(said))

    def report(self, call, who, body, number):
        tried, accepted = body[0], body[1]
        said = {body[2 + 2 * n]: body[3 + 2 * n] for n in range((len(body) - 2) // 2)}
        if self.lie is not None and self.lie[0] == number and said:
            handle = sorted(said)[len(said) // 2]
            if self.lie[1] == "right":
                bit = next(1 << n for n in range(7) if not said[handle] >> n & 1)
                said[handle] |= bit
                self.lied = f"report {number}, of {NAMES[who]} after call {call}: the right {rights_named(bit)} added to the handle {handle:#x}"
            else:
                extra = max(said) + 0x1_0000_0001
                said[extra] = 0
                self.lied = f"report {number}, of {NAMES[who]} after call {call}: the handle {extra:#x} added, with no right"
        expected = {
            handle: capability.rights
            for handle, capability in self.tables.get(who, {}).items()
            if capability.object is None or capability.object.alive
        }
        self.tally["reports"] += 1
        self.tally["handles reported"] += accepted
        self.tally["handles tried"] += tried
        self.compare(call, who, expected, said, accepted == len(said))

    def compare(self, call, unit, expected, said, whole):
        who = self.name(unit)
        for handle, rights in said.items():
            if handle not in expected:
                self.breach(call, f"{who}'s handle {handle:#x} was accepted, with {rights_named(rights)}; the model has no capability there, or one whose object is destroyed")
            elif rights & ~expected[handle]:
                self.breach(call, f"{who}'s handle {handle:#x} accepted {rights_named(rights)}; the model has there {rights_named(expected[handle])}")
            elif rights != expected[handle]:
                self.disagree(call, f"{who}'s handle {handle:#x} accepted {rights_named(rights)} alone; the model has there {rights_named(expected[handle])}")
        if whole:
            for handle in expected:
                if handle not in said:
                    self.disagree(call, f"{who}'s handle {handle:#x} was not accepted; the model has there a capability with {rights_named(expected[handle])}")


def words_of(log):
    """The log's words, and whether their sum is the one the unit's line gives."""
    count = log["words"]
    if len(log["bytes"]) != 8 * count:
        return None, f"the log as read has {len(log['bytes']) // 8} words, not the {count} the unit's line says"
    words = struct.unpack(f"<{count}Q", log["bytes"])
    total, mask = 0, 2**64 - 1
    for word in words:
        total = ((total << 1 | total >> 63) & mask) ^ word
    if total != log["sum"]:
        return None, f"the log as read sums to {total:016x}, not to the {log['sum']:016x} of the unit's line: it was not read whole"
    return words, None
