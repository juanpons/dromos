//! Units and their threads: how a unit is made from an image, and how it ends (area 1.1).
//!
//! A unit ends in steps (FS-56). The first step stops it: from then on no thread of it
//! runs, every capability for it and for what it created answers `ended`, and it creates
//! nothing. The steps after it take it apart, the units below it first, each of bounded
//! size and each leaving the unit in a state every other call can meet: a list one item
//! shorter. Whoever ends it pays for the steps: the caller of `end`, call after call, or
//! the unit itself at its own turns when it ended itself (`Unit::reaps`). And a unit stopped
//! is always taken apart: when no one has been at it, because its caller was itself ended
//! or it has no share to run on, the kernel does a step of it (`sched::help`).

use crate::arch::paging::{MapError, Space};
use crate::arch::{Context, Fpu, PAGE, Single};
use crate::cap::{self, Link, Table, Through};
use crate::label::{Clearance, Set};
use crate::mem::{self, Pages, Rc};
use crate::object::{self, Kind, Obj};
use crate::sched::{self, Again};
use crate::syscall::Stop;
use crate::{elf, ipc, serial};
use abi::Refusal;
use core::cell::{Cell, RefCell};

/// The segments of an image the loader accepts, and one more for the first thread's stack.
pub const SEGMENTS: usize = 16;

