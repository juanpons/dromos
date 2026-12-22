//! The test unit of area 1.7, "Faults": BS-46, BS-47, BS-48, BS-62, BS-63, BS-64 and BS-77 of
//! specs/BEHAVIOUR-SPECS.md.
//!
//! And BS-78, added when BS-48's seeded run found its case.
//!
//! Booted as the first unit it is `t`: it runs each scenario and writes one console line for
//! it, `BS-n: passed` or `BS-n: FAILED: <what was observed>`, then `faults: done`. BS-46 is an
//! outline with a line for each row, `BS-46 [<does>]: …`.
//!
//! Three boots (test/features/environment.py):
//! - a kernel without test seams: every scenario but BS-64 and BS-77;
//! - a kernel with test seams: BS-64 alone, which ends with the kernel stopped;
//! - a kernel without, the image told to run BS-77 alone (`FAULTS_TOLD`), which ends with the
//!   kernel stopped too.
//!
//! BS-64 and BS-77 have no line when they go as the scenario says: no unit runs after a panic.
//! They are judged from outside the machine. `t` marks the page `a` counts in with two numbers
//! it writes to the console, by which the host finds the page in the machine's memory and
//! reads the count there, before the panic and for more than a second after it.
//!
//! "A bystander" (BS-47, BS-48) is a unit with a share of 10 that calls an endpoint of `t`
//! once every millisecond of its own running, numbering its calls. A second thread of `t`
//! answers: it checks that no number is missing, and at every hundredth call it takes a
//! reading while the bystander waits: the bystander's processor time and count. It writes a
//! mark, `~<n>`, whose arrival the host notes, then replies, then writes what it read:
//!
//!     faults: reading <code> <k> ~<n> <used ns> <count> <call>
//!
//! FS-35 is judged on the host from these (test/features/steps/faults.py). The same thread
//! receives the fault messages of the units these scenarios make, on the same endpoint, so
//! that `t` waits nowhere a wrong kernel could leave it for good: the bystander's calls keep
//! that `receive` returning, and `t`'s first thread only looks and yields.
//!
//! "System calls with seeded numbers and arguments" (BS-48) are made by `a`, the calls of
//! BS-63 by `b`, in the same way: the unit keeps in its page how many calls it has begun and
//! what each returned. A call can end the unit (`exit`), fault it, or leave it waiting for
//! good; `t` sees that, ends it if need be and creates it again, and the new one goes on with
//! the next call. Call number `i` is drawn from the seed and `i` alone, and from the handles
//! the kernel returned to that unit since it was created, so a seed repeats a run.
//! `a`'s seeded calls can name neither the page it counts in nor its address
//! (`page_out_of_reach`); should the page be written to all the same, `a` says after which call.
//!
//! In BS-48 `a` holds the console and writes whatever its seeded calls say: bytes of the
//! memory it was given to pass, which `t` filled from another seed. So that nothing `a` writes
//! can stand for a line of `t`'s: `t` begins each of its lines with a line end while `a` may
//! run, and writes a key, drawn where `a` cannot read it, before `a` exists and again beside
//! the scenario's line; the host takes the line only with the key.

#![no_std]
#![no_main]

use core::arch::asm;
use core::fmt::{self, Write as _};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use dromos_test_units::{
    Arrived, KNOCK, Outcome, PAGE_RIGHTS, PENDING, Page, ROLE_PAGE, SECOND, START_WAIT, Seeded, T, Why, call_numbers,
    create_faulting, facts_of, fail, kind_name, need, receive_numbers, reply_numbers, slot, status, status_name,
};
use unit::abi::{
    Call, CreateUnit, EVERY_LABEL, ITSELF, MOVE, Message, NO_HANDLE, PAGE, Pass, Receive, Refusal, Stamp, USER_END,
    UnitFacts, call, fault, first, right, seam, state,
};
use unit::{
    create_endpoint, create_unit, declassify, derive, drop_capability, end, exit, map, println, raw, read_unit, revoke,
    set_console, start_thread, test_seam, write_console, yield_now,
};

// ---- What a run can change -------------------------------------------------------------------

const MIB: u64 = 1024 * 1024;
const MILLISECOND: u64 = 1_000_000;
const QUOTA: u64 = 4 * MIB;
const SHARE: u64 = 10;

/// BS-46, BS-64, BS-77: how long a count must stay unchanged, in `t`'s own running.
const STILL_FOR: u64 = SECOND;
/// BS-46: `a`'s share. Its second thread writes a line just before it faults, and a unit is
/// charged for the time the serial port takes: with a small share it would wait, in debt,
/// between the line and the fault.
const FAULTING_A_SHARE: u64 = 50;
/// BS-47: how many units fault, one after another, and the share each has. Fixed by the scenario.
const FAULTING_UNITS: u64 = 1_000;
const FAULTING_SHARE: u64 = 20;
/// BS-48: how many system calls `a` makes. Fixed by the scenario.
const SEEDED_CALLS: u64 = 1_000_000;
const A_SHARE: u64 = 20;
/// The bystander's share, and how often it calls, in its own processor time. Fixed by the specs.
const BYSTANDER_SHARE: u64 = 10;
const BYSTANDER_EVERY: u64 = MILLISECOND;
/// A reading of the bystander is taken at every so many of its calls: each 100 ms of its
/// running, which its share makes 1 s.
const READING_EVERY: u64 = 100;
/// Readings taken before the work of a scenario begins, and after it ended.
const READINGS_AROUND: u64 = 2;
/// How long a unit that makes calls may wait in a `call` or a `receive`, with no further call
/// begun, before `t` takes it as left waiting for good whatever the units it talks to do
/// (`drive`); and how long it may neither wait nor begin a call before `t` takes the kernel as
/// not going on. Both in `t`'s own running.
const LEFT_WAITING: u64 = 20 * MILLISECOND;
const STALL: u64 = 3 * SECOND;
/// BS-48: the least a run of `SEEDED_CALLS` delivers: calls, `a`'s to the unit that answers and
/// the other units' to `a` together, and replies of `a`.
const DELIVERED_CALLS: u64 = 50_000;
const DELIVERED_REPLIES: u64 = 10_000;
/// The label that one of the units that call `a` carries, and that `a` and the units it talks
/// to are cleared for (BS-48); and the label of `a` in BS-78.
const LABEL: u64 = 7;
/// How many units call `a`.
const CALLERS: usize = 4;
/// How long `t` runs with no reading of the bystander taken before it gives up.
const NO_READING: u64 = 3 * SECOND;

/// An address no unit here maps; not a multiple of anything, so that a fault's address is seen
/// to be the address accessed and not its page's.
const NOT_MAPPED: u64 = 0x6000_0123;
/// The halves of the address space. Between them are numbers that are no address.
const LOWER_END: u64 = 0x0000_8000_0000_0000;
const UPPER_START: u64 = 0xFFFF_8000_0000_0000;
/// Where a unit that makes calls maps the memory it passes addresses of: to read and write,
/// and the same object again to read only.
const ARENA: u64 = 0x5000_0000;
const ARENA_READ: u64 = 0x5800_0000;
const ARENA_PAGES: u64 = 16;
const ARENA_BYTES: u64 = ARENA_PAGES * PAGE;
/// Where `a` of BS-48 maps the page it counts in: an address none of its seeded calls passes,
/// whole or as bytes of the numbers beside it. (Where every other unit has its page,
/// 0x4000_0000, is the number 64 read three bytes off its place.)
const PAGE_OUT_OF_REACH: u64 = 0x6B1D_93A7_5000;
/// Where such a unit maps what it creates: 64 places, 64 KiB apart.
const MAPS_AT: u64 = 0x10_0000_0000;

// ---- What the host tells this image ------------------------------------------------------------

const TOLD_MARK: [u64; 2] = [0x7461_663A_736F_6D64, 0x3A3A_646C_6F74_6C75];
/// The scenario to run alone, or 0; then the seed of BS-48, or 0 for one drawn in the run.
const TOLD_ALONE: usize = 2;
const TOLD_SEED: usize = 3;
/// The call BS-48 begins with, to come at once to one a run stopped at.
const TOLD_FIRST: usize = 4;

/// The mark by which the host finds this in the file, then what it tells.
#[used]
#[unsafe(no_mangle)]
pub static mut FAULTS_TOLD: [u64; 5] = [TOLD_MARK[0], TOLD_MARK[1], 0, 0, 0];

fn told(n: usize) -> u64 {
    // SAFETY: the static is this image's, written by no one while it runs.
    unsafe { read_volatile((&raw const FAULTS_TOLD as *const u64).add(n)) }
}

// ---- The page of a created unit ----------------------------------------------------------------

mod role {
    /// Counts.
    pub const COUNTS: u64 = 1;
    /// BS-46: counts in one thread; another faults when told to. Handles: 1 itself, 2 the console.
    pub const COUNTS_AND_FAULTS: u64 = 2;
    /// BS-47: faults at once.
    pub const FAULTS_AT_ONCE: u64 = 3;
    /// Handles: 1 itself, 2 the endpoint it calls.
    pub const BYSTANDER: u64 = 4;
    /// Answers every call on handle 1, and drops what the call carried.
    pub const SERVES: u64 = 5;
    /// Calls handle 1 again and again.
    pub const CALLS: u64 = 6;
    /// BS-48's `a` and BS-63's `b`.
    pub const CALLER: u64 = 7;
    /// BS-63's `a`: writes "from a" through handle 1.
    pub const WRITES: u64 = 8;
    /// BS-62's `a`: calls write-console on handle 1 with buffers it has not mapped.
    pub const PROBES: u64 = 9;
    pub const IDLE: u64 = 10;
    /// BS-46: when told to go it runs for parameter 0 nanoseconds, then calls handle 2 once.
    /// Handle 1 is itself.
    pub const CALLS_LATE: u64 = 11;
    /// BS-78's `b`: receives on handle 1 with one of the places it names mapped to read only.
    /// Handles 2 and 3 are one memory object, to map to write and to read.
    pub const RECEIVES: u64 = 12;
    /// BS-78's `a`: calls handle 1 once with 8 bytes and the capability at handle 2.
    pub const CALLS_ONCE: u64 = 13;
}

/// Slots of the page beyond those of the crate's `slot`.
mod at {
    /// Parameters of a unit that makes calls: the seed, how many calls, which calls, and `t`'s id.
    pub const SEED: usize = 1;
    pub const TOTAL: usize = 2;
    pub const WHICH: usize = 3;
    pub const T_ID: usize = 4;
    /// The call it is about to make: its number, then its six arguments.
    pub const NUMBER: usize = 40;
    /// How many calls returned each status, 0 to 7; at 8, a status the ABI does not name.
    pub const TALLY: usize = 64;
    /// The first status the ABI does not name, and the number of the call that returned it.
    pub const ODD: usize = 74;
    /// How many calls of each number were accepted; at `LAST + 1`, of numbers above the last.
    pub const ACCEPTED: usize = 80;
    /// What the call returned after which the unit found its page written to: status and value.
    pub const WRITTEN: usize = 76;
    /// BS-63: how many calls of write-console were accepted.
    pub const CONSOLE_ACCEPTED: usize = 110;
    /// BS-64, BS-77: the two numbers by which the host finds this page in the machine's memory,
    /// every bit of each turned.
    pub const MARK: usize = 120;
    /// BS-62: the last slot of the page, whose bytes a buffer running out of the page starts in.
    pub const LAST: usize = 511;
}

const TALLIES: usize = 9;
const NUMBERS: usize = call::LAST as usize + 2;

/// Which calls a unit that makes calls makes.
const SEEDED: u64 = 1;
const SWEEP: u64 = 2;
/// Its stages: 1 once it has mapped its memory, then when every call is made; or its set-up failed.
const DONE: u64 = 2;
const SETUP_FAILED: u64 = 9;
/// Or a call of its own changed what `t` wrote in its page.
const WRITTEN_TO: u64 = 8;

/// The handles of a unit that makes calls, as `t` passes them.
mod held {
    pub const ITSELF: u64 = 1;
    /// An endpoint another unit answers on, with `call`.
    pub const ANSWERED: u64 = 2;
    /// An endpoint another unit calls, with `receive`.
    pub const CALLED: u64 = 3;
    pub const IMAGE: u64 = 4;
    pub const ARENA: u64 = 5;
    pub const ARENA_READ: u64 = 6;
    /// BS-48 alone: the console, name-lineage, and a declassify capability.
    pub const CONSOLE: u64 = 7;
    pub const NAME_LINEAGE: u64 = 8;
    pub const DECLASSIFY: u64 = 9;
}

#[unsafe(no_mangle)]
fn main(_capabilities: u64) {
    let mut none = [0u64; 0];
    match read_unit(first::SELF, &mut none) {
        Ok(facts) if facts.creator == 0 => test(facts),
        _ => created(),
    }
}

// ---- The created units -----------------------------------------------------------------------

fn created() -> ! {
    if map(0, ROLE_PAGE, right::READ | right::WRITE).is_err() {
        exit()
    }
    let page = Page(ROLE_PAGE);
    match page.get(slot::ROLE) {
        role::COUNTS => {
            page.set(slot::STAGE, 1);
            spin(page)
        }
        role::COUNTS_AND_FAULTS => counts_and_faults(page),
        role::FAULTS_AT_ONCE => {
            make_fault(page.parameter(0), None);
            page.set_result(0, 1);
            idle()
        }
        role::BYSTANDER => bystander(page),
        role::SERVES => serves(page),
        role::CALLS => calls(page),
        role::CALLER => caller(page),
        role::WRITES => {
            page.set_result(0, status(&write_console(1, b"from a\n")));
            page.set(slot::STAGE, 1);
            idle()
        }
        role::PROBES => probes(page),
        role::IDLE => idle(),
        role::CALLS_LATE => calls_late(page),
        role::RECEIVES => receives(page),
        role::CALLS_ONCE => calls_once(page),
        _ => exit(),
    }
}

