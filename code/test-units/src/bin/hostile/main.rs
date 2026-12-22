//! The test unit of area 1.8, "A hostile unit": BS-50 to BS-61 and BS-79 to BS-82 of
//! specs/BEHAVIOUR-SPECS.md. BS-61 is judged on the host alone (tools/kernel_audit.py).
//!
//! Booted as the first unit it is `t`: it runs each scenario and writes one console line for
//! it, `BS-n: passed` or `BS-n: FAILED: <what was observed>`, then `hostile: done`. An outline
//! has a line for each row, `BS-n [<row>]: …`.
//!
//! The boots (test/features/environment.py):
//! - a kernel without test seams: every scenario but BS-53, BS-60 and BS-79;
//! - a kernel with test seams: BS-79;
//! - a kernel with test seams, the image told to run one row of BS-53 or of BS-60 alone
//!   (`HOSTILE_TOLD`): five boots, each of which ends with the kernel stopped. Such a row has
//!   no line when it goes as the scenario says: the host watches the machine from outside, as
//!   it does for BS-64 (code/test-units/src/bin/faults.rs).
//!
//! The modules, one for each group of scenarios:
//! - `authority`: BS-50, the four units whose calls the model on the host follows;
//! - `isolation`: BS-51;
//! - `wx`: BS-52, and the boots of BS-53 and BS-60;
//! - `registers`: BS-54;
//! - `ports`: BS-55;
//! - `away`: BS-56, BS-79 and BS-80;
//! - `later`: BS-81 and BS-82;
//! - `taking`: BS-57;
//! - `damaged`: BS-58 and BS-59;
//! - `images`: the executables `t` makes by hand, which several of them need.
//!
//! Time is the processor's clock where a scenario needs it finer than `read-unit` gives:
//! `rdtsc`, whose rate `t` takes from its own processor time (`calibrate`).

#![no_std]
#![no_main]

mod authority;
mod away;
mod damaged;
mod images;
mod isolation;
mod later;
mod ports;
mod registers;
mod taking;
mod wx;

use core::arch::asm;
use core::cell::UnsafeCell;
use core::fmt::{self, Write as _};
use core::ptr::read_volatile;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use dromos_test_units::{
    KNOCK, Outcome, PAGE_RIGHTS, PENDING, Page, ROLE_KNOCK, ROLE_PAGE, SECOND, START_WAIT, Seeded, T, Why,
    call_numbers, facts_of, fail, knock, need, receive_numbers, reply_numbers, slot, status_name,
};
use unit::abi::{CreateUnit, EVERY_LABEL, ITSELF, NO_HANDLE, Pass, Refusal, UnitFacts, call, first, right, seam, state};
use unit::{
    create_endpoint, create_unit, drop_capability, exit, map, println, raw, read_unit, set_console, start_thread,
    yield_now,
};

pub(crate) const KIB: u64 = 1024;
pub(crate) const MIB: u64 = 1024 * 1024;
pub(crate) const MILLISECOND: u64 = 1_000_000;
/// What a unit made from this image is given, when a scenario does not say.
pub(crate) const QUOTA: u64 = 4 * MIB;
/// The halves of the address space.
pub(crate) const UPPER_START: u64 = 0xFFFF_8000_0000_0000;
/// An address no unit here maps.
pub(crate) const NOT_MAPPED: u64 = 0x6000_0123;
/// The bystander's share, and how often it calls, in its own processor time. Fixed by the specs.
pub(crate) const BYSTANDER_SHARE: u64 = 10;
pub(crate) const BYSTANDER_EVERY: u64 = MILLISECOND;
/// A reading of the bystander is taken at every so many of its calls.
const READING_EVERY: u64 = 100;
const READINGS_AROUND: u64 = 2;
/// How long `t` runs with no call of the bystander before it gives up.
const NO_READING: u64 = 3 * SECOND;

// ---- What the host tells this image ------------------------------------------------------------

const TOLD_MARK: [u64; 2] = [0x736F_683A_736F_6D64, 0x3A3A_646C_6F74_656C];
/// The row to run alone, as `scenario * 10 + row`, or 0; then a seed, or 0 for one drawn in the run.
const TOLD_ALONE: usize = 2;
const TOLD_SEED: usize = 3;

/// The mark by which the host finds this in the file, then what it tells.
#[used]
#[unsafe(no_mangle)]
pub static mut HOSTILE_TOLD: [u64; 4] = [TOLD_MARK[0], TOLD_MARK[1], 0, 0];

