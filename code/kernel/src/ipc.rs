//! Calls: a caller waits on an endpoint, a receiver receives, a reply returns once
//! (ARCHITECTURE.md, "How a call is made"). The kernel keeps no message: a waiting thread's
//! message stays in its own memory until it is delivered, through one buffer.

use crate::cap::{self, Link, Object, Through};
use crate::mem::Rc;
use crate::object::{Kind, Obj};
use crate::sched::{self, Again};
use crate::label;
use crate::syscall::{self, BOUNCE, Outcome, capability, read, word};
use crate::unit::{self, Queue, Run, Thread, Unit, Wait};
use abi::{MESSAGE_BYTES, MESSAGE_CAPABILITIES, Refusal, right};

/// What the kernel writes of an `abi::Stamp`: up to its count of labels. The two words after
/// it are the receiver's, read to know where its labels go.
const STAMP: usize = size_of::<abi::Stamp>() - 16;
const MOST: usize = MESSAGE_CAPABILITIES as usize;
/// Where the kernel writes in `abi::Receive` and `abi::Call`, and where `Call`'s buffer is.
const RECEIVE_OUT: u64 = 32;
const CALL_BUFFER: u64 = 32;
const CALL_OUT: u64 = 64;
const FAULT: usize = size_of::<abi::Fault>();

/// A delivery that did not happen, and whose doing it was. The sender's labels against the
/// receiver's clearance and its room for labels (FS-41, FS-62) are the sender's, and are
/// judged before anything of the message is looked at.
enum Failure {
    Sender(Refusal),
    Receiver(Refusal),
}

/// The stamp of a unit as the kernel holds it now (FS-37), laid out as `abi::Stamp`.
pub fn stamp_of(unit: &Unit) -> [u8; STAMP] {
    let mut stamp = [0; STAMP];
    stamp[0..8].copy_from_slice(&unit.id.to_le_bytes());
    stamp[8..16].copy_from_slice(&(unit.lineage.1 as u64).to_le_bytes());
    stamp[16..16 + abi::LINEAGE_BYTES].copy_from_slice(&unit.lineage.0);
    stamp[STAMP - 8..].copy_from_slice(&(unit.labels.count() as u64).to_le_bytes());
    stamp
}

/// Writes a unit's labels where the stamp at `stamp_at` in `to`'s memory asks for them: in
/// rising order, as many as it takes. False when the stamp cannot be read or the labels not
/// written, which is the doing of whoever owns the stamp.
pub fn write_labels(of: &Unit, to: &Unit, stamp_at: u64) -> bool {
    labels_asked(of, to, stamp_at).is_some_and(|(at, count)| write_labels_at(of, to, at, count))
}

/// Where the stamp at `stamp_at` in `to`'s memory asks for a unit's labels, and how many of
/// them go there. None when the stamp cannot be read.
fn labels_asked(of: &Unit, to: &Unit, stamp_at: u64) -> Option<(u64, usize)> {
    let asked = read::<16>(to, stamp_at.wrapping_add(STAMP as u64)).ok()?;
    Some((word(&asked, 0), (of.labels.count() as u64).min(word(&asked, 1)) as usize))
}

/// Writes the first `count` of a unit's labels at `at` in `to`'s memory.
fn write_labels_at(of: &Unit, to: &Unit, at: u64, count: usize) -> bool {
    let mut chunk = [0u8; 256];
    let mut done = 0;
    while done < count {
        let now = (count - done).min(chunk.len() / 8);
        for index in 0..now {
            chunk[index * 8..index * 8 + 8].copy_from_slice(&of.labels.get(done + index).to_le_bytes());
        }
        if !to.space.copy_out(at.wrapping_add(done as u64 * 8), &chunk[..now * 8]) {
            return false;
        }
        done += now;
    }
    true
}