pub struct Unit {
    pub id: u64,
    /// It is stopped, and being taken apart: no thread of it runs again, it creates
    /// nothing, and every capability for it, and for what it created, answers `ended`.
    pub ended: Cell<bool>,
    /// It is taken apart: its quota and share are its creator's again.
    gone: Cell<bool>,
    /// It takes itself apart, at its own turns and on its own processor time: it ended
    /// itself, or faulted with no one to tell, or was ended from below.
    reaps: Cell<bool>,
    /// A thread of it faulted (FS-45): none runs again, and it is kept until it is ended.
    pub faulted: Cell<bool>,
    /// It is being made by `create-unit`: no handle names it yet (`Table::lookup`).
    pub building: Cell<bool>,
    /// The endpoint its faults go to, if its creator named one and it is not destroyed; and
    /// its neighbours among the units whose faults go there, which the endpoint heads. An
    /// endpoint that is destroyed empties these, so that no unit keeps its page (FS-30).
    fault: RefCell<Option<Rc<Obj>>>,
    fault_next: RefCell<Option<Rc<Unit>>>,
    fault_previous: RefCell<Option<Rc<Unit>>>,
    /// The seam `abi::seam::TICK_BEFORE_FETCH_FAULT` is armed for it.
    #[cfg(feature = "test-seams")]
    pub seam_tick: Cell<bool>,
    pub creator: RefCell<Option<Rc<Unit>>>,
    /// The first unit it created, its neighbours among its creator's, and how many it created.
    child: RefCell<Option<Rc<Unit>>>,
    next: RefCell<Option<Rc<Unit>>>,
    previous: RefCell<Option<Rc<Unit>>>,
    children: Cell<u64>,
    /// Where the ending of this unit has come to: the unit below it that is stopped and
    /// next to be taken apart.
    walk: RefCell<Option<Rc<Unit>>>,
    /// Before that, every unit below it is stopped, from the top down: the last one stopped,
    /// and whether all are.
    sweep: RefCell<Option<Rc<Unit>>>,
    swept: Cell<bool>,
    /// The account: memory in pages. `quota` is what it was given; `given` of it is with
    /// the units it created, `held` is what it holds itself, and the rest is what it has left.
    pub quota: u64,
    pub given: Cell<u64>,
    pub held: Cell<u64>,
    /// The processor: its share in percent, less what it gave to the units it created; what
    /// it used, in cycles of the processor's clock; and its budget, with the clock when it
    /// was last filled, which are the scheduler's.
    pub share: Cell<u64>,
    pub used: Cell<u64>,
    pub budget: Cell<i64>,
    pub filled: Cell<u64>,
    pub space: Space,
    pub table: Table,
    threads: RefCell<Option<Rc<Thread>>>,
    /// Its threads that are ready to run, in turn; whether it is in the scheduler's queue of
    /// units, and its neighbours there; and how many of its threads wait in a call or a
    /// receive.
    pub ready: Queue<Thread>,
    pub queued: Cell<bool>,
    queue_next: RefCell<Option<Rc<Unit>>>,
    queue_previous: RefCell<Option<Rc<Unit>>>,
    /// Whether it is in the scheduler's list of units that were stopped by name and are not
    /// yet taken apart, its neighbours there, and whether anyone has been at taking it apart
    /// since the kernel last looked.
    pub listed: Cell<bool>,
    listed_next: RefCell<Option<Rc<Unit>>>,
    listed_previous: RefCell<Option<Rc<Unit>>>,
    pub worked: Cell<bool>,
    pub waits: Cell<u64>,
    /// The memory of its image and of its first stack.
    segments: [RefCell<Option<Pages>>; SEGMENTS + 1],
    /// The memory objects and endpoints it created.
    pub owned: RefCell<Option<Rc<Obj>>>,
    /// The capabilities for it that were derived from none.
    pub caps: RefCell<Option<Link>>,
    /// Its stamp, with its id: the lineage identity, set at creation and never changed
    /// (FS-38); its labels, which grow at each delivery and shrink by `declassify` (FS-42,
    /// FS-44); and its clearance, which its labels are always within (FS-43).
    pub lineage: ([u8; abi::LINEAGE_BYTES], usize),
    pub labels: Set,
    pub clearance: Clearance,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Run {
    Ready,
    Running,
    Blocked,
    Dead,
}

/// What a blocked thread waits for. An address is that of the system call's argument in the
/// thread's own memory, read again when the wait is over.
pub enum Wait {
    Nothing,
    /// In an endpoint's queue of callers, through this slot (FS-13).
    Call(Rc<Obj>, u64, Through),
    /// In an endpoint's queue of receivers, through this slot.
    Receive(Rc<Obj>, u64, Through),
    /// Delivered; the receiver holds the reply capability in this slot.
    Reply(Link, u64),
    /// Faulted, in an endpoint's queue of callers: the kind of fault and its address (FS-45).
    Fault(Rc<Obj>, u64, u64),
}

/// What `create-unit` was asked for, read once: the call is made again without it being
/// read again, so that what its caller's other threads write meanwhile changes nothing.
pub struct Plan {
    pub image: Rc<Obj>,
    pub quota: u64,
    pub share: u64,
    /// Where the lineage identity is, its length, and whether the caller may name one.
    pub lineage: (u64, u64, bool),
    pub fault: Option<Rc<Obj>>,
    pub labels: (u64, u64),
    pub clearance: (u64, u64),
    pub pass: (u64, u64),
}

/// What a thread's system call has begun and not finished: the call was interrupted between
/// two steps (FS-56), and is made again when the thread next runs. Only what cannot be
/// found again from the call's arguments and the kernel's objects is kept here.
pub enum Work {
    None,
    /// `create-memory`: the object, whose pages are being added; and the object being taken
    /// apart again, with what the call is then refused.
    Memory(Rc<Obj>),
    Unmaking(Rc<Obj>, Refusal),
    /// `map`: how many pages of the range were seen to be free.
    Mapping(u32),
    Unmapping,
    /// `create-unit`: how many of the capabilities to pass were judged; then the numbers it
    /// names being read into the sets, which are charged to the caller until the unit has
    /// them; then the unit being built, with the caller's capability for it once it is in
    /// the table, where its image starts once that is loaded, and how many capabilities
    /// were passed; and the unit being taken apart again, with the refusal.
    Judging(u64),
    Naming(Plan, Clearance, Set, u64),
    Building(Plan, Rc<Unit>, Option<Link>, Option<u64>, u64),
    Unbuilding(Rc<Unit>, Option<Link>, Refusal),
    /// `end`: the unit being ended, which its capability no longer leads to.
    Ending(Rc<Unit>),
    /// A fault whose telling was interrupted: its kind and address (`unit::fault`).
    Faulting(u64, u64),
}

impl Work {
    /// The thread is no more: what it had begun is let go. What it made belongs to its
    /// unit, and goes with it; only the pages of sets no unit has yet are given back here.
    fn abandon(self, unit: &Unit) {
        if let Work::Naming(_, clearance, labels, _) = self {
            unit.uncharge(clearance.pages() + labels.pages());
        }
    }
}

pub struct Thread {
    pub unit: Rc<Unit>,
    pub context: Context,
    pub fpu: Fpu,
    pub run: Cell<Run>,
    pub wait: RefCell<Wait>,
    pub work: RefCell<Work>,
    next_in_unit: RefCell<Option<Rc<Thread>>>,
    queue_next: RefCell<Option<Rc<Thread>>>,
    queue_previous: RefCell<Option<Rc<Thread>>>,
}

/// What can stand in a queue: it holds its neighbours there, the next and the one before.
/// `KIND` tells apart the queues one thing can stand in at the same time.
pub trait Linked<const KIND: usize>: Sized {
    fn links(&self) -> (&RefCell<Option<Rc<Self>>>, &RefCell<Option<Rc<Self>>>);
}

impl Linked<0> for Thread {
    fn links(&self) -> (&RefCell<Option<Rc<Thread>>>, &RefCell<Option<Rc<Thread>>>) {
        (&self.queue_next, &self.queue_previous)
    }
}

impl Linked<0> for Unit {
    fn links(&self) -> (&RefCell<Option<Rc<Unit>>>, &RefCell<Option<Rc<Unit>>>) {
        (&self.queue_next, &self.queue_previous)
    }
}

/// The scheduler's list of stopped units.
impl Linked<1> for Unit {
    fn links(&self) -> (&RefCell<Option<Rc<Unit>>>, &RefCell<Option<Rc<Unit>>>) {
        (&self.listed_next, &self.listed_previous)
    }
}

/// Threads, or units, in order, each in at most one queue of a kind at a time.
pub struct Queue<T: Linked<KIND>, const KIND: usize = 0> {
    first: RefCell<Option<Rc<T>>>,
    last: RefCell<Option<Rc<T>>>,
}

impl<T: Linked<KIND>, const KIND: usize> Queue<T, KIND> {
    pub const fn new() -> Queue<T, KIND> {
        Queue { first: RefCell::new(None), last: RefCell::new(None) }
    }

