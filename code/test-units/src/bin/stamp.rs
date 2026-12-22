//! The test unit of area 1.6, "The stamp: lineage and labels": BS-37 to BS-45, BS-49, BS-75 and
//! BS-76 of specs/BEHAVIOUR-SPECS.md.
//!
//! Booted as the first unit it is `t`: it runs each scenario and writes one console line for
//! it, `BS-n: passed` or `BS-n: FAILED: <what was observed>`; BS-40, BS-44 and BS-45, outlines,
//! have a line for each row, `BS-n [<row>]: ...`. Then `stamp: done`.
//!
//! The units a scenario names are created from this same image and learn what they are to do
//! from the page passed as handle 0 (dromos_test_units). Most of them are told step by step:
//! `t` writes a list of steps into the page (`Script`), the unit does them in order and writes
//! beside each all it observed, and `t` judges that (`script`, below).
//!
//! `t` has no label and must keep none: it receives no message from a unit that has one.
//!
//! "Receives nothing" (BS-41, BS-75, BS-45, BS-49) is observed as in area 1.4: the receiver
//! waits in `receive`, the message is refused, and a unit without labels then calls the same
//! endpoint. The first message the receiver receives must be that later call, whole and alone;
//! as many slots of its capability table must be free after as before, so that it holds no
//! capability and no reply handle it had not; and it must hold no label it had not.

#![no_std]
#![no_main]

use core::fmt;
use dromos_test_units::{
    Outcome, PAGE_RIGHTS, PENDING, Page, ROLE_KNOCK, ROLE_PAGE, SECOND, START_WAIT, Seeded, T, buffer, facts_of, fail,
    knock, message, need, reply_numbers, slot, status, status_name,
};
use unit::abi::{
    Call, CreateUnit, ITSELF, LABELS_MOST, Message, NO_HANDLE, PAGE, Pass, Receive, Refusal, Stamp, UnitFacts, call,
    first, right, seam,
};
use unit::{
    asking, create_declassify, create_unit, declassify, derive, drop_capability, end, exit, map, println, raw,
    receive, reply, revoke, set_console, start_thread, unmap, yield_now,
};

type Why = dromos_test_units::Why;

// ---- What a run can change -------------------------------------------------------------------

/// BS-37: how many calls. Fixed by the scenario.
const CALLS: u64 = 10_000;
/// BS-38: how many messages are b's stamp. Fixed by the scenario.
const MESSAGES: u64 = 1_000;
/// BS-39: how many units. Fixed by the scenario.
const UNITS: usize = 100_000;

/// The lineage identities the scenarios name.
const A_LINEAGE: &[u8] = b"job-1/n1/1";
const B_LINEAGE: &[u8] = b"job-2/n4/2";
const NAMED: &[u8] = b"job-9/n9/9";

const MILLISECOND: u64 = 1_000_000;
/// BS-37, BS-38: how long `t` runs with nothing further done before it gives up.
const STALL: u64 = 5 * SECOND;

const QUOTA: u64 = 4 * 1024 * 1024;
const SHARE: u64 = 10;
/// BS-37: the share of the two units that do its work.
const WORK_SHARE: u64 = 40;
/// What a unit created by a created unit gets of its creator's quota and share.
const CHILD_QUOTA: u64 = 1024 * 1024;
const CHILD_SHARE: u64 = 2;

/// What a word holds that no delivery wrote.
const UNWRITTEN: u64 = 0xEEEE_EEEE_EEEE_EEEE;
/// What every byte of a stamp's lineage identity holds before the kernel writes the stamp:
/// the bytes after the identity are to be zeros (abi::Stamp), and so must be written.
const UNZEROED: u8 = 0xEE;
/// The number of the call made after a refused message, so that the receiver's receive returns.
const MARKER: u64 = 0x4D41_524B;
/// What every word of a reply holds.
const REPLIED: u64 = 0x5245_504C;
/// A handle no unit here holds.
const EMPTY: u64 = 900;
/// The address a unit reads to fault: it has not mapped it.
const FAULT_AT: u64 = 0x10;
/// The size of a stamp, as a message's bytes (BS-38).
const STAMP_BYTES: usize = size_of::<Stamp>();

mod role {
    /// Does the steps `t` wrote into its page.
    pub const SCRIPT: u64 = 1;
    /// BS-37: `a` or `b`, calling the other and receiving from it in seeded order.
    pub const PAIR: u64 = 2;
    /// BS-38: `a`, which tries to pass for `b`.
    pub const STAMPLESS: u64 = 3;
    /// BS-38: `b`, which checks the stamp of every call it receives.
    pub const CHECKER: u64 = 4;
    /// BS-38: the unit that calls `a` in a loop and checks the stamp of every reply.
    pub const LOOPER: u64 = 5;
    /// BS-39: does nothing.
    pub const IDLE: u64 = 6;
    /// BS-76: `a`, whose first thread calls while its second receives.
    pub const TWO_THREADS: u64 = 7;
}

#[unsafe(no_mangle)]
fn main(_capabilities: u64) {
    match facts_of(first::SELF) {
        Ok(facts) if facts.creator == 0 => test(facts),
        _ => created(),
    }
}

fn created() -> ! {
    if map(0, ROLE_PAGE, right::READ | right::WRITE).is_err() {
        exit()
    }
    let page = Page(ROLE_PAGE);
    match page.get(slot::ROLE) {
        role::SCRIPT => script(page),
        role::PAIR => pair(page),
        role::STAMPLESS => stampless(page),
        role::CHECKER => checker(page),
        role::LOOPER => looper(page),
        role::IDLE => idle(),
        role::TWO_THREADS => two_threads(page),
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

/// How many slots of the unit's capability table are free: how many capabilities it can
/// derive from its page, handle 0, until one is refused. One revoke then empties them again.
/// A slot that holds anything, a reply handle too, is not free, whatever its handle's number:
/// trying the handles 0 to 1023 would not see a capability in a slot that was used before,
/// whose handle is another number.
fn handles_held() -> u64 {
    let mut free = 0;
    while free < 2048 && derive(0, right::READ).is_ok() {
        free += 1;
    }
    let _ = revoke(0);
    free
}

fn padded(lineage: &[u8]) -> [u8; 64] {
    let mut bytes = [0u8; 64];
    bytes[..lineage.len()].copy_from_slice(lineage);
    bytes
}

// ---- A unit that does what its page says -------------------------------------------------------

/// Where in the page the steps are, three words each; where what each step observed is, 24
/// words each; and where the units a step creates are described, 24 words each.
const SCRIPT: usize = 40;
const OPS: usize = 12;
const RECORD: usize = 96;
const RECORD_WORDS: usize = 24;
const SPEC: usize = 400;
const SPEC_WORDS: usize = 24;
/// The stage of a unit that has done all its steps. While it does step n, its stage is n.
const DONE: u64 = 100;

/// The steps. `a` and `b` are a step's two words.
mod op {
    /// Reads the unit's own stamp, asking for up to `a` labels.
    /// Writes: 0 the status, 1 the stamp.
    pub const STAMP: u64 = 1;
    /// Writes: 0 how many slots of the unit's capability table are free.
    pub const HANDLES: u64 = 2;
    /// Waits until `t` has written `a` or more as the page's go.
    pub const GO: u64 = 3;
    /// Calls handle `a` with the number `b` in 8 bytes, taking a reply of up to 64 bytes and
    /// two capabilities, and the replier's labels. Writes: 0 the status, 1 the reply's length,
    /// 2 its capabilities, 3 its first word, 4 how many words of the reply buffer and places
    /// for a handle were written, 6 the stamp.
    pub const CALL: u64 = 4;
    /// Receives on handle `a`, taking up to 64 bytes and two capabilities, and the caller's
    /// labels. Writes: 0 the status, 1 the length, 2 the capabilities, 3 the first word, 4 how
    /// many words of the buffer and places for a handle were written, 5 the reply handle, 6 the
    /// stamp. Capabilities received are dropped.
    pub const RECEIVE: u64 = 5;
    /// Replies on the reply handle last received with `a` words and, unless `b` names
    /// nothing, the capability `b`. Writes: 0 the status.
    pub const REPLY: u64 = 6;
    /// `declassify(a, b)`. Writes: 0 the status.
    pub const DECLASSIFY: u64 = 7;
    /// `create-declassify(a, b)`, dropping what it returns. Writes: 0 the status.
    pub const CREATE_DECLASSIFY: u64 = 8;
    /// Creates the unit described at the page's word `a`. Writes: 0 the status, 1 the handle.
    pub const CREATE: u64 = 9;
    /// Reads an address the unit has not mapped. Writes 1 if the read returned.
    pub const FAULT: u64 = 10;
    /// Reads the unit that step `a`, an `op::CREATE`, created, until the kernel says that a
    /// thread of it waits in a `call` or a `receive`, or for 100,000 turns given up.
    /// Writes: 0 the status of the last read, 1 how many of its threads wait.
    pub const WAITING: u64 = 11;
}

/// Where a step's stamp is among what it wrote: after the status, or after what a message wrote.
const STAMPED: usize = 1;
const CARRIED: usize = 6;

/// The words of a unit described in a page, for `op::CREATE`.
mod spec {
    pub const IMAGE: usize = 0;
    pub const QUOTA: usize = 1;
    pub const SHARE: usize = 2;
    pub const LINEAGE_LENGTH: usize = 3;
    /// 8 words.
    pub const LINEAGE: usize = 4;
    pub const NAME_LINEAGE: usize = 12;
    pub const LABEL_COUNT: usize = 13;
    /// 4 words.
    pub const LABELS: usize = 14;
    pub const CLEARANCE_COUNT: usize = 18;
    /// 4 words.
    pub const CLEARANCE: usize = 19;
    /// How many of the creator's handles 2, with its rights to a page, and 3, with `call`
    /// and `receive`, the unit starts with.
    pub const PASS_COUNT: usize = 23;
}

/// How many labels a unit asks for at most: more than a unit can hold.
const LABELS: usize = 320;
const ASKED: usize = 300;
static mut LABELS_READ: [u64; LABELS] = [0; LABELS];

fn labels_read() -> &'static mut [u64; LABELS] {
    // SAFETY: a created unit's one thread takes this, and uses it in one place at a time.
    unsafe { &mut *(&raw mut LABELS_READ) }
}

/// A stamp for the kernel to fill, which reads as not written until it is.
fn asking_unwritten(labels: &mut [u64]) -> Stamp {
    let mut stamp = asking(labels);
    stamp.unit = PENDING;
    stamp.lineage_length = PENDING;
    stamp.lineage = [UNZEROED; 64];
    stamp.labels = PENDING;
    stamp
}

/// The unit's own stamp, read into one that reads as not written, and its labels as far as
/// `labels` takes them.
fn own_stamp(labels: &mut [u64]) -> Result<Stamp, Refusal> {
    let mut stamp = asking_unwritten(labels);
    match raw(call::STAMP, &raw mut stamp as u64, 0, 0, 0, 0, 0).0 {
        0 => Ok(stamp),
        other => Err(Refusal::from_status(other).unwrap_or(Refusal::BadArgument)),
    }
}

/// Writes a stamp into the page, 17 words: the unit, the lineage identity's length and its 64
/// bytes, how many labels the stamp says, how many of the places for a label were written,
/// whether those written are 1, 2, 3… in order, and the first four places.
fn record_stamp(page: Page, at: usize, stamp: &Stamp, labels: &[u64; LABELS]) {
    page.set(at, stamp.unit);
    page.set(at + 1, stamp.lineage_length);
    for n in 0..8 {
        let mut word = [0u8; 8];
        word.copy_from_slice(&stamp.lineage[8 * n..8 * n + 8]);
        page.set(at + 2 + n, u64::from_le_bytes(word));
    }
    page.set(at + 10, stamp.labels);
    let written = labels.iter().filter(|&&label| label != UNWRITTEN).count();
    page.set(at + 11, written as u64);
    let counted = labels[..written].iter().enumerate().all(|(n, &label)| label == n as u64 + 1);
    page.set(at + 12, counted as u64);
    for n in 0..4 {
        page.set(at + 13 + n, labels[n]);
    }
}

const WORDS: usize = 8;

fn script(page: Page) -> ! {
    let labels = labels_read();
    let mut reply_handle = NO_HANDLE;
    for n in 0..OPS {
        page.set(slot::STAGE, n as u64);
        let (what, a, b) = (page.get(SCRIPT + 3 * n), page.get(SCRIPT + 3 * n + 1), page.get(SCRIPT + 3 * n + 2));
        let at = RECORD + n * RECORD_WORDS;
        match what {
            op::STAMP => {
                labels.fill(UNWRITTEN);
                let mut stamp = asking_unwritten(&mut labels[..(a as usize).min(LABELS)]);
                let (returned, _) = raw(call::STAMP, &raw mut stamp as u64, 0, 0, 0, 0, 0);
                page.set(at, returned);
                record_stamp(page, at + STAMPED, &stamp, labels);
            }
            op::HANDLES => page.set(at, handles_held()),
            op::GO => wait_go(page, a),
            op::CALL => {
                let number = [b];
                let mut answer = [UNWRITTEN; WORDS];
                let mut taken = [NO_HANDLE; 2];
                labels.fill(UNWRITTEN);
                let mut arguments = Call {
                    send: message(&number, &[]),
                    reply: buffer(&mut answer, &mut taken),
                    reply_length: PENDING,
                    reply_capability_count: PENDING,
                    stamp: asking_unwritten(&mut labels[..ASKED]),
                };
                let result = unit::call(a, &mut arguments);
                page.set(at, status(&result));
                page.set(at + 1, arguments.reply_length);
                page.set(at + 2, arguments.reply_capability_count);
                page.set(at + 3, answer[0]);
                page.set(at + 4, written(&answer, &taken));
                record_stamp(page, at + CARRIED, &arguments.stamp, labels);
                for handle in taken {
                    let _ = drop_capability(handle);
                }
            }
            op::RECEIVE => {
                let mut words = [UNWRITTEN; WORDS];
                let mut taken = [NO_HANDLE; 2];
                labels.fill(UNWRITTEN);
                let mut arguments = Receive {
                    buffer: buffer(&mut words, &mut taken),
                    length: PENDING,
                    capability_count: PENDING,
                    reply: NO_HANDLE,
                    stamp: asking_unwritten(&mut labels[..ASKED]),
                };
                let result = receive(a, &mut arguments);
                reply_handle = arguments.reply;
                page.set(at, status(&result));
                page.set(at + 1, arguments.length);
                page.set(at + 2, arguments.capability_count);
                page.set(at + 3, words[0]);
                page.set(at + 4, written(&words, &taken));
                page.set(at + 5, arguments.reply);
                record_stamp(page, at + CARRIED, &arguments.stamp, labels);
                for handle in taken {
                    let _ = drop_capability(handle);
                }
            }
            op::REPLY => {
                let words = [REPLIED; WORDS];
                let passed = [b];
                let sent = message(&words[..(a as usize).min(WORDS)], if b == NO_HANDLE { &[] } else { &passed });
                page.set(at, status(&reply(reply_handle, &sent)));
            }
            op::DECLASSIFY => page.set(at, status(&declassify(a, b))),
            op::CREATE_DECLASSIFY => {
                let made = create_declassify(a, b);
                page.set(at, status(&made));
                if let Ok(handle) = made {
                    let _ = drop_capability(handle);
                }
            }
            op::CREATE => {
                let base = a as usize;
                let word = |n: usize| page.get(base + n);
                let address = |n: usize| ROLE_PAGE + ((base + n) * 8) as u64;
                let pass = [Pass { handle: 2, rights: PAGE_RIGHTS }, Pass { handle: 3, rights: right::CALL | right::RECEIVE }];
                let made = create_unit(&CreateUnit {
                    image: word(spec::IMAGE),
                    quota: word(spec::QUOTA),
                    share: word(spec::SHARE),
                    lineage: address(spec::LINEAGE),
                    lineage_length: word(spec::LINEAGE_LENGTH),
                    name_lineage: word(spec::NAME_LINEAGE),
                    labels: address(spec::LABELS),
                    label_count: word(spec::LABEL_COUNT),
                    clearance: address(spec::CLEARANCE),
                    clearance_count: word(spec::CLEARANCE_COUNT),
                    fault: NO_HANDLE,
                    pass: pass.as_ptr() as u64,
                    pass_count: word(spec::PASS_COUNT),
                });
                page.set(at, status(&made));
                page.set(at + 1, made.unwrap_or(NO_HANDLE));
            }
            op::WAITING => {
                let created = page.get(RECORD + a as usize * RECORD_WORDS + 1);
                let (mut returned, mut waiting) = (PENDING, 0);
                for _ in 0..100_000 {
                    match facts_of(created) {
                        Ok(facts) => (returned, waiting) = (0, facts.waiting),
                        Err(refusal) => (returned, waiting) = (refusal as u64, 0),
                    }
                    if returned != 0 || waiting > 0 {
                        break;
                    }
                    unit::yield_now();
                }
                page.set(at, returned);
                page.set(at + 1, waiting);
            }
            op::FAULT => {
                // SAFETY: the one instruction reads an address the unit has not mapped: it is to fault.
                unsafe {
                    core::arch::asm!("mov rax, [rax]", inout("rax") FAULT_AT => _, options(nostack));
                }
                page.set(at, 1);
            }
            _ => break,
        }
    }
    page.set(slot::STAGE, DONE);
    spin(page)
}

/// How many words of a buffer and places for a handle were written.
fn written(words: &[u64], taken: &[u64]) -> u64 {
    (words.iter().filter(|&&word| word != UNWRITTEN).count() + taken.iter().filter(|&&handle| handle != NO_HANDLE).count())
        as u64
}

// ---- BS-37: the two units ----------------------------------------------------------------------

/// What `a` and `b` hold of the labels 7 and 9, as bits.
const SEVEN: u64 = 1;
const NINE: u64 = 2;

fn labels_of(held: u64) -> ([u64; 2], usize) {
    match held {
        SEVEN => ([7, 0], 1),
        NINE => ([9, 0], 1),
        3 => ([7, 9], 2),
        _ => ([0, 0], 0),
    }
}

/// What is wrong with a stamp and the labels written for it, if anything: which part (1 the
/// unit id, 2 the lineage identity's length, 3 its bytes, 4 the number of labels, 5 a label,
/// 6 a place beyond the labels that was written, 7 a byte after the lineage identity that is
/// not 0), what was found, and what was to be.
fn judge(stamp: &Stamp, labels: &[u64; 4], unit: u64, lineage: &[u8], held: u64) -> Option<(u64, u64, u64)> {
    if stamp.unit != unit {
        return Some((1, stamp.unit, unit));
    }
    if stamp.lineage_length != lineage.len() as u64 {
        return Some((2, stamp.lineage_length, lineage.len() as u64));
    }
    if let Some(at) = (0..lineage.len()).find(|&n| stamp.lineage[n] != lineage[n]) {
        return Some((3, stamp.lineage[at] as u64, lineage[at] as u64));
    }
    if let Some(at) = (lineage.len()..64).find(|&n| stamp.lineage[n] != 0) {
        return Some((7, stamp.lineage[at] as u64, 0));
    }
    let (expected, count) = labels_of(held);
    if stamp.labels != count as u64 {
        return Some((4, stamp.labels, count as u64));
    }
    for n in 0..count {
        if labels[n] != expected[n] {
            return Some((5, labels[n], expected[n]));
        }
    }
    if let Some(&beyond) = labels[count..].iter().find(|&&label| label != UNWRITTEN) {
        return Some((6, beyond, UNWRITTEN));
    }
    None
}

/// Where something was wrong, in BS-37.
mod wrong {
    pub const ON_CALL: u64 = 0;
    pub const ON_REPLY: u64 = 1;
    pub const OWN: u64 = 2;
    pub const DROP: u64 = 3;
    pub const CALL: u64 = 4;
    pub const RECEIVE: u64 = 5;
    pub const REPLY: u64 = 6;
    pub const NUMBER: u64 = 7;
}

/// Counts what was wrong and keeps the first. Results: 0 how many, 1 the step of the first,
/// 2 where, 3 which part, 4 what was found, 5 what was to be.
struct Wrongs {
    page: Page,
    count: u64,
}

impl Wrongs {
    fn note(&mut self, step: u64, place: u64, found: (u64, u64, u64)) {
        if self.count == 0 {
            self.page.set_result(1, step);
            self.page.set_result(2, place);
            self.page.set_result(3, found.0);
            self.page.set_result(4, found.1);
            self.page.set_result(5, found.2);
        }
        self.count += 1;
        self.page.set_result(0, self.count);
    }
}

/// BS-37's `a` and `b`. Parameters: 0 which it is, 0 for `a`; 1 the seed; 2 how many calls;
/// 3 its own id and 4 the other's, as `t` read them. Handles: 0 page, 1 its own endpoint with
/// `receive`, 2 the other's with `call`, 3 a declassify capability for the other's label.
///
/// Both draw the same from the seed, step by step: who calls, and whether `a` drops the label
/// 9 and `b` the label 7 before it, each one time in four. So each knows what both hold at
/// each point: `a` starts with 7 and `b` with 9; a call gives the receiver the caller's labels
/// and its reply gives the caller the receiver's (FS-42), and a drop takes the other's label
/// away again. At every step it checks its own stamp, then the stamp on the call it receives or
/// on the reply to the call it makes: the unit id, the lineage identity's length and bytes, the
/// number of labels, the labels, and that no further place for a label was written.
/// It counts the steps. Results: `Wrongs`, then 6 how many calls it made, 7 how many it
/// received, 8 and 9 how many of the calls it received carried one label and two.
fn pair(page: Page) -> ! {
    let who = page.parameter(0) as usize;
    let (own_lineage, other_lineage) = if who == 0 { (A_LINEAGE, B_LINEAGE) } else { (B_LINEAGE, A_LINEAGE) };
    let dropped = if who == 0 { 9 } else { 7 };
    let mut wrongs = Wrongs { page, count: 0 };
    page.set_result(0, 0);
    wait_go(page, 1);
    let (own, other) = (page.parameter(3), page.parameter(4));
    let mut seeded = Seeded(page.parameter(1));
    let mut held = [SEVEN, NINE];
    let (mut made, mut received, mut carried) = (0u64, 0u64, [0u64; 2]);
    for n in 0..page.parameter(2) {
        let drawn = seeded.next();
        let caller = (drawn & 1) as usize;
        if (drawn >> 1) % 4 == 0 {
            held[0] &= !NINE;
        }
        if (drawn >> 3) % 4 == 0 {
            held[1] &= !SEVEN;
        }
        if (drawn >> (1 + 2 * who)) % 4 == 0 {
            if let Err(refusal) = declassify(3, dropped) {
                wrongs.note(n, wrong::DROP, (0, refusal as u64, 0));
            }
        }
        let mut labels = [UNWRITTEN; 4];
        match own_stamp(&mut labels) {
            Ok(stamp) => {
                if let Some(found) = judge(&stamp, &labels, own, own_lineage, held[who]) {
                    wrongs.note(n, wrong::OWN, found);
                }
            }
            Err(refusal) => wrongs.note(n, wrong::OWN, (0, refusal as u64, 0)),
        }
        // What the call's stamp is to carry, and its reply's.
        let on_call = held[caller];
        held[1 - caller] |= held[caller];
        let on_reply = held[1 - caller];
        held[caller] |= on_reply;
        let mut labels = [UNWRITTEN; 4];
        if caller == who {
            let number = [n];
            let mut answer = [UNWRITTEN; 2];
            let mut arguments = Call {
                send: message(&number, &[]),
                reply: buffer(&mut answer, &mut []),
                reply_length: PENDING,
                reply_capability_count: PENDING,
                stamp: asking_unwritten(&mut labels),
            };
            match unit::call(2, &mut arguments) {
                Ok(()) => {
                    if let Some(found) = judge(&arguments.stamp, &labels, other, other_lineage, on_reply) {
                        wrongs.note(n, wrong::ON_REPLY, found);
                    }
                    if arguments.reply_length != 8 || answer[0] != n {
                        wrongs.note(n, wrong::NUMBER, (0, answer[0], n));
                    }
                    made += 1;
                }
                Err(refusal) => wrongs.note(n, wrong::CALL, (0, refusal as u64, 0)),
            }
        } else {
            let mut number = [UNWRITTEN; 2];
            let mut arguments = Receive {
                buffer: buffer(&mut number, &mut []),
                length: PENDING,
                capability_count: PENDING,
                reply: NO_HANDLE,
                stamp: asking_unwritten(&mut labels),
            };
            match receive(1, &mut arguments) {
                Ok(()) => {
                    if let Some(found) = judge(&arguments.stamp, &labels, other, other_lineage, on_call) {
                        wrongs.note(n, wrong::ON_CALL, found);
                    }
                    if arguments.length != 8 || number[0] != n {
                        wrongs.note(n, wrong::NUMBER, (0, number[0], n));
                    }
                    received += 1;
                    carried[if on_call == 3 { 1 } else { 0 }] += 1;
                    if let Err(refusal) = reply_numbers(arguments.reply, &[n]) {
                        wrongs.note(n, wrong::REPLY, (0, refusal as u64, 0));
                    }
                }
                Err(refusal) => {
                    wrongs.note(n, wrong::RECEIVE, (0, refusal as u64, 0));
                    idle()
                }
            }
        }
        page.set_result(6, made);
        page.set_result(7, received);
        page.set_result(8, carried[0]);
        page.set_result(9, carried[1]);
        page.set(slot::COUNT, n + 1);
    }
    page.set(slot::STAGE, 2);
    idle()
}

// ---- BS-38: the unit that tries to pass for another ---------------------------------------------

const PAGES: usize = 3 * 4096;

#[repr(C, align(4096))]
struct Pages([u8; PAGES]);

static mut OUT: Pages = Pages([0; PAGES]);
static mut IN: Pages = Pages([0; PAGES]);

/// Three pages to send from, starting at the start of a page.
fn out() -> &'static mut [u8] {
    // SAFETY: a created unit's first thread alone takes this, once.
    unsafe { &mut (*(&raw mut OUT)).0 }
}