/// Ends a thread's wait with a result, unless its unit has ended or faulted: a thread of
/// such a unit stays as it is, and runs no more.
pub fn wake(thread: &Rc<Thread>, result: Result<(), Refusal>) {
    *thread.wait.borrow_mut() = Wait::Nothing;
    if thread.run.get() != Run::Blocked || !thread.unit.runs() {
        return;
    }
    thread.context.set_result(result.err().map_or(0, |refusal| refusal as u64), 0);
    thread.unit.waits.set(thread.unit.waits.get().saturating_sub(1));
    sched::ready(thread);
}

/// The reply capability for a call has left its slot unused: the call returns `ended`.
pub fn reply_lost(caller: &Rc<Thread>) {
    if matches!(&*caller.wait.borrow(), Wait::Reply(..)) {
        wake(caller, Err(Refusal::Ended));
    }
}

/// Takes a dead thread out of whatever it waited in. Its `wait` says where it stands: a
/// thread taken out of a queue by whoever would have served it waits for nothing.
pub fn forget(thread: &Rc<Thread>) {
    match thread.wait.replace(Wait::Nothing) {
        Wait::Nothing => {}
        Wait::Call(endpoint, ..) | Wait::Fault(endpoint, ..) => {
            if let Kind::Endpoint { callers, .. } = &endpoint.kind {
                callers.remove(thread);
            }
        }
        Wait::Receive(endpoint, ..) => {
            if let Kind::Endpoint { receivers, .. } = &endpoint.kind {
                receivers.remove(thread);
            }
        }
        // The capability to reply to it, in its receiver's table: it answers `ended` now.
        Wait::Reply(link, _) => {
            if link.holds() {
                cap::ended(&link);
            }
        }
    }
}

/// The first receiver that waits on an endpoint through a capability it still holds, and
/// where its `Receive` is; none when no such receiver waits. Those ahead of it that wait no
/// longer are taken out, one at a step (FS-56): a thread whose capability went while it
/// waited receives nothing (FS-13), and one whose unit has ended or faulted is passed over.
fn receiver(receivers: &Queue<Thread>) -> Result<Option<(Rc<Thread>, u64)>, Again> {
    while let Some(receiver) = receivers.pop() {
        let receive_at = match &*receiver.wait.borrow() {
            Wait::Receive(_, receive_at, through) => through.holds().then_some(*receive_at),
            _ => panic!("a thread in a queue of receivers that does not receive"),
        };
        match receive_at {
            Some(receive_at) if receiver.unit.runs() => return Ok(Some((receiver, receive_at))),
            _ => wake(&receiver, Err(Refusal::NoCapability)),
        }
        sched::step()?;
    }
    Ok(None)
}

/// The endpoint a thread waited on is destroyed: a call or a receive returns `ended`
/// (FS-27), and a faulted unit whose message waited there is ended instead (FS-45).
pub fn endpoint_gone(thread: &Rc<Thread>) {
    let fault = matches!(&*thread.wait.borrow(), Wait::Fault(..));
    wake(thread, Err(Refusal::Ended));
    if fault {
        unit::doom(&thread.unit);
    }
}

/// What a message names, once checked: its length, and its capabilities.
type Outgoing = (usize, usize, [Option<(Link, bool)>; MOST]);

/// Everything a sender can be refused for, whoever receives: its handles first (FS-64), then
/// the sizes (FS-25) and its bytes, which are left in `bytes`. Only a count of handles above
/// what a message carries, and handles that cannot be read, are refused before the handles:
/// they cannot be looked up.
fn outgoing(from: &Unit, message: &[u8], bytes: &mut [u8]) -> Result<Outgoing, Refusal> {
    let (length, count) = (word(message, 1), word(message, 3));
    if count > MESSAGE_CAPABILITIES {
        return Err(Refusal::TooLarge);
    }
    let named = named(from, message, count as usize)?;
    if length > MESSAGE_BYTES {
        return Err(Refusal::TooLarge);
    }
    // What a move takes with it is bounded, so that it is one step (FS-56).
    for (link, _) in named.iter().flatten().filter(|(_, moved)| *moved) {
        let pages = link.with(|cap| cap.mapping.map_or(0, |mapping| mapping.to - mapping.from));
        let most = abi::MOVED_MOST_DERIVED as usize;
        if u64::from(pages) > abi::MOVED_MOST_PAGES || link.derived(most + 1) > most {
            return Err(Refusal::TooLarge);
        }
    }
    if !from.space.copy_in(word(message, 0), &mut bytes[..length as usize]) {
        return Err(Refusal::BadArgument);
    }
    Ok((length as usize, count as usize, named))
}

