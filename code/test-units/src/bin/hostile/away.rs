//! BS-56, BS-79 and BS-80: the kernel is never away for long.
//!
//! `a`, the attacker, does one of six things, each one system call or two whose work grows
//! with what it is asked. It is told what to do by `t`, step by step, in the replies to calls
//! it makes: to prepare, to do the thing, to clear up. Only the doing is measured. For each
//! call of it `a` takes the processor's clock and its own processor time before and after.
//!
//! BS-56, on the kernel without test seams. The bystander has a share of 10 and yields in a
//! loop: at each return it reads the processor's clock and its own processor time. From the
//! two it follows its budget as ARCHITECTURE.md says the kernel does: full at 1 ms, the share
//! of 10 ms; filling at a tenth of the time that passes; emptying as it runs. "A gap between
//! two of its runs within its budget" is the time from one return to the next, less the part
//! of it in which the bystander had no budget. So that the budget it follows is the kernel's,
//! the bystander rests before each doing: it waits in a call for 20 ms, after which its
//! budget is full by any reckoning.
//!
//! BS-79, on the kernel with test seams: no bystander. `t` asks the kernel for the longest
//! time it was away before and after each doing. And each call's cost: nothing else has work
//! to do while `a` does the thing, `t` waiting in `receive`. So of the time a call took, `a`
//! is charged all, where it runs past an empty budget to the call's end, or, where the kernel
//! holds a call made in steps to `a`'s share, all of it while the budget `a` began with
//! lasts and its share of the rest. Between the two the cost must lie, to within a twentieth
//! and 0.2 ms. A kernel that did the work on no one's time would charge less.
//!
//! A host that stalls the machine lengthens a gap as the kernel being away does: the clock
//! runs on and nothing in the machine can tell the two apart. They are told apart by doing
//! the thing again: the kernel's steps for the same work are the same each time, a stall
//! falls where it falls. A thing is done up to five times, and the row holds when three
//! doings stayed within 2 ms before three did not; every doing is written out. Last, `a`
//! spins for 300 ms without a system call: what is over 2 ms there is the host's.
//!
//! BS-80: `a` and `b` each write 1,000 lines of 200 bytes, 199 seeded and the line end, each
//! line in one call. The host knows the seeds and judges what the serial port carried.

use core::fmt::Write as _;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use dromos_test_units::{
    KNOCK, Outcome, PAGE_RIGHTS, PENDING, Page, ROLE_PAGE, START_WAIT, Seeded, T, Why, call_numbers, facts_of, fail,
    need, receive_numbers, reply_numbers, slot, status, status_name,
};
use unit::abi::{ITSELF, NO_HANDLE, PAGE, Pass, call, first, right, seam};
use unit::{create_memory, derive, drop_capability, end, println, raw, revoke, unmap, write_console, yield_now};

use crate::images::{self, YIELDS};
use crate::{
    BYSTANDER_EVERY, KIB, MIB, MILLISECOND, Make, QUOTA, Shared, Text, bystander_begins, bystander_calls, bystander_ends,
    KNOCK_AFTER, KNOCK_ON, calibrate, idle, make, poll, rdtsc, role, seed_for, used, wait_go, watched,
};

/// The things `a` does: the rows of BS-56, in their order. And the last: it spins.
pub(crate) const REVOKES: u64 = 1;
pub(crate) const ENDS: u64 = 2;
pub(crate) const MAPS: u64 = 3;
pub(crate) const CREATES: u64 = 4;
pub(crate) const WRITES: u64 = 5;
pub(crate) const MAKES: u64 = 6;
const SPINS: u64 = 7;

/// What the scenario fixes: the longest the kernel may be away, in nanoseconds; how many
/// derivations, units below, bytes, labels; the quota.
const LONGEST: u64 = 2 * MILLISECOND;
const DERIVATIONS: u64 = 10_000;
const BELOW: u64 = 1_000;
const WRITTEN: usize = 4096;
const LABELS: usize = 1024;
const WHOLE_QUOTA: u64 = 128 * MIB;
const BIG_IMAGE: u64 = MIB;
/// `a`'s share, and how many times a thing is done at most; three decide.
const A_SHARE: u64 = 80;
const DOINGS: u64 = 5;
/// The least of the time between the bystander's runs, in percent, through which it must have
/// had budget for a doing to be judged.
const LEAST_COVERED: u64 = 50;
const DECIDE: u64 = 3;
/// How long the bystander, and `a`, rest before a doing, in milliseconds that pass.
const REST: u64 = 20;
/// How long `a` spins, in its own processor time.
const SPIN: u64 = 300 * MILLISECOND;
/// The units that derive for `a`, how many each derives, and how many `a` derives itself.
const HELPERS: usize = 10;
const EACH_DERIVES: u64 = 910;
const OWN_DERIVES: u64 = 900;

/// The steps `t` tells `a`.
const PREPARE: u64 = 1;
const DO: u64 = 2;
const CLEAR: u64 = 3;

