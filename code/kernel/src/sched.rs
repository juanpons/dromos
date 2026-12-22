//! The scheduler: which thread runs, and for how long (ARCHITECTURE.md, "The scheduler").
//!
//! Each unit has a budget of processor time. It fills as time passes, at the unit's share of
//! it, to at most the share of `FILL_MILLISECONDS`; it empties as the unit runs, by the
//! processor's clock, the kernel's work for the unit included. A thread runs while its unit's
//! budget is above nothing; among those, units take turns at each tick of the timer, and a
//! unit's threads take turns within its own.
//!
//! So a share is a limit (FS-34): over any stretch of time a unit runs its share of it, and
//! at most one full budget and one overrun more. An overrun is what a unit runs after its
//! budget is spent, until the next tick or the end of its system call: the budget goes below
//! nothing, and the unit does not run again before its share has filled that in. And a share
//! is a guarantee (FS-35): the shares add up to no more than all the time there is (FS-36),
//! and every moment is charged to the unit it was spent on, or the processor was idle.
//!
//! A new unit's budget starts empty and fills at the share it was given, which its creator's
//! fills the slower by; an ended unit's budget goes to its creator, what it owes with it. So
//! a unit and all below it never have more to run on than the share it was given fills,
//! however often it creates and ends units (FS-36).
//!
//! The kernel is never away for long (FS-56). Work that grows with what a unit asks or has
//! built is done in steps of bounded size, and between two steps `step` lets a pending tick
//! of the timer in. When one has come the work is left where it is, in a state every other
//! call can meet, and whoever asked for it goes on with it at its next turn: a system call
//! is made again by its thread, and a unit that ended itself is taken apart at its own
//! turns. What is to be chosen from at an exit is bounded too: the queue holds units, not
//! threads, and no more of them than have a share to run on.
//!
//! A unit stopped is always taken apart. Those stopped by name stand in a list, and once
//! in every millisecond the kernel looks at the next of them: if no one has been at it
//! since it last looked, the kernel works at taking it apart itself, for a fiftieth of the
//! time; and for all of the time in which the processor would idle (`help`).

use crate::arch::{self, Context, Single, Trap};
use crate::mem::{self, Rc};
use crate::unit::{self, Queue, Run, Thread, Unit, Work};
use crate::{println, qemu, syscall};
use core::cell::{Cell, RefCell};

/// The most a budget holds: the unit's share of this much time. Every unit together can so
/// have saved up no more than this, which is the longest a unit that never stopped can be
/// kept waiting by the others' savings.
const FILL_MILLISECONDS: u64 = 10;

struct Scheduler {
    current: RefCell<Option<Rc<Thread>>>,
    /// The units with something to run: a thread that is ready, or their own taking apart.
    units: Queue<Unit>,
    /// The units stopped by name and not yet taken apart, the clock when the kernel last
    /// looked at one, and, while it works at one of its own accord, the clock at which
    /// that work is to stop; else 0.
    stopped: Queue<Unit, 1>,
    looked: Cell<u64>,
    until: Cell<u64>,
    /// The clock when time was last charged, and the unit that pays from then on: the one
    /// that runs, or for which the kernel works. None while the processor idles.
    since: Cell<u64>,
    payer: RefCell<Option<Rc<Unit>>>,
    /// The thread whose vector registers are in the processor.
    fpu: RefCell<Option<Rc<Thread>>>,
    first_unit_ended: Cell<bool>,
    /// Set from the command line: `dromos.test` and `dromos.debug`.
    test: Cell<bool>,
    debug: Cell<bool>,
    /// The pages that were free before the first unit was made.
    free_at_start: Cell<u64>,
    /// The checksum of the kernel's code and constants, taken then too.
    image_at_start: Cell<u64>,
    /// Set from the command line, `dromos.stay`: when the first unit has ended the machine
    /// stays up, halted, so that its memory can be examined from outside. A panic exits
    /// QEMU all the same.
    stay: Cell<bool>,
    /// The seam `abi::seam::LONGEST_AWAY`: the clock when the kernel last began a stretch
    /// in which no unit runs and no interrupt is let in, and the longest such stretch.
    #[cfg(feature = "test-seams")]
    away_since: Cell<u64>,
    #[cfg(feature = "test-seams")]
    away_longest: Cell<u64>,
}

