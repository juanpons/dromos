//! The test unit of area 1.2, "Capabilities": BS-8 to BS-14 and BS-65 to BS-68 of
//! specs/BEHAVIOUR-SPECS.md.
//!
//! Booted as the first unit it is `t`: it runs each scenario and writes one console line for
//! it, `BS-n: passed` or `BS-n: FAILED: <what was observed>`, then `capabilities: done`.
//!
//! The units a scenario names are created from this same image, and report in a page they
//! share with `t` (see the crate's lib.rs). `t` never waits in a call: it watches the pages,
//! so a unit that a wrong kernel leaves blocked is reported, not waited for. Where a scenario
//! has `t` call (BS-67), a second thread of `t` makes the call.
//!
//! BS-8 and BS-9 name a unit that "was passed no capability". Such a unit can tell `t`
//! nothing but whether it ended. So each of the two is run twice:
//!   - by a unit holding one capability, a page to report in, which says what it observed
//!     (it leaves its own handle 0 out of BS-8's handles);
//!   - by a unit passed no capability at all, which ends if everything was as the scenario
//!     says and runs on for ever if not. It learns which scenario it is for, and its seed,
//!     from the lineage identity in its own stamp, which `t` named; where that cannot be
//!     had, from its unit id: odd for BS-8, even for BS-9.
//! The scenario passes if both do.

#![no_std]
#![no_main]

use core::fmt::{self, Write as _};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use dromos_test_units::{
    NOT_DONE, Outcome, PAGE_RIGHTS, PENDING, Page, RIGHTS, ROLE_KNOCK, ROLE_PAGE, SECOND, START_WAIT, Seeded, T, Why,
    buffer, call_numbers, create, create_named, facts_of, fail, knock, message, need, receive_numbers, reply_numbers,
    slot, status, status_name,
};
use unit::abi::{
    Call, CreateUnit, ITSELF, MOVE, NO_HANDLE, PAGE, Pass, Receive, Refusal, Stamp, UnitFacts, call, fault, first, right,
    state,
};
use unit::{
    create_endpoint, create_memory, create_unit, derive, drop_capability, end, exit, map, println, raw, revoke, set_console, start_thread, unmap,
    write_console, yield_now,
};

// ---- What a run can change -------------------------------------------------------------------

/// How long `t` waits for a unit to do a scenario's work, in its own processor time.
const WORK_WAIT: u64 = 5 * SECOND;
/// BS-8: the handles tried, and how many seeded 64-bit values besides. Fixed by the scenario.
const HANDLES: u64 = 1024;
const VALUES: u64 = 1_000;
/// BS-9: the system call numbers tried. Fixed by the scenario. Each is called `ROUNDS` times.
const NUMBERS: u64 = 256;
const ROUNDS: u64 = 4;
/// BS-12: the pattern, fixed by the scenario, and the size of the memory object holding it.
const PATTERN: u8 = 0xA5;
const PATTERN_PAGES: u64 = 4;

const QUOTA: u64 = 4 * 1024 * 1024;
const SHARE: u64 = 5;
/// The share of the units of BS-8 and BS-9, which have the most to do.
const BARE_SHARE: u64 = 30;

/// Where a created unit maps a memory object a scenario is about.
const OBJECT_AT: u64 = 0x5000_0000;
/// An address no unit here maps (BS-68).
const NOT_MAPPED: u64 = 0x6000_0000;
/// BS-67: what a buffer holds before a `receive`, and what `t`'s call carries.
const UNTOUCHED: u64 = 0x5E17_1E55;
const FROM_T: u64 = 0x7CA11;
/// BS-68: one byte more than a message may carry. Fixed by the scenario.
const TOO_MANY_BYTES: usize = 4097;

mod role {
    /// BS-8 and BS-9, by the unit that holds a page to report in. Parameter 0: the seed.
    pub const NO_HANDLE: u64 = 1;
    pub const THREE_THINGS: u64 = 2;
    /// Counts.
    pub const COUNT: u64 = 3;
    /// BS-10: makes the call parameter 0 names on handle 1.
    pub const LACKING: u64 = 4;
    /// BS-11: derives from handle 1.
    pub const DERIVE: u64 = 5;
    /// BS-12: passes handle 2 in a call on handle 1; and receives it on handle 1.
    pub const GIVE: u64 = 6;
    pub const TAKE: u64 = 7;
    /// BS-13: derives from handle 2, passes that on handle 1, and revokes it when told to.
    pub const CHAIN_FIRST: u64 = 8;
    /// BS-13: receives on handle 1, derives from what arrived, and passes that on handle 2.
    pub const CHAIN_MIDDLE: u64 = 9;
    /// BS-13, BS-14: receives a capability on handle 1, and uses it when told to.
    pub const HOLD: u64 = 10;
    /// BS-14: derives two from handle 3, passes them on handles 1 and 2, revokes the first.
    pub const FORK: u64 = 11;
    /// BS-65: makes the three creating calls naming handle 1, and again when told to.
    pub const CREATE: u64 = 12;
    /// BS-66: maps handle 2 and moves it in calls on handle 1; and receives it on handle 1.
    pub const MOVE_GIVE: u64 = 13;
    pub const MOVE_TAKE: u64 = 14;
    /// BS-67: derives from handle 2, passes that on handle 1, revokes it when told to and
    /// then waits in receive on handle 2.
    pub const WAIT_FIRST: u64 = 15;
    /// BS-67: receives a capability on handle 1 and waits in receive through it.
    pub const WAIT_SECOND: u64 = 16;
    /// BS-68: makes the call of the row parameter 0 names, when told to.
    pub const SAID_FIRST: u64 = 17;
    /// BS-68: creates an endpoint with handle 2 and passes a capability for it on handle 1.
    pub const MAKER: u64 = 18;
}

/// The stages of BS-9's unit.
const EXITING: u64 = 1;
const EXIT_RETURNED: u64 = 2;

#[unsafe(no_mangle)]
fn main(capabilities: u64) {
    if capabilities == 0 {
        bare()
    }
    // The first unit holds itself as `first::SELF` and has no creator; a created unit holds
    // there what a scenario gave it, or nothing.
    match facts_of(first::SELF) {
        Ok(facts) if facts.creator == 0 => test(facts),
        _ => created(),
    }
}

// ---- BS-8 and BS-9, as the unit runs them ------------------------------------------------------

fn idle() -> ! {
    loop {
        yield_now();
    }
}

fn seed_of_id(id: u64) -> u64 {
    id.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1
}

/// The lineage identity that tells a unit passed no capability what it is for.
fn lineage_of(scenario: u8, seed: u64) -> [u8; 9] {
    let mut lineage = [scenario; 9];
    lineage[1..].copy_from_slice(&seed.to_le_bytes());
    lineage
}

fn lineage_word(stamp: &Stamp) -> u64 {
    let mut word = [0u8; 8];
    word.copy_from_slice(&stamp.lineage[1..9]);
    u64::from_le_bytes(word)
}

/// The unit passed no capability: it ends if all was as its scenario says, and else runs on.
fn bare() -> ! {
    let Ok(stamp) = unit::stamp() else { idle() };
    let (scenario, seed) = if stamp.lineage_length == 9 && (stamp.lineage[0] == 8 || stamp.lineage[0] == 9) {
        (stamp.lineage[0], lineage_word(&stamp))
    } else {
        (if stamp.unit % 2 == 1 { 8 } else { 9 }, seed_of_id(stamp.unit))
    };
    if scenario == 8 {
        if no_handle(seed, None) == 0 {
            exit()
        }
    } else {
        let (wrong, last) = three_things(seed, None);
        if wrong == 0 {
            raw(call::EXIT, last[0], last[1], last[2], last[3], last[4], last[5]);
        }
    }
    idle()
}

/// The unit's own stamp, in results 9 to 14: the status of `stamp`, the unit id, the lineage
/// identity's length, its first byte and its next eight, and the number of labels.
fn report_stamp(page: Page, result: &Result<Stamp, Refusal>) {
    page.set_result(9, status(result));
    if let Ok(stamp) = result {
        page.set_result(10, stamp.unit);
        page.set_result(11, stamp.lineage_length);
        page.set_result(12, stamp.lineage[0] as u64);
        page.set_result(13, lineage_word(stamp));
        page.set_result(14, stamp.labels);
    }
}

/// BS-8: every system call that takes a handle, as `try_handle` numbers them.
const TRIES: [&str; 17] = [
    "derive",
    "drop",
    "revoke",
    "map",
    "unmap",
    "call",
    "receive",
    "reply",
    "create-unit (the image)",
    "create-unit (the image, name-lineage, the fault endpoint and a capability to pass)",
    "end",
    "read-unit",
    "declassify",
    "create-memory",
    "create-endpoint",
    "start-thread",
    "write-console",
];

/// One system call naming `handle`, every other argument being one the call takes.
fn try_handle(which: usize, handle: u64) -> u64 {
    let mut numbers = [0u64; 1];
    let mut answer = [0u64; 1];
    let mut taken = [NO_HANDLE; 1];
    match which {
        0 => status(&derive(handle, right::READ)),
        1 => status(&drop_capability(handle)),
        2 => status(&revoke(handle)),
        3 => status(&map(handle, OBJECT_AT, right::READ)),
        4 => status(&unmap(handle, OBJECT_AT)),
        5 => status(&call_numbers(handle, &numbers, &[], &mut answer)),
        6 => status(&receive_numbers(handle, &mut numbers, &mut taken)),
        7 => status(&reply_numbers(handle, &numbers)),
        8 => status(&create(handle, 16 * PAGE, 1, &[])),
        9 => {
            let lineage = *b"test";
            let pass = [Pass { handle, rights: right::READ }];
            status(&create_unit(&CreateUnit {
                image: handle,
                quota: 16 * PAGE,
                share: 1,
                lineage: lineage.as_ptr() as u64,
                lineage_length: lineage.len() as u64,
                name_lineage: handle,
                labels: 0,
                label_count: 0,
                clearance: 0,
                clearance_count: 0,
                fault: handle,
                pass: pass.as_ptr() as u64,
                pass_count: 1,
            }))
        }
        10 => status(&end(handle)),
        11 => status(&facts_of(handle)),
        12 => raw(call::DECLASSIFY, handle, 0, 0, 0, 0, 0).0,
        13 => status(&create_memory(handle, 1)),
        14 => status(&create_endpoint(handle)),
        15 => start_thread_with(handle),
        _ => status(&write_console(handle, b"capabilities: written through a handle the table does not hold\n")),
    }
}