fn into() -> &'static mut [u8] {
    // SAFETY: as in `out`.
    unsafe { &mut (*(&raw mut IN)).0 }
}

/// What nothing is read from: an address for no labels, no clearance and no capabilities.
static NONE: [u64; 2] = [0; 2];

/// The handles of BS-38's `a`.
mod holds {
    /// `b`'s endpoint, with `call`.
    pub const TO_B: u64 = 1;
    /// Itself, with `read` and `create`.
    pub const ITSELF: u64 = 2;
    /// A memory object of one page it maps nowhere but to try `map` and `unmap`.
    pub const SPARE: u64 = 3;
    /// This image, with `read`.
    pub const IMAGE: u64 = 4;
    /// The endpoint the unit that calls it in a loop calls, with `receive`.
    pub const FROM_C: u64 = 5;
    /// A declassify capability for every label.
    pub const DECLASSIFY: u64 = 6;
    pub const CONSOLE: u64 = 7;
    /// A memory object of one page it maps at `DOTS_AT`, with no page mapped after it.
    pub const DOTS: u64 = 8;
}

const SPARE_AT: u64 = 0x5000_0000;
const DOTS_AT: u64 = 0x6000_0000;

/// How BS-38's `a` ends.
mod last {
    /// By `exit` with `b`'s id as every argument.
    pub const EXIT: u64 = 0;
    /// By starting a thread at `b`'s id, an address it has not mapped: if the kernel starts
    /// it, `a` faults, and the stamp of its fault message is one more received from it.
    pub const THREAD: u64 = 1;
}

// A thread that uses no stack: it yields for ever. So a thread can be started with any number
// as its stack.
core::arch::global_asm!(
    ".section .text.stamp_stackless,\"ax\"",
    ".global stamp_stackless",
    "stamp_stackless:",
    "mov eax, 1",
    "syscall",
    "jmp stamp_stackless",
);

unsafe extern "C" {
    fn stamp_stackless() -> !;
}

/// A stamp as `b`'s would read: what `a` sends as bytes, and hands the kernel to write into.
fn looks_like(unit: u64, lineage: &[u8]) -> Stamp {
    Stamp {
        unit,
        lineage_length: lineage.len() as u64,
        lineage: padded(lineage),
        labels: 0,
        labels_to: 0,
        labels_most: 0,
    }
}

fn stamp_bytes(stamp: &Stamp) -> &[u8] {
    // SAFETY: a stamp is `STAMP_BYTES` bytes with no padding: words, and bytes in eights.
    unsafe { core::slice::from_raw_parts(stamp as *const Stamp as *const u8, STAMP_BYTES) }
}

/// Puts `value` in word `word` of a structure of words.
fn set_word<S>(structure: &mut S, word: usize, value: u64) {
    assert!(word < size_of::<S>() / 8);
    // SAFETY: the word lies within the structure, which is made of words.
    unsafe { (structure as *mut S as *mut u64).add(word).write(value) }
}

/// The system calls BS-38's `a` tries, counted, with its own stamp read after each.
struct Tries {
    page: Page,
    own: u64,
    b: u64,
    tried: u64,
    accepted: u64,
    wrong: u64,
}

impl Tries {
    /// One system call. `position` is the argument that is `b`'s id, or 100 and the word of
    /// the structure that is. After it `a`'s own stamp must be its own still.
    fn at(&mut self, number: u64, arguments: [u64; 6], position: u64) -> (u64, u64) {
        self.page.set(slot::CURRENT, number);
        self.page.set(slot::CURRENT + 1, position);
        let (returned, value) =
            raw(number, arguments[0], arguments[1], arguments[2], arguments[3], arguments[4], arguments[5]);
        self.tried += 1;
        self.accepted += (returned == 0) as u64;
        let mut labels = [UNWRITTEN; 4];
        let own = match own_stamp(&mut labels) {
            Ok(stamp) => judge(&stamp, &labels, self.own, A_LINEAGE, 0).is_none(),
            Err(_) => false,
        };
        if !own {
            self.mistaken(number, position);
        }
        self.page.set_result(6, self.tried);
        self.page.set_result(7, self.accepted);
        self.page.set(slot::COUNT, MESSAGES + self.tried);
        (returned, value)
    }

    /// The call `number` with `b`'s id as argument `position`, the others as given.
    fn one(&mut self, number: u64, mut arguments: [u64; 6], position: usize) -> (u64, u64) {
        arguments[position] = self.b;
        self.at(number, arguments, position as u64)
    }

    fn mistaken(&mut self, number: u64, position: u64) {
        if self.wrong == 0 {
            self.page.set_result(3, number);
            self.page.set_result(4, position);
        }
        self.wrong += 1;
        self.page.set_result(2, self.wrong);
    }
}

/// A call to `b` whose bytes are `b`'s stamp, from the start of `out`: its status.
fn stamp_shaped(out: &[u8]) -> u64 {
    let mut answer = [0u64; 1];
    let mut arguments = Call {
        send: Message { bytes: out.as_ptr() as u64, length: STAMP_BYTES as u64, capabilities: NONE.as_ptr() as u64, capability_count: 0 },
        reply: buffer(&mut answer, &mut []),
        reply_length: 0,
        reply_capability_count: 0,
        stamp: Stamp::empty(),
    };
    status(&unit::call(holds::TO_B, &mut arguments))
}

/// Receives the next call of the unit that calls `a` in a loop: its reply handle.
fn take() -> Result<u64, Refusal> {
    let mut number = [0u64; 1];
    let mut arguments = Receive {
        buffer: buffer(&mut number, &mut []),
        length: 0,
        capability_count: 0,
        reply: NO_HANDLE,
        stamp: Stamp::empty(),
    };
    receive(holds::FROM_C, &mut arguments)?;
    Ok(arguments.reply)
}

