//! Entry: the one way in from a unit. It finds the handle in the caller's table, checks the
//! right, checks every address passed, and only then calls a part (FS-8 to FS-10, FS-47).
//!
//! A call whose work grows with what it is asked, or with what units have built, does it in
//! steps (FS-56, `sched::step`). When a tick of the timer interrupts it between two steps
//! it returns `Outcome::Again`: the thread goes back to its `syscall` instruction with its
//! registers as they were, and makes the same call when it next runs. The call made again
//! finds what is left to do in the kernel's objects, each of which every other call can
//! meet as the step left it; or, where it was making something no handle names yet, in the
//! thread (`unit::Work`). Its time is its caller's as it goes.

use crate::arch::{PAGE, Single, USER_END, USER_START};
use crate::cap::{self, Link, Mapping, Object};
use crate::label::{self, Clearance, Set};
use crate::mem::{Pages, Rc};
use crate::object::{self, Kind, Obj};
use crate::sched::Again;
use crate::unit::{self, Plan, Thread, Unit, Work};
use crate::{ipc, sched, serial};
use abi::{Refusal, call, right};
use core::cell::RefCell;

/// What a system call came to.
pub enum Outcome {
    /// It returns this value now.
    Done(u64),
    /// The thread waits, or is no more; its result, if any, is set by whoever wakes it.
    Left,
    /// A tick interrupted it between two steps: the thread makes the call again.
    Again,
    /// It must wait for another thread's work to be out: the thread gives the processor up
    /// and then makes the call again.
    Wait,
}

pub type Result = core::result::Result<Outcome, Refusal>;

/// Why work in steps stopped before it was done: interrupted, or refused.
pub enum Stop {
    Again,
    Refused(Refusal),
}

impl From<Again> for Stop {
    fn from(_: Again) -> Stop {
        Stop::Again
    }
}

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Stop {
        Stop::Refused(refusal)
    }
}

type Stepped = core::result::Result<Outcome, Stop>;

fn settle(result: Stepped) -> Result {
    match result {
        Ok(outcome) => Ok(outcome),
        Err(Stop::Again) => Ok(Outcome::Again),
        Err(Stop::Refused(refusal)) => Err(refusal),
    }
}

/// What work in steps that cannot be refused came to.
fn done(result: core::result::Result<(), Again>) -> Outcome {
    match result {
        Ok(()) => Outcome::Done(0),
        Err(Again) => Outcome::Again,
    }
}

/// Where a message rests between two units' memories. The kernel does one thing at a time,
/// so one is enough.
pub static BOUNCE: Single<RefCell<[u8; abi::MESSAGE_BYTES as usize]>> =
    Single::new(RefCell::new([0; abi::MESSAGE_BYTES as usize]));

/// The capability a handle names, if it carries `rights`: no-capability, then ended, then
/// no-right, in that order. An object answers `ended` from the first step of its taking
/// apart, and of its creator's (FS-6, FS-56).
pub fn capability(unit: &Unit, handle: u64, rights: u64) -> core::result::Result<(Link, Object), Refusal> {
    let link = unit.table.lookup(handle)?;
    let (object, held) = link.with(|cap| (cap.object.clone(), cap.rights));
    let ended = match &object {
        Object::Ended => true,
        Object::Unit(unit) => unit.ended.get(),
        Object::Obj(obj) => obj.destroyed(),
        // The caller it would reply to runs no more (FS-27).
        Object::Reply(caller) => !caller.unit.runs(),
        _ => false,
    };
    if ended {
        return Err(Refusal::Ended);
    }
    if held & rights != rights {
        return Err(Refusal::NoRight);
    }
    Ok((link, object))
}

/// A memory object or an endpoint behind a handle.
pub fn obj(unit: &Unit, handle: u64, rights: u64) -> core::result::Result<(Link, Rc<Obj>), Refusal> {
    match capability(unit, handle, rights)? {
        (link, Object::Obj(obj)) => Ok((link, obj)),
        _ => Err(Refusal::BadArgument),
    }
}

/// Whether a handle names the caller's own unit with `create`: what making a memory object,
/// an endpoint or a thread needs (FS-9).
fn own(unit: &Rc<Unit>, handle: u64) -> core::result::Result<(), Refusal> {
    match capability(unit, handle, right::CREATE)? {
        (_, Object::Unit(named)) if named.same(unit) => Ok(()),
        _ => Err(Refusal::BadArgument),
    }
}