/// BS-8. Says how many calls were not refused `no-capability`. With a page, the unit holds it
/// as handle 0, which is left out, and reports: 0 how many calls it made, 1 how many were not
/// refused `no-capability`, and of the first of those 2 which call, 3 the handle, 4 the
/// status; 5 a bit for each call that had one; 9 to 14 its stamp.
fn no_handle(seed: u64, page: Option<Page>) -> u64 {
    let mut seeded = Seeded(seed);
    let (mut calls, mut wrong, mut which_wrong) = (0u64, 0u64, 0u64);
    for n in 0..HANDLES + VALUES {
        let handle = if n < HANDLES { n } else { seeded.full() };
        if page.is_some() && handle == 0 {
            continue;
        }
        for which in 0..TRIES.len() {
            if let Some(page) = page {
                page.set(slot::CURRENT, which as u64);
                page.set(slot::CURRENT + 1, handle);
            }
            let returned = try_handle(which, handle);
            calls += 1;
            if returned != Refusal::NoCapability as u64 {
                wrong += 1;
                which_wrong |= 1 << which;
                if let (1, Some(page)) = (wrong, page) {
                    page.set_result(2, which as u64);
                    page.set_result(3, handle);
                    page.set_result(4, returned);
                }
            }
        }
    }
    if let Some(page) = page {
        page.set_result(0, calls);
        page.set_result(1, wrong);
        page.set_result(5, which_wrong);
    }
    wrong
}

/// BS-9, all but the `exit`: every number from 1 to 255, `ROUNDS` times, with seeded
/// arguments; `stamp` is given a buffer to write to, and seeded arguments after it. Says how
/// many calls were not as the scenario says, and the seeded arguments for the `exit`.
/// With a page it reports: 0 how many calls it made, 1 how many were not as the scenario
/// says, and of the first of those 2 the number, 3 the status, 4 the value; 5 to 8 a bit for
/// each number that had one; 9 to 14 its stamp as first read; 15 the status of `yield`.
fn three_things(seed: u64, page: Option<Page>) -> (u64, [u64; 6]) {
    let mut seeded = Seeded(seed);
    let mut first_stamp: Option<Stamp> = None;
    let (mut calls, mut wrong) = (0u64, 0u64);
    let mut numbers_wrong = [0u64; 4];
    for _ in 0..ROUNDS {
        for number in 1..NUMBERS {
            let mut arguments = [0u64; 6];
            for argument in &mut arguments {
                *argument = seeded.full();
            }
            let mut stamp = Stamp::empty();
            if number == call::STAMP {
                arguments[0] = &raw mut stamp as u64;
            }
            if let Some(page) = page {
                page.set(slot::CURRENT, number);
            }
            let (returned, value) =
                raw(number, arguments[0], arguments[1], arguments[2], arguments[3], arguments[4], arguments[5]);
            calls += 1;
            let as_said = match number {
                call::YIELD => {
                    if let Some(page) = page {
                        page.set_result(15, returned);
                    }
                    returned == 0
                }
                call::STAMP => {
                    // SAFETY: the kernel may have written `stamp` through the address passed.
                    let stamp = unsafe { read_volatile(&raw const stamp) };
                    match first_stamp {
                        None if returned == 0 => {
                            first_stamp = Some(stamp);
                            if let Some(page) = page {
                                report_stamp(page, &Ok(stamp));
                            }
                            stamp.unit != 0
                        }
                        // A unit's stamp reads the same each time: it holds no label yet.
                        Some(first) => {
                            returned == 0
                                && stamp.unit == first.unit
                                && stamp.lineage_length == first.lineage_length
                                && stamp.lineage == first.lineage
                                && stamp.labels == first.labels
                        }
                        None => {
                            if let Some(page) = page {
                                page.set_result(9, returned);
                            }
                            false
                        }
                    }
                }
                _ => Refusal::from_status(returned).is_some(),
            };
            if !as_said {
                wrong += 1;
                numbers_wrong[(number / 64) as usize] |= 1 << (number % 64);
                if let (1, Some(page)) = (wrong, page) {
                    page.set_result(2, number);
                    page.set_result(3, returned);
                    page.set_result(4, value);
                }
            }
        }
    }
    if let Some(page) = page {
        page.set_result(0, calls);
        page.set_result(1, wrong);
        for (n, bits) in numbers_wrong.iter().enumerate() {
            page.set_result(5 + n, *bits);
        }
    }
    let mut last = [0u64; 6];
    for argument in &mut last {
        *argument = seeded.full();
    }
    (wrong, last)
}

// ---- The created units -----------------------------------------------------------------------

fn created() -> ! {
    if map(0, ROLE_PAGE, right::READ | right::WRITE).is_err() {
        exit()
    }
    let page = Page(ROLE_PAGE);
    match page.get(slot::ROLE) {
        role::NO_HANDLE => {
            report_stamp(page, &unit::stamp());
            no_handle(page.parameter(0), Some(page));
            page.set(slot::STAGE, 1);
            idle()
        }
        role::THREE_THINGS => {
            let (_, last) = three_things(page.parameter(0), Some(page));
            page.set(slot::STAGE, EXITING);
            raw(call::EXIT, last[0], last[1], last[2], last[3], last[4], last[5]);
            page.set(slot::STAGE, EXIT_RETURNED);
            idle()
        }
        role::COUNT => {
            let mut n = 0u64;
            loop {
                n = n.wrapping_add(1);
                page.set(slot::COUNT, n);
            }
        }
        role::LACKING => lacking(page),
        role::DERIVE => deriver(page),
        role::GIVE => giver(page),
        role::TAKE => taker(page),
        role::CHAIN_FIRST => chain_first(page),
        role::CHAIN_MIDDLE => chain_middle(page),
        role::HOLD => holder(page),
        role::FORK => fork(page),
        role::CREATE => creator(page),
        role::MOVE_GIVE => move_giver(page),
        role::MOVE_TAKE => move_taker(page),
        role::WAIT_FIRST => wait_first(page),
        role::WAIT_SECOND => wait_second(page),
        role::SAID_FIRST => said_first(page),
        role::MAKER => maker(page),
        ROLE_KNOCK => knock(page),
        _ => exit(),
    }
}

fn wait_go(page: Page) {
    while page.get(slot::GO) == 0 {
        yield_now();
    }
}

/// The rights a capability accepts, each tried alone in a `derive`.
fn rights_accepted(handle: u64) -> u64 {
    let mut accepted = 0;
    for &rights in &RIGHTS {
        if let Ok(derived) = derive(handle, rights) {
            accepted |= rights;
            let _ = drop_capability(derived);
        }
    }
    accepted
}

/// A call on a capability that changes nothing if it works: a derivation, given back.
fn works(handle: u64) -> u64 {
    match derive(handle, right::READ) {
        Ok(derived) => {
            let _ = drop_capability(derived);
            0
        }
        Err(refusal) => refusal as u64,
    }
}

/// How many of the bytes mapped at `OBJECT_AT` are not the pattern.
fn not_pattern(bytes: u64) -> u64 {
    let mut others = 0;
    for n in 0..bytes {
        // SAFETY: the unit mapped a memory object of this many bytes there, readable.
        if unsafe { read_volatile((OBJECT_AT + n) as *const u8) } != PATTERN {
            others += 1;
        }
    }
    others
}

// ---- Creating, which needs a capability for the unit itself (FS-63) ----------------------------

const THREAD_STACK: usize = 16 * 1024;

#[repr(C, align(16))]
struct Stack([u8; THREAD_STACK]);

/// One for each thread a unit here may start: a second `start-thread` that a wrong kernel
/// accepts must not run on the first's stack.
static mut THREAD_STACKS: [Stack; 2] = [Stack([0; THREAD_STACK]), Stack([0; THREAD_STACK])];

fn stack_top(n: usize) -> u64 {
    (&raw const THREAD_STACKS) as u64 + ((n + 1) * THREAD_STACK) as u64
}

fn thread_stack_top() -> u64 {
    stack_top(0)
}

/// A thread a creating call started: it counts in the page, if the unit maps one.
extern "C" fn started_thread() -> ! {
    let page = Page(ROLE_PAGE);
    if page.get(slot::ROLE) == role::CREATE {
        let mut n = 0u64;
        loop {
            n = n.wrapping_add(1);
            page.set(slot::COUNT_2, n);
        }
    }
    idle()
}

fn start_thread_with(handle: u64) -> u64 {
    status(&start_thread(handle, started_thread, thread_stack_top()))
}

/// BS-65's `a`, `b` and `c`: makes the three creating calls naming handle 1. Results:
/// 0 create-memory, 1 create-endpoint, 2 start-thread; when told to go on: 3 to 5 the same.
fn creator(page: Page) -> ! {
    for round in 0..2 {
        page.set_result(3 * round, status(&create_memory(1, 1)));
        page.set_result(3 * round + 1, status(&create_endpoint(1)));
        page.set_result(3 * round + 2, status(&start_thread(1, started_thread, stack_top(round))));
        page.set(slot::STAGE, round as u64 + 1);
        wait_go(page);
    }
    idle()
}

// ---- BS-66: a capability moved ---------------------------------------------------------------

/// What BS-66's `a` is doing, as it writes it before it does it.
const MOVING: [&str; 5] = [
    "starting",
    "mapping its memory object",
    "its call moving the capability with more bytes than b takes",
    "reading where it mapped the object, after that call",
    "its call moving the capability with the bytes b takes",
];