/// The capabilities a message names, each with whether it is to be moved (FS-12). Every
/// handle is looked up before any is judged, so that one the sender does not hold is refused
/// `no-capability` whatever else the message holds (FS-8).
fn named(from: &Unit, message: &[u8], count: usize) -> Result<[Option<(Link, bool)>; MOST], Refusal> {
    let mut handles = [0u8; MOST * 8];
    if !from.space.copy_in(word(message, 2), &mut handles[..count * 8]) {
        return Err(Refusal::BadArgument);
    }
    let mut named: [Option<(Link, bool)>; MOST] = [const { None }; MOST];
    for index in 0..count {
        let handle = word(&handles, index);
        let (link, _) = capability(from, handle & !abi::MOVE, 0)?;
        named[index] = Some((link, handle & abi::MOVE != 0));
    }
    // A reply capability stays where it is, and what is moved is not sent twice.
    for (index, (link, moved)) in named.iter().flatten().enumerate() {
        let twice = |(other, also): &(Link, bool)| other.same(link) && (*moved || *also);
        if link.with(|cap| matches!(cap.object, Object::Reply(_))) || named[..index].iter().flatten().any(twice) {
            return Err(Refusal::BadArgument);
        }
    }
    Ok(named)
}

/// Copies a message from one unit's memory into another's buffer, puts its capabilities in
/// the receiver's table (FS-12, FS-22) with, for a call, the capability to reply once, and
/// writes its sizes and the sender's stamp at `out_at` (FS-37), with the sender's labels
/// where the receiver's stamp asks; the receiver's labels then take the sender's (FS-42).
/// The caller has seen that the delivery is cleared (`label::deliverable`). Every check of
/// the sender comes before the receiver's memory or table changes (FS-57). A delivery is
/// made whole or not at all (FS-47): every place it writes to, the bytes, the handles, the
/// sizes and stamp, and the labels, is seen to be the receiver's to write before any is
/// written, and nothing is written before the receiver's table has taken the capabilities.
/// So a refusal leaves the receiver's memory, both tables and both accounts as they were.
fn deliver(
    from: &Rc<Unit>,
    message: &[u8],
    to: &Rc<Unit>,
    buffer: &[u8],
    out_at: u64,
    caller: Option<&Rc<Thread>>,
) -> Result<Option<Link>, Failure> {
    let mut bytes = BOUNCE.borrow_mut();
    let (length, count, named) = outgoing(from, message, &mut bytes[..]).map_err(Failure::Sender)?;
    if length as u64 > word(buffer, 1) || count as u64 > word(buffer, 3) {
        return Err(Failure::Sender(Refusal::TooLarge));
    }

    let mut handles = [0u8; MOST * 8];
    let mut out = [0u8; 24 + STAMP];
    let head = if caller.is_some() { 24 } else { 16 };
    let stamp_at = out_at.wrapping_add(head as u64);
    let Some((labels_at, labels)) = labels_asked(from, to, stamp_at) else {
        return Err(Failure::Receiver(Refusal::BadArgument));
    };
    let writable = to.space.writable(word(buffer, 0), length)
        && to.space.writable(word(buffer, 2), count * 8)
        && to.space.writable(out_at, head + STAMP)
        && to.space.writable(labels_at, labels * 8);
    if !writable {
        return Err(Failure::Receiver(Refusal::BadArgument));
    }
    let mut inserted: [Option<Link>; MOST] = [const { None }; MOST];
    let mut reply = None;
    let made = (|| {
        for (index, (link, _)) in named.iter().flatten().enumerate() {
            let (object, rights) = link.with(|cap| (cap.object.clone(), cap.rights));
            let new = to.table.insert(to, object, rights, Some(link))?;
            handles[index * 8..index * 8 + 8].copy_from_slice(&new.handle().to_le_bytes());
            inserted[index] = Some(new);
        }
        if let Some(caller) = caller {
            let new = to.table.insert(to, Object::Reply(caller.clone()), 0, None)?;
            out[16..24].copy_from_slice(&new.handle().to_le_bytes());
            reply = Some(new);
        }
        out[0..8].copy_from_slice(&(length as u64).to_le_bytes());
        out[8..16].copy_from_slice(&(count as u64).to_le_bytes());
        out[head..head + STAMP].copy_from_slice(&stamp_of(from));
        // Seen to be writable above, and nothing has run since: none of these fails.
        let written = to.space.copy_out(word(buffer, 0), &bytes[..length])
            && to.space.copy_out(word(buffer, 2), &handles[..count * 8])
            && to.space.copy_out(out_at, &out[..head + STAMP])
            && write_labels_at(from, to, labels_at, labels);
        if written { Ok(()) } else { Err(Refusal::BadArgument) }
    })();
    if let Err(refusal) = made {
        for link in reply.iter().chain(inserted.iter().flatten()) {
            cap::remove(link);
        }
        return Err(Failure::Receiver(refusal));
    }
    // Delivered: what was to be moved now leaves the sender.
    for (named, new) in named.iter().zip(&inserted) {
        if let (Some((link, true)), Some(new)) = (named, new) {
            cap::give(link, new);
        }
    }
    label::delivered(from, to);
    Ok(reply)
}

