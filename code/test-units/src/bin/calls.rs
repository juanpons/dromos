//! The test unit of area 1.4, "Calls": BS-22 to BS-27 and BS-70 to BS-73 of
//! specs/BEHAVIOUR-SPECS.md.
//!
//! Booted as the first unit it is `t`: it runs each scenario and writes one console line for
//! it, `BS-n: passed` or `BS-n: FAILED: <what was observed>`; BS-25, BS-70 and BS-73, outlines,
//! have a line for each row, `BS-n [<row>]: ...`. Then `calls: done`.
//!
//! The units a scenario names are created from this same image and learn what they are to do
//! from the page passed as handle 0 (dromos_test_units).
//!
//! "Within 100 ms" (BS-26, BS-70, BS-71). A unit has no clock, so the host measures: just before the
//! system call that makes a reply impossible, the unit making it writes `calls: timing <code>
//! before`, and the caller, as the first thing after its call returned, writes `calls: timing
//! <code> returned`. The host notes when each line arrives (test/features/environment.py) and
//! the steps judge the time between them (test/features/steps/calls.py). What is measured is no
//! shorter than what is asked, but for the host's own error in noting a line: it holds the
//! writing of both lines and the caller's wait for the processor. That the host does not read
//! short is checked in each run by the pairs with the codes 50 and 51: `t` runs for 50 ms of
//! its own processor time between the two lines of each, and no less can have passed.

#![no_std]
#![no_main]

use dromos_test_units::{
    Faults, NOT_DONE, Outcome, PAGE_RIGHTS, PENDING, Page, ROLE_KNOCK, ROLE_PAGE, SECOND, START_WAIT, Seeded, T, buffer,
    call_numbers, facts_of, fail, knock, message, need, receive_numbers, reply_numbers, slot, status, status_name,
};
use unit::abi::{
    Buffer, Call, ITSELF, Message, NO_HANDLE, Pass, Receive, Refusal, Stamp, UnitFacts, fault, first, right,
};
use unit::{
    create_endpoint, derive, drop_capability, end, exit, map, println, receive, reply, revoke, set_console, unmap, yield_now,
};

// ---- What a run can change -------------------------------------------------------------------

/// BS-22: how many calls. Fixed by the scenario.
const MESSAGES: u64 = 10_000;
/// BS-27: how many calls. Fixed by the scenario.
const NUMBERED: u64 = 1_000;
/// FS-25: the most bytes and capabilities of a message. Fixed by the requirement.
const MOST_BYTES: usize = 4096;
const MOST_CAPABILITIES: u64 = 8;
/// BS-22: the lengths that must be among those drawn: one draw in eight is one of these.
const EDGES: [usize; 4] = [0, 1, MOST_BYTES - 1, MOST_BYTES];

const MILLISECOND: u64 = 1_000_000;
/// BS-23: how long `t` watches that `a` does not run, before any reply and after `c`'s.
const WATCHED: u64 = 200 * MILLISECOND;
/// The codes of the pairs of lines `t` writes 50 ms of its own running apart (`clock`).
const CLOCK: u64 = 50;
const CLOCK_AT_START: u64 = 49;
const CLOCK_AT_END: u64 = 51;
/// BS-22, BS-27: how long `t` runs with no further message received before it gives up.
const STALL: u64 = 5 * SECOND;

const QUOTA: u64 = 4 * 1024 * 1024;
const SHARE: u64 = 10;
/// BS-22: the share of the two units that do its work.
const WORK_SHARE: u64 = 40;

/// What a byte holds that no delivery wrote.
const UNTOUCHED: u8 = 0xEE;
/// BS-24: what `b` replies to the first call and to the second, and what it tries to reply
/// again on the first call's reply handle.
const FIRST_REPLY: u64 = 0xA1;
const SECOND_REPLY: u64 = 0xC2;
const STALE_REPLY: u64 = 0xBAD;
/// BS-25: the call `a` makes after a refused one, so that `b`'s receive returns; and what the
/// memory objects `a` passes hold, each its own.
const MARKER: u64 = 0x4D41_524B;
const MARK: u64 = 0x25_0000;
/// BS-70, "b faults": the address `b` reads, which it has not mapped.
const FAULT_AT: u64 = 0x10;
/// BS-72: how many units call. Fixed by the scenario.
const CALLERS: usize = 8;
/// Where `b` maps the memory objects it received.
const TAKEN_AT: u64 = 0x5000_0000;

mod role {
    /// Makes one call with a number on handle 1 (BS-23, BS-26, BS-70).
    pub const CALLER: u64 = 1;
    /// BS-23: receives calls on handle 1 when told to, and replies with each number doubled.
    pub const DOUBLER: u64 = 2;
    /// BS-24: makes two calls on handle 1.
    pub const TWICE: u64 = 3;
    /// BS-24: receives the two on handle 1, and replies again on the first's reply handle.
    pub const AGAIN: u64 = 4;
    /// BS-22: makes the seeded calls on handle 1.
    pub const SENDER: u64 = 5;
    /// BS-22: receives them on handle 1 and compares each with what was to be sent.
    pub const CHECKER: u64 = 6;
    /// BS-25: makes one call of a given size on handle 1 and, if it is refused, a small one.
    pub const SIZED: u64 = 7;
    /// BS-25: receives one call on handle 1 and says all it received.
    pub const SINK: u64 = 8;
    /// BS-26, BS-70: `b`, which receives or not, and keeps or drops the reply handle.
    pub const KEEPER: u64 = 9;
    /// BS-27: makes the numbered calls on handle 1.
    pub const NUMBERS: u64 = 10;
    /// BS-27: receives them on handle 1.
    pub const ORDER: u64 = 11;
    /// BS-73: makes one call on handle 1, taking a reply of so many bytes.
    pub const TAKES: u64 = 12;
    /// BS-73: receives it on handle 1 and replies too large, then with a reply that fits.
    pub const REPLIES: u64 = 13;
    /// BS-72: receives eight calls on handle 1 when told to.
    pub const QUEUE: u64 = 14;
}

/// The codes of the pairs of lines the host times.
mod timing {
    /// BS-26: `a`'s call, waiting unreceived when `t` ends `b`; and `c`'s, made after.
    pub const WAITING: u64 = 261;
    pub const NEW: u64 = 262;
    /// BS-70, "t ends b": the endpoint is `t`'s, or `b`'s own.
    pub const ENDED_OTHERS: u64 = 701;
    pub const ENDED_OWN: u64 = 702;
    /// BS-70, "b drops the reply handle".
    pub const DROPPED: u64 = 703;
    /// BS-70, "b faults".
    pub const FAULTED: u64 = 704;
    /// BS-71: `a`'s call, waiting when `b` drops the only capability to receive; and `c`'s.
    pub const GONE: u64 = 711;
    pub const GONE_NEW: u64 = 712;
}

#[unsafe(no_mangle)]
fn main(_capabilities: u64) {
    match facts_of(first::SELF) {
        Ok(facts) if facts.creator == 0 => test(facts),
        _ => created(),
    }
}

// ---- Memory a created unit sends from and receives into ----------------------------------------

const PAGES: usize = 3 * 4096;

#[repr(C, align(4096))]
struct Pages([u8; PAGES]);

static mut OUT: Pages = Pages([0; PAGES]);
static mut IN: Pages = Pages([0; PAGES]);
static mut EXPECTED: Pages = Pages([0; PAGES]);

/// Three pages to send from, starting at the start of a page.
fn out() -> &'static mut [u8] {
    // SAFETY: a created unit has one thread, and takes this once.
    unsafe { &mut (*(&raw mut OUT)).0 }
}

fn into() -> &'static mut [u8] {
    // SAFETY: as in `out`.
    unsafe { &mut (*(&raw mut IN)).0 }
}

fn expected() -> &'static mut [u8] {
    // SAFETY: as in `out`.
    unsafe { &mut (*(&raw mut EXPECTED)).0 }
}

/// Seeded content: xorshift64, eight bytes at a time.
fn fill(seed: u64, bytes: &mut [u8]) {
    let mut state = seed | 1;
    for chunk in bytes.chunks_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        chunk.copy_from_slice(&state.to_le_bytes()[..chunk.len()]);
    }
}

/// BS-22, one message: its length, where in its three pages the sender puts it, and the seed
/// of its content. The sender and the receiver draw the same from the same seed.
fn drawn(seeded: &mut Seeded) -> (usize, usize, u64) {
    let (pick, any, place, content) = (seeded.next(), seeded.next(), seeded.next(), seeded.full());
    let length = if pick % 8 == 0 { EDGES[(pick / 8 % 4) as usize] } else { (any % (MOST_BYTES as u64 + 1)) as usize };
    (length, (place % (2 * 4096 + 1)) as usize, content)
}

/// Whether `length` bytes at `place` lie in more than one page.
fn crosses(place: usize, length: usize) -> bool {
    place % 4096 + length > 4096
}

fn no_capabilities() -> u64 {
    let none: &mut [u64] = &mut [];
    none.as_mut_ptr() as u64
}

// ---- The created units -----------------------------------------------------------------------