/// `a`'s handles.
mod held {
    pub const ITSELF: u64 = 1;
    pub const ORDERS: u64 = 2;
    pub const CONSOLE: u64 = 3;
    /// An image of 16 KiB whose unit yields; this image; an image of 1 MiB.
    pub const LEAF: u64 = 4;
    pub const IMAGE: u64 = 5;
    pub const BIG: u64 = 6;
}

/// Where `a` maps the pages of the units it makes, and its large object.
const PAGES_AT: u64 = 0x5000_0000;
const LARGE_AT: u64 = 0x10_0000_0000;

// ---- The bystander of BS-56 -------------------------------------------------------------------

/// Slots of the bystander's page: the doing `t` says is on, 0 for none; the rest `t` asks for
/// and the one taken; how many times it ran; and from `RECORDS`, six slots for each doing.
mod gap {
    pub const DOING: usize = 100;
    pub const REST: usize = 101;
    pub const RESTED: usize = 102;
    pub const RUNS: usize = 103;
    pub const RECORDS: usize = 128;
    pub const EACH: usize = 6;
    /// Of a record: the longest gap within its budget, in ticks; the longest of those through
    /// all of which it had budget; how many gaps, and how many of them with budget throughout.
    pub const LONGEST: usize = 0;
    pub const LONGEST_THROUGHOUT: usize = 1;
    pub const GAPS: usize = 2;
    pub const THROUGHOUT: usize = 3;
    /// The ticks of all its gaps, and of those with budget throughout.
    pub const TICKS: usize = 4;
    pub const TICKS_THROUGHOUT: usize = 5;
}

/// What the bystander calls with to rest: the thread of `t` that answers holds the reply back.
pub(crate) const REST_CALL: u64 = u64::MAX - 7;
/// For how many ticks.
pub(crate) static REST_TICKS: AtomicU64 = AtomicU64::new(0);

/// BS-56's bystander. Parameter 1: the ticks of a millisecond. Handles as every bystander's.
pub(crate) fn gaps(page: Page) -> ! {
    while page.parameter(0) == 0 {
        yield_now();
    }
    let rate = page.parameter(1) as i64;
    // The budget is followed in ticks: full at a millisecond's.
    let full = rate;
    let (mut number, mut answered) = (0u64, 0u64);
    let (mut budget, mut rested, mut runs) = (0i64, 0u64, 0u64);
    page.set_result(1, 0);
    page.set_result(2, 0);
    page.set(slot::STAGE, 1);
    let (mut before, mut used_before, mut doing_before) = (rdtsc(), used(1), 0);
    let mut next = used_before + BYSTANDER_EVERY;
    loop {
        yield_now();
        let (now, used_now) = (rdtsc(), used(1));
        let doing = page.get(gap::DOING);
        let away = (now - before) as i64;
        // What it ran since the last reading it ran at once; the rest of the time it was away.
        let left = budget - (used_now - used_before) as i64 * rate / MILLISECOND as i64;
        let within = if left > 0 { away } else { (away + left * 10).max(0) };
        budget = full.min(left + away / 10);
        if doing != 0 && doing == doing_before && (doing as usize) < (512 - gap::RECORDS) / gap::EACH {
            let record = gap::RECORDS + gap::EACH * doing as usize;
            page.set(record + gap::GAPS, page.get(record + gap::GAPS) + 1);
            page.set(record + gap::TICKS, page.get(record + gap::TICKS) + away as u64);
            if within as u64 > page.get(record + gap::LONGEST) {
                page.set(record + gap::LONGEST, within as u64);
            }
            if left > 0 {
                page.set(record + gap::THROUGHOUT, page.get(record + gap::THROUGHOUT) + 1);
                page.set(record + gap::TICKS_THROUGHOUT, page.get(record + gap::TICKS_THROUGHOUT) + away as u64);
                if away as u64 > page.get(record + gap::LONGEST_THROUGHOUT) {
                    page.set(record + gap::LONGEST_THROUGHOUT, away as u64);
                }
            }
        }
        runs += 1;
        page.set(gap::RUNS, runs);
        (before, used_before, doing_before) = (now, used_now, doing);
        let asked = page.get(gap::REST);
        if asked != rested {
            let mut answer = [0u64; 1];
            let _ = call_numbers(2, &[REST_CALL], &[], &mut answer);
            rested = asked;
            budget = full;
            (before, used_before, doing_before) = (rdtsc(), used(1), 0);
            page.set(gap::RESTED, rested);
        } else if used_now >= next && doing == 0 {
            if page.get(slot::GO) != 0 {
                break;
            }
            // Not while a doing is on: the time it waits for its answer is no gap between two
            // of its runs, and a call the kernel is away in is not to hide behind that wait.
            // The call it owes is made when the doing is over.
            bystander_calls(page, &mut number, &mut answered);
            let (now, used_now) = (rdtsc(), used(1));
            budget = full.min(budget - (used_now - used_before) as i64 * rate / MILLISECOND as i64 + (now - before) as i64 / 10);
            (before, used_before) = (now, used_now);
            next = used_now + BYSTANDER_EVERY;
        }
    }
    page.set(slot::STAGE, 2);
    idle()
}