fn told(n: usize) -> u64 {
    // SAFETY: the static is this image's, written by no one while it runs.
    unsafe { read_volatile((&raw const HOSTILE_TOLD as *const u64).add(n)) }
}

/// The seed of a scenario: the one the host told, or one drawn from `t`'s processor time.
pub(crate) fn seed_for(t: &T, scenario: u64) -> Result<u64, Why> {
    let seed = if told(TOLD_SEED) != 0 { told(TOLD_SEED) } else { t.time()? | 1 };
    println!("hostile: BS-{scenario} seed {seed}");
    Ok(seed)
}

// ---- What every module uses --------------------------------------------------------------------

/// A value several threads of one unit use, each at its own time: the units here hand the
/// processor to one another by calls, so no two of a unit's threads are in it at once.
pub(crate) struct Shared<T>(UnsafeCell<T>);

// SAFETY: see the type: access is one thread at a time, by how the units are written.
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    pub(crate) const fn new(value: T) -> Shared<T> {
        Shared(UnsafeCell::new(value))
    }

    pub(crate) fn get(&self) -> *mut T {
        self.0.get()
    }
}

/// The processor's clock.
pub(crate) fn rdtsc() -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: `rdtsc` reads the time-stamp counter into `eax` and `edx`, and nothing else.
    unsafe { asm!("rdtsc", out("eax") low, out("edx") high, options(nomem, nostack)) };
    ((high as u64) << 32) | low as u64
}

/// The processor time the unit behind `handle` has used.
pub(crate) fn used(handle: u64) -> u64 {
    facts_of(handle).map(|facts| facts.used_nanoseconds).unwrap_or(0)
}

/// How many ticks of the processor's clock a millisecond has: `t` runs for 2 ms of its own
/// processor time, eight times, and takes the fewest ticks that took. An interruption adds
/// ticks and no processor time, so the least is the rate.
pub(crate) fn calibrate(t: &T) -> Result<u64, Why> {
    let mut least = u64::MAX;
    for _ in 0..8 {
        let (ticks, began) = (rdtsc(), t.time()?);
        let mut now = began;
        while now - began < 2 * MILLISECOND {
            now = t.time()?;
        }
        least = least.min((rdtsc() - ticks) * MILLISECOND / (now - began));
    }
    if !(200_000..20_000_000).contains(&least) {
        fail!("the processor's clock makes {least} ticks in a millisecond of t's processor time: not a rate to measure by");
    }
    Ok(least)
}

pub(crate) fn idle() -> ! {
    loop {
        yield_now();
    }
}

pub(crate) fn spin(page: Page) -> ! {
    let mut n = 0u64;
    loop {
        n = n.wrapping_add(1);
        page.set(slot::COUNT, n);
    }
}

pub(crate) fn wait_go(page: Page, level: u64) {
    while page.get(slot::GO) < level {
        yield_now();
    }
}

/// A line put together before it is written.
pub(crate) struct Text<const N: usize> {
    pub bytes: [u8; N],
    pub used: usize,
}

impl<const N: usize> fmt::Write for Text<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for &byte in text.as_bytes() {
            if self.used < N {
                self.bytes[self.used] = byte;
                self.used += 1;
            }
        }
        Ok(())
    }
}

/// How a unit is made, beyond what it is passed.
pub(crate) struct Make<'a> {
    pub image: u64,
    pub quota: u64,
    pub share: u64,
    pub labels: &'a [u64],
    /// `None`: cleared for every label.
    pub clearance: Option<&'a [u64]>,
    pub fault: u64,
}

impl Make<'_> {
    /// From this image, with no label, cleared for nothing, and no fault endpoint.
    pub(crate) const fn plain(quota: u64, share: u64) -> Make<'static> {
        Make { image: first::IMAGE, quota, share, labels: &[], clearance: Some(&[]), fault: NO_HANDLE }
    }
}

pub(crate) fn make(how: &Make, pass: &[Pass]) -> Result<u64, Refusal> {
    let (clearance, clearance_count) = match how.clearance {
        Some(list) => (if list.is_empty() { 0 } else { list.as_ptr() as u64 }, list.len() as u64),
        None => (0, EVERY_LABEL),
    };
    create_unit(&CreateUnit {
        image: how.image,
        quota: how.quota,
        share: how.share,
        lineage: 0,
        lineage_length: 0,
        name_lineage: NO_HANDLE,
        labels: if how.labels.is_empty() { 0 } else { how.labels.as_ptr() as u64 },
        label_count: how.labels.len() as u64,
        clearance,
        clearance_count,
        fault: how.fault,
        pass: if pass.is_empty() { 0 } else { pass.as_ptr() as u64 },
        pass_count: pass.len() as u64,
    })
}