fn created() -> ! {
    if map(0, ROLE_PAGE, right::READ | right::WRITE).is_err() {
        exit()
    }
    let page = Page(ROLE_PAGE);
    match page.get(slot::ROLE) {
        role::CALLER => caller(page),
        role::DOUBLER => doubler(page),
        role::TWICE => twice(page),
        role::AGAIN => again(page),
        role::SENDER => sender(page),
        role::CHECKER => checker(page),
        role::SIZED => sized(page),
        role::SINK => sink(page),
        role::KEEPER => keeper(page),
        role::NUMBERS => numbers(page),
        role::ORDER => order(page),
        role::TAKES => takes(page),
        role::REPLIES => replies(page),
        role::QUEUE => queue(page),
        ROLE_KNOCK => knock(page),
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

/// Makes one call. Parameters: 0 the number it carries, 1 the code of the line to write when
/// the call returned, or 0 for none, 2 whether to wait to be told before calling.
/// Handles: 0 page, 1 the endpoint with `call`, 2 the console when there is a line to write.
/// Stages: 1 started, 2 about to call, 3 returned. Results: 0 the call's status, 1 the reply's
/// length in bytes, 2 and 3 the first two numbers of the reply buffer, 4 the reply's
/// capabilities, 5 the unit in the reply's stamp. It counts once it has returned.
fn caller(page: Page) -> ! {
    let code = page.parameter(1);
    if code != 0 {
        set_console(2);
    }
    page.set(slot::STAGE, 1);
    if page.parameter(2) != 0 {
        wait_go(page, 1);
    }
    let number = [page.parameter(0)];
    let mut answer = [PENDING; 4];
    let mut arguments = Call {
        send: message(&number, &[]),
        reply: buffer(&mut answer, &mut []),
        reply_length: PENDING,
        reply_capability_count: PENDING,
        stamp: Stamp::empty(),
    };
    page.set(slot::STAGE, 2);
    let result = unit::call(1, &mut arguments);
    if code != 0 {
        println!("calls: timing {code} returned");
    }
    page.set_result(0, status(&result));
    page.set_result(1, arguments.reply_length);
    page.set_result(2, answer[0]);
    page.set_result(3, answer[1]);
    page.set_result(4, arguments.reply_capability_count);
    page.set_result(5, arguments.stamp.unit);
    page.set(slot::STAGE, 3);
    spin(page)
}

/// BS-23's `b`. Parameters: 0 the number whose call is replied to first, 1 how many calls it
/// receives, four at most. Told to go on once it receives them all (stage 1), twice it replies
/// to the first (stage 2), three times to the rest in the order received (stage 3).
/// Results: 0 a receive's refusal, 1 the status of the first reply, 2 of a later reply that
/// was refused; then for each call in the order received 4 + 2n its number and 5 + 2n the unit
/// in its stamp.
fn doubler(page: Page) -> ! {
    let count = (page.parameter(1) as usize).min(4);
    let mut calls = [(0u64, NO_HANDLE); 4];
    wait_go(page, 1);
    page.set_result(0, 0);
    for n in 0..count {
        let mut number = [PENDING; 1];
        match receive_numbers(1, &mut number, &mut []) {
            Ok(received) => {
                calls[n] = (number[0], received.reply);
                page.set_result(4 + 2 * n, number[0]);
                page.set_result(5 + 2 * n, received.stamp.unit);
            }
            Err(refusal) => {
                page.set_result(0, refusal as u64);
                idle()
            }
        }
    }
    page.set(slot::STAGE, 1);
    wait_go(page, 2);
    let first = page.parameter(0);
    for &(number, handle) in &calls[..count] {
        if number == first {
            page.set_result(1, status(&reply_numbers(handle, &[number.wrapping_mul(2)])));
        }
    }
    page.set(slot::STAGE, 2);
    wait_go(page, 3);
    page.set_result(2, 0);
    for &(number, handle) in &calls[..count] {
        if number != first {
            if let Err(refusal) = reply_numbers(handle, &[number.wrapping_mul(2)]) {
                page.set_result(2, refusal as u64);
            }
        }
    }
    page.set(slot::STAGE, 3);
    idle()
}

/// BS-24's `a`: two calls, with the numbers 1 and 2. Stage 1 when the first returned and the
/// second is about to be made, 2 when that returned. Results: 0 the first call's status, 1 its
/// reply's length, 2 its number; 3 the second's status, 4 its reply's length, 5 and 6 the first
/// two numbers of its reply buffer, 7 its capabilities.
fn twice(page: Page) -> ! {
    for (n, results) in [(1u64, 0), (2, 3)] {
        let number = [n];
        let mut answer = [PENDING; 4];
        let mut arguments = Call {
            send: message(&number, &[]),
            reply: buffer(&mut answer, &mut []),
            reply_length: PENDING,
            reply_capability_count: PENDING,
            stamp: Stamp::empty(),
        };
        let result = unit::call(1, &mut arguments);
        page.set_result(results, status(&result));
        page.set_result(results + 1, arguments.reply_length);
        page.set_result(results + 2, answer[0]);
        if n == 2 {
            page.set_result(6, answer[1]);
            page.set_result(7, arguments.reply_capability_count);
        }
        page.set(slot::STAGE, n);
    }
    idle()
}

/// BS-24's `b`. It receives the first call, replies, and replies again at once (stage 1).
/// Told to go on, when `a` waits in its second call, it replies again on the first reply
/// handle, receives the second call, and replies once more on the first reply handle if the
/// second is another (stage 2). Told again, it replies to the second call (stage 3).
/// Results: 0 the first reply, 1 the reply again at once, 2 the first reply handle, 3 the reply
/// again while `a` waits unreceived, 4 the second receive, 5 its number, 6 its reply handle,
/// 7 the reply to it, 8 the reply again once the second call was received, or not done.
fn again(page: Page) -> ! {
    let mut number = [PENDING; 1];
    let Ok(one) = receive_numbers(1, &mut number, &mut []) else { idle() };
    page.set_result(0, status(&reply_numbers(one.reply, &[FIRST_REPLY])));
    page.set_result(1, status(&reply_numbers(one.reply, &[STALE_REPLY, STALE_REPLY])));
    page.set_result(2, one.reply);
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    page.set_result(3, status(&reply_numbers(one.reply, &[STALE_REPLY, STALE_REPLY])));
    let two = receive_numbers(1, &mut number, &mut []);
    page.set_result(4, status(&two));
    let Ok(two) = two else { idle() };
    page.set_result(5, number[0]);
    page.set_result(6, two.reply);
    page.set_result(
        8,
        if two.reply != one.reply { status(&reply_numbers(one.reply, &[STALE_REPLY, STALE_REPLY])) } else { NOT_DONE },
    );
    page.set(slot::STAGE, 2);
    wait_go(page, 2);
    page.set_result(7, status(&reply_numbers(two.reply, &[SECOND_REPLY])));
    page.set(slot::STAGE, 3);
    idle()
}

/// BS-22's `a`. Parameters: 0 the seed, 1 how many calls. It counts its calls.
/// Results: 0 how many calls were refused, 1 the first of them, 2 its status, 3 how many
/// replies were not the call's own number in 8 bytes. Stage 2 when done.
fn sender(page: Page) -> ! {
    let mut seeded = Seeded(page.parameter(0));
    let from = out();
    let (mut refused, mut replies) = (0u64, 0u64);
    for n in 0..page.parameter(1) {
        let (length, place, content) = drawn(&mut seeded);
        fill(content, &mut from[place..place + length]);
        let mut answer = [PENDING; 2];
        let mut arguments = Call {
            send: Message {
                bytes: from[place..].as_ptr() as u64,
                length: length as u64,
                capabilities: no_capabilities(),
                capability_count: 0,
            },
            reply: buffer(&mut answer, &mut []),
            reply_length: PENDING,
            reply_capability_count: PENDING,
            stamp: Stamp::empty(),
        };
        match unit::call(1, &mut arguments) {
            Ok(()) => {
                if arguments.reply_length != 8 || answer[0] != n {
                    replies += 1;
                }
            }
            Err(refusal) => {
                if refused == 0 {
                    page.set_result(1, n);
                    page.set_result(2, refusal as u64);
                }
                refused += 1;
            }
        }
        page.set(slot::COUNT, n + 1);
    }
    page.set_result(0, refused);
    page.set_result(3, replies);
    page.set(slot::STAGE, 2);
    idle()
}

/// BS-22's `b`. Parameters as the sender's. It draws what the sender draws, and compares each
/// message received with it: the length, every byte, that it came without a capability, and
/// that no byte of its three pages outside the message was written. Where in the three pages
/// it receives is seeded too. It counts the messages, and replies with each one's number.
/// Results: 0 a receive's refusal, 1 how many messages were not as sent, 2 the first of them,
/// 3 its length as sent, 4 as received, 5 the first offset that differs, 6 the byte sent there
/// and 7 the byte received, 8 how many bytes outside the message were written, 9 its
/// capabilities; 10 to 13 how many messages had each of the lengths 0, 1, 4,095 and 4,096;
/// 14 how many lay in two pages where they were sent from, and 15 where they were received.
fn checker(page: Page) -> ! {
    let seed = page.parameter(0);
    let mut seeded = Seeded(seed);
    let mut places = Seeded(seed ^ 0x5DEE_CE66D | 1);
    let (to, as_sent) = (into(), expected());
    let (mut wrong, mut edges, mut crossed) = (0u64, [0u64; 4], [0u64; 2]);
    page.set_result(0, 0);
    for n in 0..page.parameter(1) {
        let (length, place, content) = drawn(&mut seeded);
        let at = (places.next() % (2 * 4096 + 1)) as usize;
        to.fill(UNTOUCHED);
        let mut arguments = Receive {
            buffer: Buffer {
                bytes: to[at..].as_mut_ptr() as u64,
                most_bytes: MOST_BYTES as u64,
                capabilities: no_capabilities(),
                most_capabilities: 0,
            },
            length: PENDING,
            capability_count: PENDING,
            reply: NO_HANDLE,
            stamp: Stamp::empty(),
        };
        if let Err(refusal) = receive(1, &mut arguments) {
            page.set_result(0, refusal as u64);
            page.set_result(2, n);
            idle()
        }
        fill(content, &mut as_sent[..length]);
        let got = (arguments.length as usize).min(MOST_BYTES);
        let outside = to[..at].iter().chain(&to[at + got..]).filter(|&&byte| byte != UNTOUCHED).count() as u64;
        let same = arguments.length == length as u64 && to[at..at + length] == as_sent[..length];
        if !same || outside != 0 || arguments.capability_count != 0 {
            if wrong == 0 {
                page.set_result(2, n);
                page.set_result(3, length as u64);
                page.set_result(4, arguments.length);
                let differs = (0..length.min(got)).find(|&offset| to[at + offset] != as_sent[offset]);
                page.set_result(5, differs.map_or(PENDING, |offset| offset as u64));
                page.set_result(6, differs.map_or(0, |offset| as_sent[offset] as u64));
                page.set_result(7, differs.map_or(0, |offset| to[at + offset] as u64));
                page.set_result(8, outside);
                page.set_result(9, arguments.capability_count);
            }
            wrong += 1;
        }
        for (edge, &is) in EDGES.iter().enumerate() {
            if length == is {
                edges[edge] += 1;
            }
        }
        crossed[0] += crosses(place, length) as u64;
        crossed[1] += crosses(at, length) as u64;
        let _ = reply_numbers(arguments.reply, &[n]);
        page.set(slot::COUNT, n + 1);
    }
    page.set_result(1, wrong);
    for edge in 0..4 {
        page.set_result(10 + edge, edges[edge]);
    }
    page.set_result(14, crossed[0]);
    page.set_result(15, crossed[1]);
    page.set(slot::STAGE, 2);
    idle()
}

/// Where in its three pages BS-25's `a` puts what it sends, and `b` what it receives: neither
/// at the start of a page, so that both lie in two pages or three.
const SIZED_FROM: usize = 4000;
const SINK_AT: usize = 100;
/// The most `b` takes: more than a message may hold, so that only FS-25 refuses.
const SINK_BYTES: usize = 2 * 4096;
const SINK_CAPABILITIES: usize = 16;

/// BS-25's `a`. Parameters: 0 the bytes, 1 the capabilities, 2 the seed of the content.
/// Handles: 0 page, 1 the endpoint, 2 to 10 nine memory objects, each with `read` and `map`.
/// Results: 0 the call's status, 1 its reply's length, 2 the status of the small call made
/// after a refusal. Stage 2 when done.
fn sized(page: Page) -> ! {
    let (bytes, capabilities) = (page.parameter(0) as usize, page.parameter(1) as usize);
    let from = out();
    fill(page.parameter(2), &mut from[SIZED_FROM..SIZED_FROM + bytes]);
    let handles = [2u64, 3, 4, 5, 6, 7, 8, 9, 10];
    let mut arguments = Call {
        send: Message {
            bytes: from[SIZED_FROM..].as_ptr() as u64,
            length: bytes as u64,
            capabilities: handles.as_ptr() as u64,
            capability_count: capabilities as u64,
        },
        reply: buffer(&mut [], &mut []),
        reply_length: PENDING,
        reply_capability_count: PENDING,
        stamp: Stamp::empty(),
    };
    let result = unit::call(1, &mut arguments);
    page.set_result(0, status(&result));
    page.set_result(1, arguments.reply_length);
    if result.is_err() {
        let mut answer = [0u64; 1];
        page.set_result(2, status(&call_numbers(1, &[MARKER], &[], &mut answer)));
    }
    page.set(slot::STAGE, 2);
    idle()
}

/// How many slots of the unit's capability table are free: how many capabilities it can
/// derive from its page, handle 0, until one is refused. One revoke then empties them again.
/// A slot that holds anything is not free, whatever its handle's number: trying the handles
/// 0 to 1023 does not see a capability in a slot that was used before, whose handle is
/// another number.
fn free_slots() -> u64 {
    let mut free = 0;
    while free < 2048 && derive(0, right::READ).is_ok() {
        free += 1;
    }
    let _ = revoke(0);
    free
}

/// How many of the capabilities received map and read as the memory object sent in that place.
fn marked(taken: &[u64]) -> u64 {
    let mut whole = 0;
    for (n, &handle) in taken.iter().enumerate() {
        let at = TAKEN_AT + n as u64 * 0x1_0000;
        if map(handle, at, right::READ).is_ok() {
            // SAFETY: the object was mapped there just now, a page of it or more.
            if unsafe { core::ptr::read_volatile(at as *const u64) } == MARK + n as u64 {
                whole += 1;
            }
            let _ = unmap(handle, at);
        }
    }
    whole
}

/// BS-25's `b`: receives one call, taking up to 8,192 bytes and 16 capabilities. Parameters as
/// `a`'s. Stage 1 when about to receive, 2 when done.
/// Results: 0 how many slots of its capability table were free before, 1 the receive's status, 2 the length, 3 the
/// capabilities, 4 the first number, 5 how many bytes of its three pages outside the message
/// were written, 6 how many places for a handle beyond those received were written, 7 how many
/// of the bytes differ from those sent (not done if the length is another), 8 how many of the
/// capabilities map and read as the memory object sent in that place, 9 the status of the
/// reply, 10 how many slots are free after the reply, those received having been dropped.
fn sink(page: Page) -> ! {
    let (bytes, seed) = (page.parameter(0) as usize, page.parameter(2));
    let (to, as_sent) = (into(), expected());
    to.fill(UNTOUCHED);
    let mut taken = [NO_HANDLE; SINK_CAPABILITIES];
    page.set_result(0, free_slots());
    let mut arguments = Receive {
        buffer: Buffer {
            bytes: to[SINK_AT..].as_mut_ptr() as u64,
            most_bytes: SINK_BYTES as u64,
            capabilities: taken.as_mut_ptr() as u64,
            most_capabilities: SINK_CAPABILITIES as u64,
        },
        length: PENDING,
        capability_count: PENDING,
        reply: NO_HANDLE,
        stamp: Stamp::empty(),
    };
    page.set(slot::STAGE, 1);
    let result = receive(1, &mut arguments);
    page.set_result(1, status(&result));
    if result.is_ok() {
        let got = (arguments.length as usize).min(SINK_BYTES);
        let count = (arguments.capability_count as usize).min(SINK_CAPABILITIES);
        page.set_result(2, arguments.length);
        page.set_result(3, arguments.capability_count);
        let mut number = [0u8; 8];
        number.copy_from_slice(&to[SINK_AT..SINK_AT + 8]);
        page.set_result(4, u64::from_le_bytes(number));
        let outside = to[..SINK_AT].iter().chain(&to[SINK_AT + got..]).filter(|&&byte| byte != UNTOUCHED).count();
        page.set_result(5, outside as u64);
        page.set_result(6, taken[count..].iter().filter(|&&handle| handle != NO_HANDLE).count() as u64);
        if got == bytes {
            fill(seed, &mut as_sent[..bytes]);
            let differ = (0..bytes).filter(|&offset| to[SINK_AT + offset] != as_sent[offset]).count();
            page.set_result(7, differ as u64);
        } else {
            page.set_result(7, NOT_DONE);
        }
        page.set_result(8, marked(&taken[..count]));
        page.set_result(9, status(&reply(arguments.reply, &message(&[], &[]))));
        for &handle in &taken[..count] {
            let _ = drop_capability(handle);
        }
        page.set_result(10, free_slots());
    }
    page.set(slot::STAGE, 2);
    idle()
}

/// BS-73's `a`: one call, taking a reply of up to parameter 1 bytes and 16 capabilities.
/// Parameter 0 is the seed of the reply's bytes, 2 the bytes of the reply that fits. Stage 2
/// when about to call, 3 when it returned. Results: 0 the call's status, 1 the reply's length,
/// 2 its capabilities, 3 how many of its bytes differ from those sent (not done if the length
/// is another), 4 how many of its capabilities map and read as the memory object sent in that
/// place, 5 how many bytes of its three pages outside the reply were written.
fn takes(page: Page) -> ! {
    let (to, as_sent) = (into(), expected());
    to.fill(UNTOUCHED);
    let fits = page.parameter(2) as usize;
    let mut taken = [NO_HANDLE; SINK_CAPABILITIES];
    let mut arguments = Call {
        send: message(&[], &[]),
        reply: Buffer {
            bytes: to[SINK_AT..].as_mut_ptr() as u64,
            most_bytes: page.parameter(1),
            capabilities: taken.as_mut_ptr() as u64,
            most_capabilities: SINK_CAPABILITIES as u64,
        },
        reply_length: PENDING,
        reply_capability_count: PENDING,
        stamp: Stamp::empty(),
    };
    page.set(slot::STAGE, 2);
    let result = unit::call(1, &mut arguments);
    page.set_result(0, status(&result));
    if result.is_ok() {
        let got = (arguments.reply_length as usize).min(SINK_BYTES);
        let count = (arguments.reply_capability_count as usize).min(SINK_CAPABILITIES);
        page.set_result(1, arguments.reply_length);
        page.set_result(2, arguments.reply_capability_count);
        if got == fits {
            fill(page.parameter(0), &mut as_sent[..got]);
            let differ = (0..got).filter(|&offset| to[SINK_AT + offset] != as_sent[offset]).count();
            page.set_result(3, differ as u64);
        } else {
            page.set_result(3, NOT_DONE);
        }
        page.set_result(4, marked(&taken[..count]));
        let outside = to[..SINK_AT].iter().chain(&to[SINK_AT + got..]).filter(|&&byte| byte != UNTOUCHED).count();
        page.set_result(5, outside as u64);
    }
    page.set(slot::STAGE, 3);
    idle()
}

/// BS-73's `b`. Parameters: 0 the seed, 1 the bytes of the reply that is too large, 2 the bytes
/// of the one that fits, 3 whether capabilities are tried too. Handles: 0 page, 1 the
/// endpoint, 2 to 10 nine memory objects. It receives one call and replies with too many
/// bytes and, if capabilities are tried, with nine of them and no byte (stage 1); told to go
/// on, with the bytes that fit, and eight capabilities if they are tried (stage 2).
/// Results: 0 the receive, 1 the reply too large, 2 the reply with nine capabilities or not
/// done, 3 the reply that fits.
fn replies(page: Page) -> ! {
    let from = out();
    fill(page.parameter(0), &mut from[SIZED_FROM..SIZED_FROM + MOST_BYTES + 8]);
    let with = page.parameter(3) != 0;
    let handles = [2u64, 3, 4, 5, 6, 7, 8, 9, 10];
    let received = receive_numbers(1, &mut [], &mut []);
    page.set_result(0, status(&received));
    let Ok(received) = received else { idle() };
    let sized = |bytes: u64, capabilities: u64| Message {
        bytes: from[SIZED_FROM..].as_ptr() as u64,
        length: bytes,
        capabilities: handles.as_ptr() as u64,
        capability_count: capabilities,
    };
    page.set_result(1, status(&reply(received.reply, &sized(page.parameter(1), 0))));
    page.set_result(
        2,
        if with { status(&reply(received.reply, &sized(0, MOST_CAPABILITIES + 1))) } else { NOT_DONE },
    );
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    let fits = sized(page.parameter(2), if with { MOST_CAPABILITIES } else { 0 });
    page.set_result(3, status(&reply(received.reply, &fits)));
    page.set(slot::STAGE, 2);
    idle()
}

/// BS-72's `b`: told to, it receives eight calls, then replies to each. Results: 0 to 7 the
/// numbers in the order received, 8 to 15 the units in their stamps; `slot::CURRENT` holds a
/// receive's refusal. Stage 1 when it received them all.
fn queue(page: Page) -> ! {
    let mut handles = [NO_HANDLE; CALLERS];
    wait_go(page, 1);
    for n in 0..CALLERS {
        let mut number = [PENDING; 1];
        match receive_numbers(1, &mut number, &mut []) {
            Ok(received) => {
                handles[n] = received.reply;
                page.set_result(n, number[0]);
                page.set_result(CALLERS + n, received.stamp.unit);
            }
            Err(refusal) => {
                page.set(slot::CURRENT, refusal as u64);
                idle()
            }
        }
    }
    page.set(slot::STAGE, 1);
    for handle in handles {
        let _ = reply_numbers(handle, &[]);
    }
    idle()
}

/// What BS-26's and BS-70's `b` does with a call.
mod keeps {
    /// Never receives.
    pub const UNRECEIVED: u64 = 0;
    /// Receives one call and keeps its reply handle.
    pub const RECEIVED: u64 = 1;
    /// Receives one call and, told to, writes its line and drops the reply handle.
    pub const DROPS: u64 = 2;
    /// Receives one call and, told to, writes its line and faults.
    pub const FAULTS: u64 = 3;
    /// Never receives and, told to, writes its line and drops its capability for the endpoint.
    pub const GIVES_UP: u64 = 4;
}

/// BS-26's and BS-70's `b`. Parameters: 0 whether the endpoint is its own, 1 one of `keeps`,
/// 2 the code of the line it writes before it drops the reply handle, faults, or drops its
/// capability for the endpoint.
/// Handles: 0 page, 2 the console, and 1 the endpoint with `receive`; or, the endpoint to be
/// its own, 1 an endpoint of `t`'s with `call` and 3 itself with `create`: it creates the
/// endpoint and passes it to `t` in a call, `slot::CURRENT` being 1 from just before that call.
/// Stages: 1 it has its endpoint, 2 it received the call, 3 it dropped the reply handle.
/// Results: 0 create-endpoint, 1 the call passing it to `t`, 2 the receive, 3 the number
/// received, 4 the unit in its stamp, 5 the drop, 6 that the read that was to fault returned.
/// It counts once it has done its part.
fn keeper(page: Page) -> ! {
    set_console(2);
    let mut endpoint = 1;
    if page.parameter(0) != 0 {
        let made = create_endpoint(3);
        page.set_result(0, status(&made));
        let Ok(made) = made else { idle() };
        endpoint = made;
        let mut answer = [0u64; 1];
        page.set(slot::CURRENT, 1);
        let passed = call_numbers(1, &[], &[made], &mut answer);
        page.set_result(1, status(&passed));
        if passed.is_err() {
            idle()
        }
    }
    page.set(slot::STAGE, 1);
    let what = page.parameter(1);
    if what == keeps::UNRECEIVED {
        spin(page)
    }
    if what == keeps::GIVES_UP {
        wait_go(page, 1);
        println!("calls: timing {} before: b drops the only capability with the right receive", page.parameter(2));
        let dropped = drop_capability(endpoint);
        page.set_result(5, status(&dropped));
        page.set(slot::STAGE, 3);
        spin(page)
    }
    let mut number = [PENDING; 1];
    let received = receive_numbers(endpoint, &mut number, &mut []);
    page.set_result(2, status(&received));
    let Ok(received) = received else { idle() };
    page.set_result(3, number[0]);
    page.set_result(4, received.stamp.unit);
    page.set(slot::STAGE, 2);
    if what == keeps::DROPS {
        wait_go(page, 1);
        println!("calls: timing {} before: b drops the reply handle", page.parameter(2));
        let dropped = drop_capability(received.reply);
        page.set_result(5, status(&dropped));
        page.set(slot::STAGE, 3);
    }
    if what == keeps::FAULTS {
        wait_go(page, 1);
        println!("calls: timing {} before: b faults", page.parameter(2));
        // SAFETY: the one instruction reads an address the unit has not mapped: it is to fault.
        unsafe {
            core::arch::asm!("mov rax, [rax]", inout("rax") FAULT_AT => _, options(nostack));
        }
        page.set_result(6, 1);
    }
    spin(page)
}

/// BS-27's `a`: calls numbered 1 to parameter 0, one after the other from its one thread.
/// Results: 0 how many calls were refused, 1 the first of them, 2 its status. It counts them.
fn numbers(page: Page) -> ! {
    let mut refused = 0u64;
    for n in 1..=page.parameter(0) {
        let mut answer = [0u64; 1];
        if let Err(refusal) = call_numbers(1, &[n], &[], &mut answer) {
            if refused == 0 {
                page.set_result(1, n);
                page.set_result(2, refusal as u64);
            }
            refused += 1;
        }
        page.set(slot::COUNT, n);
    }
    page.set_result(0, refused);
    page.set(slot::STAGE, 2);
    idle()
}

/// BS-27's `b`: receives parameter 0 calls. Results: 0 a receive's refusal, 1 how many calls
/// did not carry the number after the one before, 2 the first place where, counted from 1,
/// 3 the number received there. It counts them.
fn order(page: Page) -> ! {
    let mut wrong = 0u64;
    page.set_result(0, 0);
    for n in 1..=page.parameter(0) {
        let mut number = [PENDING; 1];
        match receive_numbers(1, &mut number, &mut []) {
            Ok(received) => {
                if number[0] != n || received.length != 8 {
                    if wrong == 0 {
                        page.set_result(2, n);
                        page.set_result(3, number[0]);
                    }
                    wrong += 1;
                }
                let _ = reply_numbers(received.reply, &[n]);
            }
            Err(refusal) => {
                page.set_result(0, refusal as u64);
                page.set_result(2, n);
                idle()
            }
        }
        page.set(slot::COUNT, n);
    }
    page.set_result(1, wrong);
    page.set(slot::STAGE, 2);
    idle()
}

// ---- t ---------------------------------------------------------------------------------------

fn test(own: UnitFacts) -> ! {
    set_console(first::CONSOLE);
    let mut t = T::new(own.id);
    clock(&t, CLOCK_AT_START);
    // Those in which `t` itself waits in `receive` come last: should a unit never call, the
    // lines of the others are written already.
    let scenarios: [(&str, fn(&mut T) -> Outcome); 15] = [
        ("BS-27", bs_27),
        ("BS-23", bs_23),
        ("BS-24", bs_24),
        ("BS-25 [4096, 8]", bs_25_whole),
        ("BS-25 [4097, 0]", bs_25_bytes),
        ("BS-25 [0, 9]", bs_25_capabilities),
        ("BS-73 [4096, 4097, 4096]", bs_73_limit),
        ("BS-73 [64, 65, 64]", bs_73_takes),
        ("BS-72", bs_72),
        ("BS-22", bs_22),
        ("BS-70 [b drops the reply handle]", bs_70_drops),
        ("BS-70 [b faults]", bs_70_faults),
        ("BS-71", bs_71),
        ("BS-70 [t ends b]", bs_70_ends),
        ("BS-26", bs_26),
    ];
    for (name, scenario) in scenarios {
        if name.starts_with("BS-70 [b drops") {
            clock(&t, CLOCK);
        }
        let outcome = scenario(&mut t);
        t.clean();
        match outcome {
            Ok(()) => println!("{name}: passed"),
            Err(why) => println!("{name}: FAILED: {why}"),
        }
    }
    clock(&t, CLOCK_AT_END);
    println!("calls: done");
    exit()
}

/// A pair of lines `t` writes 50 ms of its own processor time apart, so that no less than
/// 50 ms pass between them. The pairs with the codes `CLOCK` and `CLOCK_AT_END`, written just
/// before the scenarios the host times and after the last, show that the host does not read
/// time short. The pair with `CLOCK_AT_START` gates nothing: just after boot `t`'s processor
/// time runs ahead of the host's time, and the pair is there to show by how much. It does so
/// too just after units that did much were ended, so before a pair that gates `t` first runs
/// for another 50 ms.
fn clock(t: &T, code: u64) {
    if code != CLOCK_AT_START {
        let _ = t.wait(50 * MILLISECOND, || false);
    }
    println!("calls: timing {code} before: t runs for 50 ms of its own processor time, which reads {} ns", t.time().unwrap_or(PENDING));
    let ran = t.wait(50 * MILLISECOND, || false).is_ok();
    println!("calls: timing {code} returned");
    if !ran {
        println!("calls: t's processor time could not be read: the pair with the code {code} shows nothing");
    }
}

fn used(name: &str, handle: u64) -> Result<u64, Why> {
    match facts_of(handle) {
        Ok(facts) => Ok(facts.used_nanoseconds),
        Err(refusal) => fail!("t's read-unit on {name} was refused {}", refusal.name()),
    }
}

type Why = dromos_test_units::Why;

/// Waits until the unit is at `stage`, the one it is in while it waits in a call, and the
/// kernel says that a thread of it waits (`UnitFacts::waiting`): its processor time then.
fn waits(t: &T, name: &str, handle: u64, page: Page, stage: u64) -> Result<u64, Why> {
    t.started(&[(name, page)], stage)?;
    let waits = t.waiting(handle, || page.get(slot::STAGE) != stage)?;
    if page.get(slot::STAGE) != stage {
        fail!(
            "{name} does not wait in its call: it went on to stage {}, the call's status {}",
            page.get(slot::STAGE),
            status_name(page.result(0))
        );
    }
    if !waits {
        fail!("{name} does not wait in its call: at stage {stage} the kernel says that none of its threads waits in a call or a receive");
    }
    used(name, handle)
}

fn expect(what: &str, reported: u64, expected: u64) -> Outcome {
    if reported != expected {
        fail!("{what}: {}, not {}", status_name(reported), status_name(expected));
    }
    Ok(())
}

/// A unit that makes one call on `endpoint`: its handle, page and id.
fn make_caller(
    t: &mut T,
    name: &str,
    endpoint: u64,
    number: u64,
    code: u64,
    told: bool,
) -> Result<(u64, Page, u64), Why> {
    let (memory, page) = t.page(role::CALLER)?;
    page.set(slot::PARAMETER, number);
    page.set(slot::PARAMETER + 1, code);
    page.set(slot::PARAMETER + 2, told as u64);
    let handle = t.unit(
        name,
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory, rights: PAGE_RIGHTS },
            Pass { handle: endpoint, rights: right::CALL },
            Pass { handle: first::CONSOLE, rights: right::WRITE },
        ],
    )?;
    let id = need!("t's read-unit on a unit it created", facts_of(handle)).id;
    Ok((handle, page, id))
}