/// Reads a plain structure of the ABI from the caller's memory.
pub fn read<const N: usize>(unit: &Unit, address: u64) -> core::result::Result<[u8; N], Refusal> {
    let mut bytes = [0; N];
    if unit.space.copy_in(address, &mut bytes) { Ok(bytes) } else { Err(Refusal::BadArgument) }
}

/// The 64-bit number at `index` of a structure's bytes.
pub fn word(bytes: &[u8], index: usize) -> u64 {
    u64::from_le_bytes(bytes[index * 8..index * 8 + 8].try_into().expect("eight bytes"))
}

pub fn handle(thread: &Rc<Thread>) {
    let unit = &thread.unit;
    let [a, b, c] = thread.context.arguments();
    let result = match thread.context.number() {
        call::EXIT => {
            // The unit is stopped here, and takes itself apart at its own turns.
            let _ = unit::end(unit);
            Ok(Outcome::Left)
        }
        call::YIELD => {
            thread.context.set_result(0, 0);
            sched::yield_current();
            Ok(Outcome::Left)
        }
        call::STAMP => stamp(unit, a),
        call::DERIVE => derive(unit, a, b),
        call::DROP => unit.table.lookup(a).map(|link| done(cap::drop(&link))),
        call::REVOKE => capability(unit, a, 0).map(|(link, _)| done(cap::revoke(&link))),
        call::CREATE_MEMORY => settle(create_memory(thread, a, b)),
        call::MAP => settle(map(thread, a, b, c)),
        call::UNMAP => unmap(thread, a, b),
        call::CREATE_ENDPOINT => create_endpoint(unit, a),
        call::CALL => ipc::call(thread, a, b),
        call::RECEIVE => ipc::receive(thread, a, b),
        call::REPLY => ipc::reply(thread, a, b),
        call::CREATE_UNIT => settle(create_unit(thread, a)),
        call::END => end(thread, a),
        call::READ_UNIT => read_unit(unit, a, b, c),
        call::START_THREAD => {
            own(unit, a).and_then(|()| unit::start_thread(unit, b, c, 0)).map(|()| Outcome::Done(0))
        }
        call::WRITE_CONSOLE => write_console(thread, a, b, c),
        call::DECLASSIFY => declassify(unit, a, b).map(|_| {
            unit.labels.take(b);
            Outcome::Done(0)
        }),
        call::CREATE_DECLASSIFY => declassify(unit, a, b).and_then(|link| {
            let new = unit.table.insert(unit, Object::Declassify(Some(b)), 0, Some(&link))?;
            Ok(Outcome::Done(new.handle()))
        }),
        call::TEST_SEAM => test_seam(unit, a, b, c),
        // Any other number is no call.
        _ => Err(Refusal::BadArgument),
    };
    // A thread whose unit ended in the call has no one to return to.
    if !unit.runs() {
        return;
    }
    match result {
        Ok(Outcome::Done(value)) => thread.context.set_result(0, value),
        Ok(Outcome::Left) => {}
        Ok(Outcome::Again) => thread.context.again(),
        Ok(Outcome::Wait) => {
            thread.context.again();
            sched::yield_current();
        }
        Err(refusal) => thread.context.set_result(refusal as u64, 0),
    }
}

/// The caller's own stamp, and its labels where the stamp it passed asks for them.
fn stamp(unit: &Unit, address: u64) -> Result {
    let stamp = ipc::stamp_of(unit);
    if unit.space.copy_out(address, &stamp) && ipc::write_labels(unit, unit, address) {
        Ok(Outcome::Done(0))
    } else {
        Err(Refusal::BadArgument)
    }
}

/// The declassify capability a handle names, if it is for `label` or for every label (FS-44):
/// what `declassify` and `create-declassify` both need.
fn declassify(unit: &Unit, handle: u64, label: u64) -> core::result::Result<Link, Refusal> {
    match capability(unit, handle, 0)? {
        (link, Object::Declassify(of)) if of.is_none_or(|of| of == label) => Ok(link),
        (_, Object::Declassify(_)) => Err(Refusal::NoRight),
        _ => Err(Refusal::BadArgument),
    }
}