    pub fn is_empty(&self) -> bool {
        self.first.borrow().is_none()
    }

    pub fn first(&self) -> Option<Rc<T>> {
        self.first.borrow().clone()
    }

    /// The one behind `item` in the queue it is in.
    pub fn after(item: &Rc<T>) -> Option<Rc<T>> {
        item.links().0.borrow().clone()
    }

    pub fn push(&self, item: &Rc<T>) {
        let last = self.last.replace(Some(item.clone()));
        match &last {
            Some(last) => *last.links().0.borrow_mut() = Some(item.clone()),
            None => *self.first.borrow_mut() = Some(item.clone()),
        }
        *item.links().1.borrow_mut() = last;
    }

    pub fn push_front(&self, item: &Rc<T>) {
        let first = self.first.replace(Some(item.clone()));
        match &first {
            Some(first) => *first.links().1.borrow_mut() = Some(item.clone()),
            None => *self.last.borrow_mut() = Some(item.clone()),
        }
        *item.links().0.borrow_mut() = first;
    }

    pub fn pop(&self) -> Option<Rc<T>> {
        let first = self.first.borrow().clone()?;
        self.remove(&first);
        Some(first)
    }

    /// Takes out an item that is in this queue.
    pub fn remove(&self, item: &Rc<T>) {
        let next = item.links().0.borrow_mut().take();
        let previous = item.links().1.borrow_mut().take();
        match &next {
            Some(next) => *next.links().1.borrow_mut() = previous.clone(),
            None => *self.last.borrow_mut() = previous.clone(),
        }
        match &previous {
            Some(previous) => *previous.links().0.borrow_mut() = next,
            None => *self.first.borrow_mut() = next,
        }
    }
}

/// The id the next unit gets: counted up from 1 and never reused (FS-39).
static NEXT_ID: Single<Cell<u64>> = Single::new(Cell::new(1));

impl Unit {
    /// Whether its threads may run: it has neither ended nor faulted.
    pub fn runs(&self) -> bool {
        !self.ended.get() && !self.faulted.get()
    }