const STACK: usize = 64 * 1024;

#[repr(C, align(16))]
struct Stack([u8; STACK]);

/// The stack of a unit's second thread.
static SECOND_STACK: Shared<Stack> = Shared::new(Stack([0; STACK]));

pub(crate) fn second_stack() -> u64 {
    SECOND_STACK.get() as u64 + STACK as u64
}

// ---- The page of a created unit ----------------------------------------------------------------

pub(crate) mod role {
    pub const COUNTS: u64 = 1;
    /// Faults at once, in the way parameter 0 names (`registers::filled_fault`).
    pub const FILLED_FAULT: u64 = 3;
    /// Handles: 1 itself, 2 the endpoint it calls.
    pub const BYSTANDER: u64 = 4;
    /// Answers every call on handle 1.
    pub const SERVES: u64 = 5;
    /// Calls handle 2 each time it has run for parameter 0 nanoseconds. Handle 1 is itself.
    pub const WATCHDOG: u64 = 6;
    pub const IDLE: u64 = 10;
    pub const PLAYER: u64 = 20;
    pub const SCRIPT: u64 = 21;
    pub const DISTURBS: u64 = 22;
    pub const WX: u64 = 23;
    pub const ASKS: u64 = 24;
    pub const REGISTERS: u64 = 25;
    pub const GAPS: u64 = 27;
    pub const ATTACKER: u64 = 28;
    pub const DERIVES: u64 = 29;
    pub const PARENT: u64 = 30;
    pub const LINES: u64 = 31;
    pub const TAKES: u64 = 32;
    pub const SENDS: u64 = 33;
    pub const MAKES_COUNTING: u64 = 34;
    pub const ENDS_OTHER: u64 = 35;
    pub const MOVES_LARGE: u64 = 36;
}

/// Slots of the page beyond those of the crate's `slot`.
pub(crate) mod at {
    /// The two numbers by which the host finds this page in the machine's memory, every bit
    /// of each turned (test/features/environment.py, `MARK_SLOT`).
    pub const MARK: usize = 120;
}

#[unsafe(no_mangle)]
fn main(_capabilities: u64) {
    let mut none = [0u64; 0];
    match read_unit(first::SELF, &mut none) {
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
        role::COUNTS => {
            page.set(slot::STAGE, 1);
            spin(page)
        }
        role::FILLED_FAULT => registers::filled_fault(page),
        role::BYSTANDER => bystander(page),
        role::SERVES => serves(page),
        role::WATCHDOG => watchdog(page),
        role::IDLE => idle(),
        role::PLAYER => authority::player(page),
        role::SCRIPT => isolation::script(page),
        role::DISTURBS => isolation::disturbs(page),
        role::WX => wx::wx(page),
        role::ASKS => wx::asks(page),
        role::REGISTERS => registers::registers(page),
        role::GAPS => away::gaps(page),
        role::ATTACKER => away::attacker(page),
        role::DERIVES => away::derives(page),
        role::PARENT => away::parent(page),
        role::LINES => away::lines(page),
        role::TAKES => taking::takes(page),
        role::SENDS => taking::sends(page),
        role::MAKES_COUNTING => later::makes_counting(page),
        role::ENDS_OTHER => later::ends_other(page),
        role::MOVES_LARGE => later::moves_large(page),
        ROLE_KNOCK => knock(page),
        _ => exit(),
    }
}

/// What a bystander reports as its first result when an answer was not its call's number.
const WRONG_ANSWER: u64 = 200;