fn derive(unit: &Rc<Unit>, handle: u64, rights: u64) -> Result {
    let (link, object) = capability(unit, handle, rights)?;
    if matches!(object, Object::Reply(_)) {
        return Err(Refusal::BadArgument);
    }
    let new = unit.table.insert(unit, object, rights, Some(&link))?;
    Ok(Outcome::Done(new.handle()))
}

/// `create-memory`: the object is made with no page, and its pages are added one at a step.
/// Until it has them all no capability names it: it is the thread's, and made again the
/// call goes on with it. Whether it fits the quota is seen before anything is made (FS-29);
/// if the quota is spent by another thread meanwhile, what was made is taken apart again,
/// in steps, and the call is then refused.
fn create_memory(thread: &Rc<Thread>, handle: u64, pages: u64) -> Stepped {
    let unit = &thread.unit;
    let obj = match thread.work.replace(Work::None) {
        Work::Memory(obj) => obj,
        Work::Unmaking(obj, refusal) => return unmake(thread, obj, refusal),
        _ => {
            own(unit, handle)?;
            if pages == 0 {
                return Err(Refusal::BadArgument.into());
            }
            if pages > Pages::MOST as u64 {
                return Err(Refusal::TooLarge.into());
            }
            if pages + Pages::overhead(pages as usize) as u64 + 1 > unit.left() {
                return Err(Refusal::OverQuota.into());
            }
            object::create_memory(unit)?
        }
    };
    while (obj.pages() as u64) < pages {
        if let Err(refusal) = object::grow(unit, &obj) {
            return unmake(thread, obj, refusal);
        }
        if sched::step().is_err() {
            *thread.work.borrow_mut() = Work::Memory(obj);
            return Err(Stop::Again);
        }
    }
    match unit.table.insert(unit, Object::Obj(obj.clone()), right::READ | right::WRITE | right::MAP, None) {
        Ok(link) => Ok(Outcome::Done(link.handle())),
        Err(refusal) => unmake(thread, obj, refusal),
    }
}

/// Takes apart a memory object that `create-memory` could not finish, then refuses the call.
fn unmake(thread: &Rc<Thread>, obj: Rc<Obj>, refusal: Refusal) -> Stepped {
    match object::take_apart(&obj, None) {
        Ok(()) => Err(refusal.into()),
        Err(Again) => {
            *thread.work.borrow_mut() = Work::Unmaking(obj, refusal);
            Err(Stop::Again)
        }
    }
}

fn create_endpoint(unit: &Rc<Unit>, handle: u64) -> Result {
    own(unit, handle)?;
    let obj = object::create_endpoint(unit)?;
    // Its first capability is its creator's; without one it is destroyed.
    match unit.table.insert(unit, Object::Obj(obj.clone()), right::CALL | right::RECEIVE, None) {
        Ok(link) => Ok(Outcome::Done(link.handle())),
        Err(refusal) => {
            // Nothing waits on it and nothing names it: one step.
            let _ = object::take_apart(&obj, None);
            Err(refusal)
        }
    }
}

