//! Capability tables, and the tree that says which capability was derived from which.
//!
//! A slot holds an object, rights, and four links: the capability it was derived from, its
//! first derivation, and its neighbours among the derivations of the same source. A
//! capability derived from none is a neighbour of the object's other such capabilities,
//! which the object heads. So every capability for an object can be found from the object,
//! and `revoke` is the emptying of a subtree (FS-13, FS-14).
//!
//! Emptying a slot is one step, and is only done to a slot that is ready for it: nothing
//! derived from it, nothing mapped through it, and its object, if this was its last
//! capability, taken apart. Getting it ready is done in steps of bounded size (`release`),
//! each of which leaves a tree and a table every other call can meet (FS-56).

use crate::arch::PAGE;
use crate::mem::Rc;
use crate::object::{self, Kind, Obj};
use crate::sched::{self, Again};
use crate::unit::{Thread, Unit};
use abi::{Refusal, right};
use core::cell::{Cell, RefCell};

pub const PER_PAGE: usize = 32;
pub const TABLE_PAGES: usize = 32;

#[derive(Clone)]
pub enum Object {
    Unit(Rc<Unit>),
    /// A memory object or an endpoint.
    Obj(Rc<Obj>),
    Console,
    NameLineage,
    /// The authority to drop a label (FS-44): this one, or with none named every label.
    Declassify(Option<u64>),
    /// The one reply to a call of this thread (FS-24).
    Reply(Rc<Thread>),
    /// What a capability becomes when its object is destroyed: it answers `ended` (FS-6).
    Ended,
}

/// One slot of one table.
#[derive(Clone)]
pub struct Link {
    page: Rc<SlotPage>,
    index: u8,
}

/// Where the holder mapped the memory object through a capability, and how far: pages
/// `from` to `to` of the object are in the holder's page tables. A mapping being made has
/// `to` below the object's size; one being taken away has `from` above nothing. `undo`: the
/// making met a page it could not map, and what was made is being taken away again.
///
/// Kept in two words, so that a table's page still holds its 32 slots: the address, which
/// is of a whole page and never 0, with the two flags in its lowest bits.
#[derive(Clone, Copy)]
pub struct Mapping {
    at: core::num::NonZeroU64,
    pub from: u32,
    pub to: u32,
}

impl Mapping {
    const WRITE: u64 = 1;
    const UNDO: u64 = 2;

    /// A mapping at `address`, a unit's and so not 0, of which no page is mapped yet.
    pub fn new(address: u64, write: bool) -> Option<Mapping> {
        let at = core::num::NonZeroU64::new(address & !(PAGE - 1) | if write { Self::WRITE } else { 0 })?;
        Some(Mapping { at, from: 0, to: 0 })
    }

    pub fn address(&self) -> u64 {
        self.at.get() & !(PAGE - 1)
    }

    pub fn write(&self) -> bool {
        self.at.get() & Self::WRITE != 0
    }

    pub fn undo(&self) -> bool {
        self.at.get() & Self::UNDO != 0
    }

    /// The same mapping, to be taken away again.
    pub fn undone(self) -> Mapping {
        Mapping { at: self.at | Self::UNDO, ..self }
    }

    /// Where page `index` of the object is mapped.
    pub fn page(&self, index: u32) -> u64 {
        self.address() + index as u64 * PAGE
    }
}

pub struct Cap {
    pub object: Object,
    pub rights: u64,
    pub mapping: Option<Mapping>,
    parent: Option<Link>,
    child: Option<Link>,
    next: Option<Link>,
    previous: Option<Link>,
}

struct Slot {
    generation: Cell<u32>,
    cap: RefCell<Option<Cap>>,
}

pub struct SlotPage {
    /// The unit whose table this is; none once it has ended.
    unit: RefCell<Option<Rc<Unit>>>,
    first: u32,
    slots: [Slot; PER_PAGE],
}

pub struct Table {
    pages: [RefCell<Option<Rc<SlotPage>>>; TABLE_PAGES],
}

impl Link {
    fn slot(&self) -> &Slot {
        &self.page.slots[self.index as usize]
    }

    /// Works on the capability in the slot, which the kernel's own links never leave empty.
    pub fn with<R>(&self, work: impl FnOnce(&mut Cap) -> R) -> R {
        work(self.slot().cap.borrow_mut().as_mut().expect("a link to an empty slot"))
    }