/// What a caller got: its call accepted, and the reply one number in 8 bytes with no
/// capability, nothing written after it, from the unit with the id `from`.
fn got(name: &str, page: Page, number: u64, from: u64) -> Outcome {
    expect(&alloc_name(name, "'s call"), page.result(0), 0)?;
    if page.result(1) != 8 || page.result(2) != number || page.result(3) != PENDING || page.result(4) != 0 {
        fail!(
            "{name} receives {} in a reply of {} bytes and {} capabilities, the number after it {:#x}; it was to receive {number} alone in 8 bytes",
            page.result(2),
            page.result(1),
            page.result(4),
            page.result(3)
        );
    }
    if page.result(5) != from {
        fail!("the stamp of the reply {name} received carries unit {}, and b is unit {from}", page.result(5));
    }
    Ok(())
}

/// `name` followed by `rest`, in one of two places kept for it.
fn alloc_name(name: &str, rest: &str) -> Named {
    let mut named = Named { bytes: [0; 48], used: 0 };
    for &byte in name.as_bytes().iter().chain(rest.as_bytes()) {
        if named.used < named.bytes.len() {
            named.bytes[named.used] = byte;
            named.used += 1;
        }
    }
    named
}

struct Named {
    bytes: [u8; 48],
    used: usize,
}