/// `map`, a page at a step. First every page of the range is seen to be free, and the page
/// tables it needs to be within the quota, before anything is mapped: a call refused for
/// either changes nothing (FS-29). Then the capability says where it is mapped and how far
/// (`cap::Mapping`), and the pages follow. A mapping half made is one every other call can
/// meet: `unmap`, and whatever empties the slot, take away as much as is there.
///
/// Made again, the call goes on with the mapping the capability holds, if it is this one.
/// If another thread of the unit has meanwhile mapped into the range or spent the quota, a
/// page cannot be mapped: what was mapped is taken away again and the call starts anew,
/// which then says what is wrong.
fn map(thread: &Rc<Thread>, handle: u64, address: u64, rights: u64) -> Stepped {
    let unit = &thread.unit;
    let mut seen = match thread.work.replace(Work::None) {
        Work::Mapping(seen) => Some(seen),
        _ => None,
    };
    let interrupted = |seen: u32| {
        *thread.work.borrow_mut() = Work::Mapping(seen);
        Stop::Again
    };
    // The handle and its rights before the arguments (FS-64): to map, and of what `rights`
    // asks for what a mapping can be given, to read and to write. Any other right asked
    // for is no right a mapping has, whoever holds it: `bad-argument` below (FS-52).
    let (link, obj) = obj(unit, handle, right::MAP | rights & (right::READ | right::WRITE))?;
    if rights != right::READ && rights != right::READ | right::WRITE {
        return Err(Refusal::BadArgument.into());
    }
    let Kind::Memory(pages) = &obj.kind else { return Err(Refusal::BadArgument.into()) };
    let pages = pages.borrow();
    let pages = pages.as_ref().ok_or(Refusal::Ended)?;
    let count = pages.count() as u32;
    let write = rights & right::WRITE != 0;
    let end = (count as u64).checked_mul(PAGE).and_then(|length| address.checked_add(length));
    if address < USER_START || address % PAGE != 0 || end.is_none_or(|end| end > USER_END) {
        return Err(Refusal::BadArgument.into());
    }
    // Whether the mapping the capability holds is this call's: made by it, now or before
    // it was interrupted. A capability maps its object once.
    let mut ours = seen.is_some();
    loop {
        let Some(mapping) = link.with(|cap| cap.mapping) else {
            let mut free = seen.take().unwrap_or(0);
            while free < count {
                if unit.space.present(address + free as u64 * PAGE) {
                    return Err(Refusal::BadArgument.into());
                }
                free += 1;
                sched::step().map_err(|_| interrupted(free))?;
            }
            if unit.space.tables_for(address, count as usize) > unit.left() {
                return Err(Refusal::OverQuota.into());
            }
            link.with(|cap| cap.mapping = Mapping::new(address, write));
            ours = true;
            continue;
        };
        if !ours || mapping.address() != address || mapping.write() != write {
            return Err(Refusal::BadArgument.into());
        }
        if mapping.undo() || mapping.from != 0 {
            // It is being taken away, by this call or by another thread's `unmap`: that
            // first, then anew.
            cap::unmapped(&link).map_err(|_| interrupted(0))?;
            continue;
        }
        if mapping.to == count {
            return Ok(Outcome::Done(0));
        }
        let frame = pages.frame(mapping.to as usize);
        let mut next = mapping;
        match unit.space.map(mapping.page(mapping.to), frame, write, false, &mut || unit.frame()) {
            Ok(()) => next.to += 1,
            Err(_) => next = mapping.undone(),
        }
        link.with(|cap| cap.mapping = Some(next));
        sched::step().map_err(|_| interrupted(count))?;
    }
}

/// `unmap`, a page at a step. Made again, it goes on with what is still mapped; when
/// another thread has taken the rest away meanwhile, it is done.
fn unmap(thread: &Rc<Thread>, handle: u64, address: u64) -> Result {
    let unit = &thread.unit;
    let begun = matches!(thread.work.replace(Work::None), Work::Unmapping);
    let (link, _) = obj(unit, handle, 0)?;
    match link.with(|cap| cap.mapping) {
        Some(mapping) if mapping.address() == address => match cap::unmapped(&link) {
            Ok(()) => Ok(Outcome::Done(0)),
            Err(Again) => {
                *thread.work.borrow_mut() = Work::Unmapping;
                Ok(Outcome::Again)
            }
        },
        None if begun => Ok(Outcome::Done(0)),
        _ => Err(Refusal::BadArgument),
    }
}

/// `create-unit`, in steps. What it is asked is read and judged first, its handles before
/// any other argument (FS-64); then the numbers it names as labels and clearance are read
/// into sets, one at a step; then the unit is made, with no thread and no handle to it, its
/// image loaded a page at a step and its capabilities passed one at a step; and in the last
/// step its first thread is started and its creator's capability for it comes to light.
/// Refused at any step, it leaves nothing: what was made is taken apart, in steps too,
/// before the refusal is returned.
fn create_unit(thread: &Rc<Thread>, address: u64) -> Stepped {
    let mut work = match thread.work.replace(Work::None) {
        Work::Judging(judged) => judge(thread, address, judged)?,
        work @ (Work::Naming(..) | Work::Building(..) | Work::Unbuilding(..)) => work,
        _ => judge(thread, address, 0)?,
    };
    if let Work::Naming(plan, clearance, labels, named) = work {
        work = name(thread, plan, clearance, labels, named)?;
    }
    match work {
        Work::Building(plan, new, mut held, mut entry, mut passed) => {
            match build(&thread.unit, &plan, &new, &mut held, &mut entry, &mut passed) {
                Ok(handle) => Ok(Outcome::Done(handle)),
                Err(Stop::Again) => {
                    *thread.work.borrow_mut() = Work::Building(plan, new, held, entry, passed);
                    Err(Stop::Again)
                }
                Err(Stop::Refused(refusal)) => unbuild(thread, new, held, refusal),
            }
        }
        Work::Unbuilding(new, held, refusal) => unbuild(thread, new, held, refusal),
        _ => Err(Refusal::BadArgument.into()),
    }
}

