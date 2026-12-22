"""How the scenarios of specs/BEHAVIOUR-SPECS.md are run (its header, "How a scenario is run").

A feature's area names a test unit. The kernel is booted in QEMU once with that unit as its
first unit; the unit runs every scenario of the area and writes one line for each to the
console, `BS-n: passed` or `BS-n: FAILED: <what was observed>`. A scenario here passes or
fails by the line its tag `@BS-n` names. An outline whose rows each have much to do has a line
for each row, `BS-n [<row>]: passed`, and a row passes or fails by its own.

The test unit `memory` needs the addresses of the kernel's image and of its map of physical
memory, which the kernel writes to the serial port at boot and a unit cannot read. So that
unit is booted twice: once to read the kernel's lines, the unit ending at once since it was
told nothing; then, with the addresses written into a copy of its image, for the run whose
lines count (`Run.tell`).

The machine of `memory` has its memory in a file (QEMU's `memory-backend-file`, shared), so
that what the whole of it held when the kernel left QEMU, the first unit having ended, can be
searched afterwards: BS-18's last step (`Run.search`). The file is in /dev/shm and is removed
once searched.

A scenario whose `Given` is "a build with test seams" is judged by another boot of its area's
unit, with the kernel built with the feature `test-seams` (test/run.sh builds it apart, under
code/target/seams): its logs are `<unit>.seams.log` and so on. The unit finds out which kernel
it runs on and, with seams, runs the scenarios that need one.

Beside each serial log, `<unit>.times` gives the seconds from the machine's start at which
each line arrived, by the host's raw clock (`CLOCK_MONOTONIC_RAW`): the kernel's second is the
processor's, and the host's other clocks are corrected from second to second, here by 1 %.

A run of an area fails if a step of one of its scenarios is undefined, or a scenario was
neither passed nor failed (`after_feature`): a step whose wording no longer matches the specs
leaves its scenario unjudged, and that must not pass for a run.

The test unit `faults` has two boots that end with the kernel stopped (FS-49), and no unit left
to write what it saw: BS-64, on the kernel with test seams, and BS-77, on the kernel without,
its image told to run that scenario alone (`ALONE`). Such a machine is watched from outside
(`Watch`): it has no exit device, so that after a panic it stays, halted, to be looked at; its
memory is a file, in which the host finds the page `a` counts in, by the mark the unit wrote to
the console, and reads the count before the panic and for 1.5 s after it; and for BS-77 the
host raises the non-maskable interrupt through QEMU's monitor. Then the host stops the machine.

The test unit `hostile` (area 1.8) has seven boots. One on the kernel without test seams, for
every scenario that needs none: its machine's memory is a file too, out of which the host
copies the log of BS-50 while the machine runs, when the unit's line says the log is whole
(`Run.peek`); the model of authority then reads it (steps/authority.py). One on the kernel
with test seams, for BS-79. And one for each row of BS-53 and of BS-60 (`ALONE_ROWS`), on the
kernel with test seams, the image told which row: each ends with the kernel stopped and is
watched as BS-64's is. BS-61 needs no boot: it reads the kernel's source (tools/kernel_audit.py).

Environment:
    DROMOS_TEST_SEED      the seed of BS-48 (area 1.7), and of the seeded scenarios of area 1.8, to repeat a run;
                          default one drawn in the run
    DROMOS_TEST_ONLY      a scenario's number: `hostile` (area 1.8) runs that scenario alone, of those its boot runs
    DROMOS_TEST_FIRST_CALL  the call BS-48 begins with, to come at once to one a run stopped at; default 0
    QEMU                  the emulator, default qemu-system-x86_64
    DROMOS_TEST_TIMEOUT   seconds a boot may take, default 120, 1200 for `memory` and `stamp`, 300 for `quotas`, 900 for `faults`, 2400 for `hostile`
    DROMOS_TEST_LOGS      where the serial logs are kept, default code/target/test-logs
"""

import os
import re
import mmap
import shutil
import socket
import struct
import subprocess
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BUILT = ROOT / "code" / "target" / "x86_64-unknown-none" / "debug"
# The kernel with the system call `test-seam`, built apart.
BUILT_WITH_SEAMS = ROOT / "code" / "target" / "seams" / "x86_64-unknown-none" / "debug"
SEAMS = "a build with test seams"

# The test unit of each area: code/test-units/src/bin/<unit>.rs.
UNITS = {
    "area-1.1": "units",
    "area-1.2": "capabilities",
    "area-1.3": "memory",
    "area-1.4": "calls",
    "area-1.5": "quotas",
    "area-1.6": "stamp",
    "area-1.7": "faults",
    "area-1.8": "hostile",
}