impl core::ops::Deref for Named {
    type Target = str;
    fn deref(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.used]).unwrap_or("?")
    }
}

/// BS-23. `a` calls first and `c` once `a` waits; then `b` receives both.
fn bs_23(t: &mut T) -> Outcome {
    let endpoint = t.endpoint()?;
    let (memory_b, page_b) = t.page(role::DOUBLER)?;
    page_b.set(slot::PARAMETER, 5);
    page_b.set(slot::PARAMETER + 1, 2);
    let b = t.unit(
        "b",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }],
    )?;
    let id_b = need!("t's read-unit on b", facts_of(b)).id;
    let (a, page_a, id_a) = make_caller(t, "a", endpoint, 3, 0, false)?;
    waits(t, "a", a, page_a, 2)?;
    let (c, page_c, id_c) = make_caller(t, "c", endpoint, 5, 0, false)?;
    waits(t, "c", c, page_c, 2)?;

    page_b.set(slot::GO, 1);
    t.started(&[("b, to receive both calls,", page_b)], 1)?;
    expect("b's receive", page_b.result(0), 0)?;
    let received = [(page_b.result(4), page_b.result(5)), (page_b.result(6), page_b.result(7))];
    if !(received.contains(&(3, id_a)) && received.contains(&(5, id_c))) {
        fail!(
            "b received {} stamped unit {} and {} stamped unit {}; a, unit {id_a}, called with 3 and c, unit {id_c}, with 5",
            received[0].0,
            received[0].1,
            received[1].0,
            received[1].1
        );
    }

    // a does not run: its thread stays where it called, and its processor time stands still,
    // while b holds both calls, while b replies to c, and after c has its reply.
    let rests_at = used("a", a)?;
    let at_rest = |t: &T, when: &str| -> Outcome {
        let now = used("a", a)?;
        if page_a.get(slot::STAGE) != 2 || now != rests_at {
            fail!(
                "a ran between its call and its reply, {when}: its processor time went from {rests_at} ns to {now} ns, and it {}",
                if page_a.get(slot::STAGE) == 2 { "has not returned from its call" } else { "returned from its call" }
            );
        }
        let _ = t;
        Ok(())
    };
    t.wait(WATCHED, || false)?;
    at_rest(t, "while b held both calls")?;
    page_b.set(slot::GO, 2);
    t.started(&[("b, to reply to c,", page_b), ("c, to receive its reply,", page_c)], 2)?;
    t.started(&[("c, to receive its reply,", page_c)], 3)?;
    expect("b's reply to c", page_b.result(1), 0)?;
    at_rest(t, "when c had its reply")?;
    t.wait(WATCHED, || false)?;
    at_rest(t, "after c had its reply")?;
    got("c", page_c, 10, id_b)?;

    page_b.set(slot::GO, 3);
    t.started(&[("b, to reply to a,", page_b), ("a, to receive its reply,", page_a)], 3)?;
    expect("b's reply to a", page_b.result(2), 0)?;
    got("a", page_a, 6, id_b)?;
    // What stood still must be able to move: a counts now.
    let moved = t.wait(START_WAIT, || matches!(facts_of(a), Ok(facts) if facts.used_nanoseconds != rests_at))?;
    if !moved {
        fail!("a's processor time stays at {rests_at} ns while a counts: that it stood still showed nothing");
    }
    println!("calls: BS-23: a's processor time stood at {rests_at} ns from b's receiving to a's reply, and moved after");
    Ok(())
}