/// BS-66's `a`. Parameter 0: the bytes of the memory object. Results: 0 its map of handle 2
/// and 1 how many bytes read there are not the pattern; 2 the call on handle 1 moving handle
/// 2 with 16 bytes; then 3 the rights handle 2 accepts and 4 how many bytes read where it is
/// mapped are not the pattern; 5 the call moving it with 8 bytes; 6 a call on handle 2 after.
/// Then it reads where it had mapped the object: stage 3 before, and after, should the read
/// return, 7 the byte and stage 4.
fn move_giver(page: Page) -> ! {
    let bytes = page.parameter(0);
    let mut answer = [0u64; 1];
    page.set(slot::CURRENT, 1);
    let mapped = map(2, OBJECT_AT, right::READ);
    page.set_result(0, status(&mapped));
    if mapped.is_ok() {
        page.set_result(1, not_pattern(bytes));
    }
    page.set(slot::CURRENT, 2);
    page.set_result(2, status(&call_numbers(1, &[1, 1], &[2 | MOVE], &mut answer)));
    page.set_result(3, rights_accepted(2));
    page.set(slot::CURRENT, 3);
    if mapped.is_ok() {
        page.set_result(4, not_pattern(bytes));
    }
    page.set(slot::CURRENT, 4);
    page.set_result(5, status(&call_numbers(1, &[2], &[2 | MOVE], &mut answer)));
    page.set_result(6, works(2));
    page.set(slot::STAGE, 2);
    page.set(slot::STAGE, 3);
    // SAFETY: none is claimed: the scenario says this read faults, and reports it if not.
    let byte = unsafe { read_volatile(OBJECT_AT as *const u8) };
    page.set_result(7, byte as u64);
    page.set(slot::STAGE, 4);
    idle()
}

/// BS-66's `b`, which takes 8 bytes. Results: 0 its receive on handle 1, 1 how many
/// capabilities arrived and 2 the number the call carried, 1 for the call that was to be
/// refused and 2 for the other; then of the capability that arrived 3 the rights it accepts,
/// 4 a map to read and 5 how many bytes read through it are not the pattern.
fn move_taker(page: Page) -> ! {
    let mut numbers = [0u64; 1];
    let mut taken = [NO_HANDLE; 2];
    let received = receive_numbers(1, &mut numbers, &mut taken);
    page.set_result(0, status(&received));
    if let Ok(received) = received {
        page.set_result(1, received.capability_count);
        page.set_result(2, numbers[0]);
        let _ = reply_numbers(received.reply, &[]);
        page.set_result(3, rights_accepted(taken[0]));
        let mapped = map(taken[0], OBJECT_AT, right::READ);
        page.set_result(4, status(&mapped));
        if mapped.is_ok() {
            page.set_result(5, not_pattern(page.parameter(0)));
        }
    }
    page.set(slot::STAGE, 1);
    idle()
}

// ---- BS-67: a revoke and a thread already waiting ----------------------------------------------

/// BS-67's `a`. Results: 0 its derivation of handle 2, an endpoint, with receive, 1 the call
/// passing it on handle 1; when told to go on: 2 the revoke of the derivation; then, stage 2
/// before and 3 after, 3 its own receive on handle 2, 4 the number that arrived and 5 the
/// unit id in its stamp.
fn wait_first(page: Page) -> ! {
    let mut answer = [0u64; 1];
    let derived = derive(2, right::RECEIVE);
    page.set_result(0, status(&derived));
    if let Ok(derived) = derived {
        page.set_result(1, status(&call_numbers(1, &[0], &[derived], &mut answer)));
        page.set(slot::STAGE, 1);
        wait_go(page);
        page.set_result(2, status(&revoke(derived)));
        let mut numbers = [UNTOUCHED; 1];
        page.set(slot::STAGE, 2);
        let received = receive_numbers(2, &mut numbers, &mut []);
        page.set_result(3, status(&received));
        if let Ok(received) = received {
            page.set_result(4, numbers[0]);
            page.set_result(5, received.stamp.unit);
            let _ = reply_numbers(received.reply, &[1]);
        }
        page.set(slot::STAGE, 3);
    }
    idle()
}

/// BS-67's `b`. Results: 0 its receive on handle 1 and 1 how many capabilities arrived; then,
/// stage 1 before and 2 after, 2 its receive through the capability that arrived, and what
/// that receive left: 3 the first number of its buffer, 4 the length and 5 the reply handle.
fn wait_second(page: Page) -> ! {
    let mut none = [0u64; 1];
    let mut taken = [NO_HANDLE; 2];
    let received = receive_numbers(1, &mut none, &mut taken);
    page.set_result(0, status(&received));
    if let Ok(received) = received {
        page.set_result(1, received.capability_count);
        let _ = reply_numbers(received.reply, &[]);
        let mut numbers = [UNTOUCHED; 1];
        let mut arguments = Receive {
            buffer: buffer(&mut numbers, &mut []),
            length: 0,
            capability_count: 0,
            reply: NO_HANDLE,
            stamp: Stamp::empty(),
        };
        page.set(slot::STAGE, 1);
        let result = unit::receive(taken[0], &mut arguments);
        page.set_result(2, status(&result));
        // SAFETY: `numbers` is this function's; the kernel may have written it.
        page.set_result(3, unsafe { read_volatile(numbers.as_ptr()) });
        page.set_result(4, arguments.length);
        page.set_result(5, arguments.reply);
        if result.is_ok() {
            let _ = reply_numbers(arguments.reply, &[2]);
        }
        page.set(slot::STAGE, 2);
    }
    idle()
}

// ---- BS-68: what is wrong with a handle is said first -------------------------------------------

static TOO_MANY: [u8; TOO_MANY_BYTES] = [0; TOO_MANY_BYTES];

/// A call carrying 4,097 bytes.
fn call_too_large(handle: u64) -> u64 {
    let mut answer = [0u64; 1];
    let mut send = message(&[], &[]);
    send.bytes = TOO_MANY.as_ptr() as u64;
    send.length = TOO_MANY_BYTES as u64;
    let mut arguments = Call {
        send,
        reply: buffer(&mut answer, &mut []),
        reply_length: 0,
        reply_capability_count: 0,
        stamp: Stamp::empty(),
    };
    status(&unit::call(handle, &mut arguments))
}

/// BS-68's rows.
mod said {
    pub const NOTHING: u64 = 1;
    pub const NO_CALL: u64 = 2;
    pub const DESTROYED: u64 = 3;
    pub const NO_MAP: u64 = 4;
    pub const NO_CREATE: u64 = 5;
    pub const NO_WRITE: u64 = 6;
}

/// BS-68's `a`. The row's capability is handle 1; for the destroyed endpoint it arrives in a
/// call on handle 1: 1 that receive, 2 how many capabilities arrived, 3 the rights the one
/// that did accepts. When told to go on: 0 what the row's call returned.
fn said_first(page: Page) -> ! {
    let row = page.parameter(0);
    let mut handle = 1;
    if row == said::DESTROYED {
        let mut none = [0u64; 1];
        let mut taken = [NO_HANDLE; 2];
        let received = receive_numbers(1, &mut none, &mut taken);
        page.set_result(1, status(&received));
        if let Ok(received) = received {
            page.set_result(2, received.capability_count);
            let _ = reply_numbers(received.reply, &[]);
            page.set_result(3, rights_accepted(taken[0]));
        }
        handle = taken[0];
    }
    page.set(slot::STAGE, 1);
    wait_go(page);
    let returned = match row {
        said::NOTHING | said::NO_CALL | said::DESTROYED => call_too_large(handle),
        said::NO_MAP => status(&map(1, OBJECT_AT + 1, right::READ)),
        said::NO_CREATE => status(&create_memory(1, 0)),
        said::NO_WRITE => raw(call::WRITE_CONSOLE, 1, NOT_MAPPED, 16, 0, 0, 0).0,
        _ => NOT_DONE,
    };
    page.set_result(0, returned);
    page.set(slot::STAGE, 2);
    idle()
}

/// The unit whose endpoint BS-68 has destroyed: it holds itself as handle 2. Results:
/// 0 create-endpoint, 1 its derivation with receive alone, 2 the call passing that on handle 1.
fn maker(page: Page) -> ! {
    let mut answer = [0u64; 1];
    let endpoint = create_endpoint(2);
    page.set_result(0, status(&endpoint));
    if let Ok(endpoint) = endpoint {
        let derived = derive(endpoint, right::RECEIVE);
        page.set_result(1, status(&derived));
        if let Ok(derived) = derived {
            page.set_result(2, status(&call_numbers(1, &[0], &[derived], &mut answer)));
        }
    }
    page.set(slot::STAGE, 1);
    idle()
}

/// The calls of BS-10's rows.
mod lacks {
    pub const READ_UNIT: u64 = 1;
    pub const END: u64 = 2;
    pub const MAP_TO_READ: u64 = 3;
    pub const MAP_TO_WRITE: u64 = 4;
    pub const CALL: u64 = 5;
    pub const RECEIVE: u64 = 6;
    pub const WRITE_CONSOLE: u64 = 7;
    pub const CREATE_MEMORY: u64 = 8;
    pub const CREATE_ENDPOINT: u64 = 9;
    pub const START_THREAD: u64 = 10;
}