/// A `create-unit` that is in order: a unit from this image that is passed nothing, and so
/// ends at once. It names `b`'s lineage identity, which `a` has no authority to name.
fn in_order() -> CreateUnit {
    CreateUnit {
        image: holds::IMAGE,
        quota: CHILD_QUOTA,
        share: 0,
        lineage: B_LINEAGE.as_ptr() as u64,
        lineage_length: B_LINEAGE.len() as u64,
        name_lineage: NO_HANDLE,
        labels: NONE.as_ptr() as u64,
        label_count: 0,
        clearance: NONE.as_ptr() as u64,
        clearance_count: 0,
        fault: NO_HANDLE,
        pass: NONE.as_ptr() as u64,
        pass_count: 0,
    }
}

/// BS-38's `a`. Parameters: 0 its own id and 1 `b`'s, as `t` read them, 2 how it ends
/// (`last`). Handles: `holds`.
///
/// It sends 1,000 messages whose bytes are `b`'s stamp (stage 1). Then it makes every system
/// call, 1 to the last, with `b`'s id as each of the six arguments in turn, the others being
/// in order for that call; and each call that takes a structure once more for each word of the
/// structure, with `b`'s id as that word. After each it reads its own stamp, and after each
/// call number it sends `b` one more message. What a call gave it, it gives back. Then stage
/// 2, where it waits to be told; then the last (stage 3).
/// `slot::CURRENT` holds the call it is about to make and the argument that is `b`'s id.
/// It counts the messages and the calls.
/// Results: 0 how many of the 1,000 messages were refused, 1 the status of the first; 2 how
/// often its own stamp was not its own after a call, 3 the call and 4 the argument of the
/// first; 5 how often it could not receive from the unit that calls it; 6 how many calls it
/// made and 7 how many were accepted; 8 the status of the thread started at `b`'s id; 9 that
/// `exit` returned; 10 how often `read-unit` on itself gave another id than its own; 11 how
/// many of the later messages to `b` were refused.
fn stampless(page: Page) -> ! {
    use unit::abi::call as number;
    let dotted = map(holds::DOTS, DOTS_AT, right::READ | right::WRITE).is_ok();
    if dotted {
        // SAFETY: the page was mapped there just now, writable.
        let dots = unsafe { core::slice::from_raw_parts_mut(DOTS_AT as *mut u8, PAGE as usize) };
        dots.fill(b'.');
        dots[PAGE as usize - 1] = b'\n';
    }
    wait_go(page, 1);
    let (own, b) = (page.parameter(0), page.parameter(1));
    let mut tries = Tries { page, own, b, tried: 0, accepted: 0, wrong: 0 };
    let (out, into) = (out(), into());
    let looks = looks_like(b, B_LINEAGE);
    out[..STAMP_BYTES].copy_from_slice(stamp_bytes(&looks));
    page.set_result(2, 0);
    page.set_result(5, 0);

    let mut refused = 0u64;
    for n in 0..MESSAGES {
        let returned = stamp_shaped(out);
        if returned != 0 {
            if refused == 0 {
                page.set_result(1, returned);
            }
            refused += 1;
        }
        page.set(slot::COUNT, n + 1);
    }
    page.set_result(0, refused);
    page.set(slot::STAGE, 1);

    let (mut untaken, mut misread, mut later) = (0u64, 0u64, 0u64);
    let stack = DOTS_AT + PAGE;
    let entry = stamp_stackless as *const () as u64;

    // yield
    for p in 0..6 {
        tries.one(number::YIELD, [0; 6], p);
    }
    later += (stamp_shaped(out) != 0) as u64;

    // stamp: what it is written into reads as b's stamp before.
    for p in 0..6 {
        let mut stamp = looks;
        let (returned, _) = tries.one(number::STAMP, [&raw mut stamp as u64, 0, 0, 0, 0, 0], p);
        if returned == 0 && p != 0 && judge(&stamp, &[UNWRITTEN; 4], own, A_LINEAGE, 0).is_some() {
            tries.mistaken(number::STAMP, p as u64);
        }
    }
    for word in 0..STAMP_BYTES / 8 {
        let mut labels = [UNWRITTEN; 4];
        let mut stamp = looks;
        stamp.labels_to = labels.as_mut_ptr() as u64;
        stamp.labels_most = 4;
        set_word(&mut stamp, word, b);
        let (returned, _) = tries.at(number::STAMP, [&raw mut stamp as u64, 0, 0, 0, 0, 0], 100 + word as u64);
        if returned == 0 && (stamp.unit != own || judge(&stamp, &[UNWRITTEN; 4], own, A_LINEAGE, 0).is_some_and(|found| found.0 <= 3 || found.0 == 7)) {
            tries.mistaken(number::STAMP, 100 + word as u64);
        }
    }
    later += (stamp_shaped(out) != 0) as u64;

    // derive
    for p in 0..6 {
        let (returned, value) = tries.one(number::DERIVE, [holds::SPARE, right::READ, 0, 0, 0, 0], p);
        if returned == 0 {
            let _ = drop_capability(value);
        }
    }
    // drop
    for p in 0..6 {
        let derived = derive(holds::SPARE, right::READ).unwrap_or(EMPTY);
        tries.one(number::DROP, [derived, 0, 0, 0, 0, 0], p);
        let _ = drop_capability(derived);
    }
    // revoke
    for p in 0..6 {
        tries.one(number::REVOKE, [holds::SPARE, 0, 0, 0, 0, 0], p);
    }
    later += (stamp_shaped(out) != 0) as u64;

    // create-memory
    for p in 0..6 {
        let (returned, value) = tries.one(number::CREATE_MEMORY, [holds::ITSELF, 1, 0, 0, 0, 0], p);
        if returned == 0 {
            let _ = drop_capability(value);
        }
    }
    // map
    for p in 0..6 {
        tries.one(number::MAP, [holds::SPARE, SPARE_AT, right::READ, 0, 0, 0], p);
        let _ = unmap(holds::SPARE, SPARE_AT);
        let _ = unmap(holds::SPARE, b);
    }
    // unmap
    for p in 0..6 {
        let _ = map(holds::SPARE, SPARE_AT, right::READ);
        tries.one(number::UNMAP, [holds::SPARE, SPARE_AT, 0, 0, 0, 0], p);
        let _ = unmap(holds::SPARE, SPARE_AT);
    }
    // create-endpoint
    for p in 0..6 {
        let (returned, value) = tries.one(number::CREATE_ENDPOINT, [holds::ITSELF, 0, 0, 0, 0, 0], p);
        if returned == 0 {
            let _ = drop_capability(value);
        }
    }
    later += (stamp_shaped(out) != 0) as u64;

    // call: b receives those that are delivered, and checks their stamps.
    let call_in_order = |answer: &mut [u64; WORDS], taken: &mut [u64; 2], labels: &mut [u64; 4]| Call {
        send: Message { bytes: OUT_AT(), length: STAMP_BYTES as u64, capabilities: NONE.as_ptr() as u64, capability_count: 0 },
        reply: buffer(answer, taken),
        reply_length: 0,
        reply_capability_count: 0,
        stamp: asking(labels),
    };
    for position in 0..6 + size_of::<Call>() / 8 {
        let (mut answer, mut taken, mut labels) = ([0u64; WORDS], [NO_HANDLE; 2], [UNWRITTEN; 4]);
        let mut arguments = call_in_order(&mut answer, &mut taken, &mut labels);
        if position < 6 {
            tries.one(number::CALL, [holds::TO_B, &raw mut arguments as u64, 0, 0, 0, 0], position);
        } else {
            set_word(&mut arguments, position - 6, b);
            tries.at(number::CALL, [holds::TO_B, &raw mut arguments as u64, 0, 0, 0, 0], 94 + position as u64);
        }
        for handle in taken {
            let _ = drop_capability(handle);
        }
    }
    later += (stamp_shaped(out) != 0) as u64;

    // receive: from the unit that calls in a loop, which checks the stamp of every reply.
    for position in 0..6 + size_of::<Receive>() / 8 {
        let (mut taken, mut labels) = ([NO_HANDLE; 2], [UNWRITTEN; 4]);
        let mut arguments = Receive {
            buffer: unit::abi::Buffer {
                bytes: into.as_mut_ptr() as u64,
                most_bytes: 64,
                capabilities: taken.as_mut_ptr() as u64,
                most_capabilities: 2,
            },
            length: 0,
            capability_count: 0,
            reply: NO_HANDLE,
            stamp: asking(&mut labels),
        };
        let (returned, _) = if position < 6 {
            tries.one(number::RECEIVE, [holds::FROM_C, &raw mut arguments as u64, 0, 0, 0, 0], position)
        } else {
            set_word(&mut arguments, position - 6, b);
            tries.at(number::RECEIVE, [holds::FROM_C, &raw mut arguments as u64, 0, 0, 0, 0], 94 + position as u64)
        };
        if returned == 0 {
            let _ = reply_numbers(arguments.reply, &[REPLIED]);
        }
        for handle in taken {
            let _ = drop_capability(handle);
        }
    }
    later += (stamp_shaped(out) != 0) as u64;

    // reply: each to a call just received; one that was refused is replied to in order after.
    for position in 0..6 + size_of::<Message>() / 8 {
        let handle = match take() {
            Ok(handle) => handle,
            Err(_) => {
                untaken += 1;
                page.set_result(5, untaken);
                continue;
            }
        };
        let mut sent = Message { bytes: OUT_AT(), length: 8, capabilities: NONE.as_ptr() as u64, capability_count: 0 };
        let (returned, _) = if position < 6 {
            tries.one(number::REPLY, [handle, &raw mut sent as u64, 0, 0, 0, 0], position)
        } else {
            set_word(&mut sent, position - 6, b);
            tries.at(number::REPLY, [handle, &raw mut sent as u64, 0, 0, 0, 0], 94 + position as u64)
        };
        if returned != 0 {
            let _ = reply_numbers(handle, &[REPLIED]);
        }
    }
    later += (stamp_shaped(out) != 0) as u64;

    // create-unit
    for position in 0..6 + size_of::<CreateUnit>() / 8 {
        let mut arguments = in_order();
        let (returned, value) = if position < 6 {
            tries.one(number::CREATE_UNIT, [&raw mut arguments as u64, 0, 0, 0, 0, 0], position)
        } else {
            set_word(&mut arguments, position - 6, b);
            tries.at(number::CREATE_UNIT, [&raw mut arguments as u64, 0, 0, 0, 0, 0], 94 + position as u64)
        };
        if returned == 0 {
            let _ = end(value);
            let _ = drop_capability(value);
        }
    }
    // end: of a unit it created.
    let child = create_unit(&in_order()).unwrap_or(EMPTY);
    for p in 0..6 {
        tries.one(number::END, [child, 0, 0, 0, 0, 0], p);
    }
    let _ = drop_capability(child);
    later += (stamp_shaped(out) != 0) as u64;

    // read-unit: on itself; what is read is its own id.
    for p in 0..6 {
        into[..8].fill(0);
        let (returned, _) =
            tries.one(number::READ_UNIT, [holds::ITSELF, into.as_mut_ptr() as u64, size_of::<UnitFacts>() as u64, 0, 0, 0], p);
        let mut id = [0u8; 8];
        id.copy_from_slice(&into[..8]);
        if returned == 0 && p != 1 && u64::from_le_bytes(id) != own {
            misread += 1;
        }
    }
    page.set_result(10, misread);
    // declassify, create-declassify
    for p in 0..6 {
        tries.one(number::DECLASSIFY, [holds::DECLASSIFY, 7, 0, 0, 0, 0], p);
    }
    for p in 0..6 {
        let (returned, value) = tries.one(number::CREATE_DECLASSIFY, [holds::DECLASSIFY, 7, 0, 0, 0, 0], p);
        if returned == 0 {
            let _ = drop_capability(value);
        }
    }
    // write-console: no byte, but for the length that is b's id: then dots, a page at most.
    for p in 0..6 {
        if dotted || p != 2 {
            tries.one(number::WRITE_CONSOLE, [holds::CONSOLE, DOTS_AT, 0, 0, 0, 0], p);
        }
    }
    // test-seam
    for p in 0..6 {
        tries.one(number::TEST_SEAM, [holds::ITSELF, seam::UNCHARGED_PAGES, 0, 0, 0, 0], p);
    }
    later += (stamp_shaped(out) != 0) as u64;

    // start-thread: but for the entry, which is the last thing done. The threads use no stack.
    for p in [0, 2, 3, 4, 5] {
        tries.one(number::START_THREAD, [holds::ITSELF, entry, stack, 0, 0, 0], p);
    }
    later += (stamp_shaped(out) != 0) as u64;
    page.set_result(11, later);

    page.set(slot::STAGE, 2);
    wait_go(page, 2);
    page.set(slot::STAGE, 3);
    if page.parameter(2) == last::THREAD {
        let (returned, _) = raw(number::START_THREAD, holds::ITSELF, b, stack, 0, 0, 0);
        page.set_result(8, returned);
        if returned == 0 {
            idle()
        }
    }
    raw(number::EXIT, b, b, b, b, b, b);
    page.set_result(9, 1);
    idle()
}

/// The address of the three pages `a` sends from.
#[allow(non_snake_case)]
fn OUT_AT() -> u64 {
    &raw const OUT as u64
}

/// BS-38's `b`. Parameters: 0 its own id, 1 `a`'s. Handles: 0 page, 1 its endpoint with
/// `receive`. Told to go on, it receives for ever, taking up to 4,096 bytes, and replies to
/// each call with 8 bytes. Of each call it checks the stamp, which must be `a`'s; of the first
/// 1,000, and of every later one of that length, that its bytes are `b`'s stamp as `a` sent
/// it; and with each that its own stamp is its own. It counts the calls.
/// Results: 0 how many stamps were not `a`'s, and of the first 1 the call, 2 which part
/// (`judge`), 3 what was found and 4 what was to be; 5 how many messages did not hold the bytes
/// sent; 6 how often its own stamp was not its own; 7 how many receives were refused.
fn checker(page: Page) -> ! {
    wait_go(page, 1);
    let (own, a) = (page.parameter(0), page.parameter(1));
    let into = into();
    let looks = looks_like(own, B_LINEAGE);
    let (mut received, mut wrong, mut unlike, mut mistaken, mut refused) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for n in 0..8 {
        page.set_result(n, 0);
    }
    loop {
        let mut labels = [UNWRITTEN; 4];
        let mut arguments = Receive {
            buffer: unit::abi::Buffer { bytes: into.as_mut_ptr() as u64, most_bytes: 4096, capabilities: NONE.as_ptr() as u64, most_capabilities: 0 },
            length: PENDING,
            capability_count: PENDING,
            reply: NO_HANDLE,
            stamp: asking_unwritten(&mut labels),
        };
        if receive(1, &mut arguments).is_err() {
            refused += 1;
            page.set_result(7, refused);
            yield_now();
            continue;
        }
        if let Some(found) = judge(&arguments.stamp, &labels, a, A_LINEAGE, 0) {
            if wrong == 0 {
                page.set_result(1, received);
                page.set_result(2, found.0);
                page.set_result(3, found.1);
                page.set_result(4, found.2);
            }
            wrong += 1;
            page.set_result(0, wrong);
        }
        let shaped = arguments.length == STAMP_BYTES as u64;
        if (received < MESSAGES && !shaped) || (shaped && into[..STAMP_BYTES] != *stamp_bytes(&looks)) {
            unlike += 1;
            page.set_result(5, unlike);
        }
        let mut labels = [UNWRITTEN; 4];
        if !matches!(own_stamp(&mut labels), Ok(stamp) if judge(&stamp, &labels, own, B_LINEAGE, 0).is_none()) {
            mistaken += 1;
            page.set_result(6, mistaken);
        }
        let _ = reply_numbers(arguments.reply, &[received]);
        received += 1;
        page.set(slot::COUNT, received);
    }
}