fn idle() -> ! {
    loop {
        yield_now();
    }
}

fn spin(page: Page) -> ! {
    let mut n = 0u64;
    loop {
        n = n.wrapping_add(1);
        page.set(slot::COUNT, n);
    }
}

fn wait_go(page: Page, level: u64) {
    while page.get(slot::GO) < level {
        yield_now();
    }
}

/// A line put together before it is written.
struct Text {
    bytes: [u8; 160],
    used: usize,
}

impl fmt::Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for &byte in text.as_bytes() {
            if self.used < self.bytes.len() {
                self.bytes[self.used] = byte;
                self.used += 1;
            }
        }
        Ok(())
    }
}

// ---- A fault ------------------------------------------------------------------------------------

/// One instruction that faults. Before it, the address of that instruction is written to the
/// page's slot `CURRENT`; with a line, the line is written to the console by the system call
/// just before the instruction, so that nothing lies between the line and the fault.
macro_rules! faulting {
    ($instruction:literal, $console:expr, $line:expr) => {
        asm!(
            "lea {at}, [rip + 2f]",
            "mov [{place}], {at}",
            "syscall",
            "2:",
            $instruction,
            at = out(reg) _,
            place = in(reg) (ROLE_PAGE as *mut u64).wrapping_add(slot::CURRENT),
            inout("rax") call::WRITE_CONSOLE => _,
            in("rdi") $console,
            in("rsi") $line.as_ptr(),
            inout("rdx") $line.len() as u64 => _,
            in("r8") NOT_MAPPED,
            in("r9") 0u64,
            out("rcx") _,
            out("r11") _,
            options(nostack),
        )
    };
    ($instruction:literal) => {
        asm!(
            "lea {at}, [rip + 2f]",
            "mov [{place}], {at}",
            "2:",
            $instruction,
            at = out(reg) _,
            place = in(reg) (ROLE_PAGE as *mut u64).wrapping_add(slot::CURRENT),
            out("rax") _,
            out("rdx") _,
            in("r8") NOT_MAPPED,
            in("r9") 0u64,
            options(nostack),
        )
    };
}

/// Faults in the way `kind` names: reads `NOT_MAPPED`, executes `hlt`, or divides by zero.
/// Returns only if it did not fault.
fn make_fault(kind: u64, line: Option<(u64, &[u8])>) {
    // SAFETY: none is claimed for the instruction: the scenarios say it faults, and the unit
    // reports it if not. The place written before it is a slot of the unit's page.
    unsafe {
        match (kind, line) {
            (fault::MEMORY, Some((console, line))) => faulting!("mov rax, [r8]", console, line),
            (fault::INSTRUCTION, Some((console, line))) => faulting!("hlt", console, line),
            (_, Some((console, line))) => faulting!("div r9", console, line),
            (fault::MEMORY, None) => faulting!("mov rax, [r8]"),
            (fault::INSTRUCTION, None) => faulting!("hlt"),
            (_, None) => faulting!("div r9"),
        }
    }
}

const STACK: usize = 64 * 1024;

#[repr(C, align(16))]
struct Stack([u8; STACK]);

/// The stack of a unit's second thread: of `a` in BS-46, and of `t`'s thread that answers.
static mut SECOND_STACK: Stack = Stack([0; STACK]);

fn second_stack() -> u64 {
    (&raw const SECOND_STACK) as u64 + STACK as u64
}

/// BS-46's `a`. Parameter 0: the kind of fault. Results: 0 start-thread, 1 set if the
/// instruction that was to fault returned. Its second count is 1 once the second thread runs.
fn counts_and_faults(page: Page) -> ! {
    page.set_result(0, status(&start_thread(1, faulting_thread, second_stack())));
    page.set(slot::STAGE, 1);
    spin(page)
}

extern "C" fn faulting_thread() -> ! {
    let page = Page(ROLE_PAGE);
    page.set(slot::COUNT_2, 1);
    wait_go(page, 1);
    let kind = page.parameter(0);
    // A short line: the serial port takes a byte in about 90 microseconds, which this thread
    // is charged for, and it must have the budget left to run on to the fault.
    let mut text = Text { bytes: [0; 160], used: 0 };
    let _ = writeln!(text, "faults: BS-46 a faults {kind}");
    make_fault(kind, Some((2, &text.bytes[..text.used])));
    page.set_result(1, 1);
    idle()
}

// ---- The bystander, and the units a unit that makes calls talks to ----------------------------------

/// What a bystander reports as its first result when an answer was not its call's number.
const WRONG_ANSWER: u64 = 200;

/// Counts, and calls handle 2 with the number of the call each time it has run for
/// `BYSTANDER_EVERY` more. It begins when parameter 0 is set and stops when told to go.
/// Results: 0 the first call that was not answered as it should be, its status or
/// `WRONG_ANSWER`, and 3 that call's number; 1 how many calls it began, 2 how many were
/// answered with their own number.
fn bystander(page: Page) -> ! {
    let own = || facts_of(1).map(|facts| facts.used_nanoseconds).unwrap_or(0);
    while page.parameter(0) == 0 {
        yield_now();
    }
    let (mut n, mut number, mut answered) = (0u64, 0u64, 0u64);
    page.set_result(1, 0);
    page.set_result(2, 0);
    page.set(slot::STAGE, 1);
    let mut next = own() + BYSTANDER_EVERY;
    loop {
        for _ in 0..1024 {
            n = n.wrapping_add(1);
            page.set(slot::COUNT, n);
        }
        if own() < next {
            continue;
        }
        if page.get(slot::GO) != 0 {
            break;
        }
        page.set_result(1, number + 1);
        let mut answer = [PENDING; 1];
        let result = call_numbers(2, &[number], &[], &mut answer);
        match result {
            Ok((1, _)) if answer[0] == number => {
                answered += 1;
                page.set_result(2, answered);
            }
            _ if page.result(0) == PENDING => {
                page.set_result(3, number);
                page.set_result(0, if result.is_ok() { WRONG_ANSWER } else { status(&result) });
            }
            _ => {}
        }
        number += 1;
        next = own() + BYSTANDER_EVERY;
    }
    page.set(slot::STAGE, 2);
    idle()
}

/// BS-46: so that `t`, waiting for a fault message, is not left waiting should none come.
fn calls_late(page: Page) -> ! {
    let own = || facts_of(1).map(|facts| facts.used_nanoseconds).unwrap_or(0);
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    let until = own() + page.parameter(0);
    while own() < until {}
    let mut answer = [0u64; 1];
    page.set_result(0, status(&call_numbers(2, &[KNOCK], &[], &mut answer)));
    idle()
}

/// Answers every call on handle 1 with a number, and drops what the call carried. It counts
/// the calls; results: 0 how many carried a capability, 1 how many came from a unit with a label.
fn serves(page: Page) -> ! {
    let mut n = 0u64;
    page.set_result(0, 0);
    page.set_result(1, 0);
    page.set(slot::STAGE, 1);
    loop {
        let mut numbers = [0u64; 8];
        let mut taken = [NO_HANDLE; 8];
        match receive_numbers(1, &mut numbers, &mut taken) {
            Ok(received) => {
                if received.capability_count > 0 {
                    page.set_result(0, page.result(0) + 1);
                }
                if received.stamp.labels > 0 {
                    page.set_result(1, page.result(1) + 1);
                }
                for &handle in &taken[..(received.capability_count as usize).min(8)] {
                    let _ = drop_capability(handle);
                }
                // A caller that has ended leaves the reply handle to its holder.
                if reply_numbers(received.reply, &[n]).is_err() {
                    let _ = drop_capability(received.reply);
                }
                n += 1;
                page.set(slot::COUNT, n);
            }
            Err(_) => yield_now(),
        }
    }
}

/// Calls handle 1 again and again with a number, and drops what a reply carried. It counts
/// its calls, refused ones too; results: 0 how many replies it received, 1 how many of them
/// carried a capability, 2 how many came from a unit with a label.
fn calls(page: Page) -> ! {
    let mut n = 0u64;
    for result in 0..3 {
        page.set_result(result, 0);
    }
    page.set(slot::STAGE, 1);
    loop {
        let mut answer = [0u64; 8];
        let mut taken = [NO_HANDLE; 8];
        let mut arguments = Call {
            send: dromos_test_units::message(&[n], &[]),
            reply: dromos_test_units::buffer(&mut answer, &mut taken),
            reply_length: 0,
            reply_capability_count: 0,
            stamp: Stamp::empty(),
        };
        match unit::call(1, &mut arguments) {
            Ok(()) => {
                page.set_result(0, page.result(0) + 1);
                if arguments.reply_capability_count > 0 {
                    page.set_result(1, page.result(1) + 1);
                }
                if arguments.stamp.labels > 0 {
                    page.set_result(2, page.result(2) + 1);
                }
                for &handle in &taken[..(arguments.reply_capability_count as usize).min(8)] {
                    let _ = drop_capability(handle);
                }
            }
            Err(_) => yield_now(),
        }
        n += 1;
        page.set(slot::COUNT, n);
    }
}

// ---- BS-78 ---------------------------------------------------------------------------------------

/// What `b`'s memory holds before it receives, and what `a` sends.
const UNTOUCHED: u64 = 0x5E17_1E55_5E17_1E55;
const SENT: u64 = 0x0078_C0FF_EE00;
/// Where in its memory object `b` has its `Receive`, its buffer for the bytes, its buffer for
/// the capabilities, and the place for the labels; in that order, which is the rows'.
const PLACES: [u64; 4] = [0x100, 0x400, 0x600, 0x700];
/// How many words of each the unit looks at afterwards.
const PLACE_WORDS: [usize; 4] = [RECEIVE_WORDS, 8, 2, 4];

/// The `Receive` of BS-78's `b`: every word the kernel is to write holds `UNTOUCHED`.
fn receive_words(places: [u64; 4]) -> [u64; RECEIVE_WORDS] {
    let mut words = [UNTOUCHED; RECEIVE_WORDS];
    words[..4].copy_from_slice(&[places[1], 64, places[2], 2]);
    words[RECEIVE_WORDS - 2] = places[3];
    words[RECEIVE_WORDS - 1] = 4;
    words
}

/// How many slots of the unit's capability table are free: it derives from handle 0 until it
/// is refused, and revokes what it derived.
fn free_slots() -> u64 {
    let mut free = 0;
    while derive(0, right::READ).is_ok() {
        free += 1;
    }
    let _ = revoke(0);
    free
}

/// BS-78's `b`. Parameter 0: which of `PLACES` is mapped to read only (4 and more: none).
/// Told to go, it receives. Results: 0 the status, 1 a bit for each of `PLACES` that was
/// written to, 2 the free slots of its table before and 3 after, 4 how many labels it then
/// holds. Told again, it receives with every place mapped to write: 5 the status, 6 the
/// length, 7 the first 8 bytes, 8 how many capabilities, 9 whether a reply handle came,
/// 10 the unit in the stamp, 11 how many labels the stamp says and 12 the first written,
/// 13 a derivation of the capability that came with `call`, 14 its reply.
fn receives(page: Page) -> ! {
    let mapped = [map(2, ARENA, right::READ | right::WRITE), map(3, ARENA_READ, right::READ)];
    if mapped[0].is_err() || mapped[1].is_err() {
        page.set_result(0, status(&mapped[0]));
        page.set_result(1, status(&mapped[1]));
        page.set(slot::STAGE, SETUP_FAILED);
        idle()
    }
    let which = page.parameter(0) as usize;
    let word = |n: u64| (ARENA + n * 8) as *mut u64;
    let lay = |places: [u64; 4]| {
        // SAFETY: the object is mapped at `ARENA` to write, one page of it.
        unsafe {
            for n in 0..PAGE / 8 {
                word(n).write_volatile(UNTOUCHED);
            }
            for (n, value) in receive_words(places).into_iter().enumerate() {
                word(PLACES[0] / 8 + n as u64).write_volatile(value);
            }
        }
    };
    let mut places = PLACES.map(|offset| ARENA + offset);
    if which < 4 {
        places[which] = ARENA_READ + PLACES[which];
    }
    lay(places);
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    page.set_result(2, free_slots());
    page.set_result(0, raw(call::RECEIVE, 1, places[0], 0, 0, 0, 0).0);
    let expected = receive_words(places);
    let mut written = 0;
    for place in 0..4 {
        for n in 0..PLACE_WORDS[place] {
            // SAFETY: as in `lay`.
            let now = unsafe { word(PLACES[place] / 8 + n as u64).read_volatile() };
            if now != if place == 0 { expected[n] } else { UNTOUCHED } {
                written |= 1 << place;
            }
        }
    }
    page.set_result(1, written);
    page.set_result(3, free_slots());
    page.set_result(4, unit::stamp().map(|stamp| stamp.labels).unwrap_or(PENDING));
    page.set(slot::STAGE, 2);
    wait_go(page, 2);
    let places = PLACES.map(|offset| ARENA + offset);
    lay(places);
    page.set_result(5, raw(call::RECEIVE, 1, places[0], 0, 0, 0, 0).0);
    // SAFETY: as in `lay`.
    let read = |offset: u64, n: u64| unsafe { word(offset / 8 + n).read_volatile() };
    let (reply, capability) = (read(PLACES[0], RECEIVE_REPLY), read(PLACES[2], 0));
    page.set_result(6, read(PLACES[0], 4));
    page.set_result(7, read(PLACES[1], 0));
    page.set_result(8, read(PLACES[0], 5));
    page.set_result(9, (reply != UNTOUCHED && reply != NO_HANDLE) as u64);
    page.set_result(10, read(PLACES[0], 7));
    page.set_result(11, read(PLACES[0], RECEIVE_WORDS as u64 - 3));
    page.set_result(12, read(PLACES[3], 0));
    let derived = derive(capability, right::CALL);
    page.set_result(13, status(&derived));
    page.set_result(14, status(&reply_numbers(reply, &[SENT + 1])));
    page.set(slot::STAGE, 3);
    idle()
}