/// BS-10's `a`. Result 0: what the call on handle 1 returned.
fn lacking(page: Page) -> ! {
    let mut numbers = [0u64; 1];
    let mut answer = [0u64; 1];
    let mut taken = [NO_HANDLE; 1];
    let returned = match page.parameter(0) {
        lacks::READ_UNIT => status(&facts_of(1)),
        lacks::END => status(&end(1)),
        lacks::MAP_TO_READ => status(&map(1, OBJECT_AT, right::READ)),
        lacks::MAP_TO_WRITE => status(&map(1, OBJECT_AT, right::READ | right::WRITE)),
        lacks::CALL => status(&call_numbers(1, &numbers, &[], &mut answer)),
        lacks::RECEIVE => status(&receive_numbers(1, &mut numbers, &mut taken)),
        lacks::WRITE_CONSOLE => {
            status(&write_console(1, b"capabilities: written through a console capability without the right write\n"))
        }
        lacks::CREATE_MEMORY => status(&create_memory(1, 1)),
        lacks::CREATE_ENDPOINT => status(&create_endpoint(1)),
        lacks::START_THREAD => start_thread_with(1),
        _ => NOT_DONE,
    };
    page.set_result(0, returned);
    page.set(slot::STAGE, 1);
    idle()
}

/// BS-11's `a`. Results: 0 the rights its capability accepts, 1 the derivation with read
/// alone, 2 the rights that one accepts, 3 a map to read through it, which lacks the right
/// map, 4 the derivation with read and write.
fn deriver(page: Page) -> ! {
    page.set_result(0, rights_accepted(1));
    let first = derive(1, right::READ);
    page.set_result(1, status(&first));
    if let Ok(first) = first {
        page.set_result(2, rights_accepted(first));
        page.set_result(3, status(&map(first, OBJECT_AT, right::READ)));
    }
    page.set_result(4, status(&derive(1, right::READ | right::WRITE)));
    page.set(slot::STAGE, 1);
    idle()
}

/// BS-12's `a`. Parameter 0: the bytes of the memory object. Results: 0 the call passing its
/// capability, handle 2, on handle 1; then of its own capability 1 the rights it accepts,
/// 2 a map to read and 3 how many bytes read through it are not the pattern.
fn giver(page: Page) -> ! {
    let mut answer = [0u64; 1];
    page.set_result(0, status(&call_numbers(1, &[0], &[2], &mut answer)));
    page.set_result(1, rights_accepted(2));
    let mapped = map(2, OBJECT_AT, right::READ);
    page.set_result(2, status(&mapped));
    if mapped.is_ok() {
        page.set_result(3, not_pattern(page.parameter(0)));
    }
    page.set(slot::STAGE, 1);
    idle()
}

/// BS-12's `b`. Results: 0 the receive and 1 how many capabilities arrived; then of the one
/// that did 2 the rights it accepts, 3 a map to write, 4 a map to read and 5 how many bytes
/// read through it are not the pattern.
fn taker(page: Page) -> ! {
    let mut numbers = [0u64; 1];
    let mut taken = [NO_HANDLE; 2];
    let received = receive_numbers(1, &mut numbers, &mut taken);
    page.set_result(0, status(&received));
    if let Ok(received) = received {
        page.set_result(1, received.capability_count);
        let _ = reply_numbers(received.reply, &[]);
        let handle = taken[0];
        page.set_result(2, rights_accepted(handle));
        let writable = map(handle, OBJECT_AT, right::READ | right::WRITE);
        page.set_result(3, status(&writable));
        if writable.is_ok() {
            let _ = unmap(handle, OBJECT_AT);
        }
        let mapped = map(handle, OBJECT_AT, right::READ);
        page.set_result(4, status(&mapped));
        if mapped.is_ok() {
            page.set_result(5, not_pattern(page.parameter(0)));
        }
    }
    page.set(slot::STAGE, 1);
    idle()
}

/// Receives one capability on handle 1 and replies. Results: 0 the receive, 1 how many
/// capabilities arrived, 2 a call on the one that did.
fn take_one(page: Page) -> u64 {
    let mut numbers = [0u64; 1];
    let mut taken = [NO_HANDLE; 2];
    let received = receive_numbers(1, &mut numbers, &mut taken);
    page.set_result(0, status(&received));
    if let Ok(received) = received {
        page.set_result(1, received.capability_count);
        let _ = reply_numbers(received.reply, &[]);
        page.set_result(2, works(taken[0]));
    }
    taken[0]
}

/// BS-13's `a`. Results: 0 its derivation of handle 2, 1 the call passing it on handle 1;
/// when told to go on: 2 the revoke of the derivation, 3 a call on the derivation after.
fn chain_first(page: Page) -> ! {
    let mut answer = [0u64; 1];
    let derived = derive(2, right::READ | right::MAP);
    page.set_result(0, status(&derived));
    if let Ok(derived) = derived {
        page.set_result(1, status(&call_numbers(1, &[0], &[derived], &mut answer)));
        page.set(slot::STAGE, 1);
        wait_go(page);
        page.set_result(2, status(&revoke(derived)));
        page.set_result(3, works(derived));
        page.set(slot::STAGE, 2);
    }
    idle()
}

/// BS-13's `b`. Results: 0 to 2 as `take_one`, 3 its derivation of what arrived, 4 the call
/// passing that on handle 2; when told to go on: 5 its next call on what arrived, 6 a map
/// through it, 7 a call on its own derivation.
fn chain_middle(page: Page) -> ! {
    let mut answer = [0u64; 1];
    let held = take_one(page);
    let derived = derive(held, right::READ | right::MAP);
    page.set_result(3, status(&derived));
    if let Ok(derived) = derived {
        page.set_result(4, status(&call_numbers(2, &[0], &[derived], &mut answer)));
    }
    page.set(slot::STAGE, 1);
    wait_go(page);
    page.set_result(5, works(held));
    page.set_result(6, status(&map(held, OBJECT_AT, right::READ)));
    page.set_result(7, derived.map_or(NOT_DONE, works));
    page.set(slot::STAGE, 2);
    idle()
}

/// BS-13's `c`, BS-14's `b` and `d`. Results: 0 to 2 as `take_one`; when told to go on:
/// 5 its next call on what arrived, 6 a map to read through it.
fn holder(page: Page) -> ! {
    let held = take_one(page);
    page.set(slot::STAGE, 1);
    wait_go(page);
    page.set_result(5, works(held));
    page.set_result(6, status(&map(held, OBJECT_AT, right::READ)));
    page.set(slot::STAGE, 2);
    idle()
}

/// BS-14's `a`. Results: 0 and 1 its two derivations of handle 3, 2 and 3 the calls passing
/// them on handles 1 and 2; when told to go on: 4 the revoke of the first; then of its source
/// 5 a call on it, 6 a map to write through it, 7 whether a byte written there read back;
/// and 8 a call on the first derivation, the one the revoke was called on.
fn fork(page: Page) -> ! {
    let mut answer = [0u64; 1];
    let first = derive(3, right::READ | right::MAP);
    let second = derive(3, right::READ | right::MAP);
    page.set_result(0, status(&first));
    page.set_result(1, status(&second));
    if let (Ok(first), Ok(second)) = (first, second) {
        page.set_result(2, status(&call_numbers(1, &[0], &[first], &mut answer)));
        page.set_result(3, status(&call_numbers(2, &[0], &[second], &mut answer)));
        page.set(slot::STAGE, 1);
        wait_go(page);
        page.set_result(4, status(&revoke(first)));
        page.set_result(5, works(3));
        let mapped = map(3, OBJECT_AT, right::READ | right::WRITE);
        page.set_result(6, status(&mapped));
        if mapped.is_ok() {
            // SAFETY: the unit has just mapped its memory object there, writable.
            let read = unsafe {
                write_volatile(OBJECT_AT as *mut u8, 0x5A);
                read_volatile(OBJECT_AT as *const u8)
            };
            page.set_result(7, (read != 0x5A) as u64);
        }
        page.set_result(8, works(first));
        page.set(slot::STAGE, 2);
    }
    idle()
}

// ---- t ---------------------------------------------------------------------------------------

/// Whether a lineage identity `t` names reaches the unit's stamp; else a unit passed no
/// capability learns what it is for from its unit id.
static LINEAGE: AtomicBool = AtomicBool::new(true);

/// A set of rights, by name.
struct Rights(u64);

impl fmt::Display for Rights {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let names = ["read", "write", "map", "call", "receive", "end", "create"];
        let mut any = false;
        for (n, name) in names.iter().enumerate() {
            if self.0 & (1 << n) != 0 {
                write!(f, "{}{name}", if any { "+" } else { "" })?;
                any = true;
            }
        }
        if !any {
            f.write_str("no right")?;
        }
        Ok(())
    }
}

/// A system call's name, for a number of BS-9.
struct Number(u64);

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const NAMES: [&str; 20] = [
            "exit",
            "yield",
            "stamp",
            "derive",
            "drop",
            "revoke",
            "create-memory",
            "map",
            "unmap",
            "create-endpoint",
            "call",
            "receive",
            "reply",
            "create-unit",
            "end",
            "read-unit",
            "start-thread",
            "declassify",
            "write-console",
            "test-seam",
        ];
        match NAMES.get(self.0 as usize) {
            Some(name) => write!(f, "{} ({name})", self.0),
            None => write!(f, "{}", self.0),
        }
    }
}

/// What a unit reported, when it is not what was expected.
fn expect(what: &str, reported: u64, expected: u64) -> Outcome {
    if reported != expected {
        fail!("{what}: {}, not {}", status_name(reported), status_name(expected));
    }
    Ok(())
}

fn test(own: UnitFacts) -> ! {
    set_console(first::CONSOLE);
    let mut t = T::new(own.id);
    // BS-67 comes last: it leaves `t` a second thread, which a wrong kernel may leave waiting.
    let scenarios: [(u64, fn(&mut T) -> Outcome); 11] = [
        (8, bs_8),
        (9, bs_9),
        (10, bs_10),
        (11, bs_11),
        (12, bs_12),
        (13, bs_13),
        (14, bs_14),
        (65, bs_65),
        (66, bs_66),
        (68, bs_68),
        (67, bs_67),
    ];
    for (number, scenario) in scenarios {
        let outcome = scenario(&mut t);
        t.clean();
        match outcome {
            Ok(()) => println!("BS-{number}: passed"),
            Err(why) => println!("BS-{number}: FAILED: {why}"),
        }
        if number == 68 {
            // No scenario words it: a line of its own, which gates nothing.
            let outcome = held_after_refusal(&mut t);
            t.clean();
            match outcome {
                Ok(()) => println!("capabilities: held after a refused create-unit: passed"),
                Err(why) => println!("capabilities: held after a refused create-unit: FAILED: {why}"),
            }
        }
    }
    println!("capabilities: done");
    exit()
}