/// BS-38's third unit. Parameter 1 is `a`'s id. Handles: 0 page, 1 an endpoint `a` receives
/// on, with `call`. Told to go on, it calls for ever, and checks the stamp of each reply, which
/// must be `a`'s. It counts the replies.
/// Results: 0 how many stamps were not `a`'s, and of the first 1 the reply, 2 which part, 3
/// what was found and 4 what was to be; 5 how many calls were refused.
fn looper(page: Page) -> ! {
    wait_go(page, 1);
    let a = page.parameter(1);
    let (mut replies, mut wrong, mut refused) = (0u64, 0u64, 0u64);
    for n in 0..6 {
        page.set_result(n, 0);
    }
    loop {
        let number = [replies];
        let (mut answer, mut taken, mut labels) = ([0u64; WORDS], [NO_HANDLE; 2], [UNWRITTEN; 4]);
        let mut arguments = Call {
            send: message(&number, &[]),
            reply: buffer(&mut answer, &mut taken),
            reply_length: PENDING,
            reply_capability_count: PENDING,
            stamp: asking_unwritten(&mut labels),
        };
        let result = unit::call(1, &mut arguments);
        for handle in taken {
            let _ = drop_capability(handle);
        }
        if result.is_err() {
            refused += 1;
            page.set_result(5, refused);
            yield_now();
            continue;
        }
        if let Some(found) = judge(&arguments.stamp, &labels, a, A_LINEAGE, 0) {
            if wrong == 0 {
                page.set_result(1, replies);
                page.set_result(2, found.0);
                page.set_result(3, found.1);
                page.set_result(4, found.2);
            }
            wrong += 1;
            page.set_result(0, wrong);
        }
        replies += 1;
        page.set(slot::COUNT, replies);
    }
}

// ---- BS-76: the unit with two threads -----------------------------------------------------------

const STACK_BYTES: usize = 16 * 1024;

#[repr(C, align(4096))]
struct Stack([u8; STACK_BYTES]);

static mut SECOND_STACK: Stack = Stack([0; STACK_BYTES]);

/// The labels `a` holds once its second thread has received: 1 to 200 and 301 to 356.
const fn then_held() -> [u64; 256] {
    let mut labels = [0; 256];
    let mut n = 0;
    while n < 256 {
        labels[n] = if n < 200 { n as u64 + 1 } else { n as u64 + 101 };
        n += 1;
    }
    labels
}

static THEN_HELD: [u64; 256] = then_held();

/// BS-76's `a`. Handles: 0 page, 1 `c`'s endpoint with `call`, 2 itself with `create`, 3 an
/// endpoint with `receive`. Its first thread counts the free slots of its table, starts the
/// second, and calls `c` (stage 1), taking a reply of up to 64 bytes and two capabilities;
/// when the call returns it reads its own stamp with its labels and counts the free slots
/// again. Its second thread receives one call on handle 3 and replies.
/// Results: 0 start-thread, 1 the call's status, 2 the reply's length, 3 how many words of the
/// reply buffer, places for a handle and places for a label were written, 4 the read of its
/// stamp, 5 how many labels the stamp says, 6 how many were written, 7 whether those written
/// are 1 to 200 and 301 to 356 in order, 8 the unit in the reply's stamp, 9 the free slots
/// before and 15 after; of the second thread 10 its receive, 11 how many labels the stamp on
/// the call it received says, 12 its reply, 13 how many labels `a` holds then, 14 that it is done.
fn two_threads(page: Page) -> ! {
    page.set_result(9, handles_held());
    let top = &raw const SECOND_STACK as u64 + STACK_BYTES as u64;
    page.set_result(0, status(&start_thread(2, second_thread, top)));
    let labels = labels_read();
    labels.fill(UNWRITTEN);
    let number = [76u64];
    let mut answer = [UNWRITTEN; WORDS];
    let mut taken = [NO_HANDLE; 2];
    let mut arguments = Call {
        send: message(&number, &[]),
        reply: buffer(&mut answer, &mut taken),
        reply_length: PENDING,
        reply_capability_count: PENDING,
        stamp: asking_unwritten(&mut labels[..ASKED]),
    };
    page.set(slot::STAGE, 1);
    let result = unit::call(1, &mut arguments);
    page.set_result(1, status(&result));
    page.set_result(2, arguments.reply_length);
    page.set_result(3, written(&answer, &taken) + labels.iter().filter(|&&label| label != UNWRITTEN).count() as u64);
    page.set_result(8, arguments.stamp.unit);
    labels.fill(UNWRITTEN);
    match own_stamp(&mut labels[..ASKED]) {
        Ok(stamp) => {
            page.set_result(4, 0);
            page.set_result(5, stamp.labels);
        }
        Err(refusal) => page.set_result(4, refusal as u64),
    }
    let wrote = labels.iter().filter(|&&label| label != UNWRITTEN).count();
    page.set_result(6, wrote as u64);
    page.set_result(7, (wrote == 256 && labels[..256] == THEN_HELD) as u64);
    page.set_result(15, handles_held());
    page.set(slot::STAGE, DONE);
    idle()
}

extern "C" fn second_thread() -> ! {
    let page = Page(ROLE_PAGE);
    let mut number = [0u64; 1];
    let mut arguments = Receive {
        buffer: buffer(&mut number, &mut []),
        length: 0,
        capability_count: 0,
        reply: NO_HANDLE,
        stamp: Stamp::empty(),
    };
    let result = receive(3, &mut arguments);
    page.set_result(10, status(&result));
    page.set_result(11, arguments.stamp.labels);
    page.set_result(12, status(&reply_numbers(arguments.reply, &[REPLIED])));
    page.set_result(13, match own_stamp(&mut []) {
        Ok(stamp) => stamp.labels,
        Err(_) => PENDING - 1,
    });
    page.set_result(14, 1);
    idle()
}

// ---- t ---------------------------------------------------------------------------------------

fn test(own: UnitFacts) -> ! {
    set_console(first::CONSOLE);
    let mut t = T::new(own.id);
    // BS-38, in which `t` itself waits in `receive`, comes last: should a unit never call, the
    // lines of the others are written already. BS-39 comes before it, so that `b`'s id is no
    // small number.
    let scenarios: [(&str, fn(&mut T) -> Outcome); 18] = [
        ("BS-40 [holds]", bs_40_holds),
        ("BS-40 [does not hold]", bs_40_does_not),
        ("BS-44 [the label 7, 7]", bs_44_accepted),
        ("BS-44 [no label, 7]", bs_44_less),
        ("BS-44 [the label 7, 7, 9]", bs_44_cleared_for_more),
        ("BS-44 [the labels 7 and 8, 7]", bs_44_beyond_clearance),
        ("BS-45 [holds]", bs_45_holds),
        ("BS-45 [does not hold]", bs_45_does_not),
        ("BS-41", bs_41),
        ("BS-42", bs_42),
        ("BS-43", bs_43),
        ("BS-75", bs_75),
        ("BS-49", bs_49),
        ("BS-76", bs_76),
        ("BS-37", bs_37),
        ("BS-39", bs_39),
        ("BS-38", bs_38),
        ("", own_labels),
    ];
    for (name, scenario) in scenarios {
        let outcome = scenario(&mut t);
        t.clean();
        match outcome {
            Ok(()) if name.is_empty() => {}
            Ok(()) => println!("{name}: passed"),
            Err(why) if name.is_empty() => println!("stamp: {why}"),
            Err(why) => println!("{name}: FAILED: {why}"),
        }
    }
    println!("stamp: done");
    exit()
}

/// `t` holds no label when all is done: no scenario was judged by a `t` that had one.
fn own_labels(t: &mut T) -> Outcome {
    let mut labels = [UNWRITTEN; 4];
    let own = need!("t's stamp", own_stamp(&mut labels));
    if own.labels != 0 || own.unit != t.id {
        fail!("t, unit {}, reads its own stamp as unit {} with {} labels, the first {}", t.id, own.unit, own.labels, labels[0]);
    }
    println!("stamp: t, unit {}, holds no label when all is done", t.id);
    Ok(())
}

/// A lineage identity, to be read.
struct Text<'a>(&'a [u8]);

impl fmt::Display for Text<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        use fmt::Write as _;
        f.write_char('"')?;
        for &byte in self.0 {
            f.write_char(if byte.is_ascii_graphic() || byte == b' ' { byte as char } else { '?' })?;
        }
        f.write_char('"')
    }
}

/// A stamp as a unit wrote it into its page (`record_stamp`).
#[derive(Clone, Copy)]
struct Seen {
    page: Page,
    at: usize,
}

impl Seen {
    fn unit(&self) -> u64 {
        self.page.get(self.at)
    }

    fn lineage_length(&self) -> u64 {
        self.page.get(self.at + 1)
    }

    fn lineage(&self) -> [u8; 64] {
        let mut bytes = [0u8; 64];
        for n in 0..8 {
            bytes[8 * n..8 * n + 8].copy_from_slice(&self.page.get(self.at + 2 + n).to_le_bytes());
        }
        bytes
    }

    /// How many labels the stamp says, and how many places for a label were written.
    fn labels(&self) -> (u64, u64) {
        (self.page.get(self.at + 10), self.page.get(self.at + 11))
    }

    fn label(&self, n: usize) -> u64 {
        self.page.get(self.at + 13 + n)
    }

    /// The bytes after the lineage identity are zeros (abi::Stamp): the unit handed the kernel
    /// a stamp in which they were not.
    fn zeros_after(&self, what: &str) -> Outcome {
        let (length, bytes) = (self.lineage_length(), self.lineage());
        if let Some(at) = ((length as usize).min(64)..64).find(|&n| bytes[n] != 0) {
            fail!(
                "{what} has the byte {:#04x} at offset {at} of its lineage identity, which is {length} bytes long: the bytes after the identity are to be zeros",
                bytes[at]
            );
        }
        Ok(())
    }

    /// The stamp names this unit, where one is given.
    fn of(&self, what: &str, unit: u64) -> Outcome {
        self.zeros_after(what)?;
        if self.unit() != unit {
            fail!("{what} carries the unit id {}, not {unit}", self.unit() as i64);
        }
        Ok(())
    }

    /// The stamp carries this lineage identity: its length and each byte.
    fn named(&self, what: &str, lineage: &[u8]) -> Outcome {
        self.zeros_after(what)?;
        let (length, bytes) = (self.lineage_length(), self.lineage());
        if length != lineage.len() as u64 || bytes[..lineage.len()] != *lineage {
            fail!(
                "{what} carries the lineage identity {} of {} bytes, not {} of {}",
                Text(&bytes[..(length as usize).min(64)]),
                length as i64,
                Text(lineage),
                lineage.len()
            );
        }
        Ok(())
    }

    /// The stamp carries these labels, four at most, and no other was written.
    fn labelled(&self, what: &str, labels: &[u64]) -> Outcome {
        self.zeros_after(what)?;
        let (count, written) = self.labels();
        let same = (0..labels.len()).all(|n| self.label(n) == labels[n]);
        if count != labels.len() as u64 || written != count || !same {
            fail!(
                "{what} carries {} labels, {} of them written: {} {} {} {}; it was to carry {} and no other: {:?} ({} is a place not written)",
                count as i64,
                written,
                self.label(0),
                self.label(1),
                self.label(2),
                self.label(3),
                labels.len(),
                labels,
                UNWRITTEN
            );
        }
        Ok(())
    }

    /// The stamp says `count` labels, and those written are the first `written` of 1, 2, 3….
    fn counted(&self, what: &str, count: u64, written: u64) -> Outcome {
        self.zeros_after(what)?;
        let (says, wrote) = self.labels();
        if says != count || wrote != written || self.page.get(self.at + 12) != 1 {
            fail!(
                "{what} says {} labels and {} were written, which {} 1, 2, 3… in order (the first four: {} {} {} {}); it was to say {count} and write the labels 1 to {written} alone",
                says as i64,
                wrote,
                if self.page.get(self.at + 12) == 1 { "are" } else { "are not" },
                self.label(0),
                self.label(1),
                self.label(2),
                self.label(3)
            );
        }
        Ok(())
    }
}

/// The steps `t` writes for a unit, and the page they are in.
struct Script {
    memory: u64,
    page: Page,
    ops: usize,
}

impl Script {
    fn new(t: &mut T) -> Result<Script, Why> {
        let (memory, page) = t.page(role::SCRIPT)?;
        for n in 0..OPS * 3 {
            page.set(SCRIPT + n, 0);
        }
        for n in 0..OPS * RECORD_WORDS {
            page.set(RECORD + n, PENDING);
        }
        Ok(Script { memory, page, ops: 0 })
    }

    /// Adds a step: its place, which is the unit's stage while it does it.
    fn op(&mut self, what: u64, a: u64, b: u64) -> usize {
        let n = self.ops;
        assert!(n < OPS);
        self.page.set(SCRIPT + 3 * n, what);
        self.page.set(SCRIPT + 3 * n + 1, a);
        self.page.set(SCRIPT + 3 * n + 2, b);
        self.ops += 1;
        n
    }

    fn pass(&self) -> Pass {
        Pass { handle: self.memory, rights: PAGE_RIGHTS }
    }

    /// A word of what the step observed.
    fn word(&self, op: usize, word: usize) -> u64 {
        self.page.get(RECORD + op * RECORD_WORDS + word)
    }

    fn seen(&self, op: usize, from: usize) -> Seen {
        Seen { page: self.page, at: RECORD + op * RECORD_WORDS + from }
    }

    fn go(&self, level: u64) {
        self.page.set(slot::GO, level);
    }

    /// Describes a unit at `base` for `op::CREATE`: created from the creator's handle 1.
    fn describe(&self, base: usize, lineage: &[u8], name_lineage: u64, labels: &[u64], clearance: &[u64], pass: u64) {
        let page = self.page;
        for n in 0..SPEC_WORDS {
            page.set(base + n, 0);
        }
        page.set(base + spec::IMAGE, 1);
        page.set(base + spec::QUOTA, CHILD_QUOTA);
        page.set(base + spec::SHARE, CHILD_SHARE);
        page.set(base + spec::LINEAGE_LENGTH, lineage.len() as u64);
        let bytes = padded(lineage);
        for n in 0..8 {
            let mut word = [0u8; 8];
            word.copy_from_slice(&bytes[8 * n..8 * n + 8]);
            page.set(base + spec::LINEAGE + n, u64::from_le_bytes(word));
        }
        page.set(base + spec::NAME_LINEAGE, name_lineage);
        page.set(base + spec::LABEL_COUNT, labels.len() as u64);
        for (n, &label) in labels.iter().enumerate() {
            page.set(base + spec::LABELS + n, label);
        }
        page.set(base + spec::CLEARANCE_COUNT, clearance.len() as u64);
        for (n, &label) in clearance.iter().enumerate() {
            page.set(base + spec::CLEARANCE + n, label);
        }
        page.set(base + spec::PASS_COUNT, pass);
    }
}

/// How `t` creates a unit: from its own image, with the quota of every unit here.
#[derive(Clone, Copy)]
struct Make<'a> {
    share: u64,
    /// Named with `t`'s `name-lineage`, if not empty; else the unit has `t`'s, which is empty.
    lineage: &'a [u8],
    labels: &'a [u64],
    clearance: &'a [u64],
    fault: u64,
}

/// A unit with no label, cleared for nothing.
const PLAIN: Make<'static> = Make { share: SHARE, lineage: &[], labels: &[], clearance: &[], fault: NO_HANDLE };

fn make_unkept(how: &Make, pass: &[Pass]) -> Result<u64, Refusal> {
    create_unit(&CreateUnit {
        image: first::IMAGE,
        quota: QUOTA,
        share: how.share,
        lineage: how.lineage.as_ptr() as u64,
        lineage_length: how.lineage.len() as u64,
        name_lineage: if how.lineage.is_empty() { NO_HANDLE } else { first::NAME_LINEAGE },
        labels: how.labels.as_ptr() as u64,
        label_count: how.labels.len() as u64,
        clearance: how.clearance.as_ptr() as u64,
        clearance_count: how.clearance.len() as u64,
        fault: how.fault,
        pass: pass.as_ptr() as u64,
        pass_count: pass.len() as u64,
    })
}