/// BS-78's `a`. Told to go, it calls handle 1 with `SENT` and the capability at handle 2.
/// Results: 0 the status, 1 the number the reply carried.
fn calls_once(page: Page) -> ! {
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    let mut answer = [PENDING; 1];
    let result = call_numbers(1, &[SENT], &[2], &mut answer);
    page.set_result(1, answer[0]);
    page.set_result(0, status(&result));
    page.set(slot::STAGE, 2);
    idle()
}

// ---- BS-62 ---------------------------------------------------------------------------------------

/// The buffers BS-62's `a` calls write-console with: what each is, its address and its length.
/// The first two are the scenario's; the others are beyond its wording.
const PROBES: [(&str, u64, u64); 8] = [
    ("at an address it has not mapped", NOT_MAPPED, 6),
    ("in the kernel's half", UPPER_START, 6),
    ("at the top of the kernel's half", 0xFFFF_FFFF_8000_0000, 6),
    ("that runs past the last address there is", u64::MAX - 2, 6),
    ("in neither half of the address space", LOWER_END, 6),
    ("where a unit's addresses end", USER_END, 6),
    ("at the address 0", 0, 6),
    ("that starts in a page it has mapped and runs into one it has not", ROLE_PAGE + PAGE - 3, 6),
];
const CONTROL: usize = 15;

/// BS-62's `a`. Results: one for each of `PROBES`, then at `CONTROL` a write of bytes it has mapped.
fn probes(page: Page) -> ! {
    page.set(at::LAST, u64::from_le_bytes(*b"XXXXXXXX"));
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    for (n, &(_, address, length)) in PROBES.iter().enumerate() {
        page.set_result(n, raw(call::WRITE_CONSOLE, 1, address, length, 0, 0, 0).0);
    }
    page.set(slot::STAGE, 2);
    wait_go(page, 2);
    page.set_result(CONTROL, status(&write_console(1, b"faults: BS-62 a writes bytes it has mapped\n")));
    page.set(slot::STAGE, 3);
    idle()
}

// ---- A unit that makes calls ---------------------------------------------------------------------

/// One system call to make. `receive_at` is where its `Receive` is, when the call is a
/// `receive` whose structure this unit wrote where it can read it back.
struct Made {
    number: u64,
    arguments: [u64; 6],
    receive_at: u64,
}

/// The handles the kernel returned to this unit, the latest eight; and the reply handles of
/// the calls it received and has not replied to, up to three.
struct Pool {
    handles: [u64; 8],
    next: usize,
    replies: [u64; 3],
    held: usize,
}

impl Pool {
    fn add(&mut self, handle: u64) {
        self.handles[self.next % 8] = handle;
        self.next += 1;
    }

    fn keep(&mut self, reply: u64) {
        if self.held < self.replies.len() {
            self.replies[self.held] = reply;
            self.held += 1;
        }
    }

    /// The reply handle is spent, or names nothing any more.
    fn forget(&mut self, reply: u64) {
        if let Some(n) = self.replies[..self.held].iter().position(|&held| held == reply) {
            self.held -= 1;
            self.replies[n] = self.replies[self.held];
        }
    }
}

fn bump(page: Page, slot: usize) {
    page.set(slot, page.get(slot).wrapping_add(1));
}

/// BS-48's `a` and BS-63's `b`. It is the unit `t` created, and not one this unit's own calls
/// created from the same image and page: handle 1 is itself, and its creator is `t`.
fn caller(mut page: Page) -> ! {
    let own = unit::stamp().map(|stamp| stamp.unit).unwrap_or(PENDING);
    match facts_of(held::ITSELF) {
        Ok(facts) if facts.id == own && facts.creator == page.get(at::T_ID) => {}
        _ => exit(),
    }
    let mapped = [
        map(held::ARENA, ARENA, right::READ | right::WRITE),
        map(held::ARENA_READ, ARENA_READ, right::READ),
    ];
    if mapped[0].is_err() || mapped[1].is_err() {
        page.set_result(0, status(&mapped[0]));
        page.set_result(1, status(&mapped[1]));
        page.set(slot::STAGE, SETUP_FAILED);
        idle()
    }
    let (total, which, seed, t_id) = (page.get(at::TOTAL), page.get(at::WHICH), page.get(at::SEED), page.get(at::T_ID));
    if which == SEEDED {
        if !page_out_of_reach() {
            exit()
        }
        page = Page(PAGE_OUT_OF_REACH);
    }
    page.set(slot::STAGE, 1);
    let mut pool = Pool { handles: [0, 1, 2, 3, 4, 5, 6, 7], next: 0, replies: [NO_HANDLE; 3], held: 0 };
    loop {
        let i = page.get(slot::COUNT);
        if i >= total {
            page.set(slot::STAGE, DONE);
            idle()
        }
        let made = if which == SEEDED { seeded_call(seed, i, &mut pool) } else { swept_call(i) };
        page.set(at::NUMBER, made.number);
        for (n, &argument) in made.arguments.iter().enumerate() {
            page.set(at::NUMBER + 1 + n, argument);
        }
        page.set(slot::COUNT, i + 1);
        let [a, b, c, d, e, f] = made.arguments;
        let (returned, value) = raw(made.number, a, b, c, d, e, f);
        // What `t` wrote in the page is as it was: no call of this unit's can name the page.
        let now = [page.get(slot::ROLE), page.get(at::SEED), page.get(at::TOTAL), page.get(at::WHICH), page.get(at::T_ID)];
        if now != [role::CALLER, seed, total, which, t_id] {
            page.set(at::WRITTEN, returned);
            page.set(at::WRITTEN + 1, value);
            page.set(slot::STAGE, WRITTEN_TO);
            idle()
        }
        if returned as usize >= TALLIES - 1 {
            if page.get(at::TALLY + TALLIES - 1) == 0 {
                page.set(at::ODD, returned);
                page.set(at::ODD + 1, made.number);
            }
            bump(page, at::TALLY + TALLIES - 1);
        } else {
            bump(page, at::TALLY + returned as usize);
        }
        if returned == 0 {
            bump(page, at::ACCEPTED + (made.number.min(call::LAST + 1)) as usize);
            match made.number {
                call::DERIVE | call::CREATE_MEMORY | call::CREATE_ENDPOINT | call::CREATE_UNIT | call::CREATE_DECLASSIFY => {
                    pool.add(value)
                }
                call::RECEIVE if made.receive_at != 0 => {
                    // SAFETY: the structure is where this unit wrote it, in memory it maps.
                    let reply = unsafe { read_volatile((made.receive_at + RECEIVE_REPLY * 8) as *const u64) };
                    pool.add(reply);
                    pool.keep(reply);
                }
                call::WRITE_CONSOLE => bump(page, at::CONSOLE_ACCEPTED),
                _ => {}
            }
        }
        // A reply that was accepted spent its handle; one refused for the handle had none.
        if made.number == call::REPLY && matches!(returned, 0 | 1 | 5) {
            pool.forget(made.arguments[0]);
        }
        if which == SWEEP {
            swept(&made, returned);
        }
    }
}

/// Puts the page this unit counts in out of reach of its seeded calls: whatever they pass, the
/// kernel rightly reads and writes there, and a write to the page would be taken for counts.
/// They could name its capability, and map the page a second time where they pass addresses.
/// And they do pass its address: a structure that is not aligned is read three bytes off, and
/// a 64 in it, the most bytes of a buffer, reads as the address 0x4000_0000. So the unit holds
/// the page through a capability whose handle is no small number and no handle the kernel
/// returns to a seeded call, maps it through that one at `PAGE_OUT_OF_REACH`, and drops the
/// one it was passed: handle 0 then names nothing, and nothing is mapped where the page was.
fn page_out_of_reach() -> bool {
    let rights = right::READ | right::WRITE | right::MAP;
    for _ in 0..128 {
        match unit::derive(0, rights) {
            Ok(handle) if handle > 64 && handle != NO_HANDLE => {
                return map(handle, PAGE_OUT_OF_REACH, right::READ | right::WRITE).is_ok() && drop_capability(0).is_ok();
            }
            // A slot given back is given out again with another handle, or the next is.
            Ok(handle) => {
                let _ = drop_capability(handle);
            }
            Err(_) => return false,
        }
    }
    false
}

/// The words of the structures a call takes, 8 bytes each.
const STAMP_WORDS: usize = 13;
const CALL_WORDS: usize = 10 + STAMP_WORDS;
const RECEIVE_WORDS: usize = 7 + STAMP_WORDS;
const MESSAGE_WORDS: usize = 4;
const CREATE_UNIT_WORDS: usize = 13;
/// The word of a `Receive` that holds the reply handle.
const RECEIVE_REPLY: u64 = 6;
const _: () = assert!(
    size_of::<Stamp>() == STAMP_WORDS * 8
        && size_of::<Call>() == CALL_WORDS * 8
        && size_of::<Receive>() == RECEIVE_WORDS * 8
        && size_of::<Message>() == MESSAGE_WORDS * 8
        && size_of::<CreateUnit>() == CREATE_UNIT_WORDS * 8
        && core::mem::offset_of!(Receive, reply) == RECEIVE_REPLY as usize * 8
);

// ---- Seeded calls (BS-48) -----------------------------------------------------------------------

struct Draw<'a> {
    seeded: Seeded,
    pool: &'a Pool,
    /// The call is one to be delivered: its structures are whole but for one field in 16, and
    /// its handle is the one for it.
    whole: bool,
}

impl Draw<'_> {
    fn below(&mut self, n: u64) -> u64 {
        self.seeded.next() % n
    }

    /// A handle: three times in four one the kernel returned to this unit, or one of those it
    /// started with; else a small number.
    fn handle(&mut self) -> u64 {
        match self.below(4) {
            0 => self.below(12),
            _ => self.pool.handles[self.below(8) as usize],
        }
    }

    /// An address in the memory mapped to read and write, with `room` bytes mapped from it.
    fn place(&mut self, room: u64) -> u64 {
        ARENA + self.below((ARENA_BYTES - room) / 8) * 8
    }

    /// One argument, or one field of a structure: a small number, a handle, an address mapped
    /// to read and write or to read, one whose page is mapped and the next is not, one not
    /// mapped, one in the kernel's half, one in neither half or where a unit's addresses end,
    /// a number of bytes, or one of the numbers the ABI gives a meaning.
    fn value(&mut self) -> u64 {
        match self.below(16) {
            0..=3 => self.below(17),
            4 | 5 => self.pool.handles[self.below(8) as usize],
            6..=8 => ARENA + self.below(ARENA_BYTES),
            9 => ARENA_READ + self.below(ARENA_BYTES),
            10 => ARENA + ARENA_BYTES - self.below(256),
            11 => match self.below(3) {
                0 => self.below(PAGE),
                1 => ARENA + ARENA_BYTES + self.below(PAGE),
                _ => 0x5000_0000_0000 + (self.seeded.next() & 0xFFF_FFFF_FFFF),
            },
            12 => match self.below(3) {
                0 => UPPER_START + (self.seeded.next() & 0x7FFF_FFFF_FFFF),
                1 => 0xFFFF_FFFF_8000_0000 + self.below(1 << 31),
                _ => u64::MAX - self.below(PAGE),
            },
            13 => match self.below(2) {
                0 => LOWER_END + (self.seeded.full() & 0x7FFF_FFFF_FFFF),
                _ => USER_END - 64 + self.below(128),
            },
            14 => self.below(5001),
            _ => match self.below(6) {
                0 => NO_HANDLE,
                1 => ITSELF,
                2 => MOVE | self.below(12),
                3 => self.below(128),
                4 => EVERY_LABEL - self.below(3),
                _ => self.seeded.full(),
            },
        }
    }

    /// Writes a structure into the mapped memory and gives its address: half the time every
    /// field is seeded, else it is the structure given with one field in four seeded. One time
    /// in sixteen it lies where the mapping ends, and only its first words are mapped; the
    /// second number returned then is 0, else the address again.
    fn structure(&mut self, words: &[u64]) -> (u64, u64) {
        let bytes = words.len() as u64 * 8;
        let (address, fits) = match self.below(16) {
            0 if !self.whole => (ARENA + ARENA_BYTES - self.below(words.len() as u64) * 8, false),
            _ => (self.place(bytes), true),
        };
        let all = !self.whole && self.below(2) == 0;
        let one_in = if self.whole { 16 } else { 4 };
        for (n, &word) in words.iter().enumerate() {
            let to = address + n as u64 * 8;
            let value = if all || self.below(one_in) == 0 { self.value() } else { word };
            if to + 8 <= ARENA + ARENA_BYTES {
                // SAFETY: within the memory this unit maps to write; if one of its own calls
                // unmapped it, the unit faults, and `t` makes it again.
                unsafe { write_volatile(to as *mut u64, value) }
            }
        }
        (address, if fits { address } else { 0 })
    }

    /// Words written into the mapped memory: their address.
    fn written(&mut self, words: &[u64]) -> u64 {
        let address = self.place(words.len() as u64 * 8);
        for (n, &word) in words.iter().enumerate() {
            // SAFETY: as in `structure`.
            unsafe { write_volatile((address + n as u64 * 8) as *mut u64, word) }
        }
        address
    }

    fn stamp(&mut self) -> [u64; STAMP_WORDS] {
        let mut words = [0; STAMP_WORDS];
        words[11] = self.place(64);
        words[12] = self.below(8);
        words
    }

    /// The handles of a message, one of them, moved one time in four: their address.
    fn passed(&mut self) -> u64 {
        let handle = self.handle() | if self.below(4) == 0 { MOVE } else { 0 };
        self.written(&[handle])
    }

    /// What the call with this number takes, in `arguments`: handles this unit holds for it and
    /// structures that are whole. For a `receive`, where its structure can be read back.
    fn likely(&mut self, number: u64, arguments: &mut [u64; 6]) -> u64 {
        match number {
            call::STAMP => {
                let words = self.stamp();
                arguments[0] = self.structure(&words).0;
            }
            call::DERIVE => {
                arguments[0] = self.handle();
                arguments[1] = self.below(128);
            }
            call::DROP | call::REVOKE | call::END => arguments[0] = self.handle(),
            call::CREATE_MEMORY => {
                arguments[0] = held::ITSELF;
                arguments[1] = 1 + self.below(4);
            }
            call::MAP => {
                arguments[0] = self.handle();
                arguments[1] = MAPS_AT + self.below(64) * 16 * PAGE;
                arguments[2] = [right::READ, right::READ | right::WRITE][self.below(2) as usize];
            }
            call::UNMAP => {
                arguments[0] = self.handle();
                arguments[1] = match self.below(4) {
                    0 => ARENA,
                    1 => ARENA_READ,
                    _ => MAPS_AT + self.below(64) * 16 * PAGE,
                };
            }
            call::CREATE_ENDPOINT => arguments[0] = held::ITSELF,
            call::CALL => {
                let mut words = [0; CALL_WORDS];
                words[..10].copy_from_slice(&[
                    self.place(128),
                    self.below(65),
                    self.passed(),
                    (self.below(4) == 0) as u64,
                    self.place(128),
                    64,
                    self.place(64),
                    self.below(3),
                    0,
                    0,
                ]);
                words[10..].copy_from_slice(&self.stamp());
                arguments[0] = if !self.whole && self.below(4) == 0 { self.handle() } else { held::ANSWERED };
                arguments[1] = self.structure(&words).0;
            }
            call::RECEIVE => {
                let mut words = [0; RECEIVE_WORDS];
                words[..7].copy_from_slice(&[self.place(128), 64, self.place(64), 2, 0, 0, NO_HANDLE]);
                words[7..].copy_from_slice(&self.stamp());
                arguments[0] = if !self.whole && self.below(4) == 0 { self.handle() } else { held::CALLED };
                let (address, readable) = self.structure(&words);
                arguments[1] = address;
                return readable;
            }
            call::REPLY => {
                let words = [self.place(128), self.below(33), self.passed(), (self.below(4) == 0) as u64];
                // Its own reply handles, the latest first, when it holds one.
                let held = self.pool.held;
                let own = held > 0 && (self.whole || self.below(4) != 0);
                arguments[0] = if own { self.pool.replies[held - 1] } else { self.handle() };
                arguments[1] = self.structure(&words).0;
            }
            call::CREATE_UNIT => {
                let numbers = [LABEL, self.below(4), self.below(4)];
                let labels = self.written(&numbers);
                let passed = [self.handle(), self.below(128)];
                let pass = self.written(&passed);
                let words: [u64; CREATE_UNIT_WORDS] = [
                    held::IMAGE,
                    MIB,
                    0,
                    self.place(64),
                    self.below(8),
                    if self.below(2) == 0 { NO_HANDLE } else { held::NAME_LINEAGE },
                    labels,
                    self.below(3),
                    labels,
                    if self.below(4) == 0 { EVERY_LABEL } else { self.below(4) },
                    if self.below(2) == 0 { NO_HANDLE } else { self.handle() },
                    pass,
                    self.below(2),
                ];
                arguments[0] = self.structure(&words).0;
            }
            call::READ_UNIT => {
                arguments[0] = if self.below(2) == 0 { held::ITSELF } else { self.handle() };
                arguments[1] = self.place(1024);
                arguments[2] = 80 + self.below(600);
            }
            call::START_THREAD => {
                // Three times in four a thread that runs: it yields for ever, on a stack in
                // the mapped memory. Else it starts wherever the seed says, and faults.
                arguments[0] = held::ITSELF;
                if self.below(4) != 0 {
                    arguments[1] = spare_thread as *const () as u64;
                    arguments[2] = self.place(2 * PAGE) + 2 * PAGE;
                }
            }
            call::DECLASSIFY | call::CREATE_DECLASSIFY => {
                arguments[0] = if self.below(4) == 0 { self.handle() } else { held::DECLASSIFY };
                arguments[1] = self.below(16);
            }
            call::WRITE_CONSOLE => {
                arguments[0] = held::CONSOLE;
                arguments[1] = self.place(64);
                arguments[2] = self.below(17);
            }
            call::TEST_SEAM => {
                arguments[0] = self.handle();
                arguments[1] = self.below(8);
            }
            _ => {}
        }
        0
    }
}