static SCHEDULER: Single<Scheduler> = Single::new(Scheduler {
    current: RefCell::new(None),
    units: Queue::new(),
    stopped: Queue::new(),
    looked: Cell::new(0),
    until: Cell::new(0),
    since: Cell::new(0),
    payer: RefCell::new(None),
    fpu: RefCell::new(None),
    first_unit_ended: Cell::new(false),
    test: Cell::new(false),
    debug: Cell::new(false),
    free_at_start: Cell::new(0),
    image_at_start: Cell::new(0),
    stay: Cell::new(false),
    #[cfg(feature = "test-seams")]
    away_since: Cell::new(0),
    #[cfg(feature = "test-seams")]
    away_longest: Cell::new(0),
});

pub fn configure(test: bool, debug: bool, stay: bool) {
    SCHEDULER.test.set(test);
    SCHEDULER.debug.set(debug);
    SCHEDULER.stay.set(stay);
    SCHEDULER.free_at_start.set(mem::available());
    SCHEDULER.image_at_start.set(arch::image_sum());
}

pub fn current() -> Option<Rc<Thread>> {
    SCHEDULER.current.borrow().clone()
}

/// Long work was interrupted between two steps: a tick of the timer came. What was begun
/// stays as it is, and whoever asked for it goes on with it at its next turn.
pub struct Again;

/// Between two steps of long work (FS-56): lets a pending tick of the timer in. When one
/// has come, now or earlier in this entry, the work is to stop here. Work the kernel does
/// of its own accord while units are waiting to run (`help`) stops at the end of its
/// slice instead.
pub fn step() -> Result<(), Again> {
    let until = SCHEDULER.until.get();
    if until != 0 {
        return if arch::clock() < until { Ok(()) } else { Err(Again) };
    }
    away(true);
    if arch::window() { Err(Again) } else { Ok(()) }
}

/// A unit was stopped by name: it stands in the list until it is taken apart.
pub fn stopped(unit: &Rc<Unit>) {
    if !unit.listed.replace(true) {
        SCHEDULER.stopped.push(unit);
    }
}

/// A unit is taken apart: it leaves the list, and nothing refers to it from there.
pub fn unlist(unit: &Rc<Unit>) {
    if unit.listed.replace(false) {
        SCHEDULER.stopped.remove(unit);
    }
}

/// How long the kernel works at a stopped unit of its own accord in each millisecond
/// while units are running: a fiftieth of the time, in microseconds.
const HELP_MICROSECONDS: u64 = 20;

/// A unit stopped is always taken apart (FS-56). Once in a millisecond the kernel looks at
/// the next unit that was stopped by name and is not yet taken apart. If no one has been at
/// it since the kernel last looked at it, because its caller was ended in the middle, the
/// kernel works at taking it apart itself, for `HELP_MICROSECONDS` and the step then under
/// way: its threads out of what they wait in, the units below it stopped, then page by page.
/// When the processor has nothing else to do (`idle`), the kernel works at the next such
/// unit until a tick comes, whoever else is at it. The work is charged to the stopped unit,
/// and so, when it is gone, to its creator (FS-36).
fn help(idle: bool) -> bool {
    let scheduler = &*SCHEDULER;
    let now = arch::clock();
    let per_millisecond = arch::cycles_per_second() / 1000;
    if !idle && now.saturating_sub(scheduler.looked.get()) < per_millisecond {
        return false;
    }
    scheduler.looked.set(now);
    let Some(unit) = scheduler.stopped.pop() else { return false };
    unit.listed.set(false);
    if idle || !unit.worked.replace(false) {
        *scheduler.payer.borrow_mut() = Some(unit.clone());
        if !idle {
            scheduler.until.set(now + per_millisecond * HELP_MICROSECONDS / 1000);
        }
        let _ = unit::end(&unit);
        scheduler.until.set(0);
        unit.worked.set(false);
        account();
        *scheduler.payer.borrow_mut() = None;
    }
    if !unit.gone() {
        stopped(&unit);
    }
    true
}