# The units that make tens of thousands of units, or spin for tens of seconds: seconds a boot
# of theirs may take.
TIMEOUTS = {"memory": 1200, "quotas": 300, "stamp": 1200, "faults": 900, "hostile": 2400}

# The scenarios judged by a boot of their own, of the kernel without test seams: the unit and
# the scenario's number, and what the boot is called. The unit's image is told the number.
ALONE = {("faults", 77): "nmi"}
# The rows of an outline judged each by a boot of its own, of the kernel with test seams: the
# unit, the scenario's number and the row's first cell; what the boot is called, and what the
# unit's image is told (code/test-units/src/bin/hostile/main.rs, `HOSTILE_TOLD`).
ALONE_ROWS = {
    ("hostile", 53, "jump to"): ("jump", 531),
    ("hostile", 53, "read outside its copying routine"): ("read", 532),
    ("hostile", 60, "an arithmetic overflow"): ("overflow", 601),
    ("hostile", 60, "an index out of bounds"): ("index", 602),
    ("hostile", 60, "a stack overflow"): ("stack", 603),
}
# `HOSTILE_TOLD`: the mark, then the row to run alone (0 for none) and a seed (0: drawn in the run).
HOSTILE_MARK = struct.pack("<QQ", 0x736F_683A_736F_6D64, 0x3A3A_646C_6F74_656C)
# The line by which `hostile` says that BS-50's log is whole: the mark on each of its pages,
# how many pages and words, a sum over the words, the seed, the calls, and the units' ids.
LOG_CLOSED = re.compile(
    r"^hostile: BS-50 log ([0-9a-f]{16})([0-9a-f]{16}) pages (\d+) words (\d+) sum ([0-9a-f]{16}) seed (\d+) "
    r"calls (\d+) units (\d+) (\d+) (\d+) (\d+) (\d+)$"
)
# Of a page of that log, the words that are the page's own: the mark, its number, a count.
LOG_PAGE_OWN = 4
# `FAULTS_TOLD` of code/test-units/src/bin/faults.rs: the mark, then the scenario to run alone
# (0 for none), the seed of BS-48 (0 for one drawn in the run), and the call BS-48 begins with.
FAULTS_MARK = struct.pack("<QQ", 0x7461_663A_736F_6D64, 0x3A3A_646C_6F74_6C75)
# The boots that end with the kernel stopped, and the line after which the host raises a
# non-maskable interrupt, if it is to.
STOPPED = {"faults.seams": None, "faults.nmi": "faults: BS-77 t waits for a fault message of a"}
STOPPED.update({f"hostile.{name}": None for name, _ in ALONE_ROWS.values()})
# The line by which the unit says which page `a` counts in: two numbers it wrote, every bit of
# each turned, to the page's slots 120 and 121; the count is in slot 16 (code/test-units/src/lib.rs, `slot::COUNT`).
MARKED = re.compile(r"^(?:faults|hostile): BS-(\d+) \w+ counts in the page marked ([0-9a-f]{16})([0-9a-f]{16})$")
MARK_SLOT, COUNT_SLOT = 120, 16

# The units that are told the kernel's image addresses.
TOLD = {"memory"}

# The units whose machine's memory is searched once the first unit has ended, and for what:
# BS-18's pattern, 0xD0D0CAFE, as the unit writes it, in words of 32 bits, the low byte first.
SEARCHED = {"memory": bytes([0xFE, 0xCA, 0xD0, 0xD0])}
MEMORY = 256 * 1024 * 1024

# What the kernel writes of its image when the first unit ends.
UNCHANGED = "dromos: kernel image unchanged"
CHANGED = "dromos: kernel image CHANGED"

LINE = re.compile(r"^BS-(\d+)(?: \[([^\]]*)\])?: (passed|FAILED: .*)$")
ENDED = "dromos: the first unit ended"
# What the kernel writes at boot when it could not establish the rate of the processor's clock.
UNTRUSTED = "the processor's clock is NOT TO BE TRUSTED"
PANIC = "dromos: panic"
EXIT_ENDED = 33
EXIT_PANIC = 35

# The kernel's lines at boot, `kernel image: 0x… to 0x…` and `kernel map of physical memory:
# 0x… to 0x…`, each a start and the address after the last; and what the unit says it was told.
REPORTED = re.compile(r"^(?:dromos: )?kernel image: (.*)$")
REPORTED_MAP = re.compile(r"^(?:dromos: )?kernel map of physical memory: (.*)$")
RANGE = re.compile(r"(0x[0-9a-fA-F]+) to (0x[0-9a-fA-F]+)")
SAYS_TOLD = re.compile(r"^memory: told the kernel's image: (0x[0-9a-f]+) to (0x[0-9a-f]+)$")
SAYS_TOLD_MAP = re.compile(r"^memory: told the kernel's map of physical memory: (0x[0-9a-f]+) to (0x[0-9a-f]+)$")
# `KERNEL_IMAGE_TOLD` of code/test-units/src/bin/memory.rs: the mark, then whether it was told
# (1), the number of ranges of the image, four ranges, and the map of physical memory:
# whether it was reported, its start and its end.
TOLD_MARK = struct.pack("<QQ", 0x6B3A_736F_6D6F_7264, 0x3A3A_6567_616D_693A)
TOLD_RANGES = 4
UPPER_HALF = 0xFFFF_8000_0000_0000


