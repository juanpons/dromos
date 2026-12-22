//! Labels and clearance (FS-41 to FS-44, FS-62): sets of 64-bit numbers, each kept sorted in
//! pages charged to the unit it is of (FS-30). The kernel knows that a label is in a set, not
//! what a label means.

use crate::mem::Rc;
use crate::unit::Unit;
use abi::Refusal;
use core::cell::{Cell, RefCell};

const PER_PAGE: usize = 256;
const PAGES: usize = (abi::CLEARANCE_MOST as usize).div_ceil(PER_PAGE);
/// The room a unit's labels have, once it can hold any (FS-62).
pub const LABELS: usize = abi::LABELS_MOST as usize;

type Page = [Cell<u64>; PER_PAGE];

/// Numbers in rising order, each once, with room for as many as it was made for.
pub struct Set {
    pages: [RefCell<Option<Rc<Page>>>; PAGES],
    room: Cell<usize>,
    count: Cell<usize>,
}

impl Set {
    /// An empty set with room for `room` numbers, at most `PAGES * PER_PAGE`. None when memory
    /// is exhausted. Its pages are charged by whoever makes a unit of it (`unit::create`).
    pub fn new(room: usize) -> Option<Set> {
        let set = Set { pages: [const { RefCell::new(None) }; PAGES], room: Cell::new(0), count: Cell::new(0) };
        for page in set.pages.iter().take(room.div_ceil(PER_PAGE)) {
            *page.borrow_mut() = Some(Rc::new([const { Cell::new(0) }; PER_PAGE])?);
        }
        set.room.set(room.min(PAGES * PER_PAGE));
        Some(set)
    }

    /// How many pages it holds.
    pub fn pages(&self) -> u64 {
        self.room.get().div_ceil(PER_PAGE) as u64
    }

    pub fn count(&self) -> usize {
        self.count.get()
    }

    pub fn get(&self, index: usize) -> u64 {
        self.pages[index / PER_PAGE].borrow().as_ref().expect("a label past its set's pages")[index % PER_PAGE].get()
    }

    fn put(&self, index: usize, label: u64) {
        self.pages[index / PER_PAGE].borrow().as_ref().expect("a label past its set's pages")[index % PER_PAGE].set(label);
    }

    /// Where a number is, or where it would go.
    fn find(&self, label: u64) -> Result<usize, usize> {
        let (mut low, mut high) = (0, self.count.get());
        while low < high {
            let middle = (low + high) / 2;
            match self.get(middle) {
                found if found == label => return Ok(middle),
                less if less < label => low = middle + 1,
                _ => high = middle,
            }
        }
        Err(low)
    }

    /// Adds a number; one it holds counts once. False when it has no room for it.
    pub fn add(&self, label: u64) -> bool {
        let Err(at) = self.find(label) else { return true };
        let count = self.count.get();
        if count == self.room.get() {
            return false;
        }
        for index in (at..count).rev() {
            self.put(index + 1, self.get(index));
        }
        self.put(at, label);
        self.count.set(count + 1);
        true
    }

    /// Takes a number out; one it does not hold changes nothing.
    pub fn take(&self, label: u64) {
        let Ok(at) = self.find(label) else { return };
        let count = self.count.get();
        for index in at + 1..count {
            self.put(index - 1, self.get(index));
        }
        self.count.set(count - 1);
    }

    /// Whether every number of this set is in `other`: both are gone through once, in order.
    pub fn within(&self, other: &Set) -> bool {
        let mut theirs = 0;
        for own in 0..self.count.get() {
            let label = self.get(own);
            while theirs < other.count.get() && other.get(theirs) < label {
                theirs += 1;
            }
            if theirs == other.count.get() || other.get(theirs) != label {
                return false;
            }
        }
        true
    }

    /// How many numbers this set and `other` hold together.
    pub fn with(&self, other: &Set) -> usize {
        let (mut own, mut both) = (0, 0);
        for theirs in 0..other.count.get() {
            let label = other.get(theirs);
            while own < self.count.get() && self.get(own) < label {
                own += 1;
            }
            both += usize::from(own < self.count.get() && self.get(own) == label);
        }
        self.count.get() + other.count.get() - both
    }

    /// Takes on every number of `other` (FS-42). The caller has seen that there is room.
    pub fn join(&self, other: &Set) {
        let mut to = self.with(other);
        assert!(to <= self.room.get(), "labels joined past their room");
        let (mut own, mut theirs) = (self.count.get(), other.count.get());
        self.count.set(to);
        // From the top down, in place: what is left of this set when `other` is done is
        // where it belongs.
        while theirs > 0 {
            let label = other.get(theirs - 1);
            to -= 1;
            if own > 0 && self.get(own - 1) > label {
                self.put(to, self.get(own - 1));
                own -= 1;
            } else {
                if own > 0 && self.get(own - 1) == label {
                    own -= 1;
                }
                self.put(to, label);
                theirs -= 1;
            }
        }
    }

    /// Gives its pages up: the unit has ended.
    pub fn clear(&self) {
        self.count.set(0);
        self.room.set(0);
        for page in &self.pages {
            page.borrow_mut().take();
        }
    }
}

/// What a unit may receive: every label, or those listed. It never changes (FS-43).
pub enum Clearance {
    Every,
    Listed(Set),
}

impl Clearance {
    pub fn pages(&self) -> u64 {
        match self {
            Clearance::Every => 0,
            Clearance::Listed(set) => set.pages(),
        }
    }

    pub fn holds_all(&self, labels: &Set) -> bool {
        match self {
            Clearance::Every => true,
            Clearance::Listed(set) => labels.within(set),
        }
    }

    /// Whether it is for no label `other` is not for.
    pub fn within(&self, other: &Clearance) -> bool {
        match (self, other) {
            (_, Clearance::Every) => true,
            (Clearance::Every, Clearance::Listed(_)) => false,
            (Clearance::Listed(own), Clearance::Listed(theirs)) => own.within(theirs),
        }
    }

    pub fn clear(&self) {
        if let Clearance::Listed(set) = self {
            set.clear();
        }
    }
}

/// Whether what `from` sends may be delivered to `to`: every label of the sender is in the
/// receiver's clearance (FS-41), and the receiver's labels with the sender's are no more than
/// a unit holds (FS-62). Asked before anything of a message is looked at or written.
pub fn deliverable(from: &Unit, to: &Unit) -> Result<(), Refusal> {
    if !to.clearance.holds_all(&from.labels) {
        return Err(Refusal::NotCleared);
    }
    if to.labels.with(&from.labels) > LABELS {
        return Err(Refusal::OverQuota);
    }
    Ok(())
}

/// The delivery is made: the receiver's labels are its own and the sender's together (FS-42).
pub fn delivered(from: &Unit, to: &Unit) {
    if from.labels.count() != 0 && !core::ptr::eq(from, to) {
        to.labels.join(&from.labels);
    }
}