/// Delivers a waiting caller's message to a receiver, with the stamp and the capability to
/// reply once. On success the caller waits for that reply.
fn hand_over(caller: &Rc<Thread>, call_at: u64, receiver: &Rc<Thread>, receive_at: u64) -> Result<(), Failure> {
    label::deliverable(&caller.unit, &receiver.unit).map_err(Failure::Sender)?;
    let message = read::<32>(&caller.unit, call_at).map_err(Failure::Sender)?;
    let buffer = read::<32>(&receiver.unit, receive_at).map_err(Failure::Receiver)?;
    let out_at = receive_at.wrapping_add(RECEIVE_OUT);
    let reply = deliver(&caller.unit, &message, &receiver.unit, &buffer, out_at, Some(caller))?;
    *caller.wait.borrow_mut() = Wait::Reply(reply.expect("a call delivered without its reply capability"), call_at);
    Ok(())
}

/// Writes a fault message into a receiver's buffer, as a call's would be but with no
/// capability and no handle to reply through (FS-45). It is checked as a call is (FS-41), and
/// the receiver's labels take the faulted unit's (FS-42). What ends the faulted unit instead
/// is a receiver not cleared for it or with no room for its labels, of which nothing is then
/// written, and a receiver that takes fewer bytes than the message has.
fn deliver_fault(from: &Unit, kind: u64, address: u64, to: &Unit, receive_at: u64) -> Result<(), Failure> {
    label::deliverable(from, to).map_err(Failure::Sender)?;
    let buffer = read::<32>(to, receive_at).map_err(Failure::Receiver)?;
    if word(&buffer, 1) < FAULT as u64 {
        return Err(Failure::Sender(Refusal::TooLarge));
    }
    let mut bytes = [0u8; FAULT];
    let mut out = [0u8; 24 + STAMP];
    for (index, value) in [from.id, kind, address].into_iter().enumerate() {
        bytes[index * 8..index * 8 + 8].copy_from_slice(&value.to_le_bytes());
    }
    out[0..8].copy_from_slice(&(FAULT as u64).to_le_bytes());
    out[16..24].copy_from_slice(&abi::NO_HANDLE.to_le_bytes());
    out[24..].copy_from_slice(&stamp_of(from));
    let out_at = receive_at.wrapping_add(RECEIVE_OUT);
    // Whole or not at all, as a call's delivery (FS-47).
    let refused = Failure::Receiver(Refusal::BadArgument);
    let Some((labels_at, labels)) = labels_asked(from, to, out_at.wrapping_add(24)) else { return Err(refused) };
    let writable = to.space.writable(word(&buffer, 0), FAULT)
        && to.space.writable(out_at, out.len())
        && to.space.writable(labels_at, labels * 8);
    if writable
        && to.space.copy_out(word(&buffer, 0), &bytes)
        && to.space.copy_out(out_at, &out)
        && write_labels_at(from, to, labels_at, labels)
    {
        label::delivered(from, to);
        Ok(())
    } else {
        Err(refused)
    }
}