def clock():
    """The host's seconds, uncorrected."""
    return time.clock_gettime(time.CLOCK_MONOTONIC_RAW)


def reported(log, wording=REPORTED):
    """The ranges of the kernel's image, or of what `wording` names, as its boot line gives them."""
    for line in log.splitlines():
        match = wording.match(line.strip())
        if match:
            return [(int(start, 16), int(end, 16)) for start, end in RANGE.findall(match.group(1))]
    return []


def loaded_segments(path):
    """The address ranges an ELF executable's headers say are loaded."""
    data = path.read_bytes()
    if data[:4] != b"\x7fELF" or data[4] != 2:
        return []
    (headers,) = struct.unpack_from("<Q", data, 0x20)
    size, count = struct.unpack_from("<HH", data, 0x36)
    segments = []
    for n in range(count):
        kind, _, _, address, _, _, bytes_, _ = struct.unpack_from("<IIQQQQQQ", data, headers + n * size)
        if kind == 1 and bytes_:
            segments.append((address, address + bytes_))
    return segments


class Watch:
    """A machine that is to end with the kernel stopped, watched from outside: what the host
    read of `a`'s count in the machine's memory and when, when the panic line arrived, and
    what the serial port carried after it. Times are seconds from the machine's start."""

    # How long the count is read after the panic line, and how long the host waits for a panic
    # after it raised the interrupt, or for anything after the first unit ended.
    AFTER = 1.5
    NO_PANIC = 10.0
    # How long it waits for a panic, or for the unit to say it waits, once the page is marked.
    NOTHING = 30.0

    def __init__(self, memory, monitor, nmi_after):
        self.memory = memory
        self.monitor = monitor
        self.nmi_after = nmi_after
        self.lock = threading.Lock()
        self.map = None
        self.marked = None
        self.marked_at = None
        self.find_seconds = None
        self.found = 0
        self.where = None
        self.samples = []
        self.asked_at = None
        self.nmi_at = None
        self.nmi_error = None
        self.panic_at = None
        self.panic_line = None
        self.after = []
        self.ended_at = None
        self.done = False
        self.why_done = None

    def line(self, at, text):
        """A line arrived: called by the thread that reads the serial port."""
        text = text.strip()
        with self.lock:
            if self.panic_at is not None:
                if text:
                    self.after.append((at, text))
                return
            if text.startswith(PANIC):
                self.panic_at, self.panic_line = at, text
                self.sample(at)
                return
            match = MARKED.match(text)
            if match and self.where is None:
                self.marked, self.marked_at = int(match.group(1)), at
                turned = [int(match.group(n), 16) ^ 0xFFFF_FFFF_FFFF_FFFF for n in (2, 3)]
                self.find(struct.pack("<QQ", *turned))
                self.sample(at)
            if self.nmi_after is not None and text == self.nmi_after and self.asked_at is None:
                self.asked_at = at
            if text.startswith(ENDED):
                self.ended_at = at

    def find(self, mark):
        """Where the count is in the machine's memory: the page that holds the mark, once.
        Only the mark's slot of each page is looked at: a search of every byte took up to
        half a second on a busy host, in which the unit went on and the kernel was stopped
        before the host had read the count twice."""
        began = clock()
        with open(self.memory, "rb") as file:
            self.map = mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ)
        first = None
        for at in range(MARK_SLOT * 8, len(self.map), 4096):
            if self.map[at:at + len(mark)] == mark:
                self.found += 1
                first = at if first is None else first
        if self.found == 1:
            self.where = first + (COUNT_SLOT - MARK_SLOT) * 8
        self.find_seconds = clock() - began

    def sample(self, at):
        if self.where is not None:
            self.samples.append((at, struct.unpack_from("<Q", self.map, self.where)[0]))

    def tick(self, at):
        """Called every 20 ms while the machine runs."""
        with self.lock:
            self.sample(at)
            # The interrupt is raised half a second after `t` said it waits: `a` alone runs then.
            if self.asked_at is not None and self.nmi_at is None and self.nmi_error is None and at - self.asked_at >= 0.5:
                try:
                    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as monitor:
                        monitor.settimeout(2)
                        monitor.connect(self.monitor)
                        monitor.recv(4096)
                        monitor.sendall(b"nmi\n")
                        time.sleep(0.1)
                    self.nmi_at = at
                except OSError as error:
                    self.nmi_error = f"the interrupt could not be raised through QEMU's monitor: {error}"
            if self.panic_at is not None and at - self.panic_at >= self.AFTER:
                self.why_done = "the kernel panicked"
            elif self.panic_at is None and self.nmi_at is not None and at - self.nmi_at >= self.NO_PANIC:
                self.why_done = f"no panic line came in {self.NO_PANIC:g} s after the interrupt was raised"
            elif self.nmi_error:
                self.why_done = self.nmi_error
            elif self.panic_at is None and self.ended_at is not None and at - self.ended_at >= 0.5:
                self.why_done = "the first unit ended, and the kernel did not panic"
            elif self.panic_at is None and self.nmi_at is None and self.marked_at is not None and at - self.marked_at >= self.NOTHING:
                self.why_done = f"no panic line came in {self.NOTHING:g} s after the unit said which page a counts in"
            self.done = self.why_done is not None

    def before(self):
        """The counts read before the panic line arrived."""
        return [count for at, count in self.samples if self.panic_at is None or at < self.panic_at]

    def afterwards(self):
        """The counts read from the panic line's arrival on, each with its time."""
        return [(at, count) for at, count in self.samples if self.panic_at is not None and at >= self.panic_at]