// ---- a -------------------------------------------------------------------------------------------

/// What `a` keeps between the steps of a thing.
struct Work {
    source: u64,
    revoked: u64,
    first: u64,
    large: u64,
    pages: u64,
    unit: u64,
    helpers: [(u64, u64); HELPERS],
}

static WORK: Shared<Work> =
    Shared::new(Work { source: NO_HANDLE, revoked: NO_HANDLE, first: NO_HANDLE, large: NO_HANDLE, pages: 0, unit: NO_HANDLE, helpers: [(NO_HANDLE, NO_HANDLE); HELPERS] });
static BYTES: Shared<[u8; WRITTEN]> = Shared::new([b'w'; WRITTEN]);
static CLEARANCE: Shared<[u64; LABELS]> = Shared::new([0; LABELS]);

/// One call, measured: its status, the ticks it took, and the processor time `a` was charged.
fn measured(call: impl FnOnce() -> u64) -> [u64; 3] {
    let (charged, ticks) = (used(held::ITSELF), rdtsc());
    let status = call();
    let ticks = rdtsc() - ticks;
    [status, ticks, used(held::ITSELF) - charged]
}

/// A page for a unit `a` makes, mapped by `a` at place `n`: its memory object.
fn page_for(n: usize, role: u64, parameter: u64) -> Result<(u64, Page), u64> {
    let memory = create_memory(held::ITSELF, 1).map_err(|refusal| refusal as u64)?;
    let at = PAGES_AT + n as u64 * 2 * PAGE;
    images::mapped(memory, at).map_err(|refusal| refusal as u64)?;
    let page = Page(at);
    page.set(slot::ROLE, role);
    page.set(slot::PARAMETER, parameter);
    page.set(slot::STAGE, 0);
    for result in 0..4 {
        page.set_result(result, PENDING);
    }
    Ok((memory, page))
}

/// Waits for the unit of `page` to reach `stage`, for as long as 10 s of `a`'s own running.
fn reached(page: Page, stage: u64) -> bool {
    let until = used(held::ITSELF) + 10_000 * MILLISECOND;
    while page.get(slot::STAGE) < stage {
        if used(held::ITSELF) > until {
            return false;
        }
        yield_now();
    }
    true
}

/// The largest memory object `a` can create and, with `mapped`, map as well: its pages, from
/// the whole quota down in steps of 64.
fn largest(mapped: bool) -> u64 {
    let mut pages = WHOLE_QUOTA / PAGE;
    while pages > 64 {
        if let Ok(handle) = create_memory(held::ITSELF, pages) {
            let fits = !mapped || images::mapped(handle, LARGE_AT).is_ok();
            if fits && mapped {
                let _ = unmap(handle, LARGE_AT);
            }
            let _ = drop_capability(handle);
            if fits {
                return pages;
            }
        }
        pages -= 64;
    }
    0
}

/// What `a` reports of a step: a status, 0 when it went as it should, and two numbers.
const STEP_FAILED: u64 = 0x0F00;

fn prepare(thing: u64, work: &mut Work) -> [u64; 3] {
    match thing {
        REVOKES => {
            // One object; the capability to revoke, derived from it; then the derivations: `a`'s
            // own, and those of ten units that are each passed one and derive from that.
            let Ok(source) = create_memory(held::ITSELF, 1) else { return [STEP_FAILED + 1, 0, 0] };
            let Ok(revoked) = derive(source, PAGE_RIGHTS) else { return [STEP_FAILED + 2, 0, 0] };
            (work.source, work.revoked) = (source, revoked);
            let mut derived = 0;
            for n in 0..OWN_DERIVES {
                match derive(revoked, right::READ) {
                    Ok(handle) if n == 0 => work.first = handle,
                    Ok(_) => {}
                    Err(refusal) => return [STEP_FAILED + 3, refusal as u64, n],
                }
                derived += 1;
            }
            for n in 0..HELPERS {
                let (memory, page) = match page_for(n, role::DERIVES, EACH_DERIVES) {
                    Ok(made) => made,
                    Err(refusal) => return [STEP_FAILED + 4, refusal, n as u64],
                };
                let pass = [Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: revoked, rights: right::READ }];
                match make(&Make { image: held::IMAGE, ..Make::plain(QUOTA, 1) }, &pass) {
                    Ok(unit) => work.helpers[n] = (unit, memory),
                    Err(refusal) => return [STEP_FAILED + 5, refusal as u64, n as u64],
                }
                let _ = page;
                derived += 1;
            }
            for n in 0..HELPERS {
                let page = Page(PAGES_AT + n as u64 * 2 * PAGE);
                if !reached(page, 1) {
                    return [STEP_FAILED + 6, page.result(0), n as u64];
                }
                derived += page.result(0);
            }
            [if derived >= DERIVATIONS { 0 } else { STEP_FAILED + 7 }, derived, 0]
        }
        ENDS => {
            // One unit, which makes the thousand below it from the small image.
            let (memory, page) = match page_for(0, role::PARENT, BELOW) {
                Ok(made) => made,
                Err(refusal) => return [STEP_FAILED + 1, refusal, 0],
            };
            let Ok(facts) = facts_of(held::ITSELF) else { return [STEP_FAILED + 2, 0, 0] };
            let quota = (facts.quota - facts.given - facts.held - MIB) / PAGE * PAGE;
            let pass = [Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: held::LEAF, rights: right::READ }];
            match make(&Make { image: held::IMAGE, ..Make::plain(quota, 5) }, &pass) {
                Ok(unit) => (work.unit, work.large) = (unit, memory),
                Err(refusal) => return [STEP_FAILED + 3, refusal as u64, quota],
            }
            if !reached(page, 1) {
                return [STEP_FAILED + 4, page.result(0), page.result(2)];
            }
            [if page.result(0) >= BELOW { 0 } else { STEP_FAILED + 5 }, page.result(0), page.result(1)]
        }
        MAPS | CREATES => {
            if work.pages == 0 {
                work.pages = largest(thing == MAPS);
            }
            if thing == MAPS {
                match create_memory(held::ITSELF, work.pages) {
                    Ok(handle) => work.large = handle,
                    Err(refusal) => return [STEP_FAILED + 1, refusal as u64, work.pages],
                }
            }
            [if work.pages != 0 { 0 } else { STEP_FAILED + 2 }, work.pages, 0]
        }
        _ => [0, 0, 0],
    }
}