    /// Whether it is taken apart: nothing of it is left but its page, while something
    /// still refers to that.
    pub fn gone(&self) -> bool {
        self.gone.get()
    }

    /// Whether it is taking itself apart, and has not done.
    pub fn reaps(&self) -> bool {
        self.reaps.get() && !self.gone.get()
    }

    /// How many pages of its quota it has left.
    pub fn left(&self) -> u64 {
        self.quota - self.given.get() - self.held.get()
    }

    /// Counts `pages` against the quota, or refuses (FS-29).
    pub fn charge(&self, pages: u64) -> Result<(), Refusal> {
        let held = self.held.get().checked_add(pages).filter(|&held| held <= self.quota - self.given.get());
        self.held.set(held.ok_or(Refusal::OverQuota)?);
        Ok(())
    }

    pub fn uncharge(&self, pages: u64) {
        self.held.set(self.held.get().saturating_sub(pages));
    }

    /// A frame charged to this unit, for its page tables.
    pub fn frame(&self) -> Option<u64> {
        self.charge(1).ok()?;
        let frame = mem::alloc_frame();
        if frame.is_none() {
            self.uncharge(1);
        }
        frame
    }

    /// One more page of the unit's own in segment `slot`, which is mapped from `address`
    /// on: the page's number in the segment, for the caller to fill; or none when the
    /// segment has its `count` pages. A refusal leaves the unit to be ended by the caller,
    /// which gives everything back.
    pub fn grow(&self, slot: usize, address: u64, count: usize, write: bool, execute: bool) -> Result<Option<usize>, Refusal> {
        let mut segment = self.segments[slot].borrow_mut();
        if segment.is_none() {
            self.charge(1)?;
            *segment = Pages::empty();
            if segment.is_none() {
                self.uncharge(1);
                return Err(Refusal::OverQuota);
            }
        }
        let pages = segment.as_mut().expect("a segment just made");
        let index = pages.count();
        if index >= count {
            return Ok(None);
        }
        let cost = pages.next_cost();
        self.charge(cost)?;
        if !pages.push() {
            self.uncharge(cost);
            return Err(Refusal::OverQuota);
        }
        match self.space.map(address + index as u64 * PAGE, pages.frame(index), write, execute, &mut || self.frame()) {
            Ok(()) => Ok(Some(index)),
            Err(MapError::NoMemory) => Err(Refusal::OverQuota),
            // A page another segment or the stack occupies.
            Err(MapError::Taken) => Err(Refusal::BadArgument),
        }
    }

    /// Writes into a segment made by `grow`.
    pub fn fill(&self, slot: usize, offset: usize, bytes: &[u8]) -> bool {
        self.segments[slot].borrow().as_ref().is_some_and(|pages| pages.write(offset, bytes))
    }

    /// Names the endpoint this unit's faults go to, at its creation.
    fn tell(unit: &Rc<Unit>, endpoint: Rc<Obj>) {
        let Kind::Endpoint { told, .. } = &endpoint.kind else { return };
        let first = told.replace(Some(unit.clone()));
        if let Some(first) = &first {
            *first.fault_previous.borrow_mut() = Some(unit.clone());
        }
        *unit.fault_next.borrow_mut() = first;
        *unit.fault.borrow_mut() = Some(endpoint);
    }

    /// Forgets the endpoint its faults went to: the unit has ended.
    fn tell_no_one(&self) {
        let next = self.fault_next.borrow_mut().take();
        let previous = self.fault_previous.borrow_mut().take();
        let Some(endpoint) = self.fault.borrow_mut().take() else { return };
        if let Some(next) = &next {
            *next.fault_previous.borrow_mut() = previous.clone();
        }
        match (&previous, &endpoint.kind) {
            (Some(previous), _) => *previous.fault_next.borrow_mut() = next,
            (None, Kind::Endpoint { told, .. }) => *told.borrow_mut() = next,
            (None, Kind::Memory(_)) => {}
        }
    }