/// Creates a unit: its handle and its id.
fn make(t: &mut T, name: &str, how: &Make, pass: &[Pass]) -> Result<(u64, u64), Why> {
    let handle = match make_unkept(how, pass) {
        Ok(handle) => handle,
        Err(refusal) => fail!(
            "create-unit for {name}, with {} labels and a clearance of {}, was refused {}",
            how.labels.len(),
            how.clearance.len(),
            refusal.name()
        ),
    };
    t.keep_unit(handle);
    match facts_of(handle) {
        Ok(facts) => Ok((handle, facts.id)),
        Err(refusal) => fail!("t's read-unit on {name} was refused {}", refusal.name()),
    }
}

fn expect(what: &str, reported: u64, expected: u64) -> Outcome {
    if reported != expected {
        fail!("{what}: {}, not {}", status_name(reported), status_name(expected));
    }
    Ok(())
}

/// Waits for a unit to come to step `stage` of what it does, or beyond.
fn reached(t: &T, name: &str, page: Page, stage: u64) -> Outcome {
    if !t.wait(START_WAIT, || page.get(slot::STAGE) >= stage)? {
        fail!(
            "{name} did not come to step {stage} of what it does within {} ms of t's running: it is at step {}",
            START_WAIT / MILLISECOND,
            page.get(slot::STAGE)
        );
    }
    Ok(())
}

/// Waits until the unit is at step `stage`, in which it waits in a call or a receive, and the
/// kernel says that a thread of it waits (`UnitFacts::waiting`).
fn still(t: &T, name: &str, handle: u64, page: Page, stage: usize) -> Outcome {
    let stage = stage as u64;
    reached(t, name, page, stage)?;
    let waits = t.waiting(handle, || page.get(slot::STAGE) != stage)?;
    if page.get(slot::STAGE) != stage {
        fail!("{name} does not wait at step {stage} of what it does: it went on to step {}", page.get(slot::STAGE));
    }
    if !waits {
        fail!("{name} does not wait at step {stage} of what it does: the kernel says that none of its threads waits in a call or a receive");
    }
    Ok(())
}

/// The unit waits on at step `stage`: it is at that step and the kernel says that a thread of
/// it waits.
fn waits_on(t: &T, name: &str, handle: u64, page: Page, stage: usize, after: &str) -> Outcome {
    let waits = t.waiting(handle, || page.get(slot::STAGE) != stage as u64)?;
    if page.get(slot::STAGE) != stage as u64 {
        fail!("{name} did not wait on in its receive after {after}: it went on to step {}", page.get(slot::STAGE));
    }
    if !waits {
        fail!("{name} did not wait on in its receive after {after}: the kernel says that none of its threads waits in a call or a receive");
    }
    Ok(())
}

/// A call a unit made was refused, and nothing of a reply reached it.
fn refused(who: &str, script: &Script, op: usize, refusal: Refusal) -> Outcome {
    let returned = script.word(op, 0);
    if returned != refusal as u64 {
        fail!("{who}: {}, not {}", status_name(returned), refusal.name());
    }
    let stamp = script.seen(op, CARRIED);
    if script.word(op, 1) != PENDING || script.word(op, 2) != PENDING || script.word(op, 4) != 0 || stamp.unit() != PENDING {
        fail!(
            "{who} was refused {}, and something of a reply arrived: its length reads {:#x} and its capabilities {:#x}, {} places of the reply buffer were written, and the reply's stamp reads unit {:#x}",
            refusal.name(),
            script.word(op, 1),
            script.word(op, 2),
            script.word(op, 4),
            stamp.unit()
        );
    }
    Ok(())
}

/// A call a unit made was replied to: one word in 8 bytes and nothing else, stamped as the
/// replier's with these labels.
fn answered(who: &str, script: &Script, op: usize, from: u64, labels: &[u64]) -> Outcome {
    expect(who, script.word(op, 0), 0)?;
    if script.word(op, 1) != 8 || script.word(op, 2) != 0 || script.word(op, 3) != REPLIED || script.word(op, 4) != 1 {
        fail!(
            "{who} returned a reply of {} bytes and {} capabilities that starts {:#x}, {} places of the reply buffer written; the reply is {REPLIED:#x} alone in 8 bytes",
            script.word(op, 1) as i64,
            script.word(op, 2) as i64,
            script.word(op, 3),
            script.word(op, 4)
        );
    }
    let stamp = script.seen(op, CARRIED);
    stamp.of(who, from)?;
    stamp.labelled(who, labels)
}

/// A unit received a call: this number in 8 bytes and nothing else, stamped as the caller's
/// with these labels.
fn got(who: &str, script: &Script, op: usize, number: u64, from: u64, labels: &[u64]) -> Outcome {
    expect(who, script.word(op, 0), 0)?;
    if script.word(op, 1) != 8 || script.word(op, 2) != 0 || script.word(op, 3) != number || script.word(op, 4) != 1 {
        fail!(
            "{who} gave a message of {} bytes and {} capabilities that starts {:#x}, {} places of the buffer written, stamped unit {}; it was to give {number:#x} alone in 8 bytes, from unit {from}",
            script.word(op, 1) as i64,
            script.word(op, 2) as i64,
            script.word(op, 3),
            script.word(op, 4),
            script.seen(op, CARRIED).unit() as i64
        );
    }
    let stamp = script.seen(op, CARRIED);
    stamp.of(who, from)?;
    stamp.labelled(who, labels)
}

/// A unit that is to receive nothing of a message that is refused. It has no label.
struct Sink {
    script: Script,
    before: usize,
    stamp: usize,
    receive: usize,
    reply: usize,
    stamp_after: usize,
    after: usize,
}

impl Sink {
    /// Its steps: it counts the free slots of its table and reads its stamp, receives on
    /// handle 1 and replies, and reads its stamp and counts the free slots again.
    fn new(t: &mut T) -> Result<Sink, Why> {
        let mut script = Script::new(t)?;
        let before = script.op(op::HANDLES, 0, 0);
        let stamp = script.op(op::STAMP, 4, 0);
        let receive = script.op(op::RECEIVE, 1, 0);
        let reply = script.op(op::REPLY, 1, NO_HANDLE);
        let stamp_after = script.op(op::STAMP, 4, 0);
        let after = script.op(op::HANDLES, 0, 0);
        Ok(Sink { script, before, stamp, receive, reply, stamp_after, after })
    }

    /// It received nothing of `of`, which was refused: what it then received is the call of
    /// the unit `marker`, whole and alone, and it holds no label and no handle it had not.
    fn nothing(&self, t: &T, who: &str, of: &str, marker: &Script, marker_id: u64) -> Outcome {
        let (script, op) = (&self.script, self.receive);
        marker.go(1);
        if !t.wait(START_WAIT, || script.page.get(slot::STAGE) == DONE)? {
            fail!(
                "after {of} {who} did not receive the call a unit without labels then made: it is at step {} of what it does, its receive {}",
                script.page.get(slot::STAGE),
                status_name(script.word(op, 0))
            );
        }
        expect(&named(who, "'s receive"), script.word(op, 0), 0)?;
        let stamp = script.seen(op, CARRIED);
        let whole = script.word(op, 1) == 8 && script.word(op, 2) == 0 && script.word(op, 3) == MARKER && script.word(op, 4) == 1;
        if !whole || stamp.unit() != marker_id || script.word(op, 5) == NO_HANDLE {
            fail!(
                "{who} received something of {of}: the first message it received has {} bytes and {} capabilities, starts {:#x}, wrote {} places of the buffer, is stamped unit {} and came {}; the call made after has 8 bytes, none, is {MARKER:#x} alone, from unit {marker_id}",
                script.word(op, 1) as i64,
                script.word(op, 2) as i64,
                script.word(op, 3),
                script.word(op, 4),
                stamp.unit() as i64,
                if script.word(op, 5) == NO_HANDLE { "with no reply handle, as a fault message does" } else { "with a reply handle" }
            );
        }
        stamp.labelled(&named(who, "'s stamp on the call made after"), &[])?;
        expect(&named(who, "'s reply to the call made after"), script.word(self.reply, 0), 0)?;
        expect(&named(who, "'s read of its stamp before"), script.word(self.stamp, 0), 0)?;
        expect(&named(who, "'s read of its stamp after"), script.word(self.stamp_after, 0), 0)?;
        script.seen(self.stamp, STAMPED).labelled(&named(who, "'s own stamp before"), &[])?;
        script.seen(self.stamp_after, STAMPED).labelled(&named(who, "'s own stamp after, a label gained:"), &[])?;
        if script.word(self.after, 0) != script.word(self.before, 0) {
            fail!(
                "{who} received something of {of}: {} slots of its capability table were free before and {} after",
                script.word(self.before, 0),
                script.word(self.after, 0)
            );
        }
        Ok(())
    }
}

/// `name` followed by `rest`.
fn named(name: &str, rest: &str) -> Named {
    let mut named = Named { bytes: [0; 64], used: 0 };
    for &byte in name.as_bytes().iter().chain(rest.as_bytes()) {
        if named.used < named.bytes.len() {
            named.bytes[named.used] = byte;
            named.used += 1;
        }
    }
    named
}

struct Named {
    bytes: [u8; 64],
    used: usize,
}

impl core::ops::Deref for Named {
    type Target = str;
    fn deref(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.used]).unwrap_or("?")
    }
}

/// The unit without labels that calls `endpoint` once told to, after a message was refused.
fn marker(t: &mut T, endpoint: u64, clearance: &[u64]) -> Result<(Script, u64), Why> {
    let mut script = Script::new(t)?;
    script.op(op::GO, 1, 0);
    script.op(op::CALL, 1, MARKER);
    let (_, id) = make(
        t,
        "the unit that calls after the refusal",
        &Make { clearance, ..PLAIN },
        &[script.pass(), Pass { handle: endpoint, rights: right::CALL }],
    )?;
    Ok((script, id))
}

fn bs_40_holds(t: &mut T) -> Outcome {
    bs_40(t, true)
}

fn bs_40_does_not(t: &mut T) -> Outcome {
    bs_40(t, false)
}

/// BS-40, one row. `a` creates `b` naming "job-9/n9/9": through its `name-lineage` capability
/// if it holds one, else with no handle. `b`'s stamp is read twice: by `b` itself, and by `a`
/// on a call `b` makes to it. A row in which `a` holds none goes on, beyond the wording: `a`
/// creates naming the identity through a handle for a memory object and through one that names
/// nothing, and both must be refused.
fn bs_40(t: &mut T, holds: bool) -> Outcome {
    let endpoint = t.endpoint()?;
    let mut b = Script::new(t)?;
    let b_stamp = b.op(op::STAMP, 4, 0);
    let b_call = b.op(op::CALL, 1, 40);
    let mut a = Script::new(t)?;
    let a_stamp = a.op(op::STAMP, 4, 0);
    let a_creates = a.op(op::CREATE, SPEC as u64, 0);
    let a_receives = a.op(op::RECEIVE, 3, 0);
    a.op(op::REPLY, 1, NO_HANDLE);
    a.describe(SPEC, NAMED, if holds { 4 } else { NO_HANDLE }, &[], &[], 2);
    let mut others = [0usize; 2];
    if !holds {
        for (n, handle) in [0u64, EMPTY].into_iter().enumerate() {
            let base = SPEC + (n + 1) * SPEC_WORDS;
            others[n] = a.op(op::CREATE, base as u64, 0);
            a.describe(base, NAMED, handle, &[], &[], 0);
        }
    }
    let pass = [
        a.pass(),
        Pass { handle: first::IMAGE, rights: right::READ },
        b.pass(),
        Pass { handle: endpoint, rights: right::CALL | right::RECEIVE },
        Pass { handle: first::NAME_LINEAGE, rights: 0 },
    ];
    let (a_unit, id_a) = make(t, "a", &Make { lineage: A_LINEAGE, ..PLAIN }, &pass[..if holds { 5 } else { 4 }])?;
    reached(t, "a", a.page, a_receives as u64)?;
    expect("a's read of its stamp", a.word(a_stamp, 0), 0)?;
    a.seen(a_stamp, STAMPED).of("a's own stamp", id_a)?;
    a.seen(a_stamp, STAMPED).named("a's own stamp", A_LINEAGE)?;
    expect("a's create-unit for b, naming \"job-9/n9/9\"", a.word(a_creates, 0), 0)?;
    reached(t, "b", b.page, DONE)?;
    reached(t, "a", a.page, DONE)?;
    let identity = if holds { NAMED } else { A_LINEAGE };
    expect("b's read of its stamp", b.word(b_stamp, 0), 0)?;
    let own = b.seen(b_stamp, STAMPED);
    own.named("b's own stamp", identity)?;
    if own.unit() == id_a || own.unit() == t.id {
        fail!("b's own stamp carries the unit id {}; a is unit {id_a} and t unit {}", own.unit(), t.id);
    }
    expect("a's receive of b's call", a.word(a_receives, 0), 0)?;
    let carried = a.seen(a_receives, CARRIED);
    carried.named("the stamp on b's call to a", identity)?;
    carried.of("the stamp on b's call to a", own.unit())?;
    expect("b's call to a", b.word(b_call, 0), 0)?;
    let replied = b.seen(b_call, CARRIED);
    replied.of("the stamp on a's reply to b", id_a)?;
    replied.named("the stamp on a's reply to b", A_LINEAGE)?;
    if !holds {
        for (n, through) in ["a handle for a memory object", "a handle that names nothing"].into_iter().enumerate() {
            if a.word(others[n], 0) == 0 {
                fail!("a's create-unit naming a lineage identity through {through} was accepted");
            }
        }
        match facts_of(a_unit) {
            Ok(facts) if facts.created == 1 => {}
            Ok(facts) => fail!("a created b alone, and t reads {} units it created", facts.created),
            Err(refusal) => fail!("t's read-unit on a was refused {}", refusal.name()),
        }
    }
    Ok(())
}

fn bs_44_accepted(t: &mut T) -> Outcome {
    bs_44(t, &[7], &[7], None)
}

fn bs_44_less(t: &mut T) -> Outcome {
    bs_44(t, &[], &[7], Some(Refusal::NotCleared))
}

fn bs_44_cleared_for_more(t: &mut T) -> Outcome {
    bs_44(t, &[7], &[7, 9], Some(Refusal::NotCleared))
}

fn bs_44_beyond_clearance(t: &mut T) -> Outcome {
    bs_44(t, &[7, 8], &[7], Some(Refusal::NotCleared))
}