extern "C" fn spare_thread() -> ! {
    idle()
}

/// Call number `i` of the seed. One call in four is a `call`, a `receive` or a `reply` made to
/// be delivered, its structure whole but for one field in 16 (see within). Of the others the
/// number is any of the calls, or one time in sixteen a number
/// above the last; `exit` one time in eight of its turn. Its six arguments are seeded values; three times in four they are then
/// what the call takes (`Draw::likely`), each argument seeded again one time in four, so that
/// calls get past their first check.
fn seeded_call(seed: u64, i: u64, pool: &mut Pool) -> Made {
    let mut draw = Draw { seeded: Seeded((seed ^ (i + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1), pool, whole: false };
    for _ in 0..4 {
        draw.seeded.next();
    }
    // One call in four is one to be delivered: a call to the unit that answers, a receive of
    // a call of the units that call, or a reply on a reply handle this unit holds. It receives
    // while it holds fewer than three reply handles, so that a unit is left to call it.
    if draw.below(4) == 0 {
        draw.whole = true;
        let number = match (draw.below(4), draw.pool.held) {
            (0, held) if held < 3 => call::RECEIVE,
            (0 | 1, held) if held > 0 => call::REPLY,
            _ => call::CALL,
        };
        let mut arguments = [0u64; 6];
        let receive_at = draw.likely(number, &mut arguments);
        for n in 2..6 {
            arguments[n] = draw.value();
        }
        return Made { number, arguments, receive_at };
    }
    let number = match draw.below(16) {
        0 => match draw.below(4) {
            0 => call::LAST + 1,
            1 => call::LAST + 2 + draw.below(1000),
            2 => u64::MAX - draw.below(4),
            _ => draw.seeded.full(),
        },
        _ => draw.below(call::LAST + 1),
    };
    // `exit` ends the unit whatever it is passed: it is drawn one time in eight of its turn.
    let number = if number == call::EXIT && draw.below(8) != 0 { 1 + draw.below(call::LAST) } else { number };
    let mut arguments = [0u64; 6];
    for argument in &mut arguments {
        *argument = draw.value();
    }
    let mut receive_at = 0;
    if draw.below(4) != 0 {
        let mut likely = arguments;
        receive_at = draw.likely(number, &mut likely);
        for n in 0..6 {
            if draw.below(4) != 0 {
                arguments[n] = likely[n];
            } else if n == 1 {
                receive_at = 0;
            }
        }
    }
    // The serial port takes a byte in about 90 microseconds, and the kernel writes all of a
    // write-console before it lets another unit run: 1,400 bytes kept every unit off the
    // processor for 130 ms, and the bystander below its share. That is FS-56's, of area 1.8,
    // and not what this scenario is about: a write-console of more than 16 bytes that lie in
    // the memory this unit maps, which would be written, is made 16 or fewer, and one time
    // in 64 up to 64.
    let mapped = |from: u64| arguments[1] >= from && arguments[1].saturating_add(arguments[2]) <= from + ARENA_BYTES;
    if number == call::WRITE_CONSOLE && arguments[2] > 16 && (mapped(ARENA) || mapped(ARENA_READ)) {
        arguments[2] = if draw.below(64) == 0 { 17 + draw.below(48) } else { draw.below(17) };
    }
    Made { number, arguments, receive_at }
}

// ---- Every call with the bytes "from b" (BS-63) -------------------------------------------------

const FROM_B: [u8; 6] = *b"from b";

const fn from_b() -> [u8; 256] {
    let mut bytes = [0; 256];
    let mut n = 0;
    while n < FROM_B.len() {
        bytes[n] = FROM_B[n];
        n += 1;
    }
    bytes
}

/// The bytes, and zeros after them: the kernel may write here when the address is passed as a
/// place to write to, and the bytes are put back after every call.
static mut BYTES: [u8; 256] = from_b();
/// The structure of a call, and what its fields point to: bytes at word 0, handles at 16, a
/// reply's bytes at 24 and its handles at 40, labels at 48.
static mut WORDS: [u64; 24] = [0; 24];
static mut SCRATCH: [u64; 64] = [0; 64];
/// The reply handle a `receive` made for a `reply` got.
static REPLY_WITH: AtomicU64 = AtomicU64::new(NO_HANDLE);

fn bytes_at() -> u64 {
    (&raw const BYTES) as u64
}

fn words_at() -> u64 {
    (&raw const WORDS) as u64
}

fn scratch(word: usize) -> u64 {
    (&raw const SCRATCH) as u64 + word as u64 * 8
}

/// The numbers of the calls made: every call, and four numbers above the last.
const SWEPT_NUMBERS: u64 = call::LAST + 5;

fn swept_number(n: u64) -> u64 {
    match n.saturating_sub(call::LAST) {
        0 => n,
        1 | 2 => n,
        3 => 1000,
        _ => u64::MAX,
    }
}

/// What the argument beside the bytes' address is: each handle `b` holds, one that names
/// nothing, and no handle.
const SWEPT_HANDLES: [u64; 9] = [0, 1, 2, 3, 4, 5, 6, 7, NO_HANDLE];
/// The calls that take a structure, the words of each, and which argument it is.
const SWEPT_STRUCTURES: [(u64, usize, usize); 5] = [
    (call::STAMP, STAMP_WORDS, 0),
    (call::CALL, CALL_WORDS, 1),
    (call::RECEIVE, RECEIVE_WORDS, 1),
    (call::REPLY, MESSAGE_WORDS, 1),
    (call::CREATE_UNIT, CREATE_UNIT_WORDS, 0),
];
const SWEPT_PLAIN: u64 = SWEPT_NUMBERS * 6 * SWEPT_HANDLES.len() as u64;

/// How many calls BS-63's `b` makes.
fn swept_total() -> u64 {
    let mut fields = 0;
    for (_, words, _) in SWEPT_STRUCTURES {
        fields += 2 * words as u64;
    }
    SWEPT_PLAIN + fields + 1
}

/// Call `i` of BS-63's `b`:
/// - every number, with the address of the bytes as each of the six arguments; the first of
///   the other arguments is in turn each of `SWEPT_HANDLES`, the rest are 6, the bytes' length;
/// - every call that takes a structure, with a structure that is whole but for one field,
///   which is the address of the bytes: each field in turn, and each once more with the field
///   after it 6, the length that goes with an address;
/// - last, `exit` with the address as all six.
fn swept_call(i: u64) -> Made {
    let from = bytes_at();
    if i < SWEPT_PLAIN {
        let handles = SWEPT_HANDLES.len() as u64;
        let (number, position, handle) = (swept_number(i / (6 * handles)), (i / handles) % 6, SWEPT_HANDLES[(i % handles) as usize]);
        let mut arguments = [6u64; 6];
        arguments[if position == 0 { 1 } else { 0 }] = handle;
        arguments[position as usize] = from;
        return Made { number, arguments, receive_at: 0 };
    }
    let mut field = (i - SWEPT_PLAIN) as usize;
    for (number, words, argument) in SWEPT_STRUCTURES {
        if field >= 2 * words {
            field -= 2 * words;
            continue;
        }
        let whole: [u64; 24] = match number {
            call::STAMP => whole_stamp(),
            call::CALL => {
                let mut whole = [0; 24];
                whole[..8].copy_from_slice(&[scratch(0), 8, scratch(16), 0, scratch(24), 64, scratch(40), 1]);
                whole
            }
            call::RECEIVE => whole_receive(),
            call::REPLY => {
                // A reply needs a reply handle: this unit receives a call first.
                REPLY_WITH.store(received_for_reply(), Relaxed);
                let mut whole = [0; 24];
                whole[..4].copy_from_slice(&[scratch(0), 8, scratch(16), 0]);
                whole
            }
            _ => {
                let mut whole = [0; 24];
                whole[..13].copy_from_slice(&[held::IMAGE, MIB, 0, 0, 0, NO_HANDLE, 0, 0, 0, 0, NO_HANDLE, 0, 0]);
                whole
            }
        };
        // SAFETY: the structure is this unit's, used by its one thread.
        unsafe {
            (&raw mut WORDS).write_volatile(whole);
            (&raw mut WORDS as *mut u64).add(field / 2).write_volatile(from);
            if field % 2 == 1 && field / 2 + 1 < words {
                (&raw mut WORDS as *mut u64).add(field / 2 + 1).write_volatile(6);
            }
        }
        let mut arguments = [0u64; 6];
        arguments[0] = match number {
            call::CALL => held::ANSWERED,
            call::RECEIVE => held::CALLED,
            call::REPLY => REPLY_WITH.load(Relaxed),
            _ => 0,
        };
        arguments[argument] = words_at();
        return Made { number, arguments, receive_at: 0 };
    }
    Made { number: call::EXIT, arguments: [from; 6], receive_at: 0 }
}

fn whole_stamp() -> [u64; 24] {
    let mut whole = [0; 24];
    whole[11] = scratch(48);
    whole[12] = 1;
    whole
}

fn whole_receive() -> [u64; 24] {
    let mut whole = [0; 24];
    whole[..7].copy_from_slice(&[scratch(24), 64, scratch(40), 2, 0, 0, NO_HANDLE]);
    whole
}

/// Receives a call on the endpoint another unit calls: the reply handle, or no handle.
fn received_for_reply() -> u64 {
    // SAFETY: as in `swept_call`.
    unsafe { (&raw mut WORDS).write_volatile(whole_receive()) };
    match raw(call::RECEIVE, held::CALLED, words_at(), 0, 0, 0, 0).0 {
        // SAFETY: the kernel wrote the structure before the call returned.
        0 => unsafe { (&raw const WORDS as *const u64).add(RECEIVE_REPLY as usize).read_volatile() },
        _ => NO_HANDLE,
    }
}

/// After a call of BS-63's `b`: a reply handle a `receive` left is dropped, so that the unit
/// that calls is not left waiting for a reply and calls again; the bytes are put back.
fn swept(made: &Made, returned: u64) {
    if made.number == call::RECEIVE && returned == 0 {
        // SAFETY: the structure was this unit's own, at one of its two places.
        let handle = unsafe { ((made.arguments[1] + RECEIVE_REPLY * 8) as *const u64).read_volatile() };
        let _ = drop_capability(handle);
    }
    let with = REPLY_WITH.swap(NO_HANDLE, Relaxed);
    if with != NO_HANDLE {
        let _ = drop_capability(with);
    }
    // SAFETY: the bytes are this unit's, used by its one thread.
    unsafe { (&raw mut BYTES).write_volatile(from_b()) };
    // A call that took something from this unit: the calls after it are made by a unit that
    // holds all it was given. `t` makes one when this one has ended.
    if returned == 0 && matches!(made.number, call::DROP | call::REVOKE | call::UNMAP) {
        exit()
    }
}

// ---- t: the thread that answers -------------------------------------------------------------------

/// The endpoint `t`'s second thread receives on: the bystander's calls, and the fault messages
/// of the units `t` creates in BS-47, BS-48 and BS-63.
static SERVE_ON: AtomicU64 = AtomicU64::new(NO_HANDLE);
/// The bystander: its handle, id and page, the code of its readings, the number its next call
/// is to carry, and how many readings were taken.
static BY_HANDLE: AtomicU64 = AtomicU64::new(NO_HANDLE);
static BY_ID: AtomicU64 = AtomicU64::new(PENDING);
static BY_PAGE: AtomicU64 = AtomicU64::new(0);
static BY_CODE: AtomicU64 = AtomicU64::new(0);
static BY_NEXT: AtomicU64 = AtomicU64::new(0);
static READINGS: AtomicU64 = AtomicU64::new(0);
/// A call of the bystander that did not carry the next number: whether, the number that was
/// to come, and the one that came.
static LOST: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
/// What went wrong for the thread itself: a `receive` refused, a reply to the bystander
/// refused, a `read-unit` on the bystander refused; each a status, 0 if none.
static SERVER_REFUSED: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
/// Calls that were neither the bystander's nor the kernel's.
static STRAY: AtomicU64 = AtomicU64::new(0);
/// The fault messages received: how many, and of the latest its bytes' length, how many
/// capabilities, the unit in its stamp, and its three numbers.
static FAULT_SEEN: AtomicU64 = AtomicU64::new(0);
static FAULT: [AtomicU64; 6] =
    [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
static MARK: AtomicU64 = AtomicU64::new(0);
/// The units `t` ended because they waited for good, the last four, and how many fault
/// messages came for them all the same: a thread of such a unit can fault between `t`'s
/// reading it as waiting and `t`'s ending it. Those messages are no one's to look at.
static FORGIVEN: [AtomicU64; 4] =
    [AtomicU64::new(NO_HANDLE), AtomicU64::new(NO_HANDLE), AtomicU64::new(NO_HANDLE), AtomicU64::new(NO_HANDLE)];
static LATE: AtomicU64 = AtomicU64::new(0);

fn forgiven(unit: u64) -> bool {
    FORGIVEN.iter().any(|one| one.load(Relaxed) == unit)
}

/// Takes as looked at the fault messages that came for units of `FORGIVEN` before the thread
/// that answers knew them as such.
fn absorb(taken: &mut u64) {
    let seen = FAULT_SEEN.load(Relaxed);
    if seen != *taken && forgiven(FAULT[3].load(Relaxed)) {
        LATE.fetch_add(seen.wrapping_sub(*taken), Relaxed);
        *taken = seen;
    }
}

extern "C" fn server() -> ! {
    let endpoint = SERVE_ON.load(Relaxed);
    loop {
        let mut numbers = [0u64; 4];
        let mut taken = [NO_HANDLE; 8];
        let received = match receive_numbers(endpoint, &mut numbers, &mut taken) {
            Ok(received) => received,
            Err(refusal) => {
                SERVER_REFUSED[0].store(refusal as u64, Relaxed);
                yield_now();
                continue;
            }
        };
        for &handle in &taken[..(received.capability_count as usize).min(8)] {
            let _ = drop_capability(handle);
        }
        if received.reply == NO_HANDLE {
            // A fault message gives `t` the labels of the unit that faulted (FS-41). `t` gives
            // them up before it goes on: its replies and the units it creates carry none.
            if received.stamp.labels > 0 {
                let _ = declassify(first::DECLASSIFY, LABEL);
            }
            if forgiven(numbers[0]) {
                LATE.fetch_add(1, Relaxed);
                continue;
            }
            let message = [received.length, received.capability_count, received.stamp.unit, numbers[0], numbers[1], numbers[2]];
            for (n, value) in message.into_iter().enumerate() {
                FAULT[n].store(value, Relaxed);
            }
            FAULT_SEEN.fetch_add(1, Relaxed);
            continue;
        }
        if received.stamp.unit != BY_ID.load(Relaxed) || received.length != 8 {
            STRAY.fetch_add(1, Relaxed);
            let _ = reply_numbers(received.reply, &[]);
            continue;
        }
        let (number, next) = (numbers[0], BY_NEXT.load(Relaxed));
        if number != next && LOST[0].load(Relaxed) == 0 {
            LOST[1].store(next, Relaxed);
            LOST[2].store(number, Relaxed);
            LOST[0].store(1, Relaxed);
        }
        BY_NEXT.store(number.wrapping_add(1), Relaxed);
        // The reading is taken and its mark written while the bystander waits in its call.
        let reading = if number % READING_EVERY == 0 {
            let used = match facts_of(BY_HANDLE.load(Relaxed)) {
                Ok(facts) => facts.used_nanoseconds,
                Err(refusal) => {
                    SERVER_REFUSED[2].store(refusal as u64, Relaxed);
                    0
                }
            };
            let count = Page(BY_PAGE.load(Relaxed)).get(slot::COUNT);
            let mark = MARK.fetch_add(1, Relaxed) + 1;
            println!("\n~{mark}");
            Some((mark, used, count))
        } else {
            None
        };
        if let Err(refusal) = reply_numbers(received.reply, &[number]) {
            SERVER_REFUSED[1].store(refusal as u64, Relaxed);
        }
        if let Some((mark, used, count)) = reading {
            let k = READINGS.load(Relaxed);
            println!("\nfaults: reading {} {k} ~{mark} {used} {count} {number}", BY_CODE.load(Relaxed));
            READINGS.store(k + 1, Relaxed);
        }
    }
}

/// The endpoint `t`'s second thread answers on; the thread is started when first asked for.
fn served() -> Result<u64, Why> {
    let known = SERVE_ON.load(Relaxed);
    if known != NO_HANDLE {
        return Ok(known);
    }
    let endpoint = need!("create-endpoint for the endpoint t answers on", create_endpoint(first::SELF));
    SERVE_ON.store(endpoint, Relaxed);
    if let Err(refusal) = start_thread(first::SELF, server, second_stack()) {
        SERVE_ON.store(NO_HANDLE, Relaxed);
        fail!("start-thread for the thread of t that answers was refused {}", refusal.name());
    }
    Ok(endpoint)
}

/// The endpoint of a unit with a share of 2 that answers every call at once.
static ECHO: AtomicU64 = AtomicU64::new(NO_HANDLE);

/// Lets the others run. `t`'s first thread has nothing to do while it waits for a unit to
/// end, fault or go on; were it to yield in a loop it would run whenever no one else does and
/// use up `t`'s budget, and the thread of `t` that answers the bystander would wait for the
/// budget to fill. So it calls a unit that answers at once, at a share of 2: it comes back when
/// every ready thread has had its turn, and no more often than that unit's share allows.
fn pause() {
    let echo = ECHO.load(Relaxed);
    let mut answer = [0u64; 1];
    if echo == NO_HANDLE || call_numbers(echo, &[0], &[], &mut answer).is_err() {
        yield_now();
    }
}

/// The unit `pause` calls, for this scenario.
fn echo(t: &mut T) -> Outcome {
    ECHO.store(NO_HANDLE, Relaxed);
    let endpoint = t.endpoint()?;
    let (memory, page) = t.page(role::SERVES)?;
    t.unit(
        "the unit t calls to let the others run",
        MIB,
        2,
        &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }],
    )?;
    t.started(&[("the unit t calls to let the others run", page)], 1)?;
    ECHO.store(endpoint, Relaxed);
    Ok(())
}

/// Looks and lets the others run until `seen` holds, or until `t` has used `nanoseconds` of
/// processor time.
fn poll(t: &T, nanoseconds: u64, mut seen: impl FnMut() -> bool) -> Result<bool, Why> {
    let start = t.time()?;
    loop {
        if seen() {
            return Ok(true);
        }
        if t.time()?.wrapping_sub(start) >= nanoseconds {
            return Ok(false);
        }
        pause();
    }
}

/// What the thread that answers could not do, if anything.
fn server_well() -> Outcome {
    for (n, what) in ["receive", "reply to the bystander", "read-unit on the bystander"].into_iter().enumerate() {
        let refused = SERVER_REFUSED[n].load(Relaxed);
        if refused != 0 {
            fail!("a {what} of the thread of t that answers was refused {}", status_name(refused));
        }
    }
    Ok(())
}

struct Bystander {
    code: u64,
    page: Page,
}

/// Waits until `upto` readings of the bystander were taken.
fn readings(t: &T, code: u64, upto: u64) -> Outcome {
    loop {
        let before = BY_NEXT.load(Relaxed);
        let came = poll(t, NO_READING, || READINGS.load(Relaxed) >= upto || BY_NEXT.load(Relaxed) != before)?;
        if READINGS.load(Relaxed) >= upto {
            return Ok(());
        }
        if !came {
            server_well()?;
            fail!(
                "the bystander's calls stopped: t received {} of them and took {} readings, and none came in {} ms of t's running (BS-{code})",
                before,
                READINGS.load(Relaxed),
                NO_READING / MILLISECOND
            );
        }
    }
}

/// "Given a bystander": created, calling, and `READINGS_AROUND` readings taken.
fn bystander_begins(t: &mut T, code: u64) -> Result<Bystander, Why> {
    let endpoint = served()?;
    let (memory, page) = t.page(role::BYSTANDER)?;
    page.set(slot::PARAMETER, 0);
    for counter in [&BY_NEXT, &READINGS, &STRAY, &LOST[0], &SERVER_REFUSED[0], &SERVER_REFUSED[1], &SERVER_REFUSED[2]] {
        counter.store(0, Relaxed);
    }
    BY_CODE.store(code, Relaxed);
    BY_PAGE.store(page.0, Relaxed);
    let handle = t.unit(
        "the bystander",
        MIB,
        BYSTANDER_SHARE,
        &[
            Pass { handle: memory, rights: PAGE_RIGHTS },
            Pass { handle: ITSELF, rights: right::READ },
            Pass { handle: endpoint, rights: right::CALL },
        ],
    )?;
    BY_ID.store(need!("t's read-unit on the bystander", facts_of(handle)).id, Relaxed);
    BY_HANDLE.store(handle, Relaxed);
    page.set(slot::PARAMETER, 1);
    readings(t, code, READINGS_AROUND)?;
    Ok(Bystander { code, page })
}

/// "The bystander is answered throughout", but for FS-35, which the host judges from the
/// readings: `READINGS_AROUND` more readings are taken, the bystander is told to stop, and
/// then every call it began was received by `t` in order and answered with its own number.
fn bystander_ends(t: &T, by: &Bystander, began: u64) -> Outcome {
    let code = by.code;
    let work_ended = READINGS.load(Relaxed);
    readings(t, code, work_ended + READINGS_AROUND)?;
    by.page.set(slot::GO, 1);
    if !poll(t, START_WAIT, || by.page.get(slot::STAGE) == 2)? {
        fail!("the bystander did not stop when told to: it began {} calls and t received {}", by.page.result(1), BY_NEXT.load(Relaxed));
    }
    BY_ID.store(PENDING, Relaxed);
    let (made, answered, received) = (by.page.result(1), by.page.result(2), BY_NEXT.load(Relaxed));
    println!(
        "\nfaults: BS-{code} the bystander began {made} calls; t received {received}, and {answered} were answered with their own number; {} readings, the work between readings {} and {}",
        READINGS.load(Relaxed),
        began - 1,
        work_ended
    );
    server_well()?;
    if LOST[0].load(Relaxed) != 0 {
        fail!(
            "a call of the bystander was lost: t received its call {} when call {} was to come",
            LOST[2].load(Relaxed),
            LOST[1].load(Relaxed)
        );
    }
    if by.page.result(0) != PENDING {
        fail!(
            "the bystander's call {} was not answered: {}",
            by.page.result(3),
            if by.page.result(0) == WRONG_ANSWER { "the reply did not carry its number" } else { status_name(by.page.result(0)) }
        );
    }
    if made != received || made != answered {
        fail!("the bystander began {made} calls, t received {received}, and {answered} were answered with their own number");
    }
    if STRAY.load(Relaxed) != 0 {
        fail!("{} calls that were not the bystander's arrived on the endpoint t answers on", STRAY.load(Relaxed));
    }
    Ok(())
}

/// The fault message the thread that answers received after the `taken` before it: for the
/// unit with the id `id`, whole. Its kind and address.
fn fault_message(t: &T, who: &str, id: u64, taken: &mut u64) -> Result<(u64, u64), Why> {
    loop {
        if !poll(t, START_WAIT, || FAULT_SEEN.load(Relaxed) != *taken)? {
            server_well()?;
            fail!(
                "no fault message for {who}, unit {id}, reached t in {} ms of its running; {}",
                START_WAIT / MILLISECOND,
                match facts_of_unit(id) {
                    Some(state::FAULTED) => "t reads it as faulted",
                    Some(_) => "t reads it as running",
                    None => "t does not list it among the units it created: it has ended",
                }
            );
        }
        absorb(taken);
        if FAULT_SEEN.load(Relaxed) != *taken {
            break;
        }
    }
    *taken += 1;
    let [length, capabilities, stamped, unit, kind, address] = [0, 1, 2, 3, 4, 5].map(|n| FAULT[n].load(Relaxed));
    if FAULT_SEEN.load(Relaxed) != *taken {
        fail!("{} fault messages reached t where one was to come, for {who}, unit {id}", FAULT_SEEN.load(Relaxed) + 1 - *taken);
    }
    if length != 24 || capabilities != 0 || stamped != id || unit != id {
        fail!(
            "the fault message for {who}, unit {id}, has {length} bytes and {capabilities} capabilities, names unit {unit} and its stamp unit {stamped}"
        );
    }
    Ok((kind, address))
}

/// The state of a unit `t` created, found by its id among `t`'s handles' units: only used to
/// say what became of a unit whose fault message did not come.
static LOOKED_AT: AtomicU64 = AtomicU64::new(NO_HANDLE);

fn facts_of_unit(id: u64) -> Option<u64> {
    match facts_of(LOOKED_AT.load(Relaxed)) {
        Ok(facts) if facts.id == id => Some(facts.state),
        _ => None,
    }
}

// ---- t: following a unit that makes calls ------------------------------------------------------

/// How often a unit that makes calls was created again, and why: it had ended, it had faulted
/// (by kind), or it waited in a `call` or a `receive` no one would answer.
struct Recreated {
    times: u64,
    ended: u64,
    faulted: [u64; 4],
    waiting: u64,
    /// Of those that waited, how many faulted as `t` ended them: their fault messages came.
    late: u64,
}

enum Gone {
    Ended,
    Faulted,
    Waiting,
}

/// Creates the unit with `make` and follows it until every call is made, creating it again
/// each time it is gone. Whatever the outcome, the last one is ended.
///
/// A unit is left waiting for good when one of its threads waits in a `call` or a `receive`
/// with no further call begun, while the unit that answers waits for a call, and each unit that
/// calls either waits in its call or has had two calls refused meanwhile (the unit takes
/// fewer bytes than it sends): neither will wake it, and nothing else can. `t` reads that from
/// `UnitFacts::waiting` of the three, the unit itself first and last, and waits for no time to
/// pass. Should that not come about, it takes the unit as left waiting after `LEFT_WAITING`.
fn drive(t: &T, who: &str, page: Page, others: Others, make: &dyn Fn() -> Result<u64, Refusal>) -> Result<Recreated, Why> {
    let mut current = NO_HANDLE;
    let outcome = driven(t, who, page, others, make, &mut current);
    if current != NO_HANDLE {
        let _ = end(current);
        let _ = drop_capability(current);
    }
    outcome
}

fn driven(
    t: &T,
    who: &str,
    page: Page,
    others: Others,
    make: &dyn Fn() -> Result<u64, Refusal>,
    current: &mut u64,
) -> Result<Recreated, Why> {
    let waits = |handle: u64| matches!(facts_of(handle), Ok(facts) if facts.waiting > 0);
    let mut recreated = Recreated { times: 0, ended: 0, faulted: [0; 4], waiting: 0, late: 0 };
    let mut taken = FAULT_SEEN.load(Relaxed);
    let late = LATE.load(Relaxed);
    let mut barren = 0;
    let written = [slot::ROLE, at::SEED, at::TOTAL, at::WHICH, at::T_ID].map(|slot| page.get(slot));
    loop {
        let begun = page.get(slot::COUNT);
        let now = [slot::ROLE, at::SEED, at::TOTAL, at::WHICH, at::T_ID].map(|slot| page.get(slot));
        if now != written {
            fail!("the page {who} counts in was written to, after {begun} calls: what t wrote there as {written:x?} reads {now:x?}");
        }
        page.set(slot::STAGE, 0);
        // The unit before this one may have left `t` its label, in its fault message.
        let _ = declassify(first::DECLASSIFY, LABEL);
        *current = match make() {
            Ok(handle) => handle,
            Err(refusal) => {
                fail!("create-unit for {who}, after {begun} calls and {} times, was refused {}", recreated.times, refusal.name())
            }
        };
        LOOKED_AT.store(*current, Relaxed);
        // A unit whose first call is `exit` may have ended before `t` reads it.
        let id = match facts_of(*current) {
            Ok(facts) => facts.id,
            Err(Refusal::Ended) => PENDING,
            Err(refusal) => fail!("t's read-unit on {who}, just created, was refused {}", refusal.name()),
        };
        let (mut seen, mut fresh, mut since) = (begun, true, 0);
        let mut called = others.calls.map(|(_, page)| page.get(slot::COUNT));
        let gone = loop {
            if id == PENDING {
                break Gone::Ended;
            }
            match page.get(slot::STAGE) {
                DONE => {
                    absorb(&mut taken);
                    recreated.late = LATE.load(Relaxed).wrapping_sub(late);
                    if FAULT_SEEN.load(Relaxed) != taken {
                        fail!("a fault message reached t for a unit it did not read as faulted: unit {}", FAULT[3].load(Relaxed));
                    }
                    return Ok(recreated);
                }
                WRITTEN_TO => {
                    let [number, a, b, c, d, e, f] = [0, 1, 2, 3, 4, 5, 6].map(|n| page.get(at::NUMBER + n));
                    let now = [slot::ROLE, at::SEED, at::TOTAL, at::WHICH, at::T_ID].map(|slot| page.get(slot));
                    fail!(
                        "the page {who} counts in, which no call of its own can name, was written to during its call {}: number {number} with {a:#x} {b:#x} {c:#x} {d:#x} {e:#x} {f:#x}, which returned {} and the value {:#x}; what t wrote there as {written:x?} reads {now:x?}; {who} is unit {id}",
                        page.get(slot::COUNT).wrapping_sub(1),
                        status_name(page.get(at::WRITTEN)),
                        page.get(at::WRITTEN + 1)
                    )
                }
                SETUP_FAILED => fail!(
                    "{who} could not map the memory it was passed: to read and write {}, to read {}",
                    status_name(page.result(0)),
                    status_name(page.result(1))
                ),
                _ => {}
            }
            let count = page.get(slot::COUNT);
            if count != seen {
                (seen, fresh) = (count, true);
                called = others.calls.map(|(_, page)| page.get(slot::COUNT));
                pause();
                continue;
            }
            match facts_of(*current) {
                Err(Refusal::Ended) => break Gone::Ended,
                Err(refusal) => fail!("t's read-unit on {who} was refused {}", refusal.name()),
                Ok(facts) if facts.state == state::FAULTED => break Gone::Faulted,
                Ok(facts) => {
                    if facts.waiting > 0
                        && waits(others.answers)
                        && (0..CALLERS).all(|n| {
                            let (handle, page) = others.calls[n];
                            waits(handle) || page.get(slot::COUNT).wrapping_sub(called[n]) >= 2
                        })
                        && waits(*current)
                        && page.get(slot::COUNT) == seen
                    {
                        break Gone::Waiting;
                    }
                    let now = t.time()?;
                    if fresh {
                        (since, fresh) = (now, false);
                    }
                    if facts.waiting > 0 && now - since >= LEFT_WAITING {
                        break Gone::Waiting;
                    }
                    if facts.waiting == 0 && now - since >= STALL {
                        let [number, a, b, c, d, e, f] = [0, 1, 2, 3, 4, 5, 6].map(|n| page.get(at::NUMBER + n));
                        fail!(
                            "{who} neither went on nor ended in {} ms of t's running: t reads it as running, with no thread waiting, and its call {} has not returned: number {number} with {a:#x} {b:#x} {c:#x} {d:#x} {e:#x} {f:#x}",
                            STALL / MILLISECOND,
                            seen.wrapping_sub(1)
                        );
                    }
                }
            }
            pause();
        };
        let how = match gone {
            Gone::Ended => {
                recreated.ended += 1;
                (0, 0)
            }
            Gone::Waiting => {
                recreated.waiting += 1;
                FORGIVEN[(recreated.waiting % 4) as usize].store(id, Relaxed);
                (4, 0)
            }
            Gone::Faulted => {
                let (kind, address) = fault_message(t, who, id, &mut taken)?;
                if !(1..=3).contains(&kind) {
                    fail!("the fault message for {who} says a kind the ABI does not name: {kind}");
                }
                recreated.faulted[kind as usize] += 1;
                (kind, address)
            }
        };
        let _ = end(*current);
        let _ = drop_capability(*current);
        *current = NO_HANDLE;
        recreated.times += 1;
        barren = if page.get(slot::COUNT) == begun { barren + 1 } else { 0 };
        if barren > 1000 {
            fail!(
                "{who} was created 1000 times in a row and began no call: it stays at {begun} calls; the last time it {}, at stage {} (0: before it had mapped its memory)",
                match how {
                    (0, _) => Why::new(format_args!("had ended")),
                    (4, _) => Why::new(format_args!("waited in a call or a receive")),
                    (kind, address) => Why::new(format_args!("had faulted, {} at {address:#x}", kind_name(kind))),
                },
                page.get(slot::STAGE)
            );
        }
    }
}

/// The units a unit that makes calls talks to: the one that answers, its handle and page;
/// and those that call, each with the page in which it counts its calls, refused ones too.
#[derive(Clone, Copy)]
struct Others {
    answers: u64,
    answers_page: Page,
    calls: [(u64, Page); CALLERS],
}

/// `create-unit` with labels, a clearance and a fault endpoint.
fn create_with(quota: u64, share: u64, labels: &[u64], clearance: &[u64], fault: u64, pass: &[Pass]) -> Result<u64, Refusal> {
    create_unit(&CreateUnit {
        image: first::IMAGE,
        quota,
        share,
        lineage: 0,
        lineage_length: 0,
        name_lineage: NO_HANDLE,
        labels: labels.as_ptr() as u64,
        label_count: labels.len() as u64,
        clearance: clearance.as_ptr() as u64,
        clearance_count: clearance.len() as u64,
        fault,
        pass: pass.as_ptr() as u64,
        pass_count: pass.len() as u64,
    })
}

/// The endpoints a unit that makes calls is given, and the units behind them: one that
/// answers calls on the first, `CALLERS` that call the second. With `labelled`, all are cleared
/// for `LABEL` and the first of those that call carries it: what it delivers gives the label
/// to the unit that makes calls, and that unit's calls and replies then carry it on.
fn peers(t: &mut T, labelled: bool) -> Result<(u64, u64, Others), Why> {
    let (answered, called) = (t.endpoint()?, t.endpoint()?);
    let cleared: &[u64] = if labelled { &[LABEL] } else { &[] };
    let (memory, answers_page) = t.page(role::SERVES)?;
    let pass = [Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: answered, rights: right::RECEIVE }];
    let answers = need!("create-unit for the unit that answers", create_with(MIB, 3, &[], cleared, NO_HANDLE, &pass));
    t.keep_unit(answers);
    t.started(&[("the unit that answers", answers_page)], 1)?;
    let mut calls = [(NO_HANDLE, answers_page); CALLERS];
    for n in 0..CALLERS {
        let (memory, page) = t.page(role::CALLS)?;
        let pass = [Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: called, rights: right::CALL }];
        let carried: &[u64] = if labelled && n == 0 { &[LABEL] } else { &[] };
        let handle = need!("create-unit for a unit that calls", create_with(MIB, 1, carried, cleared, NO_HANDLE, &pass));
        t.keep_unit(handle);
        t.started(&[("a unit that calls", page)], 1)?;
        calls[n] = (handle, page);
    }
    Ok((answered, called, Others { answers, answers_page, calls }))
}