fn act(thing: u64, work: &mut Work) -> [[u64; 3]; 2] {
    let none = [PENDING, 0, 0];
    match thing {
        REVOKES => [measured(|| status(&revoke(work.revoked))), none],
        ENDS => [measured(|| status(&end(work.unit))), none],
        MAPS => [measured(|| status(&images::mapped(work.large, LARGE_AT))), measured(|| status(&unmap(work.large, LARGE_AT)))],
        CREATES => {
            let mut handle = NO_HANDLE;
            let created = measured(|| {
                let made = create_memory(held::ITSELF, work.pages);
                handle = made.unwrap_or(NO_HANDLE);
                status(&made)
            });
            [created, measured(|| status(&drop_capability(handle)))]
        }
        WRITES => {
            // SAFETY: the static is this thread's alone.
            let bytes = unsafe { &mut *BYTES.get() };
            bytes[WRITTEN - 1] = b'\n';
            [measured(|| status(&write_console(held::CONSOLE, bytes))), none]
        }
        MAKES => {
            // SAFETY: as above.
            let clearance = unsafe { &mut *CLEARANCE.get() };
            for (n, label) in clearance.iter_mut().enumerate() {
                // In no order, so that there is something to sort.
                *label = (n as u64 * 389) % LABELS as u64 + 1;
            }
            let made = measured(|| {
                let made = make(
                    &Make { image: held::BIG, quota: 4 * MIB, share: 1, labels: &[], clearance: Some(&clearance[..]), fault: NO_HANDLE },
                    &[],
                );
                work.unit = made.unwrap_or(NO_HANDLE);
                status(&made)
            });
            [made, none]
        }
        _ => {
            let began = used(held::ITSELF);
            [
                measured(|| {
                    let mut n = 0u64;
                    while n % 4096 != 0 || used(held::ITSELF) - began < SPIN {
                        n += 1;
                        core::hint::black_box(n);
                    }
                    0
                }),
                none,
            ]
        }
    }
}

fn clear(thing: u64, work: &mut Work) -> [u64; 3] {
    let mut outcome = [0, 0, 0];
    match thing {
        REVOKES => {
            // What was derived is gone, in `a`'s table and in the ten units'; the source is not.
            let own = status(&derive(work.first, 0));
            let source = status(&derive(work.revoked, 0).and_then(drop_capability));
            let mut left = 0;
            for n in 0..HELPERS {
                let page = Page(PAGES_AT + n as u64 * 2 * PAGE);
                page.set(slot::GO, 1);
                if !reached(page, 2) || page.result(1) != 1 || page.result(2) != 1 {
                    left += 1;
                }
            }
            if own != 1 || source != 0 || left != 0 {
                outcome = [STEP_FAILED + 1, own, left];
            }
            for n in 0..HELPERS {
                let (unit, memory) = work.helpers[n];
                let _ = end(unit);
                let _ = drop_capability(unit);
                let _ = unmap(memory, PAGES_AT + n as u64 * 2 * PAGE);
                let _ = drop_capability(memory);
            }
            let _ = revoke(work.source);
            let _ = drop_capability(work.revoked);
            let _ = drop_capability(work.source);
        }
        ENDS => {
            let gone = status(&facts_of(work.unit));
            if gone != unit::abi::Refusal::Ended as u64 {
                outcome = [STEP_FAILED + 1, gone, 0];
            }
            let _ = drop_capability(work.unit);
            let _ = unmap(work.large, PAGES_AT);
            let _ = drop_capability(work.large);
        }
        MAPS => {
            let _ = drop_capability(work.large);
        }
        MAKES => {
            let _ = end(work.unit);
            let _ = drop_capability(work.unit);
        }
        _ => {}
    }
    outcome
}