    /// How many of its threads wait in a `call` or a `receive` now: for a receiver, for a
    /// caller, or for the reply. A thread of a faulted unit waits in neither.
    pub fn waiting(&self) -> u64 {
        if self.faulted.get() { 0 } else { self.waits.get() }
    }

    /// How many units it created that have not been taken apart, and they.
    pub fn children(&self) -> u64 {
        self.children.get()
    }

    pub fn created(&self) -> impl Iterator<Item = Rc<Unit>> {
        let mut at = self.child.borrow().clone();
        core::iter::from_fn(move || {
            let unit = at.take()?;
            at = unit.next.borrow().clone();
            Some(unit)
        })
    }
}

/// An endpoint is destroyed: `unit`, whose faults went to it, has no one to tell, and keeps
/// nothing of it; if it faults from here on it is ended (FS-45). Returns the next such unit.
pub fn told_no_more(unit: &Unit) -> Option<Rc<Unit>> {
    unit.fault.borrow_mut().take();
    unit.fault_previous.borrow_mut().take();
    unit.fault_next.borrow_mut().take()
}

/// The pages every unit is charged for, counted from any one of them: up to the first unit,
/// then through every unit below it.
#[cfg(feature = "test-seams")]
pub fn held_by_all(unit: &Rc<Unit>) -> u64 {
    let mut first = unit.clone();
    loop {
        let creator = first.creator.borrow().clone();
        match creator {
            Some(creator) => first = creator,
            None => break,
        }
    }
    let mut total = 0;
    let mut at = first.clone();
    loop {
        total += at.held.get();
        let child = at.child.borrow().clone();
        if let Some(child) = child {
            at = child;
            continue;
        }
        // Nothing below: its next neighbour, or that of the nearest unit above that has one.
        loop {
            if at.same(&first) {
                return total;
            }
            let next = at.next.borrow().clone();
            if let Some(next) = next {
                at = next;
                break;
            }
            let creator = at.creator.borrow().clone();
            at = creator.expect("a unit below the first with no creator");
        }
    }
}

/// A new unit with an empty address space and an empty table, which no handle names yet
/// and no thread runs in: the caller loads its image and starts it. The quota and share come
/// out of the creator's (FS-31, FS-36); the first unit has no creator. `fault` is the
/// endpoint its faults go to (FS-45). The pages of its labels and clearance, which the
/// caller made and has checked (FS-43), are charged to it from here (FS-30).
pub fn create(
    creator: Option<&Rc<Unit>>,
    quota: u64,
    share: u64,
    lineage: ([u8; abi::LINEAGE_BYTES], usize),
    labels: Set,
    clearance: Clearance,
    fault: Option<Rc<Obj>>,
) -> Result<Rc<Unit>, Refusal> {
    if let Some(creator) = creator {
        if quota > creator.left() || share > creator.share.get() {
            return Err(Refusal::OverQuota);
        }
    }
    // Its own page, those of its labels and clearance, and the top of its page tables.
    let kept = 1 + labels.pages() + clearance.pages();
    if quota < kept + 1 {
        return Err(Refusal::OverQuota);
    }
    let unit = Rc::new(Unit {
        id: NEXT_ID.get(),
        ended: Cell::new(false),
        gone: Cell::new(false),
        reaps: Cell::new(false),
        faulted: Cell::new(false),
        building: Cell::new(true),
        fault: RefCell::new(None),
        fault_next: RefCell::new(None),
        fault_previous: RefCell::new(None),
        #[cfg(feature = "test-seams")]
        seam_tick: Cell::new(false),
        creator: RefCell::new(creator.cloned()),
        child: RefCell::new(None),
        next: RefCell::new(creator.and_then(|creator| creator.child.borrow().clone())),
        previous: RefCell::new(None),
        children: Cell::new(0),
        walk: RefCell::new(None),
        sweep: RefCell::new(None),
        swept: Cell::new(false),
        quota,
        given: Cell::new(0),
        held: Cell::new(kept),
        share: Cell::new(share),
        used: Cell::new(0),
        budget: Cell::new(0),
        filled: Cell::new(crate::arch::clock()),
        space: Space::empty(),
        table: Table::new(),
        threads: RefCell::new(None),
        ready: Queue::new(),
        queued: Cell::new(false),
        queue_next: RefCell::new(None),
        queue_previous: RefCell::new(None),
        listed: Cell::new(false),
        listed_next: RefCell::new(None),
        listed_previous: RefCell::new(None),
        worked: Cell::new(false),
        waits: Cell::new(0),
        segments: [const { RefCell::new(None) }; SEGMENTS + 1],
        owned: RefCell::new(None),
        caps: RefCell::new(None),
        lineage,
        labels,
        clearance,
    })
    .ok_or(Refusal::OverQuota)?;
    NEXT_ID.set(unit.id + 1);
    // Nothing refers to it yet: refused here, its pages go back as it is dropped.
    if !unit.space.init(&mut || unit.frame()) {
        unit.next.borrow_mut().take();
        unit.creator.borrow_mut().take();
        return Err(Refusal::OverQuota);
    }
    if let Some(endpoint) = fault {
        Unit::tell(&unit, endpoint);
    }
    if let Some(creator) = creator {
        creator.given.set(creator.given.get() + quota);
        // The creator's budget up to here filled at the share it had.
        sched::fill(creator);
        creator.share.set(creator.share.get() - share);
        if let Some(next) = &*unit.next.borrow() {
            *next.previous.borrow_mut() = Some(unit.clone());
        }
        *creator.child.borrow_mut() = Some(unit.clone());
        creator.children.set(creator.children.get() + 1);
    }
    Ok(unit)
}

/// Loads the image into a unit made by `create`, and gives it the stack of its first
/// thread, a page at a time (FS-56): where the image starts, once all of it is there. Made
/// again after an interruption, it goes on from the pages the unit has.
pub fn load(unit: &Rc<Unit>, image: &Pages) -> Result<u64, Stop> {
    let entry = elf::load(unit, image)?;
    let pages = (abi::STACK_BYTES / PAGE) as usize;
    while unit.grow(SEGMENTS, abi::STACK_TOP - abi::STACK_BYTES, pages, true, false)?.is_some() {
        sched::step()?;
    }
    Ok(entry)
}

/// A further thread of the unit (FS-7), charged to it.
pub fn start_thread(unit: &Rc<Unit>, entry: u64, stack_top: u64, argument: u64) -> Result<(), Refusal> {
    let context = Context::new(entry, stack_top, argument).ok_or(Refusal::BadArgument)?;
    unit.charge(1)?;
    let thread = Rc::new(Thread {
        unit: unit.clone(),
        context,
        fpu: Fpu::new(),
        run: Cell::new(Run::Blocked),
        wait: RefCell::new(Wait::Nothing),
        work: RefCell::new(Work::None),
        next_in_unit: RefCell::new(unit.threads.borrow().clone()),
        queue_next: RefCell::new(None),
        queue_previous: RefCell::new(None),
    });
    let Some(thread) = thread else {
        unit.uncharge(1);
        return Err(Refusal::OverQuota);
    };
    *unit.threads.borrow_mut() = Some(thread.clone());
    sched::ready(&thread);
    Ok(())
}

/// A thread of the unit faulted (FS-45): no thread of the unit runs again. The unit keeps
/// what it holds, and reads as faulted, until it is ended; but for its reply capabilities,
/// whose callers return `ended` (FS-27). Its creator is told on the endpoint it named; a
/// unit with no one to tell is ended.
///
/// Stopping the unit is one step: its other threads are left where they are, ready or
/// waiting, and are passed over by whoever would run or serve them. Finding a receiver for
/// the message is not: receivers that wait no longer are passed over in steps, and when a
/// tick interrupts that, nothing of the unit has changed and the scheduler comes back here
/// before the thread runs again (`Work::Faulting`).
pub fn fault(thread: &Rc<Thread>, kind: u64, address: u64) {
    let unit = &thread.unit;
    let endpoint = unit.fault.borrow().clone().filter(|endpoint| !endpoint.destroyed());
    let told = match &endpoint {
        Some(endpoint) => match ipc::fault(thread, endpoint, kind, address) {
            Ok(told) => told,
            Err(Again) => {
                *thread.work.borrow_mut() = Work::Faulting(kind, address);
                return;
            }
        },
        None => false,
    };
    unit.faulted.set(true);
    sched::gone(thread);
    thread.run.set(Run::Blocked);
    unit.table.drop_replies();
    if !told {
        doom(unit);
    }
}

/// Ends a unit that no call ends: a faulted unit whose message can reach no one (FS-45). It
/// is stopped here, in one step, and takes itself apart at its own turns.
pub fn doom(unit: &Rc<Unit>) {
    stop(unit);
    unit.reaps.set(true);
    sched::queue(unit);
}

/// Stops a unit, in one step of bounded size: from here on no thread of it runs, and it
/// answers `ended`. Every call it had received and not replied to returns `ended` now
/// (FS-27): at most a table of reply capabilities are emptied.
fn stop(unit: &Rc<Unit>) {
    if !unit.ended.replace(true) {
        unit.table.drop_replies();
    }
}

/// Ends a unit and every unit below it (FS-4, FS-5), in steps (FS-56). The first step
/// stops the unit; the next stop every unit below it, from the top down; then they are
/// taken apart, the lowest first. `Again` when a tick interrupted it: whoever called goes
/// on by calling again.
///
/// When the thread that asks is itself in a unit being ended, by ending its own unit or one
/// above it, it cannot go on asking: from where its own unit is stopped, the unit ended
/// takes itself apart, on the time and share of the units stopped so far, the asker's among
/// them.
pub fn end(root: &Rc<Unit>) -> Result<(), Again> {
    let asks_from = |unit: &Rc<Unit>| sched::current().is_some_and(|thread| thread.unit.same(unit));
    let hand_over = || {
        root.reaps.set(true);
        sched::queue(root);
        Err(Again)
    };
    if root.gone.get() {
        return Ok(());
    }
    // It is stopped by name: the kernel sees to it that it is taken apart, whoever is at it.
    stop(root);
    sched::stopped(root);
    root.worked.set(true);
    if asks_from(root) {
        return hand_over();
    }
    // First every unit below it is stopped, a unit at a step, each before the units it
    // created: a stopped unit creates nothing, so what is below it stays as it is found,
    // and what a unit not yet reached creates meanwhile is below that one and reached with
    // it. What each had to run on is the root's from then. Nothing is taken apart before
    // all are stopped.
    while !root.swept.get() {
        // The last one stopped; or the root, at first and when another's ending has taken
        // that one apart, which then begins again: stopping twice changes nothing.
        let at = root.sweep.borrow().clone().filter(|at| !at.gone.get()).unwrap_or_else(|| root.clone());
        // The next: the first it created, or else the next neighbour of it or of the
        // nearest unit above it that has one, below the root.
        let mut next = at.child.borrow().clone();
        let mut from = at;
        while next.is_none() && !from.same(root) {
            next = from.next.borrow().clone();
            let above = from.creator.borrow().clone();
            match above {
                Some(above) if next.is_none() => from = above,
                _ => break,
            }
        }
        let Some(unit) = next else {
            root.swept.set(true);
            root.sweep.borrow_mut().take();
            break;
        };
        stop(&unit);
        sched::give_back(&unit, root);
        root.share.set(root.share.get() + unit.share.replace(0));
        // With that share a unit that takes itself apart may have its turns again.
        if root.reaps() {
            sched::queue(root);
        }
        *root.sweep.borrow_mut() = Some(unit.clone());
        if asks_from(&unit) {
            return hand_over();
        }
        sched::step()?;
    }
    loop {
        // Where the ending has come to: a unit below this one, stopped as every unit between
        // them is; or this one, at first and when another's ending has taken that one apart.
        let at = root.walk.borrow().clone().filter(|at| !at.gone.get()).unwrap_or_else(|| root.clone());
        stop_threads(&at)?;
        let child = at.child.borrow().clone();
        if let Some(child) = child {
            stop(&child);
            sched::give_back(&child, root);
            root.share.set(root.share.get() + child.share.replace(0));
            // With that share a unit that takes itself apart may have its turns again.
            if root.reaps() {
                sched::queue(root);
            }
            *root.walk.borrow_mut() = Some(child.clone());
            if asks_from(&child) {
                return hand_over();
            }
            sched::step()?;
            continue;
        }
        let above = at.creator.borrow().clone();
        take_apart(&at)?;
        if at.same(root) {
            return Ok(());
        }
        *root.walk.borrow_mut() = above;
    }
}

/// Takes the threads of a stopped unit out of whatever they wait in, one at a step.
fn stop_threads(unit: &Rc<Unit>) -> Result<(), Again> {
    loop {
        let Some(thread) = unit.threads.borrow().clone() else { return Ok(()) };
        *unit.threads.borrow_mut() = thread.next_in_unit.borrow_mut().take();
        match thread.run.replace(Run::Dead) {
            Run::Ready => unit.ready.remove(&thread),
            Run::Running => sched::gone(&thread),
            Run::Blocked | Run::Dead => {}
        }
        ipc::forget(&thread);
        sched::forget(&thread);
        serial::forget(&thread);
        thread.work.replace(Work::None).abandon(unit);
        unit.uncharge(1);
        sched::step()?;
    }
}

/// Takes apart a unit that is stopped and has no unit below it, in steps: what it created
/// (FS-6), what it held, its address space and its memory, each page off its account as it
/// is given back (FS-30); then the capabilities for it, and in one last step its account,
/// which is its creator's again (FS-32).
fn take_apart(unit: &Rc<Unit>) -> Result<(), Again> {
    if unit.gone.get() {
        return Ok(());
    }
    loop {
        let Some(obj) = unit.owned.borrow().clone() else { break };
        object::take_apart(&obj, None)?;
    }
    unit.table.clear(unit)?;
    unit.tell_no_one();
    while !unit.space.destroy_step(&mut |frame| {
        mem::free_frame(frame);
        unit.uncharge(1);
    }) {
        sched::step()?;
    }
    for segment in &unit.segments {
        loop {
            let mut pages = segment.borrow_mut();
            let Some(left) = pages.as_mut() else { break };
            match left.pop() {
                0 => {
                    *pages = None;
                    unit.uncharge(1);
                }
                freed => unit.uncharge(freed),
            }
            drop(pages);
            sched::step()?;
        }
    }
    unit.uncharge(unit.labels.pages() + unit.clearance.pages());
    unit.labels.clear();
    unit.clearance.clear();
    cap::end_all(&unit.caps, None)?;

    // The last step: nothing is left of it but its own page.
    assert!(unit.held.get() == 1, "a unit taken apart is still charged {} pages", unit.held.get());
    unit.held.set(0);
    unit.gone.set(true);
    unit.walk.borrow_mut().take();
    unit.sweep.borrow_mut().take();
    sched::unqueue(unit);
    sched::unlist(unit);
    let next = unit.next.borrow_mut().take();
    let previous = unit.previous.borrow_mut().take();
    if let Some(next) = &next {
        *next.previous.borrow_mut() = previous.clone();
    }
    if let Some(creator) = unit.creator.borrow_mut().take() {
        // Its quota and share are its creator's again (FS-32).
        sched::give_back(unit, &creator);
        creator.given.set(creator.given.get() - unit.quota);
        creator.share.set(creator.share.get() + unit.share.replace(0));
        creator.children.set(creator.children.get() - 1);
        match &previous {
            Some(previous) => *previous.next.borrow_mut() = next,
            None => *creator.child.borrow_mut() = next,
        }
        // With its share back, the creator may have something to run on again.
        sched::queue(&creator);
    } else {
        sched::first_unit_ended();
    }
    Ok(())
}