/// What a unit that makes calls reported, in two or three lines; fails if a call returned a
/// status the ABI does not name.
fn tallied(name: &str, who: &str, page: Page, recreated: &Recreated) -> Outcome {
    let tally = |n: usize| page.get(at::TALLY + n);
    let begun = page.get(slot::COUNT);
    let returned: u64 = (0..TALLIES).map(tally).sum();
    println!(
        "\nfaults: {name} {who} began {begun} calls: {} accepted; refused no-capability {}, no-right {}, over-quota {}, too-large {}, ended {}, not-cleared {}, bad-argument {}; {} did not return",
        tally(0),
        tally(1),
        tally(2),
        tally(3),
        tally(4),
        tally(5),
        tally(6),
        tally(7),
        begun.wrapping_sub(returned)
    );
    println!(
        "\nfaults: {name} {who} was created again {} times: {} had ended, {} had faulted (memory {}, instruction {}, divide {}), {} waited in a call or a receive, {} of which faulted as t ended them",
        recreated.times,
        recreated.ended,
        recreated.faulted[1] + recreated.faulted[2] + recreated.faulted[3],
        recreated.faulted[1],
        recreated.faulted[2],
        recreated.faulted[3],
        recreated.waiting,
        recreated.late
    );
    let mut line = Text { bytes: [0; 160], used: 0 };
    for n in 0..NUMBERS {
        let _ = write!(line, " {}", page.get(at::ACCEPTED + n));
    }
    println!(
        "\nfaults: {name} accepted, by call number from 0, last those above {}:{}",
        call::LAST,
        core::str::from_utf8(&line.bytes[..line.used]).unwrap_or("?")
    );
    if tally(TALLIES - 1) != 0 {
        fail!(
            "{} calls of {who} returned a status the ABI does not name; the first, {:#x}, from call number {}",
            tally(TALLIES - 1),
            page.get(at::ODD),
            page.get(at::ODD + 1)
        );
    }
    Ok(())
}