/// A unit of BS-8 or BS-9: its handle, its id if it could be read, and the seed it uses.
/// One passed no capability is told what it is for by its lineage identity or, where that
/// cannot be had, is created anew until its unit id says it.
fn bare_unit(t: &mut T, scenario: u8, seed: u64, pass: &[Pass]) -> Result<(u64, Option<u64>, u64), Why> {
    if LINEAGE.load(Ordering::Relaxed) {
        let lineage = lineage_of(scenario, seed);
        match create_named(first::IMAGE, QUOTA, BARE_SHARE, &lineage, first::NAME_LINEAGE, pass) {
            Ok(handle) => {
                t.keep_unit(handle);
                return Ok((handle, facts_of(handle).ok().map(|facts| facts.id), seed));
            }
            Err(refusal) => {
                LINEAGE.store(false, Ordering::Relaxed);
                println!(
                    "capabilities: note: create-unit naming a lineage identity of 9 bytes was refused {}",
                    refusal.name()
                );
            }
        }
    }
    for _ in 0..4 {
        let handle = need!("create-unit for a", create(first::IMAGE, QUOTA, BARE_SHARE, pass));
        t.keep_unit(handle);
        if !pass.is_empty() {
            return Ok((handle, facts_of(handle).ok().map(|facts| facts.id), seed));
        }
        let id = need!("t's read-unit on a", facts_of(handle)).id;
        if (id % 2 == 1) == (scenario == 8) {
            let seed = seed_of_id(id);
            println!("capabilities: BS-{scenario} seed {seed} for a passed no capability, from its unit id {id}");
            return Ok((handle, Some(id), seed));
        }
        let _ = end(handle);
    }
    fail!("in 4 tries no unit got an id that tells a, passed no capability, to run BS-{scenario}")
}

/// Whether the reporting unit's stamp carries the lineage identity `t` named for it. If not,
/// says so once, and the unit passed no capability is told what it is for by its unit id.
fn lineage_arrived(page: Page, scenario: u8, seed: u64) {
    if !LINEAGE.load(Ordering::Relaxed) {
        return;
    }
    let arrived = page.result(9) == 0
        && page.result(11) == 9
        && page.result(12) == scenario as u64
        && page.result(13) == seed;
    if !arrived {
        LINEAGE.store(false, Ordering::Relaxed);
        println!(
            "capabilities: note: a's stamp ({}) carries a lineage identity of {} bytes, not the 9 t named",
            status_name(page.result(9)),
            page.result(11)
        );
    }
}

fn fresh_seed(t: &T, scenario: u64) -> Result<u64, Why> {
    let seed = Seeded(t.time()?.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1).full() | 1;
    println!("capabilities: BS-{scenario} seed {seed}");
    Ok(seed)
}

/// The unit passed no capability ends if all it saw was as the scenario says.
fn bare_ends(t: &mut T, scenario: u8, seed: u64, saw: &str) -> Outcome {
    let (a, id, _) = bare_unit(t, scenario, seed, &[])?;
    if !t.wait(WORK_WAIT, || t.ended(a, id))? {
        fail!(
            "a, passed no capability, did not end within {} ms of t's running: it saw {saw}, which a unit holding only a page to report in did not",
            WORK_WAIT / 1_000_000
        );
    }
    Ok(())
}

/// BS-8.
fn bs_8(t: &mut T) -> Outcome {
    let seed = fresh_seed(t, 8)?;
    let (memory, page) = t.page(role::NO_HANDLE)?;
    page.set(slot::PARAMETER, seed);
    let (reporter, id, _) = bare_unit(t, 8, seed, &[Pass { handle: memory, rights: PAGE_RIGHTS }])?;
    if !t.wait(WORK_WAIT, || page.get(slot::STAGE) >= 1)? {
        let which = (page.get(slot::CURRENT) as usize).min(TRIES.len() - 1);
        fail!(
            "a, holding only a page to report in, {} in {} with handle {:#x}: no return in {} ms of t's running",
            if t.ended(reporter, id) { "ended" } else { "stopped" },
            TRIES[which],
            page.get(slot::CURRENT + 1),
            WORK_WAIT / 1_000_000
        );
    }
    lineage_arrived(page, 8, seed);
    let (calls, wrong) = (page.result(0), page.result(1));
    if wrong != 0 {
        let mut why = Why::empty();
        let _ = write!(
            why,
            "{wrong} of {calls} calls by a, holding only a page to report in (its handle 0, left out), were not refused no-capability; the first: {} with handle {:#x} returned {}; so did:",
            TRIES[(page.result(2) as usize).min(TRIES.len() - 1)],
            page.result(3),
            status_name(page.result(4))
        );
        for (n, name) in TRIES.iter().enumerate() {
            if page.result(5) & (1 << n) != 0 {
                let _ = write!(why, " {name};");
            }
        }
        return Err(why);
    }
    let expected = (HANDLES + VALUES - 1) * TRIES.len() as u64;
    if calls != expected {
        fail!("a made {calls} calls, not the {expected} of {} handles and {VALUES} values", HANDLES - 1);
    }
    bare_ends(t, 8, seed, "a call that was not refused no-capability")
}

/// BS-9.
fn bs_9(t: &mut T) -> Outcome {
    let seed = fresh_seed(t, 9)?;
    let (memory, page) = t.page(role::THREE_THINGS)?;
    page.set(slot::PARAMETER, seed);
    let (reporter, id, _) = bare_unit(t, 9, seed, &[Pass { handle: memory, rights: PAGE_RIGHTS }])?;
    if !t.wait(WORK_WAIT, || page.get(slot::STAGE) >= EXITING)? {
        fail!(
            "a, holding only a page to report in, {} in system call number {}: no return in {} ms of t's running",
            if t.ended(reporter, id) { "ended" } else { "stopped" },
            Number(page.get(slot::CURRENT)),
            WORK_WAIT / 1_000_000
        );
    }
    lineage_arrived(page, 9, seed);
    let (calls, wrong) = (page.result(0), page.result(1));
    if wrong != 0 {
        let mut why = Why::empty();
        let _ = write!(
            why,
            "{wrong} of {calls} calls by a, holding only a page to report in, were not as the scenario says; the first: number {} returned {} with the value {:#x}; the numbers:",
            Number(page.result(2)),
            status_name(page.result(3)),
            page.result(4)
        );
        let mut listed = 0;
        for number in 0..NUMBERS {
            if page.result(5 + (number / 64) as usize) & (1 << (number % 64)) != 0 {
                listed += 1;
                if listed <= 12 {
                    let _ = write!(why, " {};", Number(number));
                }
            }
        }
        if listed > 12 {
            let _ = write!(why, " and {} more", listed - 12);
        }
        return Err(why);
    }
    if calls != ROUNDS * (NUMBERS - 1) {
        fail!("a made {calls} calls, not {}", ROUNDS * (NUMBERS - 1));
    }
    expect("a's yield", page.result(15), 0)?;
    expect("a's stamp", page.result(9), 0)?;
    if let Some(id) = id {
        if page.result(10) != id {
            fail!("a's stamp carries unit id {}, and a's is {id}", page.result(10));
        }
    }
    if !t.wait(START_WAIT, || t.ended(reporter, id) || page.get(slot::STAGE) == EXIT_RETURNED)?
        || page.get(slot::STAGE) == EXIT_RETURNED
    {
        fail!(
            "exit did not end a: {}",
            if page.get(slot::STAGE) == EXIT_RETURNED { "the call returned" } else { "t still reads a as not ended" }
        );
    }
    bare_ends(t, 9, seed, "a call that was not as the scenario says, or its exit returned")
}

/// BS-65. `b`, passed nothing, could say nothing: it holds the page it reports in and no
/// more, as `c` holds its page and the capability for `a`. (BS-8 has a unit passed nothing at
/// all make the three calls.)
fn bs_65(t: &mut T) -> Outcome {
    let (memory_a, page_a) = t.page(role::CREATE)?;
    let (memory_b, page_b) = t.page(role::CREATE)?;
    let (memory_c, page_c) = t.page(role::CREATE)?;
    let a = t.unit(
        "a",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_a, rights: PAGE_RIGHTS }, Pass { handle: ITSELF, rights: right::CREATE }],
    )?;
    t.unit("b", QUOTA, SHARE, &[Pass { handle: memory_b, rights: PAGE_RIGHTS }])?;
    t.unit("c", QUOTA, SHARE, &[Pass { handle: memory_c, rights: PAGE_RIGHTS }, Pass { handle: a, rights: right::CREATE }])?;
    t.started(&[("a", page_a), ("b", page_b), ("c", page_c)], 1)?;
    let calls = ["create-memory", "create-endpoint", "start-thread"];
    for (name, page, expected) in [
        ("a, passed itself with create", page_a, 0),
        ("b, passed nothing but its page", page_b, Refusal::NoCapability as u64),
        ("c, passed a with create", page_c, Refusal::BadArgument as u64),
    ] {
        for (n, call) in calls.iter().enumerate() {
            if page.result(n) != expected {
                fail!("{call} by {name}: {}, not {}", status_name(page.result(n)), status_name(expected));
            }
        }
    }
    let before = page_a.get(slot::COUNT_2);
    if !t.wait(START_WAIT, || page_a.get(slot::COUNT_2) != before)? {
        fail!("the thread a started does not run: its count stayed {before}");
    }
    if page_b.get(slot::COUNT_2) != 0 || page_c.get(slot::COUNT_2) != 0 {
        fail!("a thread runs in b or c, whose start-thread was refused");
    }
    need!("t's revoke of its capability for a", revoke(a));
    page_a.set(slot::GO, 1);
    t.started(&[("a, after t's revoke", page_a)], 2)?;
    for (n, call) in calls.iter().enumerate() {
        let returned = page_a.result(3 + n);
        if returned != Refusal::NoCapability as u64 {
            fail!("{call} by a after t revoked its capability for a: {}, not no-capability", status_name(returned));
        }
    }
    Ok(())
}