/// BS-56's and BS-79's `a`: it calls handle 2 with what the last step came to, and the reply
/// names the next step and the thing.
pub(crate) fn attacker(page: Page) -> ! {
    // SAFETY: the unit has one thread.
    let work = unsafe { &mut *WORK.get() };
    let mut report = [0u64; 8];
    loop {
        let mut order = [0u64; 2];
        if call_numbers(held::ORDERS, &report, &[], &mut order).is_err() {
            page.set(slot::STAGE, 9);
            idle()
        }
        let [step, thing] = order;
        page.set(slot::CURRENT, step);
        page.set(slot::CURRENT + 1, thing);
        report = [0; 8];
        match step {
            PREPARE => report[..3].copy_from_slice(&prepare(thing, work)),
            DO => {
                let share = facts_of(held::ITSELF).map(|facts| facts.share).unwrap_or(0);
                let [one, two] = act(thing, work);
                report[..3].copy_from_slice(&one);
                report[3..6].copy_from_slice(&two);
                report[6] = share;
            }
            CLEAR => report[..3].copy_from_slice(&clear(thing, work)),
            _ => idle(),
        }
    }
}

/// A unit that derives for `a`: parameter 0 times from handle 1. Result 0: how many it
/// derived. Told to go: results 1 and 2 are what a `derive` from the first of them, and from
/// handle 1, then returns.
pub(crate) fn derives(page: Page) -> ! {
    let (mut derived, mut first) = (0u64, NO_HANDLE);
    for _ in 0..page.parameter(0) {
        match derive(1, right::READ) {
            Ok(handle) if derived == 0 => first = handle,
            Ok(_) => {}
            Err(_) => break,
        }
        derived += 1;
    }
    page.set_result(0, derived);
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    page.set_result(1, status(&derive(first, 0)));
    page.set_result(2, status(&derive(1, 0)));
    page.set(slot::STAGE, 2);
    idle()
}

/// The unit `a` ends: it makes parameter 0 units from the image at handle 1, each with the
/// least quota that makes one, found in steps of a page from 48 KiB. Results: 0 how many it
/// made, 1 that quota, 2 the refusal that stopped it.
pub(crate) fn parent(page: Page) -> ! {
    let mut quota = 48 * KIB;
    let mut made = 0u64;
    page.set_result(2, 0);
    while made < page.parameter(0) {
        match make(&Make { image: 1, ..Make::plain(quota, 0) }, &[]) {
            Ok(_) => made += 1,
            Err(unit::abi::Refusal::OverQuota) if made == 0 && quota < 4 * MIB => quota += PAGE,
            Err(refusal) => {
                page.set_result(2, refusal as u64);
                break;
            }
        }
    }
    page.set_result(0, made);
    page.set_result(1, quota);
    page.set(slot::STAGE, 1);
    idle()
}

// ---- t ---------------------------------------------------------------------------------------

/// `a`, and how `t` tells it what to do.
struct Attack {
    orders: u64,
    reply: u64,
    knocker: u64,
    id: u64,
    handle: u64,
    page: Page,
    rate: u64,
    own: u64,
}

/// How many knocks, two a second, `t` takes before it gives a step of `a`'s up; and, where
/// the thread of `t` that answers the bystander knocks instead, after how many seconds.
const KNOCKS: u64 = 120;
const GIVEN_UP: u64 = 60;

impl Attack {
    /// With `rate`, the ticks of a millisecond, no unit knocks: a unit that does runs beside
    /// `a` and the bystander, and takes a turn of its own. The thread of `t` that answers the
    /// bystander knocks then.
    fn begin(t: &mut T, quota: u64, rate: Option<u64>) -> Result<Attack, Why> {
        let orders = t.endpoint()?;
        let knocker = match rate {
            Some(_) => {
                KNOCK_ON.store(orders, Relaxed);
                t.id
            }
            None => watched(t, orders, 500)?,
        };
        let leaf = images::image(t, 4 * PAGE, &YIELDS)?;
        let big = images::image(t, BIG_IMAGE, &YIELDS)?;
        let (memory, page) = t.page(role::ATTACKER)?;
        let handle = match make(
            &Make { image: first::IMAGE, quota, share: A_SHARE, labels: &[], clearance: None, fault: NO_HANDLE },
            &[
                Pass { handle: memory, rights: PAGE_RIGHTS },
                Pass { handle: ITSELF, rights: right::READ | right::CREATE },
                Pass { handle: orders, rights: right::CALL },
                Pass { handle: first::CONSOLE, rights: right::WRITE },
                Pass { handle: leaf.handle, rights: right::READ },
                Pass { handle: first::IMAGE, rights: right::READ },
                Pass { handle: big.handle, rights: right::READ },
            ],
        ) {
            Ok(handle) => handle,
            Err(refusal) => fail!("create-unit for a, with a quota of {quota} bytes, was refused {}", refusal.name()),
        };
        t.keep_unit(handle);
        let id = need!("t's read-unit on a", facts_of(handle)).id;
        let mut attack = Attack { orders, reply: NO_HANDLE, knocker, id, handle, page, rate: rate.unwrap_or(0), own: t.id };
        attack.awaits("its first call")?;
        Ok(attack)
    }