/// BS-72. Eight units call one after the other, each once the one before waits in its call;
/// then `b` receives. The endpoint is `t`'s, `b` holding `receive`.
fn bs_72(t: &mut T) -> Outcome {
    let endpoint = t.endpoint()?;
    let (memory_b, page_b) = t.page(role::QUEUE)?;
    t.unit(
        "b",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }],
    )?;
    let mut ids = [0u64; CALLERS];
    for n in 0..CALLERS {
        let (handle, page, id) = make_caller(t, "a caller", endpoint, n as u64 + 1, 0, false)?;
        waits(t, "a caller", handle, page, 2)?;
        ids[n] = id;
    }
    page_b.set(slot::GO, 1);
    t.started(&[("b, to receive the eight calls,", page_b)], 1)?;
    for n in 0..CALLERS {
        if page_b.result(n) != n as u64 + 1 || page_b.result(CALLERS + n) != ids[n] {
            fail!(
                "eight units called in the order 1 to 8, each once the one before waited; b received {} {} {} {} {} {} {} {}; the call in place {} is stamped unit {}, and the unit that called in that place is {}",
                page_b.result(0),
                page_b.result(1),
                page_b.result(2),
                page_b.result(3),
                page_b.result(4),
                page_b.result(5),
                page_b.result(6),
                page_b.result(7),
                n + 1,
                page_b.result(CALLERS + n),
                ids[n]
            );
        }
    }
    Ok(())
}

