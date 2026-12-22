//! Memory objects and endpoints: what a unit creates, is charged for, and takes with it when
//! it ends (FS-6).

use crate::cap::{self, Link};
use crate::mem::{Pages, Rc};
use crate::sched::{self, Again};
use crate::unit::{self, Queue, Thread, Unit};
use abi::Refusal;
use core::cell::{Cell, RefCell};

pub struct Obj {
    /// The unit that created it; none once it is taken apart.
    owner: RefCell<Option<Rc<Unit>>>,
    /// The first of the capabilities for it that were derived from none.
    pub caps: RefCell<Option<Link>>,
    /// Its neighbours among what its owner created.
    next: RefCell<Option<Rc<Obj>>>,
    previous: RefCell<Option<Rc<Obj>>>,
    /// It is being taken apart, and when `apart` that is done.
    destroyed: Cell<bool>,
    apart: Cell<bool>,
    pub kind: Kind,
}

pub enum Kind {
    Memory(RefCell<Option<Pages>>),
    /// The threads waiting, and how many capabilities for it carry the right `receive`: at
    /// none it is destroyed (FS-27), since rights only shrink and none can be made again.
    /// `told` is the first of the units whose faults go to it (FS-45).
    Endpoint { callers: Queue<Thread>, receivers: Queue<Thread>, receive: Cell<u64>, told: RefCell<Option<Rc<Unit>>> },
}

impl Obj {
    /// Whether it is destroyed: every capability for it answers `ended`. It is from the
    /// first step of its taking apart, and from the first step of its creator's ending
    /// (FS-6, FS-56).
    pub fn destroyed(&self) -> bool {
        self.destroyed.get() || self.owner.borrow().as_ref().is_none_or(|owner| owner.ended.get())
    }

    /// How many pages a memory object has; 0 for an endpoint or a destroyed object.
    pub fn pages(&self) -> usize {
        match &self.kind {
            Kind::Memory(pages) => pages.borrow().as_ref().map_or(0, Pages::count),
            Kind::Endpoint { .. } => 0,
        }
    }
}

fn create(owner: &Rc<Unit>, kind: Kind) -> Result<Rc<Obj>, Refusal> {
    owner.charge(1)?;
    let first = owner.owned.borrow().clone();
    let obj = Rc::new(Obj {
        owner: RefCell::new(Some(owner.clone())),
        caps: RefCell::new(None),
        next: RefCell::new(first.clone()),
        previous: RefCell::new(None),
        destroyed: Cell::new(false),
        apart: Cell::new(false),
        kind,
    });
    let Some(obj) = obj else {
        owner.uncharge(1);
        return Err(Refusal::OverQuota);
    };
    if let Some(first) = first {
        *first.previous.borrow_mut() = Some(obj.clone());
    }
    *owner.owned.borrow_mut() = Some(obj.clone());
    Ok(obj)
}

/// A memory object of no pages yet, charged to `owner`: `grow` adds them, one at a step.
pub fn create_memory(owner: &Rc<Unit>) -> Result<Rc<Obj>, Refusal> {
    owner.charge(1)?;
    let Some(pages) = Pages::empty() else {
        owner.uncharge(1);
        return Err(Refusal::OverQuota);
    };
    create(owner, Kind::Memory(RefCell::new(Some(pages)))).inspect_err(|_| owner.uncharge(1))
}

/// One zeroed page more for a memory object (FS-17), charged to `owner`, which created it.
pub fn grow(owner: &Unit, obj: &Obj) -> Result<(), Refusal> {
    let Kind::Memory(pages) = &obj.kind else { return Err(Refusal::BadArgument) };
    let mut pages = pages.borrow_mut();
    let pages = pages.as_mut().ok_or(Refusal::Ended)?;
    let cost = pages.next_cost();
    owner.charge(cost)?;
    if !pages.push() {
        owner.uncharge(cost);
        return Err(Refusal::OverQuota);
    }
    Ok(())
}

pub fn create_endpoint(owner: &Rc<Unit>) -> Result<Rc<Obj>, Refusal> {
    let (callers, receivers) = (Queue::new(), Queue::new());
    create(owner, Kind::Endpoint { callers, receivers, receive: Cell::new(0), told: RefCell::new(None) })
}

/// Takes an object apart, in steps (FS-56). From the first, every capability for it answers
/// `ended`, so none is made and nothing is mapped or waits anew. Then every capability for
/// it but `keep`, in any table, becomes one that holds nothing of it, its mapping removed;
/// only then are its pages given back, zeroed, each off its owner's account as it goes
/// (FS-18, FS-30); whoever waits on an endpoint returns `ended` (FS-27), and a faulted unit
/// whose message waited there is ended (FS-45). `keep` is the capability through which it is
/// taken apart, which its holder then drops: it leads here again if a tick interrupts.
pub fn take_apart(obj: &Rc<Obj>, keep: Option<&Link>) -> Result<(), Again> {
    if obj.apart.get() {
        return Ok(());
    }
    obj.destroyed.set(true);
    cap::end_all(&obj.caps, keep)?;
    let owner = obj.owner.borrow().clone();
    let uncharge = |pages: u64| {
        if let Some(owner) = &owner {
            owner.uncharge(pages);
        }
    };
    match &obj.kind {
        Kind::Memory(pages) => loop {
            let mut pages = pages.borrow_mut();
            let Some(left) = pages.as_mut() else { break };
            match left.pop() {
                0 => {
                    *pages = None;
                    uncharge(1);
                }
                freed => uncharge(freed),
            }
            drop(pages);
            sched::step()?;
        },
        Kind::Endpoint { callers, receivers, told, .. } => {
            for queue in [callers, receivers] {
                while let Some(thread) = queue.pop() {
                    crate::ipc::endpoint_gone(&thread);
                    sched::step()?;
                }
            }
            // A unit whose faults went here keeps no reference to it: the page is given
            // back with the last capability, and its creator is charged for it no longer.
            loop {
                let Some(unit) = told.borrow_mut().take() else { break };
                *told.borrow_mut() = unit::told_no_more(&unit);
                sched::step()?;
            }
        }
    }
    // The last step: it is its owner's no longer.
    let next = obj.next.borrow_mut().take();
    let previous = obj.previous.borrow_mut().take();
    if let Some(next) = &next {
        *next.previous.borrow_mut() = previous.clone();
    }
    match (&previous, &owner) {
        (Some(previous), _) => *previous.next.borrow_mut() = next,
        (None, Some(owner)) => *owner.owned.borrow_mut() = next,
        (None, None) => {}
    }
    uncharge(1);
    obj.owner.borrow_mut().take();
    obj.apart.set(true);
    Ok(())
}