/// A stretch in which the kernel kept every unit from running ends here, where a unit is
/// resumed or an interrupt is let in, and, if `on`, the next begins: for the seam.
#[cfg(feature = "test-seams")]
fn away(on: bool) {
    let now = arch::clock();
    let since = SCHEDULER.away_since.replace(if on { now } else { u64::MAX });
    SCHEDULER.away_longest.set(SCHEDULER.away_longest.get().max(now.saturating_sub(since)));
}

#[cfg(not(feature = "test-seams"))]
fn away(_: bool) {}

/// The seam `abi::seam::LONGEST_AWAY`: the longest stretch since this was last asked, in
/// nanoseconds.
#[cfg(feature = "test-seams")]
pub fn longest_away() -> u64 {
    nanoseconds(SCHEDULER.away_longest.replace(0))
}

/// Puts a unit among those with something to run, behind the others, unless it is there.
/// One that has nothing, or cannot run, is taken out again when its turn comes.
pub fn queue(unit: &Rc<Unit>) {
    if !unit.queued.replace(true) {
        SCHEDULER.units.push(unit);
    }
}

/// Takes a unit out of the queue: it is taken apart, and nothing is to refer to it.
pub fn unqueue(unit: &Rc<Unit>) {
    if unit.queued.replace(false) {
        SCHEDULER.units.remove(unit);
    }
}

/// Makes a thread runnable, behind the others of its unit.
pub fn ready(thread: &Rc<Thread>) {
    thread.run.set(Run::Ready);
    thread.unit.ready.push(thread);
    queue(&thread.unit);
}

/// The running thread runs no further: it blocked, or its unit ended.
pub fn gone(thread: &Rc<Thread>) {
    let mut current = SCHEDULER.current.borrow_mut();
    if current.as_ref().is_some_and(|current| current.same(thread)) {
        *current = None;
    }
}

/// Stops the running thread until something wakes it with `ready`: it waits in a call or a
/// receive, which its unit's facts count (FS-33).
pub fn block(thread: &Rc<Thread>) {
    thread.run.set(Run::Blocked);
    thread.unit.waits.set(thread.unit.waits.get() + 1);
    gone(thread);
}

/// Drops what the scheduler remembers of a dead thread.
pub fn forget(thread: &Rc<Thread>) {
    let mut fpu = SCHEDULER.fpu.borrow_mut();
    if fpu.as_ref().is_some_and(|owner| owner.same(thread)) {
        *fpu = None;
    }
}

/// Whether the seam of a tick before a fetch fault is armed for the running unit; it is
/// spent by the asking.
#[cfg(feature = "test-seams")]
pub fn take_seam_tick() -> bool {
    current().is_some_and(|thread| thread.unit.seam_tick.replace(false))
}

pub fn first_unit_ended() {
    SCHEDULER.first_unit_ended.set(true);
}

/// The running thread goes to the back of its unit's queue, and its unit behind the others.
pub fn yield_current() {
    if let Some(thread) = SCHEDULER.current.borrow_mut().take() {
        ready(&thread);
    }
}

/// Processor time in a budget's measure: cycles of the clock times a share in percent, so
/// that a share of a cycle is a whole number.
fn weighed(cycles: u64, percent: u64) -> i64 {
    i64::try_from(cycles.saturating_mul(percent)).unwrap_or(i64::MAX)
}