/// BS-10's rows: the object, the right its capability lacks, the call, and what `a` is told.
const ROWS: [(&str, &str, &str, u64); 11] = [
    ("unit", "read", "read-unit", lacks::READ_UNIT),
    ("unit", "end", "end", lacks::END),
    ("unit", "create", "create-memory", lacks::CREATE_MEMORY),
    ("unit", "create", "create-endpoint", lacks::CREATE_ENDPOINT),
    ("unit", "create", "start-thread", lacks::START_THREAD),
    ("memory object", "read", "map to read", lacks::MAP_TO_READ),
    ("memory object", "write", "map to write", lacks::MAP_TO_WRITE),
    ("memory object", "map", "map to read", lacks::MAP_TO_READ),
    ("endpoint", "call", "call", lacks::CALL),
    ("endpoint", "receive", "receive", lacks::RECEIVE),
    ("console", "write", "write-console", lacks::WRITE_CONSOLE),
];

/// BS-10. One `a` for each row, holding its page and the row's capability. The line is the
/// outline's: it says `passed` if every row was refused `no-right`, and else names the rows.
fn bs_10(t: &mut T) -> Outcome {
    let named = "the unit a's capability names";
    let (counted_memory, counted) = t.page(role::COUNT)?;
    let unit = t.unit(named, QUOTA, SHARE, &[Pass { handle: counted_memory, rights: PAGE_RIGHTS }])?;
    t.counting(&[(named, counted)])?;
    let (memory, _) = t.memory(1)?;
    let endpoint = t.endpoint()?;
    let capabilities = [
        (unit, right::END | right::CREATE),
        (unit, right::READ | right::CREATE),
        // Itself, where every right but create is read: end is not one a unit holds on itself.
        (ITSELF, right::READ),
        (ITSELF, right::READ),
        (ITSELF, right::READ),
        (memory, right::WRITE | right::MAP),
        (memory, right::READ | right::MAP),
        (memory, right::READ | right::WRITE),
        (endpoint, right::RECEIVE),
        (endpoint, right::CALL),
        (first::CONSOLE, 0),
    ];

    let mut why = Why::empty();
    let mut pages = [None; 11];
    for (n, (object, lacked, _, told)) in ROWS.iter().enumerate() {
        let (page_memory, page) = t.page(role::LACKING)?;
        page.set(slot::PARAMETER, *told);
        let (handle, rights) = capabilities[n];
        let pass = [Pass { handle: page_memory, rights: PAGE_RIGHTS }, Pass { handle, rights }];
        match create(first::IMAGE, QUOTA, SHARE, &pass) {
            Ok(a) => {
                t.keep_unit(a);
                pages[n] = Some(page);
            }
            Err(refusal) => {
                let _ = write!(
                    why,
                    "{object} without {lacked}: create-unit passing a the capability with {} was refused {}; ",
                    Rights(rights),
                    refusal.name()
                );
            }
        }
    }
    t.wait(WORK_WAIT, || pages.iter().flatten().all(|page: &Page| page.get(slot::STAGE) >= 1))?;
    for (n, (object, lacked, made, _)) in ROWS.iter().enumerate() {
        let Some(page) = pages[n] else { continue };
        if page.get(slot::STAGE) < 1 {
            let _ = write!(why, "{object} without {lacked}: {made} did not return; ");
        } else if page.result(0) != Refusal::NoRight as u64 {
            let _ = write!(why, "{object} without {lacked}: {made} returned {}; ", status_name(page.result(0)));
        }
    }
    // Refused, a call changes nothing: the unit `a` was to end still counts.
    if let Err(stopped) = t.counting(&[(named, counted)]) {
        let _ = write!(why, "after a's end without the right end: {stopped}");
    }
    if why.is_empty() { Ok(()) } else { Err(why) }
}

/// BS-11.
fn bs_11(t: &mut T) -> Outcome {
    let (memory, _) = t.memory(1)?;
    let (page_memory, page) = t.page(role::DERIVE)?;
    t.unit(
        "a",
        QUOTA,
        SHARE,
        &[Pass { handle: page_memory, rights: PAGE_RIGHTS }, Pass { handle: memory, rights: right::READ | right::MAP }],
    )?;
    t.started(&[("a", page)], 1)?;
    if page.result(0) != right::READ | right::MAP {
        fail!("the capability a was passed accepts {}, not read+map", Rights(page.result(0)));
    }
    expect("a's derivation with read alone", page.result(1), 0)?;
    if page.result(2) != right::READ {
        fail!("the capability derived with read alone accepts {}", Rights(page.result(2)));
    }
    expect("a map to read through the capability derived with read alone", page.result(3), Refusal::NoRight as u64)?;
    expect("a's derivation with read and write", page.result(4), Refusal::NoRight as u64)
}

/// A memory object of `PATTERN_PAGES` pages filled with the pattern: its handle and its bytes.
fn pattern_memory(t: &mut T) -> Result<(u64, u64), Why> {
    let bytes = PATTERN_PAGES * PAGE;
    let (memory, address) = t.memory(PATTERN_PAGES)?;
    for n in 0..bytes {
        // SAFETY: `t` has just mapped a memory object of this many bytes there, writable.
        unsafe { write_volatile((address + n) as *mut u8, PATTERN) };
    }
    Ok((memory, bytes))
}

/// BS-12.
fn bs_12(t: &mut T) -> Outcome {
    let (memory, bytes) = pattern_memory(t)?;
    let between = t.endpoint()?;
    let (memory_a, page_a) = t.page(role::GIVE)?;
    let (memory_b, page_b) = t.page(role::TAKE)?;
    page_a.set(slot::PARAMETER, bytes);
    page_b.set(slot::PARAMETER, bytes);
    t.unit(
        "b",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: between, rights: right::RECEIVE }],
    )?;
    t.unit(
        "a",
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: between, rights: right::CALL },
            Pass { handle: memory, rights: right::READ | right::MAP },
        ],
    )?;
    t.started(&[("a", page_a), ("b", page_b)], 1)?;
    expect("a's call passing its capability to b", page_a.result(0), 0)?;
    expect("b's receive", page_b.result(0), 0)?;
    if page_b.result(1) != 1 {
        fail!("b received {} capabilities, not 1", page_b.result(1));
    }
    expect("b's map to read through the capability it received", page_b.result(4), 0)?;
    if page_b.result(5) != 0 {
        fail!("{} of the {bytes} bytes b read through the capability it received are not 0xA5", page_b.result(5));
    }
    expect("b's map to write through the capability it received", page_b.result(3), Refusal::NoRight as u64)?;
    if page_b.result(2) != right::READ | right::MAP {
        fail!("the capability b received accepts {}, not the read+map of a's", Rights(page_b.result(2)));
    }
    if page_a.result(1) != right::READ | right::MAP {
        fail!("after the call, a's own capability accepts {}, not read+map", Rights(page_a.result(1)));
    }
    expect("after the call, a's map to read through its own capability", page_a.result(2), 0)?;
    if page_a.result(3) != 0 {
        fail!("{} of the {bytes} bytes a read through its own capability after the call are not 0xA5", page_a.result(3));
    }
    Ok(())
}

/// What a unit that received one capability reported before the revoke.
fn took_one(name: &str, page: Page) -> Outcome {
    if page.result(0) != 0 || page.result(1) != 1 {
        fail!("{name}'s receive: {}, with {} capabilities, not 1", status_name(page.result(0)), page.result(1));
    }
    if page.result(2) != 0 {
        fail!("before the revoke, {name}'s call on its capability: {}", status_name(page.result(2)));
    }
    Ok(())
}

/// BS-13. The capability is for a memory object of `t`'s; a call on it is a `derive`.
fn bs_13(t: &mut T) -> Outcome {
    let (memory, _) = t.memory(1)?;
    let (a_to_b, b_to_c) = (t.endpoint()?, t.endpoint()?);
    let (memory_a, page_a) = t.page(role::CHAIN_FIRST)?;
    let (memory_b, page_b) = t.page(role::CHAIN_MIDDLE)?;
    let (memory_c, page_c) = t.page(role::HOLD)?;
    t.unit(
        "c",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_c, rights: PAGE_RIGHTS }, Pass { handle: b_to_c, rights: right::RECEIVE }],
    )?;
    t.unit(
        "b",
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory_b, rights: PAGE_RIGHTS },
            Pass { handle: a_to_b, rights: right::RECEIVE },
            Pass { handle: b_to_c, rights: right::CALL },
        ],
    )?;
    t.unit(
        "a",
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: a_to_b, rights: right::CALL },
            Pass { handle: memory, rights: right::READ | right::MAP },
        ],
    )?;
    let begun = t.started(&[("a", page_a), ("b", page_b), ("c", page_c)], 1);
    if page_a.result(0) != 0 {
        fail!("a's derivation: {}", status_name(page_a.result(0)));
    }
    begun?;
    expect("a's call passing its derivation to b", page_a.result(1), 0)?;
    took_one("b", page_b)?;
    expect("b's derivation of what it received", page_b.result(3), 0)?;
    expect("b's call passing its derivation to c", page_b.result(4), 0)?;
    took_one("c", page_c)?;

    page_a.set(slot::GO, 1);
    t.started(&[("a, revoking", page_a)], 2)?;
    expect("a's revoke of the capability it derived", page_a.result(2), 0)?;
    page_b.set(slot::GO, 1);
    page_c.set(slot::GO, 1);
    t.started(&[("b after the revoke", page_b), ("c after the revoke", page_c)], 2)?;
    let gone = Refusal::NoCapability as u64;
    if page_b.result(5) != gone || page_c.result(5) != gone {
        fail!(
            "after a's revoke returned, b's next call on its capability: {}; c's: {}",
            status_name(page_b.result(5)),
            status_name(page_c.result(5))
        );
    }
    if page_b.result(6) != gone || page_c.result(6) != gone || page_b.result(7) != gone {
        fail!(
            "after a's revoke returned, a map through b's capability: {}; through c's: {}; a call on the one b derived and kept: {}",
            status_name(page_b.result(6)),
            status_name(page_c.result(6)),
            status_name(page_b.result(7))
        );
    }
    Ok(())
}