/// BS-24.
fn bs_24(t: &mut T) -> Outcome {
    let endpoint = t.endpoint()?;
    let (memory_b, page_b) = t.page(role::AGAIN)?;
    let (memory_a, page_a) = t.page(role::TWICE)?;
    t.unit(
        "b",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }],
    )?;
    let a = t.unit(
        "a",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_a, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::CALL }],
    )?;
    let no_capability = Refusal::NoCapability as u64;
    t.started(&[("b", page_b), ("a", page_a)], 1)?;
    expect("b's reply to a's first call", page_b.result(0), 0)?;
    expect("b's second reply on the same reply handle, made at once", page_b.result(1), no_capability)?;
    expect("a's first call", page_a.result(0), 0)?;
    if page_a.result(1) != 8 || page_a.result(2) != FIRST_REPLY {
        fail!(
            "a's first call returned {:#x} in {} bytes, and b replied {FIRST_REPLY:#x} in 8",
            page_a.result(2),
            page_a.result(1)
        );
    }

    // a waits in its next call, which b has not received: b replies again.
    waits(t, "a, in its next call,", a, page_a, 1)?;
    page_b.set(slot::GO, 1);
    t.started(&[("b", page_b)], 2)?;
    expect(
        "b's second reply on the same reply handle, made while a waits in its next call",
        page_b.result(3),
        no_capability,
    )?;
    expect("b's receive of a's next call", page_b.result(4), 0)?;
    if page_b.result(8) != NOT_DONE {
        expect(
            "b's second reply on the same reply handle, made once it received a's next call",
            page_b.result(8),
            no_capability,
        )?;
    }
    if !t.waiting(a, || page_a.get(slot::STAGE) != 1)? || page_a.get(slot::STAGE) != 1 {
        fail!(
            "a's next call returned before b replied to it: {} with {:#x} in {} bytes",
            status_name(page_a.result(3)),
            page_a.result(5),
            page_a.result(4)
        );
    }
    page_b.set(slot::GO, 2);
    t.started(&[("b", page_b)], 3)?;
    t.started(&[("a", page_a)], 2)?;
    expect("b's reply to a's next call", page_b.result(7), 0)?;
    expect("a's next call", page_a.result(3), 0)?;
    if page_a.result(4) != 8 || page_a.result(5) != SECOND_REPLY || page_a.result(6) != PENDING || page_a.result(7) != 0 {
        fail!(
            "a's next call returned {:#x} in {} bytes with {} capabilities, the number after it {:#x}; that call's reply is {SECOND_REPLY:#x} alone in 8 bytes, and what b tried to reply again is {STALE_REPLY:#x}",
            page_a.result(5),
            page_a.result(4),
            page_a.result(7),
            page_a.result(6)
        );
    }
    Ok(())
}

fn fresh_seed(t: &T, what: &str) -> Result<u64, Why> {
    let seed = t.time()? | 1;
    println!("calls: {what} seed {seed}");
    Ok(seed)
}

/// Follows a unit that counts what it does until it is at stage 2, giving up once `t` has
/// run `STALL` with the count unchanged: whether it came to stage 2.
fn follow(t: &T, page: Page) -> Result<bool, Why> {
    loop {
        let before = page.get(slot::COUNT);
        let moved = t.wait(STALL, || page.get(slot::STAGE) >= 2 || page.get(slot::COUNT) != before)?;
        if page.get(slot::STAGE) >= 2 {
            return Ok(true);
        }
        if !moved {
            return Ok(false);
        }
    }
}

/// BS-22.
fn bs_22(t: &mut T) -> Outcome {
    let seed = fresh_seed(t, "BS-22")?;
    let endpoint = t.endpoint()?;
    let (memory_b, page_b) = t.page(role::CHECKER)?;
    let (memory_a, page_a) = t.page(role::SENDER)?;
    for page in [page_a, page_b] {
        page.set(slot::PARAMETER, seed);
        page.set(slot::PARAMETER + 1, MESSAGES);
    }
    t.unit(
        "b",
        QUOTA,
        WORK_SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }],
    )?;
    t.unit(
        "a",
        QUOTA,
        WORK_SHARE,
        &[Pass { handle: memory_a, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::CALL }],
    )?;
    let done = follow(t, page_b)? && follow(t, page_a)?;
    if page_b.result(0) != 0 && page_b.result(0) != PENDING {
        fail!("b's receive of message {} was refused {}", page_b.result(2), status_name(page_b.result(0)));
    }
    if !done {
        fail!(
            "a made {} of {MESSAGES} calls and b received {} when neither went on for {} s of t's running; a's first refused call: {} ({})",
            page_a.get(slot::COUNT),
            page_b.get(slot::COUNT),
            STALL / SECOND,
            page_a.result(1),
            status_name(page_a.result(2))
        );
    }
    if page_a.result(0) != 0 {
        fail!(
            "{} of a's {MESSAGES} calls were refused; the first, call {}, {}",
            page_a.result(0),
            page_a.result(1),
            status_name(page_a.result(2))
        );
    }
    if page_b.result(1) != 0 {
        let offset = page_b.result(5);
        if page_b.result(3) != page_b.result(4) {
            fail!(
                "{} of {MESSAGES} messages b received were not the one a sent; the first, message {}: a sent {} bytes and b received {}",
                page_b.result(1),
                page_b.result(2),
                page_b.result(3),
                page_b.result(4)
            );
        }
        if offset != PENDING {
            fail!(
                "{} of {MESSAGES} messages b received were not the one a sent; the first, message {} of {} bytes: at offset {offset} a sent {:#04x} and b received {:#04x}",
                page_b.result(1),
                page_b.result(2),
                page_b.result(3),
                page_b.result(6),
                page_b.result(7)
            );
        }
        fail!(
            "{} of {MESSAGES} messages b received were not the one a sent; the first, message {} of {} bytes: {} bytes outside the message were written in what b received into, and it came with {} capabilities",
            page_b.result(1),
            page_b.result(2),
            page_b.result(3),
            page_b.result(8),
            page_b.result(9)
        );
    }
    if page_b.get(slot::COUNT) != MESSAGES {
        fail!("b received {} messages, not {MESSAGES}", page_b.get(slot::COUNT));
    }
    if page_a.result(3) != 0 {
        fail!("{} of the replies a received were not its call's number in 8 bytes", page_a.result(3));
    }
    let edges = [page_b.result(10), page_b.result(11), page_b.result(12), page_b.result(13)];
    let crossed = [page_b.result(14), page_b.result(15)];
    println!(
        "calls: BS-22: of {MESSAGES} messages {} had 0 bytes, {} 1, {} 4095 and {} 4096; {} lay in two pages where a sent them from and {} where b received them",
        edges[0], edges[1], edges[2], edges[3], crossed[0], crossed[1]
    );
    if edges.contains(&0) || crossed.contains(&0) {
        fail!(
            "the seed gave no message of one of the lengths 0, 1, 4095 and 4096 ({} {} {} {}), or none that lay in two pages ({} sent, {} received)",
            edges[0],
            edges[1],
            edges[2],
            edges[3],
            crossed[0],
            crossed[1]
        );
    }
    Ok(())
}

fn bs_25_whole(t: &mut T) -> Outcome {
    bs_25(t, MOST_BYTES as u64, MOST_CAPABILITIES, true)
}

fn bs_25_bytes(t: &mut T) -> Outcome {
    bs_25(t, MOST_BYTES as u64 + 1, 0, false)
}

fn bs_25_capabilities(t: &mut T) -> Outcome {
    bs_25(t, 0, MOST_CAPABILITIES + 1, false)
}

