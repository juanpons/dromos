//! The test unit of area 1.5, "Quotas": BS-28 to BS-36 and BS-74 of specs/BEHAVIOUR-SPECS.md.
//!
//! Booted as the first unit it is `t`: it runs each scenario and writes one console line for
//! it, `BS-n: passed` or `BS-n: FAILED: <what was observed>`; BS-29, an outline, has a line for
//! each row, `BS-29 [<things>]: ...`. Then `quotas: done`. BS-74 needs a kernel built with test
//! seams: `t` asks once whether the kernel has them, and with seams runs BS-74 alone, without
//! them everything else.
//!
//! The units a scenario names are created from this same image and learn what they are to do
//! from the page passed as handle 0 (dromos_test_units).
//!
//! Processor time (BS-32 to BS-35). A unit has no clock, and a share is judged over real time,
//! so the host measures (test/features/steps/quotas.py). A reading is taken by `t`: it reads the
//! processor time each unit has used, how far each has counted and for how long it ran by its
//! own measure, and at once writes a line
//! `~<n>`, a mark, whose arrival the host notes; then it writes what it read, naming the mark:
//!
//!     quotas: reading <code> <k> ~<n> t <used ns> <count> <ran ticks> a <used ns> <count> <ran ticks> ...
//!
//! A unit's use between two readings is the change in its used nanoseconds over the host's time
//! between the two marks. `<code>` is the scenario's number; the codes 1 and 2 are `t` alone
//! with its share of 100, spinning for 1 s of its own processor time, before and after the
//! scenarios that are timed: they give how far a unit counts in a second of running, and show
//! how the kernel's time and the host's agree.
//!
//! Every unit that spins counts, in the same loop: `burst`, 4,096 counts, then two readings of
//! its own processor time. And it measures for how long it ran, with the processor's own
//! counter (`rdtsc`), which it reads at every count. So the kernel's word is checked against
//! what the unit did: a unit charged for time it did not run counts less, and measures less,
//! per nanosecond charged; one that ran without being charged, more.
//!
//! When `t` itself spins (BS-33, BS-35) it takes a reading each time it has used 100 ms more of
//! its own processor time, which with the share of 10 it keeps is each second. Writing a mark
//! takes time, in which other units run: `t` watches one of them, and takes the reading again
//! when that unit ran for 2 ms or more between the reading and its mark; it writes the most
//! that unit ran in a reading it kept.
//! When `t` must not be runnable (BS-34), or need not be (BS-32), the unit that spins calls an
//! endpoint of `t`'s each time it has used so much processor time, and `t`, which waits in
//! `receive`, takes the reading while the caller waits, and replies before it writes it.

#![no_std]
#![no_main]

use core::fmt::Write as _;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU64, Ordering};
use dromos_test_units::{
    NOT_DONE, Outcome, PAGE_RIGHTS, Page, ROLE_KNOCK, ROLE_PAGE, SECOND, START_WAIT, Seeded, T, call_numbers, create,
    facts_of, fail, knock, need, receive_numbers, reply_numbers, slot, status, status_name,
};
use unit::abi::{Buffer, ITSELF, NO_HANDLE, PAGE, Pass, Receive, Refusal, Stamp, UnitFacts, call, first, right, seam};
use unit::{
    Line, create_endpoint, create_memory, derive, drop_capability, end, exit, map, println, raw, read_unit, revoke,
    set_console, stamp, unmap, yield_now,
};

type Why = dromos_test_units::Why;

// ---- What a run can change -------------------------------------------------------------------

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
const MILLISECOND: u64 = 1_000_000;
/// The pages of 1 MiB.
const MIB_PAGES: u64 = MIB / PAGE;

/// BS-28, BS-29: the quota. Fixed by the scenarios.
const QUOTA: u64 = 16 * MIB;
/// The share of a unit that is not timed, so that it is soon done.
const SHARE: u64 = 30;
/// The largest memory object a unit tries when it takes all it can: 64 MiB.
const LARGEST: u64 = 64 * MIB_PAGES;
/// How much less than what a unit has left it may be able to take as memory objects, for
/// what the kernel keeps for each object is charged too (FS-30): 16 pages, and where a unit
/// takes many MiB a page for each (FS-33's Verify allows the memory held that much).
const SLACK: u64 = 16 * PAGE;
/// BS-29: a loop that has not ended after so many things does not end.
const MOST_THINGS: u64 = 100_000;
/// BS-29: what a's memory held must have grown by for each thing, in pages. An endpoint and a
/// thread are each a page (ARCHITECTURE.md, "Inside the kernel"); two mappings 1 GiB apart
/// share neither their page table nor their page directory.
const EACH: [u64; 4] = [1, 1, 0, 2];
/// BS-29: what `a` holds before the second loop of endpoints and of mappings, in pages, so that
/// its memory quota is spent before its capability table is full.
const HELD_FIRST: [u64; 4] = [14 * MIB_PAGES, 0, 0, 12 * MIB_PAGES];
/// FS-30: the most capabilities a table holds.
const TABLE: u64 = 1024;
/// BS-30, BS-31: the scenarios' numbers.
const LEFT: u64 = 64 * MIB;
const GIVEN: u64 = 48 * MIB;
const TOO_MUCH: u64 = 17 * MIB;
/// BS-32: fixed by the scenario.
const HELD: u64 = 8 * MIB;
const HELD_MORE: u64 = 8 * PAGE;
/// How long `t` runs with a unit's count unchanged before it gives up on it.
const STALL: u64 = 5 * SECOND;

/// A burst of counting.
const BURST: u64 = 4096;
/// The ticks of the processor's counter between two counts beyond which the unit was not
/// running in between: some 25 to 50 microseconds, where a count takes some 15 nanoseconds
/// and reading its processor time some microseconds.
const AWAY_TICKS: u64 = 100_000;
/// How little the watched unit must have run between a reading and its mark for the mark to
/// be in time.
const IN_TIME: u64 = 2 * MILLISECOND;
/// What a share of 10 gives in 1 s.
const TENTH: u64 = 100 * MILLISECOND;
/// BS-33 to BS-35: how many readings after the first. Fixed by the scenarios: 10 s.
const READINGS: u64 = 10;
/// The codes of the readings of `t` alone.
const ALONE_BEFORE: u64 = 1;
const ALONE_AFTER: u64 = 2;

/// BS-74: fixed by the scenario.
const STEPS: u64 = 10_000;
const ASKED_EVERY: u64 = 100;
/// BS-74: how many capabilities each of a, b and c keeps at most, and where it maps.
const POOL: usize = 24;
const CHURN_AT: u64 = 0x100_0000_0000;

/// Where BS-28's `a` maps each memory object in turn, and BS-29's its mappings.
const OBJECT_AT: u64 = 0x6000_0000;
const MAPPINGS_AT: u64 = 4 * GIB;
const CHILD_AT: u64 = 0x7000_0000;

mod role {
    /// Takes memory: 1 MiB at a time and reads and writes it (BS-28), or all it can.
    pub const TAKER: u64 = 1;
    /// BS-29's `a`: creates things until one is refused.
    pub const FILLER: u64 = 2;
    /// BS-30, BS-31: `a`, which creates `b`, tries to create `c`, and takes what it has left.
    pub const GIVER: u64 = 3;
    /// BS-36's `a`.
    pub const SHARER: u64 = 4;
    /// BS-32's `a`.
    pub const HOLDER: u64 = 5;
    /// Spins and counts.
    pub const SPIN: u64 = 6;
    /// BS-35's `d`.
    pub const LOOPER: u64 = 7;
    /// BS-74's `a`, `b` and `c`, and the units they create.
    pub const CHURN: u64 = 8;
    pub const CHILD: u64 = 9;
    /// Does nothing.
    pub const IDLE: u64 = 10;
}

/// What a FILLER creates.
mod thing {
    pub const ENDPOINTS: u64 = 0;
    pub const THREADS: u64 = 1;
    pub const DERIVED: u64 = 2;
    pub const MAPPINGS: u64 = 3;
}

#[unsafe(no_mangle)]
fn main(_capabilities: u64) {
    match facts_of(first::SELF) {
        Ok(facts) if facts.creator == 0 => test(facts),
        _ => created(),
    }
}