/// Charges the time since the last charge to the unit that pays for it: to its use, which
/// `read-unit` reports (FS-33), and to its budget.
fn account() {
    let now = arch::clock();
    let cycles = now.saturating_sub(SCHEDULER.since.replace(now));
    if let Some(unit) = &*SCHEDULER.payer.borrow() {
        unit.used.set(unit.used.get().saturating_add(cycles));
        unit.budget.set(unit.budget.get().saturating_sub(weighed(cycles, 100)));
    }
}

/// Brings a unit's budget up to now: its share of the time since it was last filled, and no
/// more than a full budget. Called before the share changes, so that each stretch of time
/// fills at the share the unit had in it.
pub fn fill(unit: &Unit) {
    let now = arch::clock();
    let cycles = now.saturating_sub(unit.filled.replace(now));
    let share = unit.share.get();
    let full = weighed(arch::cycles_per_second() / 1000 * FILL_MILLISECONDS, share);
    unit.budget.set(unit.budget.get().saturating_add(weighed(cycles, share)).min(full));
}

/// Whether the unit may run now.
fn has_budget(unit: &Unit) -> bool {
    fill(unit);
    unit.budget.get() > 0
}

/// A unit runs no more: what is in its budget is `to`'s, and what it owes is `to`'s to
/// fill in (FS-36); its share follows, by the caller. `to` is its creator, or the unit
/// above it whose ending took it along. The time up to here is charged first, so that a
/// unit ending itself owes for its own ending.
pub fn give_back(unit: &Unit, to: &Unit) {
    account();
    fill(unit);
    fill(to);
    to.budget.set(to.budget.get().saturating_add(unit.budget.replace(0)));
}

/// A unit's use in nanoseconds, from cycles of the clock.
pub fn nanoseconds(cycles: u64) -> u64 {
    (u128::from(cycles) * 1_000_000_000 / u128::from(arch::cycles_per_second().max(1))) as u64
}

/// How many pages are in use that no unit is charged for, or charged that are not in use:
/// the seam `abi::seam::UNCHARGED_PAGES` (FS-30). In use is what was free before the first
/// unit and is not now.
#[cfg(feature = "test-seams")]
pub fn uncharged(asking: &Rc<Unit>) -> u64 {
    let in_use = SCHEDULER.free_at_start.get().saturating_sub(mem::available());
    in_use.abs_diff(unit::held_by_all(asking))
}

/// An entry from a unit's thread: saves its registers, then does what it entered for.
pub fn from_unit(save: impl FnOnce(&Context), trap: Trap) {
    let thread = current().expect("an entry from a unit with no thread running");
    // What the unit ran is charged to it here; what the kernel now does for it, in `pick`.
    account();
    away(true);
    save(&thread.context);
    match trap {
        Trap::SystemCall => syscall::handle(&thread),
        // About a millisecond has passed: the next thread's turn.
        Trap::Timer => yield_current(),
        Trap::Other => {}
        Trap::Fault(kind, address) => {
            if SCHEDULER.debug.get() {
                println!("dromos: unit {} faulted: kind {kind} at {address:#x}", thread.unit.id);
            }
            unit::fault(&thread, kind, address);
        }
    }
}

/// The first unit in the queue that has something to run and the budget to run it. One
/// with budget to come keeps its place: put behind, a unit with a small share would lose
/// its turn each time, and never run. One that has nothing to run, or no share to fill a
/// budget from, leaves the queue; it comes back with a thread made ready or its share. So
/// what is looked through stays short whatever units build (FS-56): shares add up to 100,
/// and whatever else is met here is met once.
fn next() -> Option<Rc<Unit>> {
    let units = &SCHEDULER.units;
    let mut at = units.first();
    while let Some(unit) = at {
        at = Queue::<Unit>::after(&unit);
        let has_work = if unit.ended.get() { unit.reaps() } else { !unit.faulted.get() && !unit.ready.is_empty() };
        if !has_work || unit.share.get() == 0 {
            units.remove(&unit);
            unit.queued.set(false);
        } else if has_budget(&unit) {
            return Some(unit);
        }
    }
    None
}