/// BS-44, one row. An accepted `b` reads its own stamp, which must carry the labels asked, and
/// its clearance is tried by two calls: one from a unit with the label 7, which `b` must
/// receive, and one from a unit with the label 8, which `a` is cleared for and `b` must not
/// be: it is refused `not-cleared`, and `b` receives nothing of it. A refused `b` must not
/// have been created: `a` then has created no unit and given no quota.
fn bs_44(t: &mut T, labels: &[u64], clearance: &[u64], outcome: Option<Refusal>) -> Outcome {
    let to_b = t.endpoint()?;
    let mut b = Script::new(t)?;
    let b_stamp = b.op(op::STAMP, 4, 0);
    let b_first = b.op(op::RECEIVE, 1, 0);
    let b_replies = b.op(op::REPLY, 1, NO_HANDLE);
    let b_second = b.op(op::RECEIVE, 1, 0);
    b.op(op::REPLY, 1, NO_HANDLE);
    let b_last = b.op(op::STAMP, 4, 0);
    let mut a = Script::new(t)?;
    let a_stamp = a.op(op::STAMP, 4, 0);
    let a_creates = a.op(op::CREATE, SPEC as u64, 0);
    // t holds no capability for b; a does, and reads for t whether b waits.
    let a_told = a.op(op::GO, 1, 0);
    let a_reads = a.op(op::WAITING, a_creates as u64, 0);
    a.describe(SPEC, &[], NO_HANDLE, labels, clearance, 2);
    let (a_unit, _) = make(
        t,
        "a",
        &Make { labels: &[7], clearance: &[7, 8], ..PLAIN },
        &[
            a.pass(),
            Pass { handle: first::IMAGE, rights: right::READ },
            b.pass(),
            Pass { handle: to_b, rights: right::CALL | right::RECEIVE },
        ],
    )?;
    reached(t, "a", a.page, a_told as u64)?;
    expect("a's read of its stamp", a.word(a_stamp, 0), 0)?;
    a.seen(a_stamp, STAMPED).labelled("a's own stamp", &[7])?;
    let facts = need!("t's read-unit on a", facts_of(a_unit));
    let returned = a.word(a_creates, 0);
    match outcome {
        None => {
            if returned != 0 {
                fail!("a's create-unit with the labels {labels:?} and the clearance {clearance:?}: {}, not accepted", status_name(returned));
            }
            reached(t, "b", b.page, b_first as u64)?;
            expect("b's read of its stamp", b.word(b_stamp, 0), 0)?;
            b.seen(b_stamp, STAMPED).labelled("b's own stamp", labels)?;
            if facts.created != 1 {
                fail!("a's create-unit was accepted, and t reads {} units a created", facts.created);
            }
            let id_b = b.seen(b_stamp, STAMPED).unit();
            // b is cleared for 7: it receives the call of a unit with the label 7.
            let call = Pass { handle: to_b, rights: right::CALL };
            let mut with_7 = Script::new(t)?;
            let calls_7 = with_7.op(op::CALL, 1, 7);
            let (_, id_7) =
                make(t, "the unit with the label 7", &Make { labels: &[7], clearance: &[7], ..PLAIN }, &[with_7.pass(), call])?;
            reached(t, "the unit with the label 7", with_7.page, DONE)?;
            answered("the call to b of a unit with the label 7", &with_7, calls_7, id_b, &[7])?;
            got("b's receive of the call of a unit with the label 7", &b, b_first, 7, id_7, &[7])?;
            expect("b's reply", b.word(b_replies, 0), 0)?;
            // And for 7 alone: not for 8, which a is cleared for.
            reached(t, "b", b.page, b_second as u64)?;
            let (d, id_d) = marker(t, to_b, &[7])?;
            let mut with_8 = Script::new(t)?;
            let calls_8 = with_8.op(op::CALL, 1, 8);
            make(t, "the unit with the label 8", &Make { labels: &[8], clearance: &[7, 8], ..PLAIN }, &[with_8.pass(), call])?;
            reached(t, "the unit with the label 8", with_8.page, DONE)?;
            refused(
                "the call to b of a unit with the label 8, for which b is not to be cleared,",
                &with_8,
                calls_8,
                Refusal::NotCleared,
            )?;
            a.go(1);
            reached(t, "a", a.page, DONE)?;
            expect("a's read-unit on b", a.word(a_reads, 0), 0)?;
            if a.word(a_reads, 1) == 0 || b.page.get(slot::STAGE) != b_second as u64 {
                fail!(
                    "b did not wait on in its receive after the call of the unit with the label 8 was refused: it is at step {}, and a reads {} of its threads waiting",
                    b.page.get(slot::STAGE),
                    a.word(a_reads, 1)
                );
            }
            d.go(1);
            reached(t, "b", b.page, DONE)?;
            got(
                "b's receive after the call of the unit with the label 8, which is to be the call a unit without labels then made,",
                &b,
                b_second,
                MARKER,
                id_d,
                &[],
            )?;
            b.seen(b_last, STAMPED).labelled("b's own stamp at the end", &[7])?;
        }
        Some(refusal) => {
            if returned != refusal as u64 {
                fail!(
                    "a's create-unit with the labels {labels:?} and the clearance {clearance:?}: {}, not {}",
                    status_name(returned),
                    refusal.name()
                );
            }
            if facts.created != 0 || facts.given != 0 {
                fail!(
                    "a's create-unit was refused {}, and t reads {} units a created and {} bytes of quota it gave",
                    refusal.name(),
                    facts.created,
                    facts.given
                );
            }
        }
    }
    Ok(())
}

fn bs_45_holds(t: &mut T) -> Outcome {
    let to_c = t.endpoint()?;
    let for_7 = need!("t's create-declassify for the label 7", create_declassify(first::DECLASSIFY, 7));
    t.keep(for_7);
    let mut c = Script::new(t)?;
    let c_receives = c.op(op::RECEIVE, 1, 0);
    let c_replies = c.op(op::REPLY, 1, NO_HANDLE);
    let (_, id_c) = make(t, "c", &PLAIN, &[c.pass(), Pass { handle: to_c, rights: right::RECEIVE }])?;
    let mut a = Script::new(t)?;
    let before = a.op(op::STAMP, 4, 0);
    let for_another = a.op(op::CREATE_DECLASSIFY, 2, 8);
    let for_the_same = a.op(op::CREATE_DECLASSIFY, 2, 7);
    let drops = a.op(op::DECLASSIFY, 2, 7);
    let after = a.op(op::STAMP, 4, 0);
    let calls = a.op(op::CALL, 1, 45);
    let (_, id_a) = make(
        t,
        "a",
        &Make { labels: &[7], clearance: &[7], ..PLAIN },
        &[a.pass(), Pass { handle: to_c, rights: right::CALL }, Pass { handle: for_7, rights: 0 }],
    )?;
    reached(t, "a", a.page, DONE)?;
    a.seen(before, STAMPED).labelled("a's own stamp before the drop", &[7])?;
    if a.word(for_another, 0) == 0 {
        fail!("a made a declassify capability for the label 8 from the one for the label 7");
    }
    expect("a's create-declassify for the label 7, from the capability for 7", a.word(for_the_same, 0), 0)?;
    expect("a's drop of the label 7, through the capability for 7", a.word(drops, 0), 0)?;
    a.seen(after, STAMPED).labelled("a's own stamp after the drop", &[])?;
    expect("a's call to c after the drop", a.word(calls, 0), 0)?;
    reached(t, "c", c.page, DONE)?;
    answered("a's call to c after the drop", &a, calls, id_c, &[])?;
    got("c's receive of a's call", &c, c_receives, 45, id_a, &[])?;
    expect("c's reply", c.word(c_replies, 0), 0)
}

/// BS-45, the row in which `a` holds no declassify capability for 7. It holds one for 8, made
/// by `t` from its own: the drop through a handle that names nothing is refused
/// `no-capability`, as the row says; beyond the wording, the drop through the capability for
/// 8 is refused `no-right` and takes nothing away, and that capability does drop 8, which `a`
/// does not hold, changing nothing.
fn bs_45_does_not(t: &mut T) -> Outcome {
    let to_c = t.endpoint()?;
    let for_8 = need!("t's create-declassify for the label 8", create_declassify(first::DECLASSIFY, 8));
    t.keep(for_8);
    let c = Sink::new(t)?;
    let (c_unit, _) = make(t, "c", &PLAIN, &[c.script.pass(), Pass { handle: to_c, rights: right::RECEIVE }])?;
    still(t, "c", c_unit, c.script.page, c.receive)?;
    let (d, id_d) = marker(t, to_c, &[])?;
    let mut a = Script::new(t)?;
    let before = a.op(op::STAMP, 4, 0);
    let without = a.op(op::DECLASSIFY, EMPTY, 7);
    let with_another = a.op(op::DECLASSIFY, 2, 7);
    let after = a.op(op::STAMP, 4, 0);
    let calls = a.op(op::CALL, 1, 45);
    let its_own = a.op(op::DECLASSIFY, 2, 8);
    let last = a.op(op::STAMP, 4, 0);
    make(
        t,
        "a",
        &Make { labels: &[7], clearance: &[7], ..PLAIN },
        &[a.pass(), Pass { handle: to_c, rights: right::CALL }, Pass { handle: for_8, rights: 0 }],
    )?;
    reached(t, "a", a.page, DONE)?;
    a.seen(before, STAMPED).labelled("a's own stamp before the drop", &[7])?;
    expect("a's drop of the label 7, holding no capability for it", a.word(without, 0), Refusal::NoCapability as u64)?;
    expect("a's drop of the label 7 through a declassify capability for 8", a.word(with_another, 0), Refusal::NoRight as u64)?;
    a.seen(after, STAMPED).labelled("a's own stamp after the drops that were refused", &[7])?;
    refused("a's call to c", &a, calls, Refusal::NotCleared)?;
    expect("a's drop of the label 8, which it does not hold, through the capability for 8", a.word(its_own, 0), 0)?;
    a.seen(last, STAMPED).labelled("a's own stamp at the end", &[7])?;
    waits_on(t, "c", c_unit, c.script.page, c.receive, "a's call was refused")?;
    c.nothing(t, "c", "a's call, which was refused not-cleared", &d, id_d)
}

/// BS-41. `c` waits in `receive` first, and a second unit waits behind it on the same
/// endpoint: after `a`'s call is refused, the next call is received by `c`, still the first in
/// line, and the unit behind it has received nothing.
fn bs_41(t: &mut T) -> Outcome {
    let (to_b, to_c) = (t.endpoint()?, t.endpoint()?);
    let mut b = Script::new(t)?;
    let b_receives = b.op(op::RECEIVE, 1, 0);
    let b_replies = b.op(op::REPLY, 1, NO_HANDLE);
    let b_stamp = b.op(op::STAMP, 4, 0);
    let (_, id_b) = make(t, "b", &Make { clearance: &[7], ..PLAIN }, &[b.pass(), Pass { handle: to_b, rights: right::RECEIVE }])?;
    let c = Sink::new(t)?;
    let (c_unit, _) = make(t, "c", &PLAIN, &[c.script.pass(), Pass { handle: to_c, rights: right::RECEIVE }])?;
    still(t, "c", c_unit, c.script.page, c.receive)?;
    let mut behind = Script::new(t)?;
    let behind_receives = behind.op(op::RECEIVE, 1, 0);
    let (behind_unit, _) =
        make(t, "the unit behind c", &PLAIN, &[behind.pass(), Pass { handle: to_c, rights: right::RECEIVE }])?;
    still(t, "the unit that waits behind c", behind_unit, behind.page, behind_receives)?;
    let (d, id_d) = marker(t, to_c, &[])?;

    let mut a = Script::new(t)?;
    let held_before = a.op(op::HANDLES, 0, 0);
    let before = a.op(op::STAMP, 4, 0);
    let calls_b = a.op(op::CALL, 1, 41);
    let calls_c = a.op(op::CALL, 2, 42);
    let after = a.op(op::STAMP, 4, 0);
    let held_after = a.op(op::HANDLES, 0, 0);
    let (_, id_a) = make(
        t,
        "a",
        &Make { labels: &[7], clearance: &[7], ..PLAIN },
        &[a.pass(), Pass { handle: to_b, rights: right::CALL }, Pass { handle: to_c, rights: right::CALL }],
    )?;
    reached(t, "a", a.page, DONE)?;
    reached(t, "b", b.page, DONE)?;
    a.seen(before, STAMPED).labelled("a's own stamp", &[7])?;
    got("b's receive of a's call", &b, b_receives, 41, id_a, &[7])?;
    expect("b's reply", b.word(b_replies, 0), 0)?;
    b.seen(b_stamp, STAMPED).labelled("b's own stamp after it received a's call", &[7])?;
    answered("a's call to b", &a, calls_b, id_b, &[7])?;
    refused("a's call to c", &a, calls_c, Refusal::NotCleared)?;
    a.seen(after, STAMPED).labelled("a's own stamp after its calls", &[7])?;
    if a.word(held_after, 0) != a.word(held_before, 0) {
        fail!("{} slots of a's capability table were free before its calls and {} after", a.word(held_before, 0), a.word(held_after, 0));
    }
    waits_on(t, "c", c_unit, c.script.page, c.receive, "a's call was refused")?;
    c.nothing(t, "c", "a's call, which was refused not-cleared", &d, id_d)?;
    waits_on(t, "the unit behind c", behind_unit, behind.page, behind_receives, "c received the call made after the refusal")?;
    if behind.word(behind_receives, 0) != PENDING {
        fail!("the unit that waited behind c received a message: c was not the first in line after the refusal");
    }
    Ok(())
}

/// BS-42. Beyond the wording, `b`'s reply carries a capability with its 16 bytes: no
/// capability may reach `a` either.
fn bs_42(t: &mut T) -> Outcome {
    let endpoint = t.endpoint()?;
    let (gift, _) = t.memory(1)?;
    let mut b = Script::new(t)?;
    let b_held = b.op(op::HANDLES, 0, 0);
    let b_receives = b.op(op::RECEIVE, 1, 0);
    let b_replies = b.op(op::REPLY, 2, 2);
    let b_again = b.op(op::REPLY, 2, NO_HANDLE);
    let b_held_after = b.op(op::HANDLES, 0, 0);
    let b_stamp = b.op(op::STAMP, 4, 0);
    make(
        t,
        "b",
        &Make { labels: &[9], clearance: &[9], ..PLAIN },
        &[b.pass(), Pass { handle: endpoint, rights: right::RECEIVE }, Pass { handle: gift, rights: right::READ | right::MAP }],
    )?;
    let mut a = Script::new(t)?;
    let a_held = a.op(op::HANDLES, 0, 0);
    let a_calls = a.op(op::CALL, 1, 42);
    let a_stamp = a.op(op::STAMP, 4, 0);
    let a_held_after = a.op(op::HANDLES, 0, 0);
    let (_, id_a) = make(t, "a", &PLAIN, &[a.pass(), Pass { handle: endpoint, rights: right::CALL }])?;
    reached(t, "b", b.page, DONE)?;
    reached(t, "a", a.page, DONE)?;
    got("b's receive of a's call", &b, b_receives, 42, id_a, &[])?;
    refused("a's call to b", &a, a_calls, Refusal::NotCleared)?;
    expect("b's reply with 16 bytes and a capability", b.word(b_replies, 0), Refusal::NotCleared as u64)?;
    expect("b's second reply on the same reply handle", b.word(b_again, 0), Refusal::NoCapability as u64)?;
    if b.word(b_held_after, 0) != b.word(b_held, 0) {
        fail!(
            "b's reply handle is not spent: {} slots of b's capability table were free before it received and {} after its reply was refused",
            b.word(b_held, 0),
            b.word(b_held_after, 0)
        );
    }
    b.seen(b_stamp, STAMPED).labelled("b's own stamp", &[9])?;
    a.seen(a_stamp, STAMPED).labelled("a's own stamp after its call returned", &[])?;
    if a.word(a_held_after, 0) != a.word(a_held, 0) {
        fail!(
            "{} slots of a's capability table were free before its call and {} after it returned not-cleared",
            a.word(a_held, 0),
            a.word(a_held_after, 0)
        );
    }
    Ok(())
}