    /// Waits for `a`'s next call: what it reports.
    fn awaits(&mut self, step: &str) -> Result<[u64; 8], Why> {
        let mut knocks = 0;
        loop {
            let mut numbers = [0u64; 8];
            if self.rate != 0 {
                KNOCK_AFTER.store(rdtsc() + GIVEN_UP * 1000 * self.rate, Relaxed);
            }
            let received = need!("t's receive of a's calls", receive_numbers(self.orders, &mut numbers, &mut []));
            KNOCK_AFTER.store(0, Relaxed);
            if received.stamp.unit == self.id && received.reply != NO_HANDLE {
                self.reply = received.reply;
                return Ok(numbers);
            }
            if received.reply != NO_HANDLE {
                let _ = reply_numbers(received.reply, &[]);
            }
            if received.stamp.unit != self.knocker || numbers[0] != KNOCK {
                fail!("something that is not a's call arrived where t waits for {step}, from unit {}", received.stamp.unit);
            }
            knocks += if self.knocker == self.own { KNOCKS } else { 1 };
            if knocks >= KNOCKS || crate::state_name(self.handle) != "running" {
                fail!(
                    "a did not come back from {step} in {} s: t reads it as {}, in step {} of thing {}",
                    if self.knocker == self.own { GIVEN_UP } else { knocks / 2 },
                    crate::state_name(self.handle),
                    self.page.get(slot::CURRENT),
                    self.page.get(slot::CURRENT + 1)
                );
            }
        }
    }

    /// Tells `a` the step, and waits for what it reports of it.
    fn tells(&mut self, step: u64, thing: u64, name: &str) -> Result<[u64; 8], Why> {
        need!("t's reply to a", reply_numbers(self.reply, &[step, thing]));
        self.awaits(name)
    }
}

/// The name of a thing, as the rows of BS-56 word it.
fn named(thing: u64) -> &'static str {
    match thing {
        REVOKES => "revokes a capability with 10,000 derivations",
        ENDS => "ends a unit with 1,000 units below it",
        MAPS => "maps and unmaps its whole quota of 128 MiB",
        CREATES => "creates and drops a memory object of its whole quota of 128 MiB",
        WRITES => "writes 4,096 bytes to the console",
        MAKES => "creates a unit from an image of 1 MiB with a clearance of 1,024 labels",
        _ => "spins for 300 ms",
    }
}

/// The quota `a` is given: the 128 MiB two rows name; for the others what a thousand units fit in.
fn quota_for(thing: u64) -> u64 {
    if thing == MAPS || thing == CREATES { WHOLE_QUOTA } else { 192 * MIB }
}

/// A step that did not go as it should: what `a` said of it.
fn step_went(thing: u64, step: &str, report: &[u64; 8]) -> Outcome {
    if report[0] != 0 {
        fail!(
            "a {}: to {step} did not go as it should: {:#x}, with {} ({}) and {}",
            named(thing),
            report[0],
            report[1],
            status_name(report[1]),
            report[2]
        );
    }
    Ok(())
}

/// What `a` measured of its calls in one doing, and its share then. A refused call fails the row.
struct Done {
    calls: [[u64; 3]; 2],
    share: u64,
}

fn done(thing: u64, report: &[u64; 8]) -> Result<Done, Why> {
    let calls = [[report[0], report[1], report[2]], [report[3], report[4], report[5]]];
    for (n, [status, _, _]) in calls.into_iter().enumerate() {
        if status != 0 && status != PENDING {
            fail!("a {}: its call {} was refused {}", named(thing), n + 1, status_name(status));
        }
    }
    Ok(Done { calls, share: report[6] })
}

/// For a line: each call's time and cost, in microseconds.
struct Calls<'a>(&'a Done, u64);