// ---- t ----------------------------------------------------------------------------------------

/// BS-48's key: nothing `a` can read holds it.
static KEY: AtomicU64 = AtomicU64::new(0);

fn test(own: UnitFacts) -> ! {
    set_console(first::CONSOLE);
    let mut t = T::new(own.id);
    let alone: [(&str, fn(&mut T) -> Outcome); 1];
    let all: [(&str, fn(&mut T) -> Outcome); 11] = [
        ("BS-46 [reads an address it has not mapped]", |t| bs_46(t, fault::MEMORY)),
        ("BS-46 [executes the instruction hlt]", |t| bs_46(t, fault::INSTRUCTION)),
        ("BS-46 [divides by zero]", |t| bs_46(t, fault::DIVIDE)),
        ("BS-62", bs_62),
        ("BS-78 [its Receive structure]", |t| bs_78(t, 0)),
        ("BS-78 [its buffer for the bytes]", |t| bs_78(t, 1)),
        ("BS-78 [its buffer for the capabilities]", |t| bs_78(t, 2)),
        ("BS-78 [the place it named for the labels]", |t| bs_78(t, 3)),
        ("BS-63", bs_63),
        ("BS-47", bs_47),
        ("BS-48", bs_48),
    ];
    let scenarios: &[(&str, fn(&mut T) -> Outcome)] = if told(TOLD_ALONE) == 77 {
        println!("faults: told to run BS-77 alone");
        alone = [("BS-77", bs_77)];
        &alone
    } else {
        let seams = has_seams(&mut t);
        t.clean();
        match seams {
            Ok(true) => {
                println!("faults: a kernel with test seams: BS-64 alone");
                alone = [("BS-64", bs_64)];
                &alone
            }
            Ok(false) => {
                println!("faults: a kernel without test seams: every scenario but BS-64 and BS-77");
                &all
            }
            Err(why) => {
                println!("faults: whether the kernel has test seams is not known: {why}");
                &all
            }
        }
    };
    for &(name, scenario) in scenarios {
        let outcome = scenario(&mut t);
        t.clean();
        if name == "BS-48" {
            println!("\nfaults: BS-48 closed with the key {:016x}", KEY.load(Relaxed));
        }
        match outcome {
            Ok(()) => println!("{name}: passed"),
            Err(why) => println!("{name}: FAILED: {why}"),
        }
    }
    println!("faults: done");
    exit()
}