/// BS-14. As BS-13: `b`'s capability must be gone, or the revoke did nothing to leave the rest.
fn bs_14(t: &mut T) -> Outcome {
    let (memory, _) = t.memory(1)?;
    let (a_to_b, a_to_d) = (t.endpoint()?, t.endpoint()?);
    let (memory_a, page_a) = t.page(role::FORK)?;
    let (memory_b, page_b) = t.page(role::HOLD)?;
    let (memory_d, page_d) = t.page(role::HOLD)?;
    for (name, page_memory, endpoint) in [("b", memory_b, a_to_b), ("d", memory_d, a_to_d)] {
        t.unit(
            name,
            QUOTA,
            SHARE,
            &[Pass { handle: page_memory, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }],
        )?;
    }
    t.unit(
        "a",
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: a_to_b, rights: right::CALL },
            Pass { handle: a_to_d, rights: right::CALL },
            Pass { handle: memory, rights: PAGE_RIGHTS },
        ],
    )?;
    let begun = t.started(&[("a", page_a), ("b", page_b), ("d", page_d)], 1);
    if page_a.result(0) != 0 || page_a.result(1) != 0 {
        fail!("a's two derivations: {} and {}", status_name(page_a.result(0)), status_name(page_a.result(1)));
    }
    begun?;
    expect("a's call passing the first to b", page_a.result(2), 0)?;
    expect("a's call passing the second to d", page_a.result(3), 0)?;
    took_one("b", page_b)?;
    took_one("d", page_d)?;

    page_a.set(slot::GO, 1);
    t.started(&[("a, revoking", page_a)], 2)?;
    expect("a's revoke of the first", page_a.result(4), 0)?;
    page_b.set(slot::GO, 1);
    page_d.set(slot::GO, 1);
    t.started(&[("b after the revoke", page_b), ("d after the revoke", page_d)], 2)?;
    expect("after the revoke, b's next call on its capability", page_b.result(5), Refusal::NoCapability as u64)?;
    if page_a.result(5) != 0 || page_a.result(6) != 0 || page_a.result(7) != 0 {
        fail!(
            "after the revoke, a's call on its source capability: {}; its map to write through it: {}; a byte written there {}",
            status_name(page_a.result(5)),
            status_name(page_a.result(6)),
            if page_a.result(7) == 0 { "read back" } else { "did not read back" }
        );
    }
    if page_d.result(5) != 0 || page_d.result(6) != 0 {
        fail!(
            "after the revoke, d's call on its capability: {}; its map to read through it: {}",
            status_name(page_d.result(5)),
            status_name(page_d.result(6))
        );
    }
    expect("after the revoke, a's call on the capability it revoked, which stays itself", page_a.result(8), 0)
}

/// Whether a unit `t` created runs no further: it has ended, or `t` reads it as faulted.
fn stopped(t: &T, handle: u64, id: Option<u64>) -> bool {
    t.ended(handle, id) || matches!(facts_of(handle), Ok(facts) if facts.state == state::FAULTED)
}

/// BS-66. `b` takes 8 bytes: the call carrying 16 is the one refused, `too-large` (FS-57).
/// That `a`'s read faults is seen as: `a` wrote that it was about to read and wrote nothing
/// after, and `t`, its creator, received the fault message of FS-45 with `a`'s unit id, the
/// kind memory and the address read, and reads `a` as faulted.
fn bs_66(t: &mut T) -> Outcome {
    let (memory, bytes) = pattern_memory(t)?;
    let between = t.endpoint()?;
    let (memory_a, page_a) = t.page(role::MOVE_GIVE)?;
    let (memory_b, page_b) = t.page(role::MOVE_TAKE)?;
    page_a.set(slot::PARAMETER, bytes);
    page_b.set(slot::PARAMETER, bytes);
    t.unit(
        "b",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: between, rights: right::RECEIVE }],
    )?;
    let faults = t.faults()?;
    let (a, a_id) = t.unit_faulting(
        "a",
        QUOTA,
        SHARE,
        &faults,
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: between, rights: right::CALL },
            Pass { handle: memory, rights: right::READ | right::MAP },
        ],
    )?;
    let id = Some(a_id);
    if !t.wait(START_WAIT, || page_a.get(slot::STAGE) >= 2 && page_b.get(slot::STAGE) >= 1)? {
        if page_a.get(slot::STAGE) < 2 {
            let doing = MOVING[(page_a.get(slot::CURRENT) as usize).min(MOVING.len() - 1)];
            fail!(
                "a {} in {doing}: its map {}, the call with more bytes than b takes {}, the call b takes {}; b's receive {}",
                if stopped(t, a, id) { "ran no further" } else { "did not go on" },
                status_name(page_a.result(0)),
                status_name(page_a.result(2)),
                status_name(page_a.result(5)),
                status_name(page_b.result(0))
            );
        }
        fail!("b did not go on after its receive: {}", status_name(page_b.result(0)));
    }
    expect("a's map of the memory object", page_a.result(0), 0)?;
    if page_a.result(1) != 0 {
        fail!("before the calls, {} of the {bytes} bytes a read where it mapped the object are not 0xA5", page_a.result(1));
    }
    expect(
        "a's call moving its capability with 16 bytes, of which b takes 8",
        page_a.result(2),
        Refusal::TooLarge as u64,
    )?;
    if page_a.result(3) != right::READ | right::MAP {
        fail!("after the refused call, a's capability accepts {}, not read+map", Rights(page_a.result(3)));
    }
    if page_a.result(4) != 0 {
        fail!(
            "after the refused call, {} of the {bytes} bytes a read where it mapped the object are not 0xA5",
            page_a.result(4)
        );
    }
    expect("a's call moving its capability with the 8 bytes b takes", page_a.result(5), 0)?;
    expect("b's receive", page_b.result(0), 0)?;
    if page_b.result(1) != 1 || page_b.result(2) != 2 {
        fail!(
            "b received {} capabilities in the call numbered {}, not 1 in the call numbered 2 (1 is the call that was refused)",
            page_b.result(1),
            page_b.result(2)
        );
    }
    expect("b's map to read through the capability it received", page_b.result(4), 0)?;
    if page_b.result(5) != 0 {
        fail!("{} of the {bytes} bytes b read through the capability it received are not 0xA5", page_b.result(5));
    }
    if page_b.result(3) != right::READ | right::MAP {
        fail!("the capability moved to b accepts {}, not the read+map of a's", Rights(page_b.result(3)));
    }
    expect("after the delivered call, a's call on the handle it moved", page_a.result(6), Refusal::NoCapability as u64)?;

    // "Faults": a ran no further, and t, its creator, received the fault message (FS-45).
    let arrived = t.fault_of("a", &faults, a, || page_a.get(slot::STAGE) >= 4)?;
    if page_a.get(slot::STAGE) >= 4 {
        fail!("a's read of where it had mapped the object did not fault: it read {:#x}", page_a.result(7));
    }
    let Some(arrived) = arrived else {
        fail!(
            "a's read of where it had mapped the object {}: no fault message waited on the endpoint t named for a's faults",
            if stopped(t, a, id) { "did not return, and t reads a as faulted or ended, but" } else { "did not return, and t reads a as running" }
        );
    };
    arrived.expect("a", a_id, fault::MEMORY, OBJECT_AT)
}

// ---- BS-67: t's own call, made by a second thread of t -----------------------------------------

static T_CALLS: AtomicU64 = AtomicU64::new(NO_HANDLE);
static T_CALL: AtomicU64 = AtomicU64::new(PENDING);
static T_ANSWER: AtomicU64 = AtomicU64::new(PENDING);
static mut T_STACK: Stack = Stack([0; THREAD_STACK]);

/// Calls the endpoint `T_CALLS` names, once, and then waits where nothing calls.
extern "C" fn t_caller() -> ! {
    let mut answer = [PENDING; 1];
    let result = call_numbers(T_CALLS.load(Ordering::Relaxed), &[FROM_T], &[], &mut answer);
    T_ANSWER.store(answer[0], Ordering::Relaxed);
    T_CALL.store(status(&result), Ordering::Relaxed);
    if let Ok(nowhere) = create_endpoint(first::SELF) {
        let mut none = [0u64; 1];
        let _ = receive_numbers(nowhere, &mut none, &mut []);
    }
    idle()
}