// ---- The created units -----------------------------------------------------------------------

/// Every created unit holds its page as handle 0 and itself as handle 1, with `read` and, where
/// it creates, `create`.
const OWN: u64 = 1;

fn created() -> ! {
    if map(0, ROLE_PAGE, right::READ | right::WRITE).is_err() {
        exit()
    }
    let page = Page(ROLE_PAGE);
    match page.get(slot::ROLE) {
        role::TAKER => taker(page),
        role::FILLER => filler(page),
        role::GIVER => giver(page),
        role::SHARER => sharer(page),
        role::HOLDER => holder(page),
        role::SPIN => spin(page, page.parameter(0), 2),
        role::LOOPER => looper(page),
        role::CHURN => churn(page),
        role::CHILD => child(),
        role::IDLE => idle(),
        ROLE_KNOCK => knock(page),
        _ => exit(),
    }
}

fn idle() -> ! {
    loop {
        yield_now();
    }
}

fn wait_go(page: Page, level: u64) {
    while page.get(slot::GO) < level {
        yield_now();
    }
}

/// The unit's own facts; all zero if it cannot read them.
fn own() -> UnitFacts {
    facts_of(OWN).unwrap_or(UnitFacts {
        id: 0,
        creator: 0,
        quota: 0,
        given: 0,
        held: 0,
        used_nanoseconds: 0,
        share: 0,
        state: 0,
        waiting: 0,
        created: 0,
    })
}

/// What a unit has left of its memory quota (FS-33).
fn left(facts: &UnitFacts) -> u64 {
    facts.quota.saturating_sub(facts.given).saturating_sub(facts.held)
}

/// 4,096 counts on the page. Every unit that spins, `t` too, counts with this and reads its
/// processor time twice after each: what is counted in a nanosecond of running is the same
/// for all.
///
/// It also measures how long it runs, by the processor's own counter, which it reads at each
/// count: the time since the count before is time it ran, unless it is longer than
/// `AWAY_TICKS`, when the unit was off the processor in between. The sum, in the counter's
/// ticks, is kept in the page's second count.
#[inline(never)]
fn burst(page: Page, n: &mut u64) {
    let (mut last, mut ran) = (LAST.load(Ordering::Relaxed), RAN.load(Ordering::Relaxed));
    for _ in 0..BURST {
        *n = n.wrapping_add(1);
        page.set(slot::COUNT, *n);
        // SAFETY: reading the processor's counter touches no memory.
        let now = unsafe { core::arch::x86_64::_rdtsc() };
        if now.wrapping_sub(last) < AWAY_TICKS {
            ran += now - last;
        }
        last = now;
    }
    LAST.store(last, Ordering::Relaxed);
    RAN.store(ran, Ordering::Relaxed);
    page.set(slot::COUNT_2, ran);
}

/// The processor's counter at the last count, and the ticks the unit has run while counting.
static LAST: AtomicU64 = AtomicU64::new(0);
static RAN: AtomicU64 = AtomicU64::new(0);

/// Spins and counts for ever. With `every` not 0 it calls `endpoint` at once, and again each
/// time it has used `every` nanoseconds more of processor time. Result 0: a call's refusal.
fn spin(page: Page, every: u64, endpoint: u64) -> ! {
    let (mut n, mut calls, mut next) = (0u64, 0u64, 0u64);
    let mut calling = every != 0;
    page.set_result(0, 0);
    loop {
        burst(page, &mut n);
        let used = own().used_nanoseconds;
        let _ = own();
        if calling && used >= next {
            let mut answer = [0u64; 1];
            if let Err(refusal) = call_numbers(endpoint, &[calls], &[], &mut answer) {
                page.set_result(0, refusal as u64);
                calling = false;
            }
            next = if calls == 0 { used + every } else { next + every };
            calls += 1;
        }
    }
}

/// Creates memory objects, the largest first and each size for as long as it is accepted, down
/// to one page: the pages created, the objects, and a refusal that was not `over-quota`.
fn take(largest: u64) -> (u64, u64, u64) {
    let (mut pages, mut objects) = (0u64, 0u64);
    let mut size = largest;
    while size > 0 && objects < 512 {
        match create_memory(OWN, size) {
            Ok(_) => {
                pages += size;
                objects += 1;
            }
            Err(Refusal::OverQuota) => size /= 2,
            Err(refusal) => return (pages, objects, refusal as u64),
        }
    }
    (pages, objects, 0)
}

/// What BS-28's `a` writes at `at` in page `page` of object `object`.
fn word(object: u64, page: u64, at: u64) -> u64 {
    0x28_0000_0000_0000 ^ (object << 32) ^ (page << 12) ^ at
}

/// Takes memory. Parameters: 0 whether it is BS-28's `a`, 1 whether it waits to be told.
/// Stage 1 once started, 2 when done.
///
/// BS-28's `a` creates memory objects of 1 MiB until one is refused, then maps each in turn
/// and writes two words into each of its pages, and then maps each again and reads them.
/// Results: 0 how many it created, 1 the refusal, 2 the memory it held before the refused call
/// and 3 after it, 4 how many objects could not be mapped and 5 the first such refusal, 6 how
/// many words did not read as written, 7 its quota.
///
/// Else it takes all it can. Results: 0 the pages it created, 1 the objects, 2 a refusal that
/// was not over-quota, 3 the memory it held before and 4 after, 5 its quota.
fn taker(page: Page) -> ! {
    page.set(slot::STAGE, 1);
    if page.parameter(1) != 0 {
        wait_go(page, 1);
    }
    if page.parameter(0) == 0 {
        let before = own();
        let (pages, objects, other) = take(LARGEST);
        let after = own();
        for (n, value) in [pages, objects, other, before.held, after.held, after.quota].into_iter().enumerate() {
            page.set_result(n, value);
        }
        page.set(slot::STAGE, 2);
        idle()
    }
    let mut handles = [NO_HANDLE; 64];
    let (mut count, mut refusal, mut before) = (0usize, NOT_DONE, 0);
    while count < handles.len() {
        before = own().held;
        match create_memory(OWN, MIB_PAGES) {
            Ok(handle) => {
                handles[count] = handle;
                count += 1;
                page.set(slot::COUNT, count as u64);
            }
            Err(refused) => {
                refusal = refused as u64;
                break;
            }
        }
    }
    let after = own();
    let (mut unmapped, mut first_unmapped, mut wrong) = (0u64, 0u64, 0u64);
    for pass in 0..2 {
        for (object, &handle) in handles[..count].iter().enumerate() {
            if let Err(refused) = map(handle, OBJECT_AT, right::READ | right::WRITE) {
                unmapped += 1;
                if first_unmapped == 0 {
                    first_unmapped = refused as u64;
                }
                continue;
            }
            for in_object in 0..MIB_PAGES {
                for at in [0, PAGE - 8] {
                    let address = (OBJECT_AT + in_object * PAGE + at) as *mut u64;
                    let value = word(object as u64, in_object, at);
                    // SAFETY: the object, 256 pages, was mapped at OBJECT_AT just now, writable.
                    unsafe {
                        if pass == 0 {
                            write_volatile(address, value);
                        } else if read_volatile(address) != value {
                            wrong += 1;
                        }
                    }
                }
            }
            let _ = unmap(handle, OBJECT_AT);
        }
    }
    let results = [count as u64, refusal, before, after.held, unmapped, first_unmapped, wrong, after.quota];
    for (n, value) in results.into_iter().enumerate() {
        page.set_result(n, value);
    }
    page.set(slot::STAGE, 2);
    idle()
}

// A thread that waits for ever: it receives on the endpoint `BLOCK_ON` names, which no one
// calls. It uses no stack, so that any number of them can be started with the same one.
core::arch::global_asm!(
    ".global quotas_blocked_thread",
    "quotas_blocked_thread:",
    "mov rax, 11",
    "mov rdi, [rip + {endpoint}]",
    "lea rsi, [rip + {receive}]",
    "syscall",
    "2:",
    "mov rax, 1",
    "syscall",
    "jmp 2b",
    endpoint = sym BLOCK_ON,
    receive = sym BLOCK_RECEIVE,
);