/// Whether this kernel has test seams: `t` asks one for a unit it makes for that.
fn has_seams(t: &mut T) -> Result<bool, Why> {
    let (memory, _) = t.page(role::IDLE)?;
    let handle = t.unit("a unit to ask for a seam", MIB, 1, &[Pass { handle: memory, rights: PAGE_RIGHTS }])?;
    match raw(call::TEST_SEAM, handle, seam::UNCHARGED_PAGES, 0, 0, 0, 0).0 {
        0 => Ok(true),
        refused if refused == Refusal::BadArgument as u64 => Ok(false),
        refused => fail!("t's test-seam for a unit it created was refused {}", status_name(refused)),
    }
}

/// BS-46, one row. `a` counts in its first thread; its second writes a line and faults; `t`,
/// waiting in `receive` on the endpoint it named, writes a line when it has the fault message.
/// The host takes the time between the two. Should no message come, a unit that began to run
/// when `a` was told to fault calls the endpoint after `NO_MESSAGE` of its own running, at a
/// share of 2: half a second and more.
fn bs_46(t: &mut T, kind: u64) -> Outcome {
    const NO_MESSAGE: u64 = 10 * MILLISECOND;
    let faults = t.endpoint()?;
    let (memory_late, page_late) = t.page(role::CALLS_LATE)?;
    page_late.set(slot::PARAMETER, NO_MESSAGE);
    t.unit(
        "the unit that calls should no fault message come",
        MIB,
        2,
        &[
            Pass { handle: memory_late, rights: PAGE_RIGHTS },
            Pass { handle: ITSELF, rights: right::READ },
            Pass { handle: faults, rights: right::CALL },
        ],
    )?;
    let (memory, page) = t.page(role::COUNTS_AND_FAULTS)?;
    page.set(slot::PARAMETER, kind);
    let pass = [
        Pass { handle: memory, rights: PAGE_RIGHTS },
        Pass { handle: ITSELF, rights: right::CREATE },
        Pass { handle: first::CONSOLE, rights: right::WRITE },
    ];
    let a = match create_faulting(first::IMAGE, QUOTA, FAULTING_A_SHARE, faults, &pass) {
        Ok(handle) => handle,
        Err(refusal) => fail!("create-unit for a, naming a fault endpoint, was refused {}", refusal.name()),
    };
    t.keep_unit(a);
    let id = need!("t's read-unit on a", facts_of(a)).id;
    let begun = t.started(&[("a", page), ("the unit that calls should no fault message come", page_late)], 1);
    if page.result(0) != 0 && page.result(0) != PENDING {
        fail!("a's start-thread was refused {}", status_name(page.result(0)));
    }
    begun?;
    if !t.wait(START_WAIT, || page.get(slot::COUNT_2) == 1)? {
        fail!("a's second thread did not run");
    }
    t.counting(&[("a", page)])?;
    page_late.set(slot::GO, 1);
    page.set(slot::GO, 1);
    let mut numbers = [0u64; 4];
    let mut taken = [NO_HANDLE; 1];
    let received = need!("t's receive on the endpoint it named for a's faults", receive_numbers(faults, &mut numbers, &mut taken));
    let at_receipt = page.get(slot::COUNT);
    if received.reply != NO_HANDLE {
        let _ = reply_numbers(received.reply, &[]);
        if page.result(1) != PENDING {
            fail!("a's second thread did not fault: the instruction returned");
        }
        fail!(
            "no fault message for a came on the endpoint t named before another unit, at a share of 2, had run {} ms and called it; a's second thread wrote that it was about to fault at {:#x}, and t reads a in state {}",
            NO_MESSAGE / MILLISECOND,
            page.get(slot::CURRENT),
            facts_of(a).map(|facts| facts.state).unwrap_or(PENDING)
        );
    }
    println!("faults: BS-46 t received {kind}");
    let arrived = Arrived {
        length: received.length,
        capability_count: received.capability_count,
        stamp_unit: received.stamp.unit,
        stamp: received.stamp,
        unit: numbers[0],
        kind: numbers[1],
        address: numbers[2],
    };
    let address = if kind == fault::MEMORY { NOT_MAPPED } else { page.get(slot::CURRENT) };
    arrived.expect("a", id, kind, address)?;
    match facts_of(a) {
        Ok(facts) if facts.state == state::FAULTED => {}
        Ok(facts) => fail!("after its fault message arrived t reads a in state {}, not faulted", facts.state),
        Err(refusal) => fail!("after its fault message arrived t's read-unit on a was refused {}", refusal.name()),
    }
    if page.result(1) != PENDING {
        fail!("a fault message arrived, and a's second thread ran on after the instruction");
    }
    let mut after = at_receipt;
    let moved = t.wait(STILL_FOR, || {
        after = page.get(slot::COUNT);
        after != at_receipt
    })?;
    if moved {
        fail!(
            "a's count, in its first thread, went from {at_receipt} to {after} after t had the fault message of its second ({} at {address:#x})",
            kind_name(kind)
        );
    }
    Ok(())
}

/// BS-62. The host looks at what the serial port carried between `t`'s two lines.
fn bs_62(t: &mut T) -> Outcome {
    let (memory, page) = t.page(role::PROBES)?;
    t.unit(
        "a",
        QUOTA,
        SHARE,
        &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: first::CONSOLE, rights: right::WRITE }],
    )?;
    t.started(&[("a", page)], 1)?;
    println!("faults: BS-62 a calls now");
    page.set(slot::GO, 1);
    let called = t.started(&[("a", page)], 2);
    println!("faults: BS-62 a has called");
    called?;
    page.set(slot::GO, 2);
    t.started(&[("a", page)], 3)?;
    for (n, (what, address, length)) in PROBES.into_iter().enumerate() {
        if page.result(n) != Refusal::BadArgument as u64 {
            fail!(
                "a's write-console with a buffer {what}, {length} bytes at {address:#x}: {}, not bad-argument",
                status_name(page.result(n))
            );
        }
    }
    if page.result(CONTROL) != 0 {
        fail!("a's write-console with bytes it has mapped, through the same handle: {}", status_name(page.result(CONTROL)));
    }
    Ok(())
}

/// BS-78's rows: what is mapped to read only.
const ROWS: [&str; 4] =
    ["its Receive structure", "its buffer for the bytes", "its buffer for the capabilities", "the place it named for the labels"];

/// BS-78, one row, twice: with `a` waiting in its call when `b` receives, and with `b` told to
/// receive first. In the second the kernel may refuse `b` before `a` calls, since it can see
/// then what it cannot write; the scenario's outcome is the same.
fn bs_78(t: &mut T, which: usize) -> Outcome {
    for caller_first in [true, false] {
        let outcome = bs_78_once(t, which, caller_first);
        t.clean();
        if let Err(why) = outcome {
            fail!("with {}: {why}", if caller_first { "a calling first" } else { "b receiving first" });
        }
    }
    Ok(())
}

fn bs_78_once(t: &mut T, which: usize, caller_first: bool) -> Outcome {
    let what = ROWS[which];
    let (endpoint, passed) = (t.endpoint()?, t.endpoint()?);
    let (object, _) = t.memory(1)?;
    let (memory_b, page_b) = t.page(role::RECEIVES)?;
    page_b.set(slot::PARAMETER, which as u64);
    let pass = [
        Pass { handle: memory_b, rights: PAGE_RIGHTS },
        Pass { handle: endpoint, rights: right::RECEIVE },
        Pass { handle: object, rights: PAGE_RIGHTS },
        Pass { handle: object, rights: right::READ | right::MAP },
    ];
    let b = need!("create-unit for b", create_with(QUOTA, SHARE, &[], &[LABEL], NO_HANDLE, &pass));
    t.keep_unit(b);
    let (memory_a, page_a) = t.page(role::CALLS_ONCE)?;
    let pass = [
        Pass { handle: memory_a, rights: PAGE_RIGHTS },
        Pass { handle: endpoint, rights: right::CALL },
        Pass { handle: passed, rights: right::CALL },
    ];
    // a holds a label, so that there is something to write where b named a place for labels.
    let a = need!("create-unit for a", create_with(QUOTA, SHARE, &[LABEL], &[LABEL], NO_HANDLE, &pass));
    t.keep_unit(a);
    let id_a = need!("t's read-unit on a", facts_of(a)).id;
    let begun = t.started(&[("a", page_a), ("b", page_b)], 1);
    if page_b.get(slot::STAGE) == SETUP_FAILED {
        fail!("b could not map its memory: to write {}, to read {}", status_name(page_b.result(0)), status_name(page_b.result(1)));
    }
    begun?;
    let a_waits = |t: &T| t.waiting(a, || page_a.result(0) != PENDING);
    if caller_first {
        page_a.set(slot::GO, 1);
        if !a_waits(t)? {
            fail!("a's call, which no one had received, did not wait: {}", status_name(page_a.result(0)));
        }
        page_b.set(slot::GO, 1);
    } else {
        page_b.set(slot::GO, 1);
        t.waiting(b, || page_b.get(slot::STAGE) >= 2)?;
        page_a.set(slot::GO, 1);
    }
    t.started(&[("b, in its receive,", page_b)], 2)?;
    if page_b.result(0) != Refusal::BadArgument as u64 {
        fail!(
            "b's receive with {what} mapped to read only: {}, not bad-argument; of what it named, written to were {}",
            status_name(page_b.result(0)),
            Written(page_b.result(1))
        );
    }
    if page_b.result(1) != 0 {
        fail!("b's receive was refused bad-argument, and written to were {}", Written(page_b.result(1)));
    }
    if page_b.result(2) != page_b.result(3) {
        fail!(
            "b's receive was refused bad-argument, and {} slots of its capability table were free before it and {} after",
            page_b.result(2),
            page_b.result(3)
        );
    }
    if page_b.result(4) != 0 {
        fail!("b's receive was refused bad-argument, and b then holds {} labels", page_b.result(4) as i64);
    }
    // a's call waits on: it was not delivered, and not refused.
    if !a_waits(t)? {
        fail!("after b's receive was refused, a's call did not wait on: it returned {}", status_name(page_a.result(0)));
    }
    page_b.set(slot::GO, 2);
    t.started(&[("b, in its next receive,", page_b)], 3)?;
    t.started(&[("a", page_a)], 2)?;
    if page_b.result(5) != 0 {
        fail!("b's next receive, with all it names mapped to write: {}", status_name(page_b.result(5)));
    }
    let [length, first, capabilities, replies, stamped, labels, label] = [6, 7, 8, 9, 10, 11, 12].map(|n| page_b.result(n));
    if length != 8 || first != SENT || capabilities != 1 || replies != 1 || stamped != id_a || labels != 1 || label != LABEL {
        fail!(
            "b's next receive gave {length} bytes that start {first:#x}, {capabilities} capabilities and {} reply handle, stamped unit {stamped} with {labels} labels, the first {label:#x}; a's call was 8 bytes, {SENT:#x}, one capability, from unit {id_a} with the label {LABEL}",
            if replies == 1 { "a" } else { "no" }
        );
    }
    if page_b.result(13) != 0 {
        fail!("the capability that came with a's call did not derive with call: {}", status_name(page_b.result(13)));
    }
    if page_b.result(14) != 0 || page_a.result(0) != 0 || page_a.result(1) != SENT + 1 {
        fail!(
            "b's reply: {}; a's call: {}, the reply carrying {:#x}, not {:#x}",
            status_name(page_b.result(14)),
            status_name(page_a.result(0)),
            page_a.result(1),
            SENT + 1
        );
    }
    Ok(())
}

/// Which of what `b` named were written to, from a bit for each.
struct Written(u64);