class Run:
    """One boot of the kernel with a test unit, and what it wrote to the serial port."""

    def __init__(self, unit, seams=False, alone=None):
        self.unit = unit
        # Whether the kernel is the one built with test seams, and the name of the run's files.
        self.seams = seams
        # The scenario the unit is told to run alone, as `ALONE` names its boot; or None.
        self.alone = alone
        self.name = f"{unit}.{alone}" if alone else f"{unit}.seams" if seams else unit
        # BS-50's log, as the host read it out of the machine's memory when the unit said it
        # was whole: what the unit's line says of it, and the bytes of its pages in order.
        self.authority = None
        self.authority_error = None
        # How the machine was watched, when it is one that is to end with the kernel stopped.
        self.watch = None
        self.kernel = (BUILT_WITH_SEAMS if seams else BUILT) / "dromos-kernel"
        self.log = ""
        self.log_path = None
        self.exit_code = None
        self.timed_out = False
        self.error = None
        self.lines = {}
        self.times = []
        self.seconds = None
        # What the kernel reported of its image in this boot, and what the unit says it was told.
        self.reported = []
        self.told = []
        self.reported_map = []
        self.told_map = []
        # The search of the machine's memory once the first unit ended: the bytes searched,
        # how often the pattern was found and where first, whether the memory holds what was
        # loaded into it, whether the unit's image as booted holds the pattern, and the seconds.
        self.searched = None
        self.found = 0
        self.found_at = []
        self.holds_loaded = False
        self.in_image = 0
        self.search_seconds = None

    def peek(self, memory, text):
        """Called for each line of a boot whose machine's memory the host may read while it
        runs: when the unit says BS-50's log is whole, the log's pages are found in the
        memory, by the mark each begins with, and copied in the order of their numbers. The
        unit keeps the log for 1.5 s of its own running from that line on."""
        match = LOG_CLOSED.match(text.strip())
        if not match or self.authority is not None:
            return
        try:
            mark = struct.pack("<QQ", int(match.group(1), 16), int(match.group(2), 16))
            pages, words = int(match.group(3)), int(match.group(4))
            found = {}
            with open(memory, "rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as all_of_it:
                for at in range(0, len(all_of_it), 4096):
                    if all_of_it[at:at + 16] == mark:
                        (number,) = struct.unpack_from("<Q", all_of_it, at + 16)
                        found.setdefault(number, all_of_it[at + 8 * LOG_PAGE_OWN:at + 4096])
            needed = -(-words // (512 - LOG_PAGE_OWN))
            missing = [number for number in range(needed) if number not in found]
            if missing:
                self.authority_error = (
                    f"{len(missing)} of the log's {needed} pages in use were not found in the machine's memory, "
                    f"the first page {missing[0]}"
                )
                return
            self.authority = {
                "pages": pages, "words": words, "sum": int(match.group(5), 16), "seed": int(match.group(6)),
                "calls": int(match.group(7)), "units": [int(match.group(n)) for n in range(8, 13)],
                "bytes": b"".join(found[number] for number in range(needed))[:8 * words],
            }
        except (OSError, ValueError, struct.error) as error:
            self.authority_error = f"the log could not be read out of the machine's memory: {error}"

    def machine(self, first, log_path, timeout, memory=None, watch=None, peek=False):
        """Boots the kernel with `first` as its first unit: the serial log, QEMU's exit code,
        whether it was stopped at the timeout, and when each line arrived. With `memory`, the
        machine's memory is that file, which holds it as it was when QEMU was left. With
        `watch`, the machine has a monitor and no exit device, each line goes to the watch as
        it arrives, and the machine is stopped when the watch says it has seen enough."""
        machine_is = "q35"
        kept = []
        if memory is not None:
            machine_is = "q35,memory-backend=memory"
            kept = ["-object", f"memory-backend-file,id=memory,size={MEMORY},mem-path={memory},share=on"]
        command = [
            os.environ.get("QEMU", "qemu-system-x86_64"),
            "-machine", machine_is, *kept, "-m", "256M", "-display", "none", "-nic", "none", "-no-reboot",
            "-serial", "stdio",
            "-kernel", str(self.kernel), "-initrd", str(first),
            "-append", "dromos.test",
        ]
        if watch is None:
            command += ["-device", "isa-debug-exit,iobase=0xf4,iosize=0x04"]
        else:
            command += ["-monitor", f"unix:{watch.monitor},server,nowait"]
        command += ["-enable-kvm", "-cpu", "host"] if os.access("/dev/kvm", os.W_OK) else ["-cpu", "max"]
        times = []
        timed_out = False
        started = clock()
        with open(log_path, "wb") as log:
            machine = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

            def read():
                for raw in machine.stdout:
                    log.write(raw)
                    log.flush()
                    at = clock() - started
                    text = raw.decode("utf-8", errors="replace").rstrip()
                    times.append((at, text))
                    if watch is not None:
                        watch.line(at, text)
                    if peek:
                        self.peek(memory, text)

            reader = threading.Thread(target=read, daemon=True)
            reader.start()
            if watch is None:
                try:
                    exit_code = machine.wait(timeout=timeout)
                except subprocess.TimeoutExpired:
                    timed_out = True
                    machine.kill()
                    exit_code = machine.wait()
            else:
                while True:
                    try:
                        exit_code = machine.wait(timeout=0.02)
                        break
                    except subprocess.TimeoutExpired:
                        watch.tick(clock() - started)
                        timed_out = not watch.done and clock() - started > timeout
                        if watch.done or timed_out:
                            machine.kill()
                            exit_code = machine.wait()
                            break
            reader.join(timeout=10)
        log_text = log_path.read_bytes().decode("utf-8", errors="replace")
        return log_text, exit_code, timed_out, times, clock() - started

    def tell(self, built, logs):
        """A copy of the unit's image that holds the addresses of the kernel's image and of its
        map of physical memory, as the kernel reports them in a boot with the unit as built."""
        log, _, _, _, _ = self.machine(built, logs / f"{self.name}.asked.log", 60)
        ranges = reported(log)[:TOLD_RANGES]
        physical = reported(log, REPORTED_MAP)[:1]
        image = built.read_bytes()
        if image.count(TOLD_MARK) != 1:
            self.error = f"{built} holds the mark of KERNEL_IMAGE_TOLD {image.count(TOLD_MARK)} times, not once"
            return None
        at = image.index(TOLD_MARK) + len(TOLD_MARK)
        words = [1, len(ranges)]
        for start, end in ranges + [(0, 0)] * (TOLD_RANGES - len(ranges)):
            words += [start, end]
        words += [len(physical), *(physical[0] if physical else (0, 0))]
        told = struct.pack(f"<{len(words)}Q", *words)
        path = logs / f"{self.name}.told"
        path.write_bytes(image[:at] + told + image[at + len(told):])
        return path

    def tell_hostile(self, built, logs):
        """The image of `hostile`, or a copy that is told the row to run alone and a seed."""
        alone = next(
            (code for (unit, _, _), (name, code) in ALONE_ROWS.items() if unit == self.unit and name == self.alone), 0
        )
        alone = alone or int(os.environ.get("DROMOS_TEST_ONLY", "0"), 0)
        seed = int(os.environ.get("DROMOS_TEST_SEED", "0"), 0)
        if not alone and not seed:
            return built
        image = built.read_bytes()
        if image.count(HOSTILE_MARK) != 1:
            self.error = f"{built} holds the mark of HOSTILE_TOLD {image.count(HOSTILE_MARK)} times, not once"
            return None
        at = image.index(HOSTILE_MARK) + len(HOSTILE_MARK)
        told = struct.pack("<QQ", alone, seed)
        path = logs / f"{self.name}.told"
        path.write_bytes(image[:at] + told + image[at + len(told):])
        return path

    def tell_faults(self, built, logs):
        """The image of `faults`, or a copy that is told the scenario to run alone and the seed
        of BS-48, when there is one of them to tell."""
        alone = next((number for (unit, number), name in ALONE.items() if unit == self.unit and name == self.alone), 0)
        seed = int(os.environ.get("DROMOS_TEST_SEED", "0"), 0)
        first_call = int(os.environ.get("DROMOS_TEST_FIRST_CALL", "0"), 0)
        if not alone and not seed and not first_call:
            return built
        image = built.read_bytes()
        if image.count(FAULTS_MARK) != 1:
            self.error = f"{built} holds the mark of FAULTS_TOLD {image.count(FAULTS_MARK)} times, not once"
            return None
        at = image.index(FAULTS_MARK) + len(FAULTS_MARK)
        told = struct.pack("<QQQ", alone, seed, first_call)
        path = logs / f"{self.name}.told"
        path.write_bytes(image[:at] + told + image[at + len(told):])
        return path

    def boot(self):
        first = BUILT / self.unit
        for path in (self.kernel, first):
            if not path.is_file():
                self.error = f"{path} is not built"
                return
        logs = Path(os.environ.get("DROMOS_TEST_LOGS", ROOT / "code" / "target" / "test-logs"))
        logs.mkdir(parents=True, exist_ok=True)
        self.log_path = logs / f"{self.name}.log"
        timeout = float(os.environ.get("DROMOS_TEST_TIMEOUT", TIMEOUTS.get(self.unit, 120)))
        try:
            if self.unit in TOLD:
                first = self.tell(first, logs)
                if first is None:
                    return
            if self.unit == "faults":
                first = self.tell_faults(first, logs)
                if first is None:
                    return
            if self.unit == "hostile":
                first = self.tell_hostile(first, logs)
                if first is None:
                    return
            memory = None
            shared = "/dev/shm" if os.path.isdir("/dev/shm") else None
            # The boot of `hostile` that runs BS-50: its memory is read while it runs.
            peek = self.unit == "hostile" and not self.seams and not self.alone
            if (self.unit in SEARCHED and not self.seams) or self.name in STOPPED or peek:
                handle, memory = tempfile.mkstemp(prefix=f"dromos-{self.unit}-", suffix=".memory", dir=shared)
                os.close(handle)
            beside = None
            if self.name in STOPPED:
                # The monitor's socket, where sockets can be: not on a Windows drive.
                beside = tempfile.mkdtemp(prefix=f"dromos-{self.unit}-", dir=shared)
                self.watch = Watch(memory, os.path.join(beside, "monitor"), STOPPED[self.name])
            try:
                self.log, self.exit_code, self.timed_out, self.times, self.seconds = self.machine(
                    first, self.log_path, timeout, memory, self.watch, peek
                )
                if memory is not None and self.watch is None and self.unit in SEARCHED:
                    self.search(Path(memory), SEARCHED[self.unit], first)
            finally:
                if self.watch is not None and self.watch.map is not None:
                    self.watch.map.close()
                    self.watch.map = None
                if memory is not None:
                    os.unlink(memory)
                if beside is not None:
                    shutil.rmtree(beside, ignore_errors=True)
        except OSError as error:
            self.error = f"QEMU could not be started, or its memory not read: {error}"
            return
        (logs / f"{self.name}.times").write_text(
            "".join(f"{at:9.3f}  {line}\n" for at, line in self.times), encoding="utf-8"
        )
        self.reported = reported(self.log)
        self.reported_map = reported(self.log, REPORTED_MAP)
        for line in self.log.splitlines():
            line = line.strip()
            match = LINE.match(line)
            if match:
                self.lines.setdefault((int(match.group(1)), match.group(2)), []).append(match.group(3))
            match = SAYS_TOLD.match(line)
            if match:
                self.told.append((int(match.group(1), 16), int(match.group(2), 16)))
            match = SAYS_TOLD_MAP.match(line)
            if match:
                self.told_map.append((int(match.group(1), 16), int(match.group(2), 16)))

    def search(self, memory, pattern, first):
        """Searches the whole of the machine's memory, as QEMU left it, for `pattern`, at every
        offset of a byte. So that an empty file is not taken for clean memory, it also looks
        for what was loaded into the machine: the start of a segment of the kernel, or the
        mark in the unit's image."""
        started = time.monotonic()
        image = first.read_bytes()
        self.in_image = image.count(pattern)
        self.searched = memory.stat().st_size
        if self.searched:
            with open(memory, "rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as all_of_it:
                at = all_of_it.find(pattern)
                while at != -1:
                    self.found += 1
                    if len(self.found_at) < 8:
                        self.found_at.append(at)
                    at = all_of_it.find(pattern, at + 1)
                loaded = [TOLD_MARK] + loaded_starts(self.kernel)
                self.holds_loaded = any(all_of_it.find(those) != -1 for those in loaded)
        self.search_seconds = time.monotonic() - started

    def how_it_ended(self):
        if self.error:
            return self.error
        if self.timed_out:
            return "the machine was stopped at the timeout"
        if self.watch is not None and self.watch.done:
            return f"the machine was watched and then stopped by the test: {self.watch.why_done}"
        if PANIC in self.log or self.exit_code == EXIT_PANIC:
            return f"the kernel panicked (QEMU exit code {self.exit_code})"
        if self.exit_code == EXIT_ENDED and ENDED in self.log:
            return "the first unit ended"
        return f"QEMU exit code {self.exit_code}"

    def how_long(self):
        """The seconds each scenario's line came after the line before it."""
        took = []
        before = next((at for at, line in self.times if line.startswith("dromos: first unit started")), 0.0)
        for at, line in self.times:
            match = LINE.match(line.strip())
            if match:
                row = f" [{match.group(2)}]" if match.group(2) else ""
                took.append(f"BS-{match.group(1)}{row} {at - before:.1f} s")
                before = at
        return ", ".join(took)

    def tail(self, count=5):
        lines = self.log.splitlines()[-count:]
        return "\n".join("    | " + line for line in lines)

    def require_booted(self):
        """The kernel started the test unit: it wrote at least one line of a scenario."""
        assert not self.error, self.error
        untrusted = [line for line in self.log.splitlines() if UNTRUSTED in line]
        assert not untrusted, f"the kernel wrote `{untrusted[0].strip()}`\n    log: {self.log_path}"
        # A machine that is to end with the kernel stopped has no scenario's line when it does:
        # there the unit's line that marks the page `a` counts in shows that it ran.
        assert self.lines or (self.watch is not None and self.watch.marked is not None), (
            f"the test unit {self.unit} wrote no scenario's line; {self.how_it_ended()}\n"
            f"{self.tail()}\n    log: {self.log_path}"
        )

    def require_passed(self, number, row=None):
        self.require_booted()
        name = f"BS-{number} [{row}]" if row else f"BS-{number}"
        written = self.lines.get((number, row), [])
        assert written, (
            f"the test unit {self.unit} wrote no line for {name}; {self.how_it_ended()}\n"
            f"{self.tail()}\n    log: {self.log_path}"
        )
        assert len(written) == 1, f"{name} has {len(written)} lines, not one: {written}"
        assert written[0] == "passed", f"{name}: {written[0]}\n    log: {self.log_path}"

    def require_image_reported(self):
        """The kernel reported the addresses of its image and of its map of physical memory at
        boot, they are what the unit was told, and the image's hold every segment of the
        kernel's executable that is loaded in the upper half."""
        self.require_booted()
        assert self.reported_map, (
            f"the kernel wrote no line `kernel map of physical memory: 0x… to 0x…` at boot\n    log: {self.log_path}"
        )
        assert self.told_map == self.reported_map, (
            f"the kernel reported its map of physical memory at {ranges(self.reported_map)}, and the test unit "
            f"says it was told {ranges(self.told_map) or 'nothing'}\n    log: {self.log_path}"
        )
        assert self.reported, f"the kernel wrote no line `kernel image: 0x… to 0x…` at boot\n    log: {self.log_path}"
        assert self.told == self.reported, (
            f"the kernel reported its image at {ranges(self.reported)}, and the test unit says it was told "
            f"{ranges(self.told) or 'nothing'}\n    log: {self.log_path}"
        )
        for start, end in loaded_segments(self.kernel):
            if start >= UPPER_HALF:
                assert any(low <= start and end <= high for low, high in self.reported), (
                    f"the kernel's executable loads {start:#x} to {end:#x}, which the image it reported, "
                    f"{ranges(self.reported)}, does not hold"
                )


    def require_seams(self):
        """The run is of the kernel built with test seams."""
        assert self.seams, "the scenario is judged by a boot of the kernel without test seams"
        assert not self.error, self.error

    def require_image_unchanged(self):
        """The kernel wrote, when the first unit ended, that its image is unchanged."""
        self.require_booted()
        lines = [line.strip() for line in self.log.splitlines()]
        assert CHANGED not in lines, f"the kernel wrote `{CHANGED}`\n    log: {self.log_path}"
        assert UNCHANGED in lines, (
            f"the kernel did not write `{UNCHANGED}`; {self.how_it_ended()}\n{self.tail()}\n    log: {self.log_path}"
        )
        last = max((n for n, line in enumerate(lines) if LINE.match(line)), default=-1)
        assert lines.index(UNCHANGED) > last, (
            f"the kernel wrote `{UNCHANGED}` before the test unit's last scenario\n    log: {self.log_path}"
        )

    def require_pattern_nowhere(self):
        """The first unit ended, and the pattern is nowhere in the machine's memory as it was
        then: all of it, searched at every offset of a byte."""
        self.require_booted()
        assert self.how_it_ended() == "the first unit ended", (
            f"t has not ended: {self.how_it_ended()}\n{self.tail()}\n    log: {self.log_path}"
        )
        assert self.searched == MEMORY, (
            f"the machine's memory was not kept whole: {self.searched} bytes of {MEMORY}"
        )
        assert self.holds_loaded, (
            "what was kept as the machine's memory holds neither the start of a segment of the kernel "
            "nor the mark of the test unit's image: it is not that memory"
        )
        pattern = SEARCHED[self.unit].hex()
        where = ", ".join(f"{at:#x}" for at in self.found_at)
        constant = (
            f"; the test unit's image itself holds it {self.in_image} times, as a constant" if self.in_image else ""
        )
        assert self.found == 0, (
            f"the pattern (the bytes {pattern}) is {self.found} times in the machine's memory once t has ended; "
            f"the first at the physical addresses {where}{constant}"
        )


def loaded_starts(path, count=64):
    """The first bytes of each segment an ELF executable loads, where they are not all zero."""
    data = path.read_bytes()
    if data[:4] != b"\x7fELF" or data[4] != 2:
        return []
    (headers,) = struct.unpack_from("<Q", data, 0x20)
    size, number = struct.unpack_from("<HH", data, 0x36)
    starts = []
    for n in range(number):
        kind, _, offset, _, _, in_file, _, _ = struct.unpack_from("<IIQQQQQQ", data, headers + n * size)
        if kind == 1 and in_file >= count and any(data[offset:offset + count]):
            starts.append(data[offset:offset + count])
    return starts


def ranges(those):
    return ", ".join(f"{start:#x} to {end:#x}" for start, end in those)


def before_all(context):
    context.runs = {}


def run_of(context, unit, seams, alone=None):
    """The boot of `unit` on the kernel with or without test seams, or the boot of one scenario
    alone: made once, when first asked for."""
    if (unit, seams, alone) not in context.runs:
        run = Run(unit, seams, alone)
        run.boot()
        context.runs[unit, seams, alone] = run
        print(f"{run.name}: {run.how_it_ended()}; log: {run.log_path}")
        if run.seconds is not None:
            print(f"{run.name}: the machine ran {run.seconds:.1f} s: {run.how_long()}")
        if run.search_seconds is not None:
            print(
                f"{run.name}: the machine's memory, {run.searched} bytes, searched in {run.search_seconds:.2f} s: "
                f"the pattern {run.found} times"
            )
    return context.runs[unit, seams, alone]


def before_feature(context, feature):
    context.run = None
    context.unit = None
    area = next((tag for tag in feature.tags if tag.startswith("area-")), None)
    unit = UNITS.get(area)
    if unit is None or context.config.dry_run:
        return
    context.unit = unit
    context.run = run_of(context, unit, False)


def after_feature(context, feature):
    """Fails the run if a scenario of the area's feature was left unjudged."""
    if context.unit is None:
        return
    unjudged = []
    for scenario in feature.walk_scenarios():
        undefined = [step for step in scenario.steps if step.status.name == "undefined"]
        if undefined:
            unjudged.append(f"{scenario.name}: no step is defined for `{undefined[0].keyword} {undefined[0].name}`")
        elif scenario.status.name not in ("passed", "failed"):
            unjudged.append(f"{scenario.name}: {scenario.status.name}")
    assert not unjudged, "scenarios of the area were not judged:\n    " + "\n    ".join(unjudged)


def before_scenario(context, scenario):
    numbers = [int(tag[3:]) for tag in scenario.tags if re.fullmatch(r"BS-\d+", tag)]
    context.scenario_number = numbers[0] if len(numbers) == 1 else None
    # A scenario that asks for a build with test seams is judged by the boot of that kernel,
    # and one of `ALONE` by its own boot.
    if context.unit is not None:
        seams = any(step.step_type == "given" and step.name.startswith(SEAMS) for step in scenario.steps)
        alone = None if seams else ALONE.get((context.unit, context.scenario_number))
        # A row of an outline that has a boot of its own, on the kernel with test seams.
        row = getattr(scenario, "_row", None)
        first_cell = row.cells[0] if row is not None and row.cells else None
        if (context.unit, context.scenario_number, first_cell) in ALONE_ROWS:
            alone = ALONE_ROWS[context.unit, context.scenario_number, first_cell][0]
        context.run = run_of(context, context.unit, seams, alone)