/// How far the judging of the capabilities to pass has come: how many, and in this bit
/// whether a reply capability was among them.
const REPLY_SEEN: u64 = 1 << 32;

/// The first part of `create-unit`: reads what is asked, judges every handle it names, with
/// its rights, before any other argument (FS-8, FS-10, FS-64), then the arguments that need
/// nothing read, and makes the empty sets for the numbers it names. Nothing is made before
/// that: interrupted, it goes on from the capability it had come to.
fn judge(thread: &Rc<Thread>, address: u64, judged: u64) -> core::result::Result<Work, Stop> {
    let unit = &thread.unit;
    let arguments = read::<{ size_of::<abi::CreateUnit>() }>(unit, address)?;
    let field = |index| word(&arguments, index);
    let (image, quota, share) = (field(0), field(1), field(2));
    let (lineage_at, lineage_length, name_lineage) = (field(3), field(4), field(5));
    let (labels, clearance) = ((field(6), field(7)), (field(8), field(9)));
    let (pass_at, pass_count) = (field(11), field(12));

    let (_, image) = capability(unit, image, right::READ)?;
    // The lineage identity is the creator's, whatever it names, unless it holds the authority
    // to name another (FS-40).
    let names = name_lineage != abi::NO_HANDLE;
    if names && !matches!(capability(unit, name_lineage, 0)?.1, Object::NameLineage) {
        return Err(Refusal::NoRight.into());
    }
    // The endpoint its faults go to (FS-45): the creator must be able to call on it.
    let fault = match field(10) {
        abi::NO_HANDLE => None,
        handle => Some(capability(unit, handle, right::CALL)?.1),
    };
    if pass_count > (cap::PER_PAGE * cap::TABLE_PAGES) as u64 {
        return Err(Refusal::TooLarge.into());
    }
    let mut reply = judged & REPLY_SEEN != 0;
    for index in judged & !REPLY_SEEN..pass_count {
        let pass = read::<16>(unit, pass_at.wrapping_add(index * 16))?;
        if word(&pass, 0) == abi::ITSELF {
            if word(&pass, 1) & !ITSELF != 0 {
                return Err(Refusal::NoRight.into());
            }
        } else {
            reply |= matches!(capability(unit, word(&pass, 0), word(&pass, 1))?, (_, Object::Reply(_)));
        }
        if sched::step().is_err() {
            *thread.work.borrow_mut() = Work::Judging(index + 1 | if reply { REPLY_SEEN } else { 0 });
            return Err(Stop::Again);
        }
    }
    // Every handle is held, with its right (FS-64): now the other arguments. A reply
    // capability stays where it is.
    if reply {
        return Err(Refusal::BadArgument.into());
    }
    let Object::Obj(image) = image else { return Err(Refusal::BadArgument.into()) };
    if !matches!(image.kind, Kind::Memory(_)) || quota % PAGE != 0 || share > 100 {
        return Err(Refusal::BadArgument.into());
    }
    let fault = match fault {
        None => None,
        Some(Object::Obj(obj)) if matches!(obj.kind, Kind::Endpoint { .. }) => Some(obj),
        Some(_) => return Err(Refusal::BadArgument.into()),
    };
    // The labels and the clearance (FS-43, FS-62): first their sizes. No more numbers are
    // read than a clearance lists, however many of them are one label.
    let every = clearance.1 == abi::EVERY_LABEL;
    if !every && clearance.1 > abi::CLEARANCE_MOST || labels.1 > abi::CLEARANCE_MOST {
        return Err(Refusal::OverQuota.into());
    }
    let listed = match every {
        true => Clearance::Every,
        false => Clearance::Listed(Set::new(clearance.1 as usize).ok_or(Refusal::OverQuota)?),
    };
    // A unit cleared for nothing never holds a label, and keeps no page for any.
    let room = if labels.1 == 0 && clearance.1 == 0 { 0 } else { label::LABELS };
    let held = Set::new(room).ok_or(Refusal::OverQuota)?;
    // The sets' pages are the caller's until the unit has them (FS-30).
    unit.charge(listed.pages() + held.pages())?;
    let plan = Plan {
        image,
        quota: quota / PAGE,
        share,
        lineage: (lineage_at, lineage_length, names),
        fault,
        labels,
        clearance: (clearance.0, if every { 0 } else { clearance.1 }),
        pass: (pass_at, pass_count),
    };
    Ok(Work::Naming(plan, listed, held, 0))
}