unsafe extern "C" {
    fn quotas_blocked_thread();
}

const _: () = assert!(call::RECEIVE == 11 && call::YIELD == 1);

static BLOCK_ON: AtomicU64 = AtomicU64::new(NO_HANDLE);
static mut BLOCK_BYTES: [u64; 2] = [0; 2];
static mut BLOCK_RECEIVE: Receive = Receive {
    buffer: Buffer { bytes: 0, most_bytes: 0, capabilities: 0, most_capabilities: 0 },
    length: 0,
    capability_count: 0,
    reply: NO_HANDLE,
    stamp: Stamp::empty(),
};

#[repr(C, align(4096))]
struct Stack([u8; 4096]);
static mut BLOCK_STACK: Stack = Stack([0; 4096]);

/// An endpoint for the unit's threads to wait on. `None` if it could not be created.
fn block_on() -> Option<u64> {
    let endpoint = create_endpoint(OWN).ok()?;
    BLOCK_ON.store(endpoint, Ordering::Relaxed);
    // SAFETY: written once, before any thread that reads it is started.
    unsafe {
        (*(&raw mut BLOCK_RECEIVE)).buffer.bytes = (&raw mut BLOCK_BYTES) as u64;
        (*(&raw mut BLOCK_RECEIVE)).buffer.capabilities = (&raw mut BLOCK_BYTES) as u64 + 8;
    }
    Some(endpoint)
}

/// `start-thread` for a thread that waits for ever.
fn start_blocked() -> Result<(), Refusal> {
    let top = (&raw const BLOCK_STACK) as u64 + 4096;
    match raw(call::START_THREAD, OWN, quotas_blocked_thread as *const () as u64, top, 0, 0, 0).0 {
        0 => Ok(()),
        other => Err(Refusal::from_status(other).unwrap_or(Refusal::BadArgument)),
    }
}

/// BS-29's `a`. Parameters: 0 one of `thing`, 1 the pages of a memory object it creates first.
/// Stage 1 once it has what its loop needs, 2 when the loop ended. It counts what it created.
/// Results: 0 the status of what it made first, 1 how many things it created, 2 the refusal,
/// 3 whether the refused call was the derive before a map, 4 the memory it held before the
/// loop, 5 before the refused call and 6 after it, 7 whether its table still took a capability
/// then, 8 its quota.
fn filler(page: Page) -> ! {
    let what = page.parameter(0);
    let mut made = Ok(0);
    if page.parameter(1) != 0 {
        made = create_memory(OWN, page.parameter(1));
    }
    let mut source = NO_HANDLE;
    if made.is_ok() && what == thing::THREADS {
        made = block_on().ok_or(Refusal::BadArgument);
    }
    if made.is_ok() && what == thing::MAPPINGS {
        made = create_memory(OWN, 1);
        source = made.unwrap_or(NO_HANDLE);
    }
    page.set_result(0, status(&made));
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    let first = own().held;
    let (mut count, mut refusal, mut at_derive, mut before) = (0u64, NOT_DONE, 0u64, first);
    while count < MOST_THINGS {
        before = own().held;
        let result = match what {
            thing::ENDPOINTS => create_endpoint(OWN).map(|_| ()),
            thing::THREADS => start_blocked(),
            thing::DERIVED => derive(0, right::READ).map(|_| ()),
            _ => match derive(source, right::READ | right::MAP) {
                Ok(handle) => {
                    before = own().held;
                    map(handle, MAPPINGS_AT + count * GIB, right::READ)
                }
                Err(refused) => {
                    at_derive = 1;
                    Err(refused)
                }
            },
        };
        match result {
            Ok(()) => {
                count += 1;
                page.set(slot::COUNT, count);
            }
            Err(refused) => {
                refusal = refused as u64;
                break;
            }
        }
    }
    let after = own();
    let room = match derive(0, right::READ) {
        Ok(handle) => {
            let _ = drop_capability(handle);
            1
        }
        Err(_) => 0,
    };
    for (n, value) in [count, refusal, at_derive, first, before, after.held, room, after.quota].into_iter().enumerate() {
        page.set_result(1 + n, value);
    }
    page.set(slot::STAGE, 2);
    idle()
}

/// What a unit that creates units holds besides its page and itself: its image, with `read`,
/// and the page of the units it creates.
const IMAGE: u64 = 2;
const CHILD_PAGE: u64 = 3;

/// `create-unit` from the unit's own image, the new unit holding the child page and itself.
fn create_child(quota: u64, share: u64) -> Result<u64, Refusal> {
    create(
        IMAGE,
        quota,
        share,
        &[
            Pass { handle: CHILD_PAGE, rights: PAGE_RIGHTS },
            Pass { handle: ITSELF, rights: right::READ | right::CREATE },
        ],
    )
}

/// BS-30's and BS-31's `a`. Parameters: 0 what it is to have left, 1 `b`'s quota, 2 `c`'s or 0
/// for no `c`, 3 whether it ends `b`, 4 a quota one page more than it has left, tried first, or 0.
/// It creates a memory object so that it has exactly parameter 0 left; then creates `b` and
/// tries `c` (stage 1); told to go on it ends `b` if it is to, and takes all the memory it can
/// (stage 2).
/// Results: 0 what it has left once arranged, 1 the status of the unit of one page too many,
/// 2 of `b`, 3 `b`'s id and 4 its quota as `a` reads them, 5 the status of `c`, 6 what `a` has
/// given, 7 what it has left and 8 how many units it created, after `c`; 9 the status of ending
/// `b`, 10 what it has given and 11 what it has left after that; 12 the pages it then created,
/// 13 a refusal that was not over-quota, 14 what it has left at the end.
fn giver(page: Page) -> ! {
    let wanted = page.parameter(0);
    let mut now = left(&own());
    // The memory object that takes the rest costs the kernel something too: a page less each try.
    let mut spare = 0;
    while now > wanted && spare < 16 {
        let pages = ((now - wanted) / PAGE).saturating_sub(spare);
        if pages == 0 {
            break;
        }
        if let Ok(handle) = create_memory(OWN, pages) {
            let then = left(&own());
            if then >= wanted {
                now = then;
                continue;
            }
            let _ = drop_capability(handle);
        }
        spare += 1;
    }
    page.set_result(0, left(&own()));
    if page.parameter(4) != 0 {
        let more = create_child(page.parameter(4), 1);
        page.set_result(1, status(&more));
        if let Ok(handle) = more {
            let _ = end(handle);
            let _ = drop_capability(handle);
        }
    }
    let b = create_child(page.parameter(1), 5);
    page.set_result(2, status(&b));
    if let Ok(handle) = b {
        let facts = facts_of(handle);
        page.set_result(3, facts.as_ref().map_or(0, |facts| facts.id));
        page.set_result(4, facts.as_ref().map_or(0, |facts| facts.quota));
    }
    if page.parameter(2) != 0 {
        page.set_result(5, status(&create_child(page.parameter(2), 5)));
    }
    let facts = own();
    page.set_result(6, facts.given);
    page.set_result(7, left(&facts));
    page.set_result(8, facts.created);
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    if page.parameter(3) != 0 {
        page.set_result(9, b.map_or(NOT_DONE, |handle| status(&end(handle))));
        let facts = own();
        page.set_result(10, facts.given);
        page.set_result(11, left(&facts));
    }
    let (pages, _, other) = take(LARGEST);
    page.set_result(12, pages);
    page.set_result(13, other);
    page.set_result(14, left(&own()));
    page.set(slot::STAGE, 2);
    idle()
}

/// BS-36's `a`: creates `b` with the share parameter 0 and `c` with parameter 1; then, the
/// refusal being the share's, a unit with parameter 2. Stage 1 when done.
/// Results: 0 the status of `b`, 1 its share and 2 its id as `a` reads them, 3 the status of
/// `c`, 4 how many units `a` created after that, 5 the status of the third unit and 6 its id.
fn sharer(page: Page) -> ! {
    let b = create_child(MIB, page.parameter(0));
    page.set_result(0, status(&b));
    if let Ok(facts) = b.and_then(facts_of) {
        page.set_result(1, facts.share);
        page.set_result(2, facts.id);
    }
    page.set_result(3, status(&create_child(MIB, page.parameter(1))));
    page.set_result(4, own().created);
    let third = create_child(MIB, page.parameter(2));
    page.set_result(5, status(&third));
    page.set_result(6, third.and_then(facts_of).map_or(0, |facts| facts.id));
    page.set(slot::STAGE, 1);
    idle()
}