    pub fn handle(&self) -> u64 {
        (self.slot().generation.get() as u64) << 32 | (self.page.first as u64 + self.index as u64)
    }

    pub fn unit(&self) -> Option<Rc<Unit>> {
        self.page.unit.borrow().clone()
    }

    /// Whether both name one slot.
    pub fn same(&self, other: &Link) -> bool {
        self.index == other.index && self.page.same(&other.page)
    }

    /// Whether the slot holds a capability.
    pub fn holds(&self) -> bool {
        self.slot().cap.borrow().is_some()
    }

    /// How many capabilities were derived from this one directly, counted to `most` at most.
    pub fn derived(&self, most: usize) -> usize {
        let mut count = 0;
        let mut at = self.with(|cap| cap.child.clone());
        while let Some(child) = at.filter(|_| count < most) {
            count += 1;
            at = child.with(|cap| cap.next.clone());
        }
        count
    }

    /// The slot has been emptied: no handle that named it names what comes next.
    fn retire(&self) {
        let generation = &self.slot().generation;
        generation.set(generation.get().saturating_add(1));
    }
}

/// The slot a waiting thread came through, as its handle named it. A thread that waits is
/// not looked for when its capability is revoked, dropped or moved (FS-56): whoever would
/// serve it asks whether the slot still holds what it came through (FS-13).
pub struct Through {
    link: Link,
    handle: u64,
}

impl Through {
    pub fn new(link: &Link) -> Through {
        Through { link: link.clone(), handle: link.handle() }
    }

    /// Whether the slot holds the capability it held then: a slot emptied never has the same
    /// handle again.
    pub fn holds(&self) -> bool {
        self.link.holds() && self.link.handle() == self.handle
    }
}

/// The capabilities for an object that were derived from none.
fn head_of(object: &Object) -> Option<&RefCell<Option<Link>>> {
    match object {
        Object::Unit(unit) => Some(&unit.caps),
        Object::Obj(obj) => Some(&obj.caps),
        _ => None,
    }
}

fn first_under(parent: &Option<Link>, object: &Object) -> Option<Link> {
    match parent {
        Some(parent) => parent.with(|cap| cap.child.clone()),
        None => head_of(object).and_then(|head| head.borrow().clone()),
    }
}

fn set_first_under(parent: &Option<Link>, object: &Object, link: Option<Link>) {
    match parent {
        Some(parent) => parent.with(|cap| cap.child = link),
        None => {
            if let Some(head) = head_of(object) {
                *head.borrow_mut() = link;
            }
        }
    }
}

/// The count an endpoint keeps of its capabilities with the right `receive`, for a
/// capability that is one of them (FS-27). It is raised where a capability enters a slot and
/// lowered where one leaves, so a capability moved, which changes slots, leaves it as it was.
fn receive_count(object: &Object, rights: u64) -> Option<&Cell<u64>> {
    match object {
        Object::Obj(obj) if rights & right::RECEIVE != 0 => match &obj.kind {
            Kind::Endpoint { receive, .. } => Some(receive),
            Kind::Memory(_) => None,
        },
        _ => None,
    }
}

/// Takes the capability out of its slot and out of the tree: one step. Nothing is derived
/// from it any more: `hoist` has seen to that.
fn detach(link: &Link) -> Cap {
    let cap = link.slot().cap.borrow_mut().take().expect("a link to an empty slot");
    assert!(cap.child.is_none(), "a capability taken out of the tree with capabilities derived from it");
    if let Some(count) = receive_count(&cap.object, cap.rights) {
        count.set(count.get() - 1);
    }
    match &cap.previous {
        Some(previous) => previous.with(|other| other.next = cap.next.clone()),
        None => set_first_under(&cap.parent, &cap.object, cap.next.clone()),
    }
    if let Some(next) = &cap.next {
        next.with(|other| other.previous = cap.previous.clone());
    }
    cap
}