/// The capability a new unit may hold for itself has these rights at most.
const ITSELF: u64 = right::READ | right::CREATE;

/// The second part of `create-unit`: reads the numbers named as clearance, then those named
/// as labels, each once into its set, one at a step; checks them against the creator's
/// (FS-43, FS-62); and makes the unit, whose the sets then are.
fn name(thread: &Rc<Thread>, plan: Plan, clearance: Clearance, labels: Set, named: u64) -> core::result::Result<Work, Stop> {
    let unit = &thread.unit;
    let charged = clearance.pages() + labels.pages();
    let mut named = named;
    let refused = loop {
        let (set, at, index) = match &clearance {
            Clearance::Listed(set) if named < plan.clearance.1 => (set, plan.clearance.0, named),
            _ if named - plan.clearance.1 < plan.labels.1 => (&labels, plan.labels.0, named - plan.clearance.1),
            _ => break None,
        };
        match read::<8>(unit, at.wrapping_add(index.wrapping_mul(8))) {
            Err(refusal) => break Some(refusal),
            // More numbers than a set has room for.
            Ok(number) if !set.add(u64::from_le_bytes(number)) => break Some(Refusal::OverQuota),
            Ok(_) => named += 1,
        }
        if sched::step().is_err() {
            *thread.work.borrow_mut() = Work::Naming(plan, clearance, labels, named);
            return Err(Stop::Again);
        }
    };
    // From here on the sets are the unit's, or no one's.
    unit.uncharge(charged);
    if let Some(refusal) = refused {
        return Err(refusal.into());
    }
    if !unit.labels.within(&labels) || !clearance.within(&unit.clearance) || !clearance.holds_all(&labels) {
        return Err(Refusal::NotCleared.into());
    }
    let mut lineage = unit.lineage;
    let (lineage_at, lineage_length, names) = plan.lineage;
    if names {
        if lineage_length > abi::LINEAGE_BYTES as u64 {
            return Err(Refusal::TooLarge.into());
        }
        lineage = ([0; abi::LINEAGE_BYTES], lineage_length as usize);
        if !unit.space.copy_in(lineage_at, &mut lineage.0[..lineage.1]) {
            return Err(Refusal::BadArgument.into());
        }
    }
    if plan.image.destroyed() {
        return Err(Refusal::Ended.into());
    }
    let new = unit::create(Some(unit), plan.quota, plan.share, lineage, labels, clearance, plan.fault.clone())?;
    Ok(Work::Building(plan, new, None, None, 0))
}