/// BS-32's `a`. It holds an endpoint of `t`'s as handle 4, after its image and its units'
/// page. Parameter 0: after how much of its processor time it calls it again.
/// It creates `b`, with a share of 0 so that its own stays what it was given (stage 1); told
/// to, a memory object of 8 MiB (stage 2); told again, it spins, calling as `spin` does.
/// Results: 1 the status of `b` and 2 its id as `a` reads it, 3 the status of the memory
/// object, 5 its own id as its stamp gives it.
fn holder(page: Page) -> ! {
    let b = create_child(MIB, 0);
    page.set_result(1, status(&b));
    page.set_result(2, b.and_then(facts_of).map_or(0, |facts| facts.id));
    page.set_result(5, stamp().map_or(0, |stamp| stamp.unit));
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    page.set_result(3, status(&create_memory(OWN, HELD / PAGE)));
    page.set(slot::STAGE, 2);
    wait_go(page, 2);
    spin(page, page.parameter(0), 4)
}

/// BS-35's `d`: creates a unit that spins, with a share of 50, lets it run for a seeded while,
/// from none to 32 bursts of its own counting, and ends it; for ever. Parameter 0: the seed.
/// Results: 0 the first refusal of a create-unit, 1 how many were refused, 2 how many units it
/// created and ended, 3 the first refusal of an end.
fn looper(page: Page) -> ! {
    let mut seeded = Seeded(page.parameter(0) | 1);
    let (mut n, mut loops, mut refused) = (0u64, 0u64, 0u64);
    for result in 0..4 {
        page.set_result(result, 0);
    }
    loop {
        let made = create(
            IMAGE,
            2 * MIB,
            50,
            &[Pass { handle: CHILD_PAGE, rights: PAGE_RIGHTS }, Pass { handle: ITSELF, rights: right::READ }],
        );
        match made {
            Ok(handle) => {
                for _ in 0..seeded.next() % 33 {
                    burst(page, &mut n);
                }
                if let Err(refusal) = end(handle) {
                    if page.result(3) == 0 {
                        page.set_result(3, refusal as u64);
                    }
                }
                let _ = drop_capability(handle);
                loops += 1;
                page.set_result(2, loops);
            }
            Err(refusal) => {
                if refused == 0 {
                    page.set_result(0, refusal as u64);
                }
                refused += 1;
                page.set_result(1, refused);
                burst(page, &mut n);
            }
        }
    }
}

/// What a slot of BS-74's pool holds.
mod kind {
    pub const EMPTY: u8 = 0;
    pub const MEMORY: u8 = 1;
    pub const ENDPOINT: u8 = 2;
    pub const UNIT: u8 = 3;
}

/// BS-74's `a`, `b` and `c`. Parameter 0: the seed. It does seeded steps until it has done as
/// many as `slot::GO` says, and writes how many it has done as its stage. A step takes a seeded
/// slot of a pool of capabilities: an empty one it fills, with a new memory object, endpoint or
/// unit, or with a capability derived from another slot's with seeded rights, or it starts a
/// thread; a memory object it maps at a seeded address, unmaps, revokes or drops; an endpoint
/// it drops or revokes; a unit it ends, or revokes. Whatever the kernel answers, it goes on.
/// Results, how many were accepted: 0 memory objects, 1 endpoints, 2 units, 3 threads,
/// 4 derived capabilities, 5 mappings, 6 units ended, 7 drops and revokes, 8 unmaps;
/// 9 how many steps were refused.
fn churn(page: Page) -> ! {
    let mut seeded = Seeded(page.parameter(0) | 1);
    let mut handles = [NO_HANDLE; POOL];
    let mut kinds = [kind::EMPTY; POOL];
    let mut mapped = [0u64; POOL];
    let mut accepted = [0u64; 10];
    let (mut done, mut threads) = (0u64, 0u64);
    let _ = block_on();
    loop {
        if done >= page.get(slot::GO) {
            page.set(slot::STAGE, done);
            yield_now();
            continue;
        }
        let drawn = seeded.next();
        let (i, pick, more) = ((drawn % POOL as u64) as usize, (drawn >> 8) % 8, drawn >> 16);
        let handle = handles[i];
        // What was done, as a place in `accepted`, and how the kernel answered.
        let (what, answer): (usize, Result<(), Refusal>) = match kinds[i] {
            kind::EMPTY => match pick {
                0 | 1 => (0, create_memory(OWN, 1 + more % 16).map(|made| (handles[i], kinds[i]) = (made, kind::MEMORY))),
                2 => (1, create_endpoint(OWN).map(|made| (handles[i], kinds[i]) = (made, kind::ENDPOINT))),
                3 => (2, create_child(MIB, 1).map(|made| (handles[i], kinds[i]) = (made, kind::UNIT))),
                4 if threads < 8 => (3, start_blocked().map(|()| threads += 1)),
                _ => {
                    let from = (more % POOL as u64) as usize;
                    if kinds[from] == kind::EMPTY {
                        (4, Err(Refusal::NoCapability))
                    } else {
                        let rights = (more >> 8) & right::ALL;
                        (4, derive(handles[from], rights).map(|made| (handles[i], kinds[i]) = (made, kinds[from])))
                    }
                }
            },
            kind::MEMORY => match pick {
                0..=2 if mapped[i] == 0 => {
                    let at = CHURN_AT + i as u64 * GIB + (more % 4) * 0x20_0000 + ((more >> 2) % 8) * PAGE;
                    let writable = (more >> 5) & 1 == 1;
                    let rights = if writable { right::READ | right::WRITE } else { right::READ };
                    let answer = map(handle, at, rights);
                    if answer.is_ok() {
                        mapped[i] = at;
                        if writable {
                            // SAFETY: a page or more was mapped at `at` just now, writable.
                            unsafe { write_volatile(at as *mut u64, drawn) };
                        }
                    }
                    (5, answer)
                }
                0..=4 => {
                    let answer = unmap(handle, mapped[i]);
                    mapped[i] = 0;
                    (8, answer)
                }
                5 => (7, revoke(handle)),
                _ => (7, drop_capability(handle).map(|()| kinds[i] = kind::EMPTY)),
            },
            kind::ENDPOINT => match pick {
                0..=4 => (7, drop_capability(handle).map(|()| kinds[i] = kind::EMPTY)),
                _ => (7, revoke(handle)),
            },
            _ => match pick {
                0..=5 => {
                    let answer = end(handle);
                    let _ = drop_capability(handle);
                    kinds[i] = kind::EMPTY;
                    (6, answer)
                }
                _ => (7, revoke(handle)),
            },
        };
        match answer {
            Ok(()) => accepted[what] += 1,
            Err(refusal) => {
                accepted[9] += 1;
                // A capability a revoke took away: the slot is empty.
                if refusal == Refusal::NoCapability {
                    kinds[i] = kind::EMPTY;
                }
            }
        }
        if kinds[i] == kind::EMPTY {
            mapped[i] = 0;
        }
        for (n, &count) in accepted.iter().enumerate() {
            page.set_result(n, count);
        }
        done += 1;
    }
}

/// A unit BS-74's `a`, `b` and `c` create: it creates an endpoint, a thread that waits on it,
/// and a memory object it maps and derives from; then does nothing.
fn child() -> ! {
    if block_on().is_some() {
        let _ = start_blocked();
    }
    if let Ok(memory) = create_memory(OWN, 4) {
        if map(memory, CHILD_AT, right::READ | right::WRITE).is_ok() {
            // SAFETY: four pages were mapped at CHILD_AT just now, writable.
            unsafe { write_volatile(CHILD_AT as *mut u64, 74) };
        }
        let _ = derive(memory, right::READ);
    }
    idle()
}

// ---- t ---------------------------------------------------------------------------------------