/// The context to leave the kernel for: the running thread's while its unit has budget, or
/// that of the next unit's whose has. Idles until there is one.
pub fn pick() -> *const Context {
    let scheduler = &*SCHEDULER;
    loop {
        // The work of the kernel up to here was for the unit that entered. From here on, what
        // it takes to find and resume a thread is charged to that thread's unit.
        account();
        *scheduler.payer.borrow_mut() = None;
        if scheduler.first_unit_ended.get() {
            // Every unit has ended: every page a unit held is free again, or the kernel
            // lost it (FS-18, FS-32).
            match scheduler.free_at_start.get().checked_sub(mem::available()) {
                Some(0) => println!("dromos: all memory given back"),
                lost => println!("dromos: memory NOT given back: {lost:?} pages"),
            }
            // And nothing a unit did changed the kernel's code or constants (FS-16).
            if arch::image_sum() == scheduler.image_at_start.get() {
                println!("dromos: kernel image unchanged");
            } else {
                println!("dromos: kernel image CHANGED");
            }
            println!("dromos: the first unit ended");
            if scheduler.test.get() && !scheduler.stay.get() {
                qemu::exit(true);
            }
            arch::halt();
        }
        help(false);
        // A thread whose unit ended or faulted in this entry runs no further. One whose
        // turn a tick ended while the kernel worked, or whose unit spent its budget in the
        // kernel or between two ticks, stops here.
        let running = current();
        if let Some(thread) = &running {
            if !thread.unit.runs() {
                gone(thread);
                arch::take_tick();
            } else if arch::take_tick() || !has_budget(&thread.unit) {
                yield_current();
            }
        } else {
            arch::take_tick();
        }
        drop(running);
        if scheduler.current.borrow().is_none() {
            if let Some(unit) = next() {
                scheduler.units.remove(&unit);
                if unit.ended.get() {
                    // A unit that ended itself: its turn goes to taking it apart, on its
                    // own time, until a tick. It stays in the queue until it is gone.
                    scheduler.units.push(&unit);
                    *scheduler.payer.borrow_mut() = Some(unit.clone());
                    let _ = unit::end(&unit);
                    continue;
                }
                let thread = unit.ready.pop().expect("a unit seen to have a ready thread has none");
                if unit.ready.is_empty() {
                    unit.queued.set(false);
                } else {
                    scheduler.units.push(&unit);
                }
                thread.run.set(Run::Running);
                *scheduler.current.borrow_mut() = Some(thread);
            }
        }
        let running = current();
        if let Some(thread) = running {
            *scheduler.payer.borrow_mut() = Some(thread.unit.clone());
            // A fault that could not be told in one step is gone on with before the thread
            // runs again, which it then does not (`unit::fault`).
            let fault = match &*thread.work.borrow() {
                Work::Faulting(kind, address) => Some((*kind, *address)),
                _ => None,
            };
            if let Some((kind, address)) = fault {
                *thread.work.borrow_mut() = Work::None;
                unit::fault(&thread, kind, address);
                continue;
            }
            thread.unit.space.activate();
            let mut fpu = scheduler.fpu.borrow_mut();
            if !fpu.as_ref().is_some_and(|owner| owner.same(&thread)) {
                if let Some(owner) = &*fpu {
                    owner.fpu.save();
                }
                thread.fpu.restore();
                *fpu = Some(thread.clone());
            }
            away(false);
            return &raw const thread.context;
        }
        // Nothing to run: time for the units that are stopped and not yet taken apart.
        if help(true) {
            continue;
        }
        away(false);
        arch::idle();
        away(true);
    }
}