/// The third part of `create-unit`: the image and the stack, a page at a step; then the
/// creator's capability for the unit, which no handle names until the unit starts, and the
/// capabilities the unit starts with, one at a step, each judged as it is passed and put in
/// the slot of its number; then the first thread. The handle of the creator's capability.
fn build(
    unit: &Rc<Unit>,
    plan: &Plan,
    new: &Rc<Unit>,
    held: &mut Option<Link>,
    entry: &mut Option<u64>,
    passed: &mut u64,
) -> core::result::Result<u64, Stop> {
    let entry = match *entry {
        Some(entry) => entry,
        None => {
            if plan.image.destroyed() {
                return Err(Refusal::Ended.into());
            }
            let Kind::Memory(image) = &plan.image.kind else { return Err(Refusal::BadArgument.into()) };
            let image = image.borrow();
            let loaded = unit::load(new, image.as_ref().ok_or(Refusal::Ended)?)?;
            *entry = Some(loaded);
            loaded
        }
    };
    // The creator's capability for it first: one the unit holds for itself is derived from it.
    let link = match held {
        Some(link) => link.clone(),
        None => {
            let rights = right::READ | right::END | right::CREATE;
            let link = unit.table.insert(unit, Object::Unit(new.clone()), rights, None)?;
            *held = Some(link.clone());
            link
        }
    };
    let (pass_at, pass_count) = plan.pass;
    while *passed < pass_count {
        let pass = read::<16>(unit, pass_at.wrapping_add(*passed * 16))?;
        let rights = word(&pass, 1);
        let (parent, object) = match word(&pass, 0) {
            abi::ITSELF if rights & !ITSELF != 0 => return Err(Refusal::NoRight.into()),
            abi::ITSELF => (link.clone(), Object::Unit(new.clone())),
            handle => capability(unit, handle, rights)?,
        };
        if matches!(object, Object::Reply(_)) {
            return Err(Refusal::BadArgument.into());
        }
        new.table.insert_at(new, *passed as usize, object, rights, Some(&parent))?;
        *passed += 1;
        sched::step()?;
    }
    unit::start_thread(new, entry, abi::STACK_TOP, pass_count)?;
    new.building.set(false);
    Ok(link.handle())
}

/// Takes apart a unit that `create-unit` could not finish, then refuses the call: the
/// creator's table is as it was, to the page.
fn unbuild(thread: &Rc<Thread>, new: Rc<Unit>, held: Option<Link>, refusal: Refusal) -> Stepped {
    match unit::end(&new) {
        Ok(()) => {
            if let Some(link) = &held {
                thread.unit.table.take_back(&thread.unit, link);
            }
            Err(refusal.into())
        }
        Err(Again) => {
            *thread.work.borrow_mut() = Work::Unbuilding(new, held, refusal);
            Err(Stop::Again)
        }
    }
}

/// `end`, in steps (`unit::end`). The unit is stopped by the first; made again, the call
/// goes on with the unit it was ending, which its capability then no longer leads to. A
/// unit that is ended and not yet taken apart, because whoever was ending it was itself
/// ended, is taken apart further by any `end` on a capability for it that may end it.
fn end(thread: &Rc<Thread>, handle: u64) -> Result {
    let unit = &thread.unit;
    let target = match thread.work.replace(Work::None) {
        Work::Ending(target) => target,
        _ => {
            let link = unit.table.lookup(handle)?;
            match link.with(|cap| (cap.object.clone(), cap.rights)) {
                (Object::Unit(target), rights) if target.ended.get() && !target.gone() && rights & right::END != 0 => target,
                _ => match capability(unit, handle, right::END)? {
                    (_, Object::Unit(target)) => target,
                    _ => return Err(Refusal::BadArgument),
                },
            }
        }
    };
    match unit::end(&target) {
        Ok(()) => Ok(Outcome::Done(0)),
        Err(Again) => {
            *thread.work.borrow_mut() = Work::Ending(target);
            Ok(Outcome::Again)
        }
    }
}

/// `test-seam`: the handle is judged first, as in every call (FS-64). A kernel built without
/// the feature `test-seams` has no seam, and then refuses whichever is asked for.
fn test_seam(unit: &Rc<Unit>, handle: u64, which: u64, argument: u64) -> Result {
    let (_, Object::Unit(target)) = capability(unit, handle, right::END)? else {
        return Err(Refusal::BadArgument);
    };
    #[cfg(feature = "test-seams")]
    match which {
        abi::seam::TICK_BEFORE_FETCH_FAULT => {
            target.seam_tick.set(true);
            return Ok(Outcome::Done(0));
        }
        abi::seam::UNCHARGED_PAGES => return Ok(Outcome::Done(sched::uncharged(unit))),
        abi::seam::PANIC => panic!("asked to, through the test seam"),
        abi::seam::KERNEL_FAULT => crate::arch::fail(false),
        abi::seam::DOUBLE_FAULT => crate::arch::fail(true),
        abi::seam::ALIGNMENT_CHECK => return Ok(Outcome::Done(u64::from(crate::arch::take_flag_seen()))),
        // The two that touch the caller's memory as the kernel must not (FS-53): each is
        // stopped by the processor, in a fault that is the kernel's panic. If one is not,
        // the kernel says so and goes on, and the test fails on that.
        abi::seam::JUMP_TO_UNIT => {
            crate::arch::jump_to(argument);
            crate::println!("dromos: THE KERNEL RAN A UNIT'S MEMORY");
            return Ok(Outcome::Done(0));
        }
        abi::seam::READ_UNIT_MEMORY => {
            let read = crate::arch::read_at(argument);
            crate::println!("dromos: THE KERNEL READ A UNIT'S MEMORY");
            return Ok(Outcome::Done(u64::from(read)));
        }
        // The two mistakes of the kernel's own that the compiler's checks stop (FS-59).
        // `black_box` keeps them from being seen, and refused, when the kernel is built.
        abi::seam::OVERFLOW => return Ok(Outcome::Done(core::hint::black_box(u64::MAX) + 1)),
        abi::seam::INDEX => return Ok(Outcome::Done(u64::from([0u8; 4][core::hint::black_box(4)]))),
        abi::seam::LONGEST_AWAY => return Ok(Outcome::Done(sched::longest_away())),
        _ => {}
    }
    let _ = (target, which, argument);
    Err(Refusal::BadArgument)
}