/// Tells of a fault on the endpoint the unit's creator named (FS-45): to a receiver that
/// waits, or else the faulted thread waits among the callers, behind them, until one comes;
/// nothing wakes it. True when the message is delivered or waits; false when it can reach
/// no one, and the unit is to be ended. `Again` when a tick interrupted the search for a
/// receiver: nothing of the faulting unit has changed, and the caller comes back.
pub fn fault(thread: &Rc<Thread>, endpoint: &Rc<Obj>, kind: u64, address: u64) -> Result<bool, Again> {
    let Kind::Endpoint { callers, receivers, .. } = &endpoint.kind else { return Ok(false) };
    while let Some((receiver, receive_at)) = receiver(receivers)? {
        match deliver_fault(&thread.unit, kind, address, &receiver.unit, receive_at) {
            Ok(()) => {
                wake(&receiver, Ok(()));
                return Ok(true);
            }
            // The receiver gets nothing and waits on; the unit is ended.
            Err(Failure::Sender(_)) => {
                receivers.push_front(&receiver);
                return Ok(false);
            }
            Err(Failure::Receiver(refusal)) => wake(&receiver, Err(refusal)),
        }
        sched::step()?;
    }
    callers.push(thread);
    *thread.wait.borrow_mut() = Wait::Fault(endpoint.clone(), kind, address);
    Ok(true)
}

pub fn call(thread: &Rc<Thread>, handle: u64, at: u64) -> syscall::Result {
    let unit = &thread.unit;
    let (link, endpoint) = syscall::obj(unit, handle, right::CALL)?;
    let Kind::Endpoint { callers, receivers, .. } = &endpoint.kind else { return Err(Refusal::BadArgument) };
    let message = read::<32>(unit, at)?;
    // What is wrong with the message is said now, not when a receiver comes.
    outgoing(unit, &message, &mut BOUNCE.borrow_mut()[..])?;
    // Each receiver taken out of the queue is done with before a tick can interrupt: the
    // call made again finds the queue shorter.
    loop {
        let Ok(waiting) = receiver(receivers) else { return Ok(Outcome::Again) };
        let Some((receiver, receive_at)) = waiting else { break };
        match hand_over(thread, at, &receiver, receive_at) {
            Ok(()) => {
                wake(&receiver, Ok(()));
                sched::block(thread);
                return Ok(Outcome::Left);
            }
            // Refused to the caller: the receiver gets nothing of it, and waits on (FS-41).
            Err(Failure::Sender(refusal)) => {
                receivers.push_front(&receiver);
                return Err(refusal);
            }
            Err(Failure::Receiver(refusal)) => wake(&receiver, Err(refusal)),
        }
        if sched::step().is_err() {
            return Ok(Outcome::Again);
        }
    }
    callers.push(thread);
    *thread.wait.borrow_mut() = Wait::Call(endpoint.clone(), at, Through::new(&link));
    sched::block(thread);
    Ok(Outcome::Left)
}