/// Moves the first capability derived from this one up beside it: it is now derived from
/// what this one was derived from, as everything is when its source is dropped. One step;
/// false when nothing is derived from it.
fn hoist(link: &Link) -> bool {
    let (child, parent, object) = link.with(|cap| (cap.child.clone(), cap.parent.clone(), cap.object.clone()));
    let Some(child) = child else { return false };
    let after = child.with(|cap| cap.next.take());
    if let Some(after) = &after {
        after.with(|cap| cap.previous = None);
    }
    link.with(|cap| cap.child = after);
    let first = first_under(&parent, &object);
    if let Some(first) = &first {
        first.with(|cap| cap.previous = Some(child.clone()));
    }
    child.with(|cap| {
        cap.parent = parent.clone();
        cap.next = first;
    });
    set_first_under(&parent, &object, Some(child));
    true
}

/// Takes away what the holder mapped through a capability (FS-21), a page at a step, from
/// the lowest still mapped. The mapping of a holder that has ended goes with its address
/// space, at once.
pub fn unmapped(link: &Link) -> Result<(), Again> {
    let holder = link.unit().filter(|unit| !unit.ended.get());
    loop {
        let Some(mapping) = link.with(|cap| cap.mapping) else { return Ok(()) };
        let Some(holder) = holder.as_ref().filter(|_| mapping.from < mapping.to) else {
            link.with(|cap| cap.mapping = None);
            return Ok(());
        };
        holder.space.unmap(mapping.page(mapping.from));
        link.with(|cap| cap.mapping = Some(Mapping { from: mapping.from + 1, ..mapping }));
        sched::step()?;
    }
}

/// Makes a slot ready to be emptied, in steps: what was derived from its capability is
/// derived from that one's source (`drop` is not `revoke`), what was mapped through it is
/// unmapped, and an object this is the last capability for, or an endpoint this is the
/// last to receive from (FS-27), is taken apart, while this capability still leads to it.
/// `Again` when a tick interrupted it: called again, it goes on.
pub fn release(link: &Link) -> Result<(), Again> {
    while hoist(link) {
        sched::step()?;
    }
    unmapped(link)?;
    let (object, rights, alone) =
        link.with(|cap| (cap.object.clone(), cap.rights, cap.parent.is_none() && cap.previous.is_none() && cap.next.is_none()));
    if let Object::Obj(obj) = &object {
        let last_to_receive = receive_count(&object, rights).is_some_and(|count| count.get() == 1);
        if alone || last_to_receive {
            object::take_apart(obj, Some(link))?;
        }
    }
    Ok(())
}

/// Empties a slot that is ready for it (`release`, or a capability just made): one step.
/// A call that can no longer be replied to returns `ended` (FS-27).
pub fn remove(link: &Link) {
    let cap = detach(link);
    link.retire();
    match &cap.object {
        // Without a capability an object is no more; `release` has taken it apart, unless
        // this was a capability no call could have met yet.
        Object::Obj(obj) if obj.caps.borrow().is_none() => {
            let _ = object::take_apart(obj, None);
        }
        Object::Reply(caller) => crate::ipc::reply_lost(caller),
        _ => {}
    }
}

/// Empties a slot, as `drop` does: in steps.
pub fn drop(link: &Link) -> Result<(), Again> {
    release(link)?;
    remove(link);
    Ok(())
}

/// Moves the capability in `from` to `to`, a derivation of it made for this and from which
/// nothing was derived (FS-12). `to` takes its place in the tree, so that what was derived
/// from it still is, and a revoke above it still reaches it; `from` is emptied, and what its
/// holder mapped through it is unmapped, as for any emptied slot (FS-21). One step: a
/// message moves only a capability with little derived from it and little mapped through
/// it (`abi::MOVED_MOST_DERIVED`, `abi::MOVED_MOST_PAGES`).
pub fn give(from: &Link, to: &Link) {
    detach(to);
    let mut cap = from.slot().cap.borrow_mut().take().expect("a link to an empty slot");
    from.retire();
    if let (Some(mapping), Some(unit)) = (cap.mapping.take(), from.unit()) {
        for page in mapping.from..mapping.to {
            unit.space.unmap(mapping.page(page));
        }
    }
    match &cap.previous {
        Some(previous) => previous.with(|other| other.next = Some(to.clone())),
        None => set_first_under(&cap.parent, &cap.object, Some(to.clone())),
    }
    if let Some(next) = &cap.next {
        next.with(|other| other.previous = Some(to.clone()));
    }
    let mut at = cap.child.clone();
    while let Some(child) = at {
        at = child.with(|other| {
            other.parent = Some(to.clone());
            other.next.clone()
        });
    }
    *to.slot().cap.borrow_mut() = Some(cap);
}