fn read_unit(unit: &Rc<Unit>, handle: u64, address: u64, length: u64) -> Result {
    let (_, Object::Unit(target)) = capability(unit, handle, right::READ)? else {
        return Err(Refusal::BadArgument);
    };
    const FACTS: usize = size_of::<abi::UnitFacts>();
    if length < FACTS as u64 || length > abi::MESSAGE_BYTES {
        return Err(Refusal::BadArgument);
    }
    let mut buffer = BOUNCE.borrow_mut();
    // As many ids as fit, which is what bounds this (FS-56); how many there are is counted
    // as units come and go.
    let room = (length as usize - FACTS) / 8;
    let mut written = 0;
    for child in target.created().take(room) {
        buffer[FACTS + written * 8..FACTS + written * 8 + 8].copy_from_slice(&child.id.to_le_bytes());
        written += 1;
    }
    let creator = target.creator.borrow().as_ref().map_or(0, |creator| creator.id);
    let facts = [
        target.id,
        creator,
        target.quota * PAGE,
        target.given.get() * PAGE,
        target.held.get() * PAGE,
        sched::nanoseconds(target.used.get()),
        target.share.get(),
        if target.faulted.get() { abi::state::FAULTED } else { abi::state::RUNNING },
        target.waiting(),
        target.children(),
    ];
    const { assert!(FACTS == 10 * 8) };
    for (index, fact) in facts.iter().enumerate() {
        buffer[index * 8..index * 8 + 8].copy_from_slice(&fact.to_le_bytes());
    }
    let used = FACTS + written * 8;
    if unit.space.copy_out(address, &buffer[..used]) { Ok(Outcome::Done(0)) } else { Err(Refusal::BadArgument) }
}

/// `write-console`, a byte at a step. The console is one writer's at a time (FS-48): a
/// write that finds another's not yet out waits, giving the processor up, and so the bytes
/// of one call appear together however often a tick interrupts it. All of the bytes are
/// seen to be the caller's before the first is sent (FS-47); each is read from the caller's
/// memory again as it is sent.
fn write_console(thread: &Rc<Thread>, handle: u64, address: u64, length: u64) -> Result {
    let unit = &thread.unit;
    if !matches!(capability(unit, handle, right::WRITE)?, (_, Object::Console)) {
        return Err(Refusal::BadArgument);
    }
    if length > abi::MESSAGE_BYTES {
        return Err(Refusal::TooLarge);
    }
    let Some(mut sent) = serial::take(thread) else { return Ok(Outcome::Wait) };
    if sent == 0 && !unit.space.copy_in(address, &mut BOUNCE.borrow_mut()[..length as usize]) {
        serial::release();
        return Err(Refusal::BadArgument);
    }
    while (sent as u64) < length {
        if serial::ready() {
            let Ok([byte]) = read::<1>(unit, address.wrapping_add(sent as u64)) else {
                serial::release();
                return Err(Refusal::BadArgument);
            };
            serial::send(byte);
            sent += 1;
        }
        if sched::step().is_err() {
            return Ok(Outcome::Again);
        }
    }
    serial::release();
    Ok(Outcome::Done(0))
}