fn test(own: UnitFacts) -> ! {
    set_console(first::CONSOLE);
    let mut t = T::new(own.id);
    let seams = has_seams(&mut t);
    t.clean();
    let without: [(&str, fn(&mut T) -> Outcome); 12] = [
        ("BS-28", bs_28),
        ("BS-29 [endpoints]", bs_29_endpoints),
        ("BS-29 [threads]", bs_29_threads),
        ("BS-29 [derived capabilities]", bs_29_derived),
        ("BS-29 [mappings of one page, 1 GiB apart]", bs_29_mappings),
        ("BS-30", bs_30),
        ("BS-31", bs_31),
        ("BS-36", bs_36),
        ("BS-33", bs_33),
        ("BS-35", bs_35),
        // Those in which `t` waits in `receive` come last: should a unit never call, the lines
        // of the others are written already.
        ("BS-32", bs_32),
        ("BS-34", bs_34),
    ];
    let with: [(&str, fn(&mut T) -> Outcome); 1] = [("BS-74", bs_74)];
    let scenarios: &[(&str, fn(&mut T) -> Outcome)] = match seams {
        Ok(false) => {
            println!("quotas: a kernel without test seams: every scenario but BS-74");
            &without
        }
        Ok(true) => {
            println!("quotas: a kernel with test seams: BS-74 alone");
            &with
        }
        Err(why) => {
            println!("quotas: whether the kernel has test seams is not known: {why}");
            &without
        }
    };
    for &(name, scenario) in scenarios {
        if name == "BS-33" {
            alone(&mut t, ALONE_BEFORE);
        }
        if name == "BS-32" {
            alone(&mut t, ALONE_AFTER);
        }
        let outcome = scenario(&mut t);
        t.clean();
        match outcome {
            Ok(()) => println!("{name}: passed"),
            Err(why) => println!("{name}: FAILED: {why}"),
        }
    }
    println!("quotas: done");
    exit()
}

/// `test-seam` for how many pages are in use that no unit is charged for: the status and the
/// value the kernel returned. `handle` is for a unit `t` created.
fn uncharged(handle: u64) -> (u64, u64) {
    raw(call::TEST_SEAM, handle, seam::UNCHARGED_PAGES, 0, 0, 0, 0)
}

/// Whether this kernel has test seams: `t` asks one for a unit it makes for that.
fn has_seams(t: &mut T) -> Result<bool, Why> {
    let handle = idle_unit(t, "a unit to ask for a seam")?;
    match uncharged(handle).0 {
        0 => Ok(true),
        refused if refused == Refusal::BadArgument as u64 => Ok(false),
        refused => fail!("t's test-seam for a unit it created was refused {}", status_name(refused)),
    }
}

fn idle_unit(t: &mut T, name: &str) -> Result<u64, Why> {
    let (memory, _) = t.page(role::IDLE)?;
    t.unit(name, MIB, 1, &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: ITSELF, rights: right::READ }])
}

fn fresh_seed(t: &T, what: &str) -> Result<u64, Why> {
    let seed = t.time()? | 1;
    println!("quotas: {what} seed {seed}");
    Ok(seed)
}

fn expect(what: &str, reported: u64, expected: u64) -> Outcome {
    if reported != expected {
        fail!("{what}: {}, not {}", status_name(reported), status_name(expected));
    }
    Ok(())
}

fn facts(name: &str, handle: u64) -> Result<UnitFacts, Why> {
    match facts_of(handle) {
        Ok(facts) => Ok(facts),
        Err(refusal) => fail!("t's read-unit on {name} was refused {}", refusal.name()),
    }
}

/// What every unit of these scenarios holds first: its page, and itself.
fn passes(memory: u64) -> [Pass; 2] {
    [Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: ITSELF, rights: right::READ | right::CREATE }]
}

/// And what a unit that creates units holds after them: its image, and its units' page.
fn passes_creating(memory: u64, child: u64) -> [Pass; 4] {
    let [page, itself] = passes(memory);
    [page, itself, Pass { handle: first::IMAGE, rights: right::READ }, Pass { handle: child, rights: PAGE_RIGHTS }]
}

/// Follows a unit that counts what it does until it is at `stage`, giving up once `t` has run
/// `STALL` with the count unchanged: whether it came to the stage.
fn follow(t: &T, page: Page, stage: u64) -> Result<bool, Why> {
    loop {
        let before = page.get(slot::COUNT);
        let moved = t.wait(STALL, || page.get(slot::STAGE) >= stage || page.get(slot::COUNT) != before)?;
        if page.get(slot::STAGE) >= stage {
            return Ok(true);
        }
        if !moved {
            return Ok(false);
        }
    }
}

/// BS-28.
fn bs_28(t: &mut T) -> Outcome {
    let (memory, page) = t.page(role::TAKER)?;
    page.set(slot::PARAMETER, 1);
    let a = t.unit("a", QUOTA, SHARE, &passes(memory))?;
    if !follow(t, page, 2)? {
        fail!(
            "a created {} memory objects of 1 MiB and then did not go on for {} s of t's running: none was refused",
            page.get(slot::COUNT),
            STALL / SECOND
        );
    }
    let (count, before, after) = (page.result(0), page.result(2), page.result(3));
    let read = facts("a", a)?;
    println!(
        "quotas: BS-28: a created {count} memory objects of 1 MiB; the next was refused {} when a held {before} bytes of {}; t then reads {} held",
        status_name(page.result(1)),
        read.quota,
        read.held
    );
    expect("the refusal of a's create-memory", page.result(1), Refusal::OverQuota as u64)?;
    if read.quota != QUOTA {
        fail!("t reads a's quota as {} bytes; it created a with {QUOTA}", read.quota);
    }
    if count == 0 || QUOTA - before.min(QUOTA) >= MIB + SLACK {
        fail!(
            "a's create-memory of 1 MiB was refused over-quota when a held {before} bytes of {QUOTA}, having created {count} objects: 1 MiB more would not have exceeded the quota"
        );
    }
    if before != after {
        fail!("the refused create-memory changed what a holds: {before} bytes before it, {after} after");
    }
    if read.held > QUOTA || read.held < count * MIB {
        fail!("a then holds {} bytes by t's reading: it created {count} memory objects of 1 MiB, and its quota is {QUOTA}", read.held);
    }
    if page.result(4) != 0 {
        fail!(
            "{} of the {count} memory objects a created could not be mapped once the next was refused: map was refused {}",
            page.result(4),
            status_name(page.result(5))
        );
    }
    if page.result(6) != 0 {
        fail!(
            "{} of the {} words a wrote into the memory objects it created, two in each page, did not read as written",
            page.result(6),
            count * MIB_PAGES * 2
        );
    }
    Ok(())
}

/// A unit that takes all the memory it can once told to: its handle and page.
fn make_taker(t: &mut T, name: &str) -> Result<(u64, Page), Why> {
    let (memory, page) = t.page(role::TAKER)?;
    page.set(slot::PARAMETER + 1, 1);
    let handle = t.unit(name, QUOTA, SHARE, &passes(memory))?;
    Ok((handle, page))
}

/// Tells a taker to go on: the pages it created.
fn taken(t: &T, name: &str, page: Page) -> Result<u64, Why> {
    t.started(&[(name, page)], 1)?;
    page.set(slot::GO, 1);
    if !t.wait(4 * START_WAIT, || page.get(slot::STAGE) >= 2)? {
        fail!("{name} did not come to the end of taking the memory it can");
    }
    if page.result(2) != 0 {
        fail!("{name}'s create-memory was refused {}, which is not over-quota", status_name(page.result(2)));
    }
    Ok(page.result(0))
}