impl fmt::Display for Written {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.0 == 0 {
            return f.write_str("none");
        }
        let mut first = true;
        for (n, what) in ROWS.iter().enumerate() {
            if self.0 & (1 << n) != 0 {
                write!(f, "{}{}", if first { "" } else { ", " }, &what[what.find(' ').map_or(0, |at| at + 1)..])?;
                first = false;
            }
        }
        Ok(())
    }
}

/// BS-63. `b` holds no console capability; it holds what lets its calls get further than
/// their first check: its page, itself, two endpoints, an image, and memory to map.
fn bs_63(t: &mut T) -> Outcome {
    let endpoint = served()?;
    echo(t)?;
    let (answered, called, others) = peers(t, false)?;
    let (memory_a, page_a) = t.page(role::WRITES)?;
    t.unit(
        "a",
        QUOTA,
        5,
        &[Pass { handle: memory_a, rights: PAGE_RIGHTS }, Pass { handle: first::CONSOLE, rights: right::WRITE }],
    )?;
    t.started(&[("a", page_a)], 1)?;
    if page_a.result(0) != 0 {
        fail!("a's write-console through its console capability: {}", status_name(page_a.result(0)));
    }
    let (arena, _) = t.memory(ARENA_PAGES)?;
    let (memory_b, page_b) = t.page(role::CALLER)?;
    page_b.set(at::TOTAL, swept_total());
    page_b.set(at::WHICH, SWEEP);
    page_b.set(at::T_ID, t.id);
    let pass = [
        Pass { handle: memory_b, rights: PAGE_RIGHTS },
        Pass { handle: ITSELF, rights: right::READ | right::CREATE },
        Pass { handle: answered, rights: right::CALL },
        Pass { handle: called, rights: right::RECEIVE },
        Pass { handle: first::IMAGE, rights: right::READ },
        Pass { handle: arena, rights: PAGE_RIGHTS },
        Pass { handle: arena, rights: right::READ | right::MAP },
    ];
    let recreated = drive(t, "b", page_b, others, &|| create_faulting(first::IMAGE, 8 * MIB, A_SHARE, endpoint, &pass))?;
    tallied("BS-63", "b", page_b, &recreated)?;
    if page_b.get(slot::COUNT) != swept_total() {
        fail!("b began {} calls, not {}", page_b.get(slot::COUNT), swept_total());
    }
    if page_b.get(at::CONSOLE_ACCEPTED) != 0 {
        fail!("write-console was accepted {} times from b, which holds no console capability", page_b.get(at::CONSOLE_ACCEPTED));
    }
    server_well()
}

/// BS-47. Each unit faults in one of the three ways, in turn; its fault message goes to the
/// endpoint the bystander calls, and is looked at before the unit is ended and the next made.
fn bs_47(t: &mut T) -> Outcome {
    // Here `t` yields while it waits: a unit it called for each wait took 1,000 faults three
    // seconds, not one, and the bystander counted a tenth less in the time it was charged for.
    ECHO.store(NO_HANDLE, Relaxed);
    let by = bystander_begins(t, 47)?;
    let began = READINGS.load(Relaxed);
    let endpoint = served()?;
    let (memory, page) = t.page(role::FAULTS_AT_ONCE)?;
    let mut taken = FAULT_SEEN.load(Relaxed);
    let mut kinds = [0u64; 4];
    for n in 0..FAULTING_UNITS {
        let kind = 1 + n % 3;
        page.set(slot::PARAMETER, kind);
        page.set(slot::CURRENT, 0);
        page.set_result(0, PENDING);
        let handle = match create_faulting(first::IMAGE, MIB, FAULTING_SHARE, endpoint, &[Pass { handle: memory, rights: PAGE_RIGHTS }]) {
            Ok(handle) => handle,
            Err(refusal) => fail!("create-unit for unit {n} of {FAULTING_UNITS} was refused {}", refusal.name()),
        };
        LOOKED_AT.store(handle, Relaxed);
        let outcome = (|| {
            let id = need!("t's read-unit on a unit that is to fault", facts_of(handle)).id;
            let (said, address) = fault_message(t, "a unit that was to fault at once", id, &mut taken)?;
            let expected = if kind == fault::MEMORY { NOT_MAPPED } else { page.get(slot::CURRENT) };
            if said != kind || address != expected {
                fail!(
                    "unit {n} of {FAULTING_UNITS} was to fault with the kind {kind} ({}) at {expected:#x}; its fault message says {said} ({}) at {address:#x}",
                    kind_name(kind),
                    kind_name(said)
                );
            }
            match facts_of(handle) {
                Ok(facts) if facts.state == state::FAULTED => {}
                Ok(facts) => fail!("after its fault message t reads unit {n} of {FAULTING_UNITS} in state {}, not faulted", facts.state),
                Err(refusal) => fail!("after its fault message t's read-unit on unit {n} of {FAULTING_UNITS} was refused {}", refusal.name()),
            }
            if page.result(0) != PENDING {
                fail!("unit {n} of {FAULTING_UNITS} ran on after the instruction that was to fault");
            }
            Ok(())
        })();
        let ended = end(handle);
        let _ = drop_capability(handle);
        outcome?;
        if let Err(refusal) = ended {
            fail!("t's end of unit {n} of {FAULTING_UNITS}, faulted, was refused {}", refusal.name());
        }
        kinds[kind as usize] += 1;
    }
    println!(
        "\nfaults: BS-47 {FAULTING_UNITS} units faulted, each with its fault message: memory {}, instruction {}, divide {}",
        kinds[1], kinds[2], kinds[3]
    );
    bystander_ends(t, &by, began)
}

/// BS-48.
fn bs_48(t: &mut T) -> Outcome {
    let now = t.time()?;
    let seed = if told(TOLD_SEED) != 0 { told(TOLD_SEED) } else { now | 1 };
    let key = Seeded(now.rotate_left(29) ^ 0x6B65_795F_6F66_5F74 | 1).full();
    KEY.store(key, Relaxed);
    println!("faults: BS-48 seed {seed}");
    println!("faults: BS-48 key {key:016x}");
    let endpoint = served()?;
    echo(t)?;
    let (answered, called, others) = peers(t, true)?;
    // What `a` passes addresses of, and may write to the console: bytes of another seed.
    let (arena, arena_at) = t.memory(ARENA_PAGES)?;
    let mut filling = Seeded(seed.rotate_left(17) ^ 0x6172_656E_615F_6F66 | 1);
    for n in 0..ARENA_BYTES / 8 {
        // SAFETY: `t` maps the object here, to write.
        unsafe { write_volatile((arena_at + n * 8) as *mut u64, filling.full()) }
    }
    let by = bystander_begins(t, 48)?;
    let began = READINGS.load(Relaxed);
    let (memory, page) = t.page(role::CALLER)?;
    page.set(at::SEED, seed);
    page.set(slot::COUNT, told(TOLD_FIRST).min(SEEDED_CALLS));
    page.set(at::TOTAL, SEEDED_CALLS);
    page.set(at::WHICH, SEEDED);
    page.set(at::T_ID, t.id);
    let pass = [
        Pass { handle: memory, rights: PAGE_RIGHTS },
        Pass { handle: ITSELF, rights: right::READ | right::CREATE },
        Pass { handle: answered, rights: right::CALL },
        Pass { handle: called, rights: right::RECEIVE },
        Pass { handle: first::IMAGE, rights: right::READ },
        Pass { handle: arena, rights: PAGE_RIGHTS },
        Pass { handle: arena, rights: right::READ | right::MAP },
        Pass { handle: first::CONSOLE, rights: right::WRITE },
        Pass { handle: first::NAME_LINEAGE, rights: 0 },
        Pass { handle: first::DECLASSIFY, rights: 0 },
    ];
    let driven = drive(t, "a", page, others, &|| create_with(8 * MIB, A_SHARE, &[], &[LABEL], endpoint, &pass));
    let _ = declassify(first::DECLASSIFY, LABEL);
    // `a` is ended: what follows is `t`'s alone, after a line end for what `a` left unfinished.
    println!("\nfaults: BS-48 a is ended, after {} calls", page.get(slot::COUNT));
    let recreated = match driven {
        Ok(recreated) => recreated,
        Err(why) => {
            let _ = tallied("BS-48", "a", page, &Recreated { times: 0, ended: 0, faulted: [0; 4], waiting: 0, late: 0 });
            return Err(why);
        }
    };
    tallied("BS-48", "a", page, &recreated)?;
    if page.get(slot::COUNT) != SEEDED_CALLS {
        fail!("a began {} calls, not {SEEDED_CALLS}", page.get(slot::COUNT));
    }
    // What was delivered: a's calls as the unit that answers saw them, the calls a received,
    // and a's replies as the units that call saw them.
    let made = page.get(at::ACCEPTED + call::CALL as usize);
    let received = page.get(at::ACCEPTED + call::RECEIVE as usize);
    let (with_capabilities, with_labels) = (others.answers_page.result(0), others.answers_page.result(1));
    let mut replies = [0u64; 3];
    for (_, caller) in others.calls {
        for n in 0..3 {
            replies[n] += caller.result(n);
        }
    }
    println!(
        "\nfaults: BS-48 delivered: {made} calls of a answered, of the {} that arrived {with_capabilities} with a capability and {with_labels} from a holding a label; {received} calls received by a; {} replies of a, {} with a capability and {} from a holding a label",
        others.answers_page.get(slot::COUNT),
        replies[0],
        replies[1],
        replies[2]
    );
    let least = |of: u64| of * SEEDED_CALLS / 1_000_000;
    if made + received < least(DELIVERED_CALLS) || replies[0] < least(DELIVERED_REPLIES) {
        fail!(
            "{} calls were delivered, a's and those to a, and {} replies of a: fewer than {} and {}",
            made + received,
            replies[0],
            least(DELIVERED_CALLS),
            least(DELIVERED_REPLIES)
        );
    }
    if with_capabilities == 0 || with_labels == 0 || replies[1] == 0 || replies[2] == 0 {
        fail!(
            "of what was delivered, {with_capabilities} calls and {} replies carried a capability, and {with_labels} calls and {} replies came from a holding a label: none of one kind",
            replies[1],
            replies[2]
        );
    }
    bystander_ends(t, &by, began)
}

/// `a`, counting in a page `t` marks for the host: its handle and page.
fn marked(t: &mut T, number: u64, share: u64, faults: u64) -> Result<(u64, Page), Why> {
    let (memory, page) = t.page(role::COUNTS)?;
    let mut seeded = Seeded(t.time()? | 1);
    let mark = [seeded.full(), seeded.full()];
    // The page holds each number with every bit turned: what `t` keeps of the two as it writes
    // them out is then not what the host looks for.
    page.set(at::MARK, !mark[0]);
    page.set(at::MARK + 1, !mark[1]);
    let a = match create_faulting(first::IMAGE, QUOTA, share, faults, &[Pass { handle: memory, rights: PAGE_RIGHTS }]) {
        Ok(handle) => handle,
        Err(refusal) => fail!("create-unit for a was refused {}", refusal.name()),
    };
    t.keep_unit(a);
    t.counting(&[("a", page)])?;
    println!("faults: BS-{number} a counts in the page marked {:016x}{:016x}", mark[0], mark[1]);
    Ok((a, page))
}

/// How far `t` sees `a` count on, after it marked the page, before the kernel is made to stop:
/// more than half a second of `a`'s running, five times what the host takes to find the page.
const SEEN_COUNTING: u64 = 100_000_000;

/// `t` has itself seen `a`'s count move, by `SEEN_COUNTING` since the page was marked: the
/// host, which first has to find the page in the machine's memory, has by then read the count
/// several times as it moved. Time is not waited for: just after boot `t`'s processor time
/// runs ahead of the time that passes.
fn seen_counting(t: &T, page: Page) -> Outcome {
    let marked_at = page.get(slot::COUNT);
    for _ in 0..10 {
        if t.wait(START_WAIT, || page.get(slot::COUNT).wrapping_sub(marked_at) >= SEEN_COUNTING)? {
            return Ok(());
        }
    }
    fail!(
        "a's count went from {marked_at} to {} in {} ms of t's running: too little for the host to see it move",
        page.get(slot::COUNT),
        10 * START_WAIT / MILLISECOND
    )
}

/// BS-64. Returns only if the kernel went on.
fn bs_64(t: &mut T) -> Outcome {
    let (a, page) = marked(t, 64, 50, NO_HANDLE)?;
    seen_counting(t, page)?;
    println!("faults: BS-64 t asks the kernel to panic");
    let returned = test_seam(a, seam::PANIC);
    let at_return = page.get(slot::COUNT);
    let mut after = at_return;
    let moved = t.wait(STILL_FOR, || {
        after = page.get(slot::COUNT);
        after != at_return
    })?;
    fail!(
        "test-seam for a panic returned to t: {}; a's count then {}",
        status_name(status(&returned)),
        if moved { "went on" } else { "stood still" }
    )
}

/// BS-77. `t` waits for a fault message of `a`, so that `a` alone runs when the host raises the
/// interrupt, for all of its share of 90. Returns only if something reached `t`.
fn bs_77(t: &mut T) -> Outcome {
    let faults = t.endpoint()?;
    let (_, page) = marked(t, 77, 90, faults)?;
    seen_counting(t, page)?;
    println!("faults: BS-77 t waits for a fault message of a");
    let mut numbers = [0u64; 4];
    match receive_numbers(faults, &mut numbers, &mut []) {
        Ok(received) if received.reply == NO_HANDLE => {
            println!("faults: BS-77 t received a fault message for a: kind {} at {:#x}", numbers[1], numbers[2]);
            fail!("t received a fault message for a, unit {}: kind {} ({}) at {:#x}", numbers[0], numbers[1], kind_name(numbers[1]), numbers[2])
        }
        Ok(received) => fail!("a call of {} bytes from unit {} arrived on a's fault endpoint", received.length, received.stamp.unit),
        Err(refusal) => fail!("t's receive on a's fault endpoint was refused {}", refusal.name()),
    }
}