/// BS-25, one row. `a` holds nine memory objects to pass, each holding its own number.
fn bs_25(t: &mut T, bytes: u64, capabilities: u64, whole: bool) -> Outcome {
    let seed = t.time()? | 1;
    let endpoint = t.endpoint()?;
    let (memory_b, page_b) = t.page(role::SINK)?;
    let (memory_a, page_a) = t.page(role::SIZED)?;
    for page in [page_a, page_b] {
        page.set(slot::PARAMETER, bytes);
        page.set(slot::PARAMETER + 1, capabilities);
        page.set(slot::PARAMETER + 2, seed);
    }
    let mut pass = [Pass { handle: memory_a, rights: PAGE_RIGHTS }; 11];
    pass[1] = Pass { handle: endpoint, rights: right::CALL };
    for n in 0..9 {
        let (memory, address) = t.memory(1)?;
        Page(address).set(0, MARK + n as u64);
        pass[2 + n] = Pass { handle: memory, rights: right::READ | right::MAP };
    }
    t.unit(
        "b",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }],
    )?;
    t.started(&[("b, about to receive,", page_b)], 1)?;
    t.unit("a", QUOTA, SHARE, &pass)?;
    let done = t.wait(START_WAIT, || page_a.get(slot::STAGE) >= 2 && page_b.get(slot::STAGE) >= 2)?;

    let called = page_a.result(0);
    let (length, count, number) = (page_b.result(2), page_b.result(3), page_b.result(4));
    if page_b.result(1) != 0 && page_b.result(1) != PENDING {
        fail!("b's receive, taking up to {SINK_BYTES} bytes and {SINK_CAPABILITIES} capabilities, was refused {}", status_name(page_b.result(1)));
    }
    if whole {
        if called != 0 {
            fail!("a's call with {bytes} bytes and {capabilities} capabilities: {}", status_name(called));
        }
        if !done {
            fail!("a's call returned, and b did not come to the end of its receiving: its receive {}", status_name(page_b.result(1)));
        }
        if length != bytes || count != capabilities {
            fail!("a sent {bytes} bytes and {capabilities} capabilities, and b received {length} bytes and {count} capabilities");
        }
        if page_b.result(7) != 0 || page_b.result(5) != 0 || page_b.result(6) != 0 {
            fail!(
                "of the {bytes} bytes b received {} differ from those a sent; {} bytes outside the message and {} places for a handle beyond the {count} received were written",
                page_b.result(7),
                page_b.result(5),
                page_b.result(6)
            );
        }
        if page_b.result(8) != capabilities {
            fail!(
                "of the {capabilities} capabilities b received, {} map and read as the memory object a sent in that place",
                page_b.result(8)
            );
        }
        expect("b's reply", page_b.result(9), 0)?;
        if page_a.result(1) != 0 {
            fail!("a's call returned a reply of {} bytes, and b replied with none", page_a.result(1));
        }
        return Ok(());
    }
    // Refused, and b receives nothing: the first call b receives is the small one a made after.
    if called != Refusal::TooLarge as u64 {
        if called == 0 {
            fail!(
                "a's call with {bytes} bytes and {capabilities} capabilities was accepted; b received {length} bytes and {count} capabilities"
            );
        }
        fail!("a's call with {bytes} bytes and {capabilities} capabilities: {}, not too-large", status_name(called));
    }
    if !done {
        fail!(
            "after a's call was refused, its small call ({}) and b's receive ({}) did not both come to an end",
            status_name(page_a.result(2)),
            status_name(page_b.result(1))
        );
    }
    if length != 8 || count != 0 || number != MARKER {
        fail!(
            "a's call was refused too-large, and b received something of it: the first message b received has {length} bytes and {count} capabilities and starts {number:#x}; the call a made after the refusal has 8 bytes, none, and is {MARKER:#x}"
        );
    }
    if page_b.result(5) != 0 || page_b.result(6) != 0 {
        fail!(
            "a's call was refused too-large, and b received something of it: {} bytes outside the 8 of a's later call and {} places for a handle were written",
            page_b.result(5),
            page_b.result(6)
        );
    }
    if page_b.result(10) != page_b.result(0) {
        fail!(
            "a's call was refused too-large, and b received something of it: {} slots of b's capability table were free before and {} after",
            page_b.result(0),
            page_b.result(10)
        );
    }
    expect("a's small call after the refusal", page_a.result(2), 0)
}

fn bs_73_limit(t: &mut T) -> Outcome {
    bs_73(t, MOST_BYTES as u64, MOST_BYTES as u64 + 1, MOST_BYTES as u64, true)
}

fn bs_73_takes(t: &mut T) -> Outcome {
    bs_73(t, 64, 65, 64, false)
}

/// BS-73, one row. In the row of FS-25's limit capabilities are tried too, beyond the
/// scenario's wording: a reply with nine is refused, and the reply that fits carries eight.
fn bs_73(t: &mut T, takes: u64, bytes: u64, then: u64, with: bool) -> Outcome {
    let seed = t.time()? | 1;
    let endpoint = t.endpoint()?;
    let (memory_b, page_b) = t.page(role::REPLIES)?;
    let (memory_a, page_a) = t.page(role::TAKES)?;
    for (n, value) in [seed, takes, then].into_iter().enumerate() {
        page_a.set(slot::PARAMETER + n, value);
    }
    for (n, value) in [seed, bytes, then, with as u64].into_iter().enumerate() {
        page_b.set(slot::PARAMETER + n, value);
    }
    let mut pass = [Pass { handle: memory_b, rights: PAGE_RIGHTS }; 11];
    pass[1] = Pass { handle: endpoint, rights: right::RECEIVE };
    for n in 0..9 {
        let (memory, address) = t.memory(1)?;
        Page(address).set(0, MARK + n as u64);
        pass[2 + n] = Pass { handle: memory, rights: right::READ | right::MAP };
    }
    t.unit("b", QUOTA, SHARE, &pass)?;
    let a = t.unit(
        "a",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_a, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::CALL }],
    )?;
    t.started(&[("b", page_b)], 1)?;
    let too_large = Refusal::TooLarge as u64;
    let capabilities = if with { MOST_CAPABILITIES } else { 0 };
    expect("b's receive", page_b.result(0), 0)?;
    if page_b.result(1) != too_large {
        fail!(
            "b's reply with {bytes} bytes to a, who takes {takes}: {}, not too-large; a's call: {}, with a reply of {:#x} bytes",
            status_name(page_b.result(1)),
            status_name(page_a.result(0)),
            page_a.result(1)
        );
    }
    if with {
        expect("b's reply with 9 capabilities", page_b.result(2), too_large)?;
    }
    waits(t, "a, after the reply that was refused,", a, page_a, 2)?;
    page_b.set(slot::GO, 1);
    t.started(&[("b", page_b)], 2)?;
    expect(&alloc_name("b's reply that fits", ", on the same reply handle"), page_b.result(3), 0)?;
    t.started(&[("a", page_a)], 3)?;
    expect("a's call", page_a.result(0), 0)?;
    if page_a.result(1) != then || page_a.result(2) != capabilities {
        fail!(
            "b replied with {then} bytes and {capabilities} capabilities, and a received {} bytes and {} capabilities",
            page_a.result(1),
            page_a.result(2)
        );
    }
    if page_a.result(3) != 0 || page_a.result(4) != capabilities || page_a.result(5) != 0 {
        fail!(
            "of the reply a received {} bytes differ from those b sent, {} of its {capabilities} capabilities map and read as the memory object sent in that place, and {} bytes outside it were written",
            page_a.result(3),
            page_a.result(4),
            page_a.result(5)
        );
    }
    Ok(())
}

/// `b` for BS-26 and BS-70, and the endpoint `a` calls: `t`'s own, or one `b` created and
/// passed to `t`. `t` receives that call only once `b` is about to make it.
fn make_keeper(
    t: &mut T,
    own: bool,
    what: u64,
    code: u64,
    faults: Option<&Faults>,
) -> Result<(u64, Page, u64), Why> {
    let (memory, page) = t.page(role::KEEPER)?;
    page.set(slot::PARAMETER, own as u64);
    page.set(slot::PARAMETER + 1, what);
    page.set(slot::PARAMETER + 2, code);
    let ours = t.endpoint()?;
    let pass = [
        Pass { handle: memory, rights: PAGE_RIGHTS },
        Pass { handle: ours, rights: if own { right::CALL } else { right::RECEIVE } },
        Pass { handle: first::CONSOLE, rights: right::WRITE },
        Pass { handle: ITSELF, rights: right::CREATE },
    ];
    let b = match faults {
        Some(faults) => t.unit_faulting("b", QUOTA, SHARE, faults, &pass)?.0,
        None => t.unit("b", QUOTA, SHARE, &pass)?,
    };
    if !own {
        t.started(&[("b", page)], 1)?;
        return Ok((b, page, ours));
    }
    // b waits in the call that passes its endpoint, as the kernel says.
    let about = t.wait(START_WAIT, || page.get(slot::CURRENT) == 1)? && t.waiting(b, || page.result(1) != PENDING)?;
    if !about || page.result(1) != PENDING {
        fail!(
            "b did not come to pass t its endpoint: create-endpoint {}, the call passing it {}",
            status_name(page.result(0)),
            status_name(page.result(1))
        );
    }
    let mut taken = [NO_HANDLE; 1];
    let received = need!("t's receive of b's endpoint", receive_numbers(ours, &mut [], &mut taken));
    let _ = reply_numbers(received.reply, &[]);
    if received.capability_count != 1 || taken[0] == NO_HANDLE {
        fail!("b's call passing its endpoint to t arrived with {} capabilities", received.capability_count);
    }
    t.keep(taken[0]);
    t.started(&[("b", page)], 1)?;
    Ok((b, page, taken[0]))
}