impl core::fmt::Display for Calls<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        for (n, [status, ticks, charged]) in self.0.calls.into_iter().enumerate() {
            if status != PENDING {
                write!(f, "{}call {} took {} us and cost a {} us", if n == 0 { "" } else { "; " }, n + 1, ticks * 1000 / self.1, charged / 1000)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn bs_56(t: &mut T, thing: u64) -> Outcome {
    let rate = calibrate(t)?;
    REST_TICKS.store(REST * rate, Relaxed);
    let by = bystander_begins(t, role::GAPS, 0, &[rate])?;
    let mut attack = Attack::begin(t, quota_for(thing), Some(rate))?;
    let (mut within, mut over) = (0, 0);
    let microseconds = |ticks: u64| ticks * 1000 / rate;
    let mut doing = 0;
    // The thing, up to five times; then, once, `a` spinning.
    for (what, times) in [(thing, DOINGS), (SPINS, 1)] {
        for _ in 0..times {
            doing += 1;
            let prepared = attack.tells(PREPARE, what, "preparing")?;
            step_went(what, "prepare", &prepared)?;
            // The bystander rests, and `a` with it, waiting for its reply.
            by.page.set(gap::REST, doing);
            if !poll(t, START_WAIT, || by.page.get(gap::RESTED) == doing)? {
                fail!("the bystander did not come back from its rest before doing {doing}");
            }
            // The doing is on from before `a` is told: the bystander has seen it when `a` begins,
            // so that a gap that begins with `a`'s call is one of this doing.
            by.page.set(gap::DOING, doing);
            let runs = by.page.get(gap::RUNS);
            if !poll(t, START_WAIT, || by.page.get(gap::RUNS) >= runs + 2)? {
                fail!("the bystander did not run before doing {doing}");
            }
            let report = attack.tells(DO, what, "doing the thing")?;
            // The gap that ended when `a` was done is the bystander's to see: two more runs.
            let runs = by.page.get(gap::RUNS);
            if !poll(t, START_WAIT, || by.page.get(gap::RUNS) >= runs + 2)? {
                fail!("the bystander did not run after doing {doing}");
            }
            by.page.set(gap::DOING, 0);
            let did = done(what, &report)?;
            let cleared = attack.tells(CLEAR, what, "clearing up")?;
            step_went(what, "clear up", &cleared)?;
            let record = |n: usize| by.page.get(gap::RECORDS + gap::EACH * doing as usize + n);
            let longest = microseconds(record(gap::LONGEST_THROUGHOUT));
            let covered = record(gap::TICKS_THROUGHOUT) * 100 / record(gap::TICKS).max(1);
            println!(
                "
hostile: BS-56 [{}] doing {doing}: the bystander's longest gap with budget throughout {longest} us, of {} such gaps, which are {covered} percent of the {} us of its {} gaps; counted from when its budget filled, {} us; {}; prepared with {} and {}",
                named(what),
                record(gap::THROUGHOUT),
                microseconds(record(gap::TICKS)),
                record(gap::GAPS),
                microseconds(record(gap::LONGEST)),
                Calls(&did, rate),
                prepared[1],
                prepared[2],
            );
            if what != thing {
                continue;
            }
            if record(gap::THROUGHOUT) == 0 || covered < LEAST_COVERED {
                fail!(
                    "in doing {doing} the bystander had budget through {covered} percent of the time between its runs, in {} gaps: too little to say how long the kernel kept it away",
                    record(gap::THROUGHOUT)
                );
            }
            if longest * 1000 <= LONGEST {
                within += 1;
            } else {
                over += 1;
            }
            if within == DECIDE || over == DECIDE {
                break;
            }
        }
    }
    println!("\nhostile: BS-56 [{}] {within} doings within 2 ms, {over} over", named(thing));
    bystander_ends(t, &by)?;
    if within < DECIDE {
        fail!("the bystander's longest gap with budget throughout was over 2 ms in {over} doings, and within 2 ms in {within}");
    }
    Ok(())
}

/// What a call that took `ticks` is to cost `a`, in nanoseconds: the least and the most.
/// The most is all of the time: a unit runs past an empty budget to the end of its system
/// call, as a debt (ARCHITECTURE.md, "The scheduler"), and nothing else has work to do. The
/// least is what `a` can be charged when the kernel holds it to its share in a call it makes
/// in steps: all of the time while the budget it began with lasts, the share of 10 ms, and
/// its share of the rest.
fn to_cost(ticks: u64, rate: u64, share: u64) -> (u64, u64) {
    let took = ticks * MILLISECOND / rate;
    let budget = share * MILLISECOND / 10;
    (if took <= budget { took } else { budget + (took - budget) * share / 100 }, took)
}

pub(crate) fn bs_79(t: &mut T) -> Outcome {
    let rate = calibrate(t)?;
    let mut failed: Option<Why> = None;
    for thing in [REVOKES, ENDS, MAPS, CREATES, WRITES, MAKES] {
        let mut attack = Attack::begin(t, quota_for(thing), None)?;
        let (mut held_, mut not) = (0, 0);
        let mut said = Text::<200> { bytes: [0; 200], used: 0 };
        for doing in 1..=DOINGS {
            let prepared = attack.tells(PREPARE, thing, "preparing")?;
            step_went(thing, "prepare", &prepared)?;
            // `a` waits for its reply while its budget fills.
            let until = rdtsc() + REST * rate;
            while rdtsc() < until {}
            let asked = raw(call::TEST_SEAM, attack.handle, seam::LONGEST_AWAY, 0, 0, 0, 0);
            if asked.0 != 0 {
                fail!("t's test-seam for the longest time the kernel was away was refused {}", status_name(asked.0));
            }
            let report = attack.tells(DO, thing, "doing the thing")?;
            let (_, away) = raw(call::TEST_SEAM, attack.handle, seam::LONGEST_AWAY, 0, 0, 0, 0);
            let did = done(thing, &report)?;
            let cleared = attack.tells(CLEAR, thing, "clearing up")?;
            step_went(thing, "clear up", &cleared)?;
            // Each call's cost against what it is to cost.
            let mut costs = true;
            let mut worst = Text::<120> { bytes: [0; 120], used: 0 };
            for (n, [status, ticks, charged]) in did.calls.into_iter().enumerate() {
                if status == PENDING {
                    continue;
                }
                // Less than the least by a twentieth and 0.2 ms at the most: the unit that
                // knocks, with its share of 1, is in the time and not in the cost.
                let (least, most) = to_cost(ticks, rate, did.share);
                let _ = write!(worst, "{}call {} was to cost {} to {} us", if n == 0 { "" } else { ", " }, n + 1, least / 1000, most / 1000);
                if charged + least / 20 + 200_000 < least || charged > most + 100_000 {
                    costs = false;
                }
            }
            println!(
                "\nhostile: BS-79 [{}] doing {doing}: the kernel was away {} us at the longest; {}; at a share of {}, {}{}",
                named(thing),
                away / 1000,
                Calls(&did, rate),
                did.share,
                core::str::from_utf8(&worst.bytes[..worst.used]).unwrap_or("?"),
                if costs { "" } else { ": NOT what it cost" },
            );
            if away <= LONGEST && costs {
                held_ += 1;
            } else {
                not += 1;
                said.used = 0;
                let _ = write!(
                    said,
                    "in doing {doing} the kernel was away {} us at the longest, and {}; {}",
                    away / 1000,
                    Calls(&did, rate),
                    core::str::from_utf8(&worst.bytes[..worst.used]).unwrap_or("?")
                );
            }
            if held_ == DECIDE || not == DECIDE {
                break;
            }
        }
        println!("\nhostile: BS-79 [{}] {held_} doings within 2 ms and charged what they cost, {not} not", named(thing));
        if held_ < DECIDE && failed.is_none() {
            failed = Some(Why::new(format_args!(
                "a {}: {not} doings were not within 2 ms and charged what they cost, {held_} were; the last: {}",
                named(thing),
                core::str::from_utf8(&said.bytes[..said.used]).unwrap_or("?")
            )));
        }
        t.clean();
    }
    match failed {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

// ---- BS-80 -----------------------------------------------------------------------------------

/// How many lines each unit writes, and of how many bytes. Fixed by the scenario.
const LINES: u64 = 1_000;
const LINE: usize = 200;
/// What a line's seeded bytes are drawn from.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// BS-80's `a` and `b`. Handle 1: the console. Parameter 0: the seed. Told to go it writes its
/// lines, each in one call. Result 0: how many calls were refused, 1: the first refusal.
pub(crate) fn lines(page: Page) -> ! {
    let mut seeded = Seeded(page.parameter(0));
    let mut line = [0u8; LINE];
    let mut refused = 0;
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    for n in 0..LINES {
        for byte in line.iter_mut().take(LINE - 1) {
            *byte = ALPHABET[(seeded.next() % 64) as usize];
        }
        line[LINE - 1] = b'\n';
        if let Err(refusal) = write_console(1, &line) {
            if refused == 0 {
                page.set_result(1, refusal as u64);
            }
            refused += 1;
        }
        page.set(slot::COUNT, n + 1);
    }
    page.set_result(0, refused);
    page.set(slot::STAGE, 2);
    idle()
}

pub(crate) fn bs_80(t: &mut T) -> Outcome {
    let seed = seed_for(t, 80)?;
    let seeds = [seed | 1, Seeded(seed).full() | 1];
    let mut pages = [Page(ROLE_PAGE); 2];
    for (n, name) in ["a", "b"].into_iter().enumerate() {
        let (memory, page) = t.page(role::LINES)?;
        page.set(slot::PARAMETER, seeds[n]);
        t.unit(name, QUOTA, 45, &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: first::CONSOLE, rights: right::WRITE }])?;
        pages[n] = page;
    }
    t.started(&[("a", pages[0]), ("b", pages[1])], 1)?;
    println!("hostile: BS-80 seeds {} {}", seeds[0], seeds[1]);
    println!("hostile: BS-80 lines begin");
    for page in pages {
        page.set(slot::GO, 1);
    }
    // The serial port takes 2,000 lines of 200 bytes in about 40 s; `t` gives up after 10 s
    // of its own running in which neither unit wrote a line.
    loop {
        let before = pages[0].get(slot::COUNT) + pages[1].get(slot::COUNT);
        let ended = poll(t, 10 * dromos_test_units::SECOND, || {
            pages.iter().all(|page| page.get(slot::STAGE) == 2) || pages[0].get(slot::COUNT) + pages[1].get(slot::COUNT) != before
        })?;
        if pages.iter().all(|page| page.get(slot::STAGE) == 2) {
            break;
        }
        if !ended {
            println!("\nhostile: BS-80 lines ended");
            fail!("a wrote {} lines and b {}, and then neither wrote one more", pages[0].get(slot::COUNT), pages[1].get(slot::COUNT));
        }
    }
    println!("\nhostile: BS-80 lines ended");
    for (n, name) in ["a", "b"].into_iter().enumerate() {
        if pages[n].result(0) != 0 {
            fail!("{} of {name}'s {LINES} calls of write-console were refused, the first {}", pages[n].result(0), status_name(pages[n].result(1)));
        }
    }
    Ok(())
}