/// Empties every slot derived from this one, in any table: `revoke`, in steps. Each step
/// takes one capability derived from it directly; what was derived from that one is then
/// derived from this one, and is taken in its turn. So whatever is derived meanwhile from a
/// capability not yet reached is reached too, and the revoke is done when nothing is left.
/// It never takes an endpoint's last capability to receive: a capability's rights are within
/// those of the one it was derived from, which stays.
pub fn revoke(link: &Link) -> Result<(), Again> {
    while let Some(child) = link.with(|cap| cap.child.clone()) {
        drop(&child)?;
        sched::step()?;
    }
    Ok(())
}

/// Turns a capability into one that answers `ended`, keeping its handle: one step, for a
/// capability with nothing derived from it and nothing mapped through it.
pub fn ended(link: &Link) {
    detach(link);
    *link.slot().cap.borrow_mut() =
        Some(Cap { object: Object::Ended, rights: 0, mapping: None, parent: None, child: None, next: None, previous: None });
}

/// Ends every capability for an object, given its head, but `keep`: in steps. The object
/// is destroyed, so no capability for it is made meanwhile, and it does not matter any more
/// which was derived from which.
pub fn end_all(head: &RefCell<Option<Link>>, keep: Option<&Link>) -> Result<(), Again> {
    loop {
        let first = head.borrow().clone();
        let link = match (first, keep) {
            (None, _) => return Ok(()),
            (Some(first), Some(keep)) if first.same(keep) => match first.with(|cap| cap.next.clone()) {
                Some(next) => next,
                None => return Ok(()),
            },
            (Some(first), _) => first,
        };
        while hoist(&link) {
            sched::step()?;
        }
        unmapped(&link)?;
        ended(&link);
        sched::step()?;
    }
}

impl Table {
    pub fn new() -> Table {
        Table { pages: [const { RefCell::new(None) }; TABLE_PAGES] }
    }

    /// The slot a handle names, if the caller's table holds it (FS-8). A capability for a
    /// unit that `create-unit` is still making is not held yet: its handle has not been
    /// returned to anyone.
    pub fn lookup(&self, handle: u64) -> Result<Link, Refusal> {
        let index = (handle & 0xFFFF_FFFF) as usize;
        if index >= PER_PAGE * TABLE_PAGES {
            return Err(Refusal::NoCapability);
        }
        let page = self.pages[index / PER_PAGE].borrow().clone().ok_or(Refusal::NoCapability)?;
        let link = Link { page, index: (index % PER_PAGE) as u8 };
        let slot = link.slot();
        let held = match &*slot.cap.borrow() {
            Some(Cap { object: Object::Unit(unit), .. }) => !unit.building.get(),
            Some(_) => true,
            None => false,
        };
        if !held || slot.generation.get() as u64 != handle >> 32 {
            return Err(Refusal::NoCapability);
        }
        Ok(link)
    }

    /// How many pages the table has. They are the first of `pages`.
    fn size(&self) -> usize {
        self.pages.iter().filter(|entry| entry.borrow().is_some()).count()
    }

    /// Takes back a capability whose handle was never given out, because the call that put
    /// it in the table is refused: the slot is as if never used, and so is the table's last
    /// page if this capability alone made the table grow by it. So the refused call leaves
    /// the unit holding what it held, to the page (FS-29).
    pub fn take_back(&self, unit: &Unit, link: &Link) {
        if link.holds() {
            detach(link);
        }
        let Some(last) = self.size().checked_sub(1) else { return };
        let unused = |slot: &Slot| slot.cap.borrow().is_none() && slot.generation.get() == 0;
        let entry = &self.pages[last];
        if entry.borrow().as_ref().is_some_and(|page| page.same(&link.page) && page.slots.iter().all(unused)) {
            if let Some(page) = entry.borrow_mut().take() {
                *page.unit.borrow_mut() = None;
                unit.uncharge(1);
            }
        }
    }