/// BS-29, one loop. With `first` pages held by `a` before it, the loop must end for want of
/// memory, not of room in the table.
fn fill(t: &mut T, what: u64, things: &str, first: u64) -> Outcome {
    // What a unit with this quota can take when no other unit holds anything.
    let (alone, alone_page) = make_taker(t, "a unit like b, alone")?;
    let alone_took = taken(t, "a unit like b, alone,", alone_page)?;
    let _ = end(alone);

    let (memory, page) = t.page(role::FILLER)?;
    page.set(slot::PARAMETER, what);
    page.set(slot::PARAMETER + 1, first);
    let a = t.unit("a", QUOTA, SHARE, &passes(memory))?;
    let (b, page_b) = make_taker(t, "b")?;
    t.started(&[("a", page), ("b", page_b)], 1)?;
    expect("what a creates before its loop", page.result(0), 0)?;
    page.set(slot::GO, 1);
    if !follow(t, page, 2)? {
        fail!(
            "a's loop does not end: it created {} {things} and then did not go on for {} s of t's running",
            page.get(slot::COUNT),
            STALL / SECOND
        );
    }
    let (count, refusal, at_derive) = (page.result(1), page.result(2), page.result(3) != 0);
    let (held_first, before, after, room) = (page.result(4), page.result(5), page.result(6), page.result(7) != 0);
    let read = facts("a", a)?;
    println!(
        "quotas: BS-29 [{things}]{}: a created {count}; {} was refused {}; its memory held went from {held_first} to {after} bytes of {}, {} for each; its table {}",
        if first != 0 { ", a holding memory first" } else { "" },
        if at_derive { "the derive before the next map" } else { "the next" },
        status_name(refusal),
        read.quota,
        if count != 0 { (after.saturating_sub(held_first)) / count } else { 0 },
        if room { "still took a capability" } else { "was full" }
    );
    if count >= MOST_THINGS {
        fail!("a's loop does not end: it created {count} {things} and none was refused");
    }
    expect("the refusal that ended a's loop", refusal, Refusal::OverQuota as u64)?;
    if before != after {
        fail!("the refused call changed what a holds: {before} bytes before it, {after} after");
    }
    if read.held != after || read.held > QUOTA {
        fail!("t reads a as holding {} bytes; a read {after} itself, and its quota is {QUOTA}", read.held);
    }
    if after.saturating_sub(held_first) < count * EACH[what as usize] * PAGE {
        fail!(
            "a's memory held grew by {} bytes while it created {count} {things}: less than {} pages for each",
            after.saturating_sub(held_first),
            EACH[what as usize]
        );
    }
    if room {
        // The memory quota refused: there was not room for one more.
        let needs = (EACH[what as usize].max(1) + if what == thing::MAPPINGS { 1 } else { 0 }) * PAGE;
        if QUOTA - after.min(QUOTA) >= needs + SLACK {
            fail!(
                "a was refused over-quota with {} bytes of its quota left and room in its table",
                QUOTA - after
            );
        }
    } else if !(TABLE - 24..=TABLE).contains(&count) && what != thing::THREADS {
        fail!("a's table was full after {count} {things}; a table holds {TABLE} capabilities");
    }
    if first != 0 && (!room || at_derive) {
        fail!(
            "a held {first} pages first, so that its quota would be spent before its table was full; but the loop ended for the table"
        );
    }

    let took = taken(t, "b", page_b)?;
    let read_b = facts("b", b)?;
    println!(
        "quotas: BS-29 [{things}]: b then created {took} pages of memory objects and holds {} bytes of {}; a unit like it, alone, created {alone_took}",
        read_b.held, read_b.quota
    );
    if took != alone_took {
        fail!(
            "b could create {took} pages of memory objects after a's loop; a unit with the same quota and no other unit holding anything created {alone_took}"
        );
    }
    if read_b.held > QUOTA || QUOTA - read_b.held >= SLACK {
        fail!("b then holds {} bytes of its quota of {QUOTA}: not all of it", read_b.held);
    }
    Ok(())
}

/// A row of BS-29: the loop as worded and, where the capability table fills before the memory
/// quota is spent, the loop again with `a` holding memory first, so that the quota ends it.
fn row(t: &mut T, what: u64, things: &str) -> Outcome {
    fill(t, what, things, 0)?;
    if HELD_FIRST[what as usize] != 0 {
        t.clean();
        fill(t, what, things, HELD_FIRST[what as usize])?;
    }
    Ok(())
}

fn bs_29_endpoints(t: &mut T) -> Outcome {
    row(t, thing::ENDPOINTS, "endpoints")
}

fn bs_29_threads(t: &mut T) -> Outcome {
    row(t, thing::THREADS, "threads")
}

fn bs_29_derived(t: &mut T) -> Outcome {
    row(t, thing::DERIVED, "derived capabilities")
}

fn bs_29_mappings(t: &mut T) -> Outcome {
    row(t, thing::MAPPINGS, "mappings")
}

/// BS-30 and BS-31: `a` with 64 MiB left creates `b` with 48 MiB; `b` takes all the memory it
/// can. Returns `a`'s page once `b` has done so.
fn give(t: &mut T, c: u64, ends: bool) -> Result<Page, Why> {
    let (child_memory, child_page) = t.page(role::TAKER)?;
    let (memory, page) = t.page(role::GIVER)?;
    for (n, value) in [LEFT, GIVEN, c, ends as u64, if ends { 0 } else { LEFT + PAGE }].into_iter().enumerate() {
        page.set(slot::PARAMETER + n, value);
    }
    t.unit("a", LEFT + 2 * MIB, SHARE, &passes_creating(memory, child_memory))?;
    t.started(&[("a", page)], 1)?;
    if page.result(0) != LEFT {
        fail!(
            "a could not be given exactly {LEFT} bytes left of its quota: with a memory object to take the rest it has {} left",
            page.result(0)
        );
    }
    expect("a's create-unit for b with 48 MiB", page.result(2), 0)?;
    if page.result(4) != GIVEN || page.result(6) != GIVEN || page.result(8) != 1 {
        fail!(
            "a reads b's quota as {} bytes, what it has given as {} and the units it created as {}: it gave {GIVEN} to b alone",
            page.result(4),
            page.result(6),
            page.result(8)
        );
    }
    if !t.wait(4 * START_WAIT, || child_page.get(slot::STAGE) >= 2)? {
        fail!("b, created by a with 48 MiB, does not run: it did not take the memory it can");
    }
    let took = child_page.result(0) * PAGE;
    println!(
        "quotas: a with {LEFT} bytes left created b with {GIVEN}; a then reads {} left; b created {took} bytes of memory objects",
        page.result(7)
    );
    if took > GIVEN || GIVEN - took > MIB {
        fail!("b, created with {GIVEN} bytes, could create {took} bytes of memory objects");
    }
    Ok(page)
}

/// What `a` can then create, told to go on: within `SLACK` below `most`, and no more.
fn then_takes(t: &T, page: Page, most: u64) -> Outcome {
    page.set(slot::GO, 1);
    if !t.wait(4 * START_WAIT, || page.get(slot::STAGE) >= 2)? {
        fail!("a did not come to the end of taking the memory it can");
    }
    if page.result(13) != 0 {
        fail!("a's create-memory was refused {}, which is not over-quota", status_name(page.result(13)));
    }
    let took = page.result(12) * PAGE;
    println!("quotas: a could then create {took} bytes of memory objects, of {most}; it reads {} left after", page.result(14));
    if took > most || most - took > SLACK + most / MIB * PAGE {
        fail!("a could then create {took} bytes of memory objects: not up to {most} bytes and no more");
    }
    Ok(())
}

/// BS-30. Beyond the wording: before `b`, a unit with one page more than `a` has left is
/// refused (FS-31's Verify asks it of 65 MiB).
fn bs_30(t: &mut T) -> Outcome {
    let page = give(t, TOO_MUCH, false)?;
    expect("a's create-unit with one page more than it has left", page.result(1), Refusal::OverQuota as u64)?;
    expect("a's create-unit for c with 17 MiB", page.result(5), Refusal::OverQuota as u64)?;
    then_takes(t, page, LEFT - GIVEN)
}

/// BS-31.
fn bs_31(t: &mut T) -> Outcome {
    let page = give(t, 0, true)?;
    page.set(slot::GO, 1);
    if !t.wait(4 * START_WAIT, || page.get(slot::STAGE) >= 2)? {
        fail!("a did not come to the end of ending b and taking the memory it can");
    }
    expect("a's end of b", page.result(9), 0)?;
    if page.result(10) != 0 || page.result(11) != LEFT {
        fail!(
            "after ending b, a reads {} bytes given and {} left: b's {GIVEN} are not a's again",
            page.result(10),
            page.result(11)
        );
    }
    then_takes(t, page, LEFT)
}