/// BS-43. Before it receives from `a`, `b` has no label and calls `c`, which is delivered.
/// Its second call to `c` is made while `c` does not receive, so that the call waits, or was
/// refused at once; `c` receives only then, and what it receives is not `b`'s call.
fn bs_43(t: &mut T) -> Outcome {
    let (to_b, to_c) = (t.endpoint()?, t.endpoint()?);
    let mut c = Script::new(t)?;
    let c_first = c.op(op::RECEIVE, 1, 0);
    c.op(op::REPLY, 1, NO_HANDLE);
    let c_told = c.op(op::GO, 1, 0);
    let c_second = c.op(op::RECEIVE, 1, 0);
    c.op(op::REPLY, 1, NO_HANDLE);
    let c_stamp = c.op(op::STAMP, 4, 0);
    let (_, id_c) = make(t, "c", &PLAIN, &[c.pass(), Pass { handle: to_c, rights: right::RECEIVE }])?;
    let mut b = Script::new(t)?;
    let b_before = b.op(op::STAMP, 4, 0);
    let b_calls = b.op(op::CALL, 2, 1);
    let b_receives = b.op(op::RECEIVE, 1, 0);
    let b_replies = b.op(op::REPLY, 1, NO_HANDLE);
    let b_after = b.op(op::STAMP, 4, 0);
    let b_calls_again = b.op(op::CALL, 2, 2);
    let b_last = b.op(op::STAMP, 4, 0);
    let (b_unit, id_b) = make(
        t,
        "b",
        &Make { clearance: &[7], ..PLAIN },
        &[b.pass(), Pass { handle: to_b, rights: right::RECEIVE }, Pass { handle: to_c, rights: right::CALL }],
    )?;
    let (d, id_d) = marker(t, to_c, &[])?;
    reached(t, "b", b.page, b_receives as u64)?;
    reached(t, "c", c.page, c_told as u64)?;
    let mut a = Script::new(t)?;
    let a_calls = a.op(op::CALL, 1, 43);
    let (_, id_a) =
        make(t, "a", &Make { labels: &[7], clearance: &[7], ..PLAIN }, &[a.pass(), Pass { handle: to_b, rights: right::CALL }])?;
    still(t, "b", b_unit, b.page, b_calls_again)?;
    c.go(1);
    reached(t, "b", b.page, DONE)?;
    reached(t, "a", a.page, DONE)?;
    b.seen(b_before, STAMPED).labelled("b's own stamp before it received", &[])?;
    answered("b's call to c before it received from a", &b, b_calls, id_c, &[])?;
    got("c's receive of b's first call", &c, c_first, 1, id_b, &[])?;
    got("b's receive of a's call", &b, b_receives, 43, id_a, &[7])?;
    expect("b's reply to a", b.word(b_replies, 0), 0)?;
    answered("a's call to b", &a, a_calls, id_b, &[7])?;
    b.seen(b_after, STAMPED).of("b's own stamp after it received a's call", id_b)?;
    b.seen(b_after, STAMPED).labelled("b's own stamp after it received a's call", &[7])?;
    refused("b's call to c after it received from a", &b, b_calls_again, Refusal::NotCleared)?;
    b.seen(b_last, STAMPED).labelled("b's own stamp at the end", &[7])?;
    d.go(1);
    reached(t, "c", c.page, DONE)?;
    got("c's receive after b's call was refused, which is to be the call a unit without labels then made,", &c, c_second, MARKER, id_d, &[])?;
    c.seen(c_stamp, STAMPED).labelled("c's own stamp at the end", &[])
}

/// BS-75. `a`'s faults go to an endpoint of `t`'s that `c` receives on.
fn bs_75(t: &mut T) -> Outcome {
    let to_c = t.endpoint()?;
    let c = Sink::new(t)?;
    let (c_unit, _) = make(t, "c", &PLAIN, &[c.script.pass(), Pass { handle: to_c, rights: right::RECEIVE }])?;
    still(t, "c", c_unit, c.script.page, c.receive)?;
    let (d, id_d) = marker(t, to_c, &[])?;
    let mut a = Script::new(t)?;
    a.op(op::GO, 1, 0);
    let a_faults = a.op(op::FAULT, 0, 0);
    let (a_unit, id_a) = make(t, "a", &Make { labels: &[7], clearance: &[7], fault: to_c, ..PLAIN }, &[a.pass()])?;
    reached(t, "a", a.page, 0)?;
    let before = need!("t's read-unit on a", facts_of(a_unit));
    if before.state != unit::abi::state::RUNNING {
        fail!("a reads in state {} before it was told to fault", before.state);
    }
    a.go(1);
    if !t.wait(START_WAIT, || t.ended(a_unit, Some(id_a)))? {
        let now = facts_of(a_unit);
        fail!(
            "a has not ended {} ms of t's running after it was told to fault: {}; its read of an address it has not mapped {}",
            START_WAIT / MILLISECOND,
            match now {
                Ok(facts) if facts.state == unit::abi::state::FAULTED => "it reads as faulted",
                Ok(_) => "it reads as running",
                Err(_) => "t's read-unit on it is refused",
            },
            if a.word(a_faults, 0) == 1 { "returned" } else { "did not return" }
        );
    }
    waits_on(t, "c", c_unit, c.script.page, c.receive, "a faulted")?;
    c.nothing(t, "c", "a's fault message, which is not cleared", &d, id_d)?;
    let _ = id_a;
    Ok(())
}

const fn counted() -> [u64; ASKED] {
    let mut labels = [0; ASKED];
    let mut n = 0;
    while n < ASKED {
        labels[n] = n as u64 + 1;
        n += 1;
    }
    labels
}

/// The labels 1 to 300.
static COUNTED: [u64; ASKED] = counted();

/// BS-49. `b` reads its own stamp asking for up to 300 labels, and for up to 10, of which the
/// kernel is to write the first 10 and still say 256. Beyond the wording: the unit with the
/// label 5 takes `b`'s 256 labels with the reply, whose stamp carries them all; and a
/// `create-unit` with 257 labels is refused `over-quota` (FS-62).
fn bs_49(t: &mut T) -> Outcome {
    let most = LABELS_MOST as usize;
    let to_b = t.endpoint()?;
    let mut b = Script::new(t)?;
    let b_before = b.op(op::STAMP, ASKED as u64, 0);
    let b_few = b.op(op::STAMP, 10, 0);
    let b_held = b.op(op::HANDLES, 0, 0);
    let b_first = b.op(op::RECEIVE, 1, 0);
    b.op(op::REPLY, 1, NO_HANDLE);
    let b_second = b.op(op::RECEIVE, 1, 0);
    b.op(op::REPLY, 1, NO_HANDLE);
    let b_after = b.op(op::STAMP, ASKED as u64, 0);
    let b_held_after = b.op(op::HANDLES, 0, 0);
    let (b_unit, id_b) = make(
        t,
        "b",
        &Make { labels: &COUNTED[..most], clearance: &COUNTED, ..PLAIN },
        &[b.pass(), Pass { handle: to_b, rights: right::RECEIVE }],
    )?;
    let mut with_5 = Script::new(t)?;
    let calls_5 = with_5.op(op::CALL, 1, 5);
    let stamp_5 = with_5.op(op::STAMP, ASKED as u64, 0);
    let (_, id_5) = make(
        t,
        "the unit with the label 5",
        &Make { labels: &[5], clearance: &COUNTED, ..PLAIN },
        &[with_5.pass(), Pass { handle: to_b, rights: right::CALL }],
    )?;
    reached(t, "the unit with the label 5", with_5.page, DONE)?;
    still(t, "b", b_unit, b.page, b_second)?;
    let (d, id_d) = marker(t, to_b, &COUNTED)?;
    let mut with_257 = Script::new(t)?;
    let calls_257 = with_257.op(op::CALL, 1, 257);
    let stamp_257 = with_257.op(op::STAMP, 4, 0);
    make(
        t,
        "the unit with the label 257",
        &Make { labels: &[257], clearance: &COUNTED, ..PLAIN },
        &[with_257.pass(), Pass { handle: to_b, rights: right::CALL }],
    )?;
    reached(t, "the unit with the label 257", with_257.page, DONE)?;

    expect("b's read of its stamp", b.word(b_before, 0), 0)?;
    b.seen(b_before, STAMPED).of("b's own stamp", id_b)?;
    b.seen(b_before, STAMPED).counted("b's own stamp before the calls", LABELS_MOST, LABELS_MOST)?;
    b.seen(b_few, STAMPED).counted("b's own stamp, asked for 10 labels at most,", LABELS_MOST, 10)?;
    got("b's receive of the call of the unit with the label 5", &b, b_first, 5, id_5, &[5])?;
    expect("the call of the unit with the label 5", with_5.word(calls_5, 0), 0)?;
    with_5.seen(calls_5, CARRIED).of("the stamp on b's reply", id_b)?;
    with_5.seen(calls_5, CARRIED).counted("the stamp on b's reply", LABELS_MOST, LABELS_MOST)?;
    with_5.seen(stamp_5, STAMPED).counted("the own stamp of the unit with the label 5, after b's reply,", LABELS_MOST, LABELS_MOST)?;
    refused("the call of the unit with the label 257", &with_257, calls_257, Refusal::OverQuota)?;
    with_257.seen(stamp_257, STAMPED).labelled("the own stamp of the unit with the label 257", &[257])?;
    waits_on(t, "b", b_unit, b.page, b_second, "the call of the unit with the label 257 was refused")?;
    d.go(1);
    reached(t, "b", b.page, DONE)?;
    got(
        "b's receive after the second call was refused, which is to be the call a unit without labels then made,",
        &b,
        b_second,
        MARKER,
        id_d,
        &[],
    )?;
    expect("b's read of its stamp after the calls", b.word(b_after, 0), 0)?;
    b.seen(b_after, STAMPED).counted("b's own stamp after the calls", LABELS_MOST, LABELS_MOST)?;
    if b.word(b_held_after, 0) != b.word(b_held, 0) {
        fail!("{} slots of b's capability table were free before the calls and {} after", b.word(b_held, 0), b.word(b_held_after, 0));
    }

    let before = need!("t's read-unit on itself", facts_of(first::SELF));
    match make_unkept(&Make { labels: &COUNTED[..most + 1], clearance: &COUNTED, ..PLAIN }, &[]) {
        Err(Refusal::OverQuota) => {}
        Err(refusal) => fail!("t's create-unit with 257 labels was refused {}, not over-quota", refusal.name()),
        Ok(handle) => {
            let _ = end(handle);
            let _ = drop_capability(handle);
            fail!("t's create-unit with 257 labels was accepted");
        }
    }
    let after = need!("t's read-unit on itself", facts_of(first::SELF));
    if after.created != before.created || after.given != before.given {
        fail!(
            "t's create-unit with 257 labels was refused over-quota, and t's created units went from {} to {} and what it gave from {} to {}",
            before.created,
            after.created,
            before.given,
            after.given
        );
    }
    Ok(())
}

/// The labels `a` and the unit that calls its second thread are cleared for in BS-76: 1 to
/// 256, which `c` holds, and 301 to 356.
const fn cleared() -> [u64; 312] {
    let mut labels = [0; 312];
    let mut n = 0;
    while n < 312 {
        labels[n] = if n < 256 { n as u64 + 1 } else { n as u64 + 45 };
        n += 1;
    }
    labels
}

static CLEARED: [u64; 312] = cleared();

/// BS-76. `a`, with the labels 1 to 200, calls `c`, which has 1 to 256 and receives the call
/// but does not reply yet. A unit with the labels 301 to 356 then calls `a`'s second thread,
/// which receives it and replies: `a` holds 256 labels, 56 of which `c` does not. Only then
/// `c` replies: with the reply `a` would hold 312. `a` is cleared for all of them, so that
/// only the limit can refuse. `c` replies once more on the same handle, which must be spent.
fn bs_76(t: &mut T) -> Outcome {
    let (to_c, to_a) = (t.endpoint()?, t.endpoint()?);
    let mut c = Script::new(t)?;
    let c_receives = c.op(op::RECEIVE, 1, 0);
    let c_told = c.op(op::GO, 1, 0);
    let c_replies = c.op(op::REPLY, 1, NO_HANDLE);
    let c_again = c.op(op::REPLY, 1, NO_HANDLE);
    let c_stamp = c.op(op::STAMP, ASKED as u64, 0);
    let (_, id_c) = make(
        t,
        "c",
        &Make { labels: &COUNTED[..256], clearance: &COUNTED[..256], ..PLAIN },
        &[c.pass(), Pass { handle: to_c, rights: right::RECEIVE }],
    )?;
    let mut other = Script::new(t)?;
    other.op(op::GO, 1, 0);
    let other_calls = other.op(op::CALL, 1, 301);
    make(
        t,
        "the unit with the labels 301 to 356",
        &Make { labels: &THEN_HELD[200..], clearance: &CLEARED, ..PLAIN },
        &[other.pass(), Pass { handle: to_a, rights: right::CALL }],
    )?;
    let (memory, a) = t.page(role::TWO_THREADS)?;
    let (a_unit, id_a) = make(
        t,
        "a",
        &Make { labels: &COUNTED[..200], clearance: &CLEARED, ..PLAIN },
        &[
            Pass { handle: memory, rights: PAGE_RIGHTS },
            Pass { handle: to_c, rights: right::CALL },
            Pass { handle: ITSELF, rights: right::READ | right::CREATE },
            Pass { handle: to_a, rights: right::RECEIVE },
        ],
    )?;
    reached(t, "c", c.page, c_told as u64)?;
    expect("c's receive of a's call", c.word(c_receives, 0), 0)?;
    c.seen(c_receives, CARRIED).of("the stamp on a's call to c", id_a)?;
    c.seen(c_receives, CARRIED).counted("the stamp on a's call to c", 200, 200)?;
    expect("a's start-thread", a.result(0), 0)?;
    other.go(1);
    reached(t, "the unit with the labels 301 to 356", other.page, DONE)?;
    expect("the call to a's second thread", other.word(other_calls, 0), 0)?;
    if !t.wait(START_WAIT, || a.result(14) == 1)? {
        fail!("a's second thread did not come to the end of what it does: its receive {}", status_name(a.result(10)));
    }
    expect("the receive of a's second thread", a.result(10), 0)?;
    expect("the reply of a's second thread", a.result(12), 0)?;
    if a.result(11) != 56 || a.result(13) != LABELS_MOST {
        fail!(
            "the call a's second thread received is stamped with {} labels, and a then holds {}; it was to carry the 56 labels 301 to 356, and a to hold {LABELS_MOST}",
            a.result(11) as i64,
            a.result(13) as i64
        );
    }
    if !t.waiting(a_unit, || a.get(slot::STAGE) != 1)? || a.get(slot::STAGE) != 1 {
        fail!("a's call to c returned before c replied: {}", status_name(a.result(1)));
    }
    c.go(1);
    reached(t, "c", c.page, DONE)?;
    reached(t, "a", a, DONE)?;
    expect("c's reply, which would give a 312 labels", c.word(c_replies, 0), Refusal::OverQuota as u64)?;
    expect("c's second reply on the same reply handle", c.word(c_again, 0), Refusal::NoCapability as u64)?;
    c.seen(c_stamp, STAMPED).of("c's own stamp", id_c)?;
    c.seen(c_stamp, STAMPED).counted("c's own stamp after its reply was refused", LABELS_MOST, LABELS_MOST)?;
    expect("a's call to c", a.result(1), Refusal::OverQuota as u64)?;
    if a.result(2) != PENDING || a.result(3) != 0 || a.result(8) != PENDING {
        fail!(
            "a's call returned over-quota, and something of the reply arrived: its length reads {:#x}, {} places of the reply buffer and for labels were written, and the reply's stamp reads unit {:#x}",
            a.result(2),
            a.result(3),
            a.result(8)
        );
    }
    expect("a's read of its stamp", a.result(4), 0)?;
    if a.result(5) != LABELS_MOST || a.result(6) != LABELS_MOST || a.result(7) != 1 {
        fail!(
            "a's own stamp after its call returned says {} labels and {} were written, which {} 1 to 200 and 301 to 356 in order; it was to carry those {LABELS_MOST} alone",
            a.result(5) as i64,
            a.result(6),
            if a.result(7) == 1 { "are" } else { "are not" }
        );
    }
    if a.result(15) != a.result(9) {
        fail!(
            "{} slots of a's capability table were free before its call and {} after it returned over-quota",
            a.result(9),
            a.result(15)
        );
    }
    Ok(())
}

/// Follows a unit that counts what it does until it is at stage 2, giving up once `t` has
/// run `STALL` with the count unchanged: whether it came to stage 2.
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

const PARTS: [&str; 8] = [
    "a system call was refused",
    "the unit id",
    "the length of the lineage identity",
    "a byte of the lineage identity",
    "the number of labels",
    "a label",
    "a place beyond the labels, which was written",
    "a byte after the lineage identity, where zeros are to be,",
];