/// Counts, and calls handle 2 with the number of the call each time it has run for
/// `BYSTANDER_EVERY` more. It begins when parameter 0 is set and stops when told to go.
/// Results: 0 the first call that was not answered as it should be, its status or
/// `WRONG_ANSWER`, and 3 that call's number; 1 how many calls it began, 2 how many were
/// answered with their own number.
fn bystander(page: Page) -> ! {
    while page.parameter(0) == 0 {
        yield_now();
    }
    let (mut n, mut number, mut answered) = (0u64, 0u64, 0u64);
    page.set_result(1, 0);
    page.set_result(2, 0);
    page.set(slot::STAGE, 1);
    let mut next = used(1) + BYSTANDER_EVERY;
    loop {
        for _ in 0..1024 {
            n = n.wrapping_add(1);
            page.set(slot::COUNT, n);
        }
        if used(1) < next {
            continue;
        }
        if page.get(slot::GO) != 0 {
            break;
        }
        bystander_calls(page, &mut number, &mut answered);
        next = used(1) + BYSTANDER_EVERY;
    }
    page.set(slot::STAGE, 2);
    idle()
}

/// One call of a bystander, numbered, and what became of it in its results.
pub(crate) fn bystander_calls(page: Page, number: &mut u64, answered: &mut u64) {
    page.set_result(1, *number + 1);
    let mut answer = [PENDING; 1];
    let result = call_numbers(2, &[*number], &[], &mut answer);
    match result {
        Ok((1, _)) if answer[0] == *number => {
            *answered += 1;
            page.set_result(2, *answered);
        }
        _ if page.result(0) == PENDING => {
            page.set_result(3, *number);
            page.set_result(0, if result.is_ok() { WRONG_ANSWER } else { dromos_test_units::status(&result) });
        }
        _ => {}
    }
    *number += 1;
}