    fn fill(link: &Link, object: Object, rights: u64, parent: Option<&Link>) {
        let parent = parent.cloned();
        let first = first_under(&parent, &object);
        if let Some(first) = &first {
            first.with(|other| other.previous = Some(link.clone()));
        }
        set_first_under(&parent, &object, Some(link.clone()));
        if let Some(count) = receive_count(&object, rights) {
            count.set(count.get() + 1);
        }
        *link.slot().cap.borrow_mut() =
            Some(Cap { object, rights, mapping: None, parent, child: None, next: first, previous: None });
    }

    /// Puts a capability in the first free slot, derived from `parent` if one is given. The
    /// table's pages are charged to `unit`, whose table this is.
    pub fn insert(&self, unit: &Rc<Unit>, object: Object, rights: u64, parent: Option<&Link>) -> Result<Link, Refusal> {
        let link = self.free_slot(unit)?;
        Self::fill(&link, object, rights, parent);
        Ok(link)
    }

    /// Puts a capability in the slot numbered `index` of a unit that has not started, whose
    /// slots are filled in the order its creator named them and by nothing else: so that
    /// one taken away meanwhile leaves its slot empty, and every other is where the unit
    /// expects it.
    pub fn insert_at(&self, unit: &Rc<Unit>, index: usize, object: Object, rights: u64, parent: Option<&Link>) -> Result<(), Refusal> {
        let page = self.page(unit, index / PER_PAGE)?;
        let link = Link { page, index: (index % PER_PAGE) as u8 };
        if link.holds() {
            return Err(Refusal::BadArgument);
        }
        Self::fill(&link, object, rights, parent);
        Ok(())
    }

    /// The table's page `number`, made and charged to `unit` if the table has not grown to it.
    fn page(&self, unit: &Rc<Unit>, number: usize) -> Result<Rc<SlotPage>, Refusal> {
        let entry = self.pages.get(number).ok_or(Refusal::OverQuota)?;
        if let Some(page) = entry.borrow().clone() {
            return Ok(page);
        }
        unit.charge(1)?;
        let page = Rc::new(SlotPage {
            unit: RefCell::new(Some(unit.clone())),
            first: (number * PER_PAGE) as u32,
            slots: [const { Slot { generation: Cell::new(0), cap: RefCell::new(None) } }; PER_PAGE],
        });
        let Some(page) = page else {
            unit.uncharge(1);
            return Err(Refusal::OverQuota);
        };
        *entry.borrow_mut() = Some(page.clone());
        Ok(page)
    }

    fn free_slot(&self, unit: &Rc<Unit>) -> Result<Link, Refusal> {
        for number in 0..TABLE_PAGES {
            let page = self.page(unit, number)?;
            // A slot emptied 2^32 times is retired, so that no handle ever names two things.
            let free = page.slots.iter().position(|slot| slot.cap.borrow().is_none() && slot.generation.get() != u32::MAX);
            if let Some(index) = free {
                return Ok(Link { page, index: index as u8 });
            }
        }
        // A full table: the unit has had all the kernel keeps for one (FS-30).
        Err(Refusal::OverQuota)
    }

    /// Empties every slot that holds a reply capability: the unit faulted and replies to
    /// nothing more, so each call it had received returns `ended` now (FS-27).
    pub fn drop_replies(&self) {
        for entry in &self.pages {
            let Some(page) = entry.borrow().clone() else { continue };
            for index in 0..PER_PAGE {
                let link = Link { page: page.clone(), index: index as u8 };
                let reply = link.slot().cap.borrow().as_ref().is_some_and(|cap| matches!(cap.object, Object::Reply(_)));
                if reply {
                    remove(&link);
                }
            }
        }
    }

    /// Empties every slot and gives the pages up, a slot at a step: the unit has ended.
    pub fn clear(&self, unit: &Unit) -> Result<(), Again> {
        for entry in &self.pages {
            let Some(page) = entry.borrow().clone() else { continue };
            for index in 0..PER_PAGE {
                let link = Link { page: page.clone(), index: index as u8 };
                if link.holds() {
                    drop(&link)?;
                    sched::step()?;
                }
            }
            *page.unit.borrow_mut() = None;
            entry.borrow_mut().take();
            unit.uncharge(1);
        }
        Ok(())
    }
}