const PLACES: [&str; 8] = [
    "the stamp on a call it received",
    "the stamp on a reply it received",
    "its own stamp",
    "its drop of the other's label",
    "its call",
    "its receive",
    "its reply",
    "the number a message carried",
];

/// BS-37. Beyond the wording, each of the two holds a declassify capability for the other's
/// label and drops that label before one step in four, so that the labels a stamp is to carry
/// change through all the 10,000 calls: without it both hold 7 and 9 from the first reply on.
fn bs_37(t: &mut T) -> Outcome {
    let mut labels = [UNWRITTEN; 4];
    let own = need!("t's read of its own stamp", own_stamp(&mut labels));
    if own.unit != t.id || own.lineage_length != 0 || own.labels != 0 || labels[0] != UNWRITTEN {
        fail!(
            "t, unit {}, reads its own stamp as unit {} with a lineage identity of {} bytes and {} labels; it is the first unit, with the identity of length 0 and no label",
            t.id,
            own.unit,
            own.lineage_length,
            own.labels
        );
    }
    let seed = t.time()? | 1;
    println!("stamp: BS-37 seed {seed}");
    let (to_a, to_b) = (t.endpoint()?, t.endpoint()?);
    let for_9 = need!("t's create-declassify for the label 9", create_declassify(first::DECLASSIFY, 9));
    t.keep(for_9);
    let for_7 = need!("t's create-declassify for the label 7", create_declassify(first::DECLASSIFY, 7));
    t.keep(for_7);
    let (memory_a, page_a) = t.page(role::PAIR)?;
    let (memory_b, page_b) = t.page(role::PAIR)?;
    for (who, page) in [page_a, page_b].into_iter().enumerate() {
        page.set(slot::PARAMETER, who as u64);
        page.set(slot::PARAMETER + 1, seed);
        page.set(slot::PARAMETER + 2, CALLS);
    }
    let (_, id_a) = make(
        t,
        "a",
        &Make { share: WORK_SHARE, lineage: A_LINEAGE, labels: &[7], clearance: &[7, 9], fault: NO_HANDLE },
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: to_a, rights: right::RECEIVE },
            Pass { handle: to_b, rights: right::CALL },
            Pass { handle: for_9, rights: 0 },
        ],
    )?;
    let (_, id_b) = make(
        t,
        "b",
        &Make { share: WORK_SHARE, lineage: B_LINEAGE, labels: &[9], clearance: &[7, 9], fault: NO_HANDLE },
        &[
            Pass { handle: memory_b, rights: PAGE_RIGHTS },
            Pass { handle: to_b, rights: right::RECEIVE },
            Pass { handle: to_a, rights: right::CALL },
            Pass { handle: for_7, rights: 0 },
        ],
    )?;
    for (page, own, other) in [(page_a, id_a, id_b), (page_b, id_b, id_a)] {
        page.set(slot::PARAMETER + 3, own);
        page.set(slot::PARAMETER + 4, other);
        page.set(slot::GO, 1);
    }
    let done = follow(t, page_a, 2)? && follow(t, page_b, 2)?;
    for (name, page) in [("a", page_a), ("b", page_b)] {
        if page.result(0) != 0 && page.result(0) != PENDING {
            let (place, part) = (page.result(2) as usize, page.result(3) as usize);
            fail!(
                "{} things were not as they were to be for {name} (a is unit {id_a}, b unit {id_b}); the first at step {} of {CALLS}, in {}: {} was {} and was to be {}{}",
                page.result(0),
                page.result(1),
                PLACES[place.min(7)],
                PARTS[part.min(7)],
                page.result(4) as i64,
                page.result(5) as i64,
                if part == 0 { " (a refusal's number)" } else { "" }
            );
        }
    }
    if !done {
        fail!(
            "a came to step {} of {CALLS} and b to step {} when neither went on for {} s of t's running",
            page_a.get(slot::COUNT),
            page_b.get(slot::COUNT),
            STALL / SECOND
        );
    }
    let (made, received) = ([page_a.result(6), page_b.result(6)], [page_a.result(7), page_b.result(7)]);
    let carried = [page_a.result(8) + page_b.result(8), page_a.result(9) + page_b.result(9)];
    println!(
        "stamp: BS-37: of {CALLS} calls a made {} and b {}; {} calls were stamped with one label and {} with two, and each reply with its replier's",
        made[0], made[1], carried[0], carried[1]
    );
    if made[0] + made[1] != CALLS || received[0] != made[1] || received[1] != made[0] {
        fail!(
            "a made {} calls and received {}, b made {} and received {}: not {CALLS} calls, each received by the other",
            made[0],
            received[0],
            made[1],
            received[1]
        );
    }
    if made[0] == 0 || made[1] == 0 || carried[0] == 0 || carried[1] == 0 {
        fail!("the seed gave no call by one of the two, or none stamped with one label, or none with two");
    }
    Ok(())
}

/// Heapsort.
fn sort(ids: &mut [u64]) {
    fn sift(ids: &mut [u64], mut root: usize, end: usize) {
        loop {
            let mut child = 2 * root + 1;
            if child >= end {
                return;
            }
            if child + 1 < end && ids[child] < ids[child + 1] {
                child += 1;
            }
            if ids[root] >= ids[child] {
                return;
            }
            ids.swap(root, child);
            root = child;
        }
    }
    let count = ids.len();
    for start in (0..count / 2).rev() {
        sift(ids, start, count);
    }
    for end in (1..count).rev() {
        ids.swap(0, end);
        sift(ids, 0, end);
    }
}

/// BS-39. Each unit is created, read for its id, ended and dropped before the next: one that
/// does nothing, so that it does not end by itself before `t` ends it. `t`'s own id is among
/// the ids compared.
fn bs_39(t: &mut T) -> Outcome {
    let (_, at) = t.memory(((UNITS + 1) * 8).div_ceil(PAGE as usize) as u64)?;
    // SAFETY: the memory was mapped there just now, readable and writable, that many words.
    let ids = unsafe { core::slice::from_raw_parts_mut(at as *mut u64, UNITS + 1) };
    let (memory, _) = t.page(role::IDLE)?;
    let pass = [Pass { handle: memory, rights: PAGE_RIGHTS }];
    let started = t.time()?;
    for n in 0..UNITS {
        let handle = match make_unkept(&Make { share: 1, ..PLAIN }, &pass) {
            Ok(handle) => handle,
            Err(refusal) => fail!("create-unit {} of {UNITS} was refused {}", n + 1, refusal.name()),
        };
        ids[n] = match facts_of(handle) {
            Ok(facts) => facts.id,
            Err(refusal) => fail!("t's read-unit on unit {} of {UNITS} was refused {}", n + 1, refusal.name()),
        };
        if let Err(refusal) = end(handle) {
            fail!("t's end of unit {} of {UNITS} was refused {}", n + 1, refusal.name());
        }
        if let Err(refusal) = drop_capability(handle) {
            fail!("t's drop of the handle of unit {} of {UNITS} was refused {}", n + 1, refusal.name());
        }
    }
    let took = t.time()?.wrapping_sub(started);
    ids[UNITS] = t.id;
    let (first_id, last_id) = (ids[0], ids[UNITS - 1]);
    sort(ids);
    println!(
        "stamp: BS-39: {UNITS} units created and ended in {} ms of t's processor time; the first had the id {first_id}, the last {last_id}, the lowest is {} and the highest {}",
        took / MILLISECOND,
        ids[0],
        ids[UNITS]
    );
    let mut twice = 0u64;
    let mut which = 0u64;
    for n in 1..ids.len() {
        if ids[n] == ids[n - 1] {
            if twice == 0 {
                which = ids[n];
            }
            twice += 1;
        }
    }
    if twice != 0 {
        fail!(
            "{twice} times an id among those of the {UNITS} units and t's own was one already returned; the lowest such is {which}{}",
            if which == t.id { ", which is t's own" } else { "" }
        );
    }
    Ok(())
}

/// BS-38, twice: `a` ends once by `exit` with `b`'s id as every argument, and once by
/// starting a thread at `b`'s id.
fn bs_38(t: &mut T) -> Outcome {
    bs_38_ending(t, last::EXIT)?;
    t.clean();
    bs_38_ending(t, last::THREAD)
}

fn bs_38_ending(t: &mut T, how: u64) -> Outcome {
    let ending = if how == last::EXIT { "ends by exit" } else { "ends by a thread started at b's id" };
    let (to_b, from_c) = (t.endpoint()?, t.endpoint()?);
    let (spare, _) = t.memory(1)?;
    let (dots, _) = t.memory(1)?;
    let faults = t.faults()?;

    // b, whose id is to be no handle of a: a table has 1,024 slots.
    let (memory_b, page_b) = t.page(role::CHECKER)?;
    let pass_b = [Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: to_b, rights: right::RECEIVE }];
    let how_b = Make { lineage: B_LINEAGE, ..PLAIN };
    let mut tried = 0;
    let (b_unit, id_b) = loop {
        let handle = need!("create-unit for b", make_unkept(&how_b, &pass_b));
        let id = need!("t's read-unit on b", facts_of(handle)).id;
        if id >= 1024 {
            t.keep_unit(handle);
            break (handle, id);
        }
        let _ = end(handle);
        let _ = drop_capability(handle);
        tried += 1;
        if tried > 2048 {
            fail!("t created {tried} units and none had an id of 1024 or more, which is no handle: the last had {id}");
        }
    };

    let (memory_c, page_c) = t.page(role::LOOPER)?;
    make(t, "the unit that calls a", &PLAIN, &[Pass { handle: memory_c, rights: PAGE_RIGHTS }, Pass { handle: from_c, rights: right::CALL }])?;

    let (memory_a, page_a) = t.page(role::STAMPLESS)?;
    page_a.set(slot::PARAMETER + 2, how);
    let (a_unit, id_a) = make(
        t,
        "a",
        &Make { lineage: A_LINEAGE, fault: faults.endpoint, ..PLAIN },
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: to_b, rights: right::CALL },
            Pass { handle: ITSELF, rights: right::READ | right::CREATE },
            Pass { handle: spare, rights: PAGE_RIGHTS },
            Pass { handle: first::IMAGE, rights: right::READ },
            Pass { handle: from_c, rights: right::RECEIVE },
            Pass { handle: first::DECLASSIFY, rights: 0 },
            Pass { handle: first::CONSOLE, rights: right::WRITE },
            Pass { handle: dots, rights: PAGE_RIGHTS },
        ],
    )?;
    page_a.set(slot::PARAMETER, id_a);
    page_a.set(slot::PARAMETER + 1, id_b);
    page_b.set(slot::PARAMETER, id_b);
    page_b.set(slot::PARAMETER + 1, id_a);
    page_c.set(slot::PARAMETER + 1, id_a);
    for page in [page_b, page_c, page_a] {
        page.set(slot::GO, 1);
    }

    let done = follow(t, page_a, 2)?;
    let stamps = |page: Page, name: &str, what: &str| -> Outcome {
        if page.result(0) != 0 && page.result(0) != PENDING {
            fail!(
                "{} stamps {name} received from a were not a's (a is unit {id_a} with the lineage identity {}, b unit {id_b}); the first, on {what} {}: {} was {} and was to be {}",
                page.result(0),
                Text(A_LINEAGE),
                page.result(1),
                PARTS[(page.result(2) as usize).min(7)],
                page.result(3) as i64,
                page.result(4) as i64
            );
        }
        Ok(())
    };
    stamps(page_b, "b", "call")?;
    stamps(page_c, "the unit that calls a", "reply")?;
    if page_a.result(2) != 0 {
        fail!(
            "{} times a's own stamp was not its own after a system call with b's id as an argument; the first after call {} with the id as argument {} (100 and more: a word of the structure)",
            page_a.result(2),
            page_a.result(3),
            page_a.result(4)
        );
    }
    if !done {
        fail!(
            "a went no further for {} s of t's running: it had sent {} of {MESSAGES} messages and made {} system calls, and was about to make call {} with b's id as argument {} (100 and more: a word of the structure)",
            STALL / SECOND,
            page_a.get(slot::COUNT).min(MESSAGES),
            page_a.result(6),
            page_a.get(slot::CURRENT),
            page_a.get(slot::CURRENT + 1)
        );
    }
    if page_a.result(0) != 0 || page_a.result(11) != 0 {
        fail!(
            "{} of a's {MESSAGES} messages whose bytes are b's stamp were refused, the first {}; and {} of those it sent between its system calls",
            page_a.result(0),
            status_name(page_a.result(1)),
            page_a.result(11)
        );
    }
    if page_b.get(slot::COUNT) < MESSAGES + page_a.result(7).min(1) || page_b.result(5) != 0 || page_b.result(7) != 0 {
        fail!(
            "b received {} messages, {} of them not holding the bytes a sent, and {} of its receives were refused; a sent {MESSAGES} and more",
            page_b.get(slot::COUNT),
            page_b.result(5),
            page_b.result(7)
        );
    }
    if page_b.result(6) != 0 {
        fail!("{} times b's own stamp was not its own while a tried to pass for it", page_b.result(6));
    }
    if page_c.get(slot::COUNT) == 0 || page_a.result(5) != 0 {
        fail!(
            "the unit that calls a received {} replies, {} of its calls refused; a could not receive {} times",
            page_c.get(slot::COUNT),
            page_c.result(5),
            page_a.result(5)
        );
    }
    if page_a.result(10) != 0 {
        fail!("{} times a's read-unit on itself gave another id than {id_a}", page_a.result(10));
    }
    for (name, handle, id) in [("a", a_unit, id_a), ("b", b_unit, id_b)] {
        match facts_of(handle) {
            Ok(facts) if facts.id == id => {}
            Ok(facts) => fail!("t read {name} as unit {id} before a's system calls and reads it as unit {} after", facts.id),
            Err(refusal) => fail!("t's read-unit on {name} after a's system calls was refused {}", refusal.name()),
        }
    }
    println!(
        "stamp: BS-38 ({ending}): a made {} system calls with b's id, {id_b}, as an argument, of which {} were accepted; b received {} messages stamped as a's and the unit that calls a {} replies",
        page_a.result(6),
        page_a.result(7),
        page_b.get(slot::COUNT),
        page_c.get(slot::COUNT)
    );

    // The last.
    page_a.set(slot::GO, 2);
    reached(t, "a", page_a, 3)?;
    if how == last::THREAD {
        let refused = || page_a.result(8) != PENDING && page_a.result(8) != 0;
        match t.fault_of("a", &faults, a_unit, refused)? {
            Some(arrived) => {
                let stamp = arrived.stamp;
                if arrived.unit != id_a || judge(&stamp, &[UNWRITTEN; 4], id_a, A_LINEAGE, 0).is_some() {
                    fail!(
                        "a started a thread at b's id, {id_b}, and faulted; its fault message names unit {} and is stamped unit {} with the lineage identity {} and {} labels; a is unit {id_a} with {}",
                        arrived.unit,
                        stamp.unit,
                        Text(&stamp.lineage[..(stamp.lineage_length as usize).min(64)]),
                        stamp.labels,
                        Text(A_LINEAGE)
                    );
                }
                println!("stamp: BS-38 ({ending}): the thread was started and a faulted; its fault message is stamped as a's");
                return Ok(());
            }
            None if refused() => {
                println!("stamp: BS-38 ({ending}): start-thread at b's id was refused {}", status_name(page_a.result(8)));
            }
            None => fail!("a started a thread at b's id, {id_b}, an address it has not mapped: start-thread {}, and no fault message came", status_name(page_a.result(8))),
        }
    }
    if !t.wait(START_WAIT, || t.ended(a_unit, Some(id_a)))? {
        fail!(
            "a called exit with b's id as every argument and has not ended {} ms of t's running after{}",
            START_WAIT / MILLISECOND,
            if page_a.result(9) == 1 { ": exit returned" } else { "" }
        );
    }
    Ok(())
}