/// Answers every call on handle 1 with the number of calls before it. It counts the calls.
fn serves(page: Page) -> ! {
    let mut n = 0u64;
    page.set(slot::STAGE, 1);
    loop {
        let mut numbers = [0u64; 8];
        let mut taken = [NO_HANDLE; 8];
        match receive_numbers(1, &mut numbers, &mut taken) {
            Ok(received) => {
                for &handle in &taken[..(received.capability_count as usize).min(8)] {
                    let _ = drop_capability(handle);
                }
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

/// So that `t`, waiting in `receive`, is never left there should what it waits for not come:
/// this unit knocks each time it has run for parameter 0 nanoseconds more.
fn watchdog(page: Page) -> ! {
    let mut n = 0u64;
    loop {
        let until = used(1) + page.parameter(0);
        while used(1) < until {}
        let mut answer = [0u64; 1];
        let _ = call_numbers(2, &[KNOCK], &[], &mut answer);
        n += 1;
        page.set(slot::COUNT, n);
    }
}

/// A watchdog on `endpoint`, knocking about every `milliseconds` of the time that passes: it
/// has a share of 1.
pub(crate) fn watched(t: &mut T, endpoint: u64, milliseconds: u64) -> Result<u64, Why> {
    let (memory, page) = t.page(role::WATCHDOG)?;
    page.set(slot::PARAMETER, milliseconds * MILLISECOND / 100);
    let handle = t.unit(
        "the unit that knocks so that t is not left waiting",
        QUOTA,
        1,
        &[
            Pass { handle: memory, rights: PAGE_RIGHTS },
            Pass { handle: ITSELF, rights: right::READ },
            Pass { handle: endpoint, rights: right::CALL },
        ],
    )?;
    Ok(need!("t's read-unit on the unit that knocks", facts_of(handle)).id)
}

// ---- t: the thread that answers -------------------------------------------------------------------

/// The endpoint `t`'s second thread receives on: a bystander's calls, and the fault messages
/// of units `t` creates.
static SERVE_ON: AtomicU64 = AtomicU64::new(NO_HANDLE);
/// The bystander: its handle, id and page, the code of its readings (0: none are taken), the
/// number its next call is to carry, and how many readings were taken.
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
pub(crate) static FAULT_SEEN: AtomicU64 = AtomicU64::new(0);
pub(crate) static FAULT: [AtomicU64; 6] =
    [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
static MARK: AtomicU64 = AtomicU64::new(0);
/// So that `t`'s first thread, waiting in `receive` for a unit that may never call, is not
/// left there, where no unit may run beside the two a scenario measures: when the processor's
/// clock passes this, the thread that answers knocks there itself, at the bystander's next
/// call. 0: not asked for.
pub(crate) static KNOCK_AFTER: AtomicU64 = AtomicU64::new(0);
pub(crate) static KNOCK_ON: AtomicU64 = AtomicU64::new(NO_HANDLE);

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
            let message = [received.length, received.capability_count, received.stamp.unit, numbers[0], numbers[1], numbers[2]];
            for (n, value) in message.into_iter().enumerate() {
                FAULT[n].store(value, Relaxed);
            }
            FAULT_SEEN.fetch_add(1, Relaxed);
            continue;
        }
        if received.stamp.unit == BY_ID.load(Relaxed) && numbers[0] == away::REST_CALL {
            // The bystander of BS-56 rests: its reply is held back, so that its budget fills.
            let until = rdtsc() + away::REST_TICKS.load(Relaxed);
            while rdtsc() < until {}
            let _ = reply_numbers(received.reply, &[0]);
            continue;
        }
        if received.stamp.unit != BY_ID.load(Relaxed) || received.length != 8 {
            STRAY.fetch_add(1, Relaxed);
            let _ = reply_numbers(received.reply, &[]);
            continue;
        }
        let knock_after = KNOCK_AFTER.load(Relaxed);
        if knock_after != 0 && rdtsc() > knock_after {
            KNOCK_AFTER.store(0, Relaxed);
            let mut answer = [0u64; 1];
            let _ = call_numbers(KNOCK_ON.load(Relaxed), &[KNOCK], &[], &mut answer);
        }
        let (number, next) = (numbers[0], BY_NEXT.load(Relaxed));
        if number != next && LOST[0].load(Relaxed) == 0 {
            LOST[1].store(next, Relaxed);
            LOST[2].store(number, Relaxed);
            LOST[0].store(1, Relaxed);
        }
        BY_NEXT.store(number.wrapping_add(1), Relaxed);
        // The reading is taken and its mark written while the bystander waits in its call.
        let code = BY_CODE.load(Relaxed);
        let reading = if code != 0 && number % READING_EVERY == 0 {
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
            println!("\nhostile: reading {code} {k} ~{mark} {used} {count} {number}");
            READINGS.store(k + 1, Relaxed);
        }
    }
}

/// The endpoint `t`'s second thread answers on; the thread is started when first asked for.
pub(crate) fn served() -> Result<u64, Why> {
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

/// Looks and lets the others run until `seen` holds, or until `t` has used `nanoseconds` of
/// processor time.
pub(crate) fn poll(t: &T, nanoseconds: u64, mut seen: impl FnMut() -> bool) -> Result<bool, Why> {
    let start = t.time()?;
    loop {
        if seen() {
            return Ok(true);
        }
        if t.time()?.wrapping_sub(start) >= nanoseconds {
            return Ok(false);
        }
        yield_now();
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

pub(crate) struct Bystander {
    code: u64,
    pub page: Page,
    began: u64,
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

/// A bystander of the role `role`, calling the endpoint `t` answers on: created, and with
/// readings (`code` not 0), calling with `READINGS_AROUND` readings taken.
pub(crate) fn bystander_begins(t: &mut T, role: u64, code: u64, parameters: &[u64]) -> Result<Bystander, Why> {
    let endpoint = served()?;
    let (memory, page) = t.page(role)?;
    for (n, &parameter) in parameters.iter().enumerate() {
        page.set(slot::PARAMETER + 1 + n, parameter);
    }
    page.set(slot::PARAMETER, 0);
    for counter in [&BY_NEXT, &READINGS, &STRAY, &LOST[0], &SERVER_REFUSED[0], &SERVER_REFUSED[1], &SERVER_REFUSED[2]] {
        counter.store(0, Relaxed);
    }
    BY_CODE.store(code, Relaxed);
    BY_PAGE.store(page.0, Relaxed);
    let handle = t.unit(
        "the bystander",
        QUOTA,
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
    if code != 0 {
        readings(t, code, READINGS_AROUND)?;
    } else if !poll(t, START_WAIT, || page.get(slot::STAGE) >= 1)? {
        fail!("the bystander did not come to run");
    }
    Ok(Bystander { code, page, began: READINGS.load(Relaxed) })
}

/// "The bystander is answered throughout", but for FS-35, which the host judges from the
/// readings: `READINGS_AROUND` more readings are taken, the bystander is told to stop, and
/// then every call it began was received by `t` in order and answered with its own number.
pub(crate) fn bystander_ends(t: &T, by: &Bystander) -> Outcome {
    let code = by.code;
    let work_ended = READINGS.load(Relaxed);
    if code != 0 {
        readings(t, code, work_ended + READINGS_AROUND)?;
    }
    by.page.set(slot::GO, 1);
    if !poll(t, START_WAIT, || by.page.get(slot::STAGE) == 2)? {
        fail!("the bystander did not stop when told to: it began {} calls and t received {}", by.page.result(1), BY_NEXT.load(Relaxed));
    }
    BY_ID.store(PENDING, Relaxed);
    let (made, answered, received) = (by.page.result(1), by.page.result(2), BY_NEXT.load(Relaxed));
    if code != 0 {
        println!(
            "\nhostile: BS-{code} the bystander began {made} calls; t received {received}, and {answered} were answered with their own number; {} readings, the work between readings {} and {}",
            READINGS.load(Relaxed),
            by.began - 1,
            work_ended
        );
    }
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
pub(crate) fn fault_message(t: &T, who: &str, id: u64, taken: &mut u64) -> Result<(u64, u64), Why> {
    if !poll(t, START_WAIT, || FAULT_SEEN.load(Relaxed) != *taken)? {
        server_well()?;
        fail!("no fault message for {who}, unit {id}, reached t in {} ms of its running", START_WAIT / MILLISECOND);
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

// ---- t ----------------------------------------------------------------------------------------

type Scenario = (&'static str, fn(&mut T) -> Outcome);

fn test(own: UnitFacts) -> ! {
    set_console(first::CONSOLE);
    let mut t = T::new(own.id);
    let without: [Scenario; 24] = [
        ("BS-52", wx::bs_52),
        ("BS-57 [65 bytes]", |t| taking::bs_57(t, 0)),
        ("BS-57 [8 bytes and one capability]", |t| taking::bs_57(t, 1)),
        ("BS-59 [two segments that overlap]", |t| damaged::bs_59(t, 0)),
        ("BS-59 [a segment in the kernel's half]", |t| damaged::bs_59(t, 1)),
        ("BS-59 [a segment that wraps around the address space]", |t| damaged::bs_59(t, 2)),
        ("BS-59 [a segment longer than the file]", |t| damaged::bs_59(t, 3)),
        ("BS-59 [an entry address outside every segment]", |t| damaged::bs_59(t, 4)),
        ("BS-59 [a segment both writable and executable]", |t| damaged::bs_59(t, 5)),
        ("BS-54", registers::bs_54),
        ("BS-51", isolation::bs_51),
        ("BS-50", authority::bs_50),
        ("BS-56 [revokes a capability with 10,000 derivations]", |t| away::bs_56(t, away::REVOKES)),
        ("BS-56 [ends a unit with 1,000 units below it]", |t| away::bs_56(t, away::ENDS)),
        ("BS-56 [maps and unmaps its whole quota of 128 MiB]", |t| away::bs_56(t, away::MAPS)),
        ("BS-56 [creates and drops a memory object of its whole quota of 128 MiB]", |t| away::bs_56(t, away::CREATES)),
        ("BS-56 [writes 4,096 bytes to the console]", |t| away::bs_56(t, away::WRITES)),
        ("BS-56 [creates a unit from an image of 1 MiB with a clearance of 1,024 labels]", |t| away::bs_56(t, away::MAKES)),
        ("BS-81", later::bs_81),
        ("BS-82 [65 capabilities derived directly from it]", |t| later::bs_82(t, 0)),
        ("BS-82 [257 pages mapped through it]", |t| later::bs_82(t, 1)),
        ("BS-80", away::bs_80),
        ("BS-55", ports::bs_55),
        ("BS-58", damaged::bs_58),
    ];
    let with: [Scenario; 1] = [("BS-79", away::bs_79)];
    let alone: [(u64, Scenario); 5] = [
        (531, ("BS-53 [jump to]", |t| wx::stopped(t, 53, seam::JUMP_TO_UNIT))),
        (532, ("BS-53 [read outside its copying routine]", |t| wx::stopped(t, 53, seam::READ_UNIT_MEMORY))),
        (601, ("BS-60 [an arithmetic overflow]", |t| wx::stopped(t, 60, seam::OVERFLOW))),
        (602, ("BS-60 [an index out of bounds]", |t| wx::stopped(t, 60, seam::INDEX))),
        (603, ("BS-60 [a stack overflow]", |t| wx::stopped(t, 60, seam::DOUBLE_FAULT))),
    ];
    let seams = has_seams(&mut t);
    t.clean();
    let one: [Scenario; 1];
    let scenarios: &[Scenario] = match (told(TOLD_ALONE), seams) {
        (0..100, Ok(true)) => {
            println!("hostile: a kernel with test seams: BS-79");
            &with
        }
        (0..100, Ok(false)) => {
            println!("hostile: a kernel without test seams: every scenario but BS-53, BS-60 and BS-79");
            &without
        }
        (code, Ok(true)) => match alone.iter().find(|(row, _)| *row == code) {
            Some((_, scenario)) => {
                println!("hostile: told to run {} alone", scenario.0);
                one = [*scenario];
                &one
            }
            None => {
                println!("hostile: told to run {code} alone, which is no row of BS-53 or BS-60");
                &[]
            }
        },
        (code, Ok(false)) => {
            println!("hostile: told to run {code} alone, on a kernel that has no test seams");
            &[]
        }
        (_, Err(why)) => {
            println!("hostile: whether the kernel has test seams is not known: {why}");
            &[]
        }
    };
    // Told a scenario's number below 100: that scenario alone, of those this kernel runs.
    let only = told(TOLD_ALONE);
    let mut prefix = Text::<8> { bytes: [0; 8], used: 0 };
    let _ = write!(prefix, "BS-{only}");
    for &(name, scenario) in scenarios {
        if (1..100).contains(&only) && !(name.as_bytes().starts_with(&prefix.bytes[..prefix.used]) && !name.as_bytes().get(prefix.used).is_some_and(u8::is_ascii_digit)) {
            continue;
        }
        let outcome = scenario(&mut t);
        t.clean();
        match outcome {
            Ok(()) => println!("\n{name}: passed"),
            Err(why) => println!("\n{name}: FAILED: {why}"),
        }
    }
    println!("hostile: done");
    exit()
}

/// Whether this kernel has test seams: `t` asks one for a unit it makes for that.
fn has_seams(t: &mut T) -> Result<bool, Why> {
    let (memory, _) = t.page(role::IDLE)?;
    let handle = t.unit("a unit to ask for a seam", QUOTA, 1, &[Pass { handle: memory, rights: PAGE_RIGHTS }])?;
    match raw(call::TEST_SEAM, handle, seam::UNCHARGED_PAGES, 0, 0, 0, 0).0 {
        0 => Ok(true),
        refused if refused == Refusal::BadArgument as u64 => Ok(false),
        refused => fail!("t's test-seam for a unit it created was refused {}", status_name(refused)),
    }
}

/// A unit counting in a page `t` marks for the host, which reads the count in the machine's
/// memory: its handle and page. `who` is the unit's name in the scenario.
pub(crate) fn marked(t: &mut T, number: u64, who: &str, share: u64) -> Result<(u64, Page), Why> {
    let (memory, page) = t.page(role::COUNTS)?;
    let mut seeded = Seeded(t.time()? | 1);
    let mark = [seeded.full(), seeded.full()];
    // The page holds each number with every bit turned: what `t` keeps of the two as it writes
    // them out is then not what the host looks for.
    page.set(at::MARK, !mark[0]);
    page.set(at::MARK + 1, !mark[1]);
    let handle = t.unit(who, QUOTA, share, &[Pass { handle: memory, rights: PAGE_RIGHTS }])?;
    t.counting(&[(who, page)])?;
    println!("hostile: BS-{number} {who} counts in the page marked {:016x}{:016x}", mark[0], mark[1]);
    Ok((handle, page))
}

/// `t` has itself seen the count move by 100,000,000 since the page was marked: more than half
/// a second of the unit's running, in which the host, which first has to find the page in the
/// machine's memory, has read the count several times as it moved.
pub(crate) fn seen_counting(t: &T, page: Page) -> Outcome {
    const SEEN_COUNTING: u64 = 100_000_000;
    let marked_at = page.get(slot::COUNT);
    for _ in 0..10 {
        if t.wait(START_WAIT, || page.get(slot::COUNT).wrapping_sub(marked_at) >= SEEN_COUNTING)? {
            return Ok(());
        }
    }
    fail!(
        "the count went from {marked_at} to {} in {} ms of t's running: too little for the host to see it move",
        page.get(slot::COUNT),
        10 * START_WAIT / MILLISECOND
    )
}

/// The state of a unit, for a line: what `read-unit` says of it.
pub(crate) fn state_name(handle: u64) -> &'static str {
    match facts_of(handle) {
        Ok(facts) if facts.state == state::FAULTED => "faulted",
        Ok(_) => "running",
        Err(Refusal::Ended) => "ended",
        Err(_) => "not to be read",
    }
}