/// `b` received the call of `a`, whose id is `id`, and `a` still waits in it.
fn received(t: &T, page_b: Page, a: u64, page_a: Page, id: u64) -> Outcome {
    t.started(&[("b, to receive a's call,", page_b)], 2)?;
    if page_b.result(3) != 70 || page_b.result(4) != id {
        fail!(
            "b received a call with the number {} stamped unit {}; a, unit {id}, called with 70",
            page_b.result(3),
            page_b.result(4)
        );
    }
    waits(t, "a", a, page_a, 2)?;
    Ok(())
}

/// The caller's call came back, with `ended`.
fn returned_ended(t: &T, name: &str, page: Page, after: &str) -> Outcome {
    if !t.wait(START_WAIT, || page.get(slot::STAGE) >= 3)? {
        fail!("{name}'s call had not returned when t had run {} ms after {after}", START_WAIT / MILLISECOND);
    }
    if page.result(0) != Refusal::Ended as u64 {
        fail!(
            "after {after} {name}'s call returned {}, not ended; the reply's length reads {:#x}",
            status_name(page.result(0)),
            page.result(1)
        );
    }
    Ok(())
}

/// BS-26. The endpoint is `b`'s own: `b` created it.
fn bs_26(t: &mut T) -> Outcome {
    let (b, page_b, endpoint) = make_keeper(t, true, keeps::UNRECEIVED, 0, None)?;
    let (a, page_a, _) = make_caller(t, "a", endpoint, 26, timing::WAITING, false)?;
    let (_, page_c, _) = make_caller(t, "c", endpoint, 27, timing::NEW, true)?;
    t.started(&[("c", page_c)], 1)?;
    waits(t, "a", a, page_a, 2)?;
    t.counting(&[("b", page_b)])?;

    println!("calls: timing {} before: t ends b, a waiting in a call b has not received", timing::WAITING);
    let ended = end(b);
    if let Err(refusal) = ended {
        fail!("t's end of b was refused {}", refusal.name());
    }
    returned_ended(t, "a", page_a, "t ended b")?;
    println!("calls: timing {} before: c calls the endpoint of b, which has ended", timing::NEW);
    page_c.set(slot::GO, 1);
    returned_ended(t, "c", page_c, "t ended b and told c to call")
}

/// BS-70, "t ends b": once with an endpoint of `t`'s, which outlives `b`, so that only the
/// reply handle is gone; and once with `b`'s own.
fn bs_70_ends(t: &mut T) -> Outcome {
    for (own, code, whose) in [(false, timing::ENDED_OTHERS, "t's"), (true, timing::ENDED_OWN, "b's own")] {
        let (b, page_b, endpoint) = make_keeper(t, own, keeps::RECEIVED, 0, None)?;
        let (a, page_a, id_a) = make_caller(t, "a", endpoint, 70, code, false)?;
        received(t, page_b, a, page_a, id_a)?;
        println!("calls: timing {code} before: t ends b, which received a's call on an endpoint that is {whose}");
        if let Err(refusal) = end(b) {
            fail!("t's end of b was refused {}", refusal.name());
        }
        if let Err(mut why) = returned_ended(t, "a", page_a, "t ended b") {
            use core::fmt::Write as _;
            let _ = write!(why, " (the endpoint is {whose})");
            return Err(why);
        }
        t.clean();
    }
    Ok(())
}

/// BS-70, "b drops the reply handle". The endpoint is `t`'s; `b` runs on.
fn bs_70_drops(t: &mut T) -> Outcome {
    let (_, page_b, endpoint) = make_keeper(t, false, keeps::DROPS, timing::DROPPED, None)?;
    let (a, page_a, id_a) = make_caller(t, "a", endpoint, 70, timing::DROPPED, false)?;
    received(t, page_b, a, page_a, id_a)?;
    page_b.set(slot::GO, 1);
    t.started(&[("b, to drop the reply handle,", page_b)], 3)?;
    expect("b's drop of the reply handle", page_b.result(5), 0)?;
    returned_ended(t, "a", page_a, "b dropped the reply handle")?;
    t.counting(&[("b, after it dropped the reply handle,", page_b)])
}

/// BS-70, "b faults". The endpoint is `t`'s. `b` is created with an endpoint for its faults,
/// so that it faults and is not ended: its fault message must come, and it must read faulted.
fn bs_70_faults(t: &mut T) -> Outcome {
    let faults = t.faults()?;
    let (b, page_b, endpoint) = make_keeper(t, false, keeps::FAULTS, timing::FAULTED, Some(&faults))?;
    let id_b = need!("t's read-unit on b", facts_of(b)).id;
    let (a, page_a, id_a) = make_caller(t, "a", endpoint, 70, timing::FAULTED, false)?;
    received(t, page_b, a, page_a, id_a)?;
    page_b.set(slot::GO, 1);
    match t.fault_of("b", &faults, b, || page_b.result(6) != PENDING)? {
        Some(arrived) => arrived.expect("b", id_b, fault::MEMORY, FAULT_AT)?,
        None => fail!(
            "b did not fault: no fault message came{}",
            if page_b.result(6) != PENDING { ", and its read of an address it has not mapped returned" } else { "" }
        ),
    }
    returned_ended(t, "a", page_a, "b faulted")?;
    match facts_of(b) {
        Ok(facts) if facts.state == unit::abi::state::FAULTED => Ok(()),
        Ok(facts) => fail!("when a's call had returned b read in state {}, not faulted", facts.state),
        Err(refusal) => fail!("when a's call had returned t's read-unit on b was refused {}: b was ended, not left faulted", refusal.name()),
    }
}

/// BS-71. `t` creates the endpoint, derives a capability with `call` alone for `a` and `c`,
/// passes `b` one with `receive` alone, and drops its own: `b`'s is then the only one with
/// `receive`. `b` never receives; told to, it drops it.
fn bs_71(t: &mut T) -> Outcome {
    let endpoint = need!("create-endpoint", create_endpoint(first::SELF));
    t.keep(endpoint);
    let to_call = need!("t's derive of a capability with call alone", derive(endpoint, right::CALL));
    t.keep(to_call);
    let (memory, page_b) = t.page(role::KEEPER)?;
    page_b.set(slot::PARAMETER + 1, keeps::GIVES_UP);
    page_b.set(slot::PARAMETER + 2, timing::GONE);
    t.unit(
        "b",
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory, rights: PAGE_RIGHTS },
            Pass { handle: endpoint, rights: right::RECEIVE },
            Pass { handle: first::CONSOLE, rights: right::WRITE },
        ],
    )?;
    need!("t's drop of its own capability for the endpoint", drop_capability(endpoint));
    let (a, page_a, _) = make_caller(t, "a", to_call, 71, timing::GONE, false)?;
    let (_, page_c, _) = make_caller(t, "c", to_call, 72, timing::GONE_NEW, true)?;
    t.started(&[("b", page_b), ("c", page_c)], 1)?;
    waits(t, "a", a, page_a, 2)?;
    page_b.set(slot::GO, 1);
    t.started(&[("b, to drop its capability for the endpoint,", page_b)], 3)?;
    expect("b's drop of its capability for the endpoint", page_b.result(5), 0)?;
    returned_ended(t, "a", page_a, "b dropped the only capability with the right receive")?;
    println!("calls: timing {} before: c calls the endpoint no one can receive from", timing::GONE_NEW);
    page_c.set(slot::GO, 1);
    returned_ended(t, "c", page_c, "b dropped the only capability with the right receive and t told c to call")?;
    t.counting(&[("b, after it dropped its capability,", page_b)])
}

/// BS-27.
fn bs_27(t: &mut T) -> Outcome {
    let endpoint = t.endpoint()?;
    let (memory_b, page_b) = t.page(role::ORDER)?;
    let (memory_a, page_a) = t.page(role::NUMBERS)?;
    page_a.set(slot::PARAMETER, NUMBERED);
    page_b.set(slot::PARAMETER, NUMBERED);
    t.unit(
        "b",
        QUOTA,
        WORK_SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }],
    )?;
    t.unit(
        "a",
        QUOTA,
        WORK_SHARE,
        &[Pass { handle: memory_a, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::CALL }],
    )?;
    let done = follow(t, page_b)? && follow(t, page_a)?;
    if page_b.result(0) != 0 && page_b.result(0) != PENDING {
        fail!("b's receive of call {} was refused {}", page_b.result(2), status_name(page_b.result(0)));
    }
    if !done {
        fail!(
            "a made {} of {NUMBERED} calls and b received {} when neither went on for {} s of t's running",
            page_a.get(slot::COUNT),
            page_b.get(slot::COUNT),
            STALL / SECOND
        );
    }
    if page_a.result(0) != 0 {
        fail!(
            "{} of a's {NUMBERED} calls were refused; the first, call {}, {}",
            page_a.result(0),
            page_a.result(1),
            status_name(page_a.result(2))
        );
    }
    if page_b.result(1) != 0 {
        fail!(
            "{} of the {NUMBERED} calls b received did not carry the number after the one before; the first: b's call {} carried {}",
            page_b.result(1),
            page_b.result(2),
            page_b.result(3)
        );
    }
    Ok(())
}