/// BS-67. `b` says it is about to wait, and `t` goes on once the kernel says that a thread of
/// `b` waits in a `receive` (`UnitFacts::waiting`); so with `a`.
/// FS-13 has `b`'s receive refused no later than when a call would have been delivered to
/// it: so it is looked at once `t`'s call was made, not before.
fn bs_67(t: &mut T) -> Outcome {
    let (endpoint, between) = (t.endpoint()?, t.endpoint()?);
    let (memory_a, page_a) = t.page(role::WAIT_FIRST)?;
    let (memory_b, page_b) = t.page(role::WAIT_SECOND)?;
    let b = t.unit(
        "b",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: between, rights: right::RECEIVE }],
    )?;
    let a = t.unit(
        "a",
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: between, rights: right::CALL },
            Pass { handle: endpoint, rights: right::RECEIVE },
        ],
    )?;
    let begun = t.started(&[("a", page_a), ("b", page_b)], 1);
    if page_a.result(0) != 0 {
        fail!("a's derivation of its endpoint capability: {}", status_name(page_a.result(0)));
    }
    begun?;
    expect("a's call passing its derivation to b", page_a.result(1), 0)?;
    if page_b.result(0) != 0 || page_b.result(1) != 1 {
        fail!("b's receive of it: {}, with {} capabilities, not 1", status_name(page_b.result(0)), page_b.result(1));
    }
    let b_waits = t.waiting(b, || page_b.get(slot::STAGE) >= 2)?;
    if page_b.get(slot::STAGE) >= 2 {
        fail!(
            "before the revoke, b's receive through its capability did not wait: it returned {}",
            status_name(page_b.result(2))
        );
    }
    if !b_waits {
        fail!("before the revoke, b came to its receive through its capability, and the kernel says that none of its threads waits in a call or a receive");
    }

    page_a.set(slot::GO, 1);
    if !t.wait(START_WAIT, || page_a.get(slot::STAGE) >= 2)? {
        fail!("a's revoke of the capability it derived did not return");
    }
    expect("a's revoke of the capability it derived", page_a.result(2), 0)?;
    let a_waits = t.waiting(a, || page_a.get(slot::STAGE) >= 3)?;
    if page_a.get(slot::STAGE) >= 3 {
        fail!("before t called, a's receive did not wait: it returned {}", status_name(page_a.result(3)));
    }
    if !a_waits {
        fail!("before t called, a came to its receive, and the kernel says that none of its threads waits in a call or a receive");
    }

    T_CALLS.store(endpoint, Ordering::Relaxed);
    let top = (&raw const T_STACK) as u64 + THREAD_STACK as u64;
    need!("t's start-thread for its call", start_thread(first::SELF, t_caller, top));
    t.wait(START_WAIT, || {
        page_a.get(slot::STAGE) >= 3 && page_b.get(slot::STAGE) >= 2 && T_CALL.load(Ordering::Relaxed) != PENDING
    })?;
    let (called, answer) = (T_CALL.load(Ordering::Relaxed), T_ANSWER.load(Ordering::Relaxed));
    let (a_returned, b_returned) = (page_a.get(slot::STAGE) >= 3, page_b.get(slot::STAGE) >= 2);
    if !b_returned {
        fail!(
            "b's receive, made before the revoke, had not returned {} ms of t's running after t called; a's receive: {}; t's call: {}",
            START_WAIT / 1_000_000,
            if a_returned { status_name(page_a.result(3)) } else { "not returned" },
            status_name(called)
        );
    }
    if page_b.result(2) != Refusal::NoCapability as u64 {
        fail!(
            "b's receive, made before the revoke: {}, with {} bytes, the first number {:#x} ({:#x} is t's call); a's receive: {}",
            status_name(page_b.result(2)),
            page_b.result(4),
            page_b.result(3),
            FROM_T,
            if a_returned { status_name(page_a.result(3)) } else { "not returned" }
        );
    }
    if page_b.result(3) != UNTOUCHED || page_b.result(4) != 0 || page_b.result(5) != NO_HANDLE {
        fail!(
            "b's receive was refused no-capability, and left b a message: {} bytes, the first number {:#x}, the reply handle {:#x}",
            page_b.result(4),
            page_b.result(3),
            page_b.result(5)
        );
    }
    if !a_returned {
        fail!("a's receive did not return; t's call: {}", status_name(called));
    }
    expect("a's receive", page_a.result(3), 0)?;
    if page_a.result(4) != FROM_T || page_a.result(5) != t.id {
        fail!(
            "a received the number {:#x} from unit {}, not {:#x} from t, which is unit {}",
            page_a.result(4),
            page_a.result(5),
            FROM_T,
            t.id
        );
    }
    expect("t's call", called, 0)?;
    if answer != 1 {
        fail!("t's call was answered {answer:#x}, not the 1 a replies");
    }
    Ok(())
}

/// BS-68's rows: the capability `a` holds, the call, what else is wrong with it, what `a` is
/// told, and the refusal.
const SAID: [(&str, &str, &str, u64, Refusal); 6] = [
    ("no capability at the handle", "call", "a message of 4,097 bytes", said::NOTHING, Refusal::NoCapability),
    ("an endpoint capability without the right call", "call", "a message of 4,097 bytes", said::NO_CALL, Refusal::NoRight),
    (
        "a capability for a destroyed endpoint without call",
        "call",
        "a message of 4,097 bytes",
        said::DESTROYED,
        Refusal::Ended,
    ),
    (
        "a memory capability without the right map",
        "map",
        "an address not a multiple of 4,096",
        said::NO_MAP,
        Refusal::NoRight,
    ),
    ("itself without the right create", "create-memory", "0 pages", said::NO_CREATE, Refusal::NoRight),
    (
        "a console capability without the right write",
        "write-console",
        "bytes at an address a has not mapped",
        said::NO_WRITE,
        Refusal::NoRight,
    ),
];

/// BS-68. One `a` for each row; the line is the outline's, as BS-10's. The destroyed endpoint
/// is one a unit created and passed to `a`, with receive alone, before `t` ended that unit.
fn bs_68(t: &mut T) -> Outcome {
    let (memory, _) = t.memory(1)?;
    let (endpoint, between) = (t.endpoint()?, t.endpoint()?);
    let (maker_memory, maker_page) = t.page(role::MAKER)?;
    let passed = [
        None,
        Some(Pass { handle: endpoint, rights: right::RECEIVE }),
        Some(Pass { handle: between, rights: right::RECEIVE }),
        Some(Pass { handle: memory, rights: right::READ | right::WRITE }),
        Some(Pass { handle: ITSELF, rights: right::READ }),
        Some(Pass { handle: first::CONSOLE, rights: 0 }),
    ];

    let mut why = Why::empty();
    let mut pages = [None; 6];
    for (n, (holds, _, _, told, _)) in SAID.iter().enumerate() {
        let (page_memory, page) = t.page(role::SAID_FIRST)?;
        page.set(slot::PARAMETER, *told);
        let own = Pass { handle: page_memory, rights: PAGE_RIGHTS };
        let pass = [own, passed[n].unwrap_or(own)];
        match create(first::IMAGE, QUOTA, SHARE, &pass[..if passed[n].is_some() { 2 } else { 1 }]) {
            Ok(a) => {
                t.keep_unit(a);
                pages[n] = Some(page);
            }
            Err(refusal) => {
                let _ = write!(why, "{holds}: create-unit for a was refused {}; ", refusal.name());
            }
        }
    }
    let maker = t.unit(
        "the unit whose endpoint is to be destroyed",
        QUOTA,
        SHARE,
        &[
            Pass { handle: maker_memory, rights: PAGE_RIGHTS },
            Pass { handle: between, rights: right::CALL },
            Pass { handle: ITSELF, rights: right::CREATE },
        ],
    )?;
    t.wait(START_WAIT, || {
        maker_page.get(slot::STAGE) >= 1 && pages.iter().flatten().all(|page: &Page| page.get(slot::STAGE) >= 1)
    })?;
    if let Some(page) = pages[2] {
        if page.get(slot::STAGE) < 1 || page.result(1) != 0 || page.result(2) != 1 || page.result(3) != right::RECEIVE {
            let _ = write!(
                why,
                "{}: not set up: the unit's create-endpoint {}, its derivation {}, its call passing it {}; a's receive {} with {} capabilities, accepting {}; ",
                SAID[2].0,
                status_name(maker_page.result(0)),
                status_name(maker_page.result(1)),
                status_name(maker_page.result(2)),
                status_name(page.result(1)),
                page.result(2),
                Rights(if page.result(3) == PENDING { 0 } else { page.result(3) })
            );
        }
    }
    if let Err(refusal) = end(maker) {
        let _ = write!(why, "{}: t's end of the unit that created it was refused {}; ", SAID[2].0, refusal.name());
    }
    for page in pages.iter().flatten() {
        page.set(slot::GO, 1);
    }
    t.wait(START_WAIT, || pages.iter().flatten().all(|page: &Page| page.get(slot::STAGE) >= 2))?;
    for (n, (holds, made, other, _, refusal)) in SAID.iter().enumerate() {
        let Some(page) = pages[n] else { continue };
        if page.get(slot::STAGE) < 2 {
            let _ = write!(why, "{holds}, {made} with {other}: did not return; ");
        } else if page.result(0) != *refusal as u64 {
            let _ = write!(
                why,
                "{holds}, {made} with {other}: {}, not {}; ",
                status_name(page.result(0)),
                refusal.name()
            );
        }
    }
    if why.is_empty() { Ok(()) } else { Err(why) }
}

/// A `create-unit` refused while passing capabilities leaves what `t` holds as it was. The
/// last capability to pass names a handle `t` does not hold; those before it are good.
fn held_after_refusal(t: &mut T) -> Outcome {
    const TRIES: u64 = 8;
    const NOT_HELD: u64 = 1_000_000;
    let (memory, _) = t.memory(1)?;
    let endpoint = t.endpoint()?;
    let pass = [
        Pass { handle: memory, rights: PAGE_RIGHTS },
        Pass { handle: ITSELF, rights: right::READ | right::CREATE },
        Pass { handle: endpoint, rights: right::CALL },
        Pass { handle: NOT_HELD, rights: right::READ },
    ];
    let before = need!("t's read-unit on itself", facts_of(first::SELF));
    for n in 1..=TRIES {
        match create(first::IMAGE, QUOTA, SHARE, &pass) {
            Ok(unit) => {
                t.keep_unit(unit);
                fail!("create-unit passing handle {NOT_HELD}, which t does not hold, was accepted");
            }
            Err(refusal) => {
                let after = need!("t's read-unit on itself", facts_of(first::SELF));
                if after.held != before.held || after.created != before.created {
                    fail!(
                        "after {n} create-unit refused {}, t holds {} bytes and has {} units, not the {} bytes and {} units of before",
                        refusal.name(),
                        after.held,
                        after.created,
                        before.held,
                        before.created
                    );
                }
            }
        }
    }
    Ok(())
}