/// BS-36. Beyond the wording: after `c` is refused, a unit with a share of 5 is created, so
/// the refusal was the share's.
fn bs_36(t: &mut T) -> Outcome {
    let (child_memory, _) = t.page(role::IDLE)?;
    let (memory, page) = t.page(role::SHARER)?;
    for (n, share) in [30, 20, 5].into_iter().enumerate() {
        page.set(slot::PARAMETER + n, share);
    }
    let a = t.unit("a", 8 * MIB, 40, &passes_creating(memory, child_memory))?;
    t.started(&[("a", page)], 1)?;
    expect("a's create-unit for b with a share of 30", page.result(0), 0)?;
    expect("a's create-unit for c with a share of 20", page.result(3), Refusal::OverQuota as u64)?;
    if page.result(1) != 30 || page.result(4) != 1 {
        fail!(
            "a reads b's share as {} and, after c was refused, the units it created as {}: b alone, with 30",
            page.result(1),
            page.result(4)
        );
    }
    expect("a's create-unit with a share of 5, after c was refused", page.result(5), 0)?;
    let mut list = [0u64; 4];
    let read = need!("t's read-unit on a", read_unit(a, &mut list));
    let ids = [page.result(2), page.result(6)];
    if read.created != 2 || !list[..2].contains(&ids[0]) || !list[..2].contains(&ids[1]) {
        fail!(
            "t reads {} units created by a, the first two {} and {}; a created b, unit {}, and a unit with a share of 5, unit {}",
            read.created, list[0], list[1], ids[0], ids[1]
        );
    }
    println!("quotas: BS-36: a, with a share of 40, reads as having a share of {}", read.share);
    Ok(())
}

// ---- Readings ----------------------------------------------------------------------------------

/// A unit `t` reads: its name in the reading's line, its handle and its page.
#[derive(Clone, Copy)]
struct Read {
    name: &'static str,
    handle: u64,
    page: Page,
}

static MARK: AtomicU64 = AtomicU64::new(0);
/// The most the watched unit ran between a reading that was kept and its mark, in nanoseconds.
static LATE: AtomicU64 = AtomicU64::new(0);

/// Takes a reading and writes its mark: `t`'s own processor time, and for each unit its
/// processor time and its count. With a unit to watch, the reading is taken again for as long
/// as that unit ran between the reading and the mark. Returns the mark, `t`'s time, and the
/// units' numbers.
fn reading(t: &T, units: &[Read], watched: Option<u64>) -> Result<(u64, u64, [(u64, u64, u64); 4]), Why> {
    let mut least = u64::MAX;
    for _ in 0..200 {
        let before = match watched {
            Some(handle) => facts("the unit t watches", handle)?.used_nanoseconds,
            None => 0,
        };
        let mut read = [(0u64, 0u64, 0u64); 4];
        for (n, unit) in units.iter().enumerate() {
            read[n] =
                (facts(unit.name, unit.handle)?.used_nanoseconds, unit.page.get(slot::COUNT), unit.page.get(slot::COUNT_2));
        }
        let own = t.time()?;
        let mark = MARK.fetch_add(1, Ordering::Relaxed) + 1;
        println!("~{mark}");
        let after = match watched {
            Some(handle) => facts("the unit t watches", handle)?.used_nanoseconds,
            None => 0,
        };
        if after.saturating_sub(before) < IN_TIME {
            LATE.fetch_max(after.saturating_sub(before), Ordering::Relaxed);
            return Ok((mark, own, read));
        }
        least = least.min(after.saturating_sub(before));
    }
    fail!(
        "t could not take a reading and write its mark without the unit it watches running in between, in 200 tries: that unit used {least} ns or more of processor time each time"
    )
}

fn write_reading(code: u64, k: u64, count: u64, units: &[Read], (mark, own, read): (u64, u64, [(u64, u64, u64); 4])) {
    let mut line = Line::new();
    let _ = write!(line, "quotas: reading {code} {k} ~{mark} t {own} {count} {}", RAN.load(Ordering::Relaxed));
    for (n, unit) in units.iter().enumerate() {
        let _ = write!(line, " {} {} {} {}", unit.name, read[n].0, read[n].1, read[n].2);
    }
    let _ = writeln!(line);
    line.flush();
}

/// `t` alone, with its share of 100: two readings, 1 s of its own processor time apart, in
/// which it spins and counts as every unit that spins does.
fn alone(t: &mut T, code: u64) {
    let outcome = (|| -> Outcome {
        let (_, page) = t.page(0)?;
        let mut n = 0u64;
        let first = reading(t, &[], None)?;
        let stop = first.1 + SECOND;
        write_reading(code, 0, n, &[], first);
        loop {
            burst(page, &mut n);
            let own = t.time()?;
            let _ = t.time()?;
            if own >= stop {
                break;
            }
        }
        write_reading(code, 1, n, &[], reading(t, &[], None)?);
        Ok(())
    })();
    t.clean();
    if let Err(why) = outcome {
        println!("quotas: t alone could not be read: {why}");
    }
}

/// `t` spins and counts, and takes `READINGS` readings after the first, each when it has used
/// `every` nanoseconds more of its own processor time: what its share gives it in 1 s.
fn spin_and_read(t: &mut T, code: u64, units: &[Read], watched: u64, every: u64) -> Outcome {
    let (_, page) = t.page(0)?;
    let (mut n, mut k) = (0u64, 0u64);
    let mut next = 0;
    loop {
        burst(page, &mut n);
        let own = t.time()?;
        let _ = t.time()?;
        if own >= next {
            let read = reading(t, units, Some(watched))?;
            next = if k == 0 { read.1 + every } else { next + every };
            write_reading(code, k, n, units, read);
            k += 1;
            if k > READINGS {
                println!(
                    "quotas: BS-{code}: between a reading and its mark the unit t watches ran for {} ns at most",
                    LATE.swap(0, Ordering::Relaxed)
                );
                return Ok(());
            }
        }
    }
}

/// `t` waits in `receive` on `endpoint` and takes a reading at each call, `readings` after the
/// first. It replies before it writes what it read, so that the caller waits no longer.
fn serve(t: &T, endpoint: u64, code: u64, units: &[Read], readings: u64) -> Outcome {
    for k in 0..=readings {
        let mut number = [0u64; 1];
        let received = need!("t's receive of the call of the unit that spins", receive_numbers(endpoint, &mut number, &mut []));
        let read = reading(t, units, None)?;
        let _ = reply_numbers(received.reply, &[]);
        write_reading(code, k, 0, units, read);
    }
    Ok(())
}

/// A unit that spins and counts, calling `endpoint` each `every` nanoseconds of its own
/// processor time when `every` is not 0.
fn spinner(t: &mut T, name: &'static str, share: u64, endpoint: Option<u64>, every: u64) -> Result<Read, Why> {
    let (memory, page) = t.page(role::SPIN)?;
    page.set(slot::PARAMETER, every);
    let [own_page, itself] = passes(memory);
    let handle = match endpoint {
        Some(endpoint) => {
            t.unit(name, 2 * MIB, share, &[own_page, itself, Pass { handle: endpoint, rights: right::CALL }])?
        }
        None => t.unit(name, 2 * MIB, share, &[own_page, itself])?,
    };
    Ok(Read { name, handle, page })
}

fn counting(t: &T, units: &[Read]) -> Outcome {
    for unit in units {
        t.counting(&[(unit.name, unit.page)])?;
    }
    Ok(())
}

/// BS-33. `t` spins too, on the 10 it keeps: nothing of the processor is left over.
fn bs_33(t: &mut T) -> Outcome {
    let a = spinner(t, "a", 10, None, 0)?;
    let b = spinner(t, "b", 30, None, 0)?;
    let c = spinner(t, "c", 50, None, 0)?;
    let units = [a, b, c];
    counting(t, &units)?;
    let own = facts("itself", first::SELF)?;
    println!("quotas: BS-33: a, b and c have shares of 10, 30 and 50; t reads its own as {}", own.share);
    spin_and_read(t, 33, &units, c.handle, TENTH)
}