pub fn receive(thread: &Rc<Thread>, handle: u64, at: u64) -> syscall::Result {
    let unit = &thread.unit;
    let (link, endpoint) = syscall::obj(unit, handle, right::RECEIVE)?;
    let Kind::Endpoint { callers, receivers, .. } = &endpoint.kind else { return Err(Refusal::BadArgument) };
    read::<32>(unit, at)?;
    while let Some(caller) = callers.pop() {
        let waiting = match &*caller.wait.borrow() {
            Wait::Call(_, call_at, through) => (through.holds() && caller.unit.runs()).then_some(Ok(*call_at)),
            // A faulted unit's message, unless the unit has ended since.
            Wait::Fault(_, kind, address) => Some(Err((*kind, *address))).filter(|_| !caller.unit.ended.get()),
            _ => panic!("a thread in a queue of callers that neither calls nor faulted"),
        };
        match waiting {
            // A caller whose capability went while it waited delivers nothing (FS-13), nor
            // does one whose unit has ended or faulted.
            None => wake(&caller, Err(Refusal::NoCapability)),
            Some(Ok(call_at)) => match hand_over(&caller, call_at, thread, at) {
                Ok(()) => return Ok(Outcome::Done(0)),
                Err(Failure::Sender(refusal)) => wake(&caller, Err(refusal)),
                Err(Failure::Receiver(refusal)) => {
                    callers.push_front(&caller);
                    return Err(refusal);
                }
            },
            // A faulted unit's message (FS-45): once out of the queue its thread waits for
            // nothing, and a receiver that takes too little of it ends the unit.
            Some(Err((kind, address))) => match deliver_fault(&caller.unit, kind, address, unit, at) {
                Ok(()) => {
                    *caller.wait.borrow_mut() = Wait::Nothing;
                    return Ok(Outcome::Done(0));
                }
                Err(Failure::Sender(_)) => {
                    *caller.wait.borrow_mut() = Wait::Nothing;
                    unit::doom(&caller.unit);
                }
                Err(Failure::Receiver(refusal)) => {
                    callers.push_front(&caller);
                    return Err(refusal);
                }
            },
        }
        // The caller taken out of the queue is done with: made again after a tick, the
        // call finds the queue shorter (FS-56).
        if sched::step().is_err() {
            return Ok(Outcome::Again);
        }
    }
    receivers.push(thread);
    *thread.wait.borrow_mut() = Wait::Receive(endpoint.clone(), at, Through::new(&link));
    sched::block(thread);
    Ok(Outcome::Left)
}

pub fn reply(thread: &Rc<Thread>, handle: u64, at: u64) -> syscall::Result {
    let unit = &thread.unit;
    let (link, Object::Reply(caller)) = capability(unit, handle, 0)? else {
        return Err(Refusal::BadArgument);
    };
    let message = read::<32>(unit, at)?;
    // What is wrong with the reply is the replier's, whatever the caller's buffer is.
    outgoing(unit, &message, &mut BOUNCE.borrow_mut()[..])?;
    let call_at = match &*caller.wait.borrow() {
        Wait::Reply(_, call_at) => *call_at,
        _ => panic!("a reply capability for a thread that does not wait for one"),
    };
    let to = &caller.unit;
    // A reply is checked as a call is (FS-41): not cleared, or more labels than the caller
    // has room for, it is refused to both, nothing of it arrives, and the handle is spent.
    if let Err(refusal) = label::deliverable(unit, to) {
        wake(&caller, Err(refusal));
        cap::remove(&link);
        return Err(refusal);
    }
    // What goes wrong on the caller's side is the caller's result; the reply is spent.
    let result = match read::<32>(to, call_at.wrapping_add(CALL_BUFFER)) {
        Err(refusal) => Err(refusal),
        Ok(buffer) => match deliver(unit, &message, to, &buffer, call_at.wrapping_add(CALL_OUT), None) {
            Err(Failure::Sender(refusal)) => return Err(refusal),
            Err(Failure::Receiver(refusal)) => Err(refusal),
            Ok(_) => Ok(()),
        },
    };
    wake(&caller, result);
    cap::remove(&link);
    Ok(Outcome::Done(0))
}