/// BS-34. `t` waits in `receive`; `a` calls it each 100 ms of its own processor time, which
/// with a share of 10 is each second.
fn bs_34(t: &mut T) -> Outcome {
    let endpoint = t.endpoint()?;
    let a = spinner(t, "a", 10, Some(endpoint), TENTH)?;
    serve(t, endpoint, 34, &[a], READINGS)?;
    expect("a's calls to t", a.page.result(0), 0)
}

/// BS-35. `d` keeps 10 of its 60 and gives 50 to each unit it creates.
fn bs_35(t: &mut T) -> Outcome {
    let seed = fresh_seed(t, "BS-35")?;
    let a = spinner(t, "a", 30, None, 0)?;
    let (child_memory, child_page) = t.page(role::SPIN)?;
    let (memory, page) = t.page(role::LOOPER)?;
    page.set(slot::PARAMETER, seed);
    let d = t.unit("d", 8 * MIB, 60, &passes_creating(memory, child_memory))?;
    counting(t, &[a])?;
    if !t.wait(START_WAIT, || page.result(2) >= 1)? {
        fail!("d did not create and end a unit: its first create-unit was refused {}", status_name(page.result(0)));
    }
    let (loops, used) = (page.result(2), facts("d", d)?.used_nanoseconds);
    let outcome = spin_and_read(t, 35, &[a], a.handle, TENTH);
    let (loops, used) = (page.result(2) - loops, facts("d", d)?.used_nanoseconds - used);
    println!(
        "quotas: BS-35: meanwhile d created and ended {loops} units with a share of 50 and used {used} ns itself; {} create-unit were refused, the first {}; the units it created counted to {}",
        page.result(1),
        status_name(page.result(0)),
        child_page.get(slot::COUNT)
    );
    outcome?;
    if loops < 10 || page.result(1) != 0 || page.result(3) != 0 {
        fail!(
            "d created and ended {loops} units while a and t spun; {} create-unit were refused, the first {}; an end was refused {}",
            page.result(1),
            status_name(page.result(0)),
            status_name(page.result(3))
        );
    }
    if child_page.get(slot::COUNT) == 0 {
        fail!("none of the units d created counted: they did not spin");
    }
    Ok(())
}

/// BS-32. "Holds 8 MiB": `a` creates one memory object of 8 MiB, and what `t` reads as held
/// is judged against what it read before `a` created them. `a` calls `t` when it starts to
/// spin and when it has used 1 s of processor time, which with its share of 50 is 2 s later.
fn bs_32(t: &mut T) -> Outcome {
    let endpoint = t.endpoint()?;
    let (child_memory, _) = t.page(role::IDLE)?;
    let (memory, page) = t.page(role::HOLDER)?;
    page.set(slot::PARAMETER, SECOND);
    let [own_page, itself, image, child] = passes_creating(memory, child_memory);
    let a = t.unit("a", QUOTA, 50, &[own_page, itself, image, child, Pass { handle: endpoint, rights: right::CALL }])?;
    t.started(&[("a", page)], 1)?;
    expect("a's create-unit for b, with a share of 0", page.result(1), 0)?;
    let before = facts("a", a)?.held;
    page.set(slot::GO, 1);
    t.started(&[("a", page)], 2)?;
    expect("a's create-memory of 8 MiB", page.result(3), 0)?;
    page.set(slot::GO, 2);
    let reads = Read { name: "a", handle: a, page };
    serve(t, endpoint, 32, &[reads], 1)?;
    let mut list = [0u64; 4];
    let read = need!("t's read-unit on a", read_unit(a, &mut list));
    println!(
        "quotas: BS-32: t reads a as unit {}, created by unit {}, quota {}, given {}, held {} ({} more than before its 8 MiB), share {}, {} units created, the first {}",
        read.id,
        read.creator,
        read.quota,
        read.given,
        read.held,
        read.held.wrapping_sub(before),
        read.share,
        read.created,
        list[0]
    );
    if read.id == 0 || read.id != page.result(5) {
        fail!("t reads a's id as {}; a's own stamp carries unit {}", read.id, page.result(5));
    }
    if read.creator != t.id {
        fail!("t reads a's creator as unit {}; t is unit {}", read.creator, t.id);
    }
    if read.quota != QUOTA {
        fail!("t reads a's quota as {} bytes; it created a with {QUOTA}", read.quota);
    }
    if read.created != 1 || list[0] != page.result(2) || list[0] == 0 {
        fail!(
            "t reads {} units created by a, the first unit {}; a created b alone, which it reads as unit {}",
            read.created,
            list[0],
            page.result(2)
        );
    }
    let more = read.held.wrapping_sub(before);
    if !(HELD..=HELD + HELD_MORE).contains(&more) {
        fail!(
            "t reads a as holding {} bytes, {more} more than the {before} before a created a memory object of 8 MiB: not between 8 MiB and 8 MiB plus 8 pages more",
            read.held
        );
    }
    expect("a's calls to t", page.result(0), 0)
}

/// BS-74. `a`, `b` and `c` do their steps at the same time, 34, 33 and 33 of each 100; when all
/// have done theirs `t` asks. It asks too before the first step, and once more when it has
/// ended the three.
fn bs_74(t: &mut T) -> Outcome {
    let seed = fresh_seed(t, "BS-74")?;
    let mut units = [(NO_HANDLE, Page(0)); 3];
    for (n, name) in ["a", "b", "c"].into_iter().enumerate() {
        let (child_memory, _) = t.page(role::CHILD)?;
        let (memory, page) = t.page(role::CHURN)?;
        page.set(slot::PARAMETER, seed.wrapping_mul(n as u64 * 2 + 3));
        units[n] = (t.unit(name, 32 * MIB, 25, &passes_creating(memory, child_memory))?, page);
    }
    ask(format_args!("before the first step"), units[0].0)?;
    let mut targets = [0u64; 3];
    let mut steps = 0;
    while steps < STEPS {
        for (n, share) in [34, 33, 33].into_iter().enumerate() {
            targets[n] += share;
            units[n].1.set(slot::GO, targets[n]);
        }
        let done = t.wait(STALL, || (0..3).all(|n| units[n].1.get(slot::STAGE) >= targets[n]))?;
        if !done {
            fail!(
                "after {steps} steps a, b and c did not go on for {} s of t's running: they have done {}, {} and {} of {}, {} and {}",
                STALL / SECOND,
                units[0].1.get(slot::STAGE),
                units[1].1.get(slot::STAGE),
                units[2].1.get(slot::STAGE),
                targets[0],
                targets[1],
                targets[2]
            );
        }
        steps += ASKED_EVERY;
        ask(format_args!("after {steps} steps"), units[0].0)?;
    }
    let mut sums = [0u64; 10];
    for (_, page) in units {
        for (n, sum) in sums.iter_mut().enumerate() {
            *sum += page.result(n);
        }
    }
    println!(
        "quotas: BS-74: in {steps} steps a, b and c created {} memory objects, {} endpoints, {} units, {} threads, {} derived capabilities and {} mappings, ended {} units, dropped or revoked {} capabilities and unmapped {}; {} steps were refused; t asked {} times",
        sums[0], sums[1], sums[2], sums[3], sums[4], sums[5], sums[6], sums[7], sums[8], sums[9],
        steps / ASKED_EVERY + 1
    );
    if sums[..9].contains(&0) {
        fail!("the seed gave no step of one kind that the kernel accepted: the steps did not do all the scenario names");
    }
    for (handle, _) in units {
        need!("t's end of a, b or c", end(handle));
    }
    let asked = idle_unit(t, "a unit to ask for the seam")?;
    ask(format_args!("once t had ended a, b and c"), asked)
}

/// Asks the kernel, through the seam, how many pages are in use that no unit is charged for:
/// none, or what it found.
fn ask(when: core::fmt::Arguments, handle: u64) -> Outcome {
    match uncharged(handle) {
        (0, 0) => Ok(()),
        (0, pages) => fail!("{when} the kernel finds {pages} pages in use that no unit is charged for"),
        (refused, _) => fail!("{when} t's test-seam was refused {}", status_name(refused)),
    }
}
